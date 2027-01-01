#!/bin/sh
# check-eval-harness.sh（#204 AC-1/AC-4）：S 层判卷 harness 冒烟。
#
# 判据：
#   1. fixture 冒烟 exit 0（AC-1：harness 可用——scripted journal 判卷全流程）；
#   2. 判卷负例自检通过（AC-4：判卷器不是恒真——变体判错必被检出）。
#
# 纪律（#204 §4 三问）：
#   - 冒烟零 API 费（scripted 语料，不调真模型）；
#   - 真模型批跑是周期性动作，不进提交门禁（防 flaky + 烧费）——本脚本只验 harness。
#
# 负例自检（防本脚本恒真）：把冒烟语料换成本应判 Fail 的形态，
# 断言 harness 真的给出非 0 退出——判卷器坏了/恒 Pass 时本脚本必红。
set -u

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
EVALS="$ROOT/evals/target/debug/soxbot-evals"
MANIFEST="$ROOT/evals/Cargo.toml"

# 可执行缺失才构建（增量：批跑目录 target 独立于 workspace）。
if [ ! -x "$EVALS" ]; then
    cargo build --manifest-path "$MANIFEST" --quiet || exit 1
fi

# 1) 正例冒烟（AC-1 + AC-4）。
"$EVALS" smoke || { echo "FAIL: fixture 冒烟非 0（harness 不可用或判卷无区分力）"; exit 1; }

# 2) 负例冒烟（防恒真）：构造全 miss 语料目录 ⇒ grade 必须 exit 非 0。
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
cat > "$TMP/thresholds.json" <<'EOF'
{"registered_at":"2026-12-07T12:00:00+08:00","v":1,"thresholds":{"trigger_min":0.5,"false_positive_max":0.2,"optimality_min":0.6,"zero_intervention_min":1.0}}
EOF
# 数据 mtime 晚于 thresholds（AC-5 时间戳序：登记先于数据）。
sleep 0.05
cat > "$TMP/input.json" <<'EOF'
{"group_a":[["delegate",[]]],"group_b":[[]],"group_c":[],"approval_prompts":0,"bash_runs":0}
EOF
if "$EVALS" grade "$TMP" >/dev/null 2>&1; then
    echo "FAIL: 全 miss 语料被判 Pass——判卷器恒真（负例自检失败）"
    exit 1
fi

# 3) AC-5 真实阈值面（ADR-218）：上面的时间戳序只在**夹具**上验过；真实
#    `evals/thresholds.json` 的 `registered_at` 早于数据 mtime 这条承诺此前没有任何
#    机械断言（`evals/thresholds.json` 的 notes 与设计定稿 §5 都指向
#    `check-eval-thresholds.sh` —— 而那个脚本**当时并不存在**）。
if ! sh "$ROOT/scripts/check-eval-thresholds.sh"; then
    echo "FAIL: AC-5 时间戳序（真实 thresholds.json）未通过"
    exit 1
fi

echo "check-eval-harness: PASS（AC-1 冒烟 + AC-4 负例 + AC-5 时间戳序（真实面））"
