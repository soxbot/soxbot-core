# ADR-162：过时表述清理（第五批）——ADR 自身的「未做」段过期

- 日期：2026-12-31
- 轨道：轻轨（`contract_check=0`，`gates=ci-check,doc-flags`）
- 状态：accepted

## 1. 背景

前四批（ADR-152/153/158 §5/159/160/161）清的是 **`crates/` 源码注释与 i18n 文案**。
本批把同一动作扩到 **`docs/`**：扫「未实现 / 未接线 / 尚未 / 属 T<NN> / 欠账」。

结论是**大部分 docs 表述是准确的**（产品文档的设计草案页明写「仍为设计草案，尚未实现」；
`docs/research/` 是历史对账快照；ADR 里的「代价 / 未做」多数仍成立）。真正过期的是
**几份 ADR 的「仍未做 / 不做」段**——它们记的是**当时**的边界，而后续 ADR 已把那些项做完，
却没回填。

这类缺陷比源码注释更危险：**ADR 是决策真源**，读者按它判断「这件事还没做」。

## 2. 本批处置（7 份 ADR，10 处）

### 2.1 `adr-106`（Wake / Relay 切片）：「`Escalate` 与 `notify` 分类**尚未接线**」

事实：**已接线**（#231 W3，ADR-116）——`wake::escalate_report(&SweepAction) → Option<NotificationKind>`
（`Escalate ⇒ NeedsYou` / `FailThread ⇒ Failed` / `Orphaned ⇒ Failed` / `Healthy ⇒ None`），
`wake.rs:348` 有实现、835-879 有 4 条判据。改为划掉 + 指向 ADR-116。

### 2.2 `adr-116`（接线面）：「仍未做」三条中有两条已做

| 旧登记 | 事实 |
| --- | --- |
| 「`/view-prompt` 的**层 5 字节**仍不含 provenance；`render_injected` 尚未接进 TUI」 | **已做**（ADR-117）：层 5 改由 `render_injected` 出字节（**唯一渲染器**），provenance 行进实发；`/view-prompt` 同源可见 |
| 「`soxbot project status` 的库面未接（只报阈值与枚举）」 | **已做**（ADR-118）：`ProjectStore::read_snapshot`（只读、不建库不迁移）+ `[store]` 分节 |

**仍成立的一条**（未划）：`EffectivePolicy.approval/model/role` 未接进闸门或选模（只读诊断面）。

### 2.3 `adr-134`（#232 M2 协议补宽）：标题写「5 类实现 / 3 类显式未实现」，§4 说两项未做

- `session.delete` → **已实现**（ADR-155：schema v5 + `SessionStore::delete_session` + 协议 `confirm` 三道闸）。
- `artifacts.list` → **已做**（ADR-156：路由 + `<sessions_dir>/artifacts.json` 落盘）。
- 标题与状态行改为「本 ADR 交付 5 类；余 2 类后由 ADR-155/156 补齐 ⇒ **8/8 已实现**」。

### 2.4（续扫）另外 4 份 ADR 的「未做」段也过期

| ADR | 旧登记 | 事实 |
| --- | --- | --- |
| `adr-114` | 「TUI `/project` 斜杠、`/view-prompt` 接线仍未做」+「Epic #229 仍未关」 | **已做**（ADR-116 接 `/project` 斜杠与诊断文本共用、ADR-117 层 5 provenance 入实发）；#230/#231 均已交付并关闭 Epic |
| `adr-115` | 「未做：TUI/CLI 接线仍归 #231」+「`sha256_hex` 仍未改名」 | **已做**（#231 五缝接线，ADR-116）；`sha256_hex` **已关闭**（ADR-119：改实现不改名） |
| `adr-118` | 「仍未做：`status`/`policy` 不按 Project 分列」 | **仍成立**（`project_cmd` 无 by-project 输出；`ProjectRegistry` 仍无落盘载体）→ **不划** |
| `adr-135` | 「仍未做的是真 TUI 进程消费回放批次并显示」 | **已做**（ADR-140 真 TUI e2e、ADR-141 协议模式消费 `EventsResume` 回放） |

## 3. 核对后保留（准确，不动）

| 位置 | 为何准确 |
| --- | --- |
| `docs/design/product/roles.md` 的「其余字段仍为设计草案，尚未实现」 | 该页明写是设计草案口径；`id`/`capabilities`/`[budget]` 确实未实装 |
| `docs/design/product/vs-pi-agent.md` 的「C 侧文件式声明未实现」 | `mcp.json` 仍未落地（MCP 只能 `--mcp name=path`） |
| `docs/design/decisions/adr-048`「daemon 化/detach 属 T10 后续」 | `lifecycle` 无 stop/detach API，`runtime stop` 仍 `exit EXIT_RUNTIME_NOT_WIRED` |
| `docs/design/decisions/adr-015`「`interrupted` 全链恢复未实现 → 由 T3 实现」 | 记录当时的裁定与后置项，是历史事实 |
| `docs/research/issue-229-*.md` 的 🔴/🟡 标记 | 历史对账快照（已在 ADR-113 系列回填过） |

## 4. 验证

| 命令 | 结果 |
| --- | --- |
| `bash scripts/classify-change.sh` | `files=3 track=light contract_check=0 gates=ci-check,doc-flags` |
| `bash scripts/check-doc-flags.sh` | 违规 **0**（.md=283） |
| `bash scripts/gate.sh ci-check` | **PASS** |

## 5. 边界

- **零代码改动**：3 份 ADR 的「未做 / 不做」段划掉已完成的、补上指向；标题与状态行同步。
- **为什么只改 6 处**：`docs/` 里的「未实现」绝大多数是**产品设计草案的立场声明**或
  **历史对账快照**，改了反而失真。判据是「**这份文档自称在描述现状**」才动。
- **同型复发仍在**：这是第五批（源码三批 + 文档两批）。本批的形态是「后续 ADR 做完了事，
  却没回填前一份 ADR 的边界段」——**做新 ADR 时应顺手回填被它取代的旧条目**，
  这条纪律目前只靠人工，没有机械守卫。
