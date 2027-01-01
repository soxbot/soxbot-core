#!/usr/bin/env bash
# ============================================================================
# release-gate.sh —— 发布门（Issue #70 · 双轨模型的 B 轨）
#
# 定位：轻轨（日常）**不跑**本脚本；本脚本是**部署前的唯一完整关卡**。
#   触发条件（三者任一；机械可判）：
#     ① 当前分支为 `release/*`；② HEAD 有 tag；③ 业主明示 / 人工显式调用（即本脚本被调用本身）。
#   本脚本**不产生 tag、不部署**——它只回答「能不能发」。
#
# 步骤：
#   1 PREFLIGHT  前置：工作区干净 + Release Note 存在（docs/tasks/release-<version>.md）
#   2 GATE-ALL   全量门禁：scripts/gate.sh all（三态：passed / failed / not_implemented）
#   3 CONTRACT   契约兼容：scripts/check-contract-compat.sh（含 conformance 回放）
#   4 NEGATIVE   全量 TC 回放：scripts/negative-tests.sh
#   5 MANUAL     独立评审（子代理 / 人）：**机械不可判**，登记为 manual，不阻塞 rc
#
# 三态语义（与 gate.sh 对齐）：
#   · failed > 0            ⇒ 阻塞（rc=1）
#   · not_implemented > 0   ⇒ **默认不阻塞**，但必须在 SUMMARY 中显式可见；
#                             `--strict` 时阻塞。理由：未实现的门禁**不可被伪造为通过**，
#                             把它算作阻塞会让早期阶段的发布门恒红而失去信号；
#                             是否接受由业主在该次发布中明示（见 --strict）。
#
# 输出（固定格式，供机械解析）：
#   RELEASE GATE SUMMARY  version=<v> passed=N failed=M not_implemented=K manual=L skipped=S
#
# 退出码：0 = 可发布（无 failed；strict 下且无 not_implemented）
#         1 = 阻塞；2 = 前置不满足 / 参数非法（fail-closed）
#
# bash 兼容性：仅 bash 3.2 可用特性（macOS /bin/bash）；全量 `${VAR}` 书写。
# ============================================================================
set -u -o pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"

PASSED=0
FAILED=0
NOTIMPL=0
SKIPPED=0
MANUAL=0

ok() {
  printf '[PASS] %s\n' "${1}"
  PASSED=$((PASSED + 1))
}
bad() {
  printf '[FAIL] %s\n' "${1}"
  FAILED=$((FAILED + 1))
}

# **#167 T3 / S5**：发布门各步的超时包装（复用仓库既有 `scripts/run-with-timeout.sh`）。
#
# 语义契约（该脚本自带）：超时 ⇒ **exit 124**；未超时 ⇒ 原样透传被包装命令的退出码。
# 与 `gate.sh` 的 `gate_run()` 同口径——此前发布门三步**外层裸跑**，一旦某步挂住，
# 整个发布门无限期无输出（Issue #167 S1/S5 的同一失效形态）。
#
# 预算按各步实测耗时留足余量；目的不是卡紧，而是**永不无限挂起**。
RG_TIMEOUT_GATE_ALL="${RG_TIMEOUT_GATE_ALL:-3600}"
RG_TIMEOUT_CONTRACT="${RG_TIMEOUT_CONTRACT:-1800}"
RG_TIMEOUT_NEGATIVE="${RG_TIMEOUT_NEGATIVE:-14400}"

rg_run() { # $1=秒数，其余=命令（stdout/stderr 由调用方捕获）
  local secs="$1"
  shift
  "${SCRIPT_DIR}/run-with-timeout.sh" "$secs" "$@"
}

# 124 = run-with-timeout 的约定超时码（区别于「被测命令自身失败」）。
rg_is_timeout() {
  [ "${1:-0}" -eq 124 ]
}

