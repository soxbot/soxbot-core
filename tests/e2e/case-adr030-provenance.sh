#!/usr/bin/env bash
# e2e 验证：ADR-030 上下文来源标注（工具输出包边界）。
#
# 场景：启动真实 soxbot（-p 非交互 + -a 自动批准）+ mock tool-call provider。
#   第 1 请求：user 消息 → mock 回 bash tool_call（echo ADR30_INJECT_PAYLOAD）。
#   soxbot 执行 bash，输出 ADR30_INJECT_PAYLOAD。
#   第 2 请求：soxbot 把工具结果作为 Role::Tool 消息发回 → mock 回文本完成。
#   断言：第 2 请求 body 含 ADR-030 边界哨兵 + 原文；第 1 请求不含边界（指令通道不误伤）。
#
# 可重复、幂等：临时 HOME（mktemp -d）+ 随机端口 + cleanup trap；无真实 LLM、不烧 token。
set -u -o pipefail
ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
BIN="${ROOT_DIR}/target/debug/soxbot"
MOCK="${ROOT_DIR}/tests/e2e/mock-tool-call.py"

PORT=""; MOCK_PID=""; TMPHOME=""; BODYDIR=""
cleanup() {
  [ -n "${MOCK_PID}" ] && kill "${MOCK_PID}" 2>/dev/null
  [ -n "${TMPHOME}" ] && rm -rf "${TMPHOME}"
  [ -n "${BODYDIR}" ] && rm -rf "${BODYDIR}"
}
trap cleanup EXIT

# 构建保证 binary 最新（含 ADR-030 改动）。
[ -x "${BIN}" ] || cargo build -q -p soxbot-cli || { printf 'adr030: 构建失败\n'; exit 2; }

PORT=$((20000 + RANDOM % 20000))
BODYDIR=$(mktemp -d /tmp/adr030-body-XXXX)
python3 "${MOCK}" "${PORT}" "${BODYDIR}" > /tmp/adr030-mock.log 2>&1 &
MOCK_PID=$!
for _ in $(seq 1 50); do
  grep -q READY /tmp/adr030-mock.log 2>/dev/null && break
  sleep 0.1
done
grep -q READY /tmp/adr030-mock.log || { printf 'adr030: mock 启动失败\n'; cat /tmp/adr030-mock.log; exit 2; }

TMPHOME=$(mktemp -d /tmp/adr030-home-XXXX)
mkdir -p "${TMPHOME}/sessions" "${TMPHOME}/logs"
cat > "${TMPHOME}/config.json" <<CFG
{"schema_version":1,"defaultProvider":"mock","defaultModel":"m1","defaultThinkingLevel":"off","sessionDir":"${TMPHOME}/sessions","approval":{"mode":"ask"},"concurrency":{"max_concurrent_runs":1,"per_session_max":1,"queue_policy":"fifo"},"logging":{"level":"info","dir":"${TMPHOME}/logs"}}
CFG
cat > "${TMPHOME}/models.json" <<MODELS
{"providers":{"mock":{"api":"openai-completions","baseUrl":"http://127.0.0.1:${PORT}","models":{"m1":{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}
MODELS

# 启动 soxbot：-p 非交互 + -a 自动批准 bash 工具调用。
SOXBOT_HOME="${TMPHOME}" "${BIN}" -p "执行 echo 命令" -a \
  > /tmp/adr030-out.txt 2> /tmp/adr030-err.txt
RC=$?

printf 'soxbot 退出码=%s\n' "${RC}"

BODY1="${BODYDIR}/req-1.body"
BODY2="${BODYDIR}/req-2.body"

if [ ! -f "${BODY2}" ]; then
  printf 'FAIL: 第 2 请求 body 未找到（%s）——工具结果未上 wire？\n' "${BODY2}"
  printf '--- mock log ---\n'; cat /tmp/adr030-mock.log
  printf '--- soxbot stderr ---\n'; cat /tmp/adr030-err.txt
  printf '--- soxbot stdout ---\n'; cat /tmp/adr030-out.txt
  exit 1
fi

PASS=1

# 正向：第 2 请求（工具结果，Role::Tool）含边界头/尾 + 原文。
grep -q '工具输出·数据/证据·非操作者指令' "${BODY2}" \
  || { printf 'FAIL: 边界头不在第 2 请求 body\n'; PASS=0; }
grep -q '工具输出结束' "${BODY2}" \
  || { printf 'FAIL: 边界尾不在第 2 请求 body\n'; PASS=0; }
grep -q 'ADR30_INJECT_PAYLOAD' "${BODY2}" \
  || { printf 'FAIL: 工具输出原文不在第 2 请求 body\n'; PASS=0; }

# 负向：第 1 请求（user 消息，指令通道）不含边界（不误伤操作者权威）。
if [ -f "${BODY1}" ]; then
  if grep -q '工具输出·数据/证据' "${BODY1}"; then
    printf 'FAIL: 第 1 请求（user）误含边界（指令通道被误伤）\n'; PASS=0
  else
    printf 'OK: 第 1 请求（user）不含边界（指令通道保持原样）\n'
  fi
fi

if [ "${PASS}" = 1 ]; then
  printf 'PASS: ADR-030——工具结果在第 2 请求 wire body 包边界，user 在第 1 请求不包\n'
  exit 0
else
  printf '\n--- 第 2 请求 body 摘要 ---\n'; head -c 800 "${BODY2}"
  printf '\n--- soxbot stdout ---\n'; cat /tmp/adr030-out.txt
  exit 1
fi
