# ADR-061：intent 路由判定缓存 + `RunOnceOutcome.effective_model`（`intent-cache-echo` S1）

- **日期**：2026-12-19
- **状态**：已接受（业主定稿 `docs/tasks/plan-intent-cache-echo.md`，D1–D6 全按推荐）
- **关联**：#197 T3/T4（意图路由装配与留痕）、3tier D1–D5（三档分档）、#211 A3（审批辅助复用 transport）
- **计划文档**：`docs/tasks/plan-intent-cache-echo.md`；台账：`docs/tasks/backlog-intent-cache-echo.md`

## 背景

`apply_intent_routing` 在每个 run 入口都向裁断模型发判定请求（Jev transport：choice +
companion Noul 各一发 HTTP）。同一会话内路由配置不变时，每轮重复判定是纯开销；且
`RunOnceOutcome` 不携带「本轮实际生效模型」，TUI 无法在轮末回显（S2 的前置数据面）。

## 决定

### 1. 缓存策略（D1=A：配置未变 = 跳过判定）

同会话内，若路由配置签名与上一轮 `intent-route` 留痕行的签名一致，则本轮**不发裁断
请求**，直接沿用上一轮分档结论（生效模型经同一 select 链重选，base_url/caps/凭据刷新）。
不做裁断窗口（方案 B）、不带会话摘要（方案 C）。

### 2. 缓存载体（D5=A：会话 journal）

载体 = 会话 journal 的 `intent-route` 行（零新文件、回放即真相源）。行载荷扩展两键：

- `cached`（bool，**恒落键**）：本轮是否沿用缓存（判定轮 `false` / 缓存轮 `true`）。
  它是**观测面**，不是可缓存性开关——任何带 `sig` 的行都是下一轮的合法缓存源。
- `sig`（string，仅缓存面适用时落键）：判定时的配置签名。

**兼容性**：两键均为纯新增；旧行（无 `sig`）在缓存读面视为不命中（照常判定），
不影响既有回放/审计消费方。判定轮行形态除新增 `cached:false` 外与旧版一致。

### 3. 签名输入面（D2=A）

`decision` 全字段（model/low/mid/high/enabled/threshold/midThreshold/timeoutMs/
showInTui/approvalAssist 子段）+ 主力模型（`defaultProvider/defaultModel`）+ 决策
provider 的 API key **存在性**（**不存 key 值**——R13：凭据不进 journal）。

### 4. fail-open（AC-3，与路由本体同纪律）

缓存读失败/不存在/journal 损坏 ⇒ 照常判定，绝不静默、绝不使会话变差。

### 5. `RunOnceOutcome.effective_model`（S2 消费面）

新增公开字段 `effective_model: String`（`provider/model` 串）：路由启用 = 判定/缓存
结论；路由未启用/派生链/前置失败 = 空串（无真值不造数）。**纯新增字段**——既有
构造点全部补默认值，无删除/改型；wire 契约（protocol crate）不涉及。

### 6. 不做手动失效命令（D6=A）

配置变化与换会话即自然失效；`config_ops::set` 单点写盘已覆盖全部配置路径。

## 后果

- 同会话第二轮起零裁断请求（成本与延迟双降）；判定质量不受影响（结论同源）。
- journal 行多两键（纯新增，旧消费方零影响）。
- S2（TUI 轮末回显生效模型）以 `effective_model` 为数据面，串行于本切片。