#!/usr/bin/env bash
# e2e 用例：TUI 审批面板（业主 2026-12 需求）。
#
# 需求原话：「当执行命令需要用户审批的时候，回显不明显……需要在输入框上方，显示
# 审批的几个选项，横排 [批准-一次] [批准 - 本会话] [拒绝]……一定要明确显示出来
# 让用户选」。
#
# 改造前的呈现：只有 `sb.push` 进 transcript 的两行文本——随内容增长被顶走、且与
# 普通输出无视觉区隔 ⇒ 用户会漏看（本次改动的根因）。
#
# 场景：mock-tool-call.py 让 mock 发起 bash tool_call（echo ADR30_INJECT_PAYLOAD）
#       → soxbot 请求审批（config approval.mode=ask）→ 虚拟终端回放读最终帧。
# 断言（都拍在 alt 屏自绘帧上）：
#   B1 面板标题（zh 面）：`需要你批准这条 bash 命令`
#   B2 命令原文回显：`ADR30_INJECT_PAYLOAD`
#   B3 三个按钮**横排**且都在：`[ y ]` / `[ a ]` / `[ n ]`
#   B4 面板在**输入框上方**（按钮行的行号 < 输入框上边框的行号）
#   B5 三按钮次序 y → a → n
#
# 可重复、幂等：临时 HOME + 随机端口 + cleanup trap；无真实 LLM、不烧 token。
set -u -o pipefail
ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
BIN="${ROOT_DIR}/target/debug/soxbot"
MOCK="${ROOT_DIR}/tests/e2e/mock-tool-call.py"
REPLAY="${ROOT_DIR}/tests/e2e/vt100-replay.py"
TIMEOUT="${ROOT_DIR}/scripts/run-with-timeout.sh"

TMPDIR_AP="$(mktemp -d /tmp/soxbot-appr-XXXX)"
PORT=""; MOCK_PID=""; BODYDIR=""
cleanup() {
  [ -n "${MOCK_PID}" ] && kill "${MOCK_PID}" 2>/dev/null
  rm -rf "${TMPDIR_AP}" "${BODYDIR}"
}
trap cleanup EXIT

[ -x "${BIN}" ] || cargo build -q -p soxbot-cli || { printf 'approval: 构建失败\n'; exit 2; }

PORT=$((23000 + RANDOM % 20000))
BODYDIR="$(mktemp -d /tmp/soxbot-appr-body-XXXX)"
python3 "${MOCK}" "${PORT}" "${BODYDIR}" > "${TMPDIR_AP}/mock.log" 2>&1 &
MOCK_PID=$!
for _ in $(seq 1 50); do
  grep -q READY "${TMPDIR_AP}/mock.log" 2>/dev/null && break
  sleep 0.1
done
grep -q READY "${TMPDIR_AP}/mock.log" || { printf 'approval: mock 启动失败\n'; cat "${TMPDIR_AP}/mock.log"; exit 2; }

