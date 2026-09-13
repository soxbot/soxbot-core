#!/usr/bin/env bash
# 检查全局标准副本是否与仓库真源一致。有漂移则**非零退出**（fail-closed）。
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
AGENT_DIR="${PI_AGENT_DIR:-$HOME/.pi/agent}"
MAP="${STANDARD_MAP:-$ROOT/scripts/standard-map.txt}"

[[ -f "$MAP" ]] || {
  echo "ERROR: 缺少映射表 $MAP" >&2
  exit 1
}
[[ -d "$AGENT_DIR" ]] || {
  echo "DRIFT: 全局目录不存在 $AGENT_DIR" >&2
  exit 1
}

drift=0
checked=0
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
  checked=$((checked + 1))
  [[ -f "$S" ]] || {
    echo "DRIFT: 真源缺失 $src" >&2
    drift=1
    continue
  }
  [[ -f "$D" ]] || {
    echo "DRIFT: 全局副本缺失 $dst" >&2
    drift=1
    continue
  }
  if ! cmp -s "$S" "$D"; then
    echo "DRIFT: $dst ≠ $src"
    diff -u "$D" "$S" | head -12 || true
    drift=1
  fi
done <"$MAP"

[[ $checked -gt 0 ]] || {
  echo "ERROR: 映射表为空" >&2
  exit 1
}
if [[ $drift -eq 0 ]]; then
  echo "标准漂移检查: OK（$checked 个文件与真源一致）"
  exit 0
fi
echo "标准漂移检查: FAILED —— 运行 scripts/sync-standard.sh 同步" >&2
exit 1
