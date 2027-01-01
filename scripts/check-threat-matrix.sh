#!/usr/bin/env bash
# ============================================================================
# check-threat-matrix.sh —— 威胁矩阵语义锚 ⇄ sync-standard.sh 的机械校验
#
# 从 scripts/negative-tests.sh 的 TC-26-1/26-2 抽出（2027-01，ADR-195）：那两段
# 在 `INTERNAL_DOCS_PRESENT=0` 的**开源检出**里被 `na` 掉，但它们校验的
# `docs/principles/threat-matrix.md` 与 `scripts/sync-standard.sh` **都是在库文件**
# ⇒ 开源检出上无人拦。现作为独立脚本由 `check-doc-flags.sh` 第十判据调用。
#
# 判据（同 TC-26-1 原口径，逐字照搬）：
#   `MX_SPEC`（见 `scripts/negative-tests.sh` 的 `MX_SPEC=...`）与矩阵锚集**双射**
#   —— 矩阵里的 `⟦关键字#N⟧` 必须都在 `MX_SPEC` 里（否则 UNCOVERED），
#   `MX_SPEC` 每条必须都在矩阵里（否则 STALE）；
#   每个锚在 `scripts/sync-standard.sh` 解析到「第 N 个含该字面关键字的行」，
#   且该行含 claim（否则 MISMATCH）；矩阵前导的 `sha256 \`…\`` 基准与脚本实算须相等（BASE）。
#
# 用法：bash scripts/check-threat-matrix.sh            # 判定（0=OK / 1=不符 / 2=前置缺失）
# 兼容：bash 3.2（macOS /bin/bash）；LC_ALL=C 隔离（#63 教训：UTF-8 collation 会把
#       `Z9 清理` 与 `Z9 差集` 判等）。
# ============================================================================
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
MX="${ROOT}/docs/principles/threat-matrix.md"
SC="${ROOT}/scripts/sync-standard.sh"
NT="${ROOT}/scripts/negative-tests.sh"

for f in "${MX}" "${SC}" "${NT}"; do
  [ -f "$f" ] || {
    printf 'check-threat-matrix: 缺少前置文件 %s\n' "$f" >&2
    exit 2
  }
done

# 唯一真源仍在 negative-tests.sh（避免两份漂移）——**用 eval 还原它的赋值**（里面含
# `'"'"'` 这类 shell 转义，直接读文本会得到未解引用的值）。
MX_SPEC="$(python3 - "${NT}" <<'PYMX'
import re, sys
t = open(sys.argv[1], encoding="utf-8").read()
m = re.search(r"^MX_SPEC='(.*?)\x27\s*$", t, re.S | re.M)
if not m:
    raise SystemExit(3)
# 还原 shell 单引号转义：'"'"' → '
val = m.group(1).replace("'\"'\"'", "'")
sys.stdout.write(val)
PYMX
)"
if [ -z "${MX_SPEC}" ]; then
  printf 'check-threat-matrix: 无法从 %s 提取 MX_SPEC → fail-closed\n' "${NT}" >&2
  exit 2
fi

refs="$(LC_ALL=C grep -oE '⟦[^⟧]+⟧' "${MX}" |
  sed 's/^⟦//;s/⟧$//' | LC_ALL=C grep -v '^关键字#N$' | LC_ALL=C sort -u)"
nrefs="$(printf '%s\n' "${refs}" | grep -c . || true)"
if [ "${nrefs}" -eq 0 ]; then
  printf 'check-threat-matrix: 矩阵里没有任何锚引用 → fail-closed\n' >&2
  exit 2
fi

mism=0
unc=0
stale=0
base=0

printf '%s\n' "${refs}" | while IFS= read -r r; do
  :
done # no-op：保持结构清晰

while IFS= read -r r; do
  [ -n "${r}" ] || continue
  printf '%s\n' "${MX_SPEC}" | cut -d'|' -f1 | LC_ALL=C grep -qxF -- "${r}" || unc=$((unc + 1))
done <<EOF
${refs}
EOF

while IFS= read -r e; do
  [ -n "${e}" ] || continue
  a="${e%%|*}"
  claim="${e#*|}"
  printf '%s\n' "${refs}" | LC_ALL=C grep -qxF -- "${a}" || stale=$((stale + 1))
  kw="${a%#*}"
  n="${a##*#}"
  nth="$(LC_ALL=C grep -Fn -- "${kw}" "${SC}" | sed -n "${n}p")"
  if [ -z "${nth}" ]; then
    mism=$((mism + 1))
    continue
  fi
  if [ -n "${claim}" ] && ! printf '%s\n' "${nth}" | cut -d: -f2- | LC_ALL=C grep -qF -- "${claim}"; then
    mism=$((mism + 1))
  fi
done <<EOF
${MX_SPEC}
EOF

decl="$(grep -oE 'sha256 .[0-9a-f]{64}.' "${MX}" | grep -oE '[0-9a-f]{64}' | head -1)"
act="$(shasum -a 256 "${SC}" | awk '{print $1}')"
if [ -n "${decl}" ] && [ "${decl}" = "${act}" ]; then base=1; fi

printf 'THREAT-MATRIX MISMATCH=%s UNCOVERED=%s STALE=%s BASE=%s refs=%s\n' \
  "${mism}" "${unc}" "${stale}" "${base}" "${nrefs}"

if [ "${mism}" -eq 0 ] && [ "${unc}" -eq 0 ] && [ "${stale}" -eq 0 ] && [ "${base}" -eq 1 ]; then
  exit 0
fi
exit 1
