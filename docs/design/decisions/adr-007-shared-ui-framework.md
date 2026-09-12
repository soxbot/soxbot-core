# ADR-007：共享 UI 框架选型（Compose Multiplatform vs Flutter）

- 状态：**`rejected`**（被 [adr-013](adr-013-ui-strategy-native-per-platform.md) 取代；保留全文作为决策记录）
- 日期：2026-09-12（**同日否决**）
- 关联：adr-006、adr-012、adr-002、adr-013

## 否决结论（2026-09-12）

本 ADR 的前提是「**L3 UI 控件共享一份**」。该前提已被 [adr-013](adr-013-ui-strategy-native-per-platform.md) 推翻：业主明确要求**原生 UI 的丝滑与体验**，而两个候选方案**都必须在用户机器上内嵌运行时、且均采用自绘控件**，与「原生」本质对立。

| 方案 | 额外运行时 | 控件 |
|------|------------|------|
| Compose Multiplatform（桌面） | **必须内嵌 JDK**（jpackage） | Skia 自绘 |
| Flutter | 内嵌 Dart VM + 引擎 | Impeller / Skia 自绘 |

因此本 ADR **作废**（`rejected`），三枚 spike（SP6/SP7）也随之取消或转化（见 adr-012 修订记录）。

> **但以下全部对比与事实予以保留，不删除。** 它记录了「为什么最终没有选择跨平台共享 UI」，并且其中关于**多窗口、系统集成、IME、包体、语言数量、生态与招聘**的事实差异，在将来评估其他跨平台方案（例如某个 Studio 的 Web 版、或远程渲染方案）时仍然有效。
>
> 另需记录一条教训：SP7（中文 IME 高风险）**是本方案自身引入的**——原生控件下 IME 由系统负责，基本不成为风险项。建议者当时未披露这一因果关系（见 adr-013「流程教训」）。

## 背景

adr-006 决定 L3（UI 控件）共享、L4（外壳）原生。此处需选定 L3 的框架。

两个候选（已核实官方事实）：

| 事实 | 内容 |
|------|------|
| Compose Multiplatform（CMP） | 桌面端**只有 JVM 目标**（Kotlin/Native 桌面不支持），应用即 JVM 应用，`jpackage` 打包并内嵌 JRE；稳定性矩阵中 Android/iOS/Desktop(JVM)/Server(JVM) 均 **Stable**；提供**一等**桌面 API（多 `Window`、菜单栏、托盘、通知、上下文菜单、滚动条、工具提示） |
| Flutter | 桌面支持 Windows/macOS/Linux + 插件体系；官方支持 **add-to-app**（`FlutterViewController` 嵌入 NSWindow、原生 runner 承载 Flutter view）；官方桌面文档**未提及多窗口** |

**关键前提**：由于 adr-002 已决定 core 走 daemon + IPC，**"是否需要 FFI"这一差异已被抹平**——两个框架都只需 IPC。

## 决策（**已否决**，仅存档）

**建议采用 Compose Multiplatform 作为 L3 共享 UI 框架**，条件是 SP6（打包与冷启动）与 SP7（CJK IME 与文本渲染）两项 spike 通过。若其中任一不通过，则改选 Flutter（或对编辑视图回退原生外壳）。

## 对比（按对本产品的决定性排序）

