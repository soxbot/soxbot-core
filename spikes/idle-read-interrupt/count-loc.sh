#!/usr/bin/env bash
# MR-1.6 改动量：机械计数（非空非注释行）。判据口径 = 「相对产品现状的新增/修改行数」。
set -u
cd "$(dirname "$0")" || exit 2
for m in s1 s2 s3; do
  n=$(grep -vcE '^[[:space:]]*(//|$)' "src/$m.rs")
  printf '%-6s src/%s.rs  非空非注释行=%s\n' "$m" "$m" "$n"
done
echo "--- 三案共同基座（不计入任一案改动量）---"
for m in mock main; do
  n=$(grep -vcE '^[[:space:]]*(//|$)' "src/$m.rs")
  printf '%-6s src/%s.rs  非空非注释行=%s\n' "$m" "$m" "$n"
done
