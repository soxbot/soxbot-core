# 配置 Schema：决策模型（`decision` 段 / decision-model）

> **台账**：[docs/tasks/backlog-decision-model.md](../../tasks/backlog-decision-model.md)
> ｜**方案**：[docs/tasks/plan-decision-model.md](../../tasks/plan-decision-model.md)
> ｜**设计**：[docs/design/modules/decision-routing.md](../../design/modules/decision-routing.md)
> ｜**真相源 = 代码**（本文件为镜像；缺省值与校验以 `crates/runtime/src/config.rs`
> 与 `crates/runtime/src/router.rs` 为准）。

## 1. 兼容性说明（契约门 L2）

决策模型**不是特殊渠道**：`provider`/`endpoint`/`key` 全部来自 `models.json`
的 provider 段（jingyuan 有 `jev-latest`、阿里有 `qwen-decision`，都是普通
`role: "decision"` 模型）；`config.json` 只做决策面选型与分层指配。

- **零配置不变式**：`decision` 段缺失（或 `enabled=false`）⇒ 路由器不构造、
  不注入、journal 无 `intent-route` 行；主环行为与未配置时**逐字节一致**。
- **旧 `jev` 段兼容迁移（D4，两个版本后移除）**：读到 0.8.1 的旧 `jev` 段
  ⇒ load 期自动映射到 `decision` 段（`cheapModel → low`、threshold/timeoutMs/
  showInTui 平移、`enabled` 取 `intentRouting.enabled`）；`apiKeyRef`/`provider`/
  `baseUrl` 因 provider 化**弃用**（凭据走 provider 段）。两段同存 ⇒ `decision`
  优先。迁移不 fail、不校验——旋钮非法值由 validate 统一把关。
- 未知键容忍面不变：`decision` 已登记为已知键（`Config::known_keys()`）。
- 出域口径变化**仅在显式配置后发生**：配置 `decision` 段即用户对「本轮用户
  消息文本发往决策模型 provider」的显式同意（业主 2026-11-26 口径）。

## 2. models.json 侧（D1）

模型条目新增可选 `role` 字段（camelCase；缺省 `execution`，非法值加载期
fail-loud）：

```jsonc
{
  "providers": {
    "jingyuan": {
      // …endpoint / key 沿用 provider 段，零旁路…
      "models": {
        "jev-latest": { "reasoning": false, "contextWindow": 32768, "maxTokens": 4096, "role": "decision" },
        "qwen-flash": { "reasoning": false, "contextWindow": 131072, "maxTokens": 8192, "supportsTools": true }
      }
    }
  }
}
```

## 3. 键表（`config.json` 顶层 `decision` 对象；camelCase）

| 键 | 类型 | 缺省 | 说明 |
| --- | --- | --- | --- |
| `model` | string | 无 | 决策模型（`provider/model`；models.json 中须 `role: "decision"`） |
| `high` | string | 无 | 高档执行模型；缺省 = 现役主力（不替换）。**首版预留不消费** |
| `mid` | string | 无 | 中档执行模型。**首版预留不消费**（登记面先落） |
| `low` | string | 无 | 低档执行模型 = 意图路由命中后的目标（原 cheapModel），**须 `supportsTools=true`** |
| `enabled` | bool | `false` | 路由总开关；`false` 与缺段等价 |
| `threshold` | number | `0.7` | choice 概率下限（值域 `0.0 ..= 1.0`） |
| `midThreshold` | number | `0.85` | 3tier（**3tier D4**）mid 档置信带下限：`light` 判档要求更高置信度，否则取高档。值域 `0.0 ..= 1.0`，且**必须 `>= threshold`**（序错 ⇒ 拒载） |
| `timeoutMs` | integer | `800` | 判定超时（毫秒，≥1；超时 ⇒ fail-open 回落主力） |
| `showInTui` | bool | `true` | TUI 瞬时行显示开关（**显示开关 ≠ 路由开关**） |
| `approvalAssist` | object | 无 | **#211 审批辅助子段**（缺段即关）。复用 `decision.model`；`ask` 档提问旁路给出 allow/escalate 建议，**不拦截不等待**（裁决仍在人） |
| `approvalAssist.enabled` | bool | `false` | 子开关；要求 `decision.enabled=true` 且 `model` 已配 |
| `approvalAssist.threshold` | number | `0.7` | Noul 风险门阈值（低于此值一律建议人工确认；fail-closed） |
| `approvalAssist.timeoutMs` | integer | `800` | 判定超时（旁路超时 ⇒ 该次无建议，不影响提问） |

