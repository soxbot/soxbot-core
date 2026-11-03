# ADR-039：TUI 壳层文案三语化（T6-1）——shell-tui 微文案表 + 文件级棘轮豁免

- 状态：**accepted**（业主 2026-11-03 指令「继续 T6」触发；T6 原卡 #112 走查禁令，
  该指令视为显式解锁，#112 动态走查仍留待关单前补做）
- 关联：Epic #169（i18n）T6、ADR-037（message catalog 形态）、ADR-038（协议层出清）、
  Issue #4 §4.2（crate 依赖白名单）
- 日期：2026-11-03

## 背景

T5-G 后棘轮 297 = `cli/tui_session.rs` 246 + `shell-tui` 51。T6 第一片（T6-1）
处理 shell-tui 的 51 行：7 态状态行、排队/用量行、选择器（空态/上下翻/提示行）、
搜索框「未找到」、`@path` 目录/文件说明、审批两行提示、斜杠命令描述表 30 条。

shell-tui 的依赖白名单是 `[protocol]`（Issue #4 §4.2）——**不得**依赖 `core::i18n`，
51 行文案无法进 core 文案表；`Lang` 已由 T5-F 下移 protocol，类型前提已备。

## 决策

1. **shell-tui 自带微文案表 `strs.rs`**：`Str{zh,en,ja}` 三面 + `lang()`/`set_lang()`
   全局态（与 `cli::tui_style` 的 LANG 同构判例——沿链传参需扫过 `FrameCtx`/
   `Picker`/`build_frame` 全部调用点，波及面大于 51 行本身）。
   「文案表单一真源」指同一份界面文字只有一处定义：本 crate 字样由本 crate 持有、
   cli 注入生效语言，不构成副本漂移。查询面双入口：`Str::current()`（生产，读全局态）
   与 `Str::get(lang)` / `command_desc(name, lang)`（测试与画廊显式传参——测试写全局态
   会并行互踩，`cli::tui_style::test_lock_globals` 即为此教训）。
2. **生效语言接线两点**：`tui_theme::init`（启动，与 `cli::tui_style::set_lang` 同点）+
   `config_set_key("lang")` 热路径（`/settings set lang` 立即生效）。cli 是 shell-tui
   呈现态的唯一写者。
3. **`COMMANDS` 拆分**：`[(&str,&str);30]` → `[&str;30]`（命令名 = 机器标识，不翻译），
   描述走 `strs::command_desc(name, lang)` 三语表；防漂移测试 `TC-T6-1-3` 钉住
   「名字集 == 描述表名集」。cli 三处消费点只用名字，零语义变化。
4. **`IllegalTransition` Display 定性为诊断面**（单语英文）：生产路径对状态机 Err 一律
   忽略，该文案与 `panic!`/`expect` 同类，不属用户可见界面文案，不进三语表。
5. **棘轮扫描器文件级豁免 `CATALOG_FILES`**（新机制，与 `CATALOG_DIRS` 并列）：
   `crates/shell-tui/src/strs.rs` 的 zh/ja 面**就是译文本体**，与 core 文案表同性质；
   不排除则每迁 1 行消费者 −1、strs +2 ⇒ 棘轮必红（T2 立项时同一判据自相矛盾）。
   不开目录级豁免——该目录其余文件仍是消费者（R3 反假守卫：self-test ⑤ 注入守卫 +
   `TC-T6-1-3` 防漂移 + cli 消费者面照常计数）。
6. **基线同步下调 297 → 246**（shell-tui 51 → 0）：self-test ⑤ 反恒真守卫要求
   基线随实测下降，否则注入样本不再超基线、门禁形同虚设（T5-G 同款流程）。

## 兼容与影响

- wire / 契约 / 持久化零改动（TUI 呈现层内部）；`COMMANDS` 类型变化是 shell-tui
  **内部 pub 面**，cli 同提交内迁完（三个消费点），无外部消费者。
- zh 缺省渲染**逐字节不变**（各 `Str` zh 面照抄原字面量；`command_desc` zh 面照抄
  原 30 条描述）。
- 本 ADR 属 L2「契约类不可逆面」兼容说明：改动对象是**门禁判据本体**
  （扫描器豁免面 + 基线），按 check-contract-compat L2 要求随本提交落档。

## 门禁

classify（unit,coverage,locale-robust,ci-check,i18n,negative，contract_check=1）；
negative 按其干净树守卫次序「改 → 提交 → 复跑」在提交后复跑；coverage ≥95%。
