#!/usr/bin/env bash
# e2e 用例：TC-AC7-2「--init 后直接启动并对话」（Epic §4.11 可用判据）。
#   判据：--init 后**按生成配置**直接完成一次最小对话（defaultModel），无需手工编辑。
#   真云执行：需 SOXBOT_API_KEY；SOXBOT_HOME 隔离；由 scripts/e2e.sh --real 聚合。
set -u -o pipefail
ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
BIN="${ROOT_DIR}/target/debug/soxbot"

[ -n "${SOXBOT_API_KEY:-}" ] || { printf 'tc-ac7-2: SOXBOT_API_KEY 未设置\n'; exit 3; }
[ -x "${BIN}" ] || cargo build -q -p soxbot-cli

tmp="$(mktemp -d)"; trap 'rm -rf "${tmp}"' EXIT
export SOXBOT_HOME="${tmp}/home"; mkdir -p "${SOXBOT_HOME}"

"${BIN}" --init || { printf 'tc-ac7-2: --init 失败\n'; exit 1; }
printf '[tc-ac7-2] 以生成配置直接启动（无手工编辑）；-a 显式声明备用（本用例无 bash 依赖）\n'

out="$(cd "${tmp}" && "${BIN}" -p "请只回复两个字：就绪")"
rc=$?
# 判据：退出码 0 + stdout 非空（裁定 C：框架块已移除，成功轮 stdout = 模型正文）
if [ "${rc}" -eq 0 ] && printf '%s' "${out}" | grep -q .; then
  printf '  TC-AC7-2 ✓（--init 后直接对话成功，无需手工编辑）\n'
  exit 0
fi
printf '  TC-AC7-2 ✗（rc=%s）\n%s\n' "${rc}" "${out}"
exit 1
