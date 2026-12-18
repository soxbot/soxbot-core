# feature(intent-routing): Jev 驱动的每轮意图路由（显式开关，默认关闭）

- **状态**：已立案 → GitHub Issue #197（https://github.com/soxbot/soxbot-core/issues/197，2026-11-26 业主批准）；台账 `issue-197.md`；正式命名改用规范 `TC-<AC>-<n>`，本草案的 `TC-JR-x` 前缀弃用
- **类型**：Feature（Jev 系列第 1 正式项；前置 = `spikes/jev-classify` 映射核已验证，commit `0b9651e`）
- **日期**：2026-11-26
- **前置**：spike 结论（choice 永远返回选项 ⇒ Unclear 必须由 companion Noul 判定，阈值 0.7/0.3）
- **TC 前缀**：`TC-JR`（待核空闲）
- **开关**：`config.jev.intentRouting.enabled`，**缺段 = 关**，行为逐字节不变（AC-11 口径）

## 1. 背景与目标

soxbot 每轮主环请求都用 run 级固定的 `AgentLoop.model`（`crates/core/src/agent/run.rs:40`，
`&'a SelectedModel`）。用户日常会话中大量轮次是轻量的问答/解释，却消耗主力模型。

**一句话验收**：配置了 `jev.intentRouting` 后，轻量轮次被路由到便宜模型、复杂轮次照旧走主力；
未配置时主环行为与 0.8.0 逐字节一致，journal 无新增行。

## 2. 范围

**做**：

- `ClassifyTransport` trait 化（`classifier.rs` 头注释「`models.classify` 同构」的设计意图落地）：
  chat 面（现状）与 Jev 面并列可插拔；
- `JevTransport`：HTTP 客户端（`ureq` + rustls 已在 core 依赖面，零新增依赖），
  请求体 = choice（三目）+ companion Noul 双题并行（spike 契约逐字段复用）；
- config 段 `jev`（`apiKeyRef` 走既有 `$ENV` 引用机制，明文拒绝）；
- 路由 seam 接入 `AgentLoop`：**B1 每轮路由**（用户消息进来判一次；同一 run 内工具轮跟随首轮选择，不逐轮重判）；
- journal 路由行（`intent-route`：status/model/probability/latency_ms/tokens）；
- TUI 状态栏可选显示（如 `⚡ routed: <model> (0.91)`）；
- 文档：`docs/design/` 设计章 + README 配置样例。

**不做**：

- 路由到 advisor/council（那是升级分诊，另立）；
- 动态 rank 自动选池（`cheapModel` 由业主显式指定）；
- 逐工具轮重判；
- 动门禁 / 审批面（R3 红线）。

## 3. 验收标准（AC）

| # | AC | 验证 |
| --- | --- | --- |
| AC-1 | 零配置不变式：`jev` 段缺失 ⇒ 路由模块不构造、不注入；主环行为与未引入时逐字节一致；journal 无 `intent-route` 行 | TC-JR-1 |
| AC-2 | `choice=trivial` + `noul>0.7` + `choice≥threshold` ⇒ 本轮请求用 `cheapModel` | TC-JR-2 |
| AC-3 | 其余一切结果（`work` / Unclear / Unavailable / 超时 / 网络错）⇒ **回落主力模型**（fail-open，路由永不使会话变差） | TC-JR-3 |
| AC-4 | 路由切换后 compact 面读**实际生效模型**的 `caps.context_window`（`run.rs:526` 一致性） | TC-JR-4 |
| AC-5 | 同一 run 内工具轮不重判（首轮选择全程跟随）；journal 每 run 至多一条 `intent-route` 行 | TC-JR-5 |
| AC-6 | 凭据：`apiKeyRef` 的 `$ENV` 解析复用 R13 机制；明文 key 拒绝加载；key 不进 argv/日志 | TC-JR-6 |
| AC-7 | Jev 不可用 ⇒ 静默回落，不弹错、不阻塞会话；失败计数进 journal（诊断面） | TC-JR-7 |
| AC-8 | 出域最小化：请求体仅含**本轮用户消息文本**，不含系统提示/工具结果/会话历史 | TC-JR-8（stub 断言请求体） |
| AC-9 | TUI 状态栏显示可配置关闭；关闭时渲染逐字节不变 | TC-JR-9 |

## 4. 设计要点

### 4.1 路由接缝（B1 每轮）

