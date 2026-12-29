# ADR-111：Session 归属、策略继承与兼容迁移判定层（#229 T9）

- 状态：已采纳
- 日期：2026-12-29
- 任务：#229 T9（依赖 T2 领域模型、T7 provenance、T8 Project Memory）
- 前置：ADR-103 §1（Project 默认隔离）、§3（Primary/Child、至多一个 active Primary）、
  §5（Project 级策略只能收紧，不能绕过 sandbox / approval / sensitive / Lane C）、
  §6（旧数据必须可读、迁移失败保留原数据并 fail-closed）；ADR-109（provenance）
- 落地：`crates/core/src/project/binding.rs`（纯判定层，15 个单元测试）
- 轨道：轻轨（契约层，不做 I/O、不建库、不执行迁移）

## 1. 决定

AC-8（provenance）与 AC-9（兼容回滚）要求「Project→Session 绑定、resume/fork、
模型/角色/工具/审批覆盖矩阵、旧数据迁移/回滚」。本 ADR 把其中**可机械判定**的部分
落成四个部件，磁盘与库表改动不在此处：

1. **归属**（`SessionBinding` + `BindingRegistry`）：Session 属于哪个 Project / Thread、
   角色是 Primary 还是 Child，以及 resume / fork 的归属规则；
2. **策略覆盖矩阵**（`PolicyStack` → `EffectivePolicy`）：四层四类，**越具体越优先，
   且只有更严的覆盖才生效**；
3. **兼容迁移**（`migrate_legacy_session` / `migrate_legacy_batch`）：旧会话一律归为
   **未归属**，不猜 Project；模型选择不丢；失败项不吞掉；
4. **跨 Project 污染负例**：读别家归属 ⇒ `CrossProject { owner }`。

不做：不新建 DB 列、不改 `SessionMeta` / `SessionStatus` / `RunState`（与 T3–T8 一致，
只新增类型）；不改 `session::migrate` 的磁盘迁移机制（备份 / 回滚 / 版本链在那边）。

## 2. 归属：`SessionBinding` 与角色

`SessionBinding = { session_id, project_id: Option<String>, thread_id: Option<String>, role }`。

- `project_id = None` ⇒ **未归属**（旧会话迁移后的形态，AC-9「旧数据可读」）。
  未归属只出现在「全部会话」视图，不参与任何 Project 作用域过滤——与
  `SessionMeta.cwd = None`（位置未知、不参与工作区过滤）的既有口径同源。
- `SessionRole = Primary | Child`（ADR-103 §3）。`can_mutate_thread()` 只有 Primary 为真：
  **只有 Primary 能改变 Thread 主状态**，Child 只读、经 Relay 返回结果。

### 2.1 `BindingRegistry` 的判定表

| 操作 | 允许 | 拒绝 |
| --- | --- | --- |
| `bind` 新 id | 写入 | — |
| `bind` 同 id 同 Project | — | `AlreadyBound(id)` |
| `bind` 同 id **不同** Project | — | `CrossProject { owner }`（不静默改绑） |
| `bind` 第二个 Primary 到同一 Thread | — | `PrimaryAlreadyActive { thread_id, holder }` |
| `bind` 多个 Child 到同一 Thread | 允许（Child 不限数） | — |
| `read_for_project` 自己那份 | 返回 | — |
| `read_for_project` 别家的 | — | `CrossProject { owner }`（AC-9 负例） |
| `read_for_project` 未归属 / 不存在 | — | `UnassignedSession(id)` |
| `resume` 同 Thread 的 Primary | 返回 | — |
| `resume` 跨 Thread | — | `NotInThread { session_id, thread_id }` |
| `resume` 一个 Child | — | `RoleNotAllowed` |
| `fork` 从 Primary 派生 Child | 归属**继承**（同 Project 同 Thread） | — |
| `fork` 从 Primary 派生 **Primary** | — | `PrimaryAlreadyActive`（源自己就是该 Thread 的 active Primary；见下注） |
| `fork` 新 id 已占用 | — | `AlreadyBound(new_id)` |
| `fork` 从 Child 派生 Primary | — | `RoleNotAllowed`（只有 Primary 能开启新世代） |
| `fork` 从未归属的源派生 | — | `UnassignedSession`（**不猜 Project**） |
| `assert_can_mutate_thread` 非 Primary | — | `ChildCannotMutate(what)` |

