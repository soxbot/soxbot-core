#!/usr/bin/env bash
# #2-T4 路径(ii) 构建脚本（MR-1.10：release 优化 + 符号剥离）
# cargo（Rust 引擎 cdylib）+ swiftc（Swift 宿主）→ bin/player-wgpu
set -euo pipefail
cd "$(dirname "$0")"
cargo build --release --manifest-path engine/Cargo.toml
mkdir -p bin
swiftc -O host/main.swift engine/target/release/libspike_path2.a \
    -o bin/player-wgpu \
    -L/opt/homebrew/lib -lavcodec -lavformat -lavutil \
    -framework AppKit -framework Metal -framework CoreVideo -framework CoreFoundation \
    -framework CoreAudio -framework AudioToolbox -framework IOKit -framework Security \
    -lobjc -liconv
strip bin/player-wgpu 2>/dev/null || true
# 运行时 dylib 查找：homebrew 无关（libspike_path2 在 engine/target/release）——复制 dylib 到 bin 同目录并设 rpath
rm -f bin/libspike_path2.dylib
echo "✓ bin/player-wgpu（release·Swift 宿主 + Rust 引擎）"
