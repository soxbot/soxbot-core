# 配置 Schema：图像输入（`images` / 每模型覆盖）

> **Issue**：[#131](https://github.com/soxbot/soxbot-core/issues/131) / [#133](https://github.com/soxbot/soxbot-core/issues/133)（Epic #125）
> ｜**ADR**：[ADR-017 §8](../../design/decisions/adr-017-external-deps-and-search-provider.md)、
> [ADR-021](../../design/decisions/adr-021-multimodal-content-blocks.md)
> ｜**真相源 = 代码**（本文件为镜像；数字与开关以代码常量为准）。

## 1. 开关（三级解析：**每模型 > 全局 > 缺省**）

| 层级 | 位置 | 键 | 类型 | 缺省 |
|------|------|----|------|------|
| 全局 | `~/.soxbot/config.json` | `images.autoResize` | `bool` | `true` |
| 每模型 | `~/.soxbot/models.json` 的 `providers.<名>.models.<id>` | `images.autoResize` | `bool?`（可缺省） | 继承全局 |
| 代码缺省 | — | — | — | `true` |

- 解析实现：`ModelDef::image_auto_resize_or`（每模型优先）→ `ImagesConfig`（全局）→ 缺省 `true`；
  组装侧落到 `AgentLoop.image_auto_resize`，再经 `ToolContext.with_image_auto_resize` 传入 DEC。
- **关掉即真关**：`false` ⇒ DEC **不做降采样**；但**硬上限仍然生效**（见 §2 —— 硬上限与开关**无关**）。

## 2. 体积/尺寸约束（**镜像**自 `crates/core/src/tools/decode.rs` 常量）

| 约束 | 值 | 行为 |
|------|----|------|
| 单图 base64 上限 | **5 MiB** | 超出 ⇒ fail-loud（不静默截断/丢弃） |
| 降采样触发 | 任一边 > **2000 px** | 触发（仅当开关为 `true`） |
| 硬上限 | 任一边 > **6000 px** | **无条件拒绝**（独立于开关） |
| 每请求张数 | **20** | **组装侧在发请求前**判定；超出 ⇒ Run 失败且**不发请求**（不静默丢图） |
| 支持类型 | `png` / `jpeg` / `gif` / `webp` | 其他**图片**类型（BMP/TIFF/ICO/HEIC/AVIF）⇒ fail-loud 并**列出支持类型** |

> 「**是图片但格式不支持**」与「**本来就不是图片**」是**两种**结论，**不得**混同（#131 AC-8）：
> 前者必须点明支持类型；后者（如二进制非图）按普通读路径处理。

判定顺序（**不得调换**）：魔数 → 尺寸 → 硬上限 → 触发阈值 → 降采样 → 按**实际字节**算体积。

## 3. 配置示例

```jsonc
// ~/.soxbot/config.json
{ "images": { "autoResize": true } }
```
```jsonc
// ~/.soxbot/models.json —— 仅该模型关闭降采样
{ "providers": { "<provider>": { "api": "openai-completions", "baseUrl": "…",
  "models": { "some-vision-model": { "contextWindow": 200000, "maxTokens": 8192,
    "images": { "autoResize": false } } } } } }
```

## 4. 降采样 ≠ 降级

降采样后**仍是图像块**（进上下文可看图），不是退化成文本/占位。**必须告知**：降采样发生时
经 `stderr` 与消息内标记说明（`DecodedInput::notice()`）。