`fork` 的归属**继承**（新 Session 与源同 Project 同 Thread），角色由调用方指定——
这对应「Child 做调查分支」的用法。

**关于「换一个全新 Primary Session 重试」**（T3 `RecoveryPlan::RetryWithNewSession`）：
不在 `fork` 里做。因为源 Session 本身还是该 Thread 的 active Primary，`fork` 出 Primary
会撑 `PrimaryAlreadyActive`（ADR-103 §3：同 Thread 至多一个 active Primary）。换世代的
正确路径是：先把旧 Primary 置为不再 active（或在 `BindingRegistry` 之外由 Thread 状态机
释放），再绑定新的 Primary。`fork` 只管「派生」不管「换世代」——这是 ADR 裁定的边界，
不是实现缺省。

`resume` 只判「能不能 resume」——它**不改**归属（归属不变），也不触碰 journal 重放
（那是 `session::resume::replay` 的事）。

## 3. 策略覆盖矩阵：四层 × 四类

**四层**（宽 → 窄，`PolicyLayer`）：`Global` < `Project` < `Thread` < `Session`。

**四类**（`PolicyOverride`）：`model`（`provider` + `model`）、`role`（`AgentRole`）、
`tools`（`allow` / `deny` 名单）、`approval`（`ApprovalPolicy` 六档）。
`None` = 该层不设，继承上一层。

**合并规则（这是本 ADR 的核心裁定）**：

| 类别 | 规则 | 理由 |
| --- | --- | --- |
| `model` | **最具体的一层说了算** | 换模型不是放宽权限，是选执行体（对应 `SessionMeta.model_provider/model_name` 的既有语义：`None` ⇒ 跟随全局） |
| `role` | **最具体的一层说了算** | 职责标签，不是权限 |
| `tools` | **逐层收紧**：`deny` 取并集、`allow` 取交集 | 「拒绝」是安全断言，任何一层拒绝都生效；`allow` 两层都设时取交集（更窄） |
| `approval` | **取最严的一档**（不是最具体说了算） | ADR-103 §5：Project 级策略只能收紧，不能绕过审批；具体层**不能**放宽全局的严 |

### 3.1 `ApprovalPolicy` 的严格度全序

```text
Interactive (0) < AutoApprove (1) < Auto (2) < Strict (3) < DenyReadonly (4) < DenyBash (5)
```

与 `tools::approval::ApprovalMode` 六档同口径的**策略面镜像**（本层是纯判定层，
不依赖 `tools`；映射由接线方负责）。`stricter()` 取更严；`resolve_policy` 用
`>` 比较：**已更严则保持原档与原来源层**（放宽被拒，来源仍指向设下最严的那一层）；
**等严时取更具体的那一层作来源**（`model`/`role` 的「最具体优先」同口径）——
两层都设了同一档时说「来自最早那层」是任意的（取决于遍历顺序），不可作诊断信据。

`tools` 的 `is_allowed`：**deny 优先**（在 deny 里 ⇒ 拒）。`allow` 是
`Option<Vec<String>>`：**`None` = 该层不设允许名单（不额外限制）；`Some(vec![])`
= 该层要求「什么都不允许」**。这个区分是必需的——两层 allow 交集为空时（例：
Global `[bash]` ∩ Thread `[fs_read]`）若退回 `None`，会从「只有 bash」锠变成
「全部允许」（**提权**）；交集为空必须产出 `Some([])`（`allow_nothing` 构造器）。
两层都 `None` ⇒ `None`（无限制）；一层 `None` ⇒ 取另一层。

### 3.2 provenance（AC-8）

