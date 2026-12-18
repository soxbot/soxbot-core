# Plan — Lane C 由硬拒改为可放行（`lane-c-option`）

> 产出自 `socratic-plan` 访谈确认稿（业主明示确认后才算定稿）；下游拆解走 `to-backlog`。

- 状态：confirmed
- 确认日期：2026-07-19

## Plan summary

- Goal: 远端分支删除等 Lane C 操作不再被代码写死拒绝；凡有交互面的场合一律给出「放行 / 拒绝」选项，由业主当场决定。
- Constraints: ADR-052 / ADR-059 的「Lane C 硬拒」「`laneCConfirm` 配置键」被本计划取代，需新 ADR 记录变更依据；R3 不适用（放宽的是审批交互，不是门禁或测试）。
- Acceptance criteria:
  - AC-1 `ask` / `auto` / `strict` 三档下，L1–L6 任一条目命中时弹出确认框，`y` 放行本条、`n` 拒绝、`a` 放行并按完整命令文本记住本条。
  - AC-2 `bypass` 档下 Lane C 直接放行，`/policy` 视图与帮助文本明示「bypass = 含难逆操作在内全部放行」。
  - AC-3 命令替换体内含 Lane C 命令时同样弹出确认框，展示原始完整命令并附一行「含命令替换，执行结果取决于 `…` 内的输出」。
  - AC-4 删除 `approval.laneCConfirm` 配置键及其相关规则（含「写该键判 Lane C」），旧配置文件残留该键时忽略并给一行提示，不报错。
  - AC-5 无交互面（`deny-bash`、无 TTY、非交互模式）时 Lane C 仍硬拒。
  - AC-6 单元测试覆盖：三档询问、bypass 放行、嵌套体询问、会话级放行按命令文本记忆、配置键移除后兼容。
- Out of scope: Lane A / Lane B 行为；非 bash 工具的审批。
- Decisions taken:
  - D1 询问的档位 = `ask` / `auto` / `strict`（1C 在可行范围内的含义）。
  - D2 范围 = L1–L6 全部，含 L5 改凭据。
  - D3 嵌套命令体由硬拒改为询问（3B/6B）；原「写配置键」条目随 D4 消失。
  - D4 删除 `laneCConfirm` 配置键。
  - D5 `bypass` 下 Lane C 直接放行（取代 ADR-052 的「难逆车道不开道」）。
  - D6 嵌套命令的确认框展示原始命令 + 一行替换提示（10A）。
  - D7 会话级放行按完整命令文本记忆（11B）。
  - D8 非交互面保持硬拒。
- Open items: 无。
- Slices: S1 配置键删除与兼容 / S2 交互档询问 + 会话记忆 / S3 嵌套体询问与确认框文案 / S4 bypass 放行与 `/policy` 文案 / S5 ADR 与文档同步。

## 访谈记录

| 轮次 | 前沿决策 | 业主答复 |
| --- | --- | --- |
| R1 | Q1 档位范围 / Q2 是否含 L5 / Q3 补充条目 / Q4 配置键 | 1C 2A 3B 4C；并质疑 bypass 为何仍拒 |
| R2 | Q5 bypass 行为 / Q6 嵌套体 / Q7 交互档范围 / Q8 会话级放行 | 5C 6B 7A 8B |
| R3 | Q9 bypass 落地方式 / Q10 确认框呈现 / Q11 记忆粒度 | 9A 10A 11B |

> 已知影响（R3 事实核查）：缺省档为 `bypass`，D5 落地后缺省配置下 `rm -rf`、`push --force` 等不再有任何拦截；业主知悉并裁决。
