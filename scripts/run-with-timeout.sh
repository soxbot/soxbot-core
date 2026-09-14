#!/usr/bin/env bash
# ============================================================================
# run-with-timeout.sh —— 仓库内**可移植**超时包装（Issue #13 §3 / §5）
#
# 用途：AC-D1 / AC-D4a / AC-D4b 以及一切非交互门禁命令的超时控制。
#
# 背景：本机 macOS 无 GNU `timeout`（裸 `timeout` 实测 exit 127，命令**不可执行**）；
#       而门禁不得依赖 coreutils。故提供本包装，按下列优先级选择实现：
#
#   ① 有 `timeout`   → 委托之（GNU coreutils / busybox 实现均可）
#   ② 有 `gtimeout`  → 委托之（macOS + brew coreutils）
#   ③ 都没有         → **纯 bash 回退**（后台执行 + 轮询 + TERM→KILL）
#
# 语义契约（AC-D1 与 §5 TC-D6-1 以此为唯一判据）：
#   - 超时     → 退出码 **124**（与 GNU timeout 约定一致）
#   - 未超时   → **原样透传**被包装命令的退出码
#   - 参数     → `<秒> <命令> [参数...]`；秒必须为非负整数（否则 exit 2）
#
# 用法：
#   scripts/run-with-timeout.sh 120 pi -p --tools read,grep,find,ls "<指令>"
#   scripts/run-with-timeout.sh 1 sleep 5; echo $?    # → 124
#
# bash 兼容性：只用 bash 3.2 可用特性（macOS /bin/bash）。
# ============================================================================
set -u

if [ "$#" -lt 2 ]; then
  printf 'usage: run-with-timeout.sh <seconds> <command> [args...]\n' >&2
  exit 2
fi

secs="$1"
shift

case "$secs" in
  '' | *[!0-9]*)
    printf 'run-with-timeout: 秒数必须是非负整数：%s\n' "$secs" >&2
    exit 2
    ;;
esac

# ① GNU coreutils / busybox
if command -v timeout >/dev/null 2>&1; then
  exec timeout "$secs" "$@"
fi

# ② macOS + brew coreutils
if command -v gtimeout >/dev/null 2>&1; then
  exec gtimeout "$secs" "$@"
fi

# ── ③ 纯 bash 回退（无 coreutils）──────────────────────────────────────────
"$@" &
child=$!

elapsed=0
while [ "$elapsed" -lt "$secs" ]; do
  # 子进程已结束 → 原样透传其退出码（不许吞掉）
  if ! kill -0 "$child" 2>/dev/null; then
    wait "$child"
    exit $?
  fi
  sleep 1
  elapsed=$((elapsed + 1))
done

# 超时：先 TERM 给宽限，再 KILL；最终一律以 124 收口
kill -TERM "$child" 2>/dev/null || true
grace=0
while [ "$grace" -lt 2 ] && kill -0 "$child" 2>/dev/null; do
  sleep 1
  grace=$((grace + 1))
done
kill -KILL "$child" 2>/dev/null || true
wait "$child" 2>/dev/null || true
exit 124
