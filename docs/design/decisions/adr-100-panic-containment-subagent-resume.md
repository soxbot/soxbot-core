# ADR-100：panic 兜底面（子代理 / 后台交付线程）与 resume 回放诚实终态

- 状态：Accepted（2026-12-28）
- 关联：`fix/panic-containment-subagent-resume`（轻轨）、业主实测「会话停住、现场无报错、退出后 resume 才见」

## 背景

主 Run 路径经 `run_with_guardian_awaiting` 的 `catch_unwind` 兜底，但 `/spawn`、`/send`、
链棒、council、compact 与 intercom（ask/handover/wait）等后台交付线程直接调用运行时
入口、无兜底；全仓又无自定义 panic hook。后果是结构必然的：

- 线程 panic ⇒ 完成事件（`done_tx.send` / `SubagentFinished`）永不到达 ⇒ 状态区永久
  Running、主循环永久等待；
- 默认 panic hook 只写 stderr，而 TUI 运行在备用屏 ⇒ 现场不可见、退出恢复主屏后被清掉；
- `resume` 回放只重建消息 + 工具块、忽略 `runs` 与未配对的 `tool.call.started` ⇒
  中断 Run 无提示、未收尾工具块永久渲染为「执行中」。

本批不新增任何契约面，只收紧既有交付线程与回放面的收口语义。

## 决定

1. **`guardian_run::contain_panic`**：从主轮 `run_round_with_backfill` 抽出的通用兜底，
   `catch_unwind` 把 panic 折成 `Err(TuiPanicContained)`（文案含载荷原文）；正常
   `Ok`/`Err` 逐字节透传。适用判据：调用方需要拿到 `Err` 继续收口（配对 `Finished` /
   发送完成事件 / 释放预算守卫）；纯内存计算不在此列——那里 panic 应暴露为 bug。
2. **交付线程全包**：`runtime::run` 的 `run_delegate_spawn` / `run_delegate_resume` /
   异步 worker、`cli::tui_session` 的 spawn / `/send` / chain / council / compact /
   handoff（两处）/ ask / handover / wait / OAuth 登录线程，全部经 `contain_panic`，
   panic 后仍走原有状态迁移与完成事件发送。主 Run 的 `RunFn` 调用点**不包**——生产
   `RunFn` 已在 `run_with_guardian_awaiting` 内兜底，测试 mock 的 `panic!` 是
   「不得调用」守卫，包了会把守卫吞掉。
3. **`cli::panic_log`（新公开模块 `pub mod panic_log`）**：全局 panic hook 追加写
   `<soxbot_home>/panics/panics.log`（一行 JSON：`ts_ms` / `thread` / `location` /
   `payload`），再委托原 hook。写盘失败静默（hook 不得二次 panic）；不进会话 journal
   （panic 可能发生在会话未打开时）；落盘值仅来自 `PanicHookInfo`，不含环境变量 /
   配置值。`main()` 顶部安装一次。
4. **回放诚实终态**：`TuiDocument::from_journal` 收尾调用
   `mark_unfinished_tools_interrupted`——未配对的 `tool.call.started` 标为失败终态
   （`TuiToolInterrupted`，`duration_ms=0`、无结果），不再渲染为「执行中」。
   `resume_into` 补查 `store.resume().runs`：有 `interrupted` ⇒ 推 `TuiInterruptedResume`
   提示轮数并指明未自动续跑（恢复仍是被动回放，不续跑）。

## 兼容性结论

全部为**行为收紧 / 只增**：

- 无 `.proto` 改动；无 journal 新 kind；无 config 新键；无既有导出变更
  （仅新增 `pub mod panic_log` 与 `pub fn guardian_run::contain_panic` /
  `pub fn TuiDocument::mark_unfinished_tools_interrupted`）。
- 正常 `Ok`/`Err` 路径语义不变（`contain_panic` 透传已由测试钉住）；panic 路径从
  「线程死亡、无收口」变为「`Err` + 既有收口」，对调用方是可观测的改进而非破坏。
- 回放中未收尾工具块从「执行中」变为「已中断」——展示修正，数据面（journal）未动。
- 旧会话 journal 无需迁移：回放判据只看 `tool.call.started` 是否配对 `finished`。

## 门禁

classify-change 机械选择：`unit, coverage, ci-check, i18n` + `contract_check=1`。
