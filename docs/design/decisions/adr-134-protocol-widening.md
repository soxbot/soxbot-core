# ADR-134：#232 M2 协议补宽——GUI 所需 8 类请求面（本 ADR 交付 5 类；余 2 类后由 ADR-155/156 补齐）

- **状态**：accepted（轻轨，2026-12-30）；**后续**：`session.delete` → ADR-155，`artifacts.list` → ADR-156 ⇒ **8/8 已实现**
- **日期**：2026-12-30
- **关联**：Epic #232（执行核统一）· ADR-131/132/133

## 1. 背景

Epic #232 §4.3 **D2**：协议只有 22 个消息，**没有一处**能让客户端问「有哪些模型/技能/角色」
「读一项配置」「跑一次 doctor」「改会话标题」。GUI（ADR-042 理由 6 = daemon + IPC 之上的
薄视图）拿不到这些就等于只有半张脸。

## 2. 裁定

### 2.1 新增 8 个请求 + 5 个应答消息（客户端 102~109 / 服务端 155~159）

| 请求 | 编号 | 应答 |
| --- | --- | --- |
| `ConfigGet{key}` | 102 | `ConfigValue{key,value,source}` (155) |
| `ConfigSet{key,raw_value}` | 103 | `SwitchApplied`（复用既有） |
| `ModelsList` | 104 | `ModelsPage{models[],default_id,default_provider}` (156) |
| `SkillsList` | 105 | `SkillsPage{skills[],roots[]}` (157) |
| `RolesList` | 106 | `RolesPage{roles[]}` (158) |
| `DoctorGet` | 107 | `DoctorReport{checks[]}` (159) |
| `SessionRename{session_id,title}` | 108 | `SessionMetaInfo`（复用既有） |
| `SessionDelete{session_id}` | 109 | **`Error(UNSUPPORTED)`**（见 §2.3） |

编号取自 `envelope.proto` 既有 reserved 区间（客户端 102..119 → 用到 109，剩余 110..119 仍 reserved；
服务端 152..154 是 M3 占的，本轮用 155..159）。**只增不改**。

### 2.2 实现口径：直接调既有函数，**不重写一份判定**

| 请求 | 调的函数 |
| --- | --- |
| `ConfigGet` / `ConfigSet` | `config_ops::get` / `config_ops::set`（值域 fail-closed 与 CLI 完全同源） |
| `ModelsList` | `ModelsConfig::load`（`models.json`）+ `Config::load`（默认模型） |
| `SkillsList` | `assembly::assemble_skill_roots` + `prompt::discover_skills` |
| `RolesList` | `prompt::list_roles` |
| `DoctorGet` | `doctor::run`（逐项 `CheckLine` → `DoctorCheck`） |
| `SessionRename` | `SessionStore::rename_session` + `state::meta_to_wire` |

失败一律走既有 `Error{code,message,detail}`（不静默、不降级成空列表）。

### 2.3 `SessionDelete` **显式 UNSUPPORTED**（诚实降级）

查证：`SessionStore` **没有** `delete_session`（只有 `rename_session` / `fork_session` 等）。
Issue §4.4 列的「session delete」缺的不只是消息**还有 store 语义**。

三个选项：① 假装删成功（返回 `SessionMetaInfo`）；② 造一个删除语义（改 DB + 级联清理 journal/
runs/artifacts）；③ 显式 `UNSUPPORTED`。

选 ③。理由：② 是新功能不是协议补宽（会牵动 journal 文件、run 记录、artifact 引用的级联，
且删除是**不可逆面**，按 AGENTS.md 需单独裁定）；① 是谎报。**`UNSUPPORTED` 是诚实降级的既有口径**
（本仓多处先例：`EventsResume` 等等），而且它**有结构化错误码**，客户端能分辨。

⇒ **AC-3 未全达**：8 类里 5 类实现、1 类（rename）实现、2 类（models/skills 的边界）走 Error
可接受、1 类（`session.delete`）显式未实现。**如实记，不宣称 AC-3 达成**。

### 2.4 两个 `match` 被编译器逼着改

加 proto 消息会让 `negotiate::route_client_message` 与 `server.rs` 的方向守卫报
`non-exhaustive patterns` —— 这两处都是**穷尽 match**（无 `_ =>`），是「加消息必须想清楚方向」
的机械保证。本轮两处各补 13 个臂：新请求 → `Accepted`；新应答 → `Unsupported`
（客户端不该发应答体）/ `ServerFrameAsRequest`。

## 3. 判据

| TC | 断言 |
| --- | --- |
| TC-AC3-1 | `tc_ac3_1_protocol_widening_requests_have_structured_replies`：9 条逐一断言**具体 body 变体 + 字段真值**（不是 `is_ok`）：ConfigValue 值真、SwitchApplied 键真、非法值域 ⇒ Error、ModelsPage 或 Error、RolesPage 非空（内置角色）、SkillsPage 有根、DoctorReport 非空、rename 未知会话 ⇒ Error、**delete ⇒ Error(UNSUPPORTED)** |
| TC-AC3-1 | `tc_ac3_1_protocol_widening_requests_are_routable`：8 个新请求在 `route_client_message` 里必须是 `ClientRoute::Accepted`（否则协商层就拒了，一帧都发不出去） |

**实测**：`cargo test -p soxbot-runtime --lib` **554 passed / 0 failed**（原 552，新增 2）；
`cargo test -p soxbot-protocol` **50 passed**。

## 4. 不做 / 边界（诚实登记）

- ~~**`session.delete` 未实现**（§2.3）——缺的不只是协议而是 store 语义；要做得单独裁定
  （不可逆面 + 级联清理）。→ **已拆出为 #233**（含 5 问裁定问卷）。~~
  → **已实现**（ADR-155，schema v5 + `SessionStore::delete_session` + 协议 `confirm` 三道闸）。
- ~~**`ArtifactsList` 未做**（Issue §4.4 的第 9 条）：`session::artifact` 有 `by_session`
  但**注册路径（`register`）没有生产调用点**——`ArtifactCreated` 同样未接（ADR-132 §4）。
  空列表会谎报「没有产物」，故不做。→ **已拆出为 #234**（`ArtifactCreated` 事件已在
  ADR-147 接上，但**存储**仍无生产调用点）。~~
  → **已做**（ADR-156）：`artifacts.list` 路由 + `<sessions_dir>/artifacts.json` 落盘。
- **`ConfigValue.source` 恒写 `"config.json"`**：`config_ops::get` 不返回来源
  （值来自文件还是缺省，该函数不分）。要么改 `config_ops` 签名（动既有契约面），
  要么接受这里是个不精确的字段——本轮选后者并在此登记。
- **`SkillsList.roots` 只放用户根**：`SkillRoots` 有四层（official/community/user/workspace/extra），
  应答只带一个路径（诊断够用，但**不是**全量根清单）。
- **`ModelsList.is_decision` 恒 `false`**：`ModelDef` 有 `role` 字段（`Execution`/`Decision`），
  但 `ModelDef` 的 `role` 类型没暴露给本 crate 的比较路径；本轮留 false 并登记。
- ~~**M4（TUI 迁协议客户端）/ M5（守卫入 CI）未做**~~ → **已做**（ADR-135–148）。

## 5. 结果

协议面从「22 个消息、6 类请求完全没有」变成「+8 请求 / +5 应答」。
AC-3 的 8 类请求里 **5 类实现 + 1 类（rename）实现 + 2 类显式未达**
（`session.delete` / `artifacts.list`）。**不宣称 AC-3 达成**。
