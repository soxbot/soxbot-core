# ADR-013：UI 实现策略——各平台原生（放弃共享 UI 框架）

- 状态：`accepted`（**桌面部分被 [adr-042](adr-042-desktop-gui-unified-gpui.md) 取代**——桌面 GUI 统一 gpui；本 ADR 的移动端部分（iOS/Android 原生）与流程教训条款继续有效）
- 日期：2026-09-12
- 关联：adr-001、adr-006（据本 ADR 修订）、adr-008、adr-012、adr-042（取代本 ADR 桌面部分）
- 取代：adr-007

## 背景

1. **业主原始设计**：GUI 由各平台原生语言实现——macOS/iOS 用 Swift，Windows 用 WinUI，Android 用 Kotlin，Linux 用 GTK。
2. **S0 讨论中主 Agent 提出替代方案**：以"4 份 UI = 4 倍迭代成本"为由，建议改为"原生外壳 + 共享 UI 控件"（L3 共享一份），并推荐 Compose Multiplatform（次选 Flutter）。业主在**一次 5 问批量确认中**以"好"表示同意，ADR-006/ADR-007 依此建立。
3. **业主随后指出关键缺陷**：共享 UI 框架**必须在用户机器上内嵌运行时，且采用自绘控件**，与"原生 UI 的丝滑与体验"这一产品目标**本质对立**。

核实事实（官方来源）：

| 方案 | 额外运行时 | 控件 |
|------|------------|------|
| Compose Multiplatform（桌面） | **必须内嵌 JDK**（`jpackage` 打包；官方原文："To eliminate the need for users to install a Java runtime, one is packaged with your applications"） | Skia **自绘** |
| Flutter | 内嵌 Dart VM + 引擎 | Impeller / Skia **自绘** |

1. **附带发现（重要）**：SP7（中文 IME 高风险）**是共享 UI 方案自身引入的风险**——使用原生控件时文本输入由系统负责，IME、候选框定位、无障碍、滚动惯性、字体回退基本不成为风险项。即：**该建议制造了它自己要去验证的风险**，而这一点在当时的论证中未被披露。

## 决策

> **UI 层各平台原生实现（4 份）；引擎与预览渲染共享（1 份）。**

| 平台 | 技术栈 | 用户侧额外运行时 |
| ------ | -------- | ------------------ |
| macOS / iOS | Swift + SwiftUI / AppKit | 无 |
| Windows | WinUI 3（**self-contained 部署**：依赖随应用携带，消除单独安装运行时的需要） | 无 |
| Linux | **GTK4 + libadwaita（Rust + gtk4-rs）** | GTK 为系统级共享库（发行版自带 / Flatpak 打包） |
| Android | Kotlin + Jetpack Compose（平台官方 UI 工具包） | 无（ART 为系统自带） |
| TUI / CLI | Rust | 无 |

## 理由

1. **产品目标优先**：业主明确要求原生丝滑与体验；内嵌运行时 + 自绘控件与之本质冲突。
2. **风险消除**：原生控件使 IME / 无障碍 / 滚动惯性 / 字体回退 / 系统集成**零风险**（SP7 不再是风险项）。
3. **包体最小**：无 JVM / Dart 运行时。
4. **与平台 GPU 栈直接协同**（Metal / DirectX），媒体预览可达最佳丝滑度。
5. **Linux 采用 gtk4-rs**：Rust 同时覆盖 TUI 与 Linux UI，UI 代码库 5→4、语言数 5→4（Rust / Swift / C# / Kotlin）。

## 后果

### 正面

- 原生观感、系统集成与性能最优；包体最小。
- 平台细节（IME、无障碍、菜单、滚动、字体回退）由系统负责，不成为自研风险。
- 与 adr-001 不冲突：UI 是薄视图，core 与媒体引擎仍是 Rust。

### 负面（**业主已明确接受**）

- **UI 代码库 4 份；Studio 视图（产品灵魂与迭代热点）需实现 4 次**——这是本决策的**主要代价**。
- 4 端行为一致性必须靠**规格与测试**保证，而非代码共享。
- 发布工程 4 套：macOS（签名 + 公证）、Windows（签名 + self-contained 打包）、Linux（Flatpak / 发行版）、Android（商店）；更新机制各不相同。
- 平台能力差异（拖拽、快捷键惯例、无障碍 API、菜单模型）需逐平台处理。

### 缓解措施（与本决策叠加，不冲突）

1. **非视觉逻辑跨平台共享**：协议客户端、视图模型、状态机由 protobuf codegen 生成各语言绑定（adr-005），使 4 个 UI 退化为**薄视图**。
2. **媒体引擎仍为一份 Rust**（adr-006 的 L1）；预览渲染路径待定（L2，见 [Issue #2](https://github.com/soxbot/soxbot-core/issues/2)）。
3. **行为契约共享、视觉各自实现**：交互与布局规格写入 `docs/design/`，作为 4 端一致性依据。
4. **分批平台**：macOS → Windows → Linux → Android（adr-012）。

## 替代方案

| 方案 | 未采纳原因 |
| ------ | ------------ |
| Compose Multiplatform | 需内嵌 JDK、自绘控件，与"原生"对立（见 [adr-007](adr-007-shared-ui-framework.md)，已否决） |
| Flutter | 内嵌 Dart VM + 自绘引擎；且桌面端无官方多窗口支持 |
| Qt 6 | 引入 C++ 栈（与 adr-001 冲突）；非系统原生控件（自绘 + 原生混合） |
| Web / Electron | 运行时更重、性能与系统集成最差 |

## 待验证

- **L2 预览渲染路径**（平台原生媒体栈 vs Rust+wgpu 合成）→ [Issue #2](https://github.com/soxbot/soxbot-core/issues/2)
- 4 端 UI 一致性验证方法（行为契约测试 + 截图基线）

## 流程教训（记录以免重复）

**重大技术栈决策不得作为"批量技术问题中的一项"取得同意。**

本决策的第一版（共享 UI 框架）是在一次 5 问批量确认中以"好"通过的，业主事后并不记得该决定——说明**同意的"分量"与决策的"分量"不匹配**，且建议者把"迭代成本"这一目标，未加声明地替换了业主的"原生体验"目标。

此后规则：凡涉及**技术栈替换**、**产品目标取舍**、**引入常驻运行时/平台依赖**的决策，一律**单独成文**（独立 ADR 提案 + 明确选项 + 各选项代价与后果），不得夹带在问题清单中；建议者必须显式说明"该建议改变了什么、代价是什么、引入了哪些新风险"。
