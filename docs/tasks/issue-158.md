# Issue #158：\ + Enter 输入框换行（shell 续行风格）

> **状态**：实现完成（T1-T5 ✅ + 4 单测 + 门禁全绿 + 真机冒烟 3/3）。
> **Issue**：[#158](https://github.com/soxbot/soxbot-core/issues/158)
> **方案**：业主共识——`\` + Enter 是 shell 用户本能（soxbot 是「跑命令」的工具），叠加 Ctrl+J（#156）共存。

## 1. 方案

**行尾奇数个 `\` + Enter → 续行**（吞最后一个 `\`，插入 `\n`，不提交）；偶数个 `\`（含 0）→ 正常提交。

| 输入 | 行尾 `\` 数 | Enter 行为 |
| --- | --- | --- |
| `echo hi \` + Enter | 1（奇） | 续行（吞 `\`，插 `\n`） |
| `path C:\\` + Enter | 2（偶） | 正常提交（`\\` 转义 = 字面 `\`） |
| `x\\\` + Enter | 3（奇） | 续行（吞最后一个，保留前两个） |

与 Ctrl+J（#156）共存——两者结果等价（都插入 `\n`），用户按习惯选。

## 2. 实现链

| Task | 内容 | 提交 |
| --- | --- | --- |
| T1 | `trailing_backslash_continues(text)` helper（数尾随 `\` 奇偶性） | 待提交 |
| T2 | `apply_key` Enter 分支：奇数 `\` → pop + push('\n') + Edited | 待提交 |
| T3 | 主循环 Enter 分支：提交前检测续行（光标在末尾 + 奇数 `\` → backspace + insert('\n')） | 待提交 |
| T4 | `/hotkeys` 补「\ 行尾换行续行（shell 风格）」提示 | 待提交 |
| T5 | 真机冒烟 3/3 PASS | ✅ |

## 3. 代码面

- `crates/shell-tui/src/input.rs`：`trailing_backslash_continues`（L196-200）；`apply_key` Enter 分支续行（L213-218）。
- `crates/cli/src/tui_session.rs`：主循环 Enter 分支续行检测（L2589-2598）；`/hotkeys`（L2718）。

## 4. 测试

| 测试 | 覆盖 |
| --- | --- |
| `backslash_enter_continues_line` | 单个 `\` + Enter 续行 + 续行后 Enter 提交多行 |
| `double_backslash_enter_does_not_continue` | `\\` + Enter 不续行（偶数提交） |
| `odd_backslashes_continue` | 3 个 `\` + Enter 续行（吞最后一个，保留前两个） |
| `trailing_backslash_helper` | helper 直测（1/2/3/0 个 `\` + 空串） |

## 5. 门禁

| 门禁 | 结果 |
| --- | --- |
| unit | 全绿（shell-tui 148 / cli 241 零回归） |
| coverage | 95.02% ≥ 95% ✓ |
| ci-check | PASS |

## 6. AC 核对

1. ✅ 行尾奇数 `\` + Enter ⇒ 吞最后一个 `\` + 插入 `\n` + 不提交
2. ✅ 行尾偶数 `\`（含 0）+ Enter ⇒ 正常提交
3. ✅ 续行后继续输入，最终 Enter 提交完整多行文本
4. ✅ 与 Ctrl+J 共存（不冲突）
5. ✅ `/hotkeys` 补 `\` 换行提示
6. ✅ 审批态 / 运行态不触发续行（续行检测在空闲态提交路径 `line.submit()` 之前）

## 7. 变更日志

- 2026-10-13：T1-T5 实现 + 4 单测 + 门禁全绿 + 真机冒烟 3/3。
