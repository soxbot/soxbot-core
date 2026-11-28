# Issue #197 台账：Jev 驱动的每轮意图路由（显式开关，默认关闭）

- **Issue**：<https://github.com/soxbot/soxbot-core/issues/197>
- **类型**：feature（Jev 系列第 1 正式项；前置 = `spikes/jev-classify` 映射核已验证，commit `0b9651e`）
- **状态**：S3 进行中——T1/T2/T3/T4 完成（T4 `db4f89e`，五门禁全绿）——待 T5 live 冒烟（需业主 `TYPESAFE_API_KEY`）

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

## 门禁执行记录

| 日期 | 门禁 | 命令 | 结果 | 备注 | 执行者 |
| --- | --- | --- | --- | --- | --- |
| 2026-11-26 | classify-change | `bash scripts/classify-change.sh` | gates=ci-check | 立案草案（文档改动） | soxbot |
| 2026-11-26 | ci-check | `bash scripts/gate.sh ci-check` | PASS（failed=0） | 草案提交前 | soxbot |
| 2026-11-26 | classify-change | `bash scripts/classify-change.sh` | gates=ci-check | 评审报告（文档改动） | soxbot |
| 2026-11-26 | ci-check | `bash scripts/gate.sh ci-check` | PASS（failed=0） | 评审报告提交前 | soxbot |
| 2026-12-05 | 全矩阵 | unit+coverage+ci-check+i18n+contract | **全 PASS** | T3 提交后：coverage 94.05%（扫描面 131/133）；contract_check=0（L1 rc=0）；全量回归 0 failed | soxbot |

## 待办

- [x] S2：评审完成（主 Agent 代评，业主明示选项 A；glm-5.3 挂载因本会话无 delegate 工具不可达，偏离已登记）
- [x] S3-T1：JevTransport 落地（`crates/core/src/provider/jev.rs`，10 测试全绿，四门禁 PASS；`a170a64` + `fb1027d`）
- [x] S3-T2：config 段 + ModelRouter（`crates/runtime/src/router.rs`，core 15 + runtime 16 测试全绿，四门禁 + 契约门 PASS；`25d27a6`）
- [x] S3-T3：run 入口接线（`apply_intent_routing` 单一真源，AgentLoop 零改动；6 项集成测试全绿，五门禁 PASS；`05ee2e5`）
- [x] S3-T4：journal 路由行 + TUI 瞬时行（`IntentRouteTrace` 带出 + `RunEvent::IntentRouted` + `showInTui` 闸门；26 项 t197 全绿，全量 2006 passed 0 failed；`db4f89e`）
- [ ] S3-T5：live 冒烟 + 文档（**需业主 `TYPESAFE_API_KEY`**）
- [ ] T5 前置：业主提供 `TYPESAFE_API_KEY`（本机当前无此环境变量）
