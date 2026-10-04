#!/usr/bin/env bash
# #2-T6：harness 辅助二进制构建（源码入库保证可复现；产物入 bin/，被 .gitignore 忽略）。
# 构建：cg_injector（CGEvent 外注·MR-1.15）/ tcc_probe（TCC 授权探针）/ occlusion_check（遮挡门禁）
set -euo pipefail
ROOT="$(cd "$(dirname "$0")" && pwd)"
mkdir -p "$ROOT/bin"
for src in cg_injector tcc_probe occlusion_check; do
  echo "== swiftc -O $src.swift → bin/$src =="
  swiftc -O "$ROOT/$src.swift" -o "$ROOT/bin/$src"
done
echo "✓ 构建完成（bin/）：$(cd "$ROOT/bin" && printf '%s ' *)"
