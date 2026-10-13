#!/usr/bin/env bash
# ADR-030 §5 #2 spike 入口（可复跑）
set -euo pipefail
cd "$(dirname "$0")"
python3 run-spike.py
