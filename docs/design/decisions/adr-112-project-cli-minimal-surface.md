# ADR-112：Project Harness 最小 CLI 表面——`soxbot project [status|policy]`（#229 T10）

- 状态：已采纳
- 日期：2026-12-29
- 任务：#229 T10（依赖 T5、T6、T9）
- 前置：ADR-103（领域模型）、ADR-108（通知策略）、ADR-109（context provenance）、
  ADR-110（Project Memory）、ADR-111（Session 归属与策略继承）
- 落地：`crates/cli/src/args.rs`（`Command::Project` / `ProjectAction`）、
  `crates/cli/src/main.rs`（`cmd_project`）、`crates/cli/src/help.rs`（子命令表）、
  `crates/core/src/i18n/messages.rs`（`HelpSubProjectDesc` 三语）、
  `crates/cli/tests/data/help-zh.golden`（同步新增一行）
- 轨道：轻轨

## 1. 决定

T10 的产出是「CLI/TUI 最小表面与 tracer bullet：创建/选择 Project、查看 Thread 状态、
最小汇报与诊断；**不扩成 GUI 管理器**」。本 ADR 只落**最小的一条**：一个**只读**诊断
子命令，把 T3–T9 判定层的判据与默认阈值打印出来。

```text
soxbot project [status|policy]
```

- `status`（默认）：Project Harness 判定层现状总览——Turn 六终态、Wake 三类的
  Time Limit 下限、通知三类与在场阈值、context 六类来源的注入次序、Memory 的两条
  阈值与七态、Session 归属的角色与策略层序；
- `policy`：`PolicyStack::default()` 的 `resolve_policy` 结果（`EffectivePolicy::view()`
  ——四项各带来源层，AC-8）＋ `ApprovalPolicy` 的严格度全序；
- `project --help`：子命令帮助（走既有 `help::subcommand` 机制）；
- 未知子动作 / 多余参数 ⇒ `ArgsError::UnknownFlag`（exit 2，fail-closed）。

## 2. 为什么只有这一条

- **只读**：不写盘、不建库、不创建 Project——判定层（T3–T9）都还没有落盘面，
  现在做「创建 Project」只能造出无处安放的内存状态（ADR-103 §6：存储格式未定）。
- **不扩成管理器**：文章明确说不要 GUI Project 管理器；本子命令是「诊断面」不是
  「管理面」。
- **接上既有机制**：参数解析（`args.rs`）、帮助（`help.rs` + i18n `Key`）、
  子命令帮助主题映射三处都走既有路径，不新增机制。

## 3. i18n 与 golden

- 新增 `Key::HelpSubProjectDesc`（zh / en / ja 三语）——子命令描述是**用户可见文案**，
  必须走文案表（i18n 门禁：硬编码中文界面文案棘轮不得上行）。
- **诊断输出本身用稳定的英文机器可读键**（`[turn]` / `[notify]` / `[context]` …），
  与 `doctor` 的检查行同口径——诊断面不做 i18n，翻译了反而破坏可 grep 性。
- `crates/cli/tests/data/help-zh.golden`（AC-10 冻结快照）**同步新增一行**：新增子命令
  必然改变总览帮助，与既有先例一致（`onboard` / `dream` / `auth` 都改过该文件）。
  差异实测只有两处：新增的 `project` 行、以及版本行（测试动态替换版本前缀）。

## 4. 未做（诚实边界）

- **创建 / 选择 Project**：无存储面，做不了。
- **查看 Thread 状态**：T3–T5 的 `ThreadRecord` / `TurnRecord` / `WakeRecord` 只在内存，
  没有持久化；本子命令不伪造 Thread 列表。
- **TUI 斜杠命令**：`/project` 未加（`shell-tui::slash` 的命令表是单一真源，
  加一条要同步 `strs` 三语与候选表；留给后续 TUI 批）。
- **`/view-prompt` 接线**：T7 的 `plan_context` / `view_matches_assembly` 仍未被
  TUI 的 `/view-prompt` 消费（ADR-109 §7 登记的未接面）。
- **T5/T6 判定接线**：`WakeRecord` 生成、`sweep_wait::Escalate` → `classify` 仍未接。

## 5. 测试

- `args.rs`：`project` 默认 status、`project status`、`project policy`、
  `project bogus` ⇒ `UnknownFlag`、`project status extra` ⇒ `UnknownFlag`、
  `project --help` ⇒ `Help { topic: Some("project") }`（6 条断言）。
- `help.rs`：既有 `subcommand_lookup_matrix` / `zh_output_is_frozen` /
  `every_parser_flag_is_present_in_all_three_languages` 在 golden 同步后全绿。
- 实跑（本机 debug 二进制）：
  `soxbot project status` rc=0、`soxbot project policy` rc=0、
  `soxbot project bogus` rc=2、`soxbot project status extra` rc=2。
