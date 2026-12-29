# ADR-101：「中途叙述即停工」续跑守卫——连续计数而非累计计数

- 状态：Accepted（2026-12-28）
- 关联：业主实测「Linux 上会话无法连续到达交付契约、中途停下」（轻轨）

## 背景

`AgentLoop::run` 在模型做过工具调用（`executed > 0`）后，若某一轮模型只输出一段纯文本
叙述、没有交付契约（四节编号报告），旧实现直接把它当最终答复、以 `completed` 收尾。
长任务里模型习惯「做一段工具 → 输出一段进度叙述」，于是任务未完成就停工，用户被迫反复
手动输入「继续」。

会话 journal（`~/.soxbot/sessions/2eebaa2e-…jsonl`）实测：守卫续跑 3 次后，每次模型都
确实继续执行了 11–21 个工具轮，但第 4 次叙述到来时计数已达上限，run 以 `completed`
收尾——而任务实际未完成。

## 决定

1. **守卫位置**：`run.rs` 主循环，纯文本轮且 `executed > 0` 且
   `!text_round_is_delivery(text)` ⇒ 叙述入史、注入提醒、派发
   `RunEvent::ContinueNoContract { attempt, max }`、续跑；否则接受为最终答复。
2. **计数语义 = 最近连续叙述轮数**：`continue_total` 在**每个有工具执行的轮结束后清零**。
   这是本 ADR 的核心决定——旧实现只在声明处初始化、仅在守卫触发时 `+= 1`，从未重置，
   语义退化为「整个 run 累计 N 次叙述」，与文档声称的「连续 N 次」不符。
3. **上限**：`MAX_CONTINUE_WITHOUT_CONTRACT = 3`（`agent` 模块公开导出，事件载荷
   `max` 与之同源，呈现面不另查常量）。
4. **呈现面文案分离**：`ContinueNoContract` 与 `GuardianRestart` **不同源、不得共用文案**
   ——前者是轮内未交付续跑（无退避、上限来自事件载荷），后者是整轮错误后的运行级续跑
   （`MAX_RESTARTS`、带退避）。TUI 走独立键 `AgContinueNoContractNotice`（三语），
   由测试 `continue_no_contract_pushes_distinct_notice_from_guardian_restart` 钉住。
5. **journal 留痕**：新 kind `run.continue_no_contract`，存结构 `{attempt, max}`，
   不存渲染句（#169 T4-C 判例）；回放白名单同批对账。

## 兼容性结论

全部为**只增 / 行为收紧**：

- 新公开导出：`RunEvent::ContinueNoContract { attempt, max }`、
  `agent::MAX_CONTINUE_WITHOUT_CONTRACT`、`agent::text_round_is_delivery`（经
  `pub use` 导出）；`AgentLoop` 新增公开字段 `delivery_guard`；`runtime` 新增
  `RunOverrides.subagent`，`run_once_with_prompt` 签名末位新增 `delivery_guard: bool`。
- journal 新 kind `run.continue_no_contract`（只增不改，旧会话无此行、回放不受影响）。
- 无 `.proto` 改动；无 config 新键。
- **可观测的行为变化**：工具轮后一段无契约的纯文本叙述，从「被接受为最终答复」变为
  「入史 + 提醒 + 续跑」；连续 3 次仍无契约才接受为最终答复。
- **子代理 run 不受守卫**：delegate 派生的子 Run 经 `runtime::run_once` 同一入口构造
  `AgentLoop`，其最终答复是给父 run 的结果、天然不是四节契约。若守卫对它启用，每个
  子代理至少多烧 `MAX_CONTINUE_WITHOUT_CONTRACT` 次模型请求（实测 runtime 13 个
  delegate 端到端测试从 1.8s 膨胀到 349s，全部因续跑耗尽脚本后重试退避）。因此
  `AgentLoop` 新增 `pub delivery_guard: bool`（`new()` 缺省 `true`），
  `RunOverrides` 新增 `pub subagent: bool`（缺省 `false`），`run_delegate_child`
  置 `subagent = true` ⇒ `delivery_guard = false`；`run_once_with_prompt` 新增末位
  参数 `delivery_guard: bool`（顶层调用点传 `!overrides.subagent`，兼容入口传 `true`）。
  advisor / council 成员走自由函数，不经 `AgentLoop::run`，本就不受影响。
- 既有测试脚本若以「工具轮 → 无契约叙述」收尾，需补契约段；注意拼接边界——
  `sse_content` 对多段正文**无换行拼接**，契约段若粘在前一句行中，首节 `1.` 不在行首，
  `text_round_is_delivery` 判非交付。`CONTRACT_TEXT` 已自带前导换行。

## 门禁

classify-change 机械选择：`unit, coverage, ci-check, i18n` + `contract_check=1`
（本 ADR 即为 L2 准入说明）。
