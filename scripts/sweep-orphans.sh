#!/usr/bin/env bash
# ============================================================================
# sweep-orphans.sh —— 门禁收尾：回收测试残留的孤儿进程
#
# 【为什么】测试代码会 spawn `soxbot runtime start`（daemon）与测试二进制；某些用例
#   在失败 / 超时路径上没有 kill+wait，或 kill 的是 cargo 而孙进程逃逸（见
#   `run-with-timeout.sh` ③ 的同型事故）⇒ 它们变成 **ppid=1 的孤儿**继续空转。
#   实测（2027-01-01）一次清扫抓到 **30 个**，最长存活 **4 天 5 小时**：11 个
#   `runtime start`（各占一批 loopback 监听端口）+ 17 个测试二进制 + 2 个 `tee`。
#
# 【判据（三重，全部满足才杀 —— 少一条都可能误杀）】
#   ① ppid == 1                    父进程已退出 ⇒ 孤儿，不可能是当前活跃测试的子进程
#   ② argv 落在 <repo>/target/ 下  只碰本仓构建产物（相对 `./target/` 亦算）
#   ③ 若 argv 含 `runtime start` ⇒ SOXBOT_HOME 必须是**临时目录**
#      （`…/T/tmp.*` 或 `/tmp/…`）；取不到 SOXBOT_HOME ⇒ **跳过**（fail-closed）
#   —— ③ 是安全闸：用户自己的 daemon（SOXBOT_HOME 未设或指向 `~/.soxbot`）ppid 也可能
#      是 1（`nohup … &` 后 shell 退出），清掉它会让真实会话断线。**绝不动**。
#
# 【不是判据放宽】不改任何阈值、不跳测、不动断言；只回收残留。
#
# 用法：
#   bash scripts/sweep-orphans.sh            # 清扫（TERM → 宽限 → KILL）
#   bash scripts/sweep-orphans.sh --dry-run  # 只列不杀
#   bash scripts/sweep-orphans.sh --self-test  # 反假自测（造真孤儿，双向）
#
# bash 兼容性：只用 bash 3.2 可用特性（macOS /bin/bash）。
# ============================================================================
set -u -o pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TARGET_PREFIX="${ROOT}/target/"

DRY=0
SELF_TEST=0

usage() {
  cat <<'USAGE'
用法: bash scripts/sweep-orphans.sh [选项]

选项:
  --dry-run    只列出会被回收的 pid，不发送信号
  --self-test  反假自测：造真孤儿验证「该杀的杀 / 不该杀的不杀」
  --help, -h   打印本帮助

判据: ppid=1 ∧ argv 在 <repo>/target/ 下 ∧（若为 `runtime start` 则 SOXBOT_HOME 必须是临时目录）
USAGE
}

# 候选枚举：ppid=1 ∧ 路径命中本仓 target/。输出 `<pid>\t<is_runtime_start>`
list_candidates() {
  ps -ww -eo pid=,ppid=,command= 2>/dev/null | LC_ALL=C awk -v pfx="${TARGET_PREFIX}" '
    $2 == 1 {
      a0 = $3
      if (index($0, pfx) > 0 || a0 ~ /^(\.\/)?target\//) {
        rs = ($0 ~ /runtime start/) ? 1 : 0
        printf "%s\t%s\n", $1, rs
      }
    }'
}

# 取某进程的环境变量值（Linux: /proc；Darwin: ps -E）。取不到 ⇒ 空串
env_of_pid() { # $1=pid $2=变量名
  local pid="$1" name="$2" v=""
  if [ -r "/proc/${pid}/environ" ]; then
    v="$(LC_ALL=C tr '\0' '\n' <"/proc/${pid}/environ" 2>/dev/null | LC_ALL=C sed -n "s/^${name}=//p" | head -1)"
  else
    v="$(ps -E -p "${pid}" 2>/dev/null | LC_ALL=C tr ' ' '\n' | LC_ALL=C sed -n "s/^${name}=//p" | head -1)"
  fi
  printf '%s' "${v}"
}

