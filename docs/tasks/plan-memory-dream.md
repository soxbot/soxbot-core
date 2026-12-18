# Plan：约束库离线复核（dream）

> 状态：**已定稿**（业主 2026-12-09 访谈确认三轮 12 项决策；定稿后 O1/O2 按推荐拍板，计入 D13/D14，共 14 项）｜ 日期：2026-12-09
> 流程：socratic-plan 产出 → 业主确认后 `to-backlog` 拆台账。
> 依据：Anthropic *The components of agent memory*（离线巩固 / 用 transcript 核对笔记 / 记忆必须可校对）。

## 1. 立项理由（现场证据，非推断）

**F2 现场**：`~/.soxbot/constraints.json` 现有 2 条约束，两条文本都是 `Run 已取消（已产出部分保留）`：

| id | text | source_verdict | hits | misses |
| --- | --- | --- | --- | --- |
| `lc-8b2a92e1c43f54ef` | Run 已取消（已产出部分保留） | `unit=sub-10-1 verdict=blocked attempt=1` | 0 | 2 |
| `lc-8b2a93e1c43f56a2` | Run 已取消（已产出部分保留） | `unit=sub-10-2 verdict=blocked attempt=1` | 0 | 2 |

根因：`distill()`（`crates/core/src/agent/learning_edge.rs:413`）取 `REASON` 首行作约束主体；而取消/失败路径的 REASON 是固定文案，不含任何可行动指导。这是文章里 **"memorized wrong from the start"** 的现场版——约束**从诞生那刻就是垃圾**，且只靠 miss 计数被动淘汰（再有 1 次 miss 才自动清）。约束库里没有任何纠错回路。

**F4**：`ConstraintStore::remove(id)` 至今只有测试调用（`learning_edge.rs:334` 注释宣称的 `/constraints` 审阅面在仓库中并不存在，全仓无该命令注册）——**人没有手动处置通道**。

**F3**：transcript 在 `~/.soxbot/sessions/` 有 **267 个 JSONL**（append-only、带 seq），`delegate.verdict` 事件（`crates/runtime/src/run.rs:572`）记录了 `unit`/`verdict`/`attempt`，可作 ground truth 反查。

**结论**：soxbot 已建好"在线蒸馏 + 配额 + 衰减"半边（#208 M4 / #209 L1），缺"离线复核"这半边。本计划补它。

## 2. Plan summary

- **Goal**：新增离线复核通道 `soxbot runtime dream`——读 `constraints.json`，按 `source_verdict` 反查原始会话 transcript，由模型逐条判断「保留 / 改写 / 淘汰」，默认只出报告，`--apply` 才落盘（写前备份）。
- **Constraints**：
  - 不改 `LearnedConstraint` 数据结构、不改 `constraints.json` 格式（downstream 零变化）；
  - 改写文本受既有 `CONSTRAINT_MAX = 200` 字符约束，超限视为不可解析；
  - 不新增配置项（复用 `config.json` 既有默认模型链）；
  - 铁律 R1–R6 不触碰；不引入新存储（复用 `.bak` + journal 事件面）。
- **Acceptance criteria**：
  1. 不加 `--apply`：只打印建议报告，`constraints.json` 字节级不变（有回归测试）；
  2. 加 `--apply`：写前生成 `constraints.json.bak-<ts>`（沿用 `~/.soxbot/` 既有命名，如 `config.json.bak-20261008-101417`），写入后三态生效；
  3. 模型不可用 / 输出不可解析：**fail-closed**——不改库，打印明确错误，**非 0 退出码**；
  4. 反查不到 `source_verdict` 对应会话的约束：**默认保留**并在报告里标 `no-source`，**不送模型判定**；
  5. `--max-items` 默认 **16**，超出截断并明示；
  6. 落痕：控制台报告 + `.bak` + source 会话 journal 追加 `constraint.lifecycle` 事件（`action=reviewed`）；`scripts/classify-change.sh` 选出门禁全绿；fastlane 记账。
