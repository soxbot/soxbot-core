#!/usr/bin/env bash
# ============================================================================
# check-coverage-ignore.sh —— TC-AC4-2（Issue #4 §5 / AC-4）
#
# 断言 scripts/coverage-ignore.txt 的**有效行集合**与 Issue #4 §4.4 登记清单
# **字符串级一致**：一致 → 退出 0；缺项/多项 → 非零并打印差异（diff -u）。
#
# 有效行 = 去掉空行与 '#' 注释行后的行（gate.sh 构造 --ignore-filename-regex 时同样先剥离注释）。
#
# 登记清单（唯一真相源：Issue #4 §4.4，业主 S3 裁定「最终清单 = ①+③」）：
#   ① protobuf 生成绑定（正则记法）: /protobuf/ 、 /OUT_DIR/ 、 \.pb\.rs$
#   ③ 平台样板（CLI 参数纯声明）: 具体文件清单 —— T0a 期为空集（T9 起填）；
#      #94 扩充（业主 2026-09-25 批准测量口径 C）：shell-tui/src/backend.rs（crossterm IO
#      薄壳，模块注释自 T7 声明真机走查验证）与 cli/src/main.rs（进程入口装配层，逻辑已
#      下沉 lib 并有测试）——详见 docs/tasks/issue-94.md
#   ② derive 展开产物: **业主已显式放弃**，不得出现在清单中
#
# bash 兼容性：只用 bash 3.2 可用特性。
# ============================================================================
set -u -o pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
IGNORE_FILE="${SCRIPT_DIR}/coverage-ignore.txt"

if [ ! -f "$IGNORE_FILE" ]; then
  printf 'check-coverage-ignore: FAIL 清单文件不存在：%s\n' "$IGNORE_FILE"
  exit 2
fi

EXPECTED_FILE="$(mktemp "${TMPDIR:-/tmp}/coverage-ignore-expected.XXXXXX")"
ACTUAL_FILE="$(mktemp "${TMPDIR:-/tmp}/coverage-ignore-actual.XXXXXX")"
trap 'rm -f "$EXPECTED_FILE" "$ACTUAL_FILE"' EXIT

# Issue #4 §4.4 登记清单（① + ③；③ 的 #94 扩充见头注与 docs/tasks/issue-94.md）
cat >"$EXPECTED_FILE" <<'EOF'
/protobuf/
/OUT_DIR/
\.pb\.rs$
cli/src/main\.rs$
shell-tui/src/backend\.rs$
EOF

grep -v '^[[:space:]]*#' "$IGNORE_FILE" | grep -v '^[[:space:]]*$' | sort >"$ACTUAL_FILE"
sort -o "$EXPECTED_FILE" "$EXPECTED_FILE"

EXPECTED_COUNT="$(wc -l <"$EXPECTED_FILE" | tr -d '[:space:]')"
ACTUAL_COUNT="$(wc -l <"$ACTUAL_FILE" | tr -d '[:space:]')"

if diff -u "$EXPECTED_FILE" "$ACTUAL_FILE" >/dev/null 2>&1; then
  printf 'check-coverage-ignore: OK 清单有效行集合与 Issue #4 §4.4 登记清单字符串级一致（%s 行）\n' "$ACTUAL_COUNT"
  exit 0
fi

printf 'check-coverage-ignore: FAIL 清单与登记清单不一致（期望 %s 行，实际 %s 行；- 期望 / + 实际）\n' \
  "$EXPECTED_COUNT" "$ACTUAL_COUNT"
diff -u "$EXPECTED_FILE" "$ACTUAL_FILE" || true
printf '提示：变更排除清单必须重新申请（R6），且不得引入已放弃的 ② derive 展开产物。\n'
exit 1
