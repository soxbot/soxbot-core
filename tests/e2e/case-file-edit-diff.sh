#!/usr/bin/env bash
# e2e 用例：真实委托——读文件 + 改一个小文件 + 跑一个命令，**目标文件 diff 断言**。
#   （AC-10/§4.11 委托形态的 e2e 版；冒烟脚本的五断言包装见 scripts/smoke.sh --real）
#   真云执行：需 SOXBOT_API_KEY；SOXBOT_HOME 隔离；由 scripts/e2e.sh --real 聚合。
set -u -o pipefail
ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
BIN="${ROOT_DIR}/target/debug/soxbot"

[ -n "${SOXBOT_API_KEY:-}" ] || { printf 'file-edit-diff: SOXBOT_API_KEY 未设置\n'; exit 3; }
[ -x "${BIN}" ] || cargo build -q -p soxbot-cli

tmp="$(mktemp -d)"; trap 'rm -rf "${tmp}"' EXIT
export SOXBOT_HOME="${tmp}/home"; mkdir -p "${SOXBOT_HOME}"

printf 'line1: E2E-PLACEHOLDER\nline2: 保持不动\n' > "${tmp}/target.txt"

"${BIN}" --init || { printf 'file-edit-diff: --init 失败\n'; exit 1; }
printf '[file-edit-diff] 以 -a（显式 auto-approve，§4.12）运行；不使用管道应答\n'

out="$(cd "${tmp}" && "${BIN}" -p "读取 target.txt，把 E2E-PLACEHOLDER 替换为 E2E-EDITED，运行 cat target.txt 验证，然后报告。" -a)"
rc=$?

# E2E_ASSERT_FILE_DIFF：目标文件 diff 命中预期（替换生效 + 无损其余行）
if [ "${rc}" -eq 0 ] \
   && grep -q 'E2E-EDITED' "${tmp}/target.txt" \
   && ! grep -q 'E2E-PLACEHOLDER' "${tmp}/target.txt" \
   && grep -q 'line2: 保持不动' "${tmp}/target.txt" \
   && printf '%s' "${out}" | grep -q '① 结论：'; then
  printf '  E2E_ASSERT_FILE_DIFF ✓（目标文件 diff 命中预期 + 契约在位）\n'
  exit 0
fi
printf '  E2E_ASSERT_FILE_DIFF ✗（rc=%s）\n%s\n' "${rc}" "${out}"
exit 1
