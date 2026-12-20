#!/usr/bin/env bash
# e2e 用例：`soxbot onboard` 行式向导（plan-onboard-provider-login S1 / AC-2c / AC-7）。
#   场景：隔离 SOXBOT_HOME + PTY 驱动；走完「选供应商 → 填 mock key → 选模型」三步。
#   断言：
#     A1 退出码 0；A2 models.json 出现 openrouter 段（api/baseUrl/apiKey=$VAR）
#     A3 config.json 的 defaultProvider/defaultModel 已改；A4 明文 key 不进任何文件
#     A5 非交互（stdin 非 tty）直接拒绝且不写盘
#   可重复、幂等：临时 SOXBOT_HOME + cleanup trap；无真实网络（mock key 仅本地）。
set -u -o pipefail
ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
BIN="${ROOT_DIR}/target/debug/soxbot"
TIMEOUT="${ROOT_DIR}/scripts/run-with-timeout.sh"

TMPDIR_OB="$(mktemp -d /tmp/soxbot-onboard-XXXX)"
cleanup() {
  # 回滚测试对真实 keychain 的改动（e2e 会写 service=soxbot / account=ANTHROPIC_API_KEY）。
  if [ -f "${TMPDIR_OB}/kc.bak" ]; then
    security add-generic-password -U -s soxbot -a ANTHROPIC_API_KEY \
      -w "$(cat "${TMPDIR_OB}/kc.bak")" >/dev/null 2>&1 || true
  elif [ -f "${TMPDIR_OB}/kc.had" ]; then
    security delete-generic-password -s soxbot -a ANTHROPIC_API_KEY >/dev/null 2>&1 || true
  fi
  rm -rf "${TMPDIR_OB}"
}
trap cleanup EXIT

# 测试前：记录真实条目是否存在（存在则 0600 暂存以便恢复；不存在则占位标记）。
umask 077
if security find-generic-password -s soxbot -a ANTHROPIC_API_KEY -w \
  > "${TMPDIR_OB}/kc.bak" 2>/dev/null; then
  : # 原有条目存在：cleanup 会写回
else
  rm -f "${TMPDIR_OB}/kc.bak"
  : > "${TMPDIR_OB}/kc.had"
fi

HOME_OB="${TMPDIR_OB}/home"
mkdir -p "${HOME_OB}"

cat > "${TMPDIR_OB}/driver.py" <<'DRIVER'
import os, pty, select, subprocess, sys, time

BIN, HOME, RAW = sys.argv[1], sys.argv[2], sys.argv[3]
env = dict(os.environ, SOXBOT_HOME=HOME, LC_ALL="C.UTF-8", TERM="xterm-256color",
           SOXBOT_NO_LIVE_MODELS="1")  # 不连网（live 列表回落目录，结果确定）
master, slave = pty.openpty()
proc = subprocess.Popen([BIN, "onboard"], stdin=slave, stdout=slave, stderr=slave,
                        env=env, cwd="/tmp", preexec_fn=os.setsid)
os.close(slave)

buf = bytearray()
answers = [b"2\r", b"sk-onboard-e2e-fake\r", b"2\r"]
idx = 0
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
    # 每个提示出现后给一条答案
    if idx < len(answers) and (b"number" in buf or b"Paste" in buf or b"API key" in buf):
        time.sleep(0.15)
        os.write(master, answers[idx])
        answers[idx] = b""  # 只答一次
        idx += 1
        buf.extend(b"")  # no-op
    if proc.poll() is not None:
        break
try:
    proc.wait(timeout=5)
except subprocess.TimeoutExpired:
    proc.kill()
open(RAW, "wb").write(bytes(buf))
print("driver: rc=%s bytes=%d" % (proc.returncode, len(buf)))
sys.exit(0 if proc.returncode == 0 else 1)
DRIVER

RAW="${TMPDIR_OB}/raw.bin"
SOXBOT_HOME="${HOME_OB}" bash "${TIMEOUT}" 45 python3 "${TMPDIR_OB}/driver.py" \
  "${BIN}" "${HOME_OB}" "${RAW}" > "${TMPDIR_OB}/driver.log" 2>&1
