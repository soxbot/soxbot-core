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
# **#167 S6（R3 收尾遗漏）**：旧实现超时只 `kill "$child"` —— 只杀**直接子进程**，
# 其孙进程**全部孤儿化**继续跑。现场：`negative-tests.sh` 用 1800s 包 `cargo llvm-cov`，
# 超时触发时被杀的是 `cargo`，真正在跑的测试二进制 `soxbot_cli-*` 变成孤儿继续空转
# ⇒ 脚本"以为收完了"，用户看到的是「一直没结果」。本机实测曾积压 4 个 5 小时前的
# 孤儿 `soxbot_cli-*`（ppid=1，各累计 2 分钟以上 CPU），即历次超时的残骸。
#
# ⇒ 必须**整组**终止：`set -m` 让被包装命令进入**独立进程组**（pgid = 其 pid），
# 超时对 `-PGID` 发信号即覆盖全部后代。① ② 两条委托路径无需此处理——
# GNU `timeout` 自身即 `setpgid` 后按组发信号。
#
# ⚠️ **两个必须同时满足的约束**（实施中踩到，前者与后者互斥，故用 fd 分离）：
#   ① 门禁日志必须**无噪音**。`set -m` 打开了作业控制，bash 会在作业被信号杀死时
#      往**自己的** stderr 打一行 `line N: PID Terminated: 15  "$@"`。实测必现，
#      会污染所有门禁日志——而门禁日志正是 #167 的核心产出物（S1 把 `2>/dev/null`
#      换成落盘就是为了让失败可诊断，再往里灌噪音等于抵消 S1）。
#   ② 被包装命令的 stderr 必须**原样透传**。故不能简单把整个脚本的 stderr 关掉。
#   ⇒ 先把真实 stderr 备份到 **fd 3**，子进程起时显式继承（`2>&3`），随后才把 bash
#      自用的 stderr 关掉（`exec 2>/dev/null`）——作业通知随之被丢弃，而子进程的
#      错误输出仍落到真实 stderr（实测两路径均透传、噪音 0/6）。
#   ③ **子进程 stdin 必须显式接 `/dev/null`**（第 3 个约束，回归后补）。
#      不开作业控制时，bash 会把**后台命令**的 stdin 自动接到 `/dev/null`；一旦
#      `set -m` 让它成为真正的「后台作业」，就**不再自动重定向** ⇒ 子进程继承调用者
#      的终端，读 stdin 时被 **SIGTTIN 停住（STAT=T）**。实测现场：`gate.sh coverage`
#      的整条进程组（cargo-llvm-cov / cargo / 测试二进制）集体变 `T`、CPU 只走了
#      0.02s、日志 0 增量 —— 表现与「卡死」完全一致，比修之前更糟。
#      ⇒ 必须显式 `</dev/null` 才能恢复旧语义（实测：`read` 立即返回、进程正常退出）。
exec 3>&2
set -m
"$@" 2>&3 </dev/null &
child=$!
set +m
# 自此 bash 自身的作业通知一律丢弃（子进程已持有 fd 3 = 真实 stderr）。
exec 2>/dev/null

elapsed=0
while [ "$elapsed" -lt "$secs" ]; do
  # 子进程已结束 → 原样透传其退出码（不许吞掉）
  if ! kill -0 "$child" 2>/dev/null; then
    wait "$child" 2>/dev/null
    rc=$?
    exec 2>&3
    exit "$rc"
  fi
  sleep 1
  elapsed=$((elapsed + 1))
done

# 超时：先 TERM 给宽限，再 KILL；最终一律以 124 收口。
# **必须对进程组（`-PGID`）发信号**，否则孙进程逃逸（见上方 ③ 的注释）。
# 组内无此组时 `kill -TERM -N` 会失败，故保留对单进程的回退（防御 `set -m` 未生效）。
kill -TERM -"$child" 2>/dev/null || kill -TERM "$child" 2>/dev/null || true
grace=0
while [ "$grace" -lt 2 ] && kill -0 "$child" 2>/dev/null; do
  sleep 1
  grace=$((grace + 1))
done
kill -KILL -"$child" 2>/dev/null || kill -KILL "$child" 2>/dev/null || true
wait "$child" 2>/dev/null || true
exit 124