- **Out of scope**：会话启动自动跑 / 定时任务（D7）；改 `pattern.tool` 范围（D9）；新建 slash 命令；改 `distill()` 的抽取规则（本计划只做复核，不做蒸馏器改造——蒸馏器的问题另案）；`action=reviewed` 之外的消费方改动（`eval.rs` 只筛 `action=learned`，新串不误触发）。
- **Decisions taken**：
  - **D1 = A**：产出形态 = 只出报告，由 `--apply` 显式确认才写入。弃自动执行 / 只读体检。
  - **D2 = B**：判断者 = **模型**（读 transcript 自由判断），非机械规则。弃机械为主 / 两层混合。
  - **D3 = A**：输入范围 = 全部 `constraints.json` + 按 `source_verdict` 反查对应会话 journal（最小够用）；**不**全量扫会话。
  - **D4 = A**：通道 = `soxbot runtime dream` 子命令（挂既有 `RuntimeSub`）；弃 slash 命令 / 独立脚本。
  - **D5 = A**：安全阀 = 写前备份 `constraints.json.bak-<ts>` + 默认 `--dry-run` 行为、显式 `--apply` 才写。
  - **D6 = A**：模型来源 = 复用 `config.json` 既有默认模型链，一批一次调用，`--max-items` 控量。
  - **D7 = C**：模型失败 = 重试后 fail-closed 非 0 退出（不落盘）。
  - **D8 = A**：留痕 = 控制台报告 + `.bak` + journal `constraint.lifecycle{action=reviewed}`。
  - **D9 = A**：子命令名 = `dream`。
  - **D10 = A**：触发方式 = **只手动 CLI**，不接会话启动、不接定时。
  - **D11 = A**：模型可改写边界 = 三态（保留/改写/淘汰），改写 ≤200 字符（超限按不可解析失败处理）。
  - **D12 = A**：默认参数 = `--max-items 16` / 重试 2 次 / `no-source` 保留不送模型。
  - **D13 = A**（定稿后拍板，原 O1）：`action=reviewed` 事件写到**来源会话**；`no-source` 不写 journal。
  - **D14 = A**（定稿后拍板，原 O2）：**不改 payload 结构**，detail 只进报告与 `.bak`。
  - **O1 = A → D13**：`action=reviewed` 的 `constraint.lifecycle` 事件**写到该约束的来源会话**（按 `source_verdict` 反查到的那个 `session_id`，D3 的定位过程直接复用）；`no-source` 约束无会话可写 ⇒ 只报告 + `.bak`，不写 journal。理由：dream 不在会话内运行而 `SessionStore::append_event` 需 `session_id`（`crates/core/src/session/store.rs:717`）；写来源会话不新增非用户会话。弃：新建 `dream` 会话集中承载。
  - **O2 = A → D14**：**不改 `constraint.lifecycle` payload 结构**（现为 `{id, action, discard_reason}`，`run.rs:583`）；`reviewed` 的三态与改写前后只进控制台报告与 `.bak` 对比，不扩 event schema（避免动 `eval.rs` / `/logs` 消费面）。弃：把原因串塞进 `discard_reason`（语义错位）。
- **Slices**：
  - **S1** core：复核数据结构 + 模型调用封装 + 三态解析（`DreamOutcome` / 200 字符校验 / 不可解析判失败）+ 纯函数单测（输入构造、输出解析、fail-closed 分支）。**阻塞 S2、S3**。
  - **S2** core：source 反查（`source_verdict` → 会话 journal 定位）+ `ConstraintStore` 写入面（备份 / apply / 改写落盘）。
  - **S3** cli：`RuntimeSub::Dream` 参数解析（`--apply` / `--max-items`）+ 分支接线 + 帮助/i18n 三语 + 测试（接 O1 结论落地 journal 事件）。

## 3. 决策记录（访谈轮次）

| 轮次 | 前沿决策 | 业主答复 |
| --- | --- | --- |
| R1 | Q1 产出形态 / Q2 判断者 / Q3 输入范围 / Q4 通道 | 1B 自动执行 / 2B 模型判断 / 3A 反查会话 / 4A CLI 子命令 |
| R2 | Q1 安全阀 / Q2 模型来源 / Q3 失败模式 / Q4 留痕 / Q5 命名 | 1A 备份+dry-run / 2A 复用默认链 / 3C 重试后 fail-closed / 4A 控制台+.bak+journal / 5A `runtime dream` |
| R3 | Q1 触发方式 / Q2 改写边界 / Q3 默认参数 | 1A 只手动 / 2A 三态≤200 / 3A 三项同意（max-items 16、重试 2、no-source 保留） |

## 4. 风险

- **模型改写文本可能更差**：三态 + 200 字符 + `--apply` 显式确认 + 备份可回滚，四层兜底；`reviewed` 留痕可审计。
- **`no-source` 比例高**：`sessions/` 会随保留策略清理，老约束可能反查不到——届时表现为"都保留不送模型"，不会误删（fail-safe 方向正确）。
- **子命令接线成本**（F9）：`RuntimeSub` 枚举 + `args.rs` 解析 + `main.rs` 分支 + 帮助 + 三语 i18n + 测试，见台账 S3。
- **模型判断的不可复现性**：同一库两次 dream 可能给出不同建议——所以默认只报告、落盘要 `--apply`。
