#!/usr/bin/env bash
# shellcheck disable=SC2254
# ^ 文件级豁免 SC2254：不可逆面清单**刻意**使用未加引号的 glob 模式
#   （如 `crates/*/src/lib.rs`、`scripts/check-*.sh`）作为匹配语义的一部分；
#   引号化会使其退化为字面量比较（Issue #127 修的既有漏洞）。
#   匹配目标（${path}）始终加引号。口径与 `check-contract-compat.sh` 一致。
# ============================================================================
# classify-change.sh —— 变更分级判定器（Issue #70 · 双轨模型）
#
# 唯一真相源：**不可逆面清单**（见下 SENSITIVE_LIST 常量）。该清单**不得**在文档中
#   复制副本；文档只能引用 `--print-sensitive` 的输出（AC-2）。
#
# 职责（AC-1）：
#   ① 判定本次改动触及哪些**门禁**（受影响集合，机械选择，非"我认为不用跑"）；
#   ② 判定是否触及**不可逆面** ⇒ 是否需要契约兼容检查（AC-3 的前置）；
#   ③ 判定当前**轨道**：release（在 release/* 分支或 HEAD 有 tag）/ light（其余）。
#
# 输出（固定格式，供机械解析）：
#   CLASSIFY DECISION files=<N> track=<light|release> contract_check=<0|1> gates=<a,b,c|none>
#   AFFECTED <path> gates=<...> sensitive=<0|1>        （逐文件，便于复核）
#
# 退出码：0 = 判定完成（**注意：contract_check=1 不是失败**，它只表示"必须跑契约检查"）
#         2 = 前置不满足 / 参数非法（fail-closed）
#
# 与 release-gate.sh 的关系：本脚本只**判定**，不执行门禁；执行见 scripts/release-gate.sh。
#
# bash 兼容性：仅 bash 3.2 可用特性（macOS /bin/bash）；全量 `${VAR}` 书写（locale 门禁）。
# ============================================================================
set -u -o pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"

# ---------------------------------------------------------------- 不可逆面清单
# 单一真相源。改这里 = 改判定；文档不得复制。
# 形态约定（is_sensitive 的匹配语义，见下）：
#   · 以 `/` 结尾 ⇒ 前缀匹配该目录下任意深度
#   · 含 `*`     ⇒ shell glob 精确匹配
#   · 其余       ⇒ 精确路径匹配
#
# ★为什么清单分两段（契约类 / 治理类）——这是**消除了双份真源**之后的形态：
#   本清单原先只有一段，而 `check-contract-compat.sh` 为了区分「要不要同一提交内兼容说明」
#   又私抄了一份 5 条的契约类清单。两份清单各改各的 ⇒ 只改本文件时，classify 判
#   `contract_check=1`，而 check-contract 仍按旧清单判「未触及不可逆面 ⇒ 无事可做」并 PASS
#   ⇒ **契约门被静默跳过**（方向 fail-open）。故把「契约 / 治理」这条二分**内建在唯一真相源**：
#   `--print-sensitive` 仍输出合并清单（对既有消费者完全兼容），
#   `--print-contract-sensitive` 输出契约类子集，供 check-contract 派生，不再私抄。
#
# 诚实边界（2026-12 修订，取代"`crates/*/src/lib.rs` 即公共 API 近似"的旧断言）：
#   `crates/*/src/lib.rs` 只覆盖 crate 根的 pub 签名；`pub use` 重导出可以出现在**任何**
#   `mod.rs`（`pub mod` + `pub use` 组合即对外公开面），旧近似覆盖不到 ⇒ 曾实际漏检
#   （ADR-071/072 两批都是靠人工补 ADR 才没漏）。现补 `mod.rs` 两条模式。
#   **边界仍不声称穷尽**：`src/foo.rs` 里的 `pub use`（如 `pub use crate::provider::retry::RETRY_BACKOFF`）
#   同样是公开面，仍能绕过本清单；该缺口登记在 ADR-073，未修。
SENSITIVE_CONTRACT_LIST='
proto/
crates/protocol/
crates/*/src/lib.rs
crates/*/src/mod.rs
crates/*/src/*/mod.rs
docs/schema/
Cargo.toml
'

