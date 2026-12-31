# ADR-131：#232 M1 装配抽取——TUI 与 daemon 共用同一个装配函数

- **状态**：accepted（轻轨，2026-12-30）
- **日期**：2026-12-30
- **关联**：Epic #232（执行核统一）· ADR-002 第 3 条（「TUI 也是客户端」）· ADR-042 理由 6

## 1. 背景

Epic #232 的第一格（M1）要消掉的是这一条缝：

| 装配面 | TUI（进程内） | daemon（`run_driver.rs`） |
| --- | --- | --- |
| `role_prompt` | 有 | **`None`** |
| `role_policy` | 有 | **`None`** |
| `McpPool` | 有 | **`None`** |
| `role_name`（can_delegate 门控） | 有 | **`None`** |

四个 `None` 的意思是：**同一条 goal 从 daemon 入口跑，拿到的能力少于从 TUI 跑**。
ADR-002 第 3 条与 ADR-042 理由 6 都已 accepted，但代码没跟上。

## 2. 裁定

### 2.1 新增 `crates/runtime/src/assembly.rs`——**唯一**装配点

| 装配面 | 函数 | 副作用 |
| --- | --- | --- |
| 角色（提示 + 工具策略 + 名字） | `assemble_role` | 无（只读文件） |
| 技能根 | `assemble_skill_roots` | 无 |
| MCP 规格（`mcp.json` 基线 + 旗标覆盖） | `mcp_specs` | 无 |
| MCP 池（真起进程 + 握手） | `build_mcp_pool` | **有** |

**为什么把「规格」与「池」拆成两个函数**：AC-1 要求「同一输入下两处答案必须相等」的断言。
`build_mcp_pool` 会 spawn 子进程，混进相等断言会把进程副作用带进判据。拆开之后
`mcp_specs` 是纯函数（可比、可断言），`build_mcp_pool` 只做「有副作用的那半」。

`RoleAssembly` / `McpSpecs` 都实现 `PartialEq`——**相等是结构体的内在能力**，
测试才不必退化成「看起来一样」。

### 2.2 daemon 侧四个 `None` 清零

`RunDriver` 新增三个字段（**都是选填，缺省 ⇒ 与 #232 之前逐字节一致**）：

| 字段 | 来源 | 缺省 |
| --- | --- | --- |
| `role` | `config.role`（新键，见 2.3） | `None` = 无角色 |
| `mcp_no_mcp` | daemon 无 CLI 旗标 ⇒ `false`（读 `mcp.json` 基线） | `false` |
| `mcp_servers` | 同上 ⇒ 空 | 空 |

执行前调 `assemble_role` / `mcp_specs` / `build_mcp_pool`，把结果喂给
`run_once_in_session` 的四个实参（`role.prompt` / `role.policy` / `role.name` / `mcp_pool`）。

**装配失败 ⇒ 该 Run 判 `Failed`（fail-closed）**：不静默降级成「无角色 / 无 MCP」——
那会让业主以为角色策略生效了、实际工具全开。错误经既有 `RunStateChanged(Failed)`
回流（`detail` 带原因），不 panic。

### 2.3 新增 `config.role` 键（**因为 daemon 此前没有角色来源**）

这是本轮唯一的新配置键，加它的理由是**事实缺口**而不是设计偏好：

- TUI 的 `/role` 只改进程内 cell（会话级，不落盘）；
- `--role` 只作用当次进程；
- daemon 于是**没有任何途径**知道「默认角色是什么」——所以四个参数只能写 `None`。

`config.role`（`Option<String>`，camelCase，`known_keys` 与 `json_schema` 均已登记）把
「默认角色」落成**跨入口可见的事实**。`None` = 无角色（零行为变化）；`--role` / `/role`
仍可覆盖（会话级优先）。合法性与其它键同款：装配期 fail-loud，不静默降级。

### 2.4 TUI 侧改为调用同一个函数

- `-p` 面：`load_role` + `load_role_policy` + `merge_cli_selection` 三段 ⇒ 一次 `assemble_role`。
- TUI 每轮面（`run_tui_round`）：同样换成 `assemble_role`（每轮重载语义保持）。
- `tui_session::build_skill_roots` ⇒ 转调 `assemble_skill_roots`。
- `main::build_mcp_pool` ⇒ 转调 `mcp_specs` + `build_mcp_pool`。

