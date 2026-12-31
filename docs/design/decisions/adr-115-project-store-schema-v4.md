# ADR-115：#230 Project Harness 落盘面——schema v4 与两张存储表

- 状态：已采纳
- 日期：2026-12-30
- 任务：#230（P1 存储载体 + schema v4；P2 Memory 落盘；P3 归属落盘）
- 前置：ADR-103（领域模型与持久化边界）、ADR-110（Memory 判定层）、ADR-111（归属与迁移判定）
- 轨道：轻轨（`contract_check=1`，本 ADR 与代码同提交）

## 1. 背景

Epic #229 的 T3–T11 只落了**纯判定层**：`project::memory::MemoryStore` 与
`project::binding::BindingRegistry` 都是内存 `Vec`，进程重启即失。ADR-103 §6 明确
「存储格式与库表改动在 T8/T9 定案前不写代码」，T8/T9 又各自把落盘推给后续（ADR-110 §10、
ADR-111 §6 都登记了「未落盘」）。#230 承接这一格。

本轮裁定三件事：**存哪里**、**库表怎么改**、**旧数据怎么走**。

## 2. 裁定

### 2.1 存哪里：复用同一个 `index.db`，不新建库文件

Project / Thread / Memory / 归属都落在既有的 `<sessions_dir>/index.db`，不另起文件。

理由：
- 会话归属（`session_bindings.session_id`）与 `sessions.id` 是**同一个实体**；分库就要
  跨库引用，SQLite 不能跨库 enforce 外键，等于把「引用完整性」降级成「应用层约定」；
- 迁移机制（备份 → 事务 → 回滚 → `migrations.jsonl`）只有一套（`session::migrate`）；
  第二个库文件就得有第二套迁移链，两套各改各的必然漂移。

代价（诚实登记）：`index.db` 从「会话索引」变成「会话索引 + Project 状态」。它的
既有纪律（「索引库不是备份，journal 才是内容真相」）对 `project_memory` 的表意不同——
`project_memory.content` **本身就是内容真相**（它没有对应的 JSONL）。因此本 ADR 追加一条：
**`index.db` 的 `.bak` 现在同时是 Project Memory 的唯一回滚载体**，迁移失败必须还原
（既有机制已保证，`tc_ac2_1` 钉住）。

### 2.2 库表：《v3 → v4》纯加两张表，`sessions` 一字未改

```sql
CREATE TABLE project_memory(
  project_id TEXT NOT NULL,
  topic TEXT NOT NULL,            -- 归一化（trim）后的项目内相对主题
  name TEXT NOT NULL,
  description TEXT NOT NULL,
  content TEXT NOT NULL,
  source_refs TEXT NOT NULL,      -- JSON 数组
  origin TEXT NOT NULL,           -- MemoryOrigin 的 label
  trust TEXT NOT NULL,            -- MemoryTrust 的 label
  status TEXT NOT NULL,           -- MemoryStatus 的 wire name
  version TEXT NOT NULL,          -- 真 SHA-256 前 12 hex
  created_at_ms INTEGER NOT NULL,
  updated_at_ms INTEGER NOT NULL,
  updated_by TEXT NOT NULL,
  PRIMARY KEY (project_id, topic)  -- ★ T8 判定层的唯一键，落成库级约束
);

CREATE TABLE session_bindings(
  session_id TEXT PRIMARY KEY,
  project_id TEXT,                 -- NULL = 未归属（v1–v3 旧会话的形态）
  thread_id  TEXT,
  role TEXT NOT NULL               -- primary | child
);
CREATE UNIQUE INDEX idx_session_bindings_primary
  ON session_bindings(thread_id) WHERE role = 'primary' AND thread_id IS NOT NULL;
```

三个设计点各有一条理由：

1. **`PRIMARY KEY (project_id, topic)`**：T8 的核心语义是「一个主题一份文档、更新不新增
   条目」。判定层用 `find` 实现，落盘面用主键实现——两者是**同一个约束的两种载体**，
   谁都不会写出第二份。`memory_write` 的 OCC 分支因此只有 INSERT / UPDATE 两条路，
   不存在「先查再插」的竞态窗口（`BEGIN IMMEDIATE` 内完成）。