`EffectivePolicy` 每项都带「来自哪一层」：`model: (ModelPolicy, PolicyLayer)`、
`role: (AgentRole, PolicyLayer)`、`approval: (ApprovalPolicy, PolicyLayer)`；
`tools` 额外带 `tools_from: Vec<PolicyLayer>`（**哪些层参与了收紧**，从宽到窄）。
`view()` 输出可诊断文本（`policy provenance:` 开头，逐项一行）；测试断言来源层正确
且空栈输出 `unset` / `unrestricted`。

## 4. 兼容迁移（AC-9）

`LegacySession = { session_id, cwd, model_provider, model_name }`（v1–v3 `SessionMeta`
的投影）。`migrate_legacy_session` 的裁定：

- **一律归为未归属**（`project_id = None`、`thread_id = None`、角色 `Primary`）——
  **不猜 Project**：`cwd` 存在也**不**据此推断 Project（与 ADR-103 §1 ③「文件在
  Workspace 里不自动成为 Project 知识」同一条边界）；
- **模型选择不丢**：`model_provider` + `model_name` 都在 ⇒ 迁进 `PolicyOverride.model`
  （Session 层策略）；只有一半（只有 provider 没 model）⇒ 不丢也不造，`None`；
- `note` 字段记录「为什么这样归」（可审计）：有模型选择 / 无模型选择两种措辞。

`migrate_legacy_batch` 逐条判定，**失败项收集**（`failed: Vec<(String, BindingError)>`）
不静默吞掉：`all_ok()` 为假、`requires_rollback()` 为真 ⇒ 调用方须保留原数据并
fail-closed（AC-9）。空 `session_id` 是失败项。

**迁移后怎么进 Project**：唯一入口是**显式绑定**（`SessionBinding::bound` 或
`BindingRegistry::bind`），测试断言「迁移后的旧会话可被显式绑定，绑定后才参与
`sessions_of(project)` 作用域过滤」。

## 5. 与既有代码的边界

| 既有面 | 裁定 |
| --- | --- |
| `SessionMeta` / `SessionStatus` / `RunState` | **不改**（只新增类型，与 T3–T8 一致）；本层的 `SessionBinding` 是 Project 归属的独立记录，不是 `SessionMeta` 的字段 |
| `session::migrate`（磁盘 schema 迁移） | **不改**：备份 / 回滚 / 版本链 / `MigrationStep` 机制保持原样；本层只判「这条旧记录该被归成什么」 |
| `session::resume`（journal 重放） | **不改**：本层的 `resume` 只判归属与角色，不做重放 |
| `tools::approval::ApprovalMode` | **不改**：本层是策略面镜像（`ApprovalPolicy`），不替换、不改变现有审批闸门 |
| `tools::sandbox` / `sensitive` / `blast_radius` | **不改**：唯一安全闸门；本层策略只能收紧（`approval` 取最严、`tools` deny 取并集），**不能**绕过 |
| `lane_c_allowed` | **不改**：Session 级授权记忆，不提升为 Project 策略（ADR-103 §5） |

## 6. 后果与未接面

- **未接线**：`SessionMeta` 尚未带 Project 归属列；`SessionStore` 尚未读写
  `SessionBinding`；DB schema 仍是 v3。落盘与接线归 T10（CLI/TUI 最小表面）与
  后续存储面。
- **未接 CLI/TUI**：没有「创建/选择 Project」「把旧会话绑进 Project」的命令面（T10）。
- **未接真实策略消费**：`resolve_policy` 的 `EffectivePolicy` 尚未被 `agent::run`
  读取（接线归 T10）；当前只是可测的判定层。
- **不做**：跨 Workspace 访问的显式授权判定（ADR-103 §1 ② 只说「必须显式授权」，
  授权载体不在本 T 的范围）；Project 级审批策略对象 `ProjectApprovalPolicy`
  （ADR-103 §5 提到另建，本 T 只给 `ApprovalPolicy` 的覆盖矩阵语义）。
