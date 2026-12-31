# ADR-114：独立评审与修复——#229 T6–T11 的安全与一致性收口

- 状态：已采纳
- 日期：2026-12-29
- 任务：#229 T11（独立评审要求）
- 前置：ADR-108..113（T6–T11 的判定层与最小表面）
- 轨道：轻轨

## 1. 背景

T11 的验收要求「独立评审」。上一批由主 Agent 自检完成（ADR-113 §4 已登记为未做），
本轮起一个 `reviewer` 子代理对 `d0b49056..d51fadc9` 做了只读独立评审，产出
**2 blocker / 7 major / 8 minor / 7 条一致性项**。本 ADR 记录评审结论与逐条处置。

## 2. 修掉的（代码 + 测试）

| # | 严重度 | 问题 | 处置 |
| --- | --- | --- | --- |
| m1 | **安全** | `ToolPolicy::tighten` 在两层 `allow` 交集为空时产出 `allow=[]`，而 `is_allowed` 把空 allow 当「无限制」 ⇒ **从「只有 A」提权到「全部允许」** | `allow` 改为 `Option<Vec<String>>`：`None` = 不限制、`Some([])` = 什么都不允许；新增 `allow_nothing`；补 3 条断言（交集空 ⇒ 两个都不允许） |
| M4 | **安全** | `MemoryWrite.trust` 可被调用方任意填，`write` 从不校验 ⇒ `SessionObservation` 写成 `Authoritative` 可绕开 `requires_reverify`（可信度升级） | `validate_write` 加 `trust != trust_for(origin)` ⇒ 新错误 `TrustMismatch{origin,trust}`；补负例（含集中负例第 12 条） |
| M6 | **可测试性** | `view_matches_assembly` 的第 ③ 条「`needle` 在 `view` 里」是**自比恒真**（`view()` 由同一格式串现场拼出） | 改为「provenance 行**在实发文本里**逐字命中」；3 处测试构造同步更新；判据变严格（装配不带来源就红） |
| M2 | 一致性/安全 | `version_token` 调 `sha256_hex` 但后者实为 **FNV-1a**（48 bit）⇒ 命名误导 + 把非密码学摘要当防篡改断言 | `memory.rs` 与 ADR-110 §3 明写「非密码学摘要，仅作 OCC 令牌与一致性哨兵，不作防篡改保证」；真 SHA-256 留给落盘面 |
| M3 | 一致性 | 注释写「九个事件」，代码 `[MemoryEvent; 8]`，ADR 写「八」 | 注释改为「九个变更事件里除 `propose` 外的八个」，并说明 `propose` 是创建动作不入转移表 |
| M7 | 安全 | `render_listing` 只压 `preview` 的换行，`name`/`description` 是用户可控串 ⇒ 可造出不以 `| ` 开头的裸行（守卫非恒真） | 新增 `flatten`，三个字段都过；`render_listing` 内 `debug_assert!(listing_is_data_only)`；补负例（name 含换行） |
| M1 | 正确性 | `decide` 对 `ActiveConversation` 产出 `WakeKind::Quiet` 但**不产出 `quiet_since_ms`** ⇒ `WakeRecord::new` 100% 撞 `QuietWithoutBaseline` | `ReportContext` 加 `quiet_since_ms`；`ReportDecision::Hold` 带它；新增 `hold_wake_params`（无基线回退 TimeLimit）；补**交叉接缝**测试（Hold → WakeRecord 能构造） |
| M5 | 正确性 | 路径校验用 `trim()` 后值，保存用**原串** ⇒ `" AGENTS.md "` 能过校验却永远 `resolve` 不到（同一事实两处算） | `ProjectSpec::new` 与 `MemoryStore::write` 归一化后再存；各补一条测试 |
| m2 | 正确性 | `plan_context` 用 `windows(2)` 判重，但排序键含 `level` ⇒ 同 kind 同 source_id 但 level 不同的项**不相邻**，漏判 `DuplicateSource` | 改为 `HashSet<(rank, source_id)>` 全量查；补测试（三项中两项重复、排序后不相邻） |
| m3 | 正确性 | `effective_status` 的 `RequireUser` 把 `Stale`/`Superseded`/`Rejected` 静默改写成 `Candidate`（终态被拉回非终态） | 终态一律原样返回；`RequireUser` 只降 `Validated`；补 6 条断言 |
| B1 | 一致性 | 注释写「只列可继承的四档」，同一定义体列了六档 | 注释改为「六档（全序见 `strictness`）」 |
| B2 | 一致性 | `resolve_policy` 的 approval 在**等严**时保留最早那层（来源任意），与 tools 的「记全部参与层」口径不一致，且无测试 | 等严时取**最具体**层（与 model/role 一致）；补测试断言 `from session` |
| m5 | 正确性 | `bind` 在既有条目**未归属**时产出 `CrossProject{owner: "<unassigned>"}`（占位符当 Project id） | 未归属 → 有归属是「显式绑定」的唯一入口（不是跨 Project）；重写分支并允许改绑 |
| m6 | 一致性 | ADR-111 写「fork 从 Primary 派生 Primary」允许，实现会撞 `PrimaryAlreadyActive` | ADR 改为「fork 出 Primary 撞 `PrimaryAlreadyActive`」，并说明「换世代」不是 fork 的职责 |
| m7 | 可测试性 | `MemoryEvent::ALL` 与 `label()` 只断言「数量相同」 | 改为逐变体全表断言（8 个 label 逐一定住） |
| m8 | 可测试性 | 两条负例断言 `sessions_of("proj-b").is_empty()` / `list("proj-b").is_empty()` 是**恒真**（proj-b 本来就没有条目） | 两条都先给 proj-b 写自己的条目，再断言「看到自己的、看不到别家的」 |
| c5 | 一致性 | `cmd_project` 的 `[turn]` / `[binding]` 行是手写副本（与 `TurnOutcome` 的 wire 形态不一致） | 给 `TurnOutcome` 加 `wire_name()` + 全表测试；`cmd_project` 改为从枚举派生（`PolicyLayer::ALL` 同） |
| c7 | 一致性 | `/// -h / --help` 注释挂在 `Command::Project` 上（`Help` 丢了 doc） | 注释位置调回 |
| m4 | 一致性 | 「时钟回拨」测试注释与 `classify_presence` 文档不一致（文档没说未来时间戳） | 把「未来时间戳 ⇒ ActiveConversation」写进 `classify_presence` 文档（裁定），测试注释标明「是裁定不是覆盖」 |

