#!/usr/bin/env bash
# ============================================================================
# check-capability-matrix.sh —— 双面能力注册表覆盖矩阵（Epic #202 / #203 AC-2..AC-4）
#
# 断言三面一致（**双向**，缺任一面即 FAIL）：
#   ① 注册表（crates/core/src/capabilities.rs 的 CapabilitySpec 条目）
#   ② 显式面（crates/shell-tui/src/slash.rs 的 SlashAction 解析字面量）
#   ③ 模型面（工具表 TOOL_TABLE 或 agent/*.rs 的 *_TOOL_NAME 常量）
#
# 判据（与 crates/core/src/capabilities.rs::audit() **同源**，二者必须一致）：
#   - id 唯一、selftest 非空；
#   - human_only=true  ⇒ tool 必须为 None（防模型自提权限）；
#   - human_only=false ⇒ slash 与 tool 都必须存在（I1 双面齐备）。
#
# 负例自检（--self-negative）：向注册表副本注入「只实现一面的能力」⇒ 必须 rc=1。
# 无负例自检的判据等于恒真——R3 禁止伪造门禁。
#
# 用法：
#   bash scripts/check-capability-matrix.sh                # 正常核验
#   bash scripts/check-capability-matrix.sh --self-negative # 负例自检（必须 rc=1）
# ============================================================================
set -u -o pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"

REGISTRY="${ROOT_DIR}/crates/core/src/capabilities.rs"
SLASH="${ROOT_DIR}/crates/shell-tui/src/slash.rs"
TOOLS="${ROOT_DIR}/crates/core/src/tools/registry.rs"
AGENT_DIR="${ROOT_DIR}/crates/core/src/agent"

violations=0
checked=0

fail() { printf 'capability-matrix: %s\n' "$1"; violations=$((violations + 1)); }