HOME_AP="${TMPDIR_AP}/home"
mkdir -p "${HOME_AP}/sessions" "${HOME_AP}/logs"
# approval.mode = ask ⇒ 每个工具调用都要用户批准（本用例的前提）。
cat > "${HOME_AP}/config.json" <<CFG
{"schema_version":1,"defaultProvider":"mock","defaultModel":"m1","defaultThinkingLevel":"off","sessionDir":"${HOME_AP}/sessions","approval":{"mode":"ask"},"concurrency":{"max_concurrent_runs":1,"per_session_max":1,"queue_policy":"fifo"},"logging":{"level":"info","dir":"${HOME_AP}/logs"}}
CFG
cat > "${HOME_AP}/models.json" <<MODELS
{"providers":{"mock":{"api":"openai-completions","baseUrl":"http://127.0.0.1:${PORT}","models":{"m1":{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}
MODELS

# PTY 驱动：启动 TUI → 发一条消息 → 等审批面板上屏（字节流出现 `[ y ]`）→ 截图 → ctrl+c 退出。
cat > "${TMPDIR_AP}/driver.py" <<'DRIVER'
import fcntl, os, pty, select, signal, struct, subprocess, sys, termios, time

BIN, HOME, RAW = sys.argv[1], sys.argv[2], sys.argv[3]
TIOCSWINSZ = termios.TIOCSWINSZ
master, slave = pty.openpty()
fcntl.ioctl(slave, TIOCSWINSZ, struct.pack("HHHH", 24, 100, 0, 0))
try:
    fcntl.ioctl(master, TIOCSWINSZ, struct.pack("HHHH", 24, 100, 0, 0))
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
saw_panel_at = None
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
        os.write(master, "run a command\r".encode())
        sent_input = True
    # 面板上屏判据：按钮字节出现（任意一帧）⇒ 再等 2s 让画面稳住再截图退出。
    if saw_panel_at is None and b"[ y ]" in data:
        saw_panel_at = time.time()
    if saw_panel_at and not sent_quit and time.time() - saw_panel_at > 2:
        os.write(master, b"\x03")  # ctrl+c：退出 TUI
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
print("driver: bytes=%d input=%s panel=%s quit=%s"
      % (len(buf), sent_input, saw_panel_at is not None, sent_quit))
DRIVER

RAW="${TMPDIR_AP}/raw.bin"
SOXBOT_HOME="${HOME_AP}" bash "${TIMEOUT}" 45 python3 "${TMPDIR_AP}/driver.py" \
  "${BIN}" "${HOME_AP}" "${RAW}" > "${TMPDIR_AP}/driver.log" 2>&1
DRIVER_RC=$?
cat "${TMPDIR_AP}/driver.log"
if [ "${DRIVER_RC}" -eq 124 ] || [ ! -s "${RAW}" ]; then
  printf 'approval: 驱动超时或无字节流 ✗\n'
  printf -- '--- mock log ---\n'; cat "${TMPDIR_AP}/mock.log"
  exit 1
fi

python3 "${REPLAY}" "${RAW}" 100 24 --buffer alt > "${TMPDIR_AP}/alt.txt"

PASS=1
fail() { printf '  ✗ %s\n' "$1"; PASS=0; }
ok() { printf '  ✓ %s\n' "$1"; }

grep -qF -- "需要你批准这条 bash 命令" "${TMPDIR_AP}/alt.txt" \
  && ok "B1 面板标题上屏" || fail "B1 面板标题未见（审批提示不够显眼）"
grep -qF -- "ADR30_INJECT_PAYLOAD" "${TMPDIR_AP}/alt.txt" \
  && ok "B2 命令原文回显" || fail "B2 命令原文未见"
for b in "[ y ]" "[ a ]" "[ n ]"; do
  grep -qF -- "${b}" "${TMPDIR_AP}/alt.txt" \
    && ok "B3 按钮 ${b}" || fail "B3 按钮缺失：${b}"
done

# B4/B5：按钮在输入框上方，且次序 y→a→n（按 alt 屏行号判）。
python3 - "${TMPDIR_AP}/alt.txt" <<'PY' || PASS=0
import sys
rows = open(sys.argv[1], encoding="utf-8", errors="replace").read().split("\n")
ys = [i for i, r in enumerate(rows) if "[ y ]" in r]
as_ = [i for i, r in enumerate(rows) if "[ a ]" in r]
ns = [i for i, r in enumerate(rows) if "[ n ]" in r]
borders = [i for i, r in enumerate(rows) if r.strip() and len(r.strip()) > 10 and set(r.strip()) == {"─"}]
if not (ys and as_ and ns):
    print("  ✗ B4 按钮行未找到"); sys.exit(1)
row = ys[0]
if not (as_ and ns and row == as_[0] == ns[0]):
    print(f"  ✗ B5 三按钮不在一行（y={ys} a={as_} n={ns}）——要求横排"); sys.exit(1)
if not borders:
    print("  ✗ B4 未找到输入框边框行"); sys.exit(1)
# 输入框上边框 = 面板行下方的第一条纯横线。
above = min((b for b in borders if b > row), default=None)
if above is None or above <= row:
    print(f"  ✗ B4 面板行({row})不在输入框上方（边框={borders}）"); sys.exit(1)
line = rows[row]
if not (line.find("[ y ]") < line.find("[ a ]") < line.find("[ n ]")):
    print(f"  ✗ B5 按钮次序应为 y→a→n：{line!r}"); sys.exit(1)
print(f"  ✓ B4 面板在输入框上方（面板行 {row} < 上边框 {above}）")
print("  ✓ B5 三按钮横排且次序 y→a→n")
PY

if [ "${PASS}" = 1 ]; then
  printf 'PASS: 审批面板——输入框上方横排三按钮，明确可见\n'
  exit 0
else
  printf '\n--- alt 屏文本 ---\n'; cat "${TMPDIR_AP}/alt.txt"
  exit 1
fi