# 治理类：由 standard / locale-robust / ci-check 门禁覆盖，**不要求**协议兼容说明
#   （协议兼容说明针对协议与数据契约，对治理面不适用——判据见 check-contract-compat.sh 文件头 L2）。
SENSITIVE_GOVERN_LIST='
docs/agents/
.pi/agents/
AGENTS.md
scripts/gate.sh
scripts/check-*.sh
scripts/classify-change.sh
scripts/release-gate.sh
scripts/standard-map.txt
scripts/sync-standard.sh
.github/workflows/
'

# 合并视图（`is_sensitive` 与 `--print-sensitive` 用；顺序 = 契约类在前，与拆分前逐行一致）。
SENSITIVE_LIST="${SENSITIVE_CONTRACT_LIST}${SENSITIVE_GOVERN_LIST}"

# 判定器认识的**轻轨门禁**子集（release 专属的 smoke/perf/e2e 由 release-gate.sh 负责）。
# `negative`（Issue #87 方案 C）：全量负例回放（scripts/negative-tests.sh），仅 scripts/** 变更触发
#   （非 scripts 变更不触发）；**不进** gate.sh all 的 GATES_ALL（全量门禁计数维持 10）。
#   运行说明：negative-tests.sh 有干净树守卫 ⇒ 触发时须在**已提交树**上跑（先提交、后复跑）。
# `i18n`（Epic #169 T2 / AC-5）：裸中文界面文案棘轮扫描（scripts/check-i18n-hardcoded.py），
#   仅 `crates/*` 变更触发（只有 crate 源码会出现界面文案）；**同样不进** GATES_ALL
#   （全量门禁计数维持 10 —— AGENTS.md §1「轻轨不新增门禁」，沿用 negative 先例）。
#   运行：`python3 scripts/check-i18n-hardcoded.py`（判定）+ `--self-test`（反假守卫，R3 必跑）。
# `capability-matrix`（Epic #202 #203）：双面能力注册表覆盖矩阵（scripts/check-capability-matrix.sh），
#   仅 `capabilities.rs` / `slash.rs` / 矩阵脚本自身变更触发；**不进** GATES_ALL（同上）。
#   运行：`bash scripts/check-capability-matrix.sh`（判定）+ `--self-negative`（负例自检，R3 必跑）。
# `check-lane-c`（#217 S6）：Lane C 硬拒门禁（scripts/check-lane-c.sh），仅 `crates/core/src/tools/*`
#   变更触发（审批核心面：blast_radius.rs / approval.rs / bash_assess.rs 均在此目录）；
#   **不进** GATES_ALL（全量门禁计数维持 11，同 i18n/negative/capability-matrix 先例）。
# 运行：`bash scripts/check-lane-c.sh`（判定）+ `--self-negative`（负例自检，R3 必跑）。
#   与 negative 同形态：**不是 gate.sh 子命令**，由本脚本选中后直接调脚本（TC-G-9 独立对照
#   要求 gate_criteria 分支数 == GATES_ALL 词数，条件触发门禁不得在 gate.sh 登记判据分支）。
# `doc-flags`（业主 2026-12）：文档履约门禁——已跟踪 `*.md` 里以 `soxbot <flag>` 形态
#   出现的长旗标必须被 `crates/cli/src/args.rs` 接受（拦「文档承诺了不存在的旗标」，
#   实测案例：`--from-pi` 已移除却仍写在产品文档里）。触发面 = 文档面 + 解析器面，
#   二者任一变更都可能让「文档 ↔ 解析器」失配。**不进** GATES_ALL（轻轨不新增门禁，
#   沿用 i18n/negative/capability-matrix/check-lane-c 先例，全量计数维持 11）。
#   运行：`bash scripts/check-doc-flags.sh` + `--self-negative`（负例自检，R3 必跑）。
GATE_ORDER='unit coverage conformance locale-robust standard ci-check i18n negative capability-matrix check-lane-c doc-flags'