# —— 提取注册表条目：id / slash / tool / human_only / selftest ——
# 形态：`CapabilitySpec { id: "x", ... slash: Some("/y") ... tool: Some("z") ... selftest: "TC_X" ... human_only: false, }`
# 逐条目解析（以 `CapabilitySpec {` 起、`},` 止），不依赖行内字段顺序。
parse_registry() { # $1=文件
  awk '
    /CapabilitySpec \{/ { inblk=1; buf="" }
    inblk { buf = buf " " $0 }
    inblk && /^    \},/ {
      inblk=0
      id=""; sl="NONE"; tl="NONE"; ho="false"; at="false"; st=""
      if (match(buf, /id: "[^"]*"/)) { id=substr(buf, RSTART+5, RLENGTH-6) }
      if (match(buf, /slash: Some\("[^"]*"\)/)) { sl=substr(buf, RSTART+13, RLENGTH-15) }
      if (match(buf, /tool: Some\("[^"]*"\)/)) { tl=substr(buf, RSTART+12, RLENGTH-14) }
      if (match(buf, /human_only: true/)) { ho="true" }
      if (match(buf, /auto_triggered: true/)) { at="true" }
      if (match(buf, /selftest: "[^"]*"/)) { st=substr(buf, RSTART+11, RLENGTH-12) }
      if (id != "") { printf "%s\t%s\t%s\t%s\t%s\t%s\n", id, sl, tl, ho, st, at }
    }
  ' "$1"
}

# —— 提取 slash.rs 的「字面量 → 变体」解析表 ——
# 形态：`"/policy" => SlashAction::Policy,`
# 另有**特判分支**（`if cmd == "/skill"`）不落 match 表——两种形态都必须被识别，
# 否则会漏判 `/skill`（2026-12-05 实测：初次实现即漏，本脚本当场检出）。
parse_slash() { # $1=文件
  {
    grep -oE '"/[a-z-]+" => SlashAction::[A-Za-z]+' "$1" \
      | sed -E 's/^"([^"]+)" => SlashAction::(.*)$/\1\t\2/'
    grep -oE 'cmd == "/[a-z-]+"' "$1" \
      | sed -E 's/^cmd == "([^"]+)"$/\1\t(pre-branch)/'
  } | sort -u
}

# —— 判工具面是否存在 ——
# 三条来源任一命中即视为已实现（本项目工具面分两处：TOOL_TABLE 静态表 +
# agent/*.rs 的 `pub const *_TOOL_NAME` 常量）。
tool_exists() { # $1=工具名
  local name="$1"
  if grep -qF "name: \"${name}\"" "${TOOLS}" 2>/dev/null; then return 0; fi
  if grep -rqF "_TOOL_NAME: &str = \"${name}\"" "${AGENT_DIR}" 2>/dev/null; then return 0; fi
  if grep -rqF "_TOOL_NAME: &'static str = \"${name}\"" "${AGENT_DIR}" 2>/dev/null; then return 0; fi
  return 1
}

slash_exists() { # $1=verb（如 /policy）
  parse_slash "${SLASH}" | cut -f1 | grep -qxF "$1"
}

run_check() { # $1=注册表文件
  local registry="$1"
  violations=0
  checked=0
  if [ ! -f "$registry" ]; then
    printf 'capability-matrix: 注册表缺失（%s）→ FAIL\n' "$registry"
    return 1
  fi
  local rows
  rows="$(parse_registry "$registry")"
  if [ -z "$rows" ]; then
    printf 'capability-matrix: 注册表解析为空（%s）→ FAIL\n' "$registry"
    return 1
  fi
  local seen=""
  while IFS=$'\t' read -r id sl tl ho st at; do
    [ -z "$id" ] && continue
    checked=$((checked + 1))
    # id 唯一
    if printf '%s\n' "$seen" | grep -qxF "$id"; then fail "id 重复：${id}"; fi
    seen="${seen}${id}
"
    # selftest 非空（无自检的能力不能被 /verify 验证）
    if [ -z "$st" ]; then fail "${id}：selftest 为空（/verify 无法验证）"; fi
    if [ "$ho" = "true" ]; then
      # AC-4：human_only 必须无工具面（防模型自提权限）
      if [ "$tl" != "NONE" ]; then
        fail "${id}：human_only=true 却声明工具面 ${tl}（模型可自提权限）→ AC-4"
      fi
      if [ "$sl" = "NONE" ]; then
        fail "${id}：human_only=true 却无显式面（人无处可调）"
      elif ! slash_exists "$sl"; then
        fail "${id}：显式面 ${sl} 未在 slash.rs 解析表中（声明≠实现）"
      fi
    else
      # I1 双面齐备（#208：auto_triggered 型豁免工具面——slash 验证面 + JournalTail 证据面）
      if [ "$sl" = "NONE" ]; then fail "${id}：缺显式面（I1）"; fi
      if [ "$tl" = "NONE" ] && [ "$at" != "true" ]; then fail "${id}：缺工具面（I1）"; fi
      if [ "$sl" != "NONE" ] && ! slash_exists "$sl"; then
        fail "${id}：显式面 ${sl} 未在 slash.rs 解析表中（声明≠实现）→ AC-2"
      fi
      if [ "$tl" != "NONE" ] && ! tool_exists "$tl"; then
        fail "${id}：工具面 ${tl} 未在工具表/agent 常量中找到（声明≠实现）→ AC-3"
      fi
    fi
  done <<< "$rows"

  # 反向：slash.rs 的 /policy /advisor 类若登记为能力则必须已被注册表覆盖。
  # 这里只断言「已登记能力的 verb 存在」；未登记命令的归类由文档 AC-8 承担。
  if [ "$violations" -eq 0 ]; then
    printf 'capability-matrix: checked=%s violations=0 → PASS\n' "$checked"
    return 0
  fi
  printf 'capability-matrix: checked=%s violations=%s → FAIL\n' "$checked" "$violations"
  return 1
}

self_negative() {
  local tmp
  tmp="$(mktemp -t capmatrix)"
  trap 'rm -f "${tmp}"' RETURN
  # 注入一条「human_only=false 但只有显式面」的能力（模拟 AC-3 违规）。
  awk '
    /pub static CAPABILITIES/ { injected=1 }
    injected && /^];/ && !done {
      print "    CapabilitySpec {";
      print "        id: \"selfneg_only_slash\",";
      print "        summary: \"neg\",";
      print "        when_to_use: &[],";
      print "        when_not_to_use: &[],";
      print "        cost: CostTier::Free,";
      print "        blast_radius: BlastRadius::Reversible,";
      print "        slash: Some(\"/policy\"),";
      print "        tool: None,";
      print "        evidence: EvidenceShape::ToolPair,";
      print "        selftest: \"TC_NEG\",";
      print "        human_only: false,";
      print "        auto_triggered: false,";
      print "    },";
      done=1
    }
    { print }
  ' "${REGISTRY}" > "${tmp}"
  if run_check "${tmp}" > /dev/null 2>&1; then
    printf 'capability-matrix: 负例自检失效（注入违规却 PASS）→ FAIL\n'
    return 1
  fi
  printf 'capability-matrix: 负例自检通过（注入违规被检出）\n'
  return 0
}

if [ "${1:-}" = "--self-negative" ]; then
  self_negative
  exit $?
fi

run_check "${REGISTRY}" || exit $?
# R3 反假守卫（ADR-201）：判定通过后补跑自检——此前 `--self-negative` 只写在注释里，
#   没有任何自动路径调它 ⇒ 判据可以退化成恒真而无人发觉。
#   `GATE_SELF_TEST=0` 可关（供快速迭代）；默认开（自检 0.2s）。
if [ "${GATE_SELF_TEST:-1}" = "1" ]; then
  self_negative || exit 1
fi
exit 0