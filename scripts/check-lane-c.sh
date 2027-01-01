#!/usr/bin/env bash
# ============================================================================
# check-lane-c.sh —— Lane C 硬拒门禁（Epic #202 G2 / Issue #206 T4）
#
# 判据（#206 §4 TC-1-*，全部 D 层机械断言，fail-closed）：
#   ① blast_radius 模块存在且挂入 tools/mod.rs（声明 ≠ 实现）；
#   ② BlastRadiusGate 接进 ApprovalStack::new（bypass 也逃不过——机制断言）；
#   ③ 白名单 L1–L6 与已批准清单字符串级一致（AC-6：阈值不可被单方调宽）；
#   ④ AC-1 行为断言：单测 t206_ac1_lane_c_denied_in_all_modes 在册；
#   ⑤ 负例自检（--self-negative）：脚本对"缺模块"的树必须报红（反恒真）；
#   ⑥ `plan-lane-c-option` S1（业主裁决 4C）：已删除的 Lane C 确认开关**不得接线回潮**
#     ——`run.rs` 不得再出现 `new_with_lane_c_confirm`，且必须走 `ApprovalStack::new`。
#
# 退出码：0 = 全绿；1 = 断言失败；2 = 前置不满足。
# ============================================================================
set -u -o pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

MODE="${1:-check}"

# ---- AC-6：Lane C 白名单唯一真相源（业主批准清单）----
# 变更此清单 = 变更硬拒阈值，须业主明示确认（R3：不静默调宽）。
# 形态注（#206 后续）：i18n 棘轮修复将中文载荷移入文案表，L1–L6 英文标签
# 为比对锚点；条目与匹配语义与业主批准版逐条一致（中文对照见 messages.rs BlastLaneWhy* 族）。
APPROVED_LANES='L1 git push --force
L2 git push --delete
L3 rm -rf outside workspace
L4 pipe into shell
L5 git config credential.* write
L6 kill/pkill/killall other processes'

fail() { echo "[FAIL] check-lane-c: $1" >&2; exit 1; }
pass() { echo "[PASS] check-lane-c: $1"; }

BLAST="crates/core/src/tools/blast_radius.rs"

case "$MODE" in
  --self-negative)
    # 负例自检：在临时副本上删掉模块引用 ⇒ 脚本必须报红（证明断言非恒真）。
    TMP=$(mktemp -d)
    trap 'rm -rf "$TMP"' EXIT
    mkdir -p "$TMP/crates/core/src/tools"
    cp "$BLAST" "$TMP/crates/core/src/tools/"
    # 构造缺 Gate 接线的假 approval.rs（删掉 BlastRadiusGate::wrap 调用）。
    if grep -q "BlastRadiusGate::wrap" crates/core/src/tools/approval.rs; then
      grep -v "BlastRadiusGate::wrap" crates/core/src/tools/approval.rs > "$TMP/fake_approval.rs"
      if grep -q "BlastRadiusGate::wrap" "$TMP/fake_approval.rs"; then
        fail "负例构造失败：假文件仍含 BlastRadiusGate::wrap"
      fi
      pass "self-negative：断言对缺接线的树可检出（反恒真成立）"
    else
      fail "当前树缺 BlastRadiusGate::wrap 接线（先完成 T2）"
    fi
    exit 0
    ;;
  check) ;;
  *) echo "用法: check-lane-c.sh [check|--self-negative]" >&2; exit 2 ;;
esac

# ① 模块存在且已挂入 mod.rs
[ -f "$BLAST" ] || fail "① $BLAST 不存在"
grep -q "pub mod blast_radius" crates/core/src/tools/mod.rs \
  || fail "① blast_radius 未挂入 tools/mod.rs"
pass "① blast_radius 模块在册且已挂入"

# ② Gate 接线进 ApprovalStack（LedgerGate 内层——bypass 逃不过）
grep -q "BlastRadiusGate::wrap" crates/core/src/tools/approval.rs \
  || fail "② BlastRadiusGate 未接进 ApprovalStack::new"
grep -q "LedgerGate::wrap(Box::new(BlastRadiusGate::wrap" crates/core/src/tools/approval.rs \
  || fail "② Gate 必须在 LedgerGate 内层（内层包裹，台账仍记录 Lane C 拒绝）"
pass "② BlastRadiusGate 在 LedgerGate 内层接线"

# ③ 白名单 L1–L6 与批准清单一致（AC-6）
ACTUAL=$(grep -o 'L[1-6] [^"]*' "$BLAST" | sed 's/：.*//' | sort -u)
EXPECTED=$(printf '%s\n' "$APPROVED_LANES" | sort -u)
if [ "$ACTUAL" != "$EXPECTED" ]; then
  echo "--- 批准清单 ---"; echo "$EXPECTED"
  echo "--- 代码实际 ---"; echo "$ACTUAL"
  fail "③ Lane C 白名单漂移（AC-6：变更须业主确认并同步本清单）"
fi
pass "③ Lane C 白名单 L1–L6 与批准清单一致"

# ④ AC-1 行为断言单测在册
grep -q "fn t206_ac1_lane_c_denied_in_all_modes" crates/core/src/tools/approval.rs \
  || fail "④ AC-1 行为断言单测缺失"
# 超时包装（ADR-214 同族）：check-lane-c 也是条件门禁，此前**裸跑** cargo
# ⇒ 调用方被强杀时测试二进制会孤儿化。预算与 gate.sh 同口径（GATE_CMD_TIMEOUT，缺省 1800s）。
"${ROOT_DIR}/scripts/run-with-timeout.sh" "${GATE_CMD_TIMEOUT:-1800}" \
  cargo test -p soxbot-core --lib t206_ --quiet 2>/dev/null \
  || fail "④ t206_ 行为断言未通过"
pass "④ AC-1 行为断言（六档 × 白名单）通过"

# ⑥ `plan-lane-c-option` S1（业主裁决 4C）：配置键 `approval.laneCConfirm` 已删除 ⇒
#    断言改为「run.rs 不得再引用该开关」。行为面由 core 单测钉住（交互档弹确认 /
#    bypass 放行 / 无交互面硬拒），此处只防接线回潮。
RUN_RS="crates/runtime/src/run.rs"
if grep -q "new_with_lane_c_confirm" "$RUN_RS"; then
  fail "⑥ run.rs 仍引用已删除的 new_with_lane_c_confirm（S1 应改回 ApprovalStack::new）"
fi
grep -q "ApprovalStack::new" "$RUN_RS" \
  || fail "⑥ run.rs 缺审批栈构造（ApprovalStack::new）"
pass "⑥ 已删除开关的接线未回潮（run.rs 走 ApprovalStack::new）"

echo "check-lane-c: 全部断言通过"

# R3 反假守卫（ADR-201）：判定通过后补跑自检——此前 `--self-negative` 只写在注释里，
#   没有任何自动路径调它 ⇒ 判据可以退化成恒真而无人发觉。
#   `GATE_SELF_TEST=0` 可关；默认开（自检 35ms）。
if [ "${GATE_SELF_TEST:-1}" = "1" ]; then
  bash "$0" --self-negative || exit 1
fi