# 是否临时目录（测试用 SOXBOT_HOME）。空串 ⇒ 非临时（fail-closed ⇒ 不杀）
is_temp_home() { # $1=路径
  case "${1}" in
  '') return 1 ;;
  */T/tmp.* | /tmp/* | /private/tmp/* | /var/folders/*/T/* | /private/var/folders/*/T/*) return 0 ;;
  *) return 1 ;;
  esac
}

KILLED=0
SKIPPED_USER_DAEMON=0
TMPDIRS_SWEPT=0

sweep() {
  local pid rs home line
  while IFS= read -r line; do
    [ -n "${line}" ] || continue
    pid="${line%%	*}"
    rs="${line#*	}"
    if [ "${rs}" = "1" ]; then
      home="$(env_of_pid "${pid}" SOXBOT_HOME)"
      if ! is_temp_home "${home}"; then
        SKIPPED_USER_DAEMON=$((SKIPPED_USER_DAEMON + 1))
        printf 'sweep-orphans: 跳过 pid=%s（runtime start 且 SOXBOT_HOME 非临时：%s）\n' "${pid}" "${home:-<未设>}"
        continue
      fi
    fi
    if [ "${DRY}" = "1" ]; then
      printf 'sweep-orphans: [dry] 会回收 pid=%s\n' "${pid}"
      KILLED=$((KILLED + 1))
      continue
    fi
    kill -TERM "${pid}" 2>/dev/null || true
    sleep 1
    if kill -0 "${pid}" 2>/dev/null; then
      kill -KILL "${pid}" 2>/dev/null || true
    fi
    KILLED=$((KILLED + 1))
  done <<<"$(list_candidates)"
  sweep_stale_tmpdirs
  printf 'sweep-orphans: 回收=%s 跳过（用户 daemon）=%s 陈旧临时目录=%s\n' \
    "${KILLED}" "${SKIPPED_USER_DAEMON}" "${TMPDIRS_SWEPT}"
}

# 陈旧临时目录清扫（ADR-217）：`negative-tests.sh` 的 TMP_BASE 是
# `mktemp -d "${TMPDIR:-/tmp}/soxbot-negatives.XXXXXX"`，由 `trap cleanup EXIT` 删。
# 但进程被 **SIGKILL**（整组终止的第二步 / 用户 kill -9）时 trap 不执行 ⇒ 目录泄漏，
# 而**没有任何机制清理它**（grep 确认全仓无清理点）。
# 判据：名字匹配 `soxbot-negatives.*` **且** mtime 早于 24 小时（正在跑的那份不动）。
sweep_stale_tmpdirs() {
  local base d
  for base in "${TMPDIR:-/tmp}" /tmp; do
    [ -d "${base}" ] || continue
    for d in "${base}"/soxbot-negatives.*; do
      [ -d "${d}" ] || continue
      if [ -n "$(find "${d}" -maxdepth 0 -mtime +0 2>/dev/null)" ]; then
        if [ "${DRY}" = "1" ]; then
          printf 'sweep-orphans: [dry] 会清陈旧临时目录 %s\n' "${d}"
        else
          rm -rf "${d}" 2>/dev/null || true
        fi
        TMPDIRS_SWEPT=$((TMPDIRS_SWEPT + 1))
      fi
    done
  done
  return 0
}

# ── 反假自测：造真孤儿（ppid=1 ∧ argv 在 target/ 下），双向 ──────────────────
self_test() {
  local script="${ROOT}/target/.sweep-selftest.sh"
  local pidfile="${ROOT}/target/.sweep-selftest.pid"
  local pid rc=0
  printf '#!/bin/sh\nsleep 300\n' >"${script}" || return 1
  chmod +x "${script}"

  # ① 正向：普通孤儿（无 runtime start）⇒ 必须被回收
  #   子进程必须重定向 stdout/stderr ⇒ 否则它继承调用方的输出管道，
  #   调用方（如 `| tail`）会一直等不到 EOF 而挂死（实测踩过：`sleep 300` 占管道）。
  ( "${script}" >/dev/null 2>&1 </dev/null & echo $! >"${pidfile}" ) 2>/dev/null
  sleep 1
  pid="$(cat "${pidfile}" 2>/dev/null)"
  if [ -n "${pid}" ] && kill -0 "${pid}" 2>/dev/null; then
    if list_candidates | LC_ALL=C grep -q "^${pid}	"; then
      printf '[PASS] self-test ① 正向：普通孤儿 pid=%s 被候选枚举命中\n' "${pid}"
    else
      printf '[FAIL] self-test ① 正向：普通孤儿 pid=%s 未被枚举（判据失效）\n' "${pid}"
      rc=1
    fi
  else
    printf '[FAIL] self-test ① 正向：造不出孤儿（pid=%s 未存活）\n' "${pid}"
    rc=1
  fi
  DRY=0
  sweep >/dev/null 2>&1
  if [ -n "${pid}" ] && kill -0 "${pid}" 2>/dev/null; then
    printf '[FAIL] self-test ① 正向：sweep 后 pid=%s 仍存活\n' "${pid}"
    kill -KILL "${pid}" 2>/dev/null || true
    rc=1
  else
    printf '[PASS] self-test ① 正向：sweep 后孤儿已回收\n'
  fi

  # ② 反向：`runtime start` + 非临时 SOXBOT_HOME ⇒ 必须**跳过**（用户 daemon 保护）
  ( SOXBOT_HOME=/Users/nobody/.soxbot "${script}" runtime start >/dev/null 2>&1 </dev/null & echo $! >"${pidfile}" ) 2>/dev/null
  sleep 1
  pid="$(cat "${pidfile}" 2>/dev/null)"
  if [ -n "${pid}" ] && kill -0 "${pid}" 2>/dev/null; then
    if list_candidates | LC_ALL=C grep -q "^${pid}	1$"; then
      printf '[PASS] self-test ② 反向：runtime start 孤儿 pid=%s 被识别为 runtime start\n' "${pid}"
    else
      printf '[FAIL] self-test ② 反向：runtime start 孤儿 pid=%s 未被识别\n' "${pid}"
      rc=1
    fi
  else
    printf '[FAIL] self-test ② 反向：造不出 runtime start 孤儿\n'
    rc=1
  fi
  KILLED=0
  SKIPPED_USER_DAEMON=0
  sweep >/dev/null 2>&1
  if [ -n "${pid}" ] && kill -0 "${pid}" 2>/dev/null; then
    printf '[PASS] self-test ② 反向：非临时 SOXBOT_HOME 的 runtime start **未被杀**\n'
    kill -KILL "${pid}" 2>/dev/null || true
  else
    printf '[FAIL] self-test ② 反向：用户 daemon 被误杀（安全闸失效）\n'
    rc=1
  fi

  rm -f "${script}" "${pidfile}"
  if [ "${rc}" -eq 0 ]; then
    printf 'SWEEP-ORPHANS SELF-TEST SUMMARY passed=4 failed=0\n'
  else
    printf 'SWEEP-ORPHANS SELF-TEST SUMMARY passed=<4 failed> rc=1\n'
  fi
  return "${rc}"
}

case "${1:-}" in
--dry-run) DRY=1 ;;
--self-test) SELF_TEST=1 ;;
--help | -h)
  usage
  exit 0
  ;;
'') ;;
*)
  printf 'sweep-orphans.sh: 未知选项: %s\n\n' "$1" >&2
  usage >&2
  exit 2
  ;;
esac

if [ "${SELF_TEST}" = "1" ]; then
  self_test
  exit $?
fi

sweep
exit 0
