# ADR-182：`docs/schema/README.md` 的索引漏列 10 篇、且列了不存在的 `data-model.md`

- **状态**：已采纳（轻轨，`contract_check=1`）
- **日期**：2027-01-01
- **关联**：ADR-163（ADR 索引覆盖率守卫）· ADR-178/179/180/181（文档 ⇄ 代码一致性族）

## 1. 问题（第 15 轮自查，新维度：目录 README 的文件清单覆盖率）

`docs/schema/README.md` 的「计划内容」表是 `docs/schema/` 的**文件索引**，实测：

| 事实 | 数 |
| --- | --- |
| `docs/schema/**` 实际 md 文件（除 README 自身） | **19** |
| README 表里列出的 | **9**（+ `data-model.md`） |
| **漏列** | **10**：`config/{custom-commands,hooks-json,mcp-json,tui-presentation}.md`、`messages/protocol-v1.md`、`protocol/{README,messages,errors,intercom}.md` |
| **列了但文件不存在** | `data-model.md`（表里写成「领域模型与 ER 图」，未标「计划项」，读起来像已落地） |

后果：读者从目录 README 找不到 10 篇契约文档入口；且以为 `data-model.md` 存在。

## 2. 改法

- `data-model.md` 行加「**计划项（尚未落地）**」标注（保留，不删——它确实是计划）。
- 补 10 行（**已落地** + 一句话内容 + 关键出处），按 `config/` → `messages/` → `protocol/` 顺序接在既有条目后。

机械核对：正则抽 README 中 `` `...md` `` 与 `glob docs/schema/**/*.md` 比对 ⇒ 修后 `missing=[]`、`phantom=['data-model.md']`（已标注计划项）。

## 3. 顺带核对（一致，未动）

- `docs/schema/protocol/README.md` 自己的「文件」表列出了 `README.md`/`messages.md` 等，与目录实际一致（该表是协议目录内部清单）。
- `docs/schema/README.md` §硬性要求 4 的「`messages/` 例外以 `.proto` 为准」表述与 `check-protocol-docs.sh` 的判定口径一致。

## 4. 边界

- 只核了 `docs/schema/README.md`；`docs/design/README.md`、`docs/tasks/README.md`、`docs/research/README.md` 的同类「目录 README 是否列出全部文件」未做同口径对账。
- 这条也是**一次性脚本**——未加进 `doc-flags` 第六判据（那判据查「文档里提到的标识符存在」，不查「目录 README 是否列全」）。
