# Issue #156：输入框换行——Ctrl+J 插入换行

> **状态**：实现完成（T1-T5 ✅ + 5 单测 + 门禁全绿 + 真机冒烟 3/3）。
> **Issue**：[#156](https://github.com/soxbot/soxbot-core/issues/156)
> **方案**：业主批准（2026-10-13）——对齐 pi `tui.input.newLine = ctrl+j`。

## 1. 方案裁决

| 项 | 裁决 |
| --- | --- |
| 换行键 | **Ctrl+J**（保底，全终端兼容；crossterm 解析为 `Char('j') + CONTROL`） |
| 提交键 | **Enter**（不变） |
| Shift+Enter | 可选增强（需终端扩展键协议；本次不做，待终端支持后加） |
| `\` + Enter | **不做**（shell heredoc 惯例，与 pi 不一致） |

## 2. 实现链

| Task | 内容 | 提交 |
| --- | --- | --- |
| T1 | `backend::Key` 增 `CtrlJ` 变体 + `poll_key` 增 `(Char('j'), CONTROL) => CtrlJ` 分支 | `9e4f9f6` |
| T2 | `LineEditor::insert` 放行 `\n`（`is_control() && c != '\n'`）+ `apply_key` 增 `CtrlJ` 分支 + `Char` 放行 `\n` | `9e4f9f6` |
| T3 | 主循环 regular 模式 match 增 `Key::CtrlJ => line.insert('\n')` | `9e4f9f6` |
| T4 | `build_frame`：reserved 动态化（4 + input_rows）+ 输入行多行渲染（首行 `> `，续行 `  `）；`frame_input_cursor` 多行光标定位（按 `\n` 找光标行 + 列）；`/hotkeys` 补 Ctrl+J 提示 | `9e4f9f6` |
| T5 | 真机冒烟 | ✅ 3/3 PASS（Ctrl+J 多行显示 + 多行 Enter 提交回显 + crossterm 0x0A/0x0D 区分验证） | `5764cfd` |

**合并**：`9e4f9f6` → merge `5764cfd`。

## 3. 代码面

- `crates/shell-tui/src/backend.rs`：`Key::CtrlJ`（L52-54）；`poll_key` 分支（L534-536）。
- `crates/shell-tui/src/input.rs`：`insert` 放行 `\n`（L106-109）；`apply_key` `CtrlJ` 分支（L218-221）+ `Char` 放行 `\n`（L205-208）。
- `crates/shell-tui/src/render.rs`：`reserved` 动态化（L619-622）；多行输入渲染（L748-758）；`frame_input_cursor` 多行光标（L595-611）。
- `crates/cli/src/tui_session.rs`：主循环 `Key::CtrlJ` 分支（L3466-3469）；`/hotkeys` 补 Ctrl+J（L2718）。

## 4. 测试

| 测试 | 覆盖 |
| --- | --- |
| `ctrl_j_inserts_newline_not_submit` | Ctrl+J 插入 \n 不提交 + Enter 提交多行文本 |
| `line_editor_insert_newline` | LineEditor::insert 放行 \n + backspace 删 \n |
| `build_frame_multiline_input` | 多行渲染：首行 `> ` + 续行 `  ` |
| `frame_input_cursor_multiline` | 光标在续行正确定位 |
| `build_frame_single_line_input_zero_regression` | 单行零回归（reserved=5 + 光标定位不变） |

## 5. 门禁

| 门禁 | 结果 |
| --- | --- |
| unit | 全绿（shell-tui 139+5 / cli 241 零回归） |
| coverage | 95.03% ≥ 95% ✓ |
| ci-check | PASS |

## 6. AC 核对

1. ✅ Ctrl+J 在输入框插入换行符（`\n` 入 buf），不提交
2. ✅ 多行缓冲正确维护（光标可在 `\n` 前后移动；backspace 删 `\n`）
3. ✅ 多行渲染：首行 `> `，续行 `  `（对齐前缀）
4. ✅ 提交时多行文本（含 `\n`）作为完整对话文本进 ChatRequest（parse → Text）
5. ⏳ Shift+Enter 待终端扩展键协议支持后加（本次不做）
6. ✅ `/hotkeys` 补「Ctrl+J：换行」提示
7. ✅ 既有单行行为零回归（`build_frame_single_line_input_zero_regression` 断言 reserved=5 + 光标定位不变）

## 7. 变更日志

- 2026-10-13：T1-T4 实现 + 5 单测 + 门禁全绿（merge `5764cfd`）。
