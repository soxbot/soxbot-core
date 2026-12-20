#!/usr/bin/env bash
# e2e 用例：S6「首次运行直接进 onboard 向导，完成后直接进 TUI」。
#   场景：全新 SOXBOT_HOME（无 config.json / models.json）+ PTY 驱动裸 `soxbot`。
#   断言：
#     B1 脚本自动打印「先完成引导」并给出供应商清单（不再问 `[y/N]`）
#     B2 走完向导后 config.json / models.json 都写出来，且 defaultProvider 已改
#     B3 引导完成后**直接进入 TUI**（出现备用屏转义），无需用户再敲一次 `soxbot`
#     B4 全程不出现 `[y/N]`（旧的「创建默认配置吗」询问已移除）
#   另跑一条取消分支（C1）：向导里回车取消 ⇒ 不写盘、**不进备用屏**、rc=1
#   可重复、幂等：临时 SOXBOT_HOME + cleanup trap；SOXBOT_NO_LIVE_MODELS 禁网。
set -u -o pipefail
ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
BIN="${ROOT_DIR}/target/debug/soxbot"
TIMEOUT="${ROOT_DIR}/scripts/run-with-timeout.sh"

TMPDIR_S6="$(mktemp -d /tmp/soxbot-s6-XXXX)"
cleanup() {
  # 向导会往真实 keychain 写条目（macOS）——回滚它，避免污染开发者本机。
  if [ -f "${TMPDIR_S6}/kc.bak" ]; then
    security add-generic-password -U -s soxbot -a ANTHROPIC_API_KEY \
      -w "$(cat "${TMPDIR_S6}/kc.bak")" >/dev/null 2>&1 || true
  elif [ -f "${TMPDIR_S6}/kc.had" ]; then
    security delete-generic-password -s soxbot -a ANTHROPIC_API_KEY >/dev/null 2>&1 || true
  fi
  rm -rf "${TMPDIR_S6}"
}
trap cleanup EXIT

umask 077
if security find-generic-password -s soxbot -a ANTHROPIC_API_KEY -w \
  > "${TMPDIR_S6}/kc.bak" 2>/dev/null; then
  :
else
  rm -f "${TMPDIR_S6}/kc.bak"
  : > "${TMPDIR_S6}/kc.had"
fi

# ── 场景 1：首次运行 → 向导 → 进 TUI ──
HOME_S6="${TMPDIR_S6}/home"
mkdir -p "${HOME_S6}"

cat > "${TMPDIR_S6}/driver.py" <<'DRIVER'
import os, pty, select, subprocess, sys, time

BIN, HOME, RAW = sys.argv[1], sys.argv[2], sys.argv[3]
env = dict(os.environ, SOXBOT_HOME=HOME, LC_ALL="C.UTF-8", TERM="xterm-256color",
           LANG="C.UTF-8", SOXBOT_NO_LIVE_MODELS="1")
master, slave = pty.openpty()
# 裸 `soxbot`（不带子命令）——首跑应当自己进向导，然后进 TUI。
proc = subprocess.Popen([BIN], stdin=slave, stdout=slave, stderr=slave,
                        env=env, cwd="/tmp", preexec_fn=os.setsid)
os.close(slave)

buf = bytearray()
# 三步答案：选 2（Claude，API key 类）→ 填 key → 选 2（第 2 个模型）
answers = [b"2\r", b"sk-s6-e2e-fake\r", b"2\r"]
idx = 0
entered_tui = False
start = time.time()
while time.time() - start < 60:
    r, _, _ = select.select([master], [], [], 0.2)
    if r:
        try:
            chunk = os.read(master, 65536)
            if not chunk:
                break
            buf.extend(chunk)
        except OSError:
            break
    if idx < len(answers) and (b"number" in buf or b"Paste" in buf or b"API key" in buf):
        time.sleep(0.15)
        os.write(master, answers[idx])
        answers[idx] = b""
        idx += 1
    # 看到备用屏 ⇒ 已进入 TUI：发 ctrl-c 退出，避免永久等待。
    if not entered_tui and b"\x1b[?1049h" in buf:
        entered_tui = True
        time.sleep(0.6)
        os.write(master, b"\x03")
    if proc.poll() is not None:
        break
try:
    proc.wait(timeout=10)
except subprocess.TimeoutExpired:
    proc.kill()
open(RAW, "wb").write(bytes(buf))
print("driver: rc=%s bytes=%d entered_tui=%s" % (proc.returncode, len(buf), entered_tui))
sys.exit(0)
DRIVER

RAW="${TMPDIR_S6}/raw.bin"
SOXBOT_HOME="${HOME_S6}" bash "${TIMEOUT}" 75 python3 "${TMPDIR_S6}/driver.py" \
  "${BIN}" "${HOME_S6}" "${RAW}" > "${TMPDIR_S6}/driver.log" 2>&1
cat "${TMPDIR_S6}/driver.log"

PASS=1
fail() { printf '  ✗ %s\n' "$1"; PASS=0; }
ok() { printf '  ✓ %s\n' "$1"; }

