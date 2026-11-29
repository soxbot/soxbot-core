# Issue #197 台账：Jev 驱动的每轮意图路由（显式开关，默认关闭）

- **Issue**：<https://github.com/soxbot/soxbot-core/issues/197>
- **类型**：feature（Jev 系列第 1 正式项；前置 = `spikes/jev-classify` 映射核已验证，commit `0b9651e`）
- **状态**：S3 完成——T1/T2/T3/T4/T5 全部完成（T5③ `3a05b90`、覆盖率加固 `69a3827`）；剩余 = 验收评级 + 版本号 + 发布门（业主批准轨道）

## 决策记录

| 日期 | 决策 | 依据/备注 |
| --- | --- | --- |
| 2026-11-26 | 调研 + spike（轻轨） | `spikes/jev-classify`：choice 永远返回选项 ⇒ Unclear 必须由 companion Noul 判定（阈值判例 0.7/0.3）；stub 矩阵 10 项全绿；`0b9651e` / `54c9e38` |
| 2026-11-26 | 方案讨论：产品化方向拍板 | 业主定调：intent 路由为主功能，其余（审批辅助线/Issue 对账/压缩保留/咨询分诊/TUI 小工具）附带；**显式开关、默认关闭** |
| 2026-11-26 | 设计定稿（业主拍板 A） | **B1 每轮路由 + 三目分类目**（trivial/work/unclear）；fail-open 语义（Unclear/Unavailable/超时 ⇒ 主力）——D1–D5 |
| 2026-11-26 | 立案草案成文 | `docs/tasks/issue-jev-intent-draft.md`；`546570f` / `556f5f7` |
| 2026-11-26 | **业主批准 → 正式立案** | Issue #197 创建（label `feature`，正文含完整 8 章 + 2 Mermaid 图 + TC-<AC>-<n> 命名，TC-JR 草案前缀弃用）；台账 `docs/tasks/issue-197.md` 建立 |
| 2026-11-26 | **S2 评审（主 Agent 代评）** | 报告 `docs/tasks/issue-197-review.md`：**0 blocker / 2 major / 3 minor**；F1 契约级修订——choice 候选集收敛 trivial/work 两目，Unclear 唯一来源 = companion Noul（spike 判例：choice 永远返回选项）；F2 补 `showInTui`、F5 补 `timeoutMs`；正文同轮修订 + Issue 评论留痕；待业主确认 3 项按默认推荐先落 |

## 接缝钉板（实现前置事实，S3 前需实测复核行号）

| 事实 | 位置 |
| --- | --- |
| `AgentLoop.model: &'a SelectedModel`（run 级借用） | `crates/core/src/agent/run.rs:40` |
| `self.model` 使用点 ×5 | `crates/core/src/agent/run.rs` 526/533/539/716/753 |
| 构造/注入点（advisor/classifier 同构判例） | `crates/runtime/src/run.rs`（`loop_.advisor = ...` / `loop_.classifier = ...`） |
| `ChatTransport` trait | `crates/core/src/client.rs:382` |
| `ModelDef.rank` 能力序字段 | models.json schema（#151 D3①） |
| HTTP 栈（零新增依赖） | `ureq` + rustls 已在 core 依赖面 |
| 凭据机制（$ENV 引用 / 明文拒载） | R13 既有 `api_key_ref` 机制 |

## AC 概览（9 条，全文见 Issue #197）

AC-1 零配置不变式（缺段=关，逐字节） / AC-2 命中路由走 cheapModel / AC-3 fail-open 全回落 / AC-4 compact 读实际生效模型窗口 / AC-5 工具轮跟随不重判 / AC-6 凭据 $ENV+明文拒载 / AC-7 静默降级+失败计数 / AC-8 出域最小化（仅本轮用户消息） / AC-9 TUI 可关。

## 任务拆分（T1–T5）

T1 ClassifyTransport trait 化 + JevTransport（TC-AC8-1）→ T2 config 段 + ModelRouter（TC-AC1-1/TC-AC6-1）→ T3 run 接缝（**实施偏差已登记**：AgentLoop 零改动，插入点改在 sel 解析后 / transport 构造前，AC-4 由全链跟随天然满足；TC-AC2-1/3/5 已验，AC-5 集成面待 T4）→ T4 journal + TUI（TC-AC7-1/TC-AC9-1）→ T5 live 冒烟 + 文档（TC-AC8-2，需业主 `TYPESAFE_API_KEY`）。