2. **部分唯一索引**：`session_bindings` 上的 `WHERE role='primary' AND thread_id IS NOT NULL`
   把 ADR-103 §3 的「一个 Thread 至多一个 active Primary」落成**库级**约束。判定层
   （`BindingRegistry::bind`）是第一道，索引是第二道——但**判定仍然只有一处**
   （落盘面把行装回 `BindingRegistry` 再调 `bind`，见 §2.4），索引只是兜底防线。
3. **`sessions` 不动**：归属放在独立表而不是给 `sessions` 加列。理由是「未归属」有
   三种形态（没有行 / `project_id IS NULL` / 行存在但 `thread_id` 为空），加列会把
   「旧会话从未被 Project 化」与「显式绑定过但只绑了 Project」压成同一个 `NULL`；
   独立行能表达「这个 Session 被 Project 体系见过」这一事实。

### 2.3 迁移：复用既有机制，步骤的 `to` 必须写字面量

`default_migrations()` 新增 `v3 → v4`，`apply` 执行 §2.2 的 DDL。同时修掉一处
**已存在的潜伏缺陷**：原 `v2 → v3` 步骤的 `to` 写的是 `CURRENT_DB_SCHEMA_VERSION`
（=3），版本常量一升到 4，那一步的 `to` 会跟着变成 4 ⇒ `find_step(from=2)` 找
`to=3` 找不到 ⇒ 链断 ⇒ 旧库 `MissingMigration` **打不开**。现在三步的 `to` 全部是
字面量（`2` / `3` / `4`），并在函数文档里写死这条纪律。

> 这条是「改一个事实之前先 `rg` 同类计算点」判例：`CURRENT_DB_SCHEMA_VERSION` 在
> `ensure_schema`、`migrate_schema`、`default_migrations` 三处出现，只有第三处是
> 「历史步骤的终点」，跟着常量漂就是错的。

### 2.4 判定只有一处：落盘面不另写 SQL 判据

`ProjectStore::bind` / `memory_write` 的做法是：

1. 在一个 `BEGIN IMMEDIATE` 事务内**重读**现有行；
2. 把行装回判定层的结构（`BindingRegistry` / `existing_version`）；
3. 调判定层的函数（`bind` / [`judge_write`]）；
4. 判定通过才写；拒绝就 `ROLLBACK`。

为什么不直接写 SQL 条件：跨 Project 拒绝、未归属可显式绑定、Thread 至多一个 Primary、
来源策略、风险收敛、OCC —— 这六条规则在判定层已经各有一份测试（T8/T9 的 33 条）。
在 SQL 里重写一遍就是**同一事实两个计算点**：两边各自测试都绿、接缝处互相抬杠，
覆盖率看不见。ADR-114 修的正是这一类。代价是落盘面每次写要多读一次（一次主键/索引
查找），在单守护进程低并发的会话索引库上不构成问题。

为此把内存实现的写入判定抽成纯函数
[`crate::project::memory::judge_write`]（入参：请求 + 现有版本令牌 + 阈值；
出参：归一化主题 / 收敛后状态 / 新令牌 / 是否创建），内存实现与落盘面**共用它**。

### 2.5 OCC 令牌：落盘面换真 SHA-256

ADR-110 §3 与 ADR-114 §4 登记过：「令牌底层是 FNV-1a（48 bit），只够当一致性哨兵，
落盘面若把它当安全断言须换真摘要」。库存的令牌要**跨进程比**（两个 soxbot 实例对同一
`index.db` 并发写），FNV-1a 的 1 字节差分碰撞在这里是真问题 ⇒ `version_token` 改用
`crate::encoding::sha256_hex`（FIPS 180-4），仍取前 12 hex。

边界（不得读作已解决）：12 hex = 48 bit 仍是**截断**，防的是「正文与令牌被改」与并发
写覆盖，不是抗碰撞承诺。需要抗碰撞时用全 64 位。

### 2.6 旧数据：登记为未归属，不猜 Project

`ProjectStore::migrate_legacy_sessions()` 把既有 `sessions` 行批量登记到
`session_bindings`（`project_id = NULL`），判定走
`binding::migrate_legacy_batch`（迁移规则只有一处）。三条语义：

