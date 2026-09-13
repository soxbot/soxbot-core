#!/usr/bin/env bash
# ============================================================================
# check-standard-drift.sh —— 检查全局标准副本是否与仓库真源**逐字节**一致。
#   有漂移 → **非零退出**（fail-closed）。
#
# 详见 docs/agents/standard-sync.md（真源与生成物的关系）。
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

drift=0
checked=0
while IFS=$'\t' read -r src dst; do
  src="${src%$'\r'}"
  dst="${dst:-}"
  dst="${dst%$'\r'}"
  [ -z "$src" ] && continue
  case "$src" in \#*) continue ;; esac
  if [ -z "$dst" ]; then
    printf 'ERROR: 映射行缺少目标字段（TAB 分隔）: %q\n' "$src" >&2
    exit 1
  fi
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
