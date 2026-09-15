#!/usr/bin/env bash
# ============================================================================
# check-locale-robust.sh —— 「变量引用紧邻非 ASCII 字符」机械防回归门禁（Issue #43）。
#
# 背景（Issue #43 §1.2）：macOS libc 在 UTF-8 locale 下把 >= 0x80 的单字节误判为
#   「字母数字」，bash 扫描变量名时会把紧随其后的全角字符并入变量名 →
#   `set -u` 报 `unbound variable` 并中止 ⇒ 门禁在 macOS 默认 locale 下「假红」。
#   修法统一为 `${VAR}` 显式定界（见 Issue #43 §4）。
#
# 判据：
#   AC-1  本目录（默认 <repo>/scripts）下 *.sh 中「`$IDENT` 紧跟 ord(c) > 127 的字符」
#         的出现次数必须 = 0（Issue #43 §1.3 基线 = 81）。`${VAR}` 天然不匹配
#         （`$` 之后是 `{`），无需额外排除。
#         **本脚本自身在扫描范围内，不豁免**（自指闭环）⇒ 本文件全量 `${VAR}` 书写。
#   AC-5  负例（防恒真）：对**临时副本**注入一处违规 → 扫描器必须**非零退出**并**指名**
#         （文件:行号）。真实仓库文件不被修改。
#   前置  工作区必须干净（`git status --porcelain` 为空）。脏树时既有门禁
#         （negative-tests / check-task-ledger）按设计返回 rc=2（Issue #43 §5 F8）⇒
#         本脚本同样判失败并给出说明，避免把「脏树红」误读为「locale 假红」。
#
# 纯本地：不调用 gh、不联网。fail-closed：任何不可判定/解析失败一律判失败。
#
# 扫描语义说明：判据是**字节级**的（ord(c) > 127 ⇔ 该字符的 UTF-8 编码首字节 >= 0x80；
#   对合法 UTF-8 二者等价），故**仅在 grep 求值时**使用 `LC_ALL=C`（不导出、不改脚本
#   的全局 locale —— 见 Issue #43 §4「拒绝全局 LC_ALL=C 包装」）。
#
# bash 兼容性：只用 bash 3.2 可用特性（macOS /bin/bash）。
# ============================================================================
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

# 字节级 ERE：字面 `$` + 标识符 + 紧跟一个 >= 0x80 的字节。
# C locale 下 `[^[:cntrl:][:print:]]` == 0x80-0xFF。
PATTERN='\$[A-Za-z_][A-Za-z0-9_]*[^[:cntrl:][:print:]]'

SCAN_DIR="${ROOT}/scripts"
SCAN_ONLY=0
RUN_NEGCASE=1

PASSED=0
FAILED=0
VIOLATIONS=0
SCANNED=0

usage() {
  cat <<'USAGE'
用法: bash scripts/check-locale-robust.sh [选项]

选项:
  --scan-dir DIR   指定待扫描目录（默认 <repo>/scripts）
  --scan-only      仅扫描并打印结果（跳过工作区状态提示与负例；供负例递归自测使用）
  --no-negcase     跳过负例自测（AC-5 将不被验证）
  --help, -h       打印本帮助

判据:
  AC-1  待扫描目录下 *.sh 中「`$IDENT` 紧跟 ord(c) > 127 的字符」出现次数 = 0
        （含本脚本自身，不豁免）
  AC-5  对临时副本注入一处违规 → 扫描器非零退出并指名（文件:行号）
  提示  工作区状态（`git status --porcelain`；**不参与判定**，仅 WARN）
USAGE
}

ok() {
  printf '[PASS] %s\n' "${1}"
  PASSED=$((PASSED + 1))
}

bad() {
  printf '[FAIL] %s\n' "${1}"
  FAILED=$((FAILED + 1))
}

