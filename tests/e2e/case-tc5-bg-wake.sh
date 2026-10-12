#!/usr/bin/env bash
# e2e 验证：ADR-031 TC-5 bash_bg 后台任务端到端唤醒。
#
# 场景：启动真实 soxbot（-p 非交互 + -a 自动批准）+ mock bg-task provider。
#   第 1 请求：user 消息 → mock 回 bash_bg tool_call（sleep 2）。
#   soxbot 执行 bash_bg（sleep 2 后台启动）→ 立即返回 task_id（不阻塞）。
#   第 2 请求：soxbot 把工具结果（task_id）发回 → mock 回文本完成。
#   断言：
#     1. soxbot 退出码 0（bash_bg 不阻塞——不等 sleep 2 完成）；
#     2. 总耗时 < 2s（若 bash_bg 阻塞回合则 ≥ 2s）；
#     3. 第 2 请求 body 含 "bg-"（bash_bg 返回 task_id 上 wire）。
#
# 可重复、幂等：临时 HOME（mktemp -d）+ 随机端口 + cleanup trap；无真实 LLM、不烧 token。
set -u -o pipefail
ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
BIN="${ROOT_DIR}/target/debug/soxbot"
MOCK="${ROOT_DIR}/tests/e2e/mock-bg-task.py"

PORT=""; MOCK_PID=""; TMPHOME=""; BODYDIR=""
cleanup() {
  [ -n "${MOCK_PID}" ] && kill "${MOCK_PID}" 2>/dev/null
  [ -n "${TMPHOME}" ] && rm -rf "${TMPHOME}"
  [ -n "${BODYDIR}" ] && rm -rf "${BODYDIR}"
}
trap cleanup EXIT

# 构建保证 binary 最新（含 ADR-031 M2 bash_bg 改动）。
[ -x "${BIN}" ] || cargo build -q -p soxbot-cli || { printf 'tc5: 构建失败\n'; exit 2; }

PORT=$((20000 + RANDOM % 20000))
BODYDIR=$(mktemp -d /tmp/tc5-body-XXXX)
python3 "${MOCK}" "${PORT}" "${BODYDIR}" > /tmp/tc5-mock.log 2>&1 &
MOCK_PID=$!
for _ in $(seq 1 50); do
  grep -q READY /tmp/tc5-mock.log 2>/dev/null && break
  sleep 0.1
done
grep -q READY /tmp/tc5-mock.log || { printf 'tc5: mock 启动失败\n'; cat /tmp/tc5-mock.log; exit 2; }

TMPHOME=$(mktemp -d /tmp/tc5-home-XXXX)
mkdir -p "${TMPHOME}/sessions" "${TMPHOME}/logs"
cat > "${TMPHOME}/config.json" <<CFG
{"schema_version":1,"defaultProvider":"mock","defaultModel":"m1","defaultThinkingLevel":"off","sessionDir":"${TMPHOME}/sessions","approval":{"mode":"ask"},"concurrency":{"max_concurrent_runs":1,"per_session_max":1,"queue_policy":"fifo"},"logging":{"level":"info","dir":"${TMPHOME}/logs"}}
CFG
cat > "${TMPHOME}/models.json" <<MODELS
{"providers":{"mock":{"api":"openai-completions","baseUrl":"http://127.0.0.1:${PORT}","models":{"m1":{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}
MODELS

# 记录开始时间，验证 bash_bg 不阻塞（总耗时 < sleep 时长）。
START=$(python3 -c "import time; print(time.time())")
SOXBOT_HOME="${TMPHOME}" "${BIN}" -p "后台跑 sleep" -a \
  > /tmp/tc5-out.txt 2> /tmp/tc5-err.txt
RC=$?
END=$(python3 -c "import time; print(time.time())")
ELAPSED=$(python3 -c "print(f'{$END - $START:.2f}')")

printf 'soxbot 退出码=%s 总耗时=%ss\n' "${RC}" "${ELAPSED}"

BODY2="${BODYDIR}/req-2.body"
if [ ! -f "${BODY2}" ]; then
  printf 'FAIL: 第 2 请求 body 未找到（%s）——bash_bg 工具结果未上 wire？\n' "${BODY2}"
  printf '--- mock log ---\n'; cat /tmp/tc5-mock.log
  printf '--- soxbot stderr ---\n'; cat /tmp/tc5-err.txt
  printf '--- soxbot stdout ---\n'; cat /tmp/tc5-out.txt
  exit 1
fi

PASS=1

# (1) 退出码 0（bash_bg 不阻塞——正常完成）。
[ "${RC}" = 0 ] || { printf 'FAIL: soxbot 退出码非 0（%s）\n' "${RC}"; PASS=0; }
# (2) 总耗时 < 2s（若 bash_bg 阻塞回合则 ≥ 2s——sleep 2）。
python3 -c "import sys; sys.exit(0 if ${ELAPSED} < 2.0 else 1)" \
  || { printf 'FAIL: 总耗时 %ss ≥ 2s（bash_bg 阻塞了回合）\n' "${ELAPSED}"; PASS=0; }
# (3) 第 2 请求 body 含 "bg-"（bash_bg 返回 task_id 上 wire）。
grep -q 'bg-' "${BODY2}" \
  || { printf 'FAIL: 第 2 请求 body 不含 bg- task_id\n'; PASS=0; }

if [ "${PASS}" = 1 ]; then
  printf 'PASS: ADR-031 TC-5——bash_bg 后台任务不阻塞回合（%ss），task_id 上 wire\n' "${ELAPSED}"
  exit 0
else
  printf '\n--- 第 2 请求 body 摘要 ---\n'; head -c 800 "${BODY2}"
  printf '\n--- soxbot stdout ---\n'; cat /tmp/tc5-out.txt
  printf '\n--- soxbot stderr ---\n'; cat /tmp/tc5-err.txt
  exit 1
fi
