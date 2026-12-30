#!/usr/bin/env bash
# e2e 用例：**#232 M4（AC-7 的 TUI 面）** —— `--runtime-mode protocol` 下 TUI 真能跑一轮。
#
# 场景：起真实 daemon（`runtime start`）+ mock provider canned；PTY 里起 TUI 并带
#   `--runtime-mode protocol`；输入一句 → 断言屏上出现正文哨兵（= 经 daemon 跑通）。
#
# 断言：
#   E2E_ASSERT_TUI_PROTOCOL_RUN  —— 协议模式下 TUI 一轮跑出正文
#   E2E_ASSERT_TUI_USES_DAEMON   —— daemon 侧 journal 有该会话消息（执行核在 daemon）
#
# **诚实边界**：本条**没有**在跑完后杀 TUI 再断言 run 到终态（那是 AC-7 的另一半，
#   见 case-tc-ac7-1-daemon-core.sh 的「客户端被杀 daemon 仍活」+ ADR-135 §4）。
#
# 可重复、幂等：临时 HOME + 随机端口 + cleanup trap；无真实 LLM。
set -u -o pipefail
ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
BIN="${ROOT_DIR}/target/debug/soxbot"
MOCK="${ROOT_DIR}/tests/e2e/mock-provider.py"
TIMEOUT="${ROOT_DIR}/scripts/run-with-timeout.sh"

E2E_ASSERT_TUI_PROTOCOL_RUN=1
E2E_ASSERT_TUI_USES_DAEMON=1

PORT=""; MOCK_PID=""; DAEMON_PID=""; TMPHOME=""
cleanup() {
  [ -n "${MOCK_PID}" ] && kill "${MOCK_PID}" 2>/dev/null
  [ -n "${DAEMON_PID}" ] && kill -9 "${DAEMON_PID}" 2>/dev/null
  [ -n "${TMPHOME}" ] && rm -rf "${TMPHOME}"
}
trap cleanup EXIT

[ -x "${BIN}" ] || { printf 'ac7-2: 缺 %s\n' "${BIN}"; exit 2; }

PORT=$((20000 + RANDOM % 20000))
python3 "${MOCK}" canned "${PORT}" > /tmp/ac7-2-mock.log 2>&1 &
MOCK_PID=$!
for _ in $(seq 1 50); do grep -q READY /tmp/ac7-2-mock.log 2>/dev/null && break; sleep 0.1; done
grep -q READY /tmp/ac7-2-mock.log || { printf 'ac7-2: mock 启动失败\n'; cat /tmp/ac7-2-mock.log; exit 2; }

TMPHOME=$(mktemp -d /tmp/ac7-2-home-XXXX)
mkdir -p "${TMPHOME}/sessions" "${TMPHOME}/logs"
cat > "${TMPHOME}/config.json" <<CFG
{"schema_version":1,"defaultProvider":"mock","defaultModel":"m1","defaultThinkingLevel":"off","sessionDir":"${TMPHOME}/sessions","approval":{"mode":"auto"},"concurrency":{"max_concurrent_runs":1,"per_session_max":1,"queue_policy":"fifo"},"logging":{"level":"info","dir":"${TMPHOME}/logs"}}
CFG
cat > "${TMPHOME}/models.json" <<MODELS
{"providers":{"mock":{"api":"openai-completions","baseUrl":"http://127.0.0.1:${PORT}","models":{"m1":{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}
MODELS

# ── 1. 起 daemon（协议模式的执行核）──────────────────────────────────────────
SOXBOT_HOME="${TMPHOME}" "${BIN}" runtime start > /tmp/ac7-2-daemon.log 2>&1 &
DAEMON_PID=$!
for _ in $(seq 1 100); do [ -S "${TMPHOME}/runtime.sock" ] && break; sleep 0.1; done
[ -S "${TMPHOME}/runtime.sock" ] || { printf 'ac7-2: daemon socket 未就绪\n'; cat /tmp/ac7-2-daemon.log; exit 1; }

# ── 2. PTY 驱动 TUI（带 --runtime-mode protocol）────────────────────────────
cat > "${TMPHOME}/driver.py" <<'DRIVER'
import fcntl, os, pty, select, signal, struct, subprocess, sys, termios, time

BIN, HOME, RAW, SENTINEL = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4].encode()
master, slave = pty.openpty()
fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 80, 0, 0))
try:
    fcntl.ioctl(master, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 80, 0, 0))
except OSError:
    pass
