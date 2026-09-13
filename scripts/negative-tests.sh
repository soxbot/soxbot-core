#!/usr/bin/env bash
# ============================================================================
# negative-tests.sh —— Issue #4 §5 的三条**负向用例**（可复跑）
#
#   TC-AC2-2  注入 core → shell-tui 违规依赖 → check-deps.sh 必须非零且指出违规边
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
assert_eq "$(( $(summary_count "$BEFORE_ALL" passed) + 1 ))" "$(summary_count "$AFTER_ALL" passed)" "passed（+1）"
assert_eq "$(( $(summary_count "$BEFORE_ALL" not_implemented) - 1 ))" "$(summary_count "$AFTER_ALL" not_implemented)" "not_implemented（-1）"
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
grep -v -F '/OUT_DIR/' "${WT}/scripts/coverage-ignore.txt" >"${WT}/scripts/coverage-ignore.txt.tmp" \
  && mv "${WT}/scripts/coverage-ignore.txt.tmp" "${WT}/scripts/coverage-ignore.txt"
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

printf '\nNEGATIVE TESTS SUMMARY  passed=%s failed=%s\n' "$PASS" "$FAIL"
printf '用例：TC-AC2-2 / TC-AC3-2 / TC-AC3-2-S1（补充）/ TC-AC3-3 / TC-AC4-2-S1（补充）/ 工作区清洁\n'
if [ "$FAIL" -ne 0 ]; then
  printf '失败用例：%s\n' "$FAILED_CASES"
  exit 1
fi
exit 0
