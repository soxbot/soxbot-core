#!/usr/bin/env bash
# ============================================================================
# check-protocol-docs.sh —— 协议 IDL ⇄ 契约文档 一致性校验（Issue #172 T2 / AC-1）
#
# 真相源：`Envelope.body` 成员（proto/soxbot/v1/envelope.proto 的 oneof 列表）。
# 判定面：docs/schema/protocol/messages.md 的 `### <MsgName>` 锚点。
#
# fail-closed（双向，均非恒真）：
#   · IDL 有成员、文档缺锚点            ⇒ exit 2
#   · 文档有锚点、IDL 无该成员          ⇒ exit 2（拦「文档残留已删成员」）
#   · 枚举值清单（common.proto ErrorCode）⇄ errors.md 表行 同理双向
# 退出码：0 = 一致；2 = 不一致 / 前置缺失
# 门禁登记（**2026-12 起真挂在门禁里**，ADR-176）：`scripts/check-doc-flags.sh` 的
#   **第五判据** `protocol_docs_check` 直接调用本脚本；触发面 = `*.md` | `args.rs` |
#   `proto/*`（`scripts/classify-change.sh::gates_for_path`）。`doc-flags` 不进
#   `GATES_ALL`（轻轨门禁，`--self-negative` 第 ⑩ 臂守本脚本的非恒真）。
#   ★ 历史：本脚本自 #172 T2（2026-11）存在，但**当时从未被任何门禁调用** ——
#     实测存量 15 个 `Envelope.oneof body` 成员缺 messages.md 锚点长期未发现。
# ============================================================================
set -u -o pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ENVELOPE="${ROOT_DIR}/proto/soxbot/v1/envelope.proto"
MESSAGES_DOC="${ROOT_DIR}/docs/schema/protocol/messages.md"
COMMON="${ROOT_DIR}/proto/soxbot/v1/common.proto"
ERRORS_DOC="${ROOT_DIR}/docs/schema/protocol/errors.md"

fail() { printf '[FAIL] check-protocol-docs: %s\n' "$1" >&2; exit 2; }

[ -r "${ENVELOPE}" ] || fail "缺少 ${ENVELOPE}"
[ -r "${MESSAGES_DOC}" ] || fail "缺少 ${MESSAGES_DOC}"
[ -r "${COMMON}" ] || fail "缺少 ${COMMON}"
[ -r "${ERRORS_DOC}" ] || fail "缺少 ${ERRORS_DOC}"

# ── ① 提取 Envelope.oneof body 成员名（形如 `  Name snake_name = N;`）──
IDL_MEMBERS="$(sed -n '/^  oneof body {/,/^  }/p' "${ENVELOPE}" \
  | sed -n 's/^ *\([A-Z][A-Za-z]*\) [a-z_]* = [0-9]*;.*/\1/p' | sort)"
[ -n "${IDL_MEMBERS}" ] || fail "未从 envelope.proto 提取到任何 oneof 成员（解析器失配？）"

# ── ② 提取 messages.md 的成员锚点（`### <Name>`，仅在「## 」大节之下）──
DOC_ANCHORS="$(sed -n 's/^### \([A-Za-z][A-Za-z]*\) {.*/\1/p' "${MESSAGES_DOC}" | sort)"
[ -n "${DOC_ANCHORS}" ] || fail "未从 messages.md 提取到任何成员锚点（### Name {#...}）"

# ── ③ 双向差集 ──
MISSING_IN_DOC="$(comm -23 <(printf '%s\n' "${IDL_MEMBERS}") <(printf '%s\n' "${DOC_ANCHORS}"))"
STALE_IN_DOC="$(comm -13 <(printf '%s\n' "${IDL_MEMBERS}") <(printf '%s\n' "${DOC_ANCHORS}"))"

rc=0
if [ -n "${MISSING_IN_DOC}" ]; then
  printf '[FAIL] IDL 有成员、messages.md 缺锚点：\n%s\n' "${MISSING_IN_DOC}" >&2
  rc=2
fi
if [ -n "${STALE_IN_DOC}" ]; then
  printf '[FAIL] messages.md 有锚点、IDL 无此成员（残留？）：\n%s\n' "${STALE_IN_DOC}" >&2
  rc=2
fi

# ── ④ ErrorCode 闭合枚举 ⇄ errors.md 表行（双向）──
IDL_CODES="$(sed -n '/^enum ErrorCode {/,/^}/p' "${COMMON}" \
  | sed -n 's/^  \([A-Z_]*\) = \([0-9]*\);/\2 \1/p' | sort -n)"
[ -n "${IDL_CODES}" ] || fail "未从 common.proto 提取到 ErrorCode 枚举值"

DOC_CODES="$(sed -n 's/^| \([0-9]*\) | `\([A-Z_]*\)` |.*$/\1 \2/p' "${ERRORS_DOC}" | sort -n)"
[ -n "${DOC_CODES}" ] || fail "未从 errors.md 提取到 ErrorCode 表行（| N | `CODE` | …）"

MISSING_CODES="$(comm -23 <(printf '%s\n' "${IDL_CODES}") <(printf '%s\n' "${DOC_CODES}"))"
STALE_CODES="$(comm -13 <(printf '%s\n' "${IDL_CODES}") <(printf '%s\n' "${DOC_CODES}"))"
if [ -n "${MISSING_CODES}" ]; then
  printf '[FAIL] ErrorCode 有值、errors.md 缺行：\n%s\n' "${MISSING_CODES}" >&2
  rc=2
fi
if [ -n "${STALE_CODES}" ]; then
  printf '[FAIL] errors.md 有行、ErrorCode 无此值（残留？）：\n%s\n' "${STALE_CODES}" >&2
  rc=2
fi

if [ "${rc}" -eq 0 ]; then
  n_idl="$(printf '%s\n' "${IDL_MEMBERS}" | wc -l | tr -d ' ')"
  n_doc="$(printf '%s\n' "${DOC_ANCHORS}" | wc -l | tr -d ' ')"
  n_code="$(printf '%s\n' "${IDL_CODES}" | wc -l | tr -d ' ')"
  printf '[PASS] check-protocol-docs: oneof 成员 %s/%s 锚点对齐；ErrorCode %s 值对齐\n' \
    "${n_doc}" "${n_idl}" "${n_code}"
fi
exit "${rc}"
