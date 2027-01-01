# ADR-179：`tasks-board.md` frontmatter 键表漏了真实存在的 `profile`

- **状态**：已采纳（轻轨，`contract_check=1`）
- **日期**：2027-01-01
- **关联**：ADR-178（`docs/schema` 标识符守卫）· ADR-174（用户手册配置键对账）

## 1. 问题

`docs/schema/config/tasks-board.md` 的 frontmatter 键表（8 行）**漏了一个真实存在的键**：`profile`。

- 代码里它是正式键：`crates/core/src/tasks/model.rs` 的 `fm::PROFILE = "profile"`，`Task.profile: Option<String>`（S5 任务级 profile 覆盖），`serialise` 会写出，`parse_task` 会读入并做「非空单行」校验（空值 fail-closed）。
- 文档的键表只有 `id` / `title` / `type` / `status` / `parent` / `blocks` / `acceptance` / `anchored_by`，且表下写着「**未知键 ⇒ 拒绝（fail-closed）**」。
- 后果：读者照文档判断「只能写这 8 个键」；写了 `profile` 会用但文档没说；更糟的是文档的「未知键 ⇒ 拒绝」会让人**误以为 `profile` 非法而不敢写**。

性质与 ADR-178 同族（文档 ⇄ 代码不一致），但**方向相反**：ADR-178 抓的是「文档提了代码没有的标识符」，本条是「代码有、文档没写」。第六判据（只查文档→代码）抓不到这种反向。

## 2. 改法

`docs/schema/config/tasks-board.md` 键表补 `profile` 行：`否 | 非空单行（空值 fail-closed） | S5 任务级 profile 覆盖：缺省 = 走全局默认链；未声明时不写出该键`。

机械核对（一次性脚本）：从 `model.rs` 抽 `pub const <NAME>: &str = "<key>"` 的 9 个 frontmatter 键（除 `DELIM`），与文档表行 `^\| \`<key>\`` 比对 ⇒ 修后「文档缺 = []」。

## 3. 边界

- 这次的对账是**一次性脚本**，未加进 `doc-flags` 第六判据 —— 「文档表缺键」需要「代码键清单」作为真源，而各模块的键清单形态不同（常量、serde 字段、枚举值），逐个硬化成本远高于收益。
- 只核了 `tasks-board.md` 一张键表；其余 schema 文档的「表行 ⇄ 代码字段」完整性未做同口径机械对账（ADR-178 覆盖的是「文档里的标识符在代码里存在」，不含反向）。
