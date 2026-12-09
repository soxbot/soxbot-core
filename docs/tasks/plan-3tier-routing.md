# Plan · 三档路由（mid 档激活）

> 状态：待业主确认
> 前置：decision-model Epic（S1–S6）已收口（0.8.1 后 main）；本方案在其装配契约上扩展。
> 关联：backlog-decision-model 未决项「mid 档首版只存不用还是连带实现」→ 本案裁定为连带实现。

## 业主裁定（2024 访谈轮）

| # | 决策 | 裁定 |
| --- | --- | --- |
| D1 | mid 判据来源 | **A：决策模型改三目** `ROUTE_OPTIONS = ["trivial", "light", "work"]`，一次 choice 直出三档，Noul 门语义不变（两发架构不动） |
| D2 | 执行模型语义 | **A：mid 必配化**——三档均需实义；`mid` 未配时 light 档回落 `high`（退化为两档），旧配置零破坏 |
| D3 | 失败防线 | **A：概率分层门槛**——light 档要求更高置信度带，落入模糊带一律取高档（沿用「confidence 只透传观测」哲学） |
| D4 | 旋钮 | **A：新 `midThreshold`**（缺省 0.85），现 `threshold`(0.7) 继续管 trivial→low |
| D5 | 观测面 | **A：journal `intent-route` 加 `tier` 字段 + TUI 行同步**；顺带补 error 渲染缺口（被拦/失败原因进 detail） |

## 方案要点

1. **题面改造**（D1）：`ROUTE_OPTIONS` 扩三目；选项顺序与指令文案更新；`jev-latest` 别名无感（模型侧按题面作答）。两目标定数据不再直接沿用——需 live 重标（判例：寒暄应 trivial、单文件小改应 light、跨仓重构应 work）。
2. **档位装配**（D2）：
   - `trivial && relevance≥threshold` → `low`
   - `light && relevance≥threshold && choice_prob≥midThreshold` → `mid`（未配 mid ⇒ 回落主力）
   - `light && prob<midThreshold`（模糊带）→ 主力（取高档，宁枉勿纵）
   - `work` → 主力（现状不变）
3. **确定性不变式存续**：fail-open 全档适用——决策模型任何失败（装配/超时/解析）回落主力，会话不中断；无 `supportsTools` 的 mid/low 候选在装配期同样被拒（但只 warning+禁用该档，非中止）。
4. **观测**：`intent-route` 行新增 `tier`（low/mid/high）与 `error`（拦截/失败证据）；TUI 同步。
5. **兼容**：`mid` 缺省 = None ⇒ 行为与两档版逐字节一致（仅 tier 字段新增，journal 消费方需容忍新键）。

## 改动面预估

`provider/jev.rs`（题面/解析）、`runtime/router.rs`（三档 path + midThreshold）、`runtime/config.rs`（mid 必配化语义 + midThreshold 键 + known_keys/schema 校验）、`runtime/run.rs`（journal detail）、TUI 行文案、wire 测试、live 标定判例入档、`docs/schema/config/decision.md` 与 `docs/design/modules/decision-routing.md` 同步。

## 风险

- 三分区分度未知：live 标定前置，判例不足时宁可推迟发布（R3，不弱化门禁）。
- `mid` 必配化在 schema 文档里的措辞要与「缺省回落」区分清楚（必配的是「档位语义」，不是「必填」）。

## 未决项

无——五项均已裁定。W1（wire 抓包测试随题面更新的断言改写）在 backlog 细化。
