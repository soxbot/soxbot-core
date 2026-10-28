#!/usr/bin/env bash
# e2e 用例：TC-AC12-1「四面一致」（#152 mock-hang；AC-12）。
#   场景：mock provider 恒回 200 + HTML banner（有 Content-Length）⇒ InvalidPayload
#         ⇒ 可重试 ×3（退避 1s/2s/4s）⇒ 耗尽 ⇒ 终态 Failed（契约 ③ 含 banner 摘要）。
#   四面：-p（json 缺省）/ --mode json 显式 / --mode rpc / TUI（--tui-mode regular + PTY）。
#   判据（AC-12）：四面皆有终态（进程在预算内退出，无「无终态驻留」）；
#         json 面 stdout 为交付契约（① 结论 + ③ 非（无））；rpc 面 stdout 为结构化帧；
#         TUI 面 stdout 含 ⟳ 重试提示（AC-6 禁静默）+ 终态契约。
#   对端独立观察（ADR-029 §8 教训）：mock 每accept一行 CONN ⇒ 断言请求计数 == 4。
#   本地可跑，不依赖托管 CI（R1）、不需 SOXBOT_API_KEY。
set -u -o pipefail
ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
BIN="${ROOT_DIR}/target/debug/soxbot"
MOCK="${ROOT_DIR}/tests/e2e/mock-provider.py"
TIMEOUT="${ROOT_DIR}/scripts/run-with-timeout.sh"

E2E_ASSERT_FOUR_FACES_TERMINAL=1
E2E_ASSERT_RPC_FRAME=1
E2E_ASSERT_TUI_RETRY_HINT=1
E2E_ASSERT_PEER_CONN_COUNT=4

PORT=""
MOCK_PID=""
FACES_OK=0

cleanup() {
  [ -n "${MOCK_PID}" ] && kill "${MOCK_PID}" 2>/dev/null
  rm -rf "$(ls -d /tmp/soxbot-t6-* 2>/dev/null)" 2>/dev/null
}
trap cleanup EXIT

start_mock() {
  PORT=$((20000 + RANDOM % 20000))
  python3 "${MOCK}" banner "${PORT}" > /tmp/soxbot-t6-mock-${PORT}.log 2>&1 &
  MOCK_PID=$!
  for _ in $(seq 1 50); do
    grep -q READY "/tmp/soxbot-t6-mock-${PORT}.log" 2>/dev/null && return 0
    sleep 0.1
  done
  printf '  mock 启动失败\n'; return 1
}

