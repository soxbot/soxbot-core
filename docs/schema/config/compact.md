# 配置 Schema：上下文压缩（`compact` 段 / #175 参数化）

> **Issue**：[#175](https://github.com/soxbot/soxbot-core/issues/175)
> ｜**ADR**：[ADR-032](../../design/decisions/adr-032-context-compaction.md)
> ｜**真相源 = 代码**（本文件为镜像；缺省值与校验以 `crates/runtime/src/config.rs` 为准）。

## 1. 键表（`config.json` 顶层 `compact` 对象；camelCase）

| 键 | 类型 | 缺省 | 语义 | 校验 |
|------|------|------|------|------|
| `compact.threshold` | `number` | `0.8` | 自动触发阈值（装配估算占 `context_window` 比例）；`0` = **关闭自动压缩**（仅 `/compact` 手动） | `0.0 ..= 1.0`，越域 fail-closed |
| `compact.keepRatio` | `number` | `0.25` | 尾部保留比例（小窗口回退时减半） | `0.0 ..= 1.0` |
| `compact.maxSummaryTokens` | `integer` | `4096` | 压缩摘要请求 `max_tokens` 上限 | ≥ 0 |
| `compact.minKeepMessages` | `integer` | `0` | 保留段最少消息条数（0 = 允许全压缩） | ≥ 0 |
| `compact.reserveTokens` | `integer` | `0` | **#175**：压缩预留 tokens——触发线 = `threshold × window − reserveTokens`，保留预算同扣；`0` = 不预留 | ≥ 0（负值显式拒，字段路径进文案） |
| `compact.keepRecentTokens` | `integer` | `0` | **#175**：保留段最近消息 tokens **下限**（`0` = 无下限；不凭空造消息，受消息总量自然上界） | ≥ 0 |
| `compact.modelOverrides` | `array` | `[]` | **#175**：按 provider/model 的参数覆盖条目（见 §2） | 条目必须至少设 `provider` 或 `model` |
| `compact.branchSummary` | `object` | `{}` | **#175 T3**：摘要生成请求独立参数（见 §3） | `thinking` 值域 = 七档全集，非法 fail-closed |

> **AC-5 口径**：数值字段在解析层用 `i64` 承接（serde 对负值只报行列号不报字段），
> 负值由 `Config::validate` fail-closed 并在错误文案中定位到字段路径
> （如 `compact.modelOverrides[0].reserveTokens`）。

## 2. `modelOverrides[]` 条目（按 provider/model 覆盖）

| 键 | 类型 | 语义 |
|------|------|------|
| `provider` | `string?` | provider 名；缺省 = 通配该维度；`"*"` = 显式通配 |
| `model` | `string?` | model 名（整串精确比对）；缺省 = 通配 |
| `threshold` / `keepRatio` / `maxSummaryTokens` / `minKeepMessages` / `reserveTokens` / `keepRecentTokens` | 同上，均可缺省 | 缺省 = 该键落回基础段取值 |

**匹配优先级**（`CompactConfig::params_for`，取参单一真源；`run.rs` 三处取参点均走它）：

1. `provider` + `model` **双精确**（rank 3）
2. 仅 `provider` 精确（rank 2，model 通配或缺省）
3. `provider = "*"`（rank 1）

- 未命中 ⇒ 基础段原样产出（**AC-3 零配置零变化**）。
- **同 rank 撞号 ⇒ 后条胜出**，且为**条目级整体替换**（不做字段级合并）——
  后一条未设的键落回基础段，不继承前一条。
- 热切换模型后以当前 `SelectedModel` 调用 `params_for` 即生效（`/model` 切换即时改压缩参数）。

## 3. `branchSummary`（摘要生成独立参数，#175 T3）

| 键 | 类型 | 缺省 | 语义 |
|------|------|------|------|
| `branchSummary.maxSummaryTokens` | `integer?` | 落回 `compact.maxSummaryTokens` | 摘要请求 `max_tokens` 上限独立可配 |
| `branchSummary.thinking` | `string?` | `off` | 摘要请求思考档位（七档全集；摘要正文进会话历史，思考不落盘） |

语义对齐 pi `branchSummary`：摘要过程与触发/切割参数解耦。`modelOverrides` 命中
**不改变**摘要参数（条目级替换不含 summary 维度）。

## 4. journal 参数来源标注（AC-4）

`Compact` 行型保持 v3 **不动**（零迁移）；每次压缩落盘后旁路追加一条
`compact.params` **Event 行**：

```json
{"kind": "compact.params", "payload": {
  "provider": "...", "model": "...",
  "threshold": 0.8, "keepRatio": 0.25,
  "reserveTokens": 0, "keepRecentTokens": 0,
  "maxSummaryTokens": null, "summaryThinking": null,
  "source": "auto | manual"
}}
```

`source`：`auto` = Run 边界自动触发；`manual` = `/compact` 手动。`maxSummaryTokens`
/ `summaryThinking` 为 `null` = 未配置 branchSummary（落回主参数）。

## 5. 配置示例

```json
{
  "compact": {
    "threshold": 0.8,
    "keepRatio": 0.25,
    "reserveTokens": 2000,
    "keepRecentTokens": 500,
    "branchSummary": { "maxSummaryTokens": 8192, "thinking": "low" },
    "modelOverrides": [
      { "provider": "jingyuan", "model": "glm-5.3", "reserveTokens": 4000, "keepRecentTokens": 1000 },
      { "provider": "*", "threshold": 0.7 }
    ]
  }
}
```

## 6. 判例

- `threshold = 0` ⇒ 自动压缩**关闭**（`should_compact` 恒 false），仅 `/compact` 手动触发。
- `reserveTokens` 超过 `threshold × window` ⇒ 触发线地板到 1（仍可触发，一跑即压）——不视为配置错误。
- 覆盖条目 `provider`/`model` **都缺省** ⇒ validate 拒（无效果配置，防静默无效）。
