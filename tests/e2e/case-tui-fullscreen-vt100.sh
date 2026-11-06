#!/usr/bin/env bash
# e2e 用例：fullscreen TUI 虚拟终端断言（方案A item 4；ADR-024 D-60 fullscreen 缺省面）。
#   缺口：fullscreen 走备用屏（?1049h），字节流混有定位/清行序列 ⇒ 不可 grep（此前
#         只有 manual 走查 + MockBackend 单测）；本用例用**虚拟终端回放**补上自动化：
#         喂 PTY 字节 → tests/e2e/vt100-replay.py 回放成屏幕文本 → 逐条断言。
#   场景：mock-provider.py canned（正常 SSE：思考增量 + 正文 + stop）+ 真实 soxbot
#         TUI（缺省 fullscreen；PTY 钉死 24×80；LC_ALL=zh_CN.UTF-8 钉死 zh 面）。
#   断言：
#     A1 协议面：字节流含 ?1049h（进备用屏）与 ?1049l（退备用屏）；
#     A2 自绘屏（alt 最终帧）：用户回显 ` E2E-VT100-PROBE`；
#     A3 思考块头行（TuiThinkingBlockHeader zh）：`思考 (Reasoning)`；
#     A4 思考正文：`step-by-step`；
#     A5 助手正文：`E2E-VT100-OK`；
#     A6 终态附注：`E2E-VT100-OK` 上屏（裁定 C：成功轮无框架块，正文即结论）；
#     A7 状态栏：`mock/m1`（自绘屏完整性的旁证）；
#     A8 退出 dump（main 最终帧）：转录里同样有正文哨兵（leave_dump 生效）。
#   可重复、幂等：临时 HOME + 随机端口 + cleanup trap；无真实 LLM、不烧 token；
#   python3 标准库 pty（宽高可钉），不依赖第三方（R1：无 CI/外部服务）。
set -u -o pipefail
ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
BIN="${ROOT_DIR}/target/debug/soxbot"
MOCK="${ROOT_DIR}/tests/e2e/mock-provider.py"
REPLAY="${ROOT_DIR}/tests/e2e/vt100-replay.py"
TIMEOUT="${ROOT_DIR}/scripts/run-with-timeout.sh"

E2E_ASSERT_ALT_ENTER=1
E2E_ASSERT_ALT_EXIT=1
E2E_ASSERT_USER_ECHO=1
E2E_ASSERT_THINKING_HEADER=1
E2E_ASSERT_BODY_SENTINEL=1
E2E_ASSERT_CONTRACT=1
E2E_ASSERT_DUMP=1

TMPDIR_VT="$(mktemp -d /tmp/soxbot-vt100-XXXX)"
PORT=""
MOCK_PID=""
cleanup() {
  [ -n "${MOCK_PID}" ] && kill "${MOCK_PID}" 2>/dev/null
  rm -rf "${TMPDIR_VT}"
}
trap cleanup EXIT

# ── 1. mock canned（正常回合）──
PORT=$((21000 + RANDOM % 20000))
python3 "${MOCK}" canned "${PORT}" > "${TMPDIR_VT}/mock.log" 2>&1 &
MOCK_PID=$!
for _ in $(seq 1 50); do
  grep -q READY "${TMPDIR_VT}/mock.log" 2>/dev/null && break
  sleep 0.1
done
grep -q READY "${TMPDIR_VT}/mock.log" || { printf 'vt100: mock 启动失败\n'; cat "${TMPDIR_VT}/mock.log"; exit 2; }