# 扫描 ${1} 目录下的 *.sh；命中逐条打印「文件:行号: 片段」；写入全局 VIOLATIONS / SCANNED
scan_dir() {
  local dir="${1}"
  local f out hit lineno raw
  VIOLATIONS=0
  SCANNED=0
  for f in "${dir}"/*.sh; do
    [ -f "${f}" ] || continue
    SCANNED=$((SCANNED + 1))
    out=""
    out="$(LC_ALL=C grep -n -oE "${PATTERN}" "${f}" 2>/dev/null)" || out=""
    [ -n "${out}" ] || continue
    while IFS= read -r hit; do
      [ -n "${hit}" ] || continue
      lineno="${hit%%:*}"
      case "${lineno}" in
      '' | *[!0-9]*)
        printf 'ERROR: 无法解析扫描输出（%s）: %s → fail-closed\n' "${f}" "${hit}" >&2
        exit 2
        ;;
      esac
      if ! raw="$(LC_ALL=C sed -n "${lineno}p" "${f}")"; then
        printf 'ERROR: 读取 %s:%s 失败 → fail-closed\n' "${f}" "${lineno}" >&2
        exit 2
      fi
      printf '%s:%s: %s\n' "${f}" "${lineno}" "${raw}"
      VIOLATIONS=$((VIOLATIONS + 1))
    done <<<"${out}"
  done
}

# AC-5 负例：临时副本注入 → 断言非零 + 指名；真实仓库文件不被修改
negcase() {
  local tmp probe rc out
  if ! tmp="$(mktemp -d)"; then
    bad '负例：mktemp -d 失败 → fail-closed'
    return 0
  fi
  probe="${tmp}/scripts/probe-negcase.sh"
  printf 'INFO  负例：临时副本 = %s（真实仓库文件不被修改）\n' "${tmp}"
  if ! cp -R "${ROOT}/scripts" "${tmp}/scripts"; then
    printf 'ERROR: 负例：复制 scripts 到临时副本失败 → fail-closed\n' >&2
    bad '负例：无法建立临时副本'
    rm -rf "${tmp}"
    return 0
  fi
  # 注入一处违规。用占位符 + sed 两段式，避免**本文件源码自身**出现违规形态（自指闭环）。
  if ! printf '%s\n' '#!/usr/bin/env bash' ': "@@PROBE@@（负例注入：变量名被全角字符吞并）"' >"${probe}"; then
    printf 'ERROR: 负例：写入探针失败 → fail-closed\n' >&2
    bad '负例：无法写入探针文件'
    rm -rf "${tmp}"
    return 0
  fi
  if ! LC_ALL=C sed -i.bak 's/@@PROBE@@/$LOCALE_ROBUST_NEGCASE/' "${probe}"; then
    printf 'ERROR: 负例：注入替换失败 → fail-closed\n' >&2
    bad '负例：注入替换失败'
    rm -rf "${tmp}"
    return 0
  fi
  printf 'INFO  负例：注入后探针第 2 行 = '
  LC_ALL=C sed -n '2p' "${probe}"
  printf 'INFO  负例：以下为扫描器对临时副本的实际输出\n'
  rc=0
  out="$(bash "${ROOT}/scripts/check-locale-robust.sh" --scan-dir "${tmp}/scripts" --scan-only 2>&1)" || rc=$?
  printf 'INFO  负例：扫描器 rc=%s\n' "${rc}"
  printf '%s\n' "${out}"
  if [ "${rc}" -eq 0 ]; then
    bad '负例恒真：注入违规后扫描器 rc=0（防恒真失效）'
  else
    ok "负例非恒真：注入违规后扫描器 rc=${rc}（非零）"
  fi
  case "${out}" in
  *"probe-negcase.sh:2:"*) ok '负例指名：输出含「文件:行号」= probe-negcase.sh:2' ;;
  *) bad '负例未指名：输出不含 probe-negcase.sh:2' ;;
  esac
  case "${out}" in
  *"LOCALE_ROBUST_NEGCASE"*) ok '负例指名：输出含被注入的变量名 LOCALE_ROBUST_NEGCASE' ;;
  *) bad '负例未指名：输出不含被注入的变量名 LOCALE_ROBUST_NEGCASE' ;;
  esac
  case "${out}" in
  *"violations=1"*) ok '负例计数：扫描器报告 violations=1（恰好一处）' ;;
  *) bad '负例计数：扫描器未报告 violations=1' ;;
  esac
  rm -rf "${tmp}"
}

while [ "$#" -gt 0 ]; do
  case "${1}" in
  --scan-dir)
    if [ "$#" -lt 2 ]; then
      printf 'ERROR: --scan-dir 缺少参数\n' >&2
      exit 2
    fi
    SCAN_DIR="${2}"
    shift 2
    ;;
  --scan-only)
    SCAN_ONLY=1
    shift
    ;;
  --no-negcase)
    RUN_NEGCASE=0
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

printf 'INFO  仓库根 = %s\n' "${ROOT}"
printf 'INFO  扫描目录 = %s\n' "${SCAN_DIR}"

if [ "${SCAN_ONLY}" -eq 1 ]; then
  scan_dir "${SCAN_DIR}"
  printf 'SCAN  dir=%s files=%s violations=%s\n' "${SCAN_DIR}" "${SCANNED}" "${VIOLATIONS}"
  if [ "${VIOLATIONS}" -eq 0 ]; then
    exit 0
  fi
  exit 1
fi

printf 'INFO  判据模式（C locale 字节级 ERE） = %s\n' "${PATTERN}"

# ---- 工作区状态（**仅提示，不参与判定**；Issue #43 TL-2 修法 2026-09-15） ----
# 原因：本脚本会被「按设计在脏树 / 临时 worktree 内运行既有门禁」的用例调用
#        （如 negative-tests 的 TC-AC3-2 会用 stub_gate 改写 gate.sh 后跑 gate.sh all）。
#        若把「脏树」判为 FAIL，则 locale-robust 在那些场景下恒红，并使 gate.sh 三态计数移位。
#        原则线：**「能判定但脏」→ `[WARN]`（不参与判定）；「无法判定」（git 缺失/status 失败）→ fail-closed。**
#        判定主体始终只有 AC-1（violations）与 AC-5（负例）。
if ! command -v git >/dev/null 2>&1; then
  bad '工作区状态：git 不可用 → fail-closed（无法判定状态，属异常环境）'
else
  DIRTY=""
  if ! DIRTY="$(cd "${ROOT}" && git status --porcelain 2>&1)"; then
    bad '工作区状态：git status 执行失败 → fail-closed（无法判定状态，属异常环境）'
  elif [ -n "${DIRTY}" ]; then
    printf 'DIRTY（git status --porcelain）:\n%s\n' "${DIRTY}"
    printf '[WARN] 工作区状态：不干净 —— 既有门禁（negative-tests / check-task-ledger）按设计会返回 rc=2，请先提交/清理后复跑（勿误读为 locale 假红）\n'
  else
    printf '[WARN] 工作区状态：干净\n'
  fi
fi

# ---- AC-1：扫描器 ----
scan_dir "${SCAN_DIR}"
printf 'INFO  扫描器：files=%s violations=%s\n' "${SCANNED}" "${VIOLATIONS}"
if [ "${VIOLATIONS}" -eq 0 ]; then
  ok "扫描器（AC-1）：变量引用紧邻非 ASCII 出现次数 = 0（扫描 ${SCANNED} 个 *.sh，含本脚本自身，无豁免）"
else
  bad "扫描器（AC-1）：变量引用紧邻非 ASCII 出现次数 = ${VIOLATIONS}（期望 0；Issue #43 §1.3 基线 = 81）"
fi

# ---- AC-5：负例（对临时副本注入） ----
if [ "${RUN_NEGCASE}" -eq 1 ]; then
  negcase
else
  printf 'INFO  负例自测已按 --no-negcase 跳过（AC-5 本次未被验证）\n'
fi

printf 'LOCALE ROBUST SUMMARY  passed=%s failed=%s scanned=%s violations=%s\n' \
  "${PASSED}" "${FAILED}" "${SCANNED}" "${VIOLATIONS}"
if [ "${FAILED}" -eq 0 ]; then
  exit 0
fi
exit 1