现状：`AgentLoop.model: &'a SelectedModel`（run 级借用，只读）。改成内部可变选择面：

```
AgentLoop {
    model: &'a SelectedModel,          // 保持：run 的「主力」，compact 兜底口径不变
    model_router: Option<&'a ModelRouter>,  // 新增 seam（Option = 零配置不变）
}
```

本轮生效模型通过 `fn active_model(&self) -> &'a SelectedModel` 解析：
`model_router.route(turn_ctx) -> Option<&'a SelectedModel>`，None ⇒ `self.model`。

`self.model` 的全部 5 处使用点（`crates/core/src/agent/run.rs`）：

| 行 | 用法 | 路由后是否改用 active |
| --- | --- | --- |
| 526 | `caps.context_window`（compact 预算） | **是**（AC-4） |
| 533 | `transport.stream(self.model, ...)` 首轮 | **是** |
| 539 | `caps.max_tokens` | **是** |
| 716 | `caps.max_tokens` | **是** |
| 753 | `transport.stream(self.model, ...)` 工具轮 | **是**（跟随首轮选择，AC-5） |

实现建议：run 入口（`run_turn` 起始）解析一次 `active: &'a SelectedModel`，整 run 使用该局部变量替换 `self.model` 引用——**避免**每处都调 router，也天然满足 AC-5。

### 4.2 三目与阈值

```
"trivial" — 问答/解释/阅读，无改动意图
"work"    — 改码/执行/多步任务
"unclear" — 判不了
```

采信条件（spike 结论）：`choice=trivial` 且 `noul > 0.7` 且 `choice_prob ≥ threshold`（默认 0.7）。
任何一项不满足 ⇒ 主力。**判错的代价非对称**：误判 trivial 只是多用一次便宜模型（工具轮若无工具能力会被上游拒绝 ⇒ 需在 `cheapModel` 选择上要求工具能力，见风险 R2）。

### 4.3 出域与开关语义

- `intentRouting.enabled: true` = 用户对「本轮用户消息文本发往托管 API」的**显式同意**；
- 请求体最小化（AC-8）；不发送会话历史，天然比 classifier 场景更小；
- provider 抽象预留 `"provider": "typesafe"`，为本地替代（Laya）留位。

## 5. 任务拆分

| Task | 内容 | 测试 |
| --- | --- | --- |
| T1 | `ClassifyTransport` trait 化（chat 面不改行为）+ JevTransport（spike 核升格） | TC-JR-8 stub 矩阵 |
| T2 | config 段解析（缺段=关、`$ENV` 凭据）+ `ModelRouter` 构造 | TC-JR-1/6 |
| T3 | `active_model` seam 接入 5 处使用点 + run 入口解析 | TC-JR-2/3/4/5 |
| T4 | journal 行 + TUI 状态栏显示 | TC-JR-7/9 |
| T5 | live 冒烟（业主提供 `TYPESAFE_API_KEY`）+ 文档 | e2e |

## 6. 风险

| # | 风险 | 缓解 |
| --- | --- | --- |
| R1 | 数据出域（用户消息发往托管 API） | 默认关闭 + 显式开启；请求体最小化（AC-8）；文档写明 |
| R2 | `cheapModel` 无工具能力 ⇒ 误判 trivial 但本轮需要工具、上游报错 | T2 构造时校验 `cheapModel` 具备工具能力；否则启动即 fail-loud |
| R3 | 路由判定本身增加延迟（每轮一次 HTTP） | spike 实测延迟；设置超时（默认 800ms）⇒ 超时即回落主力（AC-3）；可配置关闭 |
| R4 | `AgentLoop.model` 借用改造成本高、回归面大 | AC-1 逐字节钉板 + 局部变量替换（不改字段类型） |
| R5 | Jev 闭源托管，API 形态可能变 | trait 抽象 + stub 矩阵铺底；实测失败即降级 |

## 7. 决策记录

- D1 **B1 每轮路由**（非 B2 每 run）——业主 2026-11-26 拍板；
- D2 **三目初版**（不为准确率加目）——fail-open 语义下判错无害，召回错向安全；
- D3 **Unclear 语义与 classifier 相反**：classifier fail-closed（判错污染下游），
  路由 fail-open（判错只是多用贵模型，默认即主力最安全）；
- D4 路由**不逐工具轮重判**——避免命令链横跳 + 半数 Jev 调用。