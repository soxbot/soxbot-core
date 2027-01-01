#!/usr/bin/env bash
# ============================================================================
# check-eval-thresholds.sh —— AC-5 阈值登记时间戳机械断言（#204）
#
# 【为什么】`evals/thresholds.json` 的 notes 与设计定稿 §5 都写着：
#   「修改本文件 = 阈值变更 ⇒ 数据文件必须重新采集（check-eval-thresholds.sh 机械断言
#     registered_at 早于数据 mtime）」。
#   `evals/src/main.rs` 的 grade 里也有同一条判据（双保险），但注释同样写着
#   「脚本面另有机械断言」。**实测：这个脚本此前并不存在**（三处引用同一处缺失）。
#
# 判据（fail-closed）：
#   ① 登记文件存在且 `registered_at` 可解析（RFC3339）；
#   ② 对每个**数据文件**（`evals/batch-run/**/input.json`），其 mtime 必须**晚于**
#      `registered_at`（阈值先登记、数据后采）。
#      —— 违反 ⇒ 该数据文件是用旧阈值判的 ⇒ 必须重新采数。
#
# 用法：bash scripts/check-eval-thresholds.sh [--self-test]
# 退出码：0 = 全绿；1 = 断言失败；2 = 前置不满足。
# bash 兼容性：仅 bash 3.2 可用特性（macOS /bin/bash）；全量 ${VAR}（locale 门禁）。
# ============================================================================
set -u -o pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
cd "${ROOT_DIR}" || exit 2

SELF_TEST=0
[ "${1:-}" = "--self-test" ] && SELF_TEST=1

TH="evals/thresholds.json"
[ -f "${TH}" ] || {
  printf 'check-eval-thresholds: ERROR 缺 %s\n' "${TH}" >&2
  exit 2
}

# 取 registered_at（python3 解析 ISO8601 ⇒ epoch；无 python3 ⇒ fail-closed）
reg_at() {
  python3 - "$1" <<'PY' 2>/dev/null
import json, sys, datetime
with open(sys.argv[1]) as f:
    d = json.load(f)
s = d.get("registered_at", "")
if not s:
    sys.exit(1)
try:
    dt = datetime.datetime.fromisoformat(s.replace("Z", "+00:00"))
except Exception:
    sys.exit(1)
print(int(dt.timestamp()))
PY
}

REG_EPOCH="$(reg_at "${TH}")" || {
  printf 'check-eval-thresholds: ERROR %s 的 registered_at 不可解析\n' "${TH}" >&2
  exit 2
}

check_one() { # $1=thresholds 文件 $2=数据文件
  local th="$1" data="$2" reg mtime
  reg="$(reg_at "${th}")" || return 2
  mtime="$(python3 -c 'import os,sys; print(int(os.stat(sys.argv[1]).st_mtime))' "${data}" 2>/dev/null)" || return 2
  if [ "${mtime}" -le "${reg}" ]; then
    printf 'check-eval-thresholds: FAIL %s 的 mtime(%s) 不晚于 registered_at(%s) ⇒ 阈值改了必须重新采数\n' \
      "${data}" "${mtime}" "${reg}" >&2
    return 1
  fi
  return 0
}

if [ "${SELF_TEST}" = "1" ]; then
  # 反假自测（双向）：造两个临时文件，一好一坏，断言判据有鉴别力。
  td="$(mktemp -d)" || exit 2
  trap 'rm -rf "${td}"' EXIT
  printf '{"registered_at":"2020-01-01T00:00:00+00:00","thresholds":{}}\n' > "${td}/th.json"
  printf '{}\n' > "${td}/good.json"
  printf '{}\n' > "${td}/bad.json"
  touch -t 202001010000 "${td}/bad.json"   # 早于 registered_at ⇒ 坏
  rc=0
  check_one "${td}/th.json" "${td}/good.json" || { printf '[FAIL] self-test 正向：好数据被误判\n'; rc=1; }
  if check_one "${td}/th.json" "${td}/bad.json" >/dev/null 2>&1; then
    printf '[FAIL] self-test 反向：坏数据未被检出（判据恒真）\n'; rc=1
  else
    printf '[PASS] self-test 反向：坏数据被检出（判据非恒真）\n'
  fi
  if [ "${rc}" -eq 0 ]; then
    printf 'CHECK-EVAL-THRESHOLDS SELF-TEST passed=2 failed=0\n'
  fi
  exit "${rc}"
fi

N=0
BAD=0
while IFS= read -r f; do
  [ -n "${f}" ] || continue
  N=$((N + 1))
  if ! check_one "${TH}" "${f}"; then
    BAD=$((BAD + 1))
  fi
done <<EOF
$(find evals/batch-run -name 'input.json' -not -path '*/target/*' 2>/dev/null | sort)
EOF

if [ "${N}" -eq 0 ]; then
  printf 'check-eval-thresholds: ERROR 找不到数据文件（evals/batch-run/**/input.json）⇒ fail-closed\n' >&2
  exit 2
fi

printf 'check-eval-thresholds: 数据文件 %s 个，时间戳违规 %s 个（registered_at 须早于数据 mtime）\n' \
  "${N}" "${BAD}"
[ "${BAD}" -eq 0 ] || exit 1
printf '[PASS] check-eval-thresholds\n'
exit 0
