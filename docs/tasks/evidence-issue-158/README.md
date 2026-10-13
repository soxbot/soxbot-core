# #158 T5 真机 PTY 冒烟证据

- 二进制：`target/debug/soxbot`（merge 前构建）
- 模式：`--tui-mode regular`（pty winsize 24×80）
- 驱动：`/tmp/smoke_158.py`（Python `pty` 模块）
- 日志：`smoke.log`

## 断言（全部通过）

| # | AC | 操作 | 观测 | 结论 |
| --- | --- | --- | --- | --- |
| 1 | AC-1 | `echo hi \` + Enter(0x0D) | 输入行续行不提交（多行显示 `echo hi` + 续行） | ✅ 行尾奇数 `\` → 吞 `\` + 插 `\n` |
| 2 | AC-3 | 续行后 `world` + Enter(0x0D) | 提交回显含 `echo hi` + `world` | ✅ 多行文本完整进对话 |
| 3 | AC-2 | `path C:\\` + Enter(0x0D) | 正常提交（不续行） | ✅ 偶数 `\`（`\\` 转义）→ 正常提交 |

## 关键验证点

1. **`\` + Enter = 续行**：行尾单个 `\` + Enter → 吞 `\` + 插 `\n`（不提交）。
2. **`\\` + Enter = 提交**：偶数个 `\`（转义）→ 正常提交，不续行。
3. **与 Ctrl+J 共存**：两者结果等价（都插 `\n`），`\` + Enter 符合 shell 用户直觉。

## 复跑

```bash
cargo build -p soxbot-cli --bin soxbot
python3 /tmp/smoke_158.py
```
