# ADR-021：多模态内容块（图像作为模型输入）

- 状态：`proposed`（待业主批准）
- 日期：2026-10-05
- 关联：Epic #125（多模态输入）、#129（MM-1 本 ADR 的载体）、#130（MM-2 provider 编码）、#131（MM-3 DEC 层）
- 关联既有决策：ADR-005（Shell 契约协议，**本 ADR 纠正其被误用的范围**）、ADR-011（存储 / 离线 / 预算）、ADR-017（外部依赖纪律）、ADR-018 / ADR-019（net）

## 背景

soxbot 此前**完全没有图片输入**：模型只能处理「纯文本 + 路径」。这也是 pi 日常刚需面的显性缺口。

Epic #125 §2 原写「**In scope**：`protocol` 消息块扩展」。实施 #129 时**实测发现该层放错了**：

| 层 | 事实 | 位置 |
| --- | --- | --- |
| **模型面（真正承载模型输入的层）** | `ChatMessage.content: String` —— **纯字符串**，仓库内 47 处使用 | `crates/core/src/provider/client.rs:35`（改动前） |
| 会话落盘面 | `MessageRecord.text: String`（字段注释已写「多模态走 schema 版本演进」） | `crates/core/src/session/model.rs:172` |
| Epic 指的那层 | `SessionMessageDelta{ string text = 4 }` —— 是 **daemon ↔ shell 的线协议**，且 daemon 侧**自述未实现** | `proto/soxbot/v1/server.proto:43` |

**把图像块加进 `crates/protocol`，模型一张图也看不到。** `crates/protocol` 自己的模块文档即声明它是
「Shell 契约协议（IDL / 帧编解码 / 版本协商）」且「**protocol 无内部依赖**——协议层不得依赖实现层」。

另：ADR-005 的「Shell 契约」管的是**客户端 ↔ 守护进程**的线上契约；**模型侧消息形态不在其管辖内**。
本 ADR 把这个边界写死，防止后续再把两层混为一谈。

## 决策

### 1. 层归属：模型侧消息形态由 `crates/core` 持有

图像承载落在 `crates/core/src/provider/client.rs`：

- 新增 `ImageBlock`（`mime` / `data` / `width` / `height` / `sha256`）；
- 新增 `ContentBlock`（`Text { text }` | `Image(ImageBlock)`）；
- `ChatMessage.content: String` → **`blocks: Vec<ContentBlock>`**。

`crates/protocol` 的 `SessionMessageDelta` 块化**后置到 MM-5（TUI 图片呈现）**——只有 shell 线
需要带图时才需要它，**不阻塞 Epic #125 的 AC-1～AC-8**（Epic 已声明 MM-5 不做也全绿）。

### 2. **块序即语义**：保序，不拆双字段

`blocks` 是**唯一真源**，文本与图像的交错顺序 = 模型看到的顺序。**明确否决**「`content: String` +
`images: Vec<_>` 双字段」方案——双字段无法表达「文本 / 图 / 文本」，会在 MM-2 的保序 AC 上返工。

### 3. 兼容视图：既有读点零改动语义

为不让 40+ 处读点全量改写，`ChatMessage` 提供三个文本视图：

| 方法 | 语义 | 用途 |
| --- | --- | --- |
| `text_ref()` | **首块**文本（无文本块 ⇒ `""`），零分配 | 既有读点的兼容视图（行为与旧 `content` 等价） |
| `text()` | 全部文本块 `\n` 拼接 | 展示 / token 估算 |
| `text_cow()` | 单文本块 ⇒ **借用零分配**；多块 ⇒ 拼接 | 编码层（保证纯文本路径**逐字节不变**） |

### 4. 线上形态：**纯文本路径逐字节不变**，多模态走块数组

| provider | 无图 | 含图 |
| --- | --- | --- |
| `openai-completions` | `content` = **字符串**（原形态） | `content` = 部件数组：`{"type":"text","text":…}` / `{"type":"image_url","image_url":{"url":"data:<mime>;base64,…"}}` |
| `anthropic-messages` | `content` = **字符串** | `content` = 块数组：`{"type":"text"}` / `{"type":"image","source":{"type":"base64","media_type":…,"data":…}}` |