## 3. 评审确认无问题的（记录，避免重复排查）

- `classify` 映射表逐行对 ADR-108 §2 一致；`classify_presence` 三态边界方向一致
  （`<=` Active / `>` Away）；`hold_wake_for` ↔ `WakeKind` 双射一致；
- `plan_context` 的预算/`oversized` 与 ADR-109 裁定 #3 一致；
- `MemoryStatus` 七态/终态/非终态出口（BFS）正确；
- description 严格小于 80（`chars >= 80` 拒）、正文 `> 4096` 拒 —— 边界方向正确；
- 跨 Project 知识/记忆/Session 三条 fail-closed 且指名归属、排序确定；
- `store_policy` 拒存 MCP/Connector 与 ToolOutput；`ReferenceOnly` 封顶 candidate；
- 记忆 OCC 错令牌 ⇒ `VersionConflict` 且条目不动；
- 11 条 `tc_*` 负例**全部断言具体错误值**（无一条 `is_err()`）。

## 4. 未修 / 登记为后续

- **`sha256_hex` 改名**（`model.rs:124`，既有代码）：改名会触及 T3 的公开面与调用点，
  按评审纪律列为「预存问题」另开 Issue，本轮只在文档里写明它是 FNV-1a。
  → **已关闭（ADR-119）**：不是改名而是**改实现**——`model::sha256_hex` 的函数体换真
  SHA-256（名字保留、公开面零变化），FIPS 向量断言钉住。
- **落盘面把令牌当安全断言**：本层只是判定层，真 SHA-256 在落盘面换（ADR-110 §3 已登记）。
- **`ProjectApprovalPolicy`**：ADR-103 §5 提到另建，本层只给 `ApprovalPolicy` 的覆盖矩阵语义。
- ~~**TUI `/project` 斜杠、`/view-prompt` 接线**：仍未做（ADR-112 §4 已登记）。~~
  → **已做**（#231：ADR-116 接 `/project` 斜杠与诊断文本共用、ADR-117 层 5 provenance 入实发）。

## 5. 后果

- T11 的「独立评审」要求**已闭环**：评审产出 15 条 finding，其中 14 条本轮修掉
  （含 2 条安全类与 1 条交叉接缝），1 条（`sha256_hex` 改名）登记为预存问题。
- 新增/改动测试：`project` 模块 133 个单测（原 129）、集中负例 12 条（原 11）。
- ~~**Epic #229 仍未关**（R6）：落盘面与接线面未做（ADR-113 §4 登记不变）。~~
  → **后续已关**：#230 落盘面（ADR-115）、#231 接线面（ADR-116/117/118）均已交付并关闭 Epic。