PASSED=0
FAILED=0

ok() {
  printf '[PASS] %s\n' "${1}"
  PASSED=$((PASSED + 1))
}

bad() {
  printf '[FAIL] %s\n' "${1}"
  FAILED=$((FAILED + 1))
}

usage() {
  cat <<'USAGE'
用法: bash scripts/classify-change.sh [选项]

选项:
  --files "a b c"   直接指定改动文件列表（默认从 git 推导；self-test 用）
  --base REF        比较基线（默认 main）
  --print-sensitive 打印不可逆面清单（单一真相源，契约类+治理类合并）后退出
  --print-contract-sensitive 只打印**契约类**不可逆面（需同一提交内兼容说明的那半）后退出；
                    check-contract-compat.sh 经此派生，不另私抄清单
  --sensitive-stdin 从 stdin 读文件列表（每行一个），输出整份列表的**合并敏感判定**：任一命中
                    不可逆面 ⇒ 1，全未命中 ⇒ 0；供 check-contract-compat.sh 的 --files 入口用同一判据
  --self-test       跑自检（用例数与断言项见输出 SUMMARY；逐例比对 contract_check 与 gates）后退出
  --help, -h        打印本帮助

输出:
  CLASSIFY DECISION files=<N> track=<light|release> contract_check=<0|1> gates=<a,b,c|none>
  AFFECTED <path> gates=<...> sensitive=<0|1>

退出码: 0 = 判定完成；2 = 前置不满足 / 参数非法
USAGE
}

# ---------------------------------------------------------------- 判定核心
# $1=路径 ⇒ 0 表示命中不可逆面
is_sensitive() {
  local path="${1}" pat
  while IFS= read -r pat; do
    [ -n "${pat}" ] || continue
    case "${pat}" in
    */)
      # 前缀匹配：`proto/` ⇒ `proto/*`
      case "${path}" in "${pat}"*) return 0 ;; esac
      ;;
    *'*'*)
      # **pattern 不得加引号**：`case` 的 pattern 一旦引号化即退化为字面量比较，
      # `*` 失去通配语义 ⇒ 清单里所有含 `*` 的模式恒不命中（Issue #127 修的既有漏洞）。
      # 与 `check-contract-compat.sh::needs_note` 保持同一口径。
      case "${path}" in ${pat}) return 0 ;; esac
      ;;
    *)
      [ "${path}" = "${pat}" ] && return 0
      ;;
    esac
  done <<<"${SENSITIVE_LIST}"
  return 1
}