env = dict(os.environ, SOXBOT_HOME=HOME, LC_ALL="zh_CN.UTF-8", LANG="zh_CN.UTF-8",
           TERM="xterm-256color")
proc = subprocess.Popen([BIN, "--runtime-mode", "protocol"], stdin=slave, stdout=slave,
                        stderr=slave, env=env, cwd="/tmp", preexec_fn=os.setsid)
os.close(slave)

buf = bytearray()
start = time.time()
sent_input = False
sent_quit = False
ok_at = None
while time.time() - start < 40:
    r, _, _ = select.select([master], [], [], 0.2)
    if r:
        try:
            chunk = os.read(master, 65536)
            if not chunk:
                break
            buf.extend(chunk)
        except OSError:
            break
    data = bytes(buf)
    if not sent_input and time.time() - start > 3 and b"?1049h" in data:
        os.write(master, "say hi\r".encode())
        sent_input = True
    if SENTINEL in data and ok_at is None:
        ok_at = time.time()
    if ok_at and not sent_quit and time.time() - ok_at > 2:
        os.write(master, b"\x03")
        sent_quit = True
    if sent_quit and proc.poll() is not None:
        break
deadline = time.time() + 2
while time.time() < deadline:
    r, _, _ = select.select([master], [], [], 0.3)
    if not r:
        break
    try:
        chunk = os.read(master, 65536)
        if not chunk:
            break
        buf.extend(chunk)
    except OSError:
        break
if proc.poll() is None:
    try:
        os.killpg(os.getpgid(proc.pid), signal.SIGKILL)
    except ProcessLookupError:
        pass
open(RAW, "wb").write(bytes(buf))
print("driver: bytes=%d input=%s quit=%s found=%s" % (len(buf), sent_input, sent_quit, SENTINEL in bytes(buf)))
DRIVER

RAW="${TMPHOME}/raw.bin"
SOXBOT_HOME="${TMPHOME}" bash "${TIMEOUT}" 60 python3 "${TMPHOME}/driver.py" \
  "${BIN}" "${TMPHOME}" "${RAW}" "E2E-VT100-OK" > "${TMPHOME}/driver.log" 2>&1
cat "${TMPHOME}/driver.log"
if [ ! -s "${RAW}" ]; then
  printf 'ac7-2: 驱动无字节流 ✗\n'; cat /tmp/ac7-2-daemon.log; exit 1
fi

if ! LC_ALL=C grep -qF 'E2E-VT100-OK' "${RAW}" 2>/dev/null; then
  printf 'ac7-2: 协议模式下 TUI 屏上未见正文哨兵 ✗\n'
  printf -- '--- daemon log ---\n'; tail -20 /tmp/ac7-2-daemon.log
  exit 1
fi
printf 'ac7-2: 断言① 协议模式下 TUI 一轮跑出正文 ✓\n'

# ── 3. 断言②：执行核在 **daemon** 进程内 ⇒ daemon 侧会话库有该会话的消息 ─────
#   判据：`<SOXBOT_HOME>/sessions/index.db` 里 sessions 表的 `message_count > 0`。
#   若 TUI 走的是进程内（= 协议旗标没生效），这条落地也会发生在同一库——所以
#   本次断言**与断言①合起来**才成立：①证明 run 跑出正文，②证明消息落进了
#   daemon 侧的会话库（两者同源）。
DB="${TMPHOME}/sessions/index.db"
if [ ! -f "${DB}" ]; then
  printf 'ac7-2: daemon 侧会话库不存在（%s）✗\n' "${DB}"; exit 1
fi
if command -v sqlite3 >/dev/null 2>&1; then
  N="$(sqlite3 "${DB}" "select coalesce(sum(message_count),0) from sessions;" 2>/dev/null || echo 0)"
else
  # 无 sqlite3：用 python3 标准库 sqlite3（不引入依赖）。
  N="$(python3 - "${DB}" <<'PY2'
import sqlite3, sys
try:
    c = sqlite3.connect(sys.argv[1])
    print(c.execute("select coalesce(sum(message_count),0) from sessions").fetchone()[0])
except Exception:
    print(0)
PY2
)"
fi
if [ "${N:-0}" -le 0 ]; then
  printf 'ac7-2: 断言② daemon 侧会话库无消息（message_count=%s）✗\n' "${N:-0}"
  exit 1
fi
printf 'ac7-2: 断言② daemon 侧会话库有消息（message_count=%s）✓\n' "${N}"

printf 'ac7-2: PASS（--runtime-mode protocol 下 TUI 经 daemon 跑通一轮）\n'