make_home() {
  local h="/tmp/soxbot-t6-home-$$-$1"
  mkdir -p "${h}/sessions" "${h}/logs"
  cat > "${h}/config.json" <<CFG
{"schema_version":1,"defaultProvider":"mock","defaultModel":"m1","defaultThinkingLevel":"off","sessionDir":"${h}/sessions","approval":{"mode":"ask"},"concurrency":{"max_concurrent_runs":1,"per_session_max":1,"queue_policy":"fifo"},"logging":{"level":"info","dir":"${h}/logs"}}
CFG
  cat > "${h}/models.json" <<MODELS
{"providers":{"mock":{"api":"openai-completions","baseUrl":"http://127.0.0.1:${PORT}","models":{"m1":{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}
MODELS
  printf '%s' "${h}"
}

run_cli_face() {
  # $1=面名 $2=超时秒 其后=soxbot 参数；stdout 契约/帧落 /tmp/soxbot-t6-out-$1
  local name="$1" secs="$2"; shift 2
  local h; h="$(make_home "${name}")"
  SOXBOT_HOME="${h}" bash "${TIMEOUT}" "${secs}" \
    "${BIN}" "$@" > "/tmp/soxbot-t6-out-${name}" 2> "/tmp/soxbot-t6-err-${name}"
  local rc=$?
  rm -rf "${h}"
  return "${rc}"
}

run_tui_face() {
  local secs="$1"
  local h; h="$(make_home tui)"
  local ws="/tmp/soxbot-t6-ws-$$"; mkdir -p "${ws}"
  (
    cd "${ws}" || exit 9
    export SOXBOT_HOME="${h}"
    # 钉 zh 面（AC-10：zh 逐字节冻结 ⇒ 断言锚定 zh 串必须配 locale 钉死；
    # 本缺陷实测：调用 shell LANG=en_US.UTF-8 ⇒ TUI 渲染英文 ⟳ retry ⇒ grep 必红）
    export LC_ALL="zh_CN.UTF-8" LANG="zh_CN.UTF-8"
    { sleep 2; printf '写一首俳句\r'; sleep "${secs}"; printf '\003'; sleep 2; } |
      script -q /tmp/soxbot-t6-out-tui "${BIN}" --tui-mode regular
  ) > /tmp/soxbot-t6-err-tui 2>&1
  local rc=$?
  rm -rf "${h}" "${ws}"
  return "${rc}"
}

main() {
  [ -x "${BIN}" ] || cargo build -q -p soxbot-cli || { printf 'tc-ac12: 构建失败\n'; exit 2; }
  command -v python3 >/dev/null || { printf 'tc-ac12: 缺 python3\n'; exit 2; }
  start_mock || exit 2

  # ── 面 1：-p（json 缺省）──
  run_cli_face p 120 -p "写一首俳句"; rc=$?
  local out; out="$(cat /tmp/soxbot-t6-out-p)"
  if [ "${rc}" -eq 124 ]; then printf '  面 -p：超时（无终态驻留）✗\n'; exit 1; fi
  if [ "${rc}" -eq 1 ] && printf '%s' "${out}" | grep -q '① 结论：' \
     && printf '%s' "${out}" | grep -q '载荷无效' \
     && printf '%s' "${out}" | grep -q 'e2e-gateway-banner-page' \
     && ! printf '%s' "${out}" | grep -q '③ 未完成/风险：（无）'; then
    printf '  面 -p（json 缺省）✓ rc=1 + 契约 ①/③ 含 banner 摘要\n'; FACES_OK=$((FACES_OK+1))
  else
    printf '  面 -p（json 缺省）✗ rc=%s\n%s\n' "${rc}" "${out}"; exit 1
  fi

  # ── 面 2：--mode json 显式（同路径锁定）──
  run_cli_face json 120 -p "写一首俳句" --mode json; rc=$?
  out="$(cat /tmp/soxbot-t6-out-json)"
  if [ "${rc}" -eq 124 ]; then printf '  面 json：超时（无终态驻留）✗\n'; exit 1; fi
  if [ "${rc}" -eq 1 ] && printf '%s' "${out}" | grep -q '① 结论：' \
     && printf '%s' "${out}" | grep -q '载荷无效'; then
    printf '  面 --mode json ✓ rc=1 + 契约终态\n'; FACES_OK=$((FACES_OK+1))
  else
    printf '  面 --mode json ✗ rc=%s\n%s\n' "${rc}" "${out}"; exit 1
  fi

  # ── 面 3：--mode rpc（结构化帧收口）──
  run_cli_face rpc 120 -p "写一首俳句" --mode rpc; rc=$?
  if [ "${rc}" -eq 124 ]; then printf '  面 rpc：超时（无终态驻留）✗\n'; exit 1; fi
  # 帧字节 = 4B BE 长度前缀 + protobuf；可移植判非文本字节（macOS grep 无 -P）。
  local nonprint
  nonprint="$(LC_ALL=C tr -d '\11\12\15\40-\176' < /tmp/soxbot-t6-out-rpc | wc -c | tr -d ' ')"
  if [ "${rc}" -eq 1 ] && [ -s /tmp/soxbot-t6-out-rpc ] && [ "${nonprint}" -gt 0 ]; then
    printf '  面 --mode rpc ✓ rc=1 + 非空结构化帧\n'; FACES_OK=$((FACES_OK+1))
  else
    printf '  面 --mode rpc ✗ rc=%s 字节=%s\n' "${rc}" "$(wc -c < /tmp/soxbot-t6-out-rpc)"; exit 1
  fi

  # ── 面 4：TUI（PTY + regular 模式）──
  run_tui_face 15; rc=$?
  out="$(cat /tmp/soxbot-t6-out-tui)"
  if [ "${rc}" -eq 124 ]; then printf '  面 TUI：超时（无终态驻留）✗\n'; exit 1; fi
  if printf '%s' "${out}" | grep -qa '⟳ 第 1 次重试' \
     && printf '%s' "${out}" | grep -qa '⟳ 第 3 次重试' \
     && printf '%s' "${out}" | grep -qa '③ 未完成/风险：' \
     && printf '%s' "${out}" | grep -qa 'e2e-gateway-banner-page'; then
    printf '  面 TUI ✓ 重试提示（AC-6）+ 终态契约\n'; FACES_OK=$((FACES_OK+1))
  else
    printf '  面 TUI ✗ rc=%s\n' "${rc}"
    printf '%s' "${out}" | grep -a '⟳\|①\|③' | head -5
    exit 1
  fi

  # ── 对端独立观察：请求计数 == 4（1 原始 + 3 重试；ADR-029 §8）──
  # 四次面共用同一 mock（端口不变）；4 面 × 4 连接 = 16。
  local conns; conns="$(grep -c CONN "/tmp/soxbot-t6-mock-${PORT}.log")"
  if [ "${conns}" -eq $((E2E_ASSERT_PEER_CONN_COUNT * 4)) ]; then
    printf '  对端观察 ✓ 请求计数 4 面 × 4 = %s\n' "${conns}"
  else
    printf '  对端观察 ✗ CONN=%s（期望 %s）\n' "${conns}" "$((E2E_ASSERT_PEER_CONN_COUNT * 4))"; exit 1
  fi

  printf '[tc-ac12] 四面终态齐备（%s/4）✓\n' "${FACES_OK}"
}

main "$@"
