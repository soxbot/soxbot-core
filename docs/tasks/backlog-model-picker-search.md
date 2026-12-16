# Backlog — 模型选择器搜索 + `/model` 全 provider 补全（`plan-model-picker-search` 拆解）

> 产出自会话确认稿（业主 2026-12-16 回复「A」确认 Q1=A 子串匹配 / Q2=A 全部选择器 /
> Q3=A 一律 `provider/model` / Q4=A Esc 先清查询；「开始迭代」授权开工）。
> 本文件是该计划的**本地任务唯一真相源**（R5）；提交记账仍走 `fastlane.md`，两者不合并。

- 计划文档：会话确认稿（无独立 plan 文件；决策四项已在会话中固化）
- 确认日期：2026-12-16
- 状态：done

## 1. 范围摘要

- Goal: `ctrl+l` / `/model` 模型选择器支持直接打字过滤；`/model ` 补全列出**全部 provider**
  的模型（`provider/model` 形态），文本写法 `/model provider/model` 同步打通。
- Acceptance criteria:
  - AC1: 任意选择器（模型/会话/设置/登录）打开后直接打字即过滤（大小写不敏感子串），
    Backspace 删字符，查询非空时 Esc 先清空查询；标题行如实显示当前查询。
  - AC2: `/model ` Tab 补全含全部 provider 的模型（`provider/model`，排序与选择器一致
    ，`auto` 保留字仍首位）；`/model <provider>/<model>` 文本提交走全量校验并跨 provider 切换。
  - AC3: 受影响门禁全绿（轻轨）；现有断言按新规则改写（非放宽）。
- Out of scope: 模糊子序列匹配（Q1 已裁=A）；补全菜单内直接打字过滤（本轮只做提交侧
  文本路径打通，补全菜单交互不变）；`--list-models` CLI 行为不变。

## 2. 任务台账（纵切片）

| id | slice（可观察成果） | blocked_by | acceptance | touches | size | status |
| --- | --- | --- | --- | --- | --- | --- |
| S1 | 选择器打开即可打字过滤：标题行显示 `/ 查询`，过滤大小写不敏感子串，Esc 先清查询；模型/会话/设置/登录选择器全部生效 | — | `picker.rs` 新增单测（过滤/退格/Esc 语义/选中归零）+ `p2_picker_flow_*` 全链路测试增补打字路径 | `crates/shell-tui/src/picker.rs`、`strs.rs`、`crates/cli/src/tui_session.rs` | M | done |
| S2 | `/model ` 补全列全 provider（`provider/model` 形态、排序同源），文本 `/model <provider>/<model>` 可提交并跨 provider 切换 | — | 改写 `p4b_arg_completions_cover_the_named_commands` + 新增跨 provider 提交测试 | `crates/cli/src/tui_session.rs` | S | done |

> 纪律（to-backlog §1–§2）：S1 与 S2 无依赖可并行，但同文件（`tui_session.rs`）——实际顺序执行 S1 → S2。

## 3. 关键路径与并行度

- 关键路径：S1 → S2（文件同址，顺序执行）
- 可并行：无

## 4. 执行记录

| 日期 | 任务 | commit | 门禁 | 结果 | 备注 |
| --- | --- | --- | --- | --- | --- |
| 2026-12-16 | S1+S2（同提交） | `6d3c780` | unit,coverage,ci-check,i18n,check-lane-c | 全绿 | 连带回归修复 3 个既有测试（选择器吞键语义变化）；coverage 首跑 flake 复跑绿 |

> 每完成一条：本表追加一行 + §2 状态改 `done` + `fastlane.md` 记一行。