## live 契约钉板（2026-12-05 初测；**2026-02-14 复测推翻「网关不兼容」结论**）

> **勘误（2026-02-14，业主质疑「jingyuan 就是按官方文档实现的」触发复测）**：初测
> 「网关契约不一致」系**我方手搓畸形请求所致**（数组 criteria、漏 `type` 判别字段、
> 把字面量 `"options"` 当选项名）。逐字核对官方 choice/noul/advanced 文档后确认：
> **T1 的 wire 实现（questions 字典 + `type` 判别 + choice criteria 扁平映射 +
> noul 仅 instructions）与官方文档完全一致，网关 `jev-latest` 直通官方契约，无需任何适配**。
> 以下初测表保留作历史记录，**「网关实测」列作废**。

**网关 `jev-preview`（实际版本 `jev-1.14.0`）的 wire 契约与官方文档（docs.typesafe.ai）不一致**；`/v1/systemone` 端点存在（503 `NO_CHANNEL` 结构化响应 + 422 Pydantic 校验，FastAPI 面透传），但**不在网关 OpenAPI 规格**（`/docs/openapi.json` 仅 chat/completions+models+admin）。实测契约：

| 维度 | 官方文档 | jingyuan 网关实测（作废，见勘误） |
| --- | --- | --- |
| `questions` 容器 | **数组**（每题 `{type, criteria}`） | **字典**（`{name: {...}}`） |
| 题型判别 | `type` 字段 | 同为 `type`（422 discriminator `union_tag_not_found` 证实） |
| choice criteria | `{name, options:[{value,label?}]}` | `{<选项名>: <描述>}` **扁平映射**（options 数组形态会把 `"options"` 当成单一选项名，恒 1.0） |
| noul criteria | `{...}` 对象 | **仅 `instructions` 字段**（`criteria`/`question`/`description` 均报 400 must have criteria or instructions） |
| score criteria | 对象 | **list**（`list_type` 报错证实；字段细节未探完） |
| 应答形状 | `{answers:{name:{choice?,...}}, usage}` | 同构：`{model:"jev-1.14.0", answers:{name:{type,choice,confidence,probabilities|noul}}, usage:{input_tokens,output_tokens}}` |
| 拒答语义 | companion Noul ≤0.3 拒 | **复现成立**：无灯场景 noul=0.19（拒）、明确场景 0.73（≥0.7 采信判例成立） |
| 硬选陷阱 | choice 恒返选项 | **复现成立**：无灯场景仍选 desk_pro（0.6）——companion Noul 仍为必需 |

~~T5② 决策待业主~~：**已作废**——复测证实网关兼容官方契约，T1 无需适配，T5② 只剩文档面。

## T5 live 标定与路由采信架构裁定（2026-02-14，业主拍板 AB）

**单请求双问（companion Noul）被真机数据否决**，两轮措辞均不可用：

| 措辞 | 数据 | 后果 |
| --- | --- | --- |
| 元判断「Exactly one of the options applies」 | noul 恒 0.37–0.48（命中/off-topic 无区分度） | 全部 Unclear ⇒ 路由永不生效 |
| 具体判准「read-only simple question」 | trivial 样例 choice 翻转成 work（conf 0.12）；off-topic-en 双票同向 0.82+0.98 | trivial 判不出 + off-topic 错路由 |

**裁定（业主 A=具体措辞→live 否决→业主 AB=回滚+两次独立请求）**：`route()` 改**两次独立请求**——choice 单发 + 相关性 Noul 单发（`ROUTE_RELEVANCE_INSTRUCTIONS`），双闸采信 `choice==trivial && relevance≥0.7`。真机数据（jev-latest）：

| 样例类 | choice 单发 | relevance 单发 | 判定 |
| --- | --- | --- | --- |
| trivial | trivial（conf 0.02–0.16） | 0.85–0.93 | **CHEAP** ✓ |
| work | work（conf 0.72–0.80） | 0.94 | PRIMARY ✓ |
| off-topic | trivial（硬选 p=1.0 陷阱实锤） | 0.07 | **PRIMARY**（Noul 门拦截）✓ |

