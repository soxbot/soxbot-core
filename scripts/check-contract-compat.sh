#!/usr/bin/env bash
# shellcheck disable=SC2254
# ^ 文件级豁免 SC2254：本脚本的不可逆面清单**刻意**使用未加引号的 glob 模式
#   （如 `crates/*/src/lib.rs`、`scripts/check-*.sh`）作为匹配语义的一部分，
#   引号化会使其退化为字面量比较。匹配目标（${path}）始终加引号。
# ============================================================================
# check-contract-compat.sh —— 不可逆面「契约兼容」机械检查（Issue #70 · AC-3）
#
# 定位：轻轨**不阻断**不可逆面改动，但这类改动必须**同一 commit 内**附带兼容/迁移处理，
#   并由本脚本给出二值判定（rc=0 / rc≠0）。发布门（scripts/release-gate.sh）会再跑一次。
#
# 不可逆面清单**不在本文件**——唯一真相源是 scripts/classify-change.sh 的常量
#   （AC-2）。本脚本通过调用它的 `--print-sensitive` / 决策输出来获得清单，
#   从而避免双份真源漂移。
#
# 判定结构（三层）：
#   L1 前置：改动是否触及不可逆面？未触及 ⇒ rc=0（无事可做）。
#   L2 兼容说明：若触及**契约类**不可逆面（proto / crates/protocol / docs/schema /
#      Cargo.toml / crates/*/src/lib.rs），则同一提交内必须出现 `docs/schema/**`
#      或 `docs/design/decisions/**` 的改动（= 兼容说明或 ADR）。
#      **治理类**不可逆面（docs/agents / .pi/agents / AGENTS.md / scripts / .github）
#      不要求兼容说明——协议兼容说明针对协议与数据契约，对治理面不适用。
#   L3 协议字段扫描（**机械近似**，非语义级）：对改动的 `proto/**/*.proto` 比较
#      基线版与当前版：
#        · 基线字段号在当前版消失且未被 `reserved` ⇒ 违规
#        · 同字段号类型变更 ⇒ 违规
#        · 同字段号改名 ⇒ WARN（protobuf 线上兼容，不阻断）
#      ★ 边界（不得读作"已证明协议兼容"）：未引入 `buf breaking`，
#        本层只覆盖字段号/类型两类机械可判形态，**不覆盖**语义级兼容
#        （如语义变更、enum 值含义变更、oneof 重组)。
#   L4 conformance 回放：默认执行 `scripts/gate.sh conformance`（C-1~C-6）；
#      `--no-conformance` 可跳过（self-test 与离线场景用，**跳过时在输出标注**）。
#
# 退出码：0 = 通过；1 = 违规（含契约说明缺失）；2 = 前置不满足 / 参数非法（fail-closed）。
#
# bash 兼容性：仅 bash 3.2 可用特性（macOS /bin/bash）；全量 `${VAR}` 书写。
# ============================================================================
set -u -o pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
CLASSIFY="${SCRIPT_DIR}/classify-change.sh"

# 需要「兼容说明」的契约类路径（与治理类区分；理由见文件头 L2）
NEEDS_NOTE_LIST='
proto/
crates/protocol/
crates/*/src/lib.rs
docs/schema/
Cargo.toml
'

PASSED=0
FAILED=0
WARNED=0

ok() {
  printf '[PASS] %s\n' "${1}"
  PASSED=$((PASSED + 1))
}
bad() {
  printf '[FAIL] %s\n' "${1}"
  FAILED=$((FAILED + 1))
}
warn() {
  printf '[WARN] %s\n' "${1}"
  WARNED=$((WARNED + 1))
}

usage() {
  cat <<'USAGE'
用法: bash scripts/check-contract-compat.sh [选项]

选项:
  --base REF        比较基线（默认 main）
  --files "a b c"   直接指定改动文件列表（空格**或**换行分隔；默认由 classify-change.sh 从 git 推导）
  --no-conformance  跳过 L4（gate.sh conformance）；跳过时输出会显式标注
  --self-test       跑四例自检后退出（不依赖 git / cargo）
  --help, -h        打印本帮助

判定层: L1 前置 → L2 兼容说明 → L3 协议字段扫描（机械近似）→ L4 conformance 回放
退出码: 0 = 通过；1 = 违规；2 = 前置不满足 / 参数非法
USAGE
}

# ---------------------------------------------------------------- 路径判定
# $1=路径 ⇒ 0 表示需要兼容说明
needs_note() {
  local path="${1}" pat
  while IFS= read -r pat; do
    [ -n "${pat}" ] || continue
    case "${pat}" in
    */) case "${path}" in ${pat}*) return 0 ;; esac ;;
    *'*'*) case "${path}" in ${pat}) return 0 ;; esac ;;
    *) [ "${path}" = "${pat}" ] && return 0 ;;
    esac
  done <<<"${NEEDS_NOTE_LIST}"
  return 1
}

