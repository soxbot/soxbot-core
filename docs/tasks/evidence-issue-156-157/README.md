# #156 + #157 T5 真机 PTY 冒烟证据

- 二进制：`target/debug/soxbot`（merge `5764cfd` 后构建）
- 模式：`--tui-mode regular`（pty winsize 24×80）
- 驱动：`/tmp/smoke_156_157.py`（Python `pty` 模块）
- 日志：`smoke.log`（含 stderr 进度 + 汇总）

## 断言（全部通过）

| # | Issue | AC | 操作 | 观测 | 结论 |
| --- | --- | --- | --- | --- | --- |
| 1 | #157 | AC-1/2 | `! echo hello_157` + Enter(0x0D) | 输出含 `hello_157` + `[exit 0]` | ✅ `!` 前缀执行 shell，输出渲染到 TUI |
| 2 | #156 | AC-1/3 | `line_a` + Ctrl+J(0x0A) + `line_b` | 输入行多行显示（line_a / line_b 同时可见） | ✅ Ctrl+J 插入换行，多行渲染 |
| 3 | #156 | AC-4 | `first` + Ctrl+J + `second` + Enter(0x0D) | 提交后回显含 `first` + `second` | ✅ 多行文本完整进对话 |

## 关键验证点

1. **crossterm 按键区分正确**：0x0A(LF) → `Key::CtrlJ`（换行）；0x0D(CR) → `Key::Enter`（提交）。
   - 这验证了 #156 的核心设计：Ctrl+J 与 Enter 在 raw mode 下天然可区分（不需扩展键协议）。
2. **`!` 前缀不烧 token**：`! echo` 执行后输出显示在 TUI，但未发起 agent run（无模型调用）。
3. **多行渲染**：输入行含 `\n` 时按多行显示（首行 `> `，续行 `  `），reserved 动态调整。

## 复跑

```bash
cargo build -p soxbot-cli --bin soxbot
python3 /tmp/smoke_156_157.py
```
