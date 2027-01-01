# ADR-190：`self-sha256` 自锚校验接入 `doc-flags`（第八判据）

- **状态**：已采纳（轻轨，`contract_check=1`）
- **日期**：2027-01-01
- **关联**：ADR-189（threat-matrix 自锚失效）· `negative-tests.sh` TC-26-3 · `INTERNAL_DOCS_PRESENT` 开源检出守卫

## 1. 问题

ADR-189 查出 `docs/principles/threat-matrix.md` 的 `self-sha256` 自锚失配，而**固化该判定的 `negative-tests.sh` TC-26 整段被开源检出守卫 `na` 掉**（`INTERNAL_DOCS_PRESENT=0`）⇒ 在这个检出上**没有任何门禁**会拦「改矩阵忘重算自锚」。所以那一类缺陷（改文档忘重算锚）在开源检出上是**长期不可见**的。

## 2. 改法

在 `scripts/check-doc-flags.sh` 新增**第八判据 `self_anchor_check`**（`doc-flags` 在轻轨与开源检出都跑）：

- **判据**：对每个含 `self-sha256 = <64hex>` 的**已跟踪 md**，按 §2 第 7 条同一算法（仅把**含 self-sha256 的那一行**的 64 位 hex 换成 64 个 `0`，其余字节不动；再对全文算 SHA-256）必须等于原值。
- **无可选锚不报**（不 fail-closed 说「必须存在」—— 自锚是可选的）；扫描面为空仍 fail-closed。
- **`--self-negative` 12 → 13 臂**（双向）：
  - ⑬-a 注入一个 `self-sha256 = 000…0` 的 md ⇒ 必须报出该文件且计数为 1；
  - ⑬-b 注入一个**算对锚**的 md ⇒ 不得误报（防恒真）。
  - 注入用 `DOC_FLAGS_SELFANCHOR_EXTRA`，不碰真树、不碰 git index。
- 输出行：`doc-flags: self-sha256 自锚校验失败=0（扫 1 个带锚文件）`（显式打印扫描数，防「扫到 0 个所以看起来通过」）。

**接上的时候立刻抓到一例自己写的断链**：ADR-188 里我照 AGENTS.md 原文抄了 `[red-lines.md](docs/principles/red-lines.md)`，在 `docs/design/decisions/` 下解析不到（缺两层 `../`）⇒ 第三判据报 `文档相对链接断裂=1` ⇒ 改成代码跨度写法修掉。

## 3. 现状

`bash scripts/check-doc-flags.sh` **八判据全绿**：
旗标违规 0 · ADR 索引 190/190（未登记 0 ｜ 死链 0）· 相对链接断裂 0 · 用户手册子命令越界 0 · 协议锚点对齐 OK · schema 标识符越界 0（26 篇）· 目录 README 清单漏列 0（9 篇）· **self-sha256 自锚失败 0（扫 1 个带锚文件）**。`--self-negative` **13 臂全过**。

## 4. 边界

- 判据只查「锚值正确」，不查「这个文件该不该有锚」（自锚是可选）。
- TC-26 那套（锚集双射 / MISMATCH / BASE）仍只在 `negative-tests.sh`（有内部文档的检出才跑）；本轮只把「self-sha256 值对不对」这一条挪到常跑门禁，**没有**移植 TC-26-1/2（锚 ↔ `MX_SPEC` 双射）。
- 只认 `self-sha256 = <64hex>` 这一种锚形态；其它自校验≈无。
