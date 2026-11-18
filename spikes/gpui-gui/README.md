# spike(gpui-gui) — GUI 策略 C 路线：disposable gpui spike

> **disposable 纪律**：不入 workspace（本 crate 自带 `[workspace]` 空表隔离）、不动 ADR-013、
> 结论栏由业主实测后填写；**不得**据本 spike 直接改 GUI 策略——若结论支持 gpui，
> 须按 ADR-013 流程教训立独立 ADR 提案由业主单独批准。

## 背景

ADR-013（accepted）钉死桌面 GUI = 各平台原生 4 份（Swift / WinUI 3 / GTK4 / Compose）。
gpui 调研（2026-11-13 会话）结论：gpui 与 ADR-007 被否决的 CMP/Flutter 不同——纯 Rust 零运行时；
但仍违「原生控件」核心，且 pre-1.0（crates.io `0.2.2`）、无 iOS/Android。业主裁定选项 C：
先做 disposable spike 实测三件事，拿到实测结论再决定是否立项 ADR。

## 测什么 / 怎么测（三件事）

| # | 验证面 | 操作 | 观察点 |
| --- | --- | --- | --- |
| V1 | **自绘时间线**（GPU/交互密度） | 主窗口：4 轨时间线，轨道上**拖拽**片段、拖右缘调长度、点选 | 拖拽跟手性（vsync 级不滞后）、选区高亮瞬时性；对照 Premiere/AE 的手感预期 |
| V2 | **独立预览窗** | 菜单 File → New Preview Window（或 ⌘N）开第二窗：黑色画布 + 居中动画（gpui `Animation`），两窗独立事件循环 | 两窗各自响应不互卡；关闭一窗另一窗存活 |
| V3 | **中文 IME** | 任一窗口底部输入框：切中文输入法，输入 `soxbot 音视频时间线` 等混合串，**确认候选词上屏**、删除、再输入英文 | 组合中（下划线/高亮的 preedit）显示位置正确；候选确认后无丢字/重复；回车后文本入日志行 |

**跑法**：`cd spikes/gpui-gui && cargo run`（首次拉依赖编译 ~1-2 分钟）。

**环境前置（坑记）**：gpui 的 build.rs 要调 `xcrun` 编译 Metal shader；本机 `xcode-select` 指向
CommandLineTools（**其中无 metal 编译器**），首次编译报
`xcrun: error: unable to find utility "metal"`。解法（二选一）：
`export DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer` 后再跑（已验证可定位），
或 `sudo xcode-select -s /Applications/Xcode.app` 全局切换。

## 已知边界（非本次验证目标）

- 仅 macOS（本机 26.6.2 / rustc 1.96.0）；Windows/Linux 未测。
- 无障碍（VoiceOver）、打包体积、冷启动：ADR 提案阶段再测。
- 时间线是**假数据**（静态片段数组 + 拖拽 state），不接媒体引擎（#2 与本 spike 解耦）。

## 结论栏（业主实测 2026-11-13 回填）

| # | 验证面 | 结论（通过/有保留/不通过） | 备注 |
| --- | --- | --- | --- |
| V1 | 时间线拖拽手感 | **通过** | 业主实测；发现命中偏移缺陷（窗口坐标 vs 容器局部坐标直接比对），修复 `8872719` 后复测通过 |
| V2 | 双窗独立性 | **通过** | ⌘N 双窗独立响应、关一窗另一窗存活 |
| V3 | 中文 IME | **通过** | preedit 下划线 + 候选确认无丢字/重复 |

**下一步分流**（预登记）：三条全过/基本过 → 立项独立 ADR 提案；任一「不通过」→ 维持 ADR-013，
本 spike 归档记录「已评估未采纳」。

**分流执行结果**：三条全过 → 已立项 [ADR-042](../../docs/design/decisions/adr-042-desktop-gui-unified-gpui.md)
（accepted，桌面 GUI 统一 gpui；移动端维持原生）。本 spike 履行完使命，按 disposable 纪律保留为证据，不再演进。
