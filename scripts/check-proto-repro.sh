#!/usr/bin/env bash
# ---------------------------------------------------------------------------
# check-proto-repro.sh —— AC-1（Issue #67 · T1）的**可复跑**证据脚本
#
# 判据（三条，全部机械可判；不依赖人工记忆）：
#   ① 两次**独立** CARGO_TARGET_DIR 构建 ⇒ 生成的绑定 sha256 **相等**
#   ② 改一处 .proto 字段名 ⇒ 生成物 hash **必须变化**（证明生成链"是活的"）⇒ 再改回
#   ③ 打印**三要素**：.proto 内容 hash + prost 版本 + protoc 版本（跨机可复现的条件）
#
# 用法：
#   bash scripts/check-proto-repro.sh
# 退出码：0 = 三条全通过；非 0 = 失败（并打印失败原因）
#
# 纪律：
#   * 中间产物只写**临时目录**，不写仓库（生成物**不入库**）。
#   * 变量引用**不紧邻非 ASCII**（Issue #43 的 locale 稳健性判据）。
#   * 本脚本只读仓库；唯一写入发生在临时目录与被测 .proto 的**短暂改写**（随后逐字还原）。
# ---------------------------------------------------------------------------
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PROTO_DIR="${ROOT_DIR}/proto"
PROTO_PKG="soxbot-protocol"
GEN_NAME="soxbot.v1.rs"
PROBE_PROTO_REL="soxbot/v1/client.proto"

PROBE_BAK=""
PROTO_DIR_REL="proto"
TMP_DIR="$(mktemp -d)"
cleanup() {
  if [ -n "${PROBE_BAK:-}" ] && [ -f "${PROBE_BAK}" ]; then
    cp "${PROBE_BAK}" "${ROOT_DIR}/${PROTO_DIR_REL}"
  fi
  rm -rf "${TMP_DIR}"
}
trap cleanup EXIT

log() { printf '%s\n' "$*"; }
die() { printf 'FAIL: %s\n' "$*" >&2; exit 1; }

# .proto 全集的**合并**内容 hash（顺序稳定）
sum_proto() {
  find "${PROTO_DIR}" -name '*.proto' -type f | LC_ALL=C sort \
    | xargs shasum -a 256 | shasum -a 256 | cut -d' ' -f1
}

# 用**独立** target dir 构建一次，回显生成物 sha256
build_and_hash() {
  local dir out hash
  dir="${TMP_DIR}/build.$(date +%s).$$.${RANDOM}"
  CARGO_TARGET_DIR="${dir}" cargo build -q -p "${PROTO_PKG}" >/dev/null 2>&1 \
    || die "构建失败，CARGO_TARGET_DIR 为 [${dir}]"
  out="$(find "${dir}" -name "${GEN_NAME}" -type f | head -n 1)"
  [ -n "${out}" ] || die "未找到生成物 [${GEN_NAME}]"
  hash="$(shasum -a 256 "${out}" | cut -d' ' -f1)"
  printf '%s' "${hash}"
}

PROTO_HASH="$(sum_proto)"
log "三要素之一：.proto 内容 hash = [${PROTO_HASH}]"

H1="$(build_and_hash)"
H2="$(build_and_hash)"
[ "${H1}" = "${H2}" ] || die "两次独立构建的生成物 hash 不相等：[${H1}] 与 [${H2}]"
log "[PASS] 1/3 两次独立构建生成物 hash 相等，值为 [${H1}]"

# ② 生成链"活的"：改一处字段名 ⇒ hash 必须变化
PROBE_BAK="${TMP_DIR}/client.proto.bak"
cp "${ROOT_DIR}/${PROTO_DIR_REL}/${PROBE_PROTO_REL}" "${PROBE_BAK}"
python3 - "${ROOT_DIR}/${PROTO_DIR_REL}/${PROBE_PROTO_REL}" <<'PYEOF'
import sys
path = sys.argv[1]
with open(path, encoding='utf-8') as fh:
    src = fh.read()
needle = 'string goal = 1;'
assert src.count(needle) == 1, 'probe needle count != 1'
with open(path, 'w', encoding='utf-8') as fh:
    fh.write(src.replace(needle, 'string goal_repro_probe = 1;'))
PYEOF
H3="$(build_and_hash)"
cp "${PROBE_BAK}" "${ROOT_DIR}/${PROTO_DIR_REL}/${PROBE_PROTO_REL}"
PROBE_BAK=""
cmp -s "${ROOT_DIR}/${PROTO_DIR_REL}/${PROBE_PROTO_REL}" "${TMP_DIR}/client.proto.bak" \
  || die "被测 .proto 还原后与备份**不完全一致**"
[ "${H3}" != "${H1}" ] || die "改字段名后生成物 hash 未变化，生成链疑似未生效，值为 [${H3}]"
log "[PASS] 2/3 改字段名后生成物 hash 变化：[${H3}] 与 [${H1}]"
log "[PASS] 2/3 被测 .proto 已逐字还原，sha256 与备份一致 ✅"

# ③ 三要素（取不到即显式 FAIL，避免 set -e 静默退出）
PROST_VER="$(cargo tree -p "${PROTO_PKG}" 2>/dev/null | grep -oE 'prost v[0-9][0-9.]*' | head -n 1 | awk '{print $2}' || true)"
PROTOC_VER="$(protoc --version 2>/dev/null | head -n 1 || true)"
[ -n "${PROST_VER}" ] || die "无法取得 prost 版本，cargo tree 未输出 prost 行"
[ -n "${PROTOC_VER}" ] || die "无法取得 protoc 版本，protoc 不可用"
log "[PASS] 3/3 prost 版本 = [${PROST_VER}]，protoc 版本 = [${PROTOC_VER}]"

log "PROTO REPRO SUMMARY reproducible=yes mutation_changes_hash=yes prost=${PROST_VER} rc=0"
