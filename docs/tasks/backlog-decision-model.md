# Backlog — 决策模型通用化（`plan-decision-model` 拆解）

> 产出自 `socratic-plan` 确认稿（docs/tasks/plan-decision-model.md）+ `to-backlog`。
> 本文件是该计划的**本地任务唯一真相源**（R5）；提交记账仍走 `fastlane.md`，两者不合并。

- 计划文档：`docs/tasks/plan-decision-model.md`
- 确认日期：2026-07-25
- 状态：done（S1–S6 全部完成）

## 1. 范围摘要

- Goal: Jev 从特殊渠道降格为普通能力——provider/endpoint/key 回归 `models.json` 统一体系；`config.decision` 只做决策面选型 + 高/中/低分层指配；装配/运行全链路 fail-open（报错但回落主力，永不阻断会话）。
- Acceptance criteria:
  - `models.json` 模型条目可用 `"role": "decision"` 登记（jingyuan/jev-latest、aliyun/qwen-decision 等均走 provider 段凭据，零旁路）；
  - `config.decision = { model, high/mid/low, threshold, timeoutMs, showInTui }` 生效，旧 `jev` 段自动迁移并警告；
  - 装配期失败（key 缺失/模型不存在/role 未标）→ warning + 路由禁用 + 主力照跑；运行期失败维持 fail-open；
  - wire 抓包测试钉板更新：请求体仍仅 `model/state/questions`，凭据来自 provider 段。
- Out of scope:
  - `mid` 档消费面（首版只存不用）；
  - `decision.model` 与 `low` 跨 provider 混搭的限制（允许，不做校验）；
  - #211 审批辅助消费面（其配置面按 D2 落，本身另立切片，不在本板）。

## 2. 任务台账（纵切片）

| id | slice（可观察成果） | blocked_by | acceptance | touches | size | status |
| --- | --- | --- | --- | --- | --- | --- |
| ✅ S1 | models.json 加载层支持 `role: "decision"` 字段（解析+校验+单测） | — | 单测三臂全绿；全 workspace 0 失败；classify=unit,coverage,ci-check,i18n 全过 | `crates/core` models 加载/类型 | S | done |
| S2 | tracer bullet：`config.decision` 段解析 + 装配器按 D2 语义取 low 为执行目标（decision.model 仅校验 role），端到端跑通一轮路由 | S1 | 集成测试：decision 段装配成功→路由按 low 替换；`decision.model` 无 role 标记→warning+禁用 | `crates/core` config/schema、`crates/runtime/src/router.rs`、`run.rs` | M | done |
| S3 | 装配期 fail-open：key 缺失/模型不存在/role 未标不再启动报错，改 journal+TUI 一次性 warning，路由禁用主力照跑 | S2 | 测试：三类装配失败各自产出 warning 行 + active 模型不替换；会话正常建立 | `crates/runtime/src/router.rs`、`run.rs`、journal/TUI 观测面 | M | done |
| S4 | 传输层去旁路：JevTransport 凭据/endpoint 全部取自 provider 段，删除 `apiKeyRef`/独立 endpoint 解析；wire 抓包测试钉板更新 | S2 | wire 测试绿：header 凭据来自 provider 段、请求体三键不变、`_provider_` 断言更新 | `crates/core/src/provider/jev.rs`、wire 测试 | M | done |
| S5 | 旧 `jev` 段兼容迁移：读到旧段→journal 警告 + 按 D4 映射（cheapModel→decision.low 等），配置不变式逐字节保留测试 | S2 | 迁移单测：旧段→新段等价映射；警告行存在；两版后移除 TODO 留痕 | `crates/core` config 解析 | S | done |
| S6 | schema 文档迁移 `docs/schema/config/jev.md` → `decision.md`，文档地图/索引同步；fastlane 记账收口 | S3, S4, S5 | 文档链接无死链；`scripts/gate.sh` 相关门禁绿 | `docs/schema/config/`、文档地图、`fastlane.md` | S | done |

## 3. 关键路径与并行度

- 关键路径：S1 → S2 → {S3, S4, S5} → S6
- 可并行：S3 / S4 / S5（三者均只依赖 S2，互不依赖，可 fanout）

## 4. 执行记录

| 日期 | 任务 | commit | 门禁 | 结果 | 备注 |
| --- | --- | --- | --- | --- | --- |
| 2026-02 | S1 | `0f16d7d` | unit,coverage,ci-check,i18n | 绿 | ModelDef.role（Execution 缺省 / Decision），非法值 fail-loud + 三语 i18n |
| 2026-02 | S2+S3+S4+S5 | `f97b3ae` | unit,coverage,ci-check,i18n | 绿 | tracer 后四切片连体落地（半成品拆分反而制造中间态）；S3 fail-open 由 IntentRoutedDisabled warning 承载 |
| 2026-02 | S6 | `2007ea6` | unit,coverage,ci-check,i18n,contract | 绿 | decision.md schema + decision-routing.md 设计 + known_keys 补登记；Epic 收口 |

> 备注：S3 台账原文要求「journal+TUI warning」——落地面以 `RunEvent::IntentRoutedDisabled` 一次性事件承载（TUI/日志消费点自事件派发），装配期不写 journal 行（零配置面 journal 语义不变）。