# $1=路径 ⇒ 该路径**自身**关联的门禁（空格分隔，可为空）
gates_for_path() {
  local path="${1}" acc=""
  case "${path}" in
  crates/* | proto/* | tests/* | Cargo.toml | Cargo.lock) acc="${acc} unit coverage" ;;
  esac
  # i18n（Epic #169 T2）：crate 源码变更即扫裸中文棘轮（proto/tests/Cargo.toml 不含界面文案）。
  case "${path}" in
  crates/*) acc="${acc} i18n" ;;
  esac
  case "${path}" in
  proto/* | crates/protocol/* | crates/protocol/tests/conformance/*) acc="${acc} conformance" ;;
  esac
  case "${path}" in
  # negative（Issue #87 方案 C）：仅 scripts/** 触发（scripts 下非 .sh 文件也算触及脚本面）；
  #   *.sh 在 scripts 外的仍只挂 locale-robust，不带 negative。
  scripts/*) acc="${acc} locale-robust negative" ;;
  *.sh) acc="${acc} locale-robust" ;;
  esac
  case "${path}" in
  docs/agents/* | .pi/agents/* | AGENTS.md) acc="${acc} standard" ;;
  esac
  case "${path}" in
  # capability-matrix（Epic #202 #203）：注册表/命令面/矩阵脚本任一变更 ⇒ 双面覆盖矩阵必跑。
  #   不进 GATES_ALL（#127 裁定「轻轨不新增门禁」，全量计数维持 10）；条件触发同 i18n/negative 先例。
  crates/core/src/capabilities.rs | crates/shell-tui/src/slash.rs | scripts/check-capability-matrix.sh)
    acc="${acc} capability-matrix"
    ;;  esac
  case "${path}" in
  # check-lane-c（#217 S6）：审批核心面（Lane C 判定 + 闸门）任一变更 ⇒ Lane C 门禁必跑。
  #   不进 GATES_ALL（同 capability-matrix 先例）；只盯 tools/ 目录，不扩大触发面。
  crates/core/src/tools/*) acc="${acc} check-lane-c" ;;
  esac
  case "${path}" in
  # doc-flags（业主 2026-12）：文档履约面——文档里 `soxbot <flag>` 的承诺必须真存在。
  #   触发面 = 文档（*.md）+ 解析器（args.rs）任一边变更（二者失配才会红）；
  #   不进 GATES_ALL（同 i18n/capability-matrix 先例）。
  *.md | crates/cli/src/args.rs) acc="${acc} doc-flags" ;;
  esac
  printf '%s' "${acc}" | tr -s ' ' | sed 's/^ //; s/ $//'
}

# $1=空格分隔的门禁串（无序、可重复）⇒ 按 GATE_ORDER 排序去重，逗号分隔
canonical_gates() {
  local raw="${1}" g out=""
  for g in ${GATE_ORDER}; do
    case " ${raw} " in
    *" ${g} "*) out="${out}${out:+,}${g}" ;;
    esac
  done
  printf '%s' "${out}"
}

# $1=文件列表（换行分隔）⇒ 汇总
first_field_set() { # $1=文件列表 ⇒ ACC / SENS / NFILES
  local list="${1}" f g
  ACC=""
  SENS=0
  NFILES=0
  while IFS= read -r f; do
    [ -n "${f}" ] || continue
    NFILES=$((NFILES + 1))
    if is_sensitive "${f}"; then
      SENS=1
    fi
    g="$(gates_for_path "${f}")"
    [ -n "${g}" ] || continue
    ACC="${ACC} ${g}"
  done <<<"${list}"
  ACC="$(printf '%s' "${ACC}" | tr -s ' ' | sed 's/^ //; s/ $//')"
}

collect_git_files() {
  local base="${1}"
  {
    git diff --name-only "${base}...HEAD" 2>/dev/null || true
    git diff --name-only HEAD 2>/dev/null || true
    git ls-files --others --exclude-standard 2>/dev/null || true
  } | sed '/^$/d' | sort -u
}

detect_track() {
  local br
  br="$(git rev-parse --abbrev-ref HEAD 2>/dev/null)" || br=""
  case "${br}" in
  release/*) printf 'release'; return 0 ;;
  esac
  if git describe --tags --exact-match HEAD >/dev/null 2>&1; then
    printf 'release'
    return 0
  fi
  printf 'light'
}

# ---------------------------------------------------------------- 参数
FILES_ARG=""
FILES_GIVEN=0
BASE_REF="main"
MODE="run"

while [ "$#" -gt 0 ]; do
  case "${1}" in
  --files)
    if [ "$#" -lt 2 ]; then
      printf 'ERROR: --files 缺少参数\n' >&2
      exit 2
    fi
    FILES_ARG="${2}"
    FILES_GIVEN=1
    shift 2
    ;;
  --base)
    if [ "$#" -lt 2 ]; then
      printf 'ERROR: --base 缺少参数\n' >&2
      exit 2
    fi
    BASE_REF="${2}"
    shift 2
    ;;
  --print-sensitive)
    MODE="print-sensitive"
    shift
    ;;
  --print-contract-sensitive)
    MODE="print-contract-sensitive"
    shift
    ;;
  --sensitive-stdin)
    MODE="sensitive-stdin"
    shift
    ;;
  --self-test)
    MODE="self-test"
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

if [ "${MODE}" = "print-sensitive" ]; then
  printf '%s\n' "${SENSITIVE_LIST}" | sed '/^$/d'
  exit 0
fi

if [ "${MODE}" = "print-contract-sensitive" ]; then
  printf '%s\n' "${SENSITIVE_CONTRACT_LIST}" | sed '/^$/d'
  exit 0
fi

if [ "${MODE}" = "sensitive-stdin" ]; then
  # 与 decide 的 contract_check 同判据（is_sensitive = 契约类 + 治理类合并），
  # 使 --files 与 git 推导两条入口对同一文件列表给出同一答案。
  hit=0
  while IFS= read -r f; do
    [ -n "${f}" ] || continue
    if is_sensitive "${f}"; then
      hit=1
      break
    fi
  done
  printf '%s\n' "${hit}"
  exit 0
fi

# ---------------------------------------------------------------- 决策
# $1=文件列表 ⇒ 打印 DECISION + AFFECTED
decide() {
  local list="${1}" track decision gates_raw

  first_field_set "${list}"
  gates_raw="${ACC}"

  if [ "${NFILES}" -eq 0 ]; then
    decision="none"
  else
    gates_raw="${gates_raw} ci-check"
    decision="$(canonical_gates "${gates_raw}")"
  fi

  if [ "${FILES_GIVEN}" -eq 1 ]; then
    track="light"
  else
    track="$(detect_track)"
  fi

  printf 'CLASSIFY DECISION files=%s track=%s contract_check=%s gates=%s\n' \
    "${NFILES}" "${track}" "${SENS}" "${decision}"

  local f
  while IFS= read -r f; do
    [ -n "${f}" ] || continue
    printf 'AFFECTED %s gates=%s sensitive=%s\n' \
      "${f}" "$(canonical_gates "$(gates_for_path "${f}")")" "$(is_sensitive "${f}" && printf '1' || printf '0')"
  done <<<"${list}"
}

if [ "${MODE}" = "run" ]; then
  cd "${ROOT_DIR}" || exit 2
  if [ "${FILES_GIVEN}" -eq 1 ]; then
    LIST="$(printf '%s\n' "${FILES_ARG}" | tr ' ' '\n' | sed '/^$/d')"
  else
    if ! git rev-parse --git-dir >/dev/null 2>&1; then
      printf 'ERROR: 不在 git 仓库内，且未给 --files → fail-closed\n' >&2
      exit 2
    fi
    if ! git rev-parse --verify --quiet "${BASE_REF}" >/dev/null; then
      printf 'ERROR: 基线 %s 不存在 → fail-closed（可用 --base 指定）\n' "${BASE_REF}" >&2
      exit 2
    fi
    LIST="$(collect_git_files "${BASE_REF}")"
  fi
  decide "${LIST}"
  exit 0
fi

# ---------------------------------------------------------------- self-test（AC-1）
# 逐例比对 contract_check 与 gates；用例数与断言数以输出 SUMMARY 为准（旧文案曾写死「七例」「九例」，
#   增例后失准 ⇒ 现改为在 SUMMARY 里只报实测 passed/failed，文案不再声称具体例数）。
assert_case() { # $1=例名 $2=文件列表 $3=期望 contract_check $4=期望 gates $5=期望 files
  local name="${1}" list="${2}" want_cc="${3}" want_gates="${4}" want_files="${5}"
  local out cc gates files
  FILES_ARG="${list}"
  FILES_GIVEN=1
  out="$(decide "${list}" 2>&1)"
  printf 'INFO  %s → %s\n' "${name}" "${out}" | sed -n '1,3p'
  files="$(printf '%s\n' "${out}" | sed -n 's/^CLASSIFY DECISION files=\([0-9]*\).*/\1/p')"
  cc="$(printf '%s\n' "${out}" | sed -n 's/.*contract_check=\([01]\).*/\1/p')"
  gates="$(printf '%s\n' "${out}" | sed -n 's/^CLASSIFY DECISION .* gates=\(.*\)$/\1/p')"
  if [ "${files}" = "${want_files}" ] && [ "${cc}" = "${want_cc}" ] && [ "${gates}" = "${want_gates}" ]; then
    ok "${name}: files=${files} contract_check=${cc} gates=${gates}"
  else
    bad "${name}: 实得 files=${files} contract_check=${cc} gates=${gates}；期望 files=${want_files} contract_check=${want_cc} gates=${want_gates}"
  fi
}

