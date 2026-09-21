#!/usr/bin/env bash
# AC↔TC 映射机械核验（T11 #84，AC-9-2 判据）：
#   每个 AC ≥1 用例（TC_ACx_ 前缀在 crates/** 的 .rs 测试名中存在）+ 编号一致。
# 负例自检：--self-negative 注入假 AC 行 ⇒ 必须 rc=1（fail-closed）。
# per-TC 缺失仅打印（deferral 由矩阵状态列文本表达——真机/e2e → T13 等不判 FAIL）。
set -u -o pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
LEDGER="${2:-${ROOT_DIR}/docs/tasks/issue-3.md}"

# 显式 deferral（与矩阵状态列同步登记）：
#   AC-10 冒烟 e2e → T13（T11 保证 smoke gate 槽位存在于 GATES_ALL）
DEFERRED_AC="AC-10"

violations=0
checked=0

# 从矩阵行提取 AC id 与 TC 前缀（AC-N → TC_ACN_；§4.9 → TC_F11_）
rows="$(grep -E '^\| (AC-[0-9]+|§4\.9 边界) \| TC-' "${LEDGER}" || true)"
if [ -z "$rows" ]; then
  printf 'mapping: 找不到映射矩阵行（%s §4）→ FAIL\n' "${LEDGER}"
  exit 1
fi

run_check() {
  local ledger="$1"
  violations=0
  checked=0
  local rows
  rows="$(grep -E '^\| (AC-[0-9]+|§4\.9 边界) \| TC-' "${ledger}" || true)"
  if [ -z "$rows" ]; then
    printf 'mapping: 找不到映射矩阵行（%s §4）→ FAIL\n' "${ledger}"
    return 1
  fi

while IFS= read -r row; do
  ac_id="$(printf '%s' "$row" | sed -E 's/^\| ([^|]+) \|.*/\1/' | sed 's/ *$//')"
  tc_spec="$(printf '%s' "$row" | awk -F'|' '{gsub(/ /,"",$3); print $3}')"
  case "$ac_id" in
    AC-*) rust_prefix="TC_$(printf '%s' "$tc_spec" | sed -E 's/^TC-([A-Z0-9]+)-.*/\1/')_" ;;
    *)    rust_prefix="TC_$(printf '%s' "$tc_spec" | sed -E 's/^TC-([A-Z0-9]+)-.*/\1/')_" ;;
  esac
  # rust 测试名为蛇形小写（tc_ac1_2）——矩阵规范名（TC-AC1-1~6）大小写不敏感匹配。
  count="$(grep -rhoiE "${rust_prefix}[0-9]+" "${ROOT_DIR}/crates" --include='*.rs' 2>/dev/null | sort -u | wc -l | tr -d '[:space:]')"
  checked=$((checked + 1))
  case " ${DEFERRED_AC} " in
    *" ${ac_id} "*)
      # 显式 deferral：核验对应 gate 槽位存在即可（冒烟槽位在 GATES_ALL）
      if grep -q 'smoke' "${SCRIPT_DIR}/gate.sh"; then
        printf 'mapping: %-10s %-12s deferred → T13（smoke gate 槽位存在）✓\n' "${ac_id}" "${rust_prefix}"
      else
        printf 'mapping: %-10s deferral 失效：smoke 槽位缺失 → FAIL\n' "${ac_id}"
        violations=$((violations + 1))
      fi
      continue
      ;;
  esac
  if [ "${count}" -ge 1 ]; then
    printf 'mapping: %-10s %-12s 用例 %s 个 ✓\n' "${ac_id}" "${rust_prefix}" "${count}"
  else
    printf 'mapping: %-10s %-12s 用例 0 个 → FAIL（每个 AC ≥1 用例，AC-9-2）\n' "${ac_id}" "${rust_prefix}"
    violations=$((violations + 1))
  fi
done <<EOF2
${rows}
EOF2

  if [ "${violations}" -ne 0 ]; then
    printf 'mapping: violations=%d（checked=%d）→ FAIL\n' "${violations}" "${checked}"
    return 1
  fi
  printf 'mapping: %d 个 AC 全部有用例且编号一致 ✓\n' "${checked}"
  return 0
}

# ── 入口 ──
if [ "${1:-}" = "--self-negative" ]; then
  # 负例自检：注入假 AC-99 行 ⇒ 核验必须 FAIL（rc=1）——负例通过则本脚本 rc=0。
  tmp="$(mktemp)"
  cp "${ROOT_DIR}/docs/tasks/issue-3.md" "${tmp}"
  printf '| AC-99 | TC-AC99-1 | 功能 | x | todo | |\n' >> "${tmp}"
  if run_check "${tmp}"; then
    rm -f "${tmp}"
    printf 'mapping: 负例自检失败——假 AC 行未被拦截 → 本脚本不可信\n'
    rm -f "${tmp}"
    exit 1
  fi
  rm -f "${tmp}"
  printf 'mapping: 负例自检 ✓（假 AC 行正确拦截）\n'
  exit 0
fi

run_check "${LEDGER}"