usage() {
  cat <<'USAGE'
用法: bash scripts/release-gate.sh [选项]

选项:
  --version V       发布版本（默认取 Cargo.toml 的 [workspace.package] version）
  --dry-run         只打印步骤计划，不执行任何门禁
  --inject-fail     注入一个必定失败的步骤（用于验证「失败必然非零」）
  --skip-negative   跳过 NEGATIVE（scripts/negative-tests.sh）
  --strict          把 not_implemented 也计为阻塞
  --allow-dirty     允许工作区不干净（默认 fail-closed：negative-tests 需要干净树）
  --self-test       跑三态判定矩阵自检后退出（不执行任何门禁）
  --help, -h        打印本帮助

步骤: 1 PREFLIGHT → 2 GATE-ALL → 3 CONTRACT → 4 NEGATIVE → 5 MANUAL（登记，不阻塞）
退出码: 0 = 可发布；1 = 阻塞；2 = 前置不满足 / 参数非法
USAGE
}

# ---------------------------------------------------------------- 判定
# 三态 → 退出码。$1=failed $2=not_implemented $3=strict；置 VERDICT，rc=0 可发 / 1 阻塞
gate_verdict() {
  if [ "${1}" -gt 0 ]; then
    VERDICT="blocked:failed=${1}"
    return 1
  fi
  if [ "${3}" -eq 1 ] && [ "${2}" -gt 0 ]; then
    VERDICT="blocked:strict-notimplemented=${2}"
    return 1
  fi
  VERDICT="pass"
  return 0
}

# ---------------------------------------------------------------- 参数
VERSION=""
DRY_RUN=0
INJECT_FAIL=0
SKIP_NEGATIVE=0
STRICT=0
ALLOW_DIRTY=0
SELFTEST=0

while [ "$#" -gt 0 ]; do
  case "${1}" in
  --version)
    if [ "$#" -lt 2 ]; then
      printf 'ERROR: --version 缺少参数\n' >&2
      exit 2
    fi
    VERSION="${2}"
    shift 2
    ;;
  --dry-run)
    DRY_RUN=1
    shift
    ;;
  --self-test)
    SELFTEST=1
    shift
    ;;
  --inject-fail)
    INJECT_FAIL=1
    shift
    ;;
  --skip-negative)
    SKIP_NEGATIVE=1
    shift
    ;;
  --strict)
    STRICT=1
    shift
    ;;
  --allow-dirty)
    ALLOW_DIRTY=1
    shift
    ;;
  --help | -h)
    usage
    exit 0
    ;;
  *)
    printf 'ERROR: 未知参数 %s（--help 查看用法）\n' "${1}" >&2
    exit 2
    ;;
  esac
done

cd "${ROOT_DIR}" || exit 2

# ---------------------------------------------------------------- self-test（判定矩阵）
if [ "${SELFTEST}" -eq 1 ]; then
  ST_PASS=0
  ST_FAIL=0
  st_case() { # $1=failed $2=notimpl $3=strict $4=期望 rc
    local rc=0
    VERDICT=""
    gate_verdict "${1}" "${2}" "${3}" || rc=1
    if [ "${rc}" -eq "${4}" ]; then
      printf '[PASS] 判定矩阵 failed=%s not_implemented=%s strict=%s ⇒ rc=%s verdict=%s\n' \
        "${1}" "${2}" "${3}" "${rc}" "${VERDICT}"
      ST_PASS=$((ST_PASS + 1))
    else
      printf '[FAIL] 判定矩阵 failed=%s not_implemented=%s strict=%s ⇒ 实得 rc=%s，期望 %s\n' \
        "${1}" "${2}" "${3}" "${rc}" "${4}"
      ST_FAIL=$((ST_FAIL + 1))
    fi
  }
  printf 'INFO  self-test：三态判定矩阵（默认不阻塞 not_implemented；--strict 阻塞）\n'
  st_case 0 0 0 0
  st_case 0 3 0 0
  st_case 0 3 1 1
  st_case 2 0 0 1
  st_case 0 0 1 0
  printf 'RELEASE GATE SELF-TEST SUMMARY  passed=%s failed=%s\n' "${ST_PASS}" "${ST_FAIL}"
  if [ "${ST_FAIL}" -eq 0 ]; then
    exit 0
  fi
  exit 1
