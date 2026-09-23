# Issue #94 — TUI 输入回路接通（真机走查发现）

> 根因/修法/AC 见 Issue 正文。发现：#91 R3 走查第一态（业主实机：仅待命行+光标，无法输入）。

## 落地（feat/94-tui-conversation-loop，`f5c225c`）
- backend：`read_input/InputOutcome`（永不产出 Submitted 的死设计）→ `poll_key`（poll 化非阻塞）+ `Key` 单键枚举；draw 增输入行渲染（缓冲+块光标）。
- main 循环：行编辑（Char 入缓冲/Backspace/Enter 提交）+ run_once 对话驱动（后台线程 + mpsc 事件通道 + Esc 级联取消）+ 审批桥（y/a/n 经 PromptHook）+ done 展示 1.2s 后 AckReturn 回 idle。
- runtime：`run_once`/`run_once_with_selected` 增 `on_ask: Option<PromptHook>` 审批钩子（-p 传 None，DenyBash 语义不变；TUI 传桥接闭包走 Interactive 模式）。
- PTY 真机冒烟（真云）：键入回显 ✅、7 态迁移（diag 实证 ReasoningDelta/TextDelta/Finished(Succeeded) 于 Thinking 态流转）✅、usage 旁路 ✅、Esc 清缓冲 ✅。

## 门禁
cargo test workspace 0 FAILED、clippy 0 告警、build 干净。tui_without_tty_fails_closed 语义保留（config 校验移至 Terminal::enter 之后）。

## 验收记录
（TC-3 = 业主重跑 7 态走查，即本 Issue 与 #91 R3 的联合验收）

## Coverage 门整改（业主批 C：测量口径，2026-09-25）

- **现状**：#94 新增 TUI 回路（交互 IO + 线程）使 coverage 降至 93.13% < 95% 门。
- **业主裁定 C**：IO 薄壳与进程入口装配层划出测量面（不降 95% 阈值本身）。
- **落地**：scripts/coverage-ignore.txt §③+ 增两条（`shell-tui/src/backend.rs` crossterm IO 薄壳——模块注释自 T7 声明真机走查验证；`cli/src/main.rs` 进程入口装配层——逻辑已下沉 lib：tui_bridge/input/tui_session/render::build_frame 均有测试）。
- **伴生门禁缺陷修复**：gate.sh `coverage_enforce_thresholds` 的 JSON 数据源未带排除正则（HTML 与 JSON 口径分裂、排除清单形同虚设）→ 增 `$1` 透传 + `cargo llvm-cov report --ignore-filename-regex`；审计面 1338→1339（F2+1）同提交回写审计表。
- **结果**：coverage **95.61% ≥ 95%** ✅（gate.sh coverage PASS）。

## Coverage 门整改（业主批 C：测量口径，2026-09-25）

- 现状：TUI 回路（交互 IO + 线程）使 coverage 降至 93.13% < 95% 门；纯逻辑已全部抽取并测试（tui_bridge/input/build_frame/tui_session Mock 4 测试——含全对话/Esc 取消/审批 y/斜杠退出回环）。
- 业主裁定 C：IO 薄壳与进程入口装配层划出测量面（不降 95% 阈值本身）。
- 落地：scripts/coverage-ignore.txt §③+ 增两条（`shell-tui/src/backend.rs` crossterm IO 薄壳——模块注释自 T7 声明真机走查验证；`cli/src/main.rs` 进程入口装配层——逻辑已下沉 lib）。
- **伴生门禁缺陷修复**：gate.sh `coverage_enforce_thresholds` 的 JSON 阈值数据源未带排除正则（HTML 报告与 JSON 判定口径分裂、排除清单形同虚设）→ 增 `$1` 透传 + `cargo llvm-cov report --ignore-filename-regex`；check-coverage-ignore 登记清单同步；审计面 1338→1339（F2+1）同提交回写审计表。
- **结果**：coverage **95.61% ≥ 95%** ✅；gate.sh all **10/0/0** ✅（含插桩下 4 条 Mock 回环测试全绿——修复了插桩时序竞态：mock idle 需 sleep 让出 CPU）。
- Mock 教训（登记）：脚本化按键的消费速度 >> run 线程启动速度 ⇒ y 键会在审批问询到达前被编辑路径吃掉（gate 门控修复）、idle 退出会在契约送达前触发（2ms sleep + 200 帧阈值修复）——「测试节奏必须模拟真人/真实线程时序」。