- **幂等**：`INSERT OR IGNORE`——已有绑定行（含用户显式绑过 Project 的）一律不覆盖；
- **不猜**：`cwd` 存在也不据此推断 Project（ADR-103 §1 ③「文件在 Workspace 里不自动
  成为 Project 知识」的同一条边界）；
- **fail-closed**：批内任何一条失败 ⇒ 整批不写，返回 `LegacyMigration` 指名失败项。

## 3. 遇到的坑（记录，避免重犯）

1. **`open_inner` 抽公用**：落盘面要开同一个 `index.db`，若自己写一份「建目录 → 首开
   互斥 → WAL → ensure_schema」就是第四处「怎么打开索引库」的计算点。抽成模块级
   `session::store::open_index_connection`，两边共用；`recover`（E5 崩溃恢复）留在
   调用方——`SessionStore` 要跑，`ProjectStore` 不应替别人改 Run 状态。
2. **`StoreError` 必须三层分明**：把 `MemoryError::VersionConflict` 压成「数据库错误」
   会让调用方无法区分「重读重试」与「报维护」。`Session` / `Memory` / `Binding` +
   `LegacyMigration` 四层各带自己的 `Display` 前缀。
3. **改版本常量要连带改测试里的硬编码**：`schema_too_new_refuses_to_open` 与
   `migrate_schema_rejects_version_newer_than_current` 原来把 `current: 3` 写死；
   改成引用 `CURRENT_DB_SCHEMA_VERSION`，否则每次升版本都红一次。

## 4. 测试（11 条，AC 逐条对应）

| 测试 | AC | 钉住什么 |
| --- | --- | --- |
| `tc_ac1_1_v3_database_opens_as_v4_and_legacy_sessions_stay_unassigned` | AC-1 | v3 旧库 → v4；旧会话可读；归属 NULL；迁移幂等；留 `.bak` |
| `tc_ac2_1_bad_migration_restores_backup_and_fails_closed` | AC-2 | 坏步骤 ⇒ 版本仍 3、旧行还在、**无半成品表**、还原后可正常打开 |
| `tc_ac3_1_memory_is_isolated_per_project` | AC-3 | 同主题两 Project 各读各的；读别家指名归属；列目录隔离 |
| `tc_ac4_1_occ_conflict_rejects_write_and_keeps_content` | AC-4 | 过期令牌 ⇒ 拒绝且内容不动；`new` 撞已有 ⇒ `AlreadyExists` |
| `tc_ac5_1_binding_legacy_session_to_wrong_project_is_denied` | AC-5 | 未归属→显式绑定合法；跨 Project 拒绝并指名；读跨拒绝 |
| `tc_ac4_1_memory_and_bindings_survive_reopen` | 落盘语义 | 重开后记忆与归属仍在（不是内存索引） |
| `tc_ac5_1_at_most_one_primary_per_thread_persists` | AC-5 | 第二个 Primary 拒绝并指名 holder；Child 不受限 |
| `memory_write_rejects_denied_source_and_oversized_doc` | AC-3/4 | 判定层规则在落盘面同样生效，拒绝后无行 |
| `memory_list_prefix_and_preview` | AC-3 | 前缀/预览与内存实现同口径；别家列不到 |
| `topics_are_trimmed_before_storage` | 一致性 | 校验用 trim 值、存与查同值 |
| `store_error_display_keeps_layers_distinct` | 可诊断性 | 四层错误各带自己的前缀 |

## 5. 后果

- `index.db` 版本从 v3 到 v4；旧库**自动迁移**（打开即迁，留 `.bak`）。
- `docs/schema/database/sessions.md` 同步 v4 的 DDL 与两张新表的语义。
- ~~未做（诚实登记）：TUI/CLI 接线（`/view-prompt`、`/project` 斜杠、`WakeRecord` 生成）
  仍归 #231；~~ → **已做**（#231：#231 五缝接线见 ADR-116）。
  仍成立：`sessions` 表不加归属列（§2.2 第 3 点）；~~`sha256_hex` 在
  `project::model` 里的 FNV-1a 同名函数仍未改名（ADR-114 §4 的预存问题，另开 Issue）。~~
  → **已关闭（ADR-119）**：不是改名，是把函数体换成真 SHA-256（名字保留、公开面零变化）。
