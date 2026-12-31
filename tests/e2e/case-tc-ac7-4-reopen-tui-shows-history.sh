#!/usr/bin/env bash
# e2e 用例：**#232 AC-7 第三句的 e2e 形态** —— 杀掉 TUI 后**重开 TUI**，屏上能看到那一轮。
#
# 场景：真 daemon（`runtime start`）+ mock provider canned；
#   ① PTY 起 TUI（`--runtime-mode protocol`）→ 发一句 → **等 daemon 侧会话库有消息**
#      （= run 已在 daemon 内跑完并落盘）→ **SIGKILL 整个进程组**（模拟杀 TUI）；
#   ② **重开 TUI**（同 `SOXBOT_HOME`，`-c/--continue` + `--runtime-mode protocol`）→
#      断言**屏上出现那一轮的正文字符串**（`E2E-VT100-OK`）。
#
#   ★ **#232 M4 修**：daemon 的 `SessionCreate` 现在记 `cwd`（`scope_key(daemon 的
#     workspace)`）——此前 `cwd` 恒 `NULL` ⇒ `-c` 按工作区 scope 过滤时找不到它
#     （实测报「本工作区没有可续的活跃会话」，ADR-140 §2.2 登记）。因此本用例现在
#     让 daemon 与 TUI 用**同一个工作区**（`WS`），并用 `-c` 续。
#
# 断言（E2E_ASSERT_*）：
#   E2E_ASSERT_RUN_SETTLED_BEFORE_KILL —— 杀 TUI 前 daemon 侧会话库已有消息（否则是「还没开始」）
#   E2E_ASSERT_REOPEN_SHOWS_HISTORY   —— 重开 TUI 屏上出现那一轮的正文哨兵
#   E2E_ASSERT_REOPEN_USES_PROTOCOL   —— **删掉本地 journal 后**重开仍见那一轮（⇒ 走 `EventsResume` 协议回放）
#
# **诚实边界（写死，不假装）**：
#   * **#232 M4**：协议模式下重开 TUI 的历史回放**已改走 `EventsResume` 回放批次**
#     （`fetch_replay_lines` → `replay_text_lines`）；断言③（删本地 journal 后仍见那一轮）
#     就是钉这条的**反例**：若回落到本地 journal 读，删了就看不到。
#   * 取不到（连不上 daemon / 空批次）时回落本地 journal —— 既有行为不变（断言②即此路径兜底）。
#   * 协议面本身的真证据另见 `crates/cli/tests/ac7_events_resume_backfill.rs`。
#
# 可重复、幂等：临时 HOME + 随机端口 + cleanup trap；无真实 LLM。
set -u -o pipefail
ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
BIN="${ROOT_DIR}/target/debug/soxbot"
MOCK="${ROOT_DIR}/tests/e2e/mock-provider.py"
TIMEOUT="${ROOT_DIR}/scripts/run-with-timeout.sh"

E2E_ASSERT_RUN_SETTLED_BEFORE_KILL=1
E2E_ASSERT_REOPEN_SHOWS_HISTORY=1
E2E_ASSERT_REOPEN_USES_PROTOCOL=1

PORT=""; MOCK_PID=""; DAEMON_PID=""; TMPHOME=""
cleanup() {
  [ -n "${MOCK_PID}" ] && kill "${MOCK_PID}" 2>/dev/null
  [ -n "${DAEMON_PID}" ] && kill -9 "${DAEMON_PID}" 2>/dev/null
  [ -n "${TMPHOME}" ] && rm -rf "${TMPHOME}"
}
trap cleanup EXIT

[ -x "${BIN}" ] || { printf 'ac7-4: 缺 %s\n' "${BIN}"; exit 2; }

PORT=$((20000 + RANDOM % 20000))
python3 "${MOCK}" canned "${PORT}" > /tmp/ac7-4-mock.log 2>&1 &
MOCK_PID=$!
for _ in $(seq 1 50); do grep -q READY /tmp/ac7-4-mock.log 2>/dev/null && break; sleep 0.1; done
grep -q READY /tmp/ac7-4-mock.log || { printf 'ac7-4: mock 启动失败\n'; cat /tmp/ac7-4-mock.log; exit 2; }