printf 'INFO  self-test：逐例逐项比对\n'
assert_case '①清单内（proto）' 'proto/soxbot/v1/common.proto' '1' 'unit,coverage,conformance,ci-check' '1'
assert_case '②清单外（crate 源码）' 'crates/core/src/foo.rs' '0' 'unit,coverage,ci-check,i18n' '1'
assert_case '③纯文档' 'docs/design/README.md' '0' 'ci-check,doc-flags' '1'
assert_case '④无改动' '' '0' 'none' '0'
assert_case '⑤scripts 面（#89）' 'scripts/foo.sh' '0' 'locale-robust,ci-check,negative' '1'
# ⑥⑦：**含 `*` 的敏感面模式**（Issue #127）——引号化 pattern 会使这两例全灭。
assert_case '⑥清单内（glob 路径 crates/*/src/lib.rs）' 'crates/cli/src/lib.rs' '1' 'unit,coverage,ci-check,i18n' '1'
assert_case '⑦清单内（glob 路径 scripts/check-*.sh）' 'scripts/check-foo.sh' '1' 'locale-robust,ci-check,negative' '1'
# ⑧⑨：check-lane-c 条件触发（#217 S6 / TC-LCC-6-1~6-2）——审批核心面选中，其他目录不扩大。
assert_case '⑧审批核心面（tools/）选中 check-lane-c' 'crates/core/src/tools/approval.rs' '0' 'unit,coverage,ci-check,i18n,check-lane-c' '1'
assert_case '⑨非审批面（agent/）不选 check-lane-c' 'crates/core/src/agent/run.rs' '0' 'unit,coverage,ci-check,i18n' '1'
# ⑩⑪：doc-flags 条件触发（业主 2026-12）——文档面与解析器面各选中一次，
#      crate 源码（不碰文档/解析器）必须**不**选中（触发面不扩大）。
assert_case '⑩解析器面（args.rs）选中 doc-flags' 'crates/cli/src/args.rs' '0' 'unit,coverage,ci-check,i18n,doc-flags' '1'
assert_case '⑪非文档/解析器面不选 doc-flags' 'crates/core/src/agent/supervisor.rs' '0' 'unit,coverage,ci-check,i18n' '1'
# ⑫～⑭：`pub use` 重导出面（ADR-073）——子目录 `mod.rs` / 顶层 `src/mod.rs` 都算公开面；
#   普通 `src/foo.rs` 不算（与 `lib.rs` 同一模式族的既有边界；`foo.rs` 内的 `pub use` 仍漏，见 ADR-073）。
assert_case '⑫子目录 mod.rs 判契约面' 'crates/core/src/prompt/mod.rs' '1' 'unit,coverage,ci-check,i18n' '1'
assert_case '⑬顶层 src/mod.rs 判契约面' 'crates/core/src/mod.rs' '1' 'unit,coverage,ci-check,i18n' '1'
assert_case '⑭非 mod.rs 不判契约面' 'crates/core/src/prompt/skills.rs' '0' 'unit,coverage,ci-check,i18n' '1'

if [ "${FAILED}" -eq 0 ]; then
  printf 'CLASSIFY SELF-TEST SUMMARY  passed=%s failed=%s\n' "${PASSED}" "${FAILED}"
  exit 0
fi
printf 'CLASSIFY SELF-TEST SUMMARY  passed=%s failed=%s\n' "${PASSED}" "${FAILED}"
exit 1
