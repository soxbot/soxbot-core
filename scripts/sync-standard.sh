#!/usr/bin/env bash
# ============================================================================
# sync-standard.sh —— 由仓库真源**单向**生成全局标准副本（仓库 → 全局）。
#
#   · 全局侧禁止手工编辑（由 scripts/check-standard-drift.sh 检出）
#   · 写盘前自动备份到 $AGENT_DIR/.standard-backup-<ts>/
#   · 生成物溯源写入 $AGENT_DIR/.standard-version：
#       repo_head + 各文件**提交对象**（HEAD:<path>）的 sha256 + allow_dirty
#     ★ 溯源必须来自**提交对象**而非工作区文件：工作区可能含未提交改动，
#       若按工作区取哈希，清单会声称一个实际不存在的来源（S6/F3 实例）。
#
# 用法: sync-standard.sh [--dry-run] [--allow-dirty]
#   --dry-run       只打印将变更的文件；不写盘、不建备份
#   --allow-dirty   允许真源存在未提交改动（此时生成物**无提交级溯源**；
#                   清单记 allow_dirty=1 并告警）
#
# fail-closed：映射表缺失/无有效条目/条目缺目标字段/真源缺失/
#              真源不在 HEAD/真源有未提交改动（默认）→ 非零退出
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

ts="$(date +%Y%m%d-%H%M%S)"
backup="$AGENT_DIR/.standard-backup-$ts"
changed=0
total=0
dirty_seen=0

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
  total=$((total + 1))
  S="$ROOT/$src"
  D="$AGENT_DIR/$dst"
  [ -f "$S" ] || {
    printf 'ERROR: 真源缺失 %q\n' "$src" >&2
    exit 1
  }

  # 提交级溯源（F3）：真源必须存在于 HEAD，且默认不得有未提交改动
  if ! git -C "$ROOT" cat-file -e "HEAD:$src" 2>/dev/null; then
    printf 'ERROR: 真源不在 HEAD 中（未提交或未跟踪）→ 生成物无法溯源: %q\n' "$src" >&2
    exit 1
  fi
  if ! git -C "$ROOT" diff --quiet HEAD -- "$src" 2>/dev/null; then
    if [ "$ALLOW_DIRTY" -eq 0 ]; then
      printf 'ERROR: 真源有未提交改动 → 生成物无提交级溯源: %q（确需时用 --allow-dirty）\n' "$src" >&2
      exit 1
    fi
    dirty_seen=1
  fi

  if [ -f "$D" ] && cmp -s "$S" "$D"; then continue; fi
  changed=$((changed + 1))
  printf '  ~ %s\n' "$dst"
  if [ "$DRY" -eq 0 ]; then
    mkdir -p "$(dirname "$D")"
    if [ -f "$D" ]; then
      mkdir -p "$backup/$(dirname "$dst")"
      cp "$D" "$backup/$dst"
    fi
    cp "$S" "$D"
  fi
done <"$MAP"

[ "$total" -gt 0 ] || {
  printf 'ERROR: 映射表无有效条目 → fail-closed\n' >&2
  exit 1
}

if [ "$changed" -eq 0 ]; then
  printf '无变更（全局标准已与真源一致，共 %s 个文件）\n' "$total"
  exit 0
fi
if [ "$DRY" -eq 1 ]; then
  printf '[dry-run] 待变更 %s/%s 个文件；未写盘\n' "$changed" "$total"
  exit 0
fi

{
  printf '# 由 scripts/sync-standard.sh 生成，供溯源；勿手工编辑。\n'
  printf 'repo_head=%s\n' "$(git -C "$ROOT" rev-parse HEAD)"
  printf 'synced_at=%s\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)"
  printf 'backup_dir=%s\n' "$backup"
  printf 'allow_dirty=%s\n' "$ALLOW_DIRTY"
  while IFS=$'\t' read -r src dst; do
    src="${src%$'\r'}"
    dst="${dst:-}"
    dst="${dst%$'\r'}"
    [ -z "$src" ] && continue
    case "$src" in \#*) continue ;; esac
    printf 'file\t%s\t%s\n' "$dst" "$(git -C "$ROOT" show "HEAD:$src" | shasum -a 256 | awk '{print $1}')"
  done <"$MAP"
} >"$AGENT_DIR/.standard-version"

printf '已同步 %s/%s 个文件；备份: %s\n' "$changed" "$total" "$backup"
if [ "$dirty_seen" -eq 1 ]; then
  printf '警告: 真源含未提交改动（--allow-dirty）→ 生成物溯源可能不准确\n' >&2
fi