已知残留：trivial-zh 样例偶发翻转 work conf=0.0 ⇒ fail-open 回主力（安全侧，不误路由）。代价：延迟×2、成本×2（裁定接受）。落地 `5ffe80f`：jev 17 / router 8 / run 26 测试全绿，6 连跑零竞态（Jev stub 补 `Connection: close` 防 keep-alive 复用撞已关 socket）。



| 日期 | 门禁 | 命令 | 结果 | 备注 | 执行者 |
| --- | --- | --- | --- | --- | --- |
| 2026-11-26 | classify-change | `bash scripts/classify-change.sh` | gates=ci-check | 立案草案（文档改动） | soxbot |
| 2026-11-26 | ci-check | `bash scripts/gate.sh ci-check` | PASS（failed=0） | 草案提交前 | soxbot |
| 2026-11-26 | classify-change | `bash scripts/classify-change.sh` | gates=ci-check | 评审报告（文档改动） | soxbot |
| 2026-11-26 | ci-check | `bash scripts/gate.sh ci-check` | PASS（failed=0） | 评审报告提交前 | soxbot |
| 2026-12-05 | 全矩阵 | unit+coverage+ci-check+i18n+contract | **全 PASS** | T3 提交后：coverage 94.05%（扫描面 131/133）；contract_check=0（L1 rc=0）；全量回归 0 failed | soxbot |
| 2026-12-05 | live 冒烟 | curl @ `gateway.jingyuan.ai/v1/systemone`（key 经 0600 curl config，不进 argv） | **三判例真机复现** | 台灯 1.0 命中 / 硬选陷阱复现（无灯仍选 desk_pro 0.6）/ companion Noul 0.19 ⇒ 拒答面成立；**wire 契约与官方文档不一致（见钉板）** | soxbot |

## 待办

- [x] S2：评审完成（主 Agent 代评，业主明示选项 A；glm-5.3 挂载因本会话无 delegate 工具不可达，偏离已登记）
- [x] S3-T1：JevTransport 落地（`crates/core/src/provider/jev.rs`，10 测试全绿，四门禁 PASS；`a170a64` + `fb1027d`）
- [x] S3-T2：config 段 + ModelRouter（`crates/runtime/src/router.rs`，core 15 + runtime 16 测试全绿，四门禁 + 契约门 PASS；`25d27a6`）
- [x] S3-T3：run 入口接线（`apply_intent_routing` 单一真源，AgentLoop 零改动；6 项集成测试全绿，五门禁 PASS；`05ee2e5`）
- [x] S3-T4：journal 路由行 + TUI 瞬时行（`IntentRouteTrace` 带出 + `RunEvent::IntentRouted` + `showInTui` 闸门；26 项 t197 全绿，全量 2006 passed 0 failed；`db4f89e`）
- [x] S3-T5①：live 冒烟（2026-12-05，jingyuan 网关 `jev-preview` ⇒ `jev-1.14.0`，`JINGYUAN_API_KEY`；官方三判例真机复现：硬选陷阱 / companion Noul 0.19 拒答 / 1.0 高置信命中）——**发现网关 wire 契约与官方文档不一致，见下方钉板**
- [x] S3-T5②：live 标定裁定路由采信架构（2026-02-14，业主 AB：回滚单请求双问 → 两次独立请求；`5ffe80f`，jev 17/router 8/run 26 全绿）——**契约差异结论已勘误作废（网关兼容官方文档）**
- [x] S3-T5③：文档面（`3a05b90`：schema jev.md §5 双请求架构重写 + `docs/design/modules/jev-intent-routing.md` 设计记录 + `docs/design/README.md` 索引登记 + 代码注释 AC-2 偏差修正）
- [x] 发布门覆盖率缓冲加固（`69a3827`：keychain 62.66→79.64% + classifier 取消面补测；区域覆盖 94.04%→94.08%）
- [ ] ~~T5 前置：业主提供 `TYPESAFE_API_KEY`~~（已解除：业主明示「jingyuan 就有 jev 模型」，实测 `https://gateway.jingyuan.ai/v1/systemone` 透传可用）