RC=$?
cat "${TMPDIR_OB}/driver.log"

PASS=1
fail() { printf '  ✗ %s\n' "$1"; PASS=0; }
ok() { printf '  ✓ %s\n' "$1"; }

[ "${RC}" -eq 0 ] && ok "A1 onboard 退出码 0" || fail "A1 onboard 退出码=${RC}"

MODELS="${HOME_OB}/models.json"
CFG="${HOME_OB}/config.json"
if [ -f "${MODELS}" ] && grep -q '"claude"' "${MODELS}"; then
  ok "A2 models.json 含 claude 段"
else
  fail "A2 models.json 缺 claude 段"; cat "${MODELS}" 2>/dev/null || true
fi
if grep -q '"apiKey": "\$ANTHROPIC_API_KEY"' "${MODELS}" 2>/dev/null; then
  ok "A2b apiKey 为 \$ENV 引用（R13）"
else
  fail "A2b apiKey 不是 \$ENV 引用"
fi
if grep -q '"baseUrl": "https://api.anthropic.com"' "${MODELS}" 2>/dev/null; then
  ok "A2c baseUrl 不带尾 /v1"
else
  fail "A2c baseUrl 不符合约定"
fi
if grep -q '"defaultProvider": "claude"' "${CFG}" 2>/dev/null; then
  ok "A3 config.json defaultProvider=claude"
else
  fail "A3 config.json defaultProvider 未改"
fi
if grep -q '"defaultModel": "claude-sonnet-5-5"' "${CFG}" 2>/dev/null; then
  ok "A3b config.json defaultModel=claude-sonnet-5-5（第 2 项，catalog 数据）"
else
  fail "A3b config.json defaultModel 未改"; cat "${CFG}" 2>/dev/null || true
fi
if ! grep -rq "sk-onboard-e2e-fake" "${HOME_OB}" 2>/dev/null; then
  ok "A4 明文 key 不落盘（不在 SOXBOT_HOME 任何文件）"
else
  fail "A4 明文 key 泄漏到磁盘文件"
fi
# A6（S2 / D4）：凭据写进存储的同一动作把 useKeychain 打开（否则写了没人读）。
if grep -q '"useKeychain": true' "${CFG}" 2>/dev/null; then
  ok "A6 config.json useKeychain=true（凭据会被真正读取）"
else
  fail "A6 config.json 缺 useKeychain=true"; cat "${CFG}" 2>/dev/null || true
fi

# A7（S5）：目录命中的模型写 `capsSource: catalog`（live 新出现者才写 assumed）。
if grep -q '"capsSource": "catalog"' "${MODELS}" 2>/dev/null && ! grep -q '"capsSource": "assumed"' "${MODELS}" 2>/dev/null; then
  ok "A7 capsSource=catalog（未连网 ⇒ 无 assumed 模型）"
else
  fail "A7 capsSource 标注异常"; cat "${MODELS}" 2>/dev/null || true
fi

# A5 非交互拒绝 + 不写盘
HOME_NI="${TMPDIR_OB}/home-ni"
mkdir -p "${HOME_NI}"
SOXBOT_HOME="${HOME_NI}" "${BIN}" onboard < /dev/null > "${TMPDIR_OB}/ni.out" 2>&1
NI_RC=$?
if [ "${NI_RC}" -ne 0 ] && [ ! -f "${HOME_NI}/models.json" ] && [ ! -f "${HOME_NI}/config.json" ]; then
  ok "A5 非交互拒绝（rc=${NI_RC}）且未写盘"
else
  fail "A5 非交互行为异常（rc=${NI_RC}）"
fi

if [ "${PASS}" = 1 ]; then
  printf 'PASS: onboard 向导 e2e 断言 10/10\n'
  exit 0
fi
printf '\n--- pty output ---\n'
cat "${TMPDIR_OB}/driver.log" 2>/dev/null || true
exit 1
