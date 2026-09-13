#!/usr/bin/env bash
# ============================================================================
# sync-standard.sh —— 由仓库真源**单向**生成全局标准副本（仓库 → 全局）。
#
# 安全与正确性保证（S7 findings 已并入）：
#   · 映射路径校验：拒绝**绝对路径**、任何 **".." 分量**、含 **TAB/换行**的值
#     （防 `dst=../x` 写穿全局目录，防第三列 TAB 吸收逃逸）——S7/B1(blocker)
#   · **两遍式**：先全量校验、再统一备份+拷贝+写清单；任一条目非法即**在写盘前**退出
#     （旧实现边校验边写，会留下混合中间态）——S7/M2
#   · 备份目录含 `$$`，同秒多次同步不再互相覆盖；`.standard-version` 一并备份 —— S7/m1
#   · 拒绝**符号链接**真源（清单哈希会与实际拷贝内容不符）—— S7/m2
#   · 溯源写入 $AGENT_DIR/.standard-version：repo_head + 各文件**提交对象**
#     (HEAD:<path>) 的 sha256 + allow_dirty
#     ★ 必须来自**提交对象**而非工作区：否则清单会声称一个实际不存在的来源 —— S6/F3
#   · 映射**末行无换行**也必须被处理（`read ... || [ -n "$src" ]`）—— S7/M1
#
# 用法: sync-standard.sh [--dry-run] [--allow-dirty]
#   --dry-run       只列出将变更的文件；不写盘、不建备份
#   --allow-dirty   允许真源存在未提交改动（生成物**无提交级溯源**；清单记
#                   allow_dirty=1 并在 stderr 告警）
#
# fail-closed：映射表缺失/无有效条目/条目非法/真源缺失/真源不在 HEAD/真源为符号链接/
#              真源有未提交改动（默认）→ 非零退出
# bash 兼容性：只用 bash 3.2 可用特性（macOS /bin/bash）。
# ============================================================================
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
AGENT_DIR="${PI_AGENT_DIR:-$HOME/.pi/agent}"
MAP="${STANDARD_MAP:-$ROOT/scripts/standard-map.txt}"

DRY=0
ALLOW_DIRTY=0
for arg in "$@"; do
  case "$arg" in
  --dry-run) DRY=1 ;;
  --allow-dirty) ALLOW_DIRTY=1 ;;
  *)
    printf '用法: %s [--dry-run] [--allow-dirty]\n' "$0" >&2
    exit 2
    ;;
  esac
done

[ -f "$MAP" ] || {
  printf 'ERROR: 缺少映射表 %q\n' "$MAP" >&2
  exit 1
}
[ -d "$AGENT_DIR" ] || {
  printf 'ERROR: 全局目录不存在 %q\n' "$AGENT_DIR" >&2
  exit 1
}

TAB=$'\t'

# 映射值安全校验：不可逃逸 $AGENT_DIR / $ROOT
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

TODO="$(mktemp)" || {
  printf 'ERROR: mktemp 失败\n' >&2
  exit 1
}
CHANGED="$(mktemp)" || {
  printf 'ERROR: mktemp 失败\n' >&2
  exit 1
}
trap 'rm -f "$TODO" "$CHANGED"' EXIT

# ---------------------------------------------------------------- 第一遍：全量校验
total=0
while IFS="$TAB" read -r src dst || [ -n "${src:-}" ]; do
  src="${src%$'\r'}"
  dst="${dst:-}"
  dst="${dst%$'\r'}"
  if [ -z "$src" ]; then continue; fi
  case "$src" in \#*) continue ;; esac
  check_rel "$src" 'src' "行: $src" || exit 1
  check_rel "$dst" 'dst' "行: $src" || exit 1
  S="$ROOT/$src"
  [ -f "$S" ] || {
    printf 'ERROR: 真源缺失 %q\n' "$src" >&2
    exit 1
  }
  git -C "$ROOT" cat-file -e "HEAD:$src" 2>/dev/null || {
    printf 'ERROR: 真源不在 HEAD 中（未提交或未跟踪）→ 生成物无法溯源: %q\n' "$src" >&2
    exit 1
  }
  mode="$(git -C "$ROOT" ls-files -s -- "$src" | awk '{print $1}')"
  if [ "$mode" = "120000" ]; then
    printf 'ERROR: 真源是符号链接 → 清单哈希与实际内容不符，拒绝同步: %q\n' "$src" >&2
    exit 1
  fi
  total=$((total + 1))
  printf '%s\t%s\n' "$src" "$dst" >>"$TODO"
