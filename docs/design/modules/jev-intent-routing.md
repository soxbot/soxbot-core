# Jev 意图路由设计（#197）

> **Issue**：[#197](https://github.com/soxbot/soxbot-core/issues/197)
> ｜**真相源 = 代码**（`crates/runtime/src/router.rs`、
> `crates/core/src/provider/jev.rs`、`crates/runtime/src/run.rs`）；本文是地图。

## 范围

- 覆盖：路由判定架构（两次独立请求）、插入点（run 入口 / compact 之前）、
  采信与回落语义（双闸 + fail-open）、配置面（`jev` 段）、观测面（journal
  `intent-route` 行 + TUI 瞬时行）。
- 不覆盖：`ClassifyTransport` 通用分类面（`classifier.rs`）、模型注册表
  解析（`models.json`）、TUI 渲染管线（`modules/tui-layout.md`）。

## 总模型：显式开关下的每轮 fail-open 路由

```mermaid
flowchart TD
    IN["用户消息（本轮 state）"] --> SEL["run 入口：sel 解析（主力模型）"]
    SEL --> RT{"jev.intentRouting.enabled ?"}
    RT -- "否（缺段 = 关）" --> DEF["默认路径：transport 构造 / compact 预算 / AgentLoop 全用 sel"]
    RT -- "是" --> DEC["apply_intent_routing：ModelRouter::decide"]
    DEC -- "choice=trivial 且 relevance≥threshold" --> CHEAP["active = cheapModel（transport/compact/AgentLoop 全链跟随）"]
    DEC -- "其他任何结果" --> DEF2["active = sel（fail-open = 现状）"]
    DEC -.-> J["journal intent-route 行（每 run 至多 1 条）"]
    DEC -.-> TUI["RunEvent::IntentRouted（showInTui 闸门在派发侧）"]
```

**零配置不变式（AC-1）**：`jev` 段缺失 ⇒ `decide` 不被调用，`active == sel`
逐字节成立——路由器不构造、不注入、journal 无新行。

## 关键决策

| # | 决策 | 依据 |
| --- | --- | --- |
| D1 | **两次独立请求**（choice 单发 + 相关性 Noul 单发），弃「单请求双问 companion」 | live 真机数据：单请求双问使两问互相争抢判定语义（具体措辞让 choice 在 trivial 样例翻转 conf 0.12；off-topic 双票同向误判 noul 0.82+conf 0.98）。拆分后 trivial 0.87–0.93 / work 0.94 / off-topic 0.07，硬选陷阱被独立 Noul 门拦截 |
| D2 | **双闸采信**：`choice==trivial && relevance≥0.7`，confidence 仅透传观测 | 单 conf 判据无区分度（trivial 误判样例 conf 0.12、正常 trivial 0.02–0.16、work 0.74–0.82——误判落在正常区间之外但 conf 闸无法拦 off-topic：p=1.0、conf 0.98） |
| D3 | **fail-open**：任何 Unclear/Unavailable/超时 ⇒ 主力模型 | 路由判错代价 = 多花一次贵模型的钱；classifier 是 fail-closed（判错污染下游），路由相反——默认即最安全态 |
| D4 | **插入点 = run 入口 sel 解析后、transport 构造前**，`active` 就地替换（shadowing） | compact 预算（3121）早于 AgentLoop 构造（4215）；落在 sel 解析后使 transport/compact/AgentLoop 全链自动跟随实际生效模型（AC-4），`AgentLoop` 与 5 处 `self.model` 使用点**零改动** |
| D5 | **派生链（overrides.model_spec）不路由** | 显式指定优先（#173 语义），AC-7 |
| D6 | 延迟×2、成本×2（两请求） | 裁定接受：判定请求仅 state 文本（无历史无系统提示），输入计费 $0.042/1M tokens |

## 失败模式与回滚

| 失败 | 行为 | 回滚 |
| --- | --- | --- |
| Jev 网关不可达 / 5xx / 应答畸形 | `Unavailable` ⇒ fail-open 回主力，journal 行留 `unavailable` | 无需回滚——行为即未配置路由时的现状 |
| cheapModel 配置错误（无 tools / 未知 provider） | `assemble` **fail-loud**（启动即报，不静默降级） | 修配置或删 `jev` 段 |
| 误路由（把 work 判成 trivial） | 该轮便宜模型出力，后续轮恢复主力判定 | 用户可关闭 `intentRouting.enabled` |
| 路由器整体缺陷 | 删 `jev` 段 = 回到引入前逐字节行为 | 删除配置即回滚 |

## 可观测性

- **journal `intent-route` 行**（每 run 至多 1 条，store 建立后直写）：结构载荷
  `routed`/`status`/`confidence`/`from`/`to`/`detail`——**机器面，持久层不焊死语种**；
- **TUI 瞬时行**（`RunEvent::IntentRouted`，`showInTui` 闸门在**派发侧**——false ⇒
  不派事件，渲染逐字节不变）：三语文案区分命中（便宜目标）与回落（主力）；
- journal 状态字面量 = `classified`/`unclear`/`unavailable`（T1 面既有形态，小写机器字）。

## 与 spike / 官方文档的契约锚

- wire 契约 = **官方文档**（`questions` map、choice `criteria` 选项 map、
  noul 仅 `instructions` 即可）——jingyuan 网关直通 `jev-latest`；
  「网关形态差异」结论已作废（初测手搓畸形请求所致，勘误记录见台账）；
- live 判例（jev-1.14.0）：台灯三判例 + 硬选陷阱 + relevance 措辞标定，
  全部见 Issue #197 T5 评论与 `docs/schema/config/jev.md` §5。
