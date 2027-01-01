# Journal 消息 Schema v1（含多模态内容块）

> **Issue**：[#129](https://github.com/soxbot/soxbot-core/issues/129) / [#133](https://github.com/soxbot/soxbot-core/issues/133)（Epic #125）
> ｜**ADR**：[ADR-021](../../design/decisions/adr-021-multimodal-content-blocks.md)（多模态内容块）
> ｜**本文件性质：镜像**，**真相源 = 代码** `crates/core/src/session/model.rs`。
>
> **★与 `messages/` 其他文件的区别**：本仓 `messages/` 下的 **IPC 协议**消息以 `proto/*.proto`
> 为唯一真相源（ADR-005 决策 1）。**本文件不是 IPC 协议消息**，而是**会话 journal（落盘）**
> 的消息记录形态 ⇒ 真相源是 Rust 结构体，本文件是**可读镜像**；两者不一致时**以代码为准**
> 并须修复镜像（`docs/schema/README.md` 第 4 条的 `messages/` 例外**不适用**于本文件）。

## 1. 记录形态

journal 每行一条 `JournalLine`（JSON Lines）。消息行：

| 字段 | 类型 | 说明 |
|------|------|------|
| `seq` | `u32` | 会话内单调序号 |
| `ts_ms` | `i64` | 毫秒时间戳 |
| `role` | `"system" \| "user" \| "assistant" \| "tool"` | 角色 |
| `text` | `string` | **文本投影**（所有文本块的拼接；供旧版本与纯文本路径读取） |
| `blocks` | `MessageBlock[]?` | **保序块数组**；**纯文本行不写该键**（`skip_serializing_if`） |

### 1.1 `MessageBlock`（**保序**：数组顺序 = 模型看到的顺序）

```jsonc
// 文本块
{"kind": "text", "text": "…"}
// 图像块
{"kind": "image", "mime": "image/png", "path": "/abs/path/a.png",
 "data_b64": "…" /* 仅在无 path 时内联 */,
 "sha256": "…", "width": 1024, "height": 768}
```

**落盘形态 = 引用工作区路径 + `sha256`**（默认不内联 base64）；`path` 在落盘前经
`canonicalize` ⇒ **journal 不可跨机器搬运**（ADR-021 §7 已写明这一限制）。
`data_b64` 仅用于**无路径**的内联图像（如程序内构造）。

## 2. 版本与兼容策略

- `CURRENT_SCHEMA_VERSION = 1`：**本扩展为纯增量**，**不加版本号**（ADR-021 §2）。
- **零迁移**：`blocks` 带 `skip_serializing_if` ⇒ **纯文本行字节与 M1a 完全一致**，
  旧 journal 无需迁移即可读。
- **刻意降级可读**：旧版本二进制读**含图**行时**忽略 `blocks`**、只用 `text` ⇒
  **会丢图片但不会报错**（这是有意的向后可读，不是缺陷）。
- 二进制侧**不再依赖隐式序列化**：`ChatMessage` 已移除 `#[derive(Serialize)]` ⇒
  协议形态变更在**编译期** fail-loud，而非运行时静默改变线上格式。

## 3. fail-loud 三面（不静默）

| 面 | 触发 | 行为 |
|----|------|------|
| 落盘前 | 内存图像字节 ≠ 引用文件字节（`sha256` 不符） | `ImageRefUnavailable`，**拒绝落盘** |
| 读取时 | `sha256` 与文件不符 | fail-loud（不静默用坏图） |
| 读取时 | 引用文件缺失/不可读 | fail-loud（不静默丢图） |

依据：ADR-021 §7。

## 3.1 事件记录（非消息：`append_event` 行）

journal 里除消息行外还有**事件行**（`kind` + `payload`）。工具事件的口径由
[Epic #136](https://github.com/soxbot/soxbot-core/issues/136) **TUI-1** 固化——**「harness」判据**：
事件面必须带够数据，让 TUI 能显示「这个工具动了哪些文件」，而不只是「成功/失败」。

| `kind` | `payload` 字段 | 语义 |
| --- | --- | --- |
| `tool.call.started` | `name` / **`args`** | **入参 = 模型给的原始 JSON**（不 reinterpret、不裁剪） |
| `tool.call.finished` | `name` / `ok` / **`summary`** / **`duration_ms`** | `summary` = 结果**正文**（成功 = 工具输出；失败 = 错误文本），上限 **1 MiB**（`TOOL_EVENT_TEXT_LIMIT_BYTES`，超限**显式截断并标注**，不静默丢）；`duration_ms` = 核心测量的墙钟毫秒 |

**为什么这是唯一持久记录**：本仓**不**把工具结果写进消息史（见 §4 的会话记忆口径），
回放/审计要靠这两条事件。

**兼容性**：**纯增量**（新增字段；旧 journal 无这些键 ⇒ 读取方按缺省处理，不迁移、不加版本号）。

## 4. 与其他面的关系

- **协议层块形态**：见 `crates/core/src/provider/client.rs`（`ContentBlock` / `ImageBlock`）
  与 ADR-021；**两类 provider 的线上编码**分别见同文件 `openai_content` / `anthropic_content`。
- **输入路径与体积约束**：见 [cli-surface.md §6](../../design/product/cli-surface.md) 与
  [config/images.md](../config/images.md)。
- **交付契约的产物表述**：见 [core-usage.md](../../design/product/core-usage.md)（产物 ≠ 输入）。
- **会话记忆口径（[#128](https://github.com/soxbot/soxbot-core/issues/128) 裁定 (a)）**：
  `assistant` 消息 = **本轮模型原文**（多轮 = 各轮正文按序拼接；[`RunOnceOutcome::model_text`]）。
  交付契约是 **stdout 展示层**产物，**不落 journal** —— 落进去会让模型在续跑时看到
  「自己上一轮说过 `── 交付契约 ── ① 结论：…`」这种**伪记忆**。
  **模型无正文时**（失败 / 取消 / 纯工具轮）契约是**唯一**的说明载体 ⇒ 落 **`system`** 消息并带
  `[运行结论]` 前缀：失败原因**不丢**，且**不冒充**模型所言（`system` ≠ `assistant`）。
  落盘单一真源：`crates/runtime/src/run.rs::persist_turn`。
