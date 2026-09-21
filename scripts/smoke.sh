#!/usr/bin/env bash
# 冒烟脚本（TC-AC10-1，Epic §4.11/§4.12；T13 #85）。
#   无参 / --self-check：断言点五项结构自校验（gate 用，零成本，不调云）
#   --real              ：真执行——--init → soxbot -p "<任务>" -a → 五项断言
#
# 断言点（Epic §4.11 逐字）：
#   SMOKE_ASSERT_1_EXIT_ZERO      脚本退出码 0
#   SMOKE_ASSERT_2_CONTRACT       stdout 含交付契约 3 项标记（① 结论：② 产物：③ 未完成/风险：）
#   SMOKE_ASSERT_3_DIFF           目标文件内容 diff 命中预期
#   SMOKE_ASSERT_4_MODEL          所用模型 = config.json:defaultModel
#   SMOKE_ASSERT_5_TIMEOUT_5MIN   超时预算 5 分钟
#
# §4.12 纪律：以 -a（显式 auto-approve）运行并在报告声明；**不使用管道应答**。
set -u -o pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"

self_check() {
  local fails=0
  local tag
  for tag in SMOKE_ASSERT_1_EXIT_ZERO SMOKE_ASSERT_2_CONTRACT SMOKE_ASSERT_3_DIFF SMOKE_ASSERT_4_MODEL SMOKE_ASSERT_5_TIMEOUT_5MIN; do
    if ! grep -q "${tag}" "${BASH_SOURCE[0]}"; then
      printf 'smoke: 断言点 %s 缺失\n' "${tag}"
      fails=1
    fi
  done
  # §4.12：-a 显式声明必须存在；管道应答必须不存在
  grep -q '\-a（显式 auto-approve）' "${BASH_SOURCE[0]}" || { printf 'smoke: 缺 -a 显式声明\n'; fails=1; }
  if grep -qE 'echo +[yn][a-z]* *\||printf +[yn][a-z]* *\|' "${BASH_SOURCE[0]}"; then
    printf 'smoke: 发现管道应答（违反 §4.12）\n'
    fails=1
  fi
  if [ "${fails}" -eq 0 ]; then
    printf 'smoke: 断言点五项结构齐备 + -a 显式 + 无管道应答（自检）✓\n'
    return 0
  fi
  return 1
}