CFG="${HOME_S6}/config.json"
MODELS="${HOME_S6}/models.json"
TEXT="$(cat "${RAW}" 2>/dev/null || true)"

# B1：首跑自动进向导（出现引导提示 + 供应商清单）
if printf '%s' "${TEXT}" | grep -q "先完成引导\|finish setup first"; then
  ok "B1 首跑自动进 onboard 向导（打印引导提示）"
else
  fail "B1 未出现引导提示"
fi
if printf '%s' "${TEXT}" | grep -q "选择供应商\|Pick a provider"; then
  ok "B1b 向导供应商清单已展示"
else
  fail "B1b 供应商清单缺失"
fi
if ! printf '%s' "${TEXT}" | grep -q "\[y/N\]"; then
  ok "B4 旧的 [y/N] 询问已移除"
else
  fail "B4 仍出现 [y/N] 询问"
fi

# B2：写盘完成且默认值已改
if [ -f "${CFG}" ] && [ -f "${MODELS}" ] && grep -q '"defaultProvider": "claude"' "${CFG}"; then
  ok "B2 向导写盘完成（config/models 都在，defaultProvider=claude）"
else
  fail "B2 向导未正确写盘"; cat "${CFG}" 2>/dev/null || true
fi

# B3：引导完成后**直接进 TUI**（备用屏转义）
if printf '%s' "${TEXT}" | grep -q $'\x1b\[?1049h'; then
  ok "B3 引导完成后直接进入 TUI（出现备用屏）"
else
  fail "B3 未进入 TUI（用户还得再敲一次 soxbot？）"
fi

# ── 场景 2（C1）：向导里回车取消 ⇒ 不写盘、不进备用屏、rc≠0 ──
HOME_C="${TMPDIR_S6}/home-cancel"
mkdir -p "${HOME_C}"
cat > "${TMPDIR_S6}/driver_cancel.py" <<'DRIVER'
import os, pty, select, subprocess, sys, time

BIN, HOME, RAW = sys.argv[1], sys.argv[2], sys.argv[3]
env = dict(os.environ, SOXBOT_HOME=HOME, LC_ALL="C.UTF-8", TERM="xterm-256color",
           LANG="C.UTF-8", SOXBOT_NO_LIVE_MODELS="1")
master, slave = pty.openpty()
proc = subprocess.Popen([BIN], stdin=slave, stdout=slave, stderr=slave,
                        env=env, cwd="/tmp", preexec_fn=os.setsid)
os.close(slave)
buf = bytearray()
sent = False
start = time.time()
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
    if not sent and (b"number" in buf or b"\xe9\x80\x89\xe6\x8b\xa9\xe4\xbe\x9b\xe5\xba\x94\xe5\x95\x86" in buf):
        time.sleep(0.15)
        os.write(master, b"\r")   # 空行 = 取消
        sent = True
    if proc.poll() is not None:
        break
try:
    proc.wait(timeout=10)
except subprocess.TimeoutExpired:
    proc.kill()
open(RAW, "wb").write(bytes(buf))
open(RAW + ".rc", "w").write(str(proc.returncode))
print("driver_cancel: rc=%s bytes=%d" % (proc.returncode, len(buf)))
sys.exit(0)
DRIVER

RAW_C="${TMPDIR_S6}/raw-cancel.bin"
SOXBOT_HOME="${HOME_C}" bash "${TIMEOUT}" 55 python3 "${TMPDIR_S6}/driver_cancel.py" \
  "${BIN}" "${HOME_C}" "${RAW_C}" > "${TMPDIR_S6}/driver_cancel.log" 2>&1
cat "${TMPDIR_S6}/driver_cancel.log"
TEXT_C="$(cat "${RAW_C}" 2>/dev/null || true)"
# 注意：driver 自己恒以 0 退出，soxbot 的退出码记在 `.rc` 旁路文件里。
RC_C="$(cat "${RAW_C}.rc" 2>/dev/null || echo missing)"

if [ "${RC_C}" -ne 0 ]; then
  ok "C1 取消后退出码非 0（rc=${RC_C}）"
else
  fail "C1 取消后仍报成功"
fi
if [ ! -f "${HOME_C}/config.json" ] && [ ! -f "${HOME_C}/models.json" ]; then
  ok "C1b 取消后未写盘"
else
  fail "C1b 取消却写了盘：$(ls "${HOME_C}")"
fi
if ! printf '%s' "${TEXT_C}" | grep -q $'\x1b\[?1049h'; then
  ok "C1c 取消后未进备用屏（不闪一次 TUI）"
else
  fail "C1c 取消后仍进了备用屏（会闪退）"
fi

if [ "${PASS}" = 1 ]; then
  printf 'PASS: S6 首跑引导 e2e 断言 8/8\n'
  exit 0
fi
printf '\n--- pty output ---\n'
cat "${TMPDIR_S6}/driver.log" 2>/dev/null || true
printf '\n--- pty output (cancel) ---\n'
cat "${TMPDIR_S6}/driver_cancel.log" 2>/dev/null || true
exit 1
