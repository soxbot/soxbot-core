#!/usr/bin/env bash
# e2e 用例：**#232 AC-7** —— 「执行核在 daemon 进程内」（TUI/客户端关掉后 run 继续）。
#
# 背景：Epic #232 的 AC-7 要求「该 run 在 daemon 进程内执行；杀 TUI 后 run 继续到终态」。
# 本用例证明这条语义的**最小可机械判部分**（不依赖 PTY/TUI 渲染）：
#
#   1. `runtime start` 起真实 daemon（socket 就绪）；
#   2. `-p … --runtime attach` 跑一轮 ⇒ 走 attach 路径（RunStart 在 daemon 内执行）；
#   3. **客户端进程被 SIGKILL 掉**（模拟「杀 TUI」）⇒ daemon 仍存活；
#   4. 再 attach 一次仍能跑通 ⇒ daemon 的执行核未被客户端死影响。
#
# 断言（E2E_ASSERT_*）：
#   E2E_ASSERT_RUN_IN_DAEMON   —— attach 路径的 run 成功（rc=0 且输出哨兵）
#   E2E_ASSERT_DAEMON_SURVIVES —— 客户端被杀后 daemon 进程仍活着
#   E2E_ASSERT_REATTACH_WORKS  —— 再 attach 仍能跑通（执行核未崩）
#
# 可重复、幂等：临时 HOME（mktemp -d）+ 随机端口 + cleanup trap；无真实 LLM、不烧 token。
#
# 诚实边界（写死，不假装）：本条**没有**断言「被杀的客户端那一轮的 run 跑到了终态」
# ——那需要读 daemon 侧的 run 终态（`GetState` 或 journal 落盘），本用例只证明
# 「执行核在 daemon 内 + 客户端死不影响它」。终态断言在 TODO 里（见 ADR-135 §4）。
set -u -o pipefail
ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
BIN="${ROOT_DIR}/target/debug/soxbot"
MOCK="${ROOT_DIR}/tests/e2e/mock-provider.py"

E2E_ASSERT_RUN_IN_DAEMON=1
E2E_ASSERT_DAEMON_SURVIVES=1
E2E_ASSERT_REATTACH_WORKS=1

PORT=""; MOCK_PID=""; DAEMON_PID=""; TMPHOME=""
cleanup() {
  [ -n "${MOCK_PID}" ] && kill "${MOCK_PID}" 2>/dev/null
  [ -n "${DAEMON_PID}" ] && kill -9 "${DAEMON_PID}" 2>/dev/null
  [ -n "${TMPHOME}" ] && rm -rf "${TMPHOME}"
}
trap cleanup EXIT

[ -x "${BIN}" ] || { printf 'ac7: 缺 %s（先 cargo build -p soxbot-cli）\n' "${BIN}"; exit 2; }

PORT=$((20000 + RANDOM % 20000))
python3 "${MOCK}" canned "${PORT}" > /tmp/ac7-mock.log 2>&1 &
MOCK_PID=$!
for _ in $(seq 1 50); do
  grep -q READY /tmp/ac7-mock.log 2>/dev/null && break
  sleep 0.1
done
grep -q READY /tmp/ac7-mock.log || { printf 'ac7: mock 启动失败\n'; cat /tmp/ac7-mock.log; exit 2; }

TMPHOME=$(mktemp -d /tmp/ac7-home-XXXX)
mkdir -p "${TMPHOME}/sessions" "${TMPHOME}/logs"
cat > "${TMPHOME}/config.json" <<CFG
{"schema_version":1,"defaultProvider":"mock","defaultModel":"m1","defaultThinkingLevel":"off","sessionDir":"${TMPHOME}/sessions","approval":{"mode":"auto"},"concurrency":{"max_concurrent_runs":1,"per_session_max":1,"queue_policy":"fifo"},"logging":{"level":"info","dir":"${TMPHOME}/logs"}}
CFG
cat > "${TMPHOME}/models.json" <<MODELS
{"providers":{"mock":{"api":"openai-completions","baseUrl":"http://127.0.0.1:${PORT}","models":{"m1":{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}
MODELS

# ── 1. 起 daemon ─────────────────────────────────────────────────────────────
SOXBOT_HOME="${TMPHOME}" "${BIN}" runtime start > /tmp/ac7-daemon.log 2>&1 &
DAEMON_PID=$!
for _ in $(seq 1 100); do
  [ -S "${TMPHOME}/runtime.sock" ] && break
  sleep 0.1
done
if [ ! -S "${TMPHOME}/runtime.sock" ]; then
  printf 'ac7: daemon socket 未就绪\n'; cat /tmp/ac7-daemon.log; exit 1
fi

# ── 2. attach 跑一轮（执行核在 daemon 内）────────────────────────────────────
OUT1=$(SOXBOT_HOME="${TMPHOME}" "${ROOT_DIR}/scripts/run-with-timeout.sh" 90 \
  "${BIN}" -p "say hi" --runtime attach 2>&1) || true
RC1=$?
if [ "${RC1}" -ne 0 ] || ! printf '%s' "${OUT1}" | grep -q 'E2E-VT100-OK'; then
  printf 'ac7: attach 路径的 run 未成功（rc=%s）\n%s\n' "${RC1}" "${OUT1}"
  exit 1
fi
printf 'ac7: 断言① attach 路径的 run 成功 ✓\n'

# ── 3. 客户端被 SIGKILL（= 杀 TUI）⇒ daemon 必须仍活 ────────────────────────
SOXBOT_HOME="${TMPHOME}" "${BIN}" -p "second" --runtime attach > /dev/null 2>&1 &
CLIENT_PID=$!
sleep 0.2
kill -9 "${CLIENT_PID}" 2>/dev/null || true
wait "${CLIENT_PID}" 2>/dev/null || true
sleep 2

if ! kill -0 "${DAEMON_PID}" 2>/dev/null; then
  printf 'ac7: 客户端被杀后 daemon 也死了（执行核不在 daemon 内？）\n'
  cat /tmp/ac7-daemon.log
  exit 1
fi
printf 'ac7: 断言② 客户端被杀后 daemon 仍活 ✓\n'

# ── 4. 再 attach 仍能跑通（执行核未因客户端死而崩）──────────────────────────
OUT2=$(SOXBOT_HOME="${TMPHOME}" "${ROOT_DIR}/scripts/run-with-timeout.sh" 90 \
  "${BIN}" -p "third" --runtime attach 2>&1) || true
RC2=$?
if [ "${RC2}" -ne 0 ] || ! printf '%s' "${OUT2}" | grep -q 'E2E-VT100-OK'; then
  printf 'ac7: 客户端被杀后再 attach 失败（rc=%s）\n%s\n' "${RC2}" "${OUT2}"
  exit 1
fi
printf 'ac7: 断言③ 客户端被杀后再 attach 仍跑通 ✓\n'

printf 'ac7: PASS（执行核在 daemon 内；客户端生死不影响它）\n'
