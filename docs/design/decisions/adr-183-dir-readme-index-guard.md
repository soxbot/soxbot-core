# ADR-183：目录 README 清单覆盖率守卫（doc-flags 第七判据）+ 修 3 处清单漏列

- **状态**：已采纳（轻轨，`contract_check=1`）
- **日期**：2027-01-01
- **关联**：ADR-162（ADR 边界段回填）· ADR-178/179/180/181（文档⇄代码一致性族）· ADR-182（`docs/schema/README.md` 索引）

## 1. 问题

ADR-182 修了 `docs/schema/README.md` 的索引之后，同样的形态在别的目录还存在。一轮全量脚本扫 `docs/**/README.md`（排除 `docs/tasks/` 台账目录：按设计不逐条列）：**3 处真漏列**：

| 文件 | 漏列 |
| --- | --- |
| `docs/schema/protocol/README.md` | `intercom.md`（文件表只有 README/messages/errors 三行） |
| `docs/design/README.md` | `e2e-walkthrough.md`、`eval-harness-design.md`（根目录两份文件没被结构表点到） |
| `docs/design/product/README.md` | `roadmap.md`（11 篇只列 10 篇） |

外加 ADR-182 已修的 `docs/schema/README.md`（漏 10 篇 + phantom `data-model.md`）。

## 2. 改法

**文档**：三处补行/补链接（都是**纯增**）。

**机械守卫**（`check-doc-flags.sh` 第七判据 `dir_readme_check`）：
- 扫描面：`docs/**/README.md` 里，同目录有至少 1 个非 README 的 `.md` 的那些；排除 `docs/tasks`（台账目录按设计不逐条列）与 `evidence*` 目录。
- 判据：README 正文必须提到同目录每个 `.md` 的文件名（README.md 自身除外）。
- 扫描根可用 `DOC_FLAGS_DIRREADME_ROOT` 覆盖（供自检注入用，不碰真 `docs/`）。
- **无扫描面 ⇒ fail-closed**（`__EMPTY_DIRREADME__` rc=2）。
- `--self-negative` **11 → 12 臂**：⑫ 造一个临时 `docs/`-形树，`sub/README.md` 只提 `alpha.md` 而漏 `beta.md` ⇒ 断言报出 `beta.md`。

## 3. 现状

`bash scripts/check-doc-flags.sh` 七判据全绿：
旗标违规 0 · ADR 索引 182/182（未登记 0 ｜ 死链 0）· 相对链接断裂 0 · 用户手册子命令越界 0 · 协议锚点对齐 OK · schema 标识符越界 0（26 篇）· **目录 README 清单漏列 0（扫 9 篇）**。

## 4. 边界

- 判据是「README 正文提到该文件名」——**不校验描述是否正确**，也不校验顺序/分组。
- `docs/tasks/` 与 `evidence*` 排除在外；`docs/design/decisions/README.md`（ADR 索引表，归第二判据管）不在此判据范围（它同目录只有 adr-*.md + README，已在第二判据双向覆盖）。
- 「目录里有 README 但 README 完全没清单概念」的形态：只要同目录有 `.md` 没被提到就会报红——若某个目录确实不该列清单，需要显式在排除名单里说明理由（当前只有 `docs/tasks`）。