语义逐字保持：未知角色 / sidecar 非法 ⇒ 打印已本地化错误 + 退出 2；CLI 选择与角色策略
**合流**（不合流会被角色策略重载冲掉，CLI-6 登记的缺陷形态）。

## 3. 判据

| TC | 断言 |
| --- | --- |
| TC-AC1-1 | `assemble_role` 同输入两次调用**逐字段相等**（`PartialEq`，非 `is_some`）；换角色必不同（反向对照） |
| TC-AC1-1 | 无角色 ⇒ 三者全 `None`；角色缺失 ⇒ `Err`；无 sidecar ⇒ `policy = None`；`-nt` ⇒ `policy = Some` 且 `cli_no_tools` 为真 |
| TC-AC1-1 | 技能根：`no_skills` ⇒ 空；附加根必改变结果 |
| TC-AC1-1 | MCP：`no_mcp` ⇒ 空；同名旗标**覆盖 + 告警**；缺 `=` 的旗标 ⇒ `Err`；空规格**不 spawn**；坏 `mcp.json` ⇒ `Err` |
| TC-AC1-2 | **daemon 侧结构断言**：生产段含 `assembly::assemble_role(` / `mcp_specs(` / `build_mcp_pool(`，四个实参为装配结果，且旧的 `None, // 角色提示` 与「daemon 首版无 role 面」注释**不得残留** |
| TC-AC1-2 | **TUI 侧结构断言**：`main.rs` 生产段含 `soxbot_runtime::assembly::assemble_role(`（≥2 个调用点——`-p` 面 + 每轮面）与 `mcp_specs(` |
| TC-AC1-2 | `config.role` 在 `known_keys` 中；缺省 `None` |

测试：`crates/runtime/src/assembly_tests.rs` 13 条 + `run_driver.rs::m1_assembly_tests` 4 条。

**实测**：`cargo test -p soxbot-runtime --lib` **548 passed / 0 failed**；
`cargo test -p soxbot-core --lib` **1553 passed**（改了 `mcp.rs` 的 `PartialEq` 与 i18n 文案表）；
`cargo test -p soxbot-cli --lib` **706 passed**（TUI 侧行为零变化）。

## 4. 不做 / 边界（诚实登记）

- **AC-2「`run_once_in_session(` 全仓只 1 个调用点」未达成**：现状是
  `run_driver.rs` 1 处 + `run.rs` 2 处（`run_once` 的委托）+ `cli/main.rs` 2 处（`-p` 面与
  每轮面）。本轮只把**装配**收到一处，**调用点**的收敛属 M4（TUI 迁为协议客户端）——
  那时 TUI 不再进程内直调。
- **`custom-commands` 未进共享装配**：核实后发现它不在 `run_once_in_session` 的参数面上
  （TUI 侧用 `CustomCommands::discover` 只做斜杠补全与执行，不进装配）；本 Epic 的
  AC-1 提到它，但今天它不是装配面的一部分——**如实记为「不适用」而不是假装修好**。
- **`config.role` 只有 daemon 读**：TUI 侧仍优先用 `--role` / cell，未回读 `config.role`
  （那会改变「`/role` 只作用会话」的既有语义）。是否让 TUI 也取 config 兜底，属 M4 的裁定。
- ~~**M2/M3/M4/M5 未做**~~ → **已全部完成**（ADR-132/133/134 协议补宽与投影、ADR-135–146 TUI 迁协议、
  ADR-138/148 守卫入 CI）。**本 ADR 写于它们之前**，此处保留原句并标注后续状态：
  M2 的 8 类请求里 6 实现（`SessionDelete` → **#233**、`ArtifactsList` → **#234**）；
  M4 主体（协议回放、`EventsResume` 补齐、`TuiDocument` 富块）见 ADR-141/142/143/145。

## 5. 结果

monkey-see：装配同源（AC-1）达成；**装配函数唯一**（AC-2 的装配面部分）达成；
**调用点唯一**仍是 M4 的前置。Epic #232 的 M1（T1+T2）完成。
