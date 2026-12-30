#!/usr/bin/env bash
# e2e 用例：**#232 AC-7 的另一半** —— 杀掉 TUI 后，run 在 daemon 内**继续到终态**。
#
# 场景：真 daemon + mock provider canned；PTY 起 TUI（`--runtime-mode protocol`）；
#   输入一句 → **等 daemon 侧会话行出现**（= RunStart 已发出、执行核在 daemon）→
#   **SIGKILL 整个 TUI 进程组**（模拟「杀 TUI」）→ 等 daemon 把该轮跑完。
#
# 断言：
#   E2E_ASSERT_RUN_SURVIVES_TUI_KILL —— 杀 TUI 后 daemon 侧会话 message_count > 0
#   E2E_ASSERT_DAEMON_ALIVE          —— daemon 进程仍活着
#
# **为什么必须「等会话行出现再杀」**：杀早了 RunStart 还没发出（实测：sessions 表为空），
#   那不是「run 被中断」而是「run 还没开始」——会把假阴当证据。
#
# 诚实边界：本条证明「run 继续到终态（消息落进 daemon 侧会话库）」。
#   它**不**证明「重开 TUI 能 `EventsResume` 补齐」（那要再起一个 TUI 并断言回放），
#   也未断言「被杀的那一轮在 TUI 屏上显示过」。
set -u -o pipefail
ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
BIN="${ROOT_DIR}/target/debug/soxbot"
MOCK="${ROOT_DIR}/tests/e2e/mock-provider.py"
TIMEOUT="${ROOT_DIR}/scripts/run-with-timeout.sh"

E2E_ASSERT_RUN_SURVIVES_TUI_KILL=1
E2E_ASSERT_DAEMON_ALIVE=1

PORT=""; MOCK_PID=""; DAEMON_PID=""; TMPHOME=""
cleanup() {
  [ -n "${MOCK_PID}" ] && kill "${MOCK_PID}" 2>/dev/null
  [ -n "${DAEMON_PID}" ] && kill -9 "${DAEMON_PID}" 2>/dev/null
  [ -n "${TMPHOME}" ] && rm -rf "${TMPHOME}"
}
trap cleanup EXIT

[ -x "${BIN}" ] || { printf 'ac7-3: 缺 %s\n' "${BIN}"; exit 2; }

PORT=$((20000 + RANDOM % 20000))
python3 "${MOCK}" canned "${PORT}" > /tmp/ac7-3-mock.log 2>&1 &
MOCK_PID=$!
for _ in $(seq 1 50); do grep -q READY /tmp/ac7-3-mock.log 2>/dev/null && break; sleep 0.1; done
grep -q READY /tmp/ac7-3-mock.log || { printf 'ac7-3: mock 启动失败\n'; exit 2; }

TMPHOME=$(mktemp -d /tmp/ac7-3-home-XXXX)
mkdir -p "${TMPHOME}/sessions" "${TMPHOME}/logs"
cat > "${TMPHOME}/config.json" <<CFG
{"schema_version":1,"defaultProvider":"mock","defaultModel":"m1","defaultThinkingLevel":"off","sessionDir":"${TMPHOME}/sessions","approval":{"mode":"auto"},"concurrency":{"max_concurrent_runs":1,"per_session_max":1,"queue_policy":"fifo"},"logging":{"level":"info","dir":"${TMPHOME}/logs"}}
CFG
cat > "${TMPHOME}/models.json" <<MODELS
{"providers":{"mock":{"api":"openai-completions","baseUrl":"http://127.0.0.1:${PORT}","models":{"m1":{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}
MODELS

SOXBOT_HOME="${TMPHOME}" "${BIN}" runtime start > /tmp/ac7-3-daemon.log 2>&1 &
DAEMON_PID=$!
for _ in $(seq 1 100); do [ -S "${TMPHOME}/runtime.sock" ] && break; sleep 0.1; done
[ -S "${TMPHOME}/runtime.sock" ] || { printf 'ac7-3: daemon socket 未就绪\n'; exit 1; }

DB="${TMPHOME}/sessions/index.db"

# ── PTY：起 TUI(protocol) → 发一句 → **等会话行出现** → SIGKILL 进程组 ────────
SOXBOT_HOME="${TMPHOME}" bash "${TIMEOUT}" 60 python3 - "${BIN}" "${TMPHOME}" "${DB}" <<'DRV' 2>&1 | tail -5
import fcntl, os, pty, select, signal, sqlite3, struct, subprocess, sys, termios, time
BIN, HOME, DB = sys.argv[1], sys.argv[2], sys.argv[3]
master, slave = pty.openpty()
fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 80, 0, 0))
env = dict(os.environ, SOXBOT_HOME=HOME, LC_ALL="zh_CN.UTF-8", LANG="zh_CN.UTF-8",
           TERM="xterm-256color")
proc = subprocess.Popen([BIN, "--runtime-mode", "protocol"], stdin=slave, stdout=slave,
                        stderr=slave, env=env, cwd="/tmp", preexec_fn=os.setsid)
os.close(slave)
buf = bytearray(); start = time.time(); sent = False
while time.time() - start < 30:
    r, _, _ = select.select([master], [], [], 0.2)
    if r:
        try: buf.extend(os.read(master, 65536))
        except OSError: break
    if not sent and time.time() - start > 3 and b"?1049h" in bytes(buf):
        os.write(master, "say hi\r".encode()); sent = True
        break
# 等 daemon 侧会话行出现（= RunStart 已发出）再杀——杀早了是「run 还没开始」
deadline = time.time() + 10
rows = []
while time.time() < deadline:
    try:
        c = sqlite3.connect(DB); rows = c.execute("select id from sessions").fetchall(); c.close()
    except Exception:
        pass
    if rows:
        break
    time.sleep(0.2)
print("rows_before_kill=%d sent=%s" % (len(rows), sent))
try:
    os.killpg(os.getpgid(proc.pid), signal.SIGKILL)
except ProcessLookupError:
    pass
proc.wait()
print("tui_killed")
DRV

# ── 断言：daemon 把该轮跑完（会话库 message_count > 0）+ daemon 仍活 ──────────
N=0
for _ in $(seq 1 60); do
  N="$(python3 - "${DB}" <<'PY' 2>/dev/null || echo 0
import sqlite3, sys
c = sqlite3.connect(sys.argv[1])
print(c.execute("select coalesce(sum(message_count),0) from sessions").fetchone()[0])
PY
)"
  [ "${N:-0}" -gt 0 ] && break
  sleep 0.5
done

if [ "${N:-0}" -le 0 ]; then
  printf 'ac7-3: 杀 TUI 后 daemon 侧会话库仍为空（message_count=%s）✗\n' "${N:-0}"
  tail -20 /tmp/ac7-3-daemon.log
  exit 1
fi
printf 'ac7-3: 断言① 杀 TUI 后 run 继续到终态（daemon 侧 message_count=%s）✓\n' "${N}"

if ! kill -0 "${DAEMON_PID}" 2>/dev/null; then
  printf 'ac7-3: daemon 进程已死 ✗\n'; exit 1
fi
printf 'ac7-3: 断言② daemon 仍活 ✓\n'

printf 'ac7-3: PASS（杀 TUI 后 run 在 daemon 内继续到终态）\n'