fi

# ---------------------------------------------------------------- 版本
read_version() {
  local f="${ROOT_DIR}/Cargo.toml"
  [ -f "${f}" ] || return 0
  awk '/^\[workspace\.package\]/{f=1;next} /^\[/{f=0} f && /^version[[:space:]]*=/{
    line=$0; sub(/^[^=]*=[[:space:]]*/,"",line); gsub(/["[:space:]]/,"",line); print line; exit
  }' "${f}"
}

if [ -z "${VERSION}" ]; then
  VERSION="$(read_version)"
fi
if [ -z "${VERSION}" ]; then
  printf 'ERROR: 无法确定发布版本（Cargo.toml 无 [workspace.package] version，且未给 --version）→ fail-closed\n' >&2
  exit 2
fi

RELEASE_NOTE="docs/tasks/release-${VERSION}.md"

# ---------------------------------------------------------------- 计划
print_plan() {
  printf 'PLAN  version=%s release_note=%s\n' "${VERSION}" "${RELEASE_NOTE}"
  printf 'PLAN  1 PREFLIGHT  工作区干净 + Release Note 存在\n'
  printf 'PLAN  2 GATE-ALL   scripts/gate.sh all（全量门禁，三态）\n'
  printf 'PLAN  3 CONTRACT   scripts/check-contract-compat.sh（含 conformance 回放）\n'
  if [ "${SKIP_NEGATIVE}" -eq 1 ]; then
    printf 'PLAN  4 NEGATIVE   [已按 --skip-negative 跳过]\n'
  else
    printf 'PLAN  4 NEGATIVE   scripts/negative-tests.sh（全量 TC 回放）\n'
  fi
  printf 'PLAN  5 MANUAL     独立评审（子代理/人）——机械不可判，不阻塞 rc\n'
}

if [ "${DRY_RUN}" -eq 1 ]; then
  printf 'INFO  --dry-run：以下为计划，**未执行任何门禁**（不构成发布证据）\n'
  print_plan
  printf 'RELEASE GATE SUMMARY  version=%s passed=%s failed=%s not_implemented=%s manual=%s skipped=%s\n' \
    "${VERSION}" "${PASSED}" "${FAILED}" "${NOTIMPL}" "${MANUAL}" "${SKIPPED}"
  exit 0
fi

print_plan

# ---------------------------------------------------------------- 自检（ADR-204）
# 三态判定矩阵自检（16ms / 5 断言）：改判定矩阵而不跑它的自检，等于改完没有验证
#   （同 ADR-201/203 族）。放在 --dry-run 之后：dry-run 声明「未执行任何门禁」，
#   不该有副作用。可 `GATE_SELF_TEST=0` 关。
if [ "${GATE_SELF_TEST:-1}" = "1" ]; then
  if ! bash "${ROOT_DIR}/scripts/release-gate.sh" --self-test >&2; then
    printf 'ERROR: release-gate.sh 自检失败（判定矩阵退化）→ fail-closed\n' >&2
    exit 1
  fi
fi

# ---------------------------------------------------------------- 1 PREFLIGHT
printf '\n===== 1 PREFLIGHT =====\n'
if [ "${ALLOW_DIRTY}" -eq 1 ]; then
  printf 'INFO  已按 --allow-dirty 跳过工作区干净检查（negative-tests 可能因此 rc=2）\n'
else
  DIRTY="$(git status --porcelain 2>/dev/null)" || {
    bad 'PREFLIGHT: git status 执行失败 → fail-closed'
    DIRTY=""
  }
  if [ -n "${DIRTY}" ]; then
    bad 'PREFLIGHT: 工作区不干净（negative-tests 需要已提交的干净树）'
    printf 'DIRTY:\n%s\n' "${DIRTY}"
  else
    ok 'PREFLIGHT: 工作区干净'
  fi
fi

BR="$(git rev-parse --abbrev-ref HEAD 2>/dev/null)" || BR=""
TRIGGER=""
case "${BR}" in
release/*) TRIGGER="分支 ${BR}" ;;
esac
if [ -z "${TRIGGER}" ] && git describe --tags --exact-match HEAD >/dev/null 2>&1; then
  TRIGGER="HEAD 有 tag"
fi
if [ -z "${TRIGGER}" ]; then
  TRIGGER="人工显式调用"
fi
printf 'INFO  触发条件 = %s\n' "${TRIGGER}"

if [ -f "${RELEASE_NOTE}" ]; then
  ok "PREFLIGHT: Release Note 存在（${RELEASE_NOTE}）"
else
  bad "PREFLIGHT: Release Note 缺失（${RELEASE_NOTE}）——发布门要求先撰写批次 Release Note"
fi

# ---------------------------------------------------------------- 2 GATE-ALL
printf '\n===== 2 GATE-ALL =====\n'
GATE_OUT="$(rg_run "${RG_TIMEOUT_GATE_ALL}" bash "${ROOT_DIR}/scripts/gate.sh" all 2>&1)" || GATE_RC=$?
GATE_RC="${GATE_RC:-0}"
# 全量输出落盘：原先把 GATE_OUT 捕获后只 grep PASS/FAIL 行，其余（含失败测试名、
# 断言输出、stderr）全部丢弃 ⇒ unit 一类“失败但无详细日志”的轮次事后无法取证。
# 落盘路径 = ${ROOT_DIR}/target/gate-logs/release-gate-all.log（target/ 已被 .gitignore）。
RG_LOG_DIR="${ROOT_DIR}/target/gate-logs"
RG_GATE_LOG="${RG_LOG_DIR}/release-gate-all.log"
mkdir -p "${RG_LOG_DIR}" 2>/dev/null || true
printf '%s\n' "${GATE_OUT}" >"${RG_GATE_LOG}" 2>/dev/null || true
printf 'INFO  完整输出：%s（rc=%s）\n' "${RG_GATE_LOG}" "${GATE_RC}"
printf '%s\n' "${GATE_OUT}" | grep -E '^\[(PASS|FAIL|NOT IMPLEMENTED)\]|^GATE SUMMARY' || true
if rg_is_timeout "${GATE_RC}"; then
  bad "GATE-ALL: 超过 ${RG_TIMEOUT_GATE_ALL}s 预算被终止（exit 124）——门禁本身挂住，须先修门禁"
fi
G_SUMMARY="$(printf '%s\n' "${GATE_OUT}" | sed -n 's/^GATE SUMMARY  passed=\([0-9]*\) failed=\([0-9]*\) not_implemented=\([0-9]*\).*/\1 \2 \3/p' | tail -1)"
if [ -z "${G_SUMMARY}" ]; then
  bad 'GATE-ALL: 无法解析 gate.sh all 的 GATE SUMMARY → fail-closed'
else
  G_P="${G_SUMMARY%% *}"
  G_REST="${G_SUMMARY#* }"
  G_F="${G_REST%% *}"
  G_N="${G_REST##* }"
  NOTIMPL=$((NOTIMPL + G_N))
  if [ "${G_F}" -gt 0 ]; then
    bad "GATE-ALL: gate.sh all 有 failed=${G_F}（rc=${GATE_RC}）"
  else
    ok "GATE-ALL: gate.sh all passed=${G_P} failed=${G_F} not_implemented=${G_N}（rc=${GATE_RC}）"
  fi
  if [ "${G_N}" -gt 0 ]; then
    printf 'INFO  未实现门禁：以下门禁的判据尚未满足（**不得读作通过**）：\n'
    printf '%s\n' "${GATE_OUT}" | grep -E '^NOT IMPLEMENTED' || true
  fi
fi

# ---------------------------------------------------------------- 3 CONTRACT
printf '\n===== 3 CONTRACT =====\n'
CONTRACT_OUT="$(rg_run "${RG_TIMEOUT_CONTRACT}" bash "${ROOT_DIR}/scripts/check-contract-compat.sh" 2>&1)" || CONTRACT_RC=$?
CONTRACT_RC="${CONTRACT_RC:-0}"
printf '%s\n' "${CONTRACT_OUT}" | grep -E '^\[(PASS|FAIL|WARN)\]|^CONTRACT COMPAT SUMMARY' || true
if rg_is_timeout "${CONTRACT_RC}"; then
  bad "CONTRACT: 超过 ${RG_TIMEOUT_CONTRACT}s 预算被终止（exit 124）"
elif [ "${CONTRACT_RC}" -eq 0 ]; then
  ok 'CONTRACT: check-contract-compat.sh rc=0'
else
  bad "CONTRACT: check-contract-compat.sh rc=${CONTRACT_RC}"
fi

# ---------------------------------------------------------------- 4 NEGATIVE
printf '\n===== 4 NEGATIVE =====\n'
if [ "${SKIP_NEGATIVE}" -eq 1 ]; then
  SKIPPED=$((SKIPPED + 1))
  printf 'INFO  已按 --skip-negative 跳过全量 TC 回放（**该步未被验证**）\n'
else
  NEG_OUT="$(rg_run "${RG_TIMEOUT_NEGATIVE}" bash "${ROOT_DIR}/scripts/negative-tests.sh" 2>&1)" || NEG_RC=$?
  NEG_RC="${NEG_RC:-0}"
  printf '%s\n' "${NEG_OUT}" | tail -20
  if rg_is_timeout "${NEG_RC}"; then
    bad "NEGATIVE: 超过 ${RG_TIMEOUT_NEGATIVE}s 预算被终止（exit 124）"
  elif [ "${NEG_RC}" -eq 0 ]; then
    ok 'NEGATIVE: negative-tests.sh rc=0（全量 TC 回放）'
  else
    bad "NEGATIVE: negative-tests.sh rc=${NEG_RC}（全量 TC 回放失败）"
  fi
fi

# ---------------------------------------------------------------- 5 MANUAL
printf '\n===== 5 MANUAL =====\n'
MANUAL=$((MANUAL + 1))
printf 'MANUAL  独立评审：本步骤**机械不可判**，须由独立于实现者的第三方（子代理或人）执行：\n'
printf 'MANUAL    · 自上个 tag 以来的 diff 复核（安全 / 资源 / 架构偏离）\n'
printf 'MANUAL    · 结论须落盘为产出文件并在 Release Note 中给出路径\n'
printf 'MANUAL  本步骤不计入 passed/failed；未完成时**不得**宣称发布已通过。\n'

# ---------------------------------------------------------------- 注入失败（自测）
if [ "${INJECT_FAIL}" -eq 1 ]; then
  bad 'INJECT-FAIL: --inject-fail 注入的必定失败步骤（用于验证「失败必然非零」）'
fi

# ---------------------------------------------------------------- 汇总
printf '\nRELEASE GATE SUMMARY  version=%s passed=%s failed=%s not_implemented=%s manual=%s skipped=%s\n' \
  "${VERSION}" "${PASSED}" "${FAILED}" "${NOTIMPL}" "${MANUAL}" "${SKIPPED}"

if [ "${FAILED}" -gt 0 ]; then
  printf 'RELEASE GATE: 阻塞（%s）\n' "${VERDICT:-failed}"
  exit 1
fi
if [ "${STRICT}" -eq 1 ] && [ "${NOTIMPL}" -gt 0 ]; then
  printf 'RELEASE GATE: 阻塞（%s）\n' "${VERDICT:-strict}"
  exit 1
fi
printf 'RELEASE GATE: 通过（manual=%s 项仍需人工完成后方可发布）\n' "${MANUAL}"
exit 0
