#!/usr/bin/env bash
# ============================================================================
# check-standard-drift.sh —— 检查全局标准副本是否与仓库真源**逐字节**一致。
#   有漂移 → **非零退出**（fail-closed）。
#
# 与 sync-standard.sh 同口径：
#   · 映射路径校验（拒绝绝对路径 / ".." 分量 / TAB·换行）—— S7/B1：旧实现会把
#     `dst=../outside/x` 交给 `diff -u`，**打印目录外文件内容**，构成任意文件读泄露
#   · 映射**末行无换行**也必须被处理（`read ... || [ -n "$src" ]`）—— S7/M1：
#     旧实现会**静默跳过**最后一条，使该文件永久逃出漂移检测
#   · 覆盖数会打印出来，供 gate.sh 与映射条目数交叉断言 —— S7/M1
#
# 详见 docs/agents/templates/standard-sync.md。
# 映射表可用 STANDARD_MAP 覆盖（与 sync-standard.sh / gate.sh 同口径）。
# bash 兼容性：只用 bash 3.2 可用特性（macOS /bin/bash）。
# ============================================================================
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
AGENT_DIR="${PI_AGENT_DIR:-$HOME/.pi/agent}"
MAP="${STANDARD_MAP:-$ROOT/scripts/standard-map.txt}"

[ -f "$MAP" ] || {
  printf 'ERROR: 缺少映射表 %q\n' "$MAP" >&2
  exit 1
}
[ -d "$AGENT_DIR" ] || {
  printf 'DRIFT: 全局目录不存在 %q\n' "$AGENT_DIR" >&2
  exit 1
}

TAB=$'\t'

check_rel() { # $1=值 $2=字段名 $3=报错附注
  local v="$1" field="$2" note="$3"
  if [ -z "$v" ]; then
    printf 'ERROR: 映射 %s 为空（%s）\n' "$field" "$note" >&2
    return 1
  fi
  case "$v" in
  /*)
    printf 'ERROR: 映射 %s 不得为绝对路径: %q（%s）\n' "$field" "$v" "$note" >&2
    return 1
    ;;
  esac
  case "$v" in
  .. | ../* | */../* | */..)
    printf 'ERROR: 映射 %s 不得含 ".." 分量（路径穿越）: %q（%s）\n' "$field" "$v" "$note" >&2
    return 1
    ;;
  esac
  case "$v" in
  *"$TAB"* | *'
'*)
    printf 'ERROR: 映射 %s 含 TAB/换行（多余列或非法字符）: %q（%s）\n' "$field" "$v" "$note" >&2
    return 1
    ;;
  esac
  return 0
}

drift=0
checked=0
while IFS="$TAB" read -r src dst || [ -n "${src:-}" ]; do
  src="${src%$'\r'}"
  dst="${dst:-}"
  dst="${dst%$'\r'}"
  if [ -z "$src" ]; then continue; fi
  case "$src" in \#*) continue ;; esac
  check_rel "$src" 'src' "行: $src" || exit 1
  check_rel "$dst" 'dst' "行: $src" || exit 1
  checked=$((checked + 1))
  S="$ROOT/$src"
  D="$AGENT_DIR/$dst"
  if [ ! -f "$S" ]; then
    printf 'DRIFT: 真源缺失 %q\n' "$src" >&2
    drift=1
    continue
  fi
  if [ ! -f "$D" ]; then
    printf 'DRIFT: 全局副本缺失 %q\n' "$dst" >&2
    drift=1
    continue
  fi
  if ! cmp -s "$S" "$D"; then
    printf 'DRIFT: %s ≠ %s\n' "$dst" "$src"
    diff -u "$D" "$S" | head -12 || true
    drift=1
  fi
done <"$MAP"

[ "$checked" -gt 0 ] || {
  printf 'ERROR: 映射表无有效条目 → fail-closed\n' >&2
  exit 1
}
if [ "$drift" -eq 0 ]; then
  printf '标准漂移检查: OK（%s 个文件与真源一致）\n' "$checked"
  exit 0
fi
printf '标准漂移检查: FAILED —— 运行 scripts/sync-standard.sh 同步\n' >&2
exit 1