# ---------------------------------------------------------------- L3 纯函数
# $1=proto 文件 ⇒ 输出 `N<TAB>type<TAB>name`（每行一个字段声明）
# 用 awk（POSIX 可移植）：BSD sed 不支持 `\?`，且替换串中的 `\t` 在 BSD 下是字面 t。
# 边界：`map<string, X> m = 1;` 这类含内嵌空格的类型，type 字段会被切成残片；
#   但同一文件两次解析结果一致，故「基线 vs 当前」的类型比对依然有效。
proto_fields() {
  local f="${1}"
  [ -f "${f}" ] || return 0
  awk '
    /^[[:space:]]*(repeated[[:space:]]+)?[A-Za-z_][A-Za-z0-9_.]*[[:space:]]+[A-Za-z_][A-Za-z0-9_]*[[:space:]]*=[[:space:]]*[0-9]+[[:space:]]*;/ {
      line = $0
      sub(/\/\/.*$/, "", line)
      sub(/;[[:space:]]*$/, "", line)
      eq = 0
      for (i = 1; i <= length(line); i++) if (substr(line, i, 1) == "=") eq = i
      if (eq == 0) next
      num = substr(line, eq + 1)
      gsub(/[[:space:]]/, "", num)
      if (num !~ /^[0-9]+$/) next
      n = split(substr(line, 1, eq - 1), a, /[[:space:]]+/)
      k = 0
      for (i = 1; i <= n; i++) if (a[i] != "") { k++; tok[k] = a[i] }
      if (k < 2) next
      name = tok[k]
      type = tok[k - 1]
      if (type == "repeated" && k >= 3) type = tok[k - 2]
      printf "%s\t%s\t%s\n", num, type, name
    }
  ' "${f}"
}

# $1=proto 文件 ⇒ 输出被 reserved 的字段号（每行一个，含区间展开）
proto_reserved() {
  local f="${1}"
  [ -f "${f}" ] || return 0
  awk '
    /^[[:space:]]*reserved[[:space:]]/ {
      line = $0
      sub(/;.*/, "", line)
      sub(/^[[:space:]]*reserved[[:space:]]+/, "", line)
      n = split(line, a, /[[:space:]]*,[[:space:]]*/)
      for (i = 1; i <= n; i++) {
        if (a[i] ~ /^[0-9]+$/) { print a[i]; continue }
        if (a[i] ~ /^[0-9]+[[:space:]]+to[[:space:]]+[0-9]+$/) {
          m = split(a[i], b, /[[:space:]]+to[[:space:]]+/)
          if (m == 2) for (j = b[1] + 0; j <= b[2] + 0; j++) print j
        }
      }
    }
  ' "${f}"
}

