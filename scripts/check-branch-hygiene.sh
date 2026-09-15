#!/usr/bin/env bash
# ============================================================================
# check-branch-hygiene.sh —— 离线分支卫生检查（只查本地；warn-only）
#
# 归属：Issue #54 · AC-2 · TB-2（设计见 Issue #54 §4 行为边界）
#
# 职责：只回答一个问题 ——「本地当前有哪些非 main 分支」（存在性）。
#   它**不**回答「这些分支是否已合并」——那属 S8 手工核对（Issue #54 §4 虚线框内）。
#
# ---------------------------------------------------------------------------
# 【边界声明 1】为什么**不**判「是否已合并」（拒绝伪造该判据）
#   squash-merge 仓库里 `git branch --merged main` **不可靠**：squash 后 main 上
#   只有压缩后的单提交，被合并分支的 tip 并非 main 的祖先，故该命令会漏报。
#   本仓**实测**：该命令只输出 `main` 一行，而 PR #5 / #11 / #16 对应的三个分支
#   **其实都已合并**（其 mergeCommit 均已是 main 的祖先）⇒ 该判据在 squash 仓库
#   会给**假 OK**。因此本脚本**只报存在性、不判是否已合并**，绝不用该命令伪造
#   「已合并」结论。逐分支的权威核对（PR 状态 + mergeCommit 祖先关系 + 取代证据链）
#   属 **S8 手工步骤**。
#
# 【边界声明 2】门禁归属：本脚本**不**在 scripts/gate.sh 的 `GATES_ALL`（9 项）内
#   ⇒ 它**不是**提交期自动拦截门禁，而是**手工 / S8 收口**检查步骤（与 Issue #47 的
#   AC-5 同款声明）。要改变这一点须另立 Issue 并同步 gate.sh 的 GATES_ALL 与计数。
# ---------------------------------------------------------------------------
#
# 判据：
#   AC-2  ① 只查本地、离线：脚本内不得出现远端查询关键字（0 命中），不联网；
#         ② warn-only：**任何**路径都以 rc=0 收尾（它是收口检查，不是拦截门禁）；
#         ③ 输出本地非 main 分支清单 + 数量；非空 `[WARN]`，为空 `[OK]`；
#         ④ 如实声明上面两条边界（打印 + 本文件中文注释）。
#
# 目标仓库解析（只为可测性，不改变「只查本地」语义）：
#   ① `--repo DIR` 显式指定；② 否则以**当前工作目录**为准（git 自身向上发现）；
#   ③ 若当前目录不在任何 git 仓库内，回落到本脚本所在仓库的上级目录。
#
# 工程约束：bash 3.2 兼容（macOS /bin/bash）；变量引用一律 `${VAR}` 显式定界
#   （scripts/check-locale-robust.sh 会扫描本文件，本文件不豁免）；
#   静态检查（shellcheck -S warning）零告警；set -u 但**不**用 set -e（warn-only 需正常收尾）。
# ============================================================================
set -u

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"

# warn-only 约定：脚本内**没有**任何「非零退出」的分支；收尾固定 exit 0。
EXIT_OK=0
REPO_DIR=""

usage() {
  cat <<'USAGE'
用法: bash scripts/check-branch-hygiene.sh [选项]

选项:
  --repo DIR   指定要检查的仓库/目录（默认：当前工作目录；不在仓库内则回落脚本所在仓库）
  --help, -h   打印本帮助

判据（Issue #54 · AC-2）:
  · 只查本地、离线（不调用任何远端查询命令，不联网）
  · warn-only：任何路径都以 rc=0 收尾
  · 输出本地非 main 分支清单 + 数量；非空 [WARN]，为空 [OK]
  · 只报「存在性」，不判「是否已合并」
  · 本脚本不在 gate.sh 的 GATES_ALL（9 项）内 ⇒ 手工 / S8 收口步骤

建议用法（S8 收口）: bash scripts/check-branch-hygiene.sh
USAGE
  return 0
}

