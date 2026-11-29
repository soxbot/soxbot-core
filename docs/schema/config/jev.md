# 配置 Schema：Jev 意图路由（`jev` 段 / #197）

> **Issue**：[#197](https://github.com/soxbot/soxbot-core/issues/197)（T2）
> ｜**spike**：`spikes/jev-classify/`（映射核与三态判例来源）
> ｜**真相源 = 代码**（本文件为镜像；缺省值与校验以 `crates/runtime/src/config.rs`
> 与 `crates/runtime/src/router.rs` 为准）。

## 1. 兼容性说明（契约门 L2）

本批新增 `config.json` 顶层可选段 `jev`：**纯增量**，`.proto` 零改动，
既有键 / 语义 / 缺省行为零变化。

- **零配置不变式**：`jev` 段缺失 ⇒ `Config.jev == None` ⇒ 路由器不构造、
  不注入、journal 无 `intent-route` 行；主环行为与引入本段之前**逐字节一致**。
- 未知键容忍面不变：`jev` 已登记为已知键（`Config::known_keys()`），
  不产生「未知顶层键」告警。
- 向后兼容：旧配置文件（无 `jev` 段）解析与校验完全不受影响；
  `jev` 内部的 `intentRouting` 亦可缺省（视为路由关闭）。
- 出域口径变化**仅在显式配置后发生**：配置 `jev` 段即用户对「本轮用户消息文本
  发往 TypeSafe Jev」的显式同意（业主 2026-11-26 口径：「配置了就能使用，
  默认不配置不能使用」）。

## 2. 键表（`config.json` 顶层 `jev` 对象；camelCase）

| 键 | 类型 | 缺省 | 说明 |
| --- | --- | --- | --- |
| `provider` | string | `typesafe`（以 `None` 承载） | transport 标识；预留本地无出域替代（`laya`） |
| `apiKeyRef` | string | 无 | **仅接受 `$ENV_VAR`**；明文在加载期即拒（红线 R13） |
| `baseUrl` | string | `https://api.typesafe.ai` | endpoint 覆盖（自建 / 本地替代 / 测试） |
| `intentRouting` | object | 缺省 | 意图路由段；**缺段 = 路由关闭** |

### 2.1 `jev.intentRouting`

| 键 | 类型 | 缺省 | 说明 |
| --- | --- | --- | --- |
| `enabled` | bool | `false` | 路由总开关；`false` 与缺段等价 |
| `cheapModel` | string | 无 | 简单任务目标模型，**必须是 `provider/model` 形式且 `supportsTools=true`** |
| `threshold` | number | `0.7` | choice 概率下限（值域 `0.0 ..= 1.0`） |
| `timeoutMs` | integer | `800` | 判定超时（毫秒，≥1；超时 ⇒ fail-open 回落主力） |
| `showInTui` | bool | `true` | TUI 状态栏显示开关（**显示开关 ≠ 路由开关**） |

## 3. 示例

```jsonc
{
  // …既有必需键…
  "jev": {
    "apiKeyRef": "$TYPESAFE_API_KEY",
    "intentRouting": {
      "enabled": true,
      "cheapModel": "jingyuan/haiku-class",
      "threshold": 0.7,
      "timeoutMs": 800,
      "showInTui": true
    }
  }
}
```

## 4. 校验（fail-closed，写配置即拒）

| 条件 | 结果 |
| --- | --- |
| `apiKeyRef` 非 `$ENV_VAR` 形式 | 拒载；**错误信息不回显原文**（R13 判例） |
| `enabled=true` 且 `threshold ∉ [0,1]` | 拒载（定位到字段） |
| `enabled=true` 且 `timeoutMs == 0` | 拒载 |
| `enabled=true` 且 `cheapModel` 缺失/空白 | 拒载 |
| `enabled=false` | 上述旋钮**不校验**（路由未开，值不影响行为） |

装配期追加 fail-loud（`ModelRouter::assemble`，启动即报，不静默降级）：

| 条件 | 结果 |
| --- | --- |
| `cheapModel` 不是 `provider/model` 形式 | 装配失败 |
| `cheapModel` 未知（provider 或 model 不存在） | 装配失败 |
| `cheapModel` 的 `supportsTools=false` | 装配失败（#197 R2：工具轮需工具面） |
| `apiKeyRef` 指向的环境变量未设置/为空 | 装配失败 |

## 5. 路由语义（采信与回落）

> **架构 = 两次独立请求**（T5 live 裁定，2026-11-28）：单请求双问
> （choice + companion Noul）经真机数据否决——具体化 Noul 措辞会使
> choice 面翻转（trivial 样例 conf 0.12）且 off-topic 双票同向误判
> （noul 0.82 + conf 0.98 ⇒ 错路由）。拆分后：

1. **请求一（choice）**：`questions.decision`，`criteria` 为选项 map
   （官方契约），采信面 = `choice` + `confidence`；
2. **请求二（relevance Noul）**：`questions.relevance`，仅
   `instructions` = [`ROUTE_RELEVANCE_INSTRUCTIONS`]（相关性判准，
   live 实测区分度：trivial 0.87–0.93 / work 0.94 / off-topic 0.07–0.08）；
3. **双闸采信**：`choice == trivial` **且** `relevance ≥ threshold`（缺省
   0.7）⇒ `cheapModel`；其余（work / 低相关 / 硬选 / Unavailable /
   超时）⇒ **主力模型 = 现状**（fail-open）。
   `confidence` 随 verdict 透传（`RouteVerdict.choice_prob`），供观测
   与后续标定，不参与采信判定。

「三态」是**路由结果**（trivial / work / Unclear），不是 choice 候选数：
choice 候选集只有 `trivial` / `work` 两目，Unclear 由相关性 Noul 唯一判定
（spike + live 双实证：choice **永远返回某个选项**，即使无一适用也会硬选
最近的——live 复现 off-topic p=1.0 硬选 trivial）。

模型版本：请求 `jev-latest` 别名（jingyuan 网关直通，应答 `model` 字段
返回真实版本 `jev-1.14.0`）。

工具轮跟随首轮选择，不逐轮重判（每 run 至多一条 `intent-route` journal 行）。