# ── 2. 隔离 HOME ──
HOME_VT="${TMPDIR_VT}/home"
mkdir -p "${HOME_VT}/sessions" "${HOME_VT}/logs"
cat > "${HOME_VT}/config.json" <<CFG
{"schema_version":1,"defaultProvider":"mock","defaultModel":"m1","defaultThinkingLevel":"off","sessionDir":"${HOME_VT}/sessions","approval":{"mode":"ask"},"concurrency":{"max_concurrent_runs":1,"per_session_max":1,"queue_policy":"fifo"},"logging":{"level":"info","dir":"${HOME_VT}/logs"}}
CFG
cat > "${HOME_VT}/models.json" <<MODELS
{"providers":{"mock":{"api":"openai-completions","baseUrl":"http://127.0.0.1:${PORT}","models":{"m1":{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}
MODELS

# ── 3. PTY 驱动（python 标准库；宽高/语言/时序全钉死）──
cat > "${TMPDIR_VT}/driver.py" <<'DRIVER'
import fcntl, os, pty, select, signal, struct, subprocess, sys, time

BIN, HOME, RAW = sys.argv[1], sys.argv[2], sys.argv[3]
SENTINEL = b"E2E-VT100-OK"
import termios
# 必须用 termios.TIOCSWINSZ 符号名：macOS(BSD)=0x80087467、Linux=0x5414，值不通用
TIOCSWINSZ = termios.TIOCSWINSZ
master, slave = pty.openpty()
# 宽高设到 slave 端（openpty 后 slave 是 tty；master 端部分平台拒绝该 ioctl）
fcntl.ioctl(slave, TIOCSWINSZ, struct.pack("HHHH", 24, 80, 0, 0))
# 双保险：父端 master 也钉一次（失败忽略）
try:
    fcntl.ioctl(master, TIOCSWINSZ, struct.pack("HHHH", 24, 80, 0, 0))
except OSError:
    pass
env = dict(os.environ, SOXBOT_HOME=HOME, LC_ALL="zh_CN.UTF-8", LANG="zh_CN.UTF-8",
           TERM="xterm-256color")
proc = subprocess.Popen([BIN], stdin=slave, stdout=slave, stderr=slave, env=env,
                        cwd="/tmp", preexec_fn=os.setsid)
os.close(slave)

buf = bytearray()
start = time.time()
sent_input = False
sent_quit = False
ok_at = None
while time.time() - start < 30:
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
        os.write(master, "E2E-VT100-PROBE\r".encode())
        sent_input = True
    if SENTINEL in data and ok_at is None:
        ok_at = time.time()
    if ok_at and not sent_quit and time.time() - ok_at > 2:
        os.write(master, b"\x03")  # ctrl+c：退出 TUI（触发 ?1049l + leave_dump）
        sent_quit = True
    if sent_quit and proc.poll() is not None:
        break
# 排干残余（dump 段在 ?1049l 之后）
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
print("driver: bytes=%d input=%s quit=%s" % (len(buf), sent_input, sent_quit))
DRIVER

# TIOCSWINSZ 用 termios 符号名（macOS=0x80087467 / Linux=0x5414，值不通用）。

RAW="${TMPDIR_VT}/raw.bin"
SOXBOT_HOME="${HOME_VT}" bash "${TIMEOUT}" 45 python3 "${TMPDIR_VT}/driver.py" \
  "${BIN}" "${HOME_VT}" "${RAW}" > "${TMPDIR_VT}/driver.log" 2>&1
DRIVER_RC=$?
cat "${TMPDIR_VT}/driver.log"
if [ "${DRIVER_RC}" -eq 124 ] || [ ! -s "${RAW}" ]; then
  printf 'vt100: 驱动超时或无字节流（无终态驻留）✗\n'
  printf -- '--- mock log ---\n'; cat "${TMPDIR_VT}/mock.log"
  exit 1
fi

# ── 4. 回放成屏幕文本 ──
python3 "${REPLAY}" "${RAW}" 80 24 --buffer alt > "${TMPDIR_VT}/alt.txt"
python3 "${REPLAY}" "${RAW}" 80 24 --buffer main > "${TMPDIR_VT}/main.txt"

PASS=1
fail() { printf '  ✗ %s\n' "$1"; PASS=0; }

# A1 协议面：备用屏进出（字节级）
if LC_ALL=C grep -qF $'\x1b[?1049h' "${RAW}"; then
  printf '  ✓ A1a 进备用屏 ?1049h\n'
else
  fail "A1a 进备用屏 ?1049h 缺失"
fi
if LC_ALL=C grep -qF $'\x1b[?1049l' "${RAW}"; then
  printf '  ✓ A1b 退备用屏 ?1049l\n'
else
  fail "A1b 退备用屏 ?1049l 缺失"
fi

# A2–A7 自绘屏最终帧（alt 缓冲回放）
assert_alt() { # $1=编号 $2=期望文本
  if grep -qF -- "$2" "${TMPDIR_VT}/alt.txt"; then
    printf '  ✓ %s %s\n' "$1" "$2"
  else
    fail "$1 屏上未见：$2"
  fi
}
assert_alt "A2" "E2E-VT100-PROBE"
assert_alt "A3" "思考 (Reasoning)"
assert_alt "A4" "step-by-step"
assert_alt "A5" "E2E-VT100-OK"
assert_alt "A6" "E2E-VT100-OK"
assert_alt "A7" "mock/m1"

# A8 退出 dump（main 缓冲回放）：leave_dump 转录含正文
if grep -qF "E2E-VT100-OK" "${TMPDIR_VT}/main.txt"; then
  printf '  ✓ A8 退出 dump 含正文哨兵\n'
else
  fail "A8 退出 dump（main 帧）未见正文哨兵"
fi

if [ "${PASS}" = 1 ]; then
  printf 'PASS: fullscreen 虚拟终端断言 8/8（协议面 + 自绘屏 + 退出 dump）\n'
  exit 0
fi
printf '\n--- alt 屏最终帧 ---\n'
cat "${TMPDIR_VT}/alt.txt"
printf '\n--- mock log ---\n'
cat "${TMPDIR_VT}/mock.log"
exit 1