| 维度 | Compose MP | Flutter | 影响 |
| ------ | ----------- | --------- | ------ |
| **多窗口** | ✅ 一等支持（多 `Window`、窗口状态、托盘隐藏） | ❌ 无官方支持（长期 open issue，社区包限制多） | **最关键**：独立全屏预览窗、第二屏播放、可拖出面板 |
| 系统集成（一方 API） | ✅ 官方 desktop-only API 齐全 | ⚠️ 需插件拼装 | 决定 L4 工作量 |
| 文本输入（CJK IME）与渲染 | ⚠️ 桌面自绘框架经典坑，**必须 spike** | ⚠️ 同类风险，**必须 spike** | 中文输入为刚需，失败即方案作废 |
| 桌面 shell 形态 | Kotlin/JVM 应用（内嵌 JRE） | **原生 shell**（Swift/C++）承载 Flutter view | 与"原生外壳"原意的契合度 |
| 语言栈 | Rust + Kotlin = **2 种** | Rust + Dart + Swift/C++ = **3–4 种** | 长期维护与招聘 |
| 包体 | 较大（需 jlink 裁剪，须**手动配模块**，有"打包后缺类"案例） | 较小（~40–60MB） | SP6 验证 |
| 冷启动 | 需 AppCDS 优化 | 较快 | SP6 验证 |
| 复杂桌面 UI 背书 | ✅ JetBrains 自家 IDE | ⚠️ 桌面优先级历史上低于移动端 | 时间线类 UI 风险 |
| 平台覆盖 | 五端 Stable；web 为 Beta | 五端 Stable；**web 成熟** | 若需浏览器端则 Flutter 更优 |
| 生态与招聘 | Kotlin/JVM 生态；招人池较小 | **生态最大、招人最容易** | 团队扩张速度 |
| 测试能力 | Compose UI test + 多平台截图测试 | widget test + golden test + integration_test 成熟 | 与测试门禁的配合度 |
| 许可 | Apache-2.0 | BSD-3 | 均无阻碍 |

## 理由（为何建议 CMP）

1. **多窗口是 Studio 的硬需求**，而这是 Flutter 桌面端的真实短板。
2. **桌面是 CMP 的最强项**，而本产品**桌面优先**——正好打在强项上、避开弱势（Flutter 强在移动与 web）。
3. **两种语言**（Rust + Kotlin）对长期维护是实质优势；Android 复用最彻底。
4. 原生外壳保真度的损失，可用 JNI/JNA 薄桥接（文件对话框、拖拽、Quick Look、Dock 进度、通知）加 Compose 桌面 API 补回大部分。
5. 与"投递 5 个 GUI"目标契合：**1 份 UI + 少量平台桥接**。

## 后果

### 正面（若选 CMP）

- UI 代码库从 5 份收敛为 1 份；语言从 3–4 种收敛为 2 种。
- 多窗口、菜单栏、托盘、通知等桌面能力由框架一方提供。
- Android 端复用最彻底（同 UI 代码）。

### 负面（需接受）

- **放弃"每平台原生外壳"**：桌面 shell 变为 Kotlin/JVM + JNI 桥接，观感与系统细节需额外打磨。
- 包体增大、冷启动需优化（SP6）。
- JVM 打包需手动配置 jlink 模块，存在"打包后运行时缺类"的踩坑历史。
- 若后续需要浏览器（web）端，CMP 的 wasm 目标仍为 Beta。

## 替代方案

| 方案 | 未采纳（或备选）原因 |
| ------ | ---------------------- |
| Flutter | **备选方案**。优势：保留原生外壳、包体小、冷启动快、生态与招聘最佳。劣势：**无官方多窗口**、语言更多 |
| Qt 6 | 需引入 C++ 栈，与 adr-001 冲突 |
| 纯原生（SwiftUI / WinUI / GTK） | 仅为 L4 外壳语言；若用于 L3 则 UI 复制 N 份，违背 adr-006 |
| egui / iced（纯 Rust） | 适合开发者工具，不适合消费级产品审美与精细交互（时间线、IME、无障碍） |

## 待验证（门禁）

| Spike | 通过标准 | 不通过的处理 |
|-------|----------|--------------|
| SP7 CJK IME/文本渲染 | 中文输入法组合、候选框定位、字体回退、HiDPI 显示可接受 | 改选 Flutter；若均不可接受则编辑视图回退原生外壳 |
| SP6 打包与冷启动 | jlink 裁剪后包体可接受；到可交互 < 1.5s；签名/公证跑通 | 改选 Flutter |

> **状态说明（已失效）**：本条已被 adr-013 取代——本 ADR 整体 `rejected`。
