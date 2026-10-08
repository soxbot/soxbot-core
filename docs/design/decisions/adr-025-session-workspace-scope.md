# ADR-025：会话语义——**工作区作用域**与选择器形态

- **状态**：accepted（P1 已落地；P2/P3 见下）
- **归属**：Epic [#149](https://github.com/soxbot/soxbot-core/issues/149)（业主实测三条）
- **上游**：`docs/schema/database/sessions.md`（v1→v2 迁移）、ADR-024（TUI 渲染模型）

## 1. 问题（业主实测）

1. `/resume` 列出的是**机器上全部历史会话**，不是本工作区的；
2. `/resume` 列表**无法用上下键选择**（只能看前缀再手打 ID）；选择模型、`/` 命令选单同样缺选择器；
3. `/` 开头敲命令**没有 Tab 补全**。

## 2. 决策

| # | 决策 | 依据 |
| --- | --- | --- |
| 1 | **会话归属工作区**：新建会话时把 `canonicalize(cwd)` 写入 `sessions.cwd`（schema **v2**） | pi 的会话按 cwd 组织（`projectDir`），会话天然属于某个目录；本仓用**列**而非目录分层，改动面最小 |
| 2 | **缺省作用域 = 本工作区**：`/resume`（无参）、裸 `-r` 选择器、`-c/--continue` 全部只看本工作区 | pi `SessionList` 实测：缺省 `current folder`，空态文案 `No sessions in current folder. Press Tab to view all.` |
| 3 | **逃生舱 = 显式全局**：`/resume --all`（pi 里是 Tab「view all」） | 不静默隐藏数据；非交互面无法用 Tab ⇒ 用旗标 |
| 4 | **旧会话（v1，无 cwd）= 位置未知**：迁移**不回填**；不入工作区列表，但**在 `--all` 里可见并标注** | 无法从 DB/journal 复原归属（journal 头没有 cwd）⇒ **宁可为 NULL，不猜**（契约纪律：不写未经事实核对的数据） |
| 5 | 作用域键 = `soxbot_core::session::scope_key()`（`canonicalize`，失败退回原串），**写入/查询同源** | 符号链接会让同一目录分裂成两个作用域（macOS `/tmp` → `/private/tmp`） |
| 6 | 空态与跨工作区命中**如实报数 + 指路**（例如「本工作区暂无会话；机器上共 N 个 —— `/resume --all` 查看」） | 预防「我的会话不见了」误判；fail-loud 而非静默 |
| 7 | **P2 选择器**：↑↓ + Enter + Esc + Tab（本工作区/全部切换），`/resume` 与 `/model` 共用；全屏与 regular 双模式 | pi 选择器（`selectedIndex`/`maxVisible`/`Tab to view all`） |
| 8 | **P3 补全**：输入 `/` 触发候选（前缀过滤、最多 5 条、↑↓ 移动、**Tab 接受**、Esc 关闭），候选真源 = 既有斜杠命令表 | pi `autocompleteProvider` + `triggerCharacters` + `autocompleteMaxVisible`（缺省 5，夹 3..20） |

## 3. 明确不做（本 ADR 不承诺）

- 跨工作区的**合并视图**（pi 也没有把两个目录的会话混在一个列表里）；
- 旧会话归属的**启发式回填**（禁止；见决策 4）；
- `@path` 文件补全（P3 之后另立，若有需要）。

## 4. 影响面

- `crates/core/src/session/{model,store,migrate}.rs`（列 + 迁移 + `list_in/latest_in`）；
- `crates/runtime/src/run.rs`（新建会话记 cwd）、`crates/cli/src/{main,tui_session}.rs`（作用域消费）；
- `docs/schema/database/sessions.md`（新）、`docs/design/product/cli-surface.md`（`/resume` 语义）。

## 5. 回滚

- 代码回滚：旧实现读 v2 库**只是忽略 `cwd` 列**（纯加列）⇒ 可安全回退到 v1 版二进制；
  但库内 `schema_version=2` 会让旧实现报 `SchemaTooNew` ⇒ 正式回滚须**用迁移前的 `.bak`** 恢复。
- 数据回滚：`.bak` 在 `<sessions_dir>` 下（`index.db.v1.<ts>.bak`）。
