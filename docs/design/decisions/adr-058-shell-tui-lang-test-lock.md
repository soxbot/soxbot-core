# ADR-058：shell-tui 语言全局态测试锁（#214 根因①）的契约兼容说明

- 状态：Accepted（2026-12-13）
- 关联：Issue #214（TUI 回环测试并行不稳健）、ADR-057（同类判例：触及 `crates/*/src/lib.rs` ⇒ 同提交补兼容说明）

## 背景

Issue #214 报告多线程 `cargo test` 随机失败。调查确认其中含**两个相互独立的根因**：

| 根因 | 机制 | 本 ADR 范围 |
| --- | --- | --- |
| ① 语言全局态竞态 | `shell_tui::strs::LANG` 是进程级静态变量；写者测试与读者测试并行且无锁 | **是**（本提交） |
| ② 帧序时序竞态 | cli 回环测试依赖「摘要尚未生成完成」的时序前提，负载下前提不成立 | 否（另案跟踪） |

根因①的可确定性复现：单独运行 `set_lang_roundtrip_all_three` 与
`explicit_get_is_independent_of_global_state` 两个测试，**19/30 次失败**——
后者写入 `Lang::Ja` 后断言 `current()`，读到前者写入的中间值 `Lang::Zh`。

## 契约面清单与兼容性

本提交触及契约类不可逆面 `crates/shell-tui/src/lib.rs`，按 L2 准入要求补本说明。

1. **`crates/shell-tui/src/lib.rs`**：仅在 `mod tests` 内的 `facade_smoke_full_turn`
   增加一行 `let _lock = crate::strs::test_lock_lang();`。**公共 API 零变化**：
   无新增/删除/改签名的 `pub` 项，无 `pub mod` 变化，`pub use` 面逐字节不变。
2. **`crates/shell-tui/src/strs.rs`**：新增 `#[cfg(test)] pub(crate) fn test_lock_lang()`。
   该函数受 `#[cfg(test)]` 约束，**不进入非测试构建**，对下游 crate 不可见。
   既有 `Str` / `set_lang` / `lang` 的签名与语义不变。
3. **其余 7 个文件**（`approval.rs` / `at_path.rs` / `picker.rs` / `render.rs` /
   `search.rs` / `slash.rs` / `status_area.rs`）：仅在 `#[test]` 函数体首行加锁，
   **生产代码零改动**（`git diff` 为纯新增 372 行、删除 0 行）。

## 兼容性结论

**纯测试代码改动，生产构建的契约面逐字节不变。**

## 设计决策（留档，供后续同类问题参照）

1. **为何用协作式互斥锁，而不是把全局语言改成 `thread_local`**：
   `cli::tui_style::lang()` 有 11 处在 `thread::spawn` 的子线程闭包内被调用
   （例如 `tui_session.rs` 的 `Key::TuiAskDone.render(crate::tui_style::lang(), ..)`）。
   改成 `thread_local` 后子线程会读到默认语言而非用户设置——这是生产语义回归，不可行。
2. **锁的语义是「串行化所有会碰全局态的测试」，不是「保护某个变量」**：
   `test_lock_lang()` 取锁时把全局语言复位为 `Lang::Zh` 基线。因此加锁必须是
   **全有或全无**——实测只给部分读者加锁会让失败率**升高**（6/20 → 11/20），
   因为每次取锁的复位动作都会打断未持锁的读者。
3. **读者范围靠运行时事实确定，不靠静态推断**：临时在 `lang()` 加探针记录调用线程名
   （cargo test 的线程名即测试名），得到 30 个真实读者的清单；与源码持锁集合做差集为空后才收口。
   静态正则会误报（测试自身注入的中文文本）也会漏报（经模板拼接后生成的文案）。
4. **机械守卫防复发**：`global_lang_writers_hold_lock` 扫描 `src/*.rs`，断言任何
   调用 `set_lang(` 的测试必须持锁。判据**先剥离字符串与注释再匹配**——纯文本匹配
   无法区分「代码」与「字符串里描述代码的文字」（守卫自测的夹具曾因此误报自身）。