实现手段：serde `#[serde(untagged)]` 双态枚举（`OpenAiContent` / `AnthropicContent`）+ `Cow<str>`
⇒ 纯文本路径**不发生任何新分配**，既有 wire 字节断言全绿。

**不静默丢内容**：工具结果（`tool_result`）携带图像时，文本与图像**都**保留（有负向断言钉死）。

### 5. 契约版本：**不新增协议版本号**，靠编译期 fail-loud

`ChatMessage` **移除 `#[derive(Serialize)]`**。理由：

- 该类型是**模型层类型**，其 wire 形态由 `WireMessage*` 各自持有——序列化**不是契约**；
- 去掉 derive 后，任何对 `ChatMessage` 的隐式序列化依赖（例如某个 shell 通路顺手 `to_value` 了它）
  **编译期即失败**，而不是「悄悄换掉线上形态」。这比「加版本号 + 运行时探测」更早、更硬。

若将来 shell 线（`protocol`）确需承载图像，那属 `SessionMessageDelta` 的演进，**另按 ADR-005 的版本
策略处理**（本 ADR 不越界决定）。

### 6. 依赖：**零新增依赖**

base64 编码**自实现 16 行**（标准字母表 + padding），对照 **RFC 4648 §10 公开测试向量**做断言。
理由：为「一个纯函数」引 `base64` crate 不划算；也避开 ADR-017 的依赖审批面。
**尺寸解析与降采样**（MM-3 的 DEC 层）可能需要 `image` crate ⇒ **那属 MM-3，须业主批准后引入**，
本 ADR 不预批。

### 7. 落盘形态：**引用工作区路径 + sha256**（定稿，实现待 #129 收尾）

| 形态 | 优点 | 代价 |
| --- | --- | --- |
| 内联 base64 | 自包含、可离线复现 | 会话文件随图膨胀（5 MiB 图 → ~6.7 MiB base64） |
| **引用路径 + sha256** ✅ | 会话文件不膨胀 | 原文件被改 / 删 ⇒ 历史不可复现 |

选「引用 + sha256」，并配套 **fail-loud**：

- 回放时校验 `sha256`；**不符 ⇒ 明确报错**（不得静默当作「记得这张图」）；
- 引用文件**缺失 ⇒ 明确报错**。

与 ADR-011（存储 / 离线 / 预算）一致：会话文件不因图片线性膨胀。

### 8. 与 Issue #2 的边界（沿用 Epic §4.1 第 5 条）

本 ADR 管的是**模型输入**（图片进上下文）；[#2](https://github.com/soxbot/soxbot-core/issues/2) 是
**媒体预览渲染**（人看到画面）。两者**不共用实现**。

## 后果

### 正面

- 图片能真正送达模型（不再是「加了个没人读的块」）；
- 纯文本路径**零回归**（既有 wire 断言 + 341 项 lib 测试全绿）；
- 无新增依赖、无新增协议版本面。

### 代价与风险

- `ChatMessage` 是**公开类型**，字段变更影响面大（47 处使用）——已用 `text_ref()` 收敛，且
  **删掉 `Serialize` 让破坏性依赖在编译期暴露**；
- 「引用 + sha256」使会话回放**依赖工作区文件仍在**——用 fail-loud 兜底，而非静默降级；
- MM-3 的 `image` crate 依赖仍待业主批准（本 ADR 不预批）。

## 未决 / 后续

1. **#129 收尾**：`MessageRecord` 的落盘与 `load_messages` 还原（§7 形态的实现与负向断言）；
2. **#130**：两类 provider 编码的**字节形态快照**（本 ADR 已定形态，快照测试在 #130 补全）;
3. **#131**：DEC 层（魔数嗅探 / 上限 / 降采样）——**含 `image` crate 依赖审批**；
4. **MM-5**：`SessionMessageDelta` 块化（shell 线）+ TUI 呈现，后置。