done <"$MAP"

[ "$total" -gt 0 ] || {
  printf 'ERROR: 映射表无有效条目 → fail-closed\n' >&2
  exit 1
}

# ---------------------------------------------------- 第二遍：脏源检查 + 变更判定
changed=0
dirty_seen=0
while IFS="$TAB" read -r src dst; do
  if [ -z "$src" ]; then continue; fi
  S="$ROOT/$src"
  D="$AGENT_DIR/$dst"
  if ! git -C "$ROOT" diff --quiet HEAD -- "$src" 2>/dev/null; then
    if [ "$ALLOW_DIRTY" -eq 0 ]; then
      printf 'ERROR: 真源有未提交改动 → 生成物无提交级溯源: %q（确需时用 --allow-dirty）\n' "$src" >&2
      exit 1
    fi
    dirty_seen=1
  fi
  if [ -f "$D" ] && cmp -s "$S" "$D"; then continue; fi
  changed=$((changed + 1))
  printf '%s\t%s\n' "$src" "$dst" >>"$CHANGED"
done <"$TODO"

# ---------------------------------------------------------------- 报告 / 提前退出
if [ "$changed" -eq 0 ]; then
  printf '无变更（全局标准已与真源一致，共 %s 个文件）\n' "$total"
  exit 0
fi

if [ "$DRY" -eq 1 ]; then
  while IFS="$TAB" read -r src dst; do
    if [ -n "$src" ]; then printf '  ~ %s\n' "$dst"; fi
  done <"$CHANGED"
  printf '[dry-run] 待变更 %s/%s 个文件；未写盘\n' "$changed" "$total"
  exit 0
fi

# ---------------------------------------------------------------- 备份（先全部备份）
ts="$(date +%Y%m%d-%H%M%S)"
backup="$AGENT_DIR/.standard-backup-$ts-$$"
while IFS="$TAB" read -r src dst; do
  if [ -z "$src" ]; then continue; fi
  D="$AGENT_DIR/$dst"
  if [ -f "$D" ]; then
    mkdir -p "$backup/$(dirname "$dst")"
    cp "$D" "$backup/$dst"
  fi
done <"$CHANGED"
if [ -f "$AGENT_DIR/.standard-version" ]; then
  mkdir -p "$backup"
  cp "$AGENT_DIR/.standard-version" "$backup/.standard-version"
fi

# ---------------------------------------------------------------- 拷贝
while IFS="$TAB" read -r src dst; do
  if [ -z "$src" ]; then continue; fi
  S="$ROOT/$src"
  D="$AGENT_DIR/$dst"
  mkdir -p "$(dirname "$D")"
  cp "$S" "$D"
  printf '  ~ %s\n' "$dst"
done <"$CHANGED"

# ---------------------------------------------------------------- 溯源清单
{
  printf '# 由 scripts/sync-standard.sh 生成，供溯源；勿手工编辑。\n'
  printf 'repo_head=%s\n' "$(git -C "$ROOT" rev-parse HEAD)"
  printf 'synced_at=%s\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)"
  printf 'backup_dir=%s\n' "$backup"
  printf 'allow_dirty=%s\n' "$ALLOW_DIRTY"
  printf 'working_tree_dirty=%s\n' "$dirty_seen"
  while IFS="$TAB" read -r src dst; do
    if [ -z "$src" ]; then continue; fi
    printf 'file\t%s\t%s\n' "$dst" "$(git -C "$ROOT" show "HEAD:$src" | shasum -a 256 | awk '{print $1}')"
  done <"$TODO"
} >"$AGENT_DIR/.standard-version"

printf '已同步 %s/%s 个文件；备份: %s\n' "$changed" "$total" "$backup"
if [ "$dirty_seen" -eq 1 ]; then
  printf '警告: 真源含未提交改动（--allow-dirty）→ 生成物溯源可能不准确\n' >&2
fi
