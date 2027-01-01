# ADR-178：`docs/schema` 反引号标识符存在性守卫（doc-flags 第六判据）+ 修 3 处「照文档写会静默失效」

- **状态**：已采纳（轻轨，`contract_check=1`）
- **日期**：2027-01-01
- **关联**：ADR-167 / ADR-171（`known_keys` ⇄ `json_schema`）· ADR-169/170（子命令判据）· ADR-176（协议锚点判据）

## 1. 问题（第 12 轮自查新维度：`docs/schema/**` 的字段名与代码对账）

前五条 `doc-flags` 判据都只管「某种特定形态」（旗标 / ADR 索引 / 链接 / 子命令 / 协议锚点）。本轮用脚本把 `docs/schema/**/*.md` 里**反引号内的 camelCase 或含下划线的标识符**逐个拿去 `crates/**/*.rs` ∪ `proto/**/*.proto` 里查字面，查出**3 处真缺陷**：

| # | 位置 | 文档写的 | 代码实际 | 后果 |
| --- | --- | --- | --- | --- |
| ① | `docs/schema/config/images.md`（键表第 2 行 + §3 示例） | 每模型键 `imageAutoResize`（顶层平铺）、`models.json` 的 `models[]` 数组形 | `providers.<名>.models.<id>.images.autoResize`（`provider/config.rs::ModelDe.images: Option<ImagesDe>`，`ImagesDe::auto_resize`） | **照文档写不报错也不生效**（`models.json` 容忍未知键）——静默失效 |
| ② | `docs/schema/protocol/messages.md` `Compacted` 段 | 字段 `summary` / `kept_messages` / `dropped_messages` | proto 只有 `run_id` / `est_before` / `est_after` / `kept_messages` / `compact_cost_tokens`（**无 `dropped_messages`、无 `summary`**） | 客户端照文档找字段找不到 |
| ③ | `docs/schema/messages/journal-message-v1.md` | 内联图字段 `dataB64`（camelCase） | `ImageRef::data_b64`（**无 `rename_all`** ⇒ snake_case；`store.rs:3098/3230` 的序列化断言钉着 `data_b64`） | 读 journal 的集成方取错键 |

三例同一形态：**文档承诺了代码里并不存在（或不同形）的标识符** —— 没有错误的代码行，单测看不见，行覆盖也看不见。

## 2. 改法

### 2.1 文档改正（3 处，零行为改动）

- **①** `images.md` 键表第 2 行的层级列写明 `providers.<名>.models.<id>`、键改为 `images.autoResize`；§3 的 `models.json` 示例改成真实形状（`providers` → `models` → `images.autoResize`）；顺带核了 `docs/user/models.md:106` 本来是对的（`images` / `{ "autoResize": … }`）。
- **②** `messages.md` 的 `Compacted` 段改为「字段同 `proto/soxbot/v1/server.proto::Compacted`」并列出实际五字段。
- **③** `journal-message-v1.md` 的 `dataB64` → `data_b64`（两处：JSON 示例 + 正文）。

### 2.2 机械守卫（`check-doc-flags.sh` 第六判据 `schema_ident_check`）

- **判据**：`docs/schema/**/*.md` 里**反引号内**的标识符（只取 `fooBar` 形态的 camelCase 或 `foo_bar` 形态），必须能在 `crates/**/*.rs` ∪ `proto/**/*.proto` 里找到字面。
- **为什么只取这两类形态**：纯小写单词（`text` / `path` / `value`）太容易在正文里出现、误报率高；camelCase 与 snake_case 才是「像本项目字段/类型名」的标识。
- **扫描面 = `docs/schema/**`（20 篇）+ `docs/user/*.md`（6 篇）**：契约镜像面 + 随二进制走的手册，承诺必须可执行。**`docs/design/**` 不扫**——实测那里 27 处未命中全是设计目标字段（`max_depth`/`produced_by_node`）与外部 API 名（pi 对照文档的 `describeNamespace`/`nestedCalls`），属计划与对照，不是承诺。
- **白名单**：`erDiagram`（mermaid 语法，非本项目标识符）—— 当前唯一一条，写在函数里并注明理由。
- **fail-closed**：代码/IDL 扫描面为空 ⇒ `__EMPTY_IDENT__` rc=2；`docs/schema/**` 不存在 ⇒ `__EMPTY_SCHEMADOC__` rc=2。
- **接入**：挂 `run_check`（`DOC_FLAGS_SKIP_IDENT=1` 可隔离），不新增门禁（`GATES_ALL` 与 `EXPECTED_GATE_COUNT=11` 未动）。
- **反假守卫（R3）**：`--self-negative` 10 臂 → **11 臂** —— ⑪ 用 `DOC_FLAGS_SCHEMA_EXTRA` 注入一份含 `noSuchFieldXyz`（不存在）与 `eventCapacity`（真实存在）的 md ⇒ 断言前者被检出、后者**不误报**（双向，防恒真）。注入不碰真树、不碰 git index。

## 3. 判据的诚实边界

- 只查**字面存在性**：符号存在但**语义/类型/嵌套层级写错**（如把 `images.autoResize` 写成 `images.autoResizeX`）不在内；本轮 ① 的「层级写错」正是因为**写成另一个不存在的名字**才被抓到，若改成另一个真实但语义错误的标识符则抓不到。
- 只扫 `docs/schema/**`；`docs/user/**` 与 `docs/design/**` 的同类问题仍是人工对账（ADR-168/174 已各自做过一轮）。
- 反引号内的**路径/文件名/枚举值**不在内（只取 camelCase 与 snake_case 标识符）。