# $1=基线文件 $2=当前文件 ⇒ 逐项比对；违规计入 FAILED
compare_proto() {
  local base="${1}" head="${2}" label="${3}"
  local n t nm h_type h_name res

  if [ ! -f "${base}" ]; then
    ok "L3 ${label}: 基线无此文件（新增 proto）⇒ 不构成破坏性变更"
    return 0
  fi
  if [ ! -f "${head}" ]; then
    bad "L3 ${label}: 基线存在而当前版整个文件缺失 ⇒ 破坏性变更（删除协议文件）"
    return 0
  fi

  res="$(proto_reserved "${head}" | sort -u)"
  while IFS="$(printf '\t')" read -r n t nm; do
    [ -n "${n}" ] || continue
    h_type="$(proto_fields "${head}" | awk -F'\t' -v k="${n}" '$1==k{print $2; exit}')"
    if [ -z "${h_type}" ]; then
      case " $(printf '%s' "${res}" | tr '\n' ' ') " in
      *" ${n} "*)
        ok "L3 ${label}: 字段号 ${n}（${nm}）已删除但已 \`reserved\` ⇒ 合规"
        ;;
      *)
        bad "L3 ${label}: 字段号 ${n}（${nm}）在当前版消失且未 \`reserved\` ⇒ 破坏性变更"
        ;;
      esac
      continue
    fi
    if [ "${h_type}" != "${t}" ]; then
      bad "L3 ${label}: 字段号 ${n} 类型由 ${t} 变为 ${h_type} ⇒ 破坏性变更"
      continue
    fi
    h_name="$(proto_fields "${head}" | awk -F'\t' -v k="${n}" '$1==k{print $3; exit}')"
    if [ "${h_name}" != "${nm}" ]; then
      warn "L3 ${label}: 字段号 ${n} 改名 ${nm} → ${h_name}（线上兼容，仅提示）"
    else
      ok "L3 ${label}: 字段号 ${n}（${nm}）类型与名字均未变"
    fi
  done < <(proto_fields "${base}")
}