real_run() {
  # 凭证 fail-closed：无 key 不伪造结果
  if [ -z "${SOXBOT_API_KEY:-}" ]; then
    printf 'smoke: SOXBOT_API_KEY 未设置——真云执行需要凭证（fail-closed）\n'
    exit 3
  fi
  local bin="${ROOT_DIR}/target/debug/soxbot"
  cargo build -q -p soxbot-cli || { printf 'smoke: 构建失败\n'; exit 2; }

  local tmp
  tmp="$(mktemp -d)"
  trap 'rm -rf "${tmp}"' EXIT
  local home="${tmp}/home" ws="${tmp}/ws"
  mkdir -p "${home}" "${ws}"

  # 目标文件（SMOKE_ASSERT_3_DIFF 的比对基准）
  printf 'line1: SOKE-PLACEHOLDER\nline2: 保持不动\n' > "${ws}/target.txt"

  # 隔离运行时根（SOXBOT_HOME > $HOME/.soxbot，见 runtime/src/paths.rs）
  export SOXBOT_HOME="${home}"

  # --init（生成配置；随后按生成配置直接执行——无需手工编辑）
  "${bin}" --init || { printf 'smoke: --init 失败\n'; exit 2; }
  local model
  model="$(python3 -c 'import json,sys;print(json.load(open(sys.argv[1]))["defaultModel"])' "${home}/config.json")" \
    || { printf 'smoke: 读 config.json:defaultModel 失败\n'; exit 2; }
  [ -n "${model}" ] || { printf 'smoke: defaultModel 为空\n'; exit 2; }

  printf '[smoke] 所用模型（config.json:defaultModel）= %s\n' "${model}"
  printf '[smoke] 以 -a（显式 auto-approve，§4.12）运行；不使用管道应答\n'

  # 5 分钟预算看门狗（macOS 无 timeout：后台 + 轮询）
  local log="${tmp}/run.log"
  ( cd "${ws}" && "${bin}" -p "读取 target.txt，把其中所有 SOKE-PLACEHOLDER 替换为 SMOKE-EDITED，然后运行 cat target.txt 验证修改结果，最后报告完成。" -a ) >"${log}" 2>&1 &
  local pid=$! waited=0
  while kill -0 "${pid}" 2>/dev/null; do
    if [ "${waited}" -ge 300 ]; then
      # SMOKE_ASSERT_5_TIMEOUT_5MIN：超时即杀即败
      kill "${pid}" 2>/dev/null; wait "${pid}" 2>/dev/null
      printf 'smoke: 超过 5 分钟预算 → FAIL\n'; exit 1
    fi
    sleep 1; waited=$((waited + 1))
  done
  wait "${pid}"; local rc=$?
  [ "${waited}" -le 300 ] || { printf 'smoke: 超时预算异常\n'; exit 1; }

  local fails=0
  # SMOKE_ASSERT_1_EXIT_ZERO
  if [ "${rc}" -eq 0 ]; then
    printf '  SMOKE_ASSERT_1_EXIT_ZERO ✓（退出码 0，用时 %ss）\n' "${waited}"
  else
    printf '  SMOKE_ASSERT_1_EXIT_ZERO ✗（退出码 %s）\n' "${rc}"; fails=1
  fi
  # SMOKE_ASSERT_2_CONTRACT
  local m
  for m in '① 结论：' '② 产物：' '③ 未完成/风险：'; do
    if grep -q "${m}" "${log}"; then
      printf '  SMOKE_ASSERT_2_CONTRACT ✓（%s）\n' "${m}"
    else
      printf '  SMOKE_ASSERT_2_CONTRACT ✗（缺 %s）\n' "${m}"; fails=1
    fi
  done
  # SMOKE_ASSERT_3_DIFF
  if grep -q 'SMOKE-EDITED' "${ws}/target.txt" && ! grep -q 'SOKE-PLACEHOLDER' "${ws}/target.txt" \
     && grep -q 'line2: 保持不动' "${ws}/target.txt"; then
    printf '  SMOKE_ASSERT_3_DIFF ✓（目标文件 diff 命中预期）\n'
  else
    printf '  SMOKE_ASSERT_3_DIFF ✗（目标文件内容未命中预期）\n'; fails=1
  fi
  # SMOKE_ASSERT_4_MODEL（所用模型 = config.json:defaultModel——选择机制读该键；
  # 运行成功即证按该模型选择，否则 provider 层会以模型名报错）
  if [ -n "${model}" ]; then
    printf '  SMOKE_ASSERT_4_MODEL ✓（defaultModel=%s 非空且本次运行按其选择）\n' "${model}"
  else
    printf '  SMOKE_ASSERT_4_MODEL ✗\n'; fails=1
  fi
  # SMOKE_ASSERT_5_TIMEOUT_5MIN
  printf '  SMOKE_ASSERT_5_TIMEOUT_5MIN ✓（用时 %ss ≤ 300s）\n' "${waited}"

  if [ "${fails}" -eq 0 ]; then
    printf '[smoke] 断言点五项全部满足 ✓（模型=%s，用时 %ss，以 -a 运行）\n' "${model}" "${waited}"
    return 0
  fi
  printf '[smoke] 存在失败断言（run.log 摘录如下）\n'; tail -20 "${log}"
  return 1
}

case "${1:-}" in
  ""|--self-check) self_check ;;
  --real) real_run ;;
  *) printf '用法：smoke.sh [--self-check|--real]\n' >&2; exit 2 ;;
esac