## 4. 示例

```jsonc
{
  // …既有必需键…
  "decision": {
    "model": "jingyuan/jev-latest",
    "low": "jingyuan/qwen-flash",
    "enabled": true,
    "threshold": 0.7,
    "timeoutMs": 800,
    "showInTui": true
  }
}
```

## 5. 校验（两层，语义不同）

### 5.1 配置期（fail-closed，写配置即拒——仅值域）

| 条件 | 结果 |
| --- | --- |
| `enabled=true` 且 `threshold ∉ [0,1]` | 拒载（定位到字段） |
| `enabled=true` 且 `timeoutMs == 0` | 拒载 |
| `enabled=true` 且 `low` 缺失/空白 | 拒载 |
| `enabled=false` | 上述旋钮**不校验**（路由未开，值不影响行为） |

### 5.2 装配期（**fail-open**，S3 起降级为 warning + 禁用路由，不中止会话）

| 条件 | 行为 |
| --- | --- |
| `model`/`low` 不是 `provider/model` 形式 | 派发 `RunEvent::IntentRoutedDisabled`（一次），主力照跑 |
| 决策模型 models.json 中不存在 | 同上 |
| 决策模型未标 `role: "decision"` | 同上（D1） |
| `low` 不存在 / `supportsTools=false` | 同上（#197 R2：工具轮需工具面） |
| provider 凭据未设置/为空 | 同上（keychain/env 同 execution 判例） |

**任何装配/运行期失败的唯一后果 = 本次路由不生效，主力模型照跑；会话永不中断。**

## 6. 路由语义（采信与回落）

> **架构 = 两次独立请求**（#197 T5 live 裁定，2026-11-28）：单请求双问
> （choice + companion Noul）经真机数据否决——具体化 Noul 措辞会使
> choice 面翻转（trivial 样例 conf 0.12）且 off-topic 双票同向误判
> （noul 0.82 + conf 0.98 ⇒ 错路由）。拆分后：

1. **请求一（choice）**：`questions.decision`，`criteria` 为选项 map
   （官方契约），采信面 = `choice` + `confidence`；
2. **请求二（relevance Noul）**：`questions.relevance`，仅
   `instructions` = [`ROUTE_RELEVANCE_INSTRUCTIONS`]（相关性判准，
   live 实测区分度：trivial 0.87–0.93 / work 0.94 / off-topic 0.07–0.08）；
3. **双闸采信**：`choice == trivial` **且** `relevance ≥ threshold`（缺省
   0.7）⇒ `low`；其余（work / 低相关 / 硬选 / Unavailable / 超时）⇒
   **主力模型 = 现状**（fail-open）。`confidence` 随 verdict 透传
   （`RouteVerdict.choice_prob`），供观测与后续标定，不参与采信判定。

「三态」是**路由结果**（trivial / work / Unclear），不是 choice 候选数：
choice 候选集只有 `trivial` / `work` 两目，Unclear 由相关性 Noul 唯一判定
（spike + live 双实证：choice **永远返回某个选项**，即使无一适用也会硬选
最近的——live 复现 off-topic p=1.0 硬选 trivial）。

模型版本：请求 `jev-latest` 别名（jingyuan 网关直通，应答 `model` 字段
返回真实版本 `jev-1.14.0`）。

工具轮跟随首轮选择，不逐轮重判（每 run 至多一条 `intent-route` journal 行）。

## 7. 观测面

- **journal `intent-route` 行**（每 run 至多 1 条）：结构载荷
  `routed`/`status`/`confidence`/`from`/`to`/`detail`——机器面，持久层不焊死语种；
- **TUI 瞬时行**（`RunEvent::IntentRouted`，`showInTui` 闸门在**派发侧**）：
  命中显绿色瞬时行；**未命中不上屏**（设计内默认路径，不是异常——留痕在 journal
  与状态栏）；判定 `Unavailable`（决策模型超时/网络错）⇒ 黄色「判定不可用」行；
- **装配失败**：`RunEvent::IntentRoutedDisabled { reason }` 一次性 warning。

## 8. 回滚

配置面：删 `decision` 段（或 `enabled=false`）⇒ 行为逐字节回到未配置时；
代码面：`git revert` decision-model 系列提交（S1–S6 无跨 Epic 依赖）。