TMPHOME=$(mktemp -d /tmp/ac7-4-home-XXXX)
mkdir -p "${TMPHOME}/sessions" "${TMPHOME}/logs"
cat > "${TMPHOME}/config.json" <<CFG
{"schema_version":1,"defaultProvider":"mock","defaultModel":"m1","defaultThinkingLevel":"off","sessionDir":"${TMPHOME}/sessions","approval":{"mode":"auto"},"concurrency":{"max_concurrent_runs":1,"per_session_max":1,"queue_policy":"fifo"},"logging":{"level":"info","dir":"${TMPHOME}/logs"}}
CFG
cat > "${TMPHOME}/models.json" <<MODELS
{"providers":{"mock":{"api":"openai-completions","baseUrl":"http://127.0.0.1:${PORT}","models":{"m1":{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}
MODELS

# **#232 M4 修**：daemon 与 TUI 用**同一个工作区**（daemon 的 workspace = 启动时的
# cwd；TUI 的 `-c` 按 `scope_key(TUI cwd)` 过滤）⇒ 两者 cwd 必须相同，否则 scope 不同。
WS="${TMPHOME}/ws"
mkdir -p "${WS}"
(cd "${WS}" && SOXBOT_HOME="${TMPHOME}" "${BIN}" runtime start > /tmp/ac7-4-daemon.log 2>&1) &
DAEMON_PID=$!
for _ in $(seq 1 100); do [ -S "${TMPHOME}/runtime.sock" ] && break; sleep 0.1; done
[ -S "${TMPHOME}/runtime.sock" ] || { printf 'ac7-4: daemon socket 未就绪\n'; cat /tmp/ac7-4-daemon.log; exit 1; }

DB="${TMPHOME}/sessions/index.db"

# ── ① PTY 起 TUI → 发一句 → 等落盘 → SIGKILL 进程组 ─────────────────────────
RAW1="${TMPHOME}/raw1.bin"
SOXBOT_HOME="${TMPHOME}" bash "${TIMEOUT}" 90 python3 - "${BIN}" "${TMPHOME}" "${RAW1}" "${WS}" <<'DRV' 2>&1 | tail -3
import fcntl, os, pty, select, signal, sqlite3, struct, subprocess, sys, termios, time
BIN, HOME, RAW, WS_DIR = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4]
master, slave = pty.openpty()
fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 80, 0, 0))
env = dict(os.environ, SOXBOT_HOME=HOME, LC_ALL="zh_CN.UTF-8", LANG="zh_CN.UTF-8",
           TERM="xterm-256color")
proc = subprocess.Popen([BIN, "--runtime-mode", "protocol"], stdin=slave, stdout=slave,
                        stderr=slave, env=env, cwd=WS_DIR, preexec_fn=os.setsid)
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
open(RAW, "wb").write(bytes(buf))
# 等 daemon 侧会话库出现消息（= run 已跑完并落盘）——杀早了那一轮还没跑
db = os.path.join(HOME, "sessions", "index.db")
deadline = time.time() + 30
n = 0
while time.time() < deadline:
    try:
        c = sqlite3.connect(db); n = c.execute("select coalesce(sum(message_count),0) from sessions").fetchone()[0]; c.close()
    except Exception:
        n = 0
    if n and n > 0:
        break
    time.sleep(0.2)
print("settled=%s sent=%s" % (n, sent))
try:
    os.killpg(os.getpgid(proc.pid), signal.SIGKILL)
except ProcessLookupError:
    pass
proc.wait()
print("tui_killed")
DRV

# 落盘断言（杀 TUI 前那一轮已跑完）
N="$(python3 - "${DB}" <<'PY2' 2>/dev/null || echo 0
import sqlite3, sys
c = sqlite3.connect(sys.argv[1])
print(c.execute("select coalesce(sum(message_count),0) from sessions").fetchone()[0])
PY2
)"
if [ "${N:-0}" -le 0 ]; then
  printf 'ac7-4: 断言① 杀 TUI 前 daemon 侧会话库无消息（message_count=%s）✗\n' "${N:-0}"
  tail -20 /tmp/ac7-4-daemon.log
  exit 1
fi
printf 'ac7-4: 断言① 杀 TUI 前 daemon 侧已落盘（message_count=%s）✓\n' "${N}"

# ── ② 重开 TUI（-c 续跑最近会话）→ 屏上应出现那一轮的正文哨兵 ────────────────
PARENT_SID="$(python3 - "${DB}" <<'PY3' 2>/dev/null || echo ""
import sqlite3, sys
c = sqlite3.connect(sys.argv[1])
r = c.execute("select id from sessions order by rowid desc limit 1").fetchone()
print(r[0] if r else "")
PY3
)"
if [ -z "${PARENT_SID}" ]; then
  printf 'ac7-4: 取不到 daemon 侧会话 id ✗\n'; exit 1
fi
printf 'ac7-4: 重开会话 id=%s\n' "${PARENT_SID}"

# **#232 M4 修**：daemon 建的会话现在带 `cwd`（scope_key(daemon workspace)）⇒
# TUI 的 `-c/--continue` 按工作区 scope 过滤时**找得到它**。
# 前提：TUI 与 daemon 的 cwd 相同（本用例在同一个 `cd` 目录下起两者）。
RAW2="${TMPHOME}/raw2.bin"
SOXBOT_HOME="${TMPHOME}" bash "${TIMEOUT}" 90 python3 - "${BIN}" "${TMPHOME}" "${RAW2}" "${PARENT_SID}" "${WS}" <<'DRV2' 2>&1 | tail -3
import fcntl, os, pty, select, signal, struct, subprocess, sys, termios, time
BIN, HOME, RAW, SID, WS_DIR = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4], sys.argv[5]
master, slave = pty.openpty()
fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 80, 0, 0))
env = dict(os.environ, SOXBOT_HOME=HOME, LC_ALL="zh_CN.UTF-8", LANG="zh_CN.UTF-8",
           TERM="xterm-256color")
proc = subprocess.Popen([BIN, "--runtime-mode", "protocol", "-c"], stdin=slave,
                        stdout=slave, stderr=slave, env=env, cwd=WS_DIR,
                        preexec_fn=os.setsid)
os.close(slave)
buf = bytearray(); start = time.time()
while time.time() - start < 25:
    r, _, _ = select.select([master], [], [], 0.2)
    if r:
        try:
            chunk = os.read(master, 65536)
            if not chunk:
                break
            buf.extend(chunk)
        except OSError:
            break
    if b"E2E-VT100-OK" in bytes(buf):
        break
open(RAW, "wb").write(bytes(buf))
try:
    os.killpg(os.getpgid(proc.pid), signal.SIGKILL)
except ProcessLookupError:
    pass
proc.wait()
print("reopen_bytes=%d found=%s" % (len(buf), b"E2E-VT100-OK" in bytes(buf)))
DRV2

if [ ! -s "${RAW2}" ]; then
  printf 'ac7-4: 重开 TUI 无字节流 ✗\n'; exit 1
fi
if ! LC_ALL=C grep -qF 'E2E-VT100-OK' "${RAW2}" 2>/dev/null; then
  printf 'ac7-4: 断言② 重开 TUI 屏上未见那一轮正文 ✗\n'
  printf -- '--- daemon log ---\n'; tail -20 /tmp/ac7-4-daemon.log
  exit 1
fi
printf 'ac7-4: 断言② 重开 TUI 屏上见到那一轮正文（E2E-VT100-OK）✓\n'

# ── ③ **协议回放真的在用**：删掉本地 journal 后重开，屏上仍应看到那一轮 ───────
#   若是「读本地 journal」，删了就没有；只有走 `EventsResume`（daemon 侧历史）
#   才能在没有 journal 的情况下照样把那一轮显示出来。
rm -f "${TMPHOME}"/sessions/*.jsonl
RAW3="${TMPHOME}/raw3.bin"
SOXBOT_HOME="${TMPHOME}" bash "${TIMEOUT}" 90 python3 - "${BIN}" "${TMPHOME}" "${RAW3}" "${PARENT_SID}" "${WS}" <<'DRV3' 2>&1 | tail -3
import fcntl, os, pty, select, signal, struct, subprocess, sys, termios, time
BIN, HOME, RAW, SID, WS_DIR = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4], sys.argv[5]
master, slave = pty.openpty()
fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 80, 0, 0))
env = dict(os.environ, SOXBOT_HOME=HOME, LC_ALL="zh_CN.UTF-8", LANG="zh_CN.UTF-8",
           TERM="xterm-256color")
proc = subprocess.Popen([BIN, "--runtime-mode", "protocol", "--session", SID], stdin=slave,
                        stdout=slave, stderr=slave, env=env, cwd=WS_DIR,
                        preexec_fn=os.setsid)
os.close(slave)
buf = bytearray(); start = time.time()
while time.time() - start < 20:
    r, _, _ = select.select([master], [], [], 0.2)
    if r:
        try:
            c = os.read(master, 65536)
            if not c:
                break
            buf.extend(c)
        except OSError:
            break
    if b"E2E-VT100-OK" in bytes(buf):
        break
open(RAW, "wb").write(bytes(buf))
print("nojournal_bytes=%d found=%s" % (len(buf), b"E2E-VT100-OK" in bytes(buf)))
try:
    os.killpg(os.getpgid(proc.pid), signal.SIGKILL)
except ProcessLookupError:
    pass
proc.wait()
DRV3

if ! LC_ALL=C grep -qF 'E2E-VT100-OK' "${RAW3}" 2>/dev/null; then
  printf 'ac7-4: 断言③ 删本地 journal 后重开屏上没了那一轮 ⇒ 走的是本地回放而非协议回放 ✗\n'
  exit 1
fi
printf 'ac7-4: 断言③ 删本地 journal 后重开仍见那一轮（⇒ 走 EventsResume 协议回放）✓\n'

printf 'ac7-4: PASS（杀 TUI 后重开 TUI，屏上能看到那一轮；且经协议回放）\n'
