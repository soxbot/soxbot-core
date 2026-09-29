#!/usr/bin/env bash
# #2-T3 路径(i) 构建脚本（MR-1.10：release 优化 + 符号剥离）。
# 用法：bash build.sh   → 产物 bin/player-avfoundation（strip 后）
set -euo pipefail
cd "$(dirname "$0")"
swift build -c release
mkdir -p bin
cp .build/release/player-avfoundation bin/player-avfoundation
strip bin/player-avfoundation
echo "✓ bin/player-avfoundation（release·stripped）"
