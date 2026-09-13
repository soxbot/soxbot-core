#!/usr/bin/env bash
# 由仓库真源**单向**生成全局标准副本（仓库 → 全局）。全局侧禁止手工编辑。
# 用法: sync-standard.sh [--dry-run]
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
AGENT_DIR="${PI_AGENT_DIR:-$HOME/.pi/agent}"
MAP="${STANDARD_MAP:-$ROOT/scripts/standard-map.txt}"
DRY=0
case "${1:-}" in --dry-run) DRY=1 ;; "") ;; *)
  echo "用法: $0 [--dry-run]" >&2
  exit 2
  ;;
esac

[[ -f "$MAP" ]] || {
  echo "ERROR: 缺少映射表 $MAP" >&2
  exit 1
}
[[ -d "$AGENT_DIR" ]] || {
  echo "ERROR: 全局目录不存在 $AGENT_DIR" >&2
  exit 1
}

ts="$(date +%Y%m%d-%H%M%S)"
backup="$AGENT_DIR/.standard-backup-$ts"
changed=0
total=0

while IFS=$'\t' read -r src dst; do
  src="${src%$'\r'}"
  dst="${dst:-}"
  dst="${dst%$'\r'}"
  [[ -z "$src" || "$src" == \#* ]] && continue
  [[ -z "$dst" ]] && {
    echo "ERROR: 映射行缺少目标: $src" >&2
    exit 1
  }
  S="$ROOT/$src"
  D="$AGENT_DIR/$dst"
  total=$((total + 1))
  [[ -f "$S" ]] || {
    echo "ERROR: 真源缺失 $src" >&2
    exit 1
  }
  if [[ -f "$D" ]] && cmp -s "$S" "$D"; then continue; fi
  changed=$((changed + 1))
  echo "  ~ $dst"
  if [[ $DRY -eq 0 ]]; then
    mkdir -p "$(dirname "$D")"
    if [[ -f "$D" ]]; then
      mkdir -p "$backup/$(dirname "$dst")"
      cp "$D" "$backup/$dst"
    fi
    cp "$S" "$D"
  fi
done <"$MAP"

[[ $total -gt 0 ]] || {
  echo "ERROR: 映射表为空" >&2
  exit 1
}
if [[ $changed -eq 0 ]]; then
  echo "无变更（全局标准已与真源一致，共 $total 个文件）"
  exit 0
fi
if [[ $DRY -eq 1 ]]; then
  echo "[dry-run] 待变更 $changed/$total 个文件；未写盘"
  exit 0
fi

{
  echo "# 由 scripts/sync-standard.sh 生成，供溯源；勿手工编辑。"
  echo "repo_head=$(git -C "$ROOT" rev-parse HEAD 2>/dev/null || echo unknown)"
  echo "synced_at=$(date -u +%Y-%m-%dT%H:%M:%SZ)"
  echo "backup_dir=$backup"
  while IFS=$'\t' read -r src dst; do
    src="${src%$'\r'}"
    dst="${dst:-}"
    dst="${dst%$'\r'}"
    [[ -z "$src" || "$src" == \#* ]] && continue
    printf 'file\t%s\t%s\n' "$dst" "$(shasum -a 256 "$ROOT/$src" | awk '{print $1}')"
  done <"$MAP"
} >"$AGENT_DIR/.standard-version"

echo "已同步 $changed/$total 个文件；备份: $backup"
