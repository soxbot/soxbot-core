#!/usr/bin/env bash
# ============================================================================
# negative-tests.sh —— Issue #4 §5 的**负向用例** + 回归用例（可复跑）
#
#   TC-AC2-2  注入 core → shell-tui 违规依赖 → check-deps.sh 必须非零且指出违规边
#   TC-AC2-3（补充·正向）  注入**外部依赖**（serde）→ check-deps.sh 必须 exit=0（不误报）
#                          ▶ 回归用例：S6 验收发现「把外部依赖当内部依赖断言」的缺陷
#   TC-AC2-4（补充·防假阴）外部依赖必须**被看见**（解析到的依赖计数 +1）而**不参与**
#                          方向断言（内部边数不变）——防「静默忽略未知依赖」的假阴
#   TC-AC2-5（补充·fail-closed）`path` 依赖但不属 workspace 成员 → 判为「未分类」且非零
#   TC-AC2-6（补充·组合）  外部依赖 + 内部违规同时存在 → **只报内部违规**（外部不污染）
#   TC-AC3-2  注入「必通过桩」（未实现门禁的判据探测 + 执行体恒真）→ 汇总计数
#             必须变为 passed+1 / not_implemented-1（证明三态计数真实工作，
#             不是"恒非零哑巴"）
#   TC-AC3-3  人为令 cargo test 失败 → `gate.sh unit` 必须计为 failed（与
#             not_implemented 区分）
#
# 全部在**临时 git worktree** 中执行（不污染工作区）；结束断言原工作区
# `git status --porcelain` 为空。
#
# 前置：当前工作区必须已提交（干净）——worktree 从 HEAD 建立，未提交改动不会进入。
#
# 副作用：仅在 mktemp 临时目录 + 临时 worktree 内写入；退出时全部清理。
# bash 兼容性：只用 bash 3.2 可用特性。
# ============================================================================
set -u -o pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"

PASS=0
FAIL=0
FAILED_CASES=""

ok() {
  PASS=$((PASS + 1))
  printf '[PASS] %s\n' "$1"
}

ko() {
  FAIL=$((FAIL + 1))
  FAILED_CASES="${FAILED_CASES} $1"
  printf '[FAIL] %s\n' "$1"
}

assert_eq() { # $1=期望 $2=实际 $3=用例说明
  if [ "$1" = "$2" ]; then
    printf '        · %s = %s ✓\n' "$3" "$2"
  else
    ko "$CASE 断言失败：$3 期望 [$1] 实际 [$2]"
  fi
  return 0
}

assert_summary() { # $1=输出 $2=期望 passed $3=期望 failed $4=期望 not_implemented
  assert_eq "$2" "$(summary_count "$1" passed)" "passed"
  assert_eq "$3" "$(summary_count "$1" failed)" "failed"
  assert_eq "$4" "$(summary_count "$1" not_implemented)" "not_implemented"
}

summary_count() { # $1=输出 $2=计数名
  printf '%s\n' "$1" | grep '^GATE SUMMARY' | tail -n 1 | sed -n "s/.*$2=\([0-9][0-9]*\).*/\1/p"
}

deps_count() { # $1=check-deps.sh 输出 → 解析到的依赖总数（含外部依赖）
  printf '%s\n' "$1" | sed -n 's/.*dependencies=\([0-9][0-9]*\).*/\1/p' | tail -n 1
}

internal_edges_count() { # $1=check-deps.sh 输出 → 内部边数
  printf '%s\n' "$1" | sed -n 's/.*内部边=\([0-9][0-9]*\).*/\1/p' | tail -n 1
}

# ------------------------------------------------------------------ 前置检查
if [ -n "$(git -C "$ROOT_DIR" status --porcelain)" ]; then
  printf 'negative-tests: ERROR 工作区不干净 → 先提交（worktree 从 HEAD 建立，未提交改动不会进入）\n'
  git -C "$ROOT_DIR" status --porcelain
  exit 2
fi

TMP_BASE="$(mktemp -d "${TMPDIR:-/tmp}/soxbot-negatives.XXXXXX")" || exit 2
WT="${TMP_BASE}/wt"
NEG_TARGET="${TMP_BASE}/target"

cleanup() {
  git -C "$ROOT_DIR" worktree remove --force "$WT" >/dev/null 2>&1 || true
  git -C "$ROOT_DIR" worktree prune >/dev/null 2>&1 || true
  rm -rf "$TMP_BASE"
}
trap cleanup EXIT

if ! git -C "$ROOT_DIR" worktree add --detach "$WT" HEAD >/dev/null 2>&1; then
  printf 'negative-tests: ERROR 无法创建临时 git worktree（%s）\n' "$WT"
  exit 2
fi
printf 'negative-tests: 临时 worktree = %s（HEAD=%s）\n' "$WT" "$(git -C "$ROOT_DIR" rev-parse --short HEAD)"

reset_worktree() {
  git -C "$WT" checkout -- . >/dev/null 2>&1 || true
  git -C "$WT" clean -fd >/dev/null 2>&1 || true
}

