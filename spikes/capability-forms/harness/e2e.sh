#!/usr/bin/env bash
# capability-forms spike —— 真实模型端到端（#123 AC-1）
#
# 验的是：**仅靠一份声明**（用户不写逻辑代码），真实模型能否调起本机 app / CLI
# 并把结果带回。走的是 soxbot **既有**的 MCP 通道（`--mcp name=path`），
# 因此不触碰 workspace 一行代码。
#
# 前置：target/release/soxbot 已构建；JINGYUAN_API_KEY 已设。
# 产物：evidence/e2e.md（+ evidence/runner.log 由 runner 写）
set -uo pipefail

SPIKE="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
REPO="$(cd "$SPIKE/../.." && pwd)"
RUNNER="$SPIKE/runner/capability_runner.py"
EVID="$SPIKE/evidence"
DEMO="$HOME/Documents/soxbot-spike-demo.txt"

mkdir -p "$EVID"
: > "$EVID/runner.log"

# 测试素材：**故意放在沙箱之外**的 ~/Documents（业主第 4 点：由声明放行）
printf 'soxbot capability-forms spike：本机文件读取演示\n' > "$DEMO"

PROMPT='必须使用 mcp_cap_read_doc 工具读取 ~/Documents/soxbot-spike-demo.txt（就用这个 ~ 开头的路径，不要换成绝对路径），然后把文件内容原样告诉我。'

{
  echo "# 真实模型端到端证据（AC-1）"
  echo
  echo "- 生成时间：$(date '+%Y-%m-%d %H:%M:%S')"
  echo "- 二进制：\`$("$REPO/target/release/soxbot" --version)\`"
  echo "- 调用：\`soxbot -p \"<prompt>\" --mcp cap=$RUNNER --approval-policy auto\`"
  echo "- **注意**：workspace 未改一行代码；能力全部来自声明文件 + 通用 runner 桩。"
  echo
  echo '## 模型侧输出'
  echo
  echo '```text'
  "$REPO/target/release/soxbot" -p "$PROMPT" --mcp "cap=$RUNNER" --approval-policy auto 2>&1
  echo '```'
  echo
  echo '## runner 侧日志（证明调用真的到了 runner 并被围栏放行）'
  echo
  echo '```text'
  cat "$EVID/runner.log"
  echo '```'
} > "$EVID/e2e.md"

cat "$EVID/e2e.md"
echo
echo "→ 已写入 evidence/e2e.md"