# ---------------------------------------------------------------- 主检查
# $1=换行分隔的文件列表 $2=base ref $3=是否触及不可逆面（0/1；来自 classify-change.sh）
run_check() {
  local list="${1}" base="${2}" sens_any="${3:-0}"
  local f has_note=0 contract=0 nchecked=0

  while IFS= read -r f; do
    [ -n "${f}" ] || continue
    # 兼容说明的判定**独立于**不可逆面判定：
    # `docs/design/decisions/**` 本身不是不可逆面（needs_note=假），
    # 故不能放在 needs_note 分支内——否则 L2 **结构上永远不通过**。
    case "${f}" in
    docs/schema/* | docs/design/decisions/*) has_note=1 ;;
    esac
    if needs_note "${f}"; then
      contract=1
    fi
  done <<<"${list}"

  if [ "${contract}" -eq 0 ]; then
    if [ "${sens_any}" = "1" ]; then
      ok 'L1 前置: 触及**治理类**不可逆面（非契约类）⇒ 无需兼容说明；由 standard / locale-robust / ci-check 门禁覆盖'
    else
      ok 'L1 前置: 未触及不可逆面 ⇒ 契约检查无事可做'
    fi
    return 0
  fi

  printf 'INFO  L1 前置: 触及契约类不可逆面 ⇒ 需兼容说明 + 字段扫描\n'

  if [ "${has_note}" -eq 1 ]; then
    ok 'L2 兼容说明: 同一提交内出现 docs/schema/** 或 docs/design/decisions/** 改动'
  else
    bad 'L2 兼容说明: 触及契约类不可逆面但同一提交内无 docs/schema/** 或 docs/design/decisions/** 改动'
  fi

  while IFS= read -r f; do
    [ -n "${f}" ] || continue
    case "${f}" in
    *.proto) ;;
    *) continue ;;
    esac
    nchecked=$((nchecked + 1))
    local tmp_base
    tmp_base="$(mktemp "${TMPDIR:-/tmp}/cc-base-XXXXXX")" || {
      bad 'L3: mktemp 失败 → fail-closed'
      return 0
    }
    if ! git -C "${ROOT_DIR}" show "${base}:${f}" >"${tmp_base}" 2>/dev/null; then
      : >"${tmp_base}"
    fi
    compare_proto "${tmp_base}" "${ROOT_DIR}/${f}" "${f}"
    rm -f "${tmp_base}"
  done <<<"${list}"

  if [ "${nchecked}" -eq 0 ]; then
    ok 'L3 协议字段扫描: 本次无 .proto 改动 ⇒ 无字段级风险'
  fi
  return 0
}

# ---------------------------------------------------------------- 参数
BASE_REF="main"
FILES_ARG=""
FILES_GIVEN=0
RUN_CONFORMANCE=1
MODE="run"

while [ "$#" -gt 0 ]; do
  case "${1}" in
  --base)
    if [ "$#" -lt 2 ]; then
      printf 'ERROR: --base 缺少参数\n' >&2
      exit 2
    fi
    BASE_REF="${2}"
    shift 2
    ;;
  --files)
    if [ "$#" -lt 2 ]; then
      printf 'ERROR: --files 缺少参数\n' >&2
      exit 2
    fi
    FILES_ARG="${2}"
    FILES_GIVEN=1
    shift 2
    ;;
  --no-conformance)
    RUN_CONFORMANCE=0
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

# ---------------------------------------------------------------- self-test（AC-3）
if [ "${MODE}" = "self-test" ]; then
  printf 'INFO  self-test：契约层六例\n'
  TMPD="$(mktemp -d "${TMPDIR:-/tmp}/cc-selftest-XXXXXX")" || {
    printf 'ERROR: mktemp -d 失败 → fail-closed\n' >&2
    exit 2
  }
  trap 'rm -rf "${TMPD}"' EXIT

  # 探针：执行判定并**回收其内部计数**，只留下「本次是否产生违规」供断言使用。
  # 理由：②③ 是**期望产生违规**的负例，其 [FAIL] 行是探针的产物，不得计入最终退出码。
  probe_compare() { # $@ = compare_proto 参数
    local bp="${PASSED}" bf="${FAILED}" bw="${WARNED}"
    compare_proto "$@" >/dev/null 2>&1
    PROBE_FAILED=$((FAILED - bf))
    PASSED="${bp}"
    FAILED="${bf}"
    WARNED="${bw}"
  }

  # ① 无契约类改动 ⇒ 无事可做（期望 PROBE_FAILED = 0）
  BP="${PASSED}"
  BF="${FAILED}"
  BW="${WARNED}"
  run_check 'crates/core/src/foo.rs' "${BASE_REF}" '0' >/dev/null 2>&1
  PROBE_FAILED=$((FAILED - BF))
  PASSED="${BP}"
  FAILED="${BF}"
  WARNED="${BW}"
  if [ "${PROBE_FAILED}" -eq 0 ]; then
    ok '①无契约类改动: 未被判违规'
  else
    bad '①无契约类改动: 竟被判违规'
  fi

  # ② 字段号删除且未 reserved ⇒ 违规
  P_BASE="${TMPD}/b.proto"
  P_HEAD="${TMPD}/h.proto"
  printf 'syntax = "proto3";\nmessage M {\n  string a = 1;\n  int32 b = 2;\n}\n' >"${P_BASE}"
  printf 'syntax = "proto3";\nmessage M {\n  string a = 1;\n}\n' >"${P_HEAD}"
  probe_compare "${P_BASE}" "${P_HEAD}" '②字段号删除'
  if [ "${PROBE_FAILED}" -gt 0 ]; then
    ok '②字段号删除且未 reserved ⇒ 判违规（负例非恒真）'
  else
    bad '②字段号删除且未 reserved ⇒ 竟未判违规'
  fi

  # ③ 字段类型变更 ⇒ 违规
  printf 'syntax = "proto3";\nmessage M {\n  int32 a = 1;\n}\n' >"${P_HEAD}"
  probe_compare "${P_BASE}" "${P_HEAD}" '③类型变更'
  if [ "${PROBE_FAILED}" -gt 0 ]; then
    ok '③字段号类型变更 ⇒ 判违规'
  else
    bad '③字段号类型变更 ⇒ 竟未判违规'
  fi

  # ④ 字段号与类型均不变（仅新增字段）⇒ 通过
  printf 'syntax = "proto3";\nmessage M {\n  string a = 1;\n  int32 b = 2;\n  bool c = 3;\n}\n' >"${P_HEAD}"
  probe_compare "${P_BASE}" "${P_HEAD}" '④兼容新增'
  if [ "${PROBE_FAILED}" -eq 0 ]; then
    ok '④字段号与类型均未变（仅新增字段）⇒ 未判违规'
  else
    bad '④字段号与类型均未变 ⇒ 竟被判违规'
  fi

  # ⑤ L2 兼容说明判定必须**非恒真非恒假**
  # 回归守卫：曾因 `has_note` 只在 `needs_note` 为真的分支内赋值
  # （而 `docs/design/decisions/**` 永远 needs_note=假）⇒ L2 结构上恒 FAIL。
  BP="${PASSED}"
  BF="${FAILED}"
  BW="${WARNED}"
  run_check "$(printf 'crates/core/src/lib.rs\ndocs/design/decisions/adr-000-x.md')" "${BASE_REF}" '1' >/dev/null 2>&1
  PROBE_FAILED=$((FAILED - BF))
  PASSED="${BP}"
  FAILED="${BF}"
  WARNED="${BW}"
  if [ "${PROBE_FAILED}" -eq 0 ]; then
    ok '⑤契约面 + 决策文档同批 ⇒ L2 通过（非恒假）'
  else
    bad '⑤契约面 + 决策文档同批 ⇒ L2 竟判违规（has_note 又失效）'
  fi

  BP="${PASSED}"
  BF="${FAILED}"
  BW="${WARNED}"
  run_check 'crates/core/src/lib.rs' "${BASE_REF}" '1' >/dev/null 2>&1
  PROBE_FAILED=$((FAILED - BF))
  PASSED="${BP}"
  FAILED="${BF}"
  WARNED="${BW}"
  if [ "${PROBE_FAILED}" -gt 0 ]; then
    ok '⑤契约面无决策文档 ⇒ L2 判违规（非恒真）'
  else
    bad '⑤契约面无决策文档 ⇒ L2 竟未判违规'
  fi

  printf 'CONTRACT COMPAT SELF-TEST SUMMARY  passed=%s failed=%s warned=%s\n' "${PASSED}" "${FAILED}" "${WARNED}"
  if [ "${FAILED}" -eq 0 ]; then
    exit 0
  fi
  exit 1
fi

# ---------------------------------------------------------------- 运行
cd "${ROOT_DIR}" || exit 2
if [ ! -x "${CLASSIFY}" ] && [ ! -f "${CLASSIFY}" ]; then
  printf 'ERROR: 缺少 %s → fail-closed\n' "${CLASSIFY}" >&2
  exit 2
fi

if [ "${FILES_GIVEN}" -eq 1 ]; then
  LIST="$(printf '%s\n' "${FILES_ARG}" | tr ' ' '\n' | sed '/^$/d')"
  SENS_ANY=0
  while IFS= read -r f; do
    [ -n "${f}" ] || continue
    if needs_note "${f}"; then
      SENS_ANY=1
      break
    fi
  done <<<"${LIST}"
else
  CLS_OUT="$(bash "${CLASSIFY}" --base "${BASE_REF}" 2>&1)" || {
    printf 'ERROR: classify-change.sh 判定失败 → fail-closed\n%s\n' "${CLS_OUT}" >&2
    exit 2
  }
  LIST="$(printf '%s\n' "${CLS_OUT}" | sed -n 's/^AFFECTED \([^ ]*\) .*/\1/p')"
  CC="$(printf '%s\n' "${CLS_OUT}" | sed -n 's/^CLASSIFY DECISION .*contract_check=\([01]\) .*/\1/p')"
  if [ -z "${CC}" ]; then
    printf 'ERROR: 无法从 classify-change.sh 输出解析 contract_check → fail-closed\n%s\n' "${CLS_OUT}" >&2
    exit 2
  fi
  SENS_ANY="${CC}"
  printf 'INFO  classify-change.sh: contract_check=%s files=%s\n' "${CC}" "$(printf '%s\n' "${LIST}" | sed '/^$/d' | wc -l | tr -d '[:space:]')"
fi

run_check "${LIST}" "${BASE_REF}" "${SENS_ANY}"

# ---- L4 conformance 回放 ----
if [ "${RUN_CONFORMANCE}" -eq 1 ]; then
  if bash "${ROOT_DIR}/scripts/gate.sh" conformance >/dev/null 2>&1; then
    ok 'L4 conformance 回放: gate.sh conformance rc=0（C-1~C-6）'
  else
    bad 'L4 conformance 回放: gate.sh conformance rc≠0（见 gate.sh conformance 输出）'
  fi
else
  warn 'L4 conformance 回放: 已按 --no-conformance 跳过（本次未被验证）'
fi

printf 'CONTRACT COMPAT SUMMARY  passed=%s failed=%s warned=%s\n' "${PASSED}" "${FAILED}" "${WARNED}"
if [ "${FAILED}" -eq 0 ]; then
  exit 0
fi
exit 1
