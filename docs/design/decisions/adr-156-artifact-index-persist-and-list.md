# ADR-156：`ArtifactIndex` 落盘 + `artifacts.list` 请求面

- 日期：2026-12-31
- 状态：accepted（轻轨；`contract_check=1`——proto + lib 面）
- 相关 Issue：**#234**（本 ADR 的实现对象）；#232（AC-3 的 7/8 → 8/8）；ADR-147（`ArtifactCreated` 事件已接，但未落盘）

## 1. 背景：能力已在，缺调用点

`ArtifactStore`（`crates/core/src/session/artifact.rs`）**已完整实现**：
`load` / `save` / `register` / `resolve` / `audit` / `by_session` / `remove` / `len` / `is_empty`。
但**全仓没有生产调用点**（`grep -rn 'ArtifactStore' crates/` 只命中自身）。
同时 `RuntimePaths` 没有 artifacts 路径，协议面也没有查询请求（#232 M2 的 8 类里它被显式标为未达）。

ADR-147 已把「产物产出」接上事件（`RunEvent::ArtifactCreated` → `Body::ArtifactCreated`），
但产物**落盘后无索引**、**不能按会话列出**。

## 2. 裁定（业主选「推荐组合」）

| # | 问题 | 裁定 | 后果 |
| --- | --- | --- | --- |
| Q1 | 索引落在哪 | **A：`<sessions_dir>/artifacts.json`** | 单文件 JSON；**零 schema 改动**（不动 `index.db`） |
| Q2 | 谁在何时 register | **A：`run_once_in_session` 结束时批量** | 一次写盘、天然去重 |
| Q3 | `ArtifactRef` 的 node/name 怎么来 | **A：从相对路径派生** | `name` = 文件名，`node` = 父目录（空 ⇒ `"workspace"`，分隔符归一为 `_`） |
| Q4 | 是否按 Project 隔离 | **A：不隔离** | `ArtifactRef` 已含 session 维度；Project 隔离属 #230 那条线 |

## 3. 实现

### 3.1 路径

`RuntimePaths::artifacts_file()` = `<sessions_dir>/artifacts.json`——与 `index.db` 同级
（按 session 归属组织，是会话资产的邻接物）。

### 3.2 run 收尾批量登记（`register_artifacts`）

```
run_once_in_session 的 on_event_journal 捕获 RunEvent::ArtifactCreated{path} → 去重收集
  ↓ 收尾（scope join 之后）
若收集非空：
  ArtifactStore::load(<sessions>/artifacts.json)   // 不存在 = 空库（首用语义）
  for rel in 收集到的相对路径:
      ArtifactRef::new(session_id, "run", node, name)   // node/name 由路径派生（Q3=A）
      store.register(&ref, rel, workspace)
  store.save(...)
```

四条纪律：

| 纪律 | 为什么 |
| --- | --- |
| **空清单 ⇒ 不写文件**（AC-3） | 不造空 `artifacts.json`；`load` 把「不存在」定义为空库，所以不写也能读 |
| **写失败只 warn，不让 run 失败** | 产物索引是**附加信息**；但**不静默**（`RtRunArtifactIndexLoadFailed`） |
| **父目录防御性 `create_dir_all`** | `sessions_dir` 由 `SessionStore::open` 建，但 store 可能指到别处（实测踩到：save 报 ENOENT） |
| **`run` 段写 `"run"`**（不是 DB 的 run id） | `ArtifactRef` 只做寻址，`run_once_in_session` 现无 run id 真值——**不编造** |

### 3.3 协议面（`artifacts.list`）

| 项 | 值 |
| --- | --- |
| 请求 | `ArtifactsList{session_id}`（客户端扩展位 **110**） |
| 应答 | `ArtifactsPage{artifacts: ArtifactEntryInfo[]}`（服务端扩展位 **160**） |
| `ArtifactEntryInfo` | `reference` / `session_id` / `path`（**相对 workspace**） / `hash` / `version` / `bytes` / `missing` |

路由三道判定：

| 条件 | 应答 |
| --- | --- |
| `session_id` 空 | `DECODE_ERROR`（与 `MissingSession` 同判例） |
| 会话不存在 | `NOT_FOUND`（不静默给空列表） |
| 无产物 / 索引文件不存在 | **空列表**（不是错误——`load` 首用语义） |
| 成功 | `ArtifactsPage` + 条目列表 |

**`missing` 的 live 判定**：只有**装配了 driver**（即 daemon）时才对原位文件 `audit`；
无 driver（测试 / 未装配）⇒ **不 audit，取索引里登记的值**——因为产物路径是**相对 run 时的
workspace**，拿 `paths.root()` 去判会把所有产物误标成 missing（**实测**：第一版这样写时，
条目全被标 missing；改成「不知道 workspace 就不猜」才正确）。

## 4. 判据（3 条，含反向对照）

| 判据 | 面 | 断言 |
| --- | --- | --- |
| `t234_register_artifacts_persists_and_bumps_version` | runtime（AC-1/2/3） | ① 空清单 ⇒ **不创建**文件（未写文件前先断言不存在）② 有产物 ⇒ 条目 path/bytes/version/hash 真值 ③ 同文件再产一版 ⇒ `version` 1→2、**条目不重复**、bytes 为新值 |
| `tc_ac4_1_artifacts_list_returns_entries_and_marks_missing` | server（AC-4/5/6） | ① 无产物 ⇒ **空列表**（不是错误）② 不存在 ⇒ `NOT_FOUND`，空 id ⇒ `DECODE_ERROR` ③ 2 条产物 + 另会话 1 条 ⇒ 只回本会话 2 条（**会话隔离**）④ 删原位文件 + 挂 driver ⇒ 该条 `missing=true`、另一条 `false`（**双向**） |

## 5. 未做 / 边界（如实登记）

- **不按 Project 隔离**（Q4=A）：`ArtifactEntry` 无 `project_id`；要隔离得改结构 + 迁移。
- **并发两 run 同写**：`load → save` 是读改写 ⇒ 有丢更新风险（Issue #234 §7 已登记；缓解方向是 session 级串行或文件锁）——本轮未做。
- **`ArtifactStore::audit` 定时巡检未做**（只在 `artifacts.list` 请求时按需 audit）。
- **`session.delete` 不联动清产物索引**：#233 已落地但**不清** `artifacts.json` 里该会话条目（两边都注明；将来可补）。
- **`run` 段固定 `"run"`**：`ArtifactRef` 的 run 维度无真值（`run_once_in_session` 没有 run id）——不编造。
- **协议文档锚点补齐只覆盖本轮新增的两条**：`check-protocol-docs.sh` 对 M2/M3 的 15 条消息**改动前就缺锚点**（已在 HEAD 上核过：同样 FAIL），不在本轮范围。

## 6. 来源

- Issue **#234**（`ArtifactIndex` 落盘 + `ArtifactsList`）
- 问卷：`docs/tasks/plan-232-remaining-decisions.md` §2（业主已选推荐组合）
- 相关：ADR-147（`RunEvent::ArtifactCreated` 已接发布点）、ADR-134 §4（`artifacts.list` 当时未做）