# 把某个门禁的「判据探测」与「执行体」同时替换为恒真桩（TC-AC3-2 / 补充用例）
# 注意：awk 重定向会丢掉可执行位 → 必须显式补回，否则 gate.sh 退出码 126（假失败）
stub_gate() { # $1=gate.sh 路径 $2=probe|probe+run
  local file="$1" mode="$2"
  awk -v mode="$mode" '
    /^probe_conformance\(\) \{$/ {
      print "probe_conformance() { printf \"STUB-PROBE: 恒真桩（TC-AC3-2）\\n\"; return 0; }"
      skip = 1; next
    }
    mode == "probe+run" && /^run_conformance\(\) \{$/ {
      print "run_conformance() { printf \"STUB-RUN: 恒真桩（TC-AC3-2）\\n\"; return 0; }"
      skip = 1; next
    }
    skip == 1 && /^\}$/ { skip = 0; next }
    skip == 0 { print }
  ' "$file" >"${file}.stub" || return 1
  chmod +x "${file}.stub"
  mv "${file}.stub" "$file"
}

# ============================================================ TC-AC2-2（负向）
CASE="TC-AC2-2"
printf '\n===== %s：注入 core → shell-tui 违规依赖（临时 worktree）=====\n' "$CASE"
reset_worktree
printf '\nsoxbot-shell-tui = { path = "../shell-tui" }\n' >>"${WT}/crates/core/Cargo.toml"
if grep -q 'soxbot-shell-tui' "${WT}/crates/core/Cargo.toml"; then
  printf '        · 违规依赖已注入 crates/core/Cargo.toml ✓\n'
else
  ko "$CASE 注入失败（补丁未生效，后续断言不可信）"
fi
OUT_AC2="$(cd "$WT" && ./scripts/check-deps.sh 2>&1)"
RC_AC2=$?
printf '%s\n' "$OUT_AC2" | sed -e 's/^/        | /'
if [ "$RC_AC2" -ne 0 ]; then
  ok "$CASE check-deps.sh 返回非零（退出码 ${RC_AC2}）"
else
  ko "$CASE check-deps.sh 未检出违规（退出码 0）"
fi
if printf '%s\n' "$OUT_AC2" | grep -q 'VIOLATION: 白名单外内部依赖：soxbot-core → soxbot-shell-tui'; then
  ok "$CASE 违规边被明确指出（soxbot-core → soxbot-shell-tui）"
else
  ko "$CASE 未打印期望的违规边（soxbot-core → soxbot-shell-tui）"
fi
if printf '%s\n' "$OUT_AC2" | grep -q '白名单登记的 crate 不存在\|解析自校验失败'; then
  ko "$CASE 出现与违规边无关的噪声失败（说明检查逻辑不可信）"
else
  ok "$CASE 失败仅来自违规边（无噪声）"
fi
reset_worktree

# --------------------------- TC-AC2-3 / TC-AC2-4（正向回归：外部依赖不参与方向断言）
CASE="TC-AC2-3（补充·正向）"
printf '\n===== %s：外部依赖（serde）不得被当成内部依赖误报 =====\n' "$CASE"
reset_worktree
BASE_AC23="$(cd "$WT" && ./scripts/check-deps.sh 2>&1)"
RC_BASE_AC23=$?
BASE_DEPS="$(deps_count "$BASE_AC23")"
BASE_EDGES="$(internal_edges_count "$BASE_AC23")"
printf '        基线: exit=%s dependencies=%s 内部边=%s\n' "$RC_BASE_AC23" "$BASE_DEPS" "$BASE_EDGES"
if [ "$RC_BASE_AC23" -eq 0 ]; then
  ok "$CASE 基线（无外部依赖）exit=0"
else
  ko "$CASE 基线应 exit=0，实际 ${RC_BASE_AC23}"
fi
printf '\nserde = "1"\n' >>"${WT}/crates/host/Cargo.toml"
if grep -q '^serde' "${WT}/crates/host/Cargo.toml"; then
  printf '        · 外部依赖 serde 已注入 crates/host/Cargo.toml ✓\n'
else
  ko "$CASE 注入失败（补丁未生效，后续断言不可信）"
fi
OUT_AC23="$(cd "$WT" && ./scripts/check-deps.sh 2>&1)"
RC_AC23=$?
printf '%s\n' "$OUT_AC23" | sed -e 's/^/        | /'
if [ "$RC_AC23" -eq 0 ]; then
  ok "$CASE 注入外部依赖后 exit=0（不误报）"
else
  ko "$CASE 注入外部依赖后 exit=${RC_AC23}（误报回归：外部依赖被当成内部依赖断言）"
fi
if printf '%s\n' "$OUT_AC23" | grep -q '^VIOLATION'; then
  ko "$CASE 输出中出现 VIOLATION（外部依赖被误判为违规）"
else
  ok "$CASE 无任何 VIOLATION（外部依赖不参与方向断言）"
fi
if printf '%s\n' "$OUT_AC23" | grep -q '非内部依赖（外部 crate：registry / git；不参与方向断言）：' &&
  printf '%s\n' "$OUT_AC23" | grep -q 'soxbot-host.*serde'; then
  ok "$CASE 外部依赖被显式列出（看得见、不误报）"
else
  ko "$CASE 未列出外部依赖（存在被静默忽略的风险）"
fi
if printf '%s\n' "$OUT_AC23" | grep -q 'registry+'; then
  ok "$CASE 打印外部依赖来源（source），分类依据可复核"
else
  ko "$CASE 未打印外部依赖来源（source）"
fi

CASE="TC-AC2-4（补充·防假阴）"
printf '\n===== %s：外部依赖必须"被看见"（依赖计数 +1）而非被静默忽略 =====\n' "$CASE"
NEW_DEPS="$(deps_count "$OUT_AC23")"
NEW_EDGES="$(internal_edges_count "$OUT_AC23")"
assert_eq "$((BASE_DEPS + 1))" "$NEW_DEPS" "dependencies（解析到的依赖总数 +1）"
assert_eq "$BASE_EDGES" "$NEW_EDGES" "内部边（不变：外部依赖不参与断言）"
if printf '%s\n' "$OUT_AC23" | grep -q '^check-deps: 解析自校验 OK'; then
  ok "$CASE 解析自校验通过（原始依赖计数 == 解析依赖计数，含外部依赖）"
else
  ko "$CASE 解析自校验未通过"
fi
reset_worktree

# --------------------------------- TC-AC2-5（fail-closed：未分类依赖）
CASE="TC-AC2-5（补充·fail-closed）"
printf '\n===== %s：path 依赖但不属 workspace 成员 → 未分类，必须非零 =====\n' "$CASE"
reset_worktree
mkdir -p "${TMP_BASE}/outside/ext/src"
cat >"${TMP_BASE}/outside/ext/Cargo.toml" <<'EOF'
[package]
name = "ext"
version = "0.0.1"
edition = "2024"
EOF
printf 'pub fn f() {}\n' >"${TMP_BASE}/outside/ext/src/lib.rs"
printf '\next = { path = "../../../outside/ext" }\n' >>"${WT}/crates/host/Cargo.toml"
OUT_AC25="$(cd "$WT" && ./scripts/check-deps.sh 2>&1)"
RC_AC25=$?
printf '%s\n' "$OUT_AC25" | sed -e 's/^/        | /'
if [ "$RC_AC25" -ne 0 ]; then
  ok "$CASE exit=${RC_AC25}（非零）"
else
  ko "$CASE 未分类依赖被放过（exit=0）"
fi
if printf '%s\n' "$OUT_AC25" | grep -q 'VIOLATION: 未分类依赖'; then
  ok "$CASE 归类为「未分类依赖」并 fail-closed 上报"
else
  ko "$CASE 未按「未分类依赖」上报"
fi
if printf '%s\n' "$OUT_AC25" | grep -q 'VIOLATION: 白名单外内部依赖'; then
  ko "$CASE 未分类依赖被错误归入「白名单外内部依赖」（分类仍不正确）"
else
  ok "$CASE 未分类依赖未被错误归入内部依赖违规"
fi
reset_worktree

# --------------------------- TC-AC2-6（组合：内部拦截 + 外部不误报）
CASE="TC-AC2-6（补充·组合）"
printf '\n===== %s：serde（外部）+ core → shell-tui（内部）→ 只报内部违规 =====\n' "$CASE"
reset_worktree
printf '\nserde = "1"\n' >>"${WT}/crates/host/Cargo.toml"
printf '\nsoxbot-shell-tui = { path = "../shell-tui" }\n' >>"${WT}/crates/core/Cargo.toml"
OUT_AC26="$(cd "$WT" && ./scripts/check-deps.sh 2>&1)"
RC_AC26=$?
VIOL_LINES="$(printf '%s\n' "$OUT_AC26" | grep -c '^VIOLATION' || true)"
printf '%s\n' "$OUT_AC26" | grep -E '^VIOLATION|解析自校验' | sed -e 's/^/        | /'
if [ "$RC_AC26" -ne 0 ]; then
  ok "$CASE 内部违规被拦截（exit=${RC_AC26}，未放宽）"
else
  ko "$CASE 内部违规未被拦截"
fi
assert_eq "1" "$VIOL_LINES" "VIOLATION 条数（仅内部违规）"
if printf '%s\n' "$OUT_AC26" | grep -q 'VIOLATION: 白名单外内部依赖：soxbot-core → soxbot-shell-tui'; then
  ok "$CASE 指出内部违规边（soxbot-core → soxbot-shell-tui）"
else
  ko "$CASE 未指出内部违规边"
fi
if printf '%s\n' "$OUT_AC26" | grep '^VIOLATION' | grep -q 'serde'; then
  ko "$CASE serde 被误报为违规"
else
  ok "$CASE serde 未被误报（外部依赖不参与断言）"
fi
reset_worktree

# ============================================================ TC-AC3-2（负向）
CASE="TC-AC3-2"
printf '\n===== %s：注入「必通过桩」→ 汇总三态计数真实变化（临时 worktree）=====\n' "$CASE"
reset_worktree
BEFORE_ALL="$(cd "$WT" && CARGO_TARGET_DIR="$NEG_TARGET" ./scripts/gate.sh all 2>&1)"
RC_BEFORE=$?
BEFORE_SUMMARY="$(printf '%s\n' "$BEFORE_ALL" | grep '^GATE SUMMARY' | tail -n 1)"
printf '        打桩前: %s（gate.sh all 退出码 %s）\n' "$BEFORE_SUMMARY" "$RC_BEFORE"
if [ "$RC_BEFORE" -ne 0 ]; then
  ok "$CASE 打桩前 all 非零（T0a 存在 4 类未实现门禁）"
else
  ko "$CASE 打桩前 all 竟为零（未实现门禁未被判为 not_implemented）"
fi

stub_gate "${WT}/scripts/gate.sh" "probe+run"
if grep -q 'STUB-PROBE' "${WT}/scripts/gate.sh" && grep -q 'STUB-RUN' "${WT}/scripts/gate.sh"; then
  printf '        · 恒真桩已注入（probe + run）✓\n'
else
  ko "$CASE 桩注入失败（补丁未生效，后续断言不可信）"
fi
AFTER_ALL="$(cd "$WT" && CARGO_TARGET_DIR="$NEG_TARGET" ./scripts/gate.sh all 2>&1)"
RC_AFTER=$?
AFTER_SUMMARY="$(printf '%s\n' "$AFTER_ALL" | grep '^GATE SUMMARY' | tail -n 1)"
printf '        打桩后: %s（gate.sh all 退出码 %s）\n' "$AFTER_SUMMARY" "$RC_AFTER"
printf '%s\n' "$AFTER_ALL" | grep -E 'STUB-PROBE|STUB-RUN|\[PASS\] conformance' | sed -e 's/^/        | /'
assert_eq "$(($(summary_count "$BEFORE_ALL" passed) + 1))" "$(summary_count "$AFTER_ALL" passed)" "passed（+1）"
assert_eq "$(($(summary_count "$BEFORE_ALL" not_implemented) - 1))" "$(summary_count "$AFTER_ALL" not_implemented)" "not_implemented（-1）"
assert_eq "$(summary_count "$BEFORE_ALL" failed)" "$(summary_count "$AFTER_ALL" failed)" "failed（不变）"
reset_worktree

# ---------------------------------------- TC-AC3-2 补充：仅探针恒真 → failed
CASE="TC-AC3-2-S1（补充）"
printf '\n===== %s：仅探针恒真、执行体真实 → 必须计为 failed（与 not_implemented 区分）=====\n' "$CASE"
reset_worktree
BEFORE_ONE="$(cd "$WT" && ./scripts/gate.sh conformance 2>&1)"
stub_gate "${WT}/scripts/gate.sh" "probe"
AFTER_ONE="$(cd "$WT" && ./scripts/gate.sh conformance 2>&1)"
printf '        打桩前: %s\n' "$(printf '%s\n' "$BEFORE_ONE" | grep '^GATE SUMMARY' | tail -n 1)"
printf '        打桩后: %s\n' "$(printf '%s\n' "$AFTER_ONE" | grep '^GATE SUMMARY' | tail -n 1)"
assert_summary "$BEFORE_ONE" 0 0 1
assert_summary "$AFTER_ONE" 0 1 0
reset_worktree

# ============================================================ TC-AC3-3（负向）
CASE="TC-AC3-3"
printf '\n===== %s：人为令 cargo test 失败 → gate.sh unit 必须计为 failed =====\n' "$CASE"
reset_worktree
cat >>"${WT}/crates/host/src/lib.rs" <<'EOF'

#[cfg(test)]
mod injected_failure {
    #[test]
    fn injected() {
        panic!("TC-AC3-3 注入的失败用例");
    }
}
EOF
if grep -q 'injected_failure' "${WT}/crates/host/src/lib.rs"; then
  printf '        · 失败用例已注入 crates/host/src/lib.rs ✓\n'
else
  ko "$CASE 注入失败（补丁未生效，后续断言不可信）"
fi
OUT_AC3="$(cd "$WT" && CARGO_TARGET_DIR="$NEG_TARGET" ./scripts/gate.sh unit 2>&1)"
RC_AC3=$?
printf '        输出尾行: %s\n' "$(printf '%s\n' "$OUT_AC3" | grep -E '^GATE SUMMARY|^\[FAIL\]|^\[PASS\]' | tr '\n' ' ')"
if [ "$RC_AC3" -ne 0 ]; then
  ok "$CASE gate.sh unit 返回非零（退出码 ${RC_AC3}）"
else
  ko "$CASE gate.sh unit 竟返回 0（失败未被检出）"
fi
assert_summary "$OUT_AC3" 0 1 0
if printf '%s\n' "$OUT_AC3" | grep -q '^NOT IMPLEMENTED'; then
  ko "$CASE 失败被误判为 not_implemented（三态未区分）"
else
  ok "$CASE 失败未被误判为 not_implemented（三态可区分）"
fi
reset_worktree

# ---------------------------------------------- TC-AC4-2 补充：清单漂移必非零
CASE="TC-AC4-2-S1（补充）"
printf '\n===== %s：排除清单缺项/多项 → check-coverage-ignore.sh 必须非零并打印差异 =====\n' "$CASE"
reset_worktree
BASE_AC4_OUT="$(cd "$WT" && ./scripts/check-coverage-ignore.sh 2>&1)"
RC_AC4_BASE=$?
printf '%s\n' "$BASE_AC4_OUT" | sed -e 's/^/        | /'
if [ "$RC_AC4_BASE" -eq 0 ]; then
  ok "$CASE 未篡改时返回 0"
else
  ko "$CASE 未篡改时已非零（基线不可信）"
fi
# 「多项」：多加一行正则
printf '/extra-ignore-regex/\n' >>"${WT}/scripts/coverage-ignore.txt"
EXTRA_OUT="$(cd "$WT" && ./scripts/check-coverage-ignore.sh 2>&1)"
RC_AC4_EXTRA=$?
if [ "$RC_AC4_EXTRA" -ne 0 ] && printf '%s\n' "$EXTRA_OUT" | grep -q '^+'; then
  ok "$CASE 多项 → 非零（退出码 ${RC_AC4_EXTRA}）并打印 + 差异行"
else
  ko "$CASE 多项未被检出（退出码 ${RC_AC4_EXTRA}）"
fi
# 「缺项」：删掉一行已登记正则
reset_worktree
grep -v -F '/OUT_DIR/' "${WT}/scripts/coverage-ignore.txt" >"${WT}/scripts/coverage-ignore.txt.tmp" &&
  mv "${WT}/scripts/coverage-ignore.txt.tmp" "${WT}/scripts/coverage-ignore.txt"
MISS_OUT="$(cd "$WT" && ./scripts/check-coverage-ignore.sh 2>&1)"
RC_AC4_MISS=$?
if [ "$RC_AC4_MISS" -ne 0 ] && printf '%s\n' "$MISS_OUT" | grep -q '^-'; then
  ok "$CASE 缺项 → 非零（退出码 ${RC_AC4_MISS}）并打印 - 差异行"
else
  ko "$CASE 缺项未被检出（退出码 ${RC_AC4_MISS}）"
fi
reset_worktree

# --------------------------------------------------- 结束断言：原工作区未被污染
CASE="工作区清洁"
printf '\n===== %s：原工作区 git status --porcelain 必须为空 =====\n' "$CASE"
if [ -z "$(git -C "$ROOT_DIR" status --porcelain)" ]; then
  ok "$CASE 原工作区未被污染（git status --porcelain 为空）"
else
  ko "$CASE 原工作区被污染"
  git -C "$ROOT_DIR" status --porcelain | sed -e 's/^/        | /'
fi

# ============================================================================
# Issue #8 —— 标准同步 / 漂移检查：负向与回归用例（全部在临时 PI_AGENT_DIR 内）
# ============================================================================
printf '\n── Issue #8: 标准同步与漂移检查 ──\n'
STD_TMP="$(mktemp -d)" || {
  printf 'ERROR: mktemp 失败\n' >&2
  exit 1
}
STD_AGENT="${STD_TMP}/agent"
mkdir -p "$STD_AGENT"
SYNC="${ROOT_DIR}/scripts/sync-standard.sh"
DRIFT="${ROOT_DIR}/scripts/check-standard-drift.sh"

# TC-8-1 正向：同步到空全局目录，随后零漂移
if PI_AGENT_DIR="$STD_AGENT" "$SYNC" >"$STD_TMP/s1.log" 2>&1 &&
  PI_AGENT_DIR="$STD_AGENT" "$DRIFT" >"$STD_TMP/d1.log" 2>&1; then
  ok "TC-8-1 同步 + 零漂移（正向，防哑巴门禁）"
else
  ko "TC-8-1 同步 + 零漂移（见 $STD_TMP/s1.log）"
fi

# TC-8-2 篡改全局副本 → 必须非零且指名文件
printf '\n> tampered-by-negative-test\n' >>"$STD_AGENT/docs/agents/workflow.md"
if PI_AGENT_DIR="$STD_AGENT" "$DRIFT" >"$STD_TMP/d2.log" 2>&1; then
  ko "TC-8-2 篡改必须被检出"
elif grep -q 'DRIFT: docs/agents/workflow.md' "$STD_TMP/d2.log"; then
  ok "TC-8-2 篡改必须被检出（且指名文件）"
else
  ko "TC-8-2 篡改被检出但未指名文件"
fi

# TC-8-3 缺真源 → 非零
printf 'docs/agents/__not_exist__.md\tdocs/agents/x.md\n' >"$STD_TMP/map-missing.txt"
if STANDARD_MAP="$STD_TMP/map-missing.txt" PI_AGENT_DIR="$STD_AGENT" "$DRIFT" >"$STD_TMP/d3.log" 2>&1; then
  ko "TC-8-3 缺真源必须非零"
elif grep -q '真源缺失' "$STD_TMP/d3.log"; then
  ok "TC-8-3 缺真源必须非零"
else
  ko "TC-8-3 缺真源非零但无「真源缺失」提示"
fi

# TC-8-4 空映射（仅注释）→ 非零（fail-closed，防空转假绿）
printf '# only comments\n' >"$STD_TMP/map-empty.txt"
if STANDARD_MAP="$STD_TMP/map-empty.txt" PI_AGENT_DIR="$STD_AGENT" "$DRIFT" >"$STD_TMP/d4.log" 2>&1; then
  ko "TC-8-4 空映射必须非零"
elif grep -q '无有效条目' "$STD_TMP/d4.log"; then
  ok "TC-8-4 空映射必须非零（fail-closed）"
else
  ko "TC-8-4 空映射非零但无「无有效条目」提示"
fi

# TC-8-5 --dry-run 不得写盘
STD2="$(mktemp -d)/agent" || {
  printf 'ERROR: mktemp 失败\n' >&2
  exit 1
}
mkdir -p "$STD2"
PI_AGENT_DIR="$STD2" "$SYNC" --dry-run >"$STD_TMP/s5.log" 2>&1 || true
if [ -z "$(find "$STD2" -type f 2>/dev/null | head -n 1)" ]; then
  ok "TC-8-5 --dry-run 不写盘"
else
  ko "TC-8-5 --dry-run 写了盘"
fi

# TC-8-6 幂等：第二次同步应报「无变更」且文件不变
PI_AGENT_DIR="$STD_AGENT" "$SYNC" >/dev/null 2>&1
H1="$(find "$STD_AGENT" -type f -not -name '.standard-version' -print0 | sort -z | xargs -0 shasum | shasum | awk '{print $1}')"
PI_AGENT_DIR="$STD_AGENT" "$SYNC" >"$STD_TMP/s6.log" 2>&1
H2="$(find "$STD_AGENT" -type f -not -name '.standard-version' -print0 | sort -z | xargs -0 shasum | shasum | awk '{print $1}')"
if grep -q '无变更' "$STD_TMP/s6.log" && [ "$H1" = "$H2" ]; then
  ok "TC-8-6 幂等（第二次无变更且内容不变）"
else
  ko "TC-8-6 幂等失败"
fi

# TC-8-7 ★ 未提交/未跟踪的真源必须拒绝同步（F3：提交级溯源）
#   m3（S7）：改在**临时 worktree** 内造未跟踪文件，不污染真实工作区
WT1="$STD_TMP/wt1"
if git -C "$ROOT_DIR" worktree add --detach "$WT1" HEAD >/dev/null 2>&1; then
  printf 'x\n' >"$WT1/docs/agents/.tmp-untracked-negtest.md"
  printf 'docs/agents/.tmp-untracked-negtest.md\tdocs/agents/.tmp-x.md\n' >"$STD_TMP/map-untracked.txt"
  if STANDARD_MAP="$STD_TMP/map-untracked.txt" PI_AGENT_DIR="$STD_AGENT" "$WT1/scripts/sync-standard.sh" >"$STD_TMP/s7.log" 2>&1; then
    ko "TC-8-7 未跟踪真源必须拒绝同步（无提交级溯源）"
  elif grep -q '不在 HEAD' "$STD_TMP/s7.log"; then
    ok "TC-8-7 未跟踪真源必须拒绝同步（fail-closed，且不污染真实工作区）"
  else
    ko "TC-8-7 被拒绝但原因不是「不在 HEAD」"
  fi
  git -C "$ROOT_DIR" worktree remove --force "$WT1" >/dev/null 2>&1 || true
else
  ko "TC-8-7 无法建立临时 worktree"
fi

# TC-8-8 全局目录不存在 → 非零
if PI_AGENT_DIR="${STD_TMP}/__no_such_dir__" "$DRIFT" >"$STD_TMP/d8.log" 2>&1; then
  ko "TC-8-8 全局目录不存在必须非零"
else
  ok "TC-8-8 全局目录不存在必须非零"
fi

# TC-8-9 gate 口径一致：STANDARD_MAP 被 probe_standard 识别（空映射 → NOT IMPLEMENTED）
if STANDARD_MAP="$STD_TMP/map-empty.txt" PI_AGENT_DIR="$STD_AGENT" "$ROOT_DIR/scripts/gate.sh" standard >"$STD_TMP/g9.log" 2>&1; then
  ko "TC-8-9 空映射时 gate.sh standard 必须非零"
elif grep -q 'NOT IMPLEMENTED' "$STD_TMP/g9.log"; then
  ok "TC-8-9 空映射 → gate 判为 NOT IMPLEMENTED（三态与 STANDARD_MAP 口径一致）"
else
  ko "TC-8-9 gate 非零但未判为 NOT IMPLEMENTED"
fi

# TC-8-10 备份真实产生且可恢复
BACKUP_DIR="$(find "$STD_AGENT" -maxdepth 1 -type d -name '.standard-backup-*' 2>/dev/null | sort | tail -n 1)"
if [ -n "$BACKUP_DIR" ] && [ -n "$(find "$BACKUP_DIR" -type f 2>/dev/null | head -n 1)" ]; then
  ok "TC-8-10 同步前自动备份已产生且非空"
else
  ko "TC-8-10 未产生备份目录或备份为空"
fi

# ── S7 findings 负向用例（B1 路径穿越 / M1 末行无换行 / M2 原子性 /
#    m1 备份唯一 / m2 符号链接真源）─────────────────────────────────────────
STD3="$STD_TMP/agent3"
mkdir -p "$STD3"
STD5="$STD_TMP/agent5"
mkdir -p "$STD5"
ESC_ROOT="$STD_TMP/escape-root"
STD6="$ESC_ROOT/agent"
mkdir -p "$STD6"

evil_case() { # $1=名称 $2=映射文件
  if STANDARD_MAP="$2" PI_AGENT_DIR="$STD6" "$SYNC" >"$STD_TMP/evil.log" 2>&1; then
    ko "$1 必须被拒绝"
  elif grep -q 'ERROR' "$STD_TMP/evil.log"; then
    ok "$1 必须被拒绝"
  else
    ko "$1 非零但无 ERROR 说明"
  fi
}
printf 'docs/agents/roles.md\t../ESCAPE.txt\n' >"$STD_TMP/map-e11.txt"
evil_case "TC-8-11 dst=../ 穿越" "$STD_TMP/map-e11.txt"
printf 'docs/agents/roles.md\t../../DEEP.txt\n' >"$STD_TMP/map-e12.txt"
evil_case "TC-8-12 dst=../../ 深穿越" "$STD_TMP/map-e12.txt"
printf 'docs/agents/roles.md\tdocs/agents/x.md\textra\n' >"$STD_TMP/map-e13.txt"
evil_case "TC-8-13 dst 含第三列 TAB" "$STD_TMP/map-e13.txt"
printf '/etc/hosts\tdocs/agents/x.md\n' >"$STD_TMP/map-e14.txt"
evil_case "TC-8-14 src 绝对路径" "$STD_TMP/map-e14.txt"
if [ -e "$ESC_ROOT/ESCAPE.txt" ] || [ -e "$STD_TMP/DEEP.txt" ]; then
  ko "TC-8-11/12 逃逸文件被创建"
else
  ok "TC-8-11/12 未在全局目录外创建任何文件"
fi
# drift 侧同样不得越界读
if STANDARD_MAP="$STD_TMP/map-e11.txt" PI_AGENT_DIR="$STD6" "$DRIFT" >"$STD_TMP/d11.log" 2>&1; then
  ko "TC-8-11b drift 侧必须拒绝越界 dst"
elif grep -q 'ERROR' "$STD_TMP/d11.log"; then
  ok "TC-8-11b drift 侧拒绝越界 dst（不越界读）"
else
  ko "TC-8-11b drift 非零但无 ERROR 说明"
fi

# TC-8-15 ★ M1：映射末行无换行也必须被检查到
{
  printf 'docs/agents/workflow.md\tdocs/agents/workflow.md\n'
  printf 'docs/agents/roles.md\tdocs/agents/roles.md'
} >"$STD_TMP/map-nonl.txt"
STANDARD_MAP="$STD_TMP/map-nonl.txt" PI_AGENT_DIR="$STD3" "$SYNC" >/dev/null 2>&1
printf '\n> tamper-last-line\n' >>"$STD3/docs/agents/roles.md"
if STANDARD_MAP="$STD_TMP/map-nonl.txt" PI_AGENT_DIR="$STD3" "$DRIFT" >"$STD_TMP/d15.log" 2>&1; then
  ko "TC-8-15 末行无换行被静默跳过（M1 未修）"
elif grep -q 'DRIFT: docs/agents/roles.md' "$STD_TMP/d15.log"; then
  ok "TC-8-15 末行无换行仍被检查到（M1 已修）"
else
  ko "TC-8-15 非零但未指名末行文件"
fi
STANDARD_MAP="$STD_TMP/map-nonl.txt" PI_AGENT_DIR="$STD3" "$SYNC" >/dev/null 2>&1
if STANDARD_MAP="$STD_TMP/map-nonl.txt" PI_AGENT_DIR="$STD3" "$DRIFT" 2>&1 | grep -q 'OK（2 个文件'; then
  ok "TC-8-15b 覆盖数含末行条目（2/2）"
else
  ko "TC-8-15b 覆盖数未含末行条目"
fi

# TC-8-16 ★ M2：拒绝同步必须原子（校验先于写盘）
STD4="$STD_TMP/agent4"
mkdir -p "$STD4/docs/agents"
printf 'ORIGINAL\n' >"$STD4/docs/agents/workflow.md"
{
  printf 'docs/agents/roles.md\tdocs/agents/roles.md\n'
  printf 'docs/agents/workflow.md\t../escape.md\n'
} >"$STD_TMP/map-atomic.txt"
rc16=0
STANDARD_MAP="$STD_TMP/map-atomic.txt" PI_AGENT_DIR="$STD4" "$SYNC" >"$STD_TMP/s16.log" 2>&1 || rc16=$?
if [ "$rc16" -ne 0 ] && [ "$(cat "$STD4/docs/agents/workflow.md")" = "ORIGINAL" ]; then
  ok "TC-8-16 拒绝同步是原子的（校验先于写盘）"
else
  ko "TC-8-16 非原子：拒绝前已改写文件（rc=${rc16}）"
fi

# TC-8-17 ★ m2：已提交的符号链接真源必须被拒绝（清单哈希会失真）
WT2="$STD_TMP/wt2"
if git -C "$ROOT_DIR" worktree add --detach "$WT2" HEAD >/dev/null 2>&1; then
  ln -s roles.md "$WT2/docs/agents/rollink.md"
  git -C "$WT2" add docs/agents/rollink.md
  git -C "$WT2" -c user.name=liangbo-odn -c user.email=liangbo@onedotnet.com commit -q -m "tmp symlink for negative test"
  printf 'docs/agents/rollink.md\tdocs/agents/rollink.md\n' >"$STD_TMP/map-link.txt"
  if STANDARD_MAP="$STD_TMP/map-link.txt" PI_AGENT_DIR="$STD3" "$WT2/scripts/sync-standard.sh" >"$STD_TMP/s17.log" 2>&1; then
    ko "TC-8-17 已提交符号链接真源必须被拒绝"
  elif grep -q '符号链接' "$STD_TMP/s17.log"; then
    ok "TC-8-17 已提交符号链接真源必须被拒绝"
  else
    ko "TC-8-17 被拒但原因不是符号链接"
  fi
  git -C "$ROOT_DIR" worktree remove --force "$WT2" >/dev/null 2>&1 || true
else
  ko "TC-8-17 无法建立临时 worktree"
fi

# TC-8-18 ★ m1：同秒多次覆盖性同步必须产生独立备份
STANDARD_MAP="$STD_TMP/map-nonl.txt" PI_AGENT_DIR="$STD5" "$SYNC" >/dev/null 2>&1
printf '\n> v2\n' >>"$STD5/docs/agents/workflow.md"
STANDARD_MAP="$STD_TMP/map-nonl.txt" PI_AGENT_DIR="$STD5" "$SYNC" >/dev/null 2>&1
printf '\n> v3\n' >>"$STD5/docs/agents/workflow.md"
STANDARD_MAP="$STD_TMP/map-nonl.txt" PI_AGENT_DIR="$STD5" "$SYNC" >/dev/null 2>&1
n18="$(find "$STD5" -maxdepth 1 -type d -name '.standard-backup-*' | wc -l | tr -d ' ')"
if [ "$n18" -ge 2 ]; then
  ok "TC-8-18 同秒多次同步产生独立备份（n=${n18}）"
else
  ko "TC-8-18 备份目录被复用（n=${n18}）"
fi

rm -rf "$STD_TMP" "$(dirname "$STD2")" 2>/dev/null || true

# ============================================================================
# Issue #14 —— 标准机制补全：A1–A6 / B1–B7 / C1 的行为用例（临时 PI_AGENT_DIR）
# ============================================================================
printf '\n── Issue #14: 标准机制补全 ──\n'
T14="$(mktemp -d)" || {
  printf 'ERROR: mktemp 失败\n' >&2
  exit 1
}
AG14="$T14/agent"
mkdir -p "$AG14"
SYNC14="$ROOT_DIR/scripts/sync-standard.sh"
PI_AGENT_DIR="$AG14" "$SYNC14" >"$T14/install.log" 2>&1
rc14=$?

# TC-14-1 manifest 基线（相对路径 + sha256 + repo_head）
n1=$(awk -F'\t' '$1=="file"{c++} END{print c+0}' "$AG14/.standard-version" 2>/dev/null)
h1=$(grep -c '^repo_head=' "$AG14/.standard-version" 2>/dev/null)
if [ "$rc14" -eq 0 ] && [ "${n1:-0}" -ge 13 ] && [ "${h1:-0}" -eq 1 ]; then
  ok "TC-14-1 manifest 基线（$n1 个文件 + repo_head）"
else
  ko "TC-14-1 manifest 基线（rc=$rc14 n=${n1:-?} h=${h1:-?}）"
fi

# TC-14-4 版本唯一来源 = 源仓 HEAD
want14=$(git -C "$ROOT_DIR" rev-parse HEAD)
got14=$(sed -n 's/^repo_head=//p' "$AG14/.standard-version" 2>/dev/null)
if [ "$want14" = "$got14" ]; then ok "TC-14-4 版本来源 = 源仓 HEAD"; else ko "TC-14-4 版本来源（want=$want14 got=${got14}）"; fi

# TC-14-5 哈希可复算（对提交对象取哈希）
dst14=$(awk -F'\t' '$1=="file"{print $2; exit}' "$AG14/.standard-version" 2>/dev/null)
src14=$(awk -F'\t' -v d="$dst14" '$2==d{print $1; exit}' "$ROOT_DIR/scripts/standard-map.txt")
sha_doc=$(awk -F'\t' -v d="$dst14" '$1=="file"&&$2==d{print $3}' "$AG14/.standard-version" 2>/dev/null)
sha_calc=$(git -C "$ROOT_DIR" show "HEAD:$src14" 2>/dev/null | shasum -a 256 | awk '{print $1}')
if [ -n "$sha_doc" ] && [ "$sha_doc" = "$sha_calc" ]; then
  ok "TC-14-5 哈希可复算（${dst14}）"
else
  ko "TC-14-5 哈希不可复算（${dst14}）"
fi

# TC-14-7 四路径（含 docs/principles/red-lines.md）
if [ -f "$AG14/AGENTS.md" ] && [ -d "$AG14/docs/agents" ] && [ -f "$AG14/docs/principles/red-lines.md" ] && [ -d "$AG14/agents" ]; then
  ok "TC-14-7 四路径齐备（含 docs/principles/red-lines.md）"
else
  ko "TC-14-7 四路径不齐备"
fi

# TC-14-18 角色逐对一致（B2）
r18=0
for f in "$ROOT_DIR"/.pi/agents/*.md; do cmp -s "$f" "$AG14/agents/$(basename "$f")" || r18=1; done
if [ "$r18" -eq 0 ]; then ok "TC-14-18 .pi/agents 与 agents/ 逐对一致（B2）"; else ko "TC-14-18 角色逐对不一致"; fi

# TC-14-10 gate.sh standard（临时全局目录）
if PI_AGENT_DIR="$AG14" "$ROOT_DIR/scripts/gate.sh" standard >/dev/null 2>&1; then
  ok "TC-14-10 gate.sh standard（临时目录）通过（B4）"
else
  ko "TC-14-10 gate.sh standard 未通过"
fi

# TC-14-6 写入前自动备份（含被覆盖内容）
printf 'tamper-for-backup\n' >>"$AG14/docs/agents/workflow.md"
PI_AGENT_DIR="$AG14" "$SYNC14" >/dev/null 2>&1
bdir=$(find "$AG14" -maxdepth 1 -type d -name '.standard-backup-*' 2>/dev/null | sort | tail -n 1)
if [ -n "$bdir" ] && grep -q 'tamper-for-backup' "$bdir/docs/agents/workflow.md" 2>/dev/null; then
  ok "TC-14-6 写入前自动备份（含被覆盖内容）"
else
  ko "TC-14-6 备份未含被覆盖内容"
fi

# TC-14-2 --uninstall（只删自有文件 + 删 manifest）
PI_AGENT_DIR="$AG14" "$SYNC14" --uninstall >"$T14/uninstall.log" 2>&1
rcu=$?
left14=$(find "$AG14" -type f -not -path '*/.standard-backup-*' 2>/dev/null | wc -l | tr -d ' ')
if [ "$rcu" -eq 0 ] && [ "$left14" -eq 0 ] && [ ! -f "$AG14/.standard-version" ]; then
  ok "TC-14-2 --uninstall 只删自有文件并移除 manifest"
else
  ko "TC-14-2 --uninstall（rc=$rcu 残留=${left14}）"
fi

# TC-14-3 A3 外来同名文件 → fail-closed 拒绝且不覆盖
AG3="$T14/agent3"
mkdir -p "$AG3/docs/agents"
printf 'FOREIGN\n' >"$AG3/docs/agents/roles.md"
PI_AGENT_DIR="$AG3" "$SYNC14" >"$T14/a3.log" 2>&1
rc3=$?
if [ "$rc3" -ne 0 ] && [ "$(cat "$AG3/docs/agents/roles.md")" = FOREIGN ]; then
  ok "TC-14-3 外来同名文件 fail-closed 拒绝、不覆盖（A3）"
else
  ko "TC-14-3 A3 未拒绝（rc=${rc3}）"
fi

# TC-14-9 / 11 / 12 / 13 / 14（静态与去重断言）
if grep -q 'drift-check' "$ROOT_DIR/AGENTS.md" && grep -q 'drift-check' "$ROOT_DIR/docs/README.md"; then
  ok "TC-14-9 两处声明已机制化（含 drift-check，B3）"
else
  ko "TC-14-9 声明未机制化（B3）"
fi
n_sh14=$(find "$ROOT_DIR/scripts" -name '*.sh' | wc -l | tr -d ' ')
if grep -q 'ls scripts/\*.sh' "$ROOT_DIR/docs/tasks/issue-14.md"; then
  ok "TC-14-11 scripts 交付清单以实测核对（当前 $n_sh14 个 .sh，B5）"
else
  ko "TC-14-11 scripts 清单未登记（B5）"
fi
if grep -q '草稿目录' "$ROOT_DIR/docs/tasks/issue-14.md" && grep -qE '书面豁免|已删除|已迁移' "$ROOT_DIR/docs/tasks/issue-14.md"; then
  ok "TC-14-12 草稿目录处置已留痕（B6；**平台无关判定**，不依赖本机是否存在该目录）"
else
  ko "TC-14-12 草稿目录处置未留痕（B6）"
fi
if [ -f "$ROOT_DIR/scripts/standard-replacements.txt" ] && grep -q 'soxbot-core' "$ROOT_DIR/scripts/standard-replacements.txt"; then
  ok "TC-14-13 去项目化替换清单文件化（B7）"
else
  ko "TC-14-13 替换清单缺失（B7）"
fi
n_mech=$(find "$ROOT_DIR/scripts" \( -name '*install-global*' -o -name '*global-install*' \) 2>/dev/null | wc -l | tr -d ' ')
if [ "$n_mech" -eq 0 ]; then
  ok "TC-14-14 未并存第二套同步机制（C1）"
else
  ko "TC-14-14 存在第二套机制（C1，$n_mech 个）"
fi

# TC-14-F1（F-1）manifest 含越界条目 → fail-closed 且外部文件不被删
AGF1="$T14/agent-f1"
mkdir -p "$AGF1"
PI_AGENT_DIR="$AGF1" "$SYNC14" >/dev/null 2>&1
printf 'VICTIM\n' >"$T14/z9-victim.txt"
printf 'file\t../z9-victim.txt\tdeadbeef\n' >>"$AGF1/.standard-version"
PI_AGENT_DIR="$AGF1" "$SYNC14" >"$T14/f1.log" 2>&1
rcf1=$?
if [ "$rcf1" -ne 0 ] && [ -f "$T14/z9-victim.txt" ] && [ "$(cat "$T14/z9-victim.txt")" = VICTIM ]; then
  ok "TC-14-F1 越界 manifest 条目 → fail-closed 且外部文件未被删"
else
  ko "TC-14-F1 越界 manifest 未被拒绝或外部文件被删（rc=${rcf1}）"
fi

# TC-14-F2（F-2）AGENT_DIR 内符号链接子目录 → 拒绝写穿（外部无文件）
AGF2="$T14/agent-f2"
OUT2="$T14/outside-f2"
mkdir -p "$AGF2" "$OUT2"
ln -s "$OUT2" "$AGF2/docs"
PI_AGENT_DIR="$AGF2" "$SYNC14" >"$T14/f2.log" 2>&1
rcf2=$?
nout2=$(find "$OUT2" -mindepth 1 2>/dev/null | wc -l | tr -d ' ')
if [ "$rcf2" -ne 0 ] && [ "${nout2:-0}" -eq 0 ]; then
  ok "TC-14-F2 符号链接子目录 → 拒绝写穿（外部条目 0 个，含目录）"
else
  ko "TC-14-F2 未拒绝或已写穿（rc=$rcf2 外部条目=${nout2}）"
fi

# TC-14-F7（F-7）已装文件被换成指向外部的符号链接 → resync 必须拒绝且外部内容未变
AGF7="$T14/agent-f7"
OUT7="$T14/outside-f7"
mkdir -p "$AGF7" "$OUT7"
PI_AGENT_DIR="$AGF7" "$SYNC14" >/dev/null 2>&1
printf 'ORIGINAL-OUTSIDE\n' >"$OUT7/victim.md"
rm -f "$AGF7/docs/agents/workflow.md"
ln -s "$OUT7/victim.md" "$AGF7/docs/agents/workflow.md"
PI_AGENT_DIR="$AGF7" "$SYNC14" >"$T14/f7.log" 2>&1
rcf7=$?
if [ "$rcf7" -ne 0 ] && [ "$(cat "$OUT7/victim.md")" = ORIGINAL-OUTSIDE ]; then
  ok "TC-14-F7 目标为符号链接 → 拒绝覆盖且外部内容未变"
else
  ko "TC-14-F7 未拒绝或外部被覆盖（rc=${rcf7}）"
fi

# TC-14-F3（F-3）manifest 缺失 → 必须重建（不得早退而静默丢失所有权）
AGF3="$T14/agent-f3"
mkdir -p "$AGF3"
PI_AGENT_DIR="$AGF3" "$SYNC14" >/dev/null 2>&1
rm -f "$AGF3/.standard-version"
PI_AGENT_DIR="$AGF3" "$SYNC14" >"$T14/f3.log" 2>&1
n3=$(awk -F'\t' '$1=="file"{c++} END{print c+0}' "$AGF3/.standard-version" 2>/dev/null)
if [ -f "$AGF3/.standard-version" ] && [ "${n3:-0}" -ge 13 ]; then
  ok "TC-14-F3 manifest 缺失 → 已重建（$n3 条）"
else
  ko "TC-14-F3 manifest 未重建（n=${n3:-0}）"
fi

# TC-14-F8（S7 blocker）硬链接 dst → 拒绝覆盖且外部内容未变
AGF8="$T14/agent-f8"
OUT8="$T14/outside-f8"
mkdir -p "$AGF8" "$OUT8"
PI_AGENT_DIR="$AGF8" "$SYNC14" >/dev/null 2>&1
printf 'ORIGINAL-HARDLINK\n' >"$OUT8/victim.md"
rm -f "$AGF8/docs/agents/roles.md"
ln "$OUT8/victim.md" "$AGF8/docs/agents/roles.md"
PI_AGENT_DIR="$AGF8" "$SYNC14" >"$T14/f8.log" 2>&1
rcf8=$?
if [ "$rcf8" -ne 0 ] && [ "$(cat "$OUT8/victim.md")" = ORIGINAL-HARDLINK ]; then
  ok "TC-14-F8 硬链接目标 → 拒绝覆盖且外部内容未变"
else
  ko "TC-14-F8 未拒绝或外部被写穿（rc=${rcf8}）"
fi

# TC-14-F9（S7 finding 2）--allow-dirty 下工作树真源为符号链接 → 拒绝
AGF9="$T14/agent-f9"
WT9="$T14/wt9"
mkdir -p "$AGF9"
if git -C "$ROOT_DIR" worktree add --detach "$WT9" HEAD >/dev/null 2>&1; then
  ln -sf /etc/hosts "$WT9/docs/agents/roles.md"
  if PI_AGENT_DIR="$AGF9" "$WT9/scripts/sync-standard.sh" --allow-dirty >"$T14/f9.log" 2>&1; then
    ko "TC-14-F9 --allow-dirty 下符号链接真源未被拒"
  elif grep -q '符号链接' "$T14/f9.log"; then
    ok "TC-14-F9 --allow-dirty 下工作树符号链接真源 → 拒绝"
  else
    ko "TC-14-F9 被拒但原因不是符号链接"
  fi
  git -C "$ROOT_DIR" worktree remove --force "$WT9" >/dev/null 2>&1 || true
else
  ko "TC-14-F9 无法建立临时 worktree"
fi

# TC-14-F10（S7 finding 3）映射重复 dst → 拒绝（防 last-wins 掩盖映射错误）
AGF10="$T14/agent-f10"
mkdir -p "$AGF10"
printf 'docs/agents/roles.md\tdocs/agents/roles.md\ndocs/agents/roles.md\tdocs/agents/roles.md\n' >"$T14/map-dup.txt"
if STANDARD_MAP="$T14/map-dup.txt" PI_AGENT_DIR="$AGF10" "$SYNC14" >"$T14/f10.log" 2>&1; then
  ko "TC-14-F10 重复 dst 未被拒"
elif grep -q '重复 dst' "$T14/f10.log"; then
  ok "TC-14-F10 映射重复 dst → 拒绝"
else
  ko "TC-14-F10 被拒但原因不是重复 dst"
fi

# ============================================================================
# Issue #17 —— #14 S7 复审整改：F-1/F-2/F-3/F-4/F-5/F-8 的行为用例
# ============================================================================
printf '\n── Issue #17: 整改（nlink 平台无关 / list-orphans 只读 / 目录占位 / 唯一临时名）──\n'

# TC-17-7（防复发 lint）——脚本中 **$var 不得紧跟非 ASCII 字符**
#   该类已在本项目复发 3 次（bash 把多字节字节并入变量名 → unbound variable）。
#   机械判定：任何 `$var` 后直接跟非 ASCII 字节即缺陷（须写 ${var}）。
#   注意：BSD grep 无 -P，故用 LC_ALL=C + [^ -~]（按字节）判定。
badlint=""
for f in "$ROOT_DIR"/scripts/*.sh; do
  n=$(LC_ALL=C grep -nE '\$[A-Za-z_][A-Za-z0-9_]*[^ -~]' "$f" 2>/dev/null | wc -l | tr -d ' ')
  if [ "${n:-0}" -gt 0 ]; then badlint="$badlint $(basename "$f")(n=${n})"; fi
done
if [ -z "$badlint" ]; then
  ok "TC-17-7 lint：脚本中无「\$var 紧跟非 ASCII」写法（须写 \${var}）"
else
  ko "TC-17-7 lint 失败：${badlint}"
fi

# TC-17-1（AC-17-1）nlink() 必须返回**单个纯整数**（从脚本中提取真实函数求值）
T17="$(mktemp -d)" || {
  printf 'ERROR: mktemp 失败\n' >&2
  exit 1
}
printf 'x\n' >"$T17/a"
ln "$T17/a" "$T17/b"
nf="$(sed -n '/^nlink() {/,/^}/p' "$ROOT_DIR/scripts/sync-standard.sh")"
if [ -n "$nf" ]; then
  eval "$nf"
  v17="$(nlink "$T17/a")"
  lines17="$(printf '%s\n' "$v17" | wc -l | tr -d ' ')"
  if [ "$v17" = "2" ] && [ "$lines17" = "1" ]; then
    ok "TC-17-1 nlink() 返回单个纯整数（${v17}；F-1 平台无关修复）"
  else
    ko "TC-17-1 nlink() 非纯整数或多行（v=[$v17] 行数=${lines17}）→ Linux 上会 fail-open"
  fi
else
  ko "TC-17-1 未能从脚本提取 nlink()"
fi

# TC-17-2（AC-17-2）硬链接写穿负例：须非 0 且外部内容不变
AG17="$T17/agent"
OUT17="$T17/outside"
mkdir -p "$AG17" "$OUT17"
PI_AGENT_DIR="$AG17" "$SYNC14" >/dev/null 2>&1
printf 'ORIGINAL\n' >"$OUT17/victim.md"
rm -f "$AG17/docs/agents/roles.md"
ln "$OUT17/victim.md" "$AG17/docs/agents/roles.md"
PI_AGENT_DIR="$AG17" "$SYNC14" >/dev/null 2>&1
rc17=$?
if [ "$rc17" -ne 0 ] && [ "$(cat "$OUT17/victim.md")" = ORIGINAL ]; then
  ok "TC-17-2 硬链接写穿负例：非零且外部内容未变（AC-17-2）"
else
  ko "TC-17-2 硬链接守卫失效（rc=${rc17}）"
fi

# TC-17-3（AC-17-5）映射源内无 red-lines 死链
if [ "$(grep -c 'docs/agents/red-lines.md' "$ROOT_DIR/docs/agents/AGENTS.global.md")" -eq 0 ]; then
  ok "TC-17-3 AGENTS.global.md 无 red-lines 死链（AC-17-5）"
else
  ko "TC-17-3 仍存在死链 docs/agents/red-lines.md"
fi

# TC-17-4（AC-17-6）--list-orphans 必须只读
AG17b="$T17/listonly"
mkdir -p "$AG17b"
PI_AGENT_DIR="$AG17b" "$SYNC14" --list-orphans >/dev/null 2>&1
n17b="$(find "$AG17b" -type f 2>/dev/null | wc -l | tr -d ' ')"
if [ "$n17b" -eq 0 ]; then
  ok "TC-17-4 --list-orphans 只读（写盘 0 个文件；AC-17-6）"
else
  ko "TC-17-4 --list-orphans 写盘 $n17b 个文件（非只读）"
fi

# TC-17-5（AC-17-7）目录占位 dst → fail-closed 且无临时文件残留
AG17c="$T17/dirplace"
mkdir -p "$AG17c/docs/agents/roles.md"
PI_AGENT_DIR="$AG17c" "$SYNC14" >/dev/null 2>&1
rc17c=$?
res17c="$(find "$AG17c" \( -name '.stdtmp.*' -o -name '*.tmp.*' \) 2>/dev/null | wc -l | tr -d ' ')"
if [ "$rc17c" -ne 0 ] && [ "$res17c" -eq 0 ]; then
  ok "TC-17-5 目录占位 fail-closed 且无临时残留（AC-17-7）"
else
  ko "TC-17-5 目录占位未拒绝（rc=${rc17c}）或残留 $res17c 个临时文件"
fi

# TC-17-6（F-8）临时文件名唯一化：不得再用可预测的 $D.tmp.$$
if grep -q 'mktemp "$(dirname "$D")' "$ROOT_DIR/scripts/sync-standard.sh" && ! grep -q 'tmp="$D.tmp.$$"' "$ROOT_DIR/scripts/sync-standard.sh"; then
  ok "TC-17-6 临时文件名唯一化（mktemp；F-8）"
else
  ko "TC-17-6 临时文件名仍可预测（F-8）"
fi

rm -rf "$T17"

rm -rf "$T14"

printf '\nNEGATIVE TESTS SUMMARY  passed=%s failed=%s\n' "$PASS" "$FAIL"
printf '用例：TC-AC2-2 / TC-AC2-3（补充·正向）/ TC-AC2-4（补充·防假阴）/ TC-AC2-5（补充·fail-closed）/\n'
printf '      TC-AC2-6（补充·组合）/ TC-AC3-2 / TC-AC3-2-S1（补充）/ TC-AC3-3 /\n'
printf '      TC-AC4-2-S1（补充）/ 工作区清洁\n'
printf '      TC-8-1~18（Issue #8 标准同步与漂移检查；含 S7 findings 的 B1/M1/M2/m1/m2 专项）\n'
printf '      TC-14-1~14（A1–A6 / B1–B7 / C1）+ TC-14-F1~F3（S6）+ F8~F10（S7）\n'
printf '      TC-17-1~7（Issue #17 整改 + 防复发 lint）\n'
if [ "$FAIL" -ne 0 ]; then
  printf '失败用例：%s\n' "$FAILED_CASES"
  exit 1
fi
exit 0