# 边界声明（打印到 stdout；并镜像一份到 stderr，便于管道场景不丢信息）
declare_boundaries() {
  printf 'BOUNDARY-1（判据边界，如实声明）: squash-merge 仓库中「git branch --merged main」不可靠\n'
  printf '  本仓实测：该命令只输出 main，而 PR #5 / #11 / #16 对应的三个分支其实都已合并\n'
  printf '  ⇒ 本脚本只报「存在性」，不判「是否已合并」；逐分支的权威核对（PR 状态 /\n'
  printf '     mergeCommit 祖先关系 / 取代证据链）属 S8 手工步骤。拒绝伪造「已合并」判据。\n'
  printf 'BOUNDARY-2（门禁归属，如实声明）: 本脚本不在 scripts/gate.sh 的 GATES_ALL（9 项）内\n'
  printf '  ⇒ 属手工 / S8 收口步骤，非提交期自动拦截；纳入自动门禁须另立 Issue 并改 GATES_ALL。\n'
  printf 'BOUNDARY-1（判据边界，如实声明）: squash-merge 仓库中「git branch --merged main」不可靠 ⇒ 本脚本只报存在性、不判是否已合并\n' >&2
  printf 'BOUNDARY-2（门禁归属，如实声明）: 本脚本不在 scripts/gate.sh 的 GATES_ALL（9 项）内 ⇒ 手工 / S8 收口步骤，非提交期自动拦截\n' >&2
  return 0
}

resolve_repo() {
  local probe
  if [ -n "${REPO_DIR}" ]; then
    return 0
  fi
  probe="$(git -C "${PWD}" rev-parse --git-dir 2>/dev/null)"
  if [ -n "${probe}" ]; then
    REPO_DIR="${PWD}"
  else
    REPO_DIR="${ROOT_DIR}"
  fi
  return 0
}

main() {
  local total list_raw br rc
  total=0
  NON_MAIN=0
  list_raw=""

  resolve_repo
  printf 'INFO  检查目标 = %s\n' "${REPO_DIR}"
  printf 'INFO  脚本所在仓库 = %s\n' "${ROOT_DIR}"
  declare_boundaries

  if ! command -v git >/dev/null 2>&1; then
    printf '[WARN] git 不可用：无法判定本地分支（warn-only，仍以 rc=%s 收尾）\n' "${EXIT_OK}"
    printf 'BRANCH HYGIENE SUMMARY  total=0 non_main=0 rc=%s\n' "${EXIT_OK}"
    return 0
  fi

  # 只读本地 refs/heads（**离线**：不访问任何远端，不查询远端引用）
  list_raw="$(git -C "${REPO_DIR}" for-each-ref --format='%(refname:short)' refs/heads/ 2>/dev/null)"
  rc=$?
  if [ "${rc}" -ne 0 ]; then
    printf '[WARN] 本地分支枚举失败（git for-each-ref rc=%s）：无法判定（warn-only，仍以 rc=%s 收尾）\n' "${rc}" "${EXIT_OK}"
    printf 'BRANCH HYGIENE SUMMARY  total=0 non_main=0 rc=%s\n' "${EXIT_OK}"
    return 0
  fi

  # 第一遍：计数（总数 / 非 main 数）
  while IFS= read -r br; do
    [ -n "${br}" ] || continue
    total=$((total + 1))
    case "${br}" in
    main) ;;
    *) NON_MAIN=$((NON_MAIN + 1)) ;;
    esac
  done <<<"${list_raw}"

  printf 'INFO  本地分支总数 = %s\n' "${total}"
  printf 'INFO  本地非 main 分支数 = %s\n' "${NON_MAIN}"

  # 第二遍：非空则列清单并 [WARN]；为空则 [OK]
  if [ "${NON_MAIN}" -eq 0 ]; then
    printf '[OK] 本地无残留分支（非 main 分支数 = 0）\n'
  else
    printf '[WARN] 本地存在 %s 个非 main 分支（S8 收口时应为 0；本检查只报存在性）：\n' "${NON_MAIN}"
    while IFS= read -r br; do
      [ -n "${br}" ] || continue
      case "${br}" in
      main) ;;
      *) printf '  - %s\n' "${br}" ;;
      esac
    done <<<"${list_raw}"
  fi

  printf 'BRANCH HYGIENE SUMMARY  total=%s non_main=%s rc=%s\n' "${total}" "${NON_MAIN}" "${EXIT_OK}"
  return 0
}

while [ "$#" -gt 0 ]; do
  case "${1}" in
  --repo)
    if [ "$#" -lt 2 ]; then
      printf '[WARN] --repo 缺少参数；warn-only 仍以 rc=%s 收尾\n' "${EXIT_OK}" >&2
      shift
    else
      REPO_DIR="${2}"
      shift 2
    fi
    ;;
  --help | -h)
    usage
    exit 0
    ;;
  *)
    # warn-only 约定：参数问题也**不**拦截（只提示），保持 rc=0
    printf '[WARN] 未知参数 %s（--help 查看用法）；warn-only 仍以 rc=%s 收尾\n' "${1}" "${EXIT_OK}" >&2
    shift
    ;;
  esac
done

main
printf '[INFO] 本检查为 warn-only 收口检查（非拦截门禁）；任何发现均不改变退出码\n'
exit "${EXIT_OK}"
