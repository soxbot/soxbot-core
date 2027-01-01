# ADR-194：外部依赖台账覆盖率接入 `doc-flags`（第九判据）+ 补齐 ADR-017 的既有依赖行

- **状态**：已采纳（轻轨，`contract_check=1`）
- **日期**：2027-01-01
- **关联**：ADR-017（外部依赖台账义务）· ADR-187（台账漏登 2 个）· ADR-193（把这条列为未尽事项）

## 1. 问题

ADR-017 第 7 条：「此后每引入一个外部 crate，须在本 ADR 的『外部依赖台账』追加一行」。而**同文件第 15 行自述**：`check-deps.sh` **只断言 workspace 成员之间的内部边**，外部 crate 仅列出不断言 ⇒ **外部依赖引入没有机械闸门**。ADR-187 一次性人工查出台账漏登 `getrandom` / `unicode-segmentation`；ADR-193 把这条记为「未尽事项」。

另外 ADR-017 的「既有外部依赖（供对照，非本 ADR 引入）」那行**只列了 6 个**，但实测 `crates/*/Cargo.toml` 的外部直接依赖是 **19 个** —— 其中 8 个（`tokio` / `crossterm` / `crossterm_winapi` / `unicode-width` / `prost` / `prost-build` / `rquickjs` / `rustix`）既不在台账也不在那行 ⇒ **台账与既有行两处都没覆盖**。

## 2. 改法

**① 补齐 ADR-017 的既有依赖行**：把漏的 8 个依赖加进去（`crossterm_winapi` 注明「crossterm 传递依赖显式化」）。

**② 新增第九判据 `dep_ledger_check`**（`check-doc-flags.sh`）：
- **判据**：`crates/*/Cargo.toml` 的 `[dependencies]` 段里每个**外部**直接依赖名（剔除 `soxbot-*` 内部 crate），必须能在 ADR-017 文本里找到；
- **fail-closed**：`crates/*/Cargo.toml` 抽不出依赖 / ADR-017 缺失 ⇒ rc=2（不静默通过）；
- **输出显式计数**：`doc-flags: 外部依赖台账未登记=0（外部直接依赖 19 个）`（防「扫到 0 个所以看起来通过」）；
- **`--self-negative` 13 → 14 臂**：⑭ 断言 ADR-017 台账可读且含 `regex`/`tokio`（台账读不到 ⇒ 自检失效）。

**接上时抓到一处自己写的违规**：ADR-193 里我拿「程序名 + 双横线旗标」当示例描述第一条判据，被第一条判据（旗标存在性）扫到 ⇒ 改措辞。

## 3. 现状

`bash scripts/check-doc-flags.sh` **九判据全绿**，末行即新增的那条：
`doc-flags: 外部依赖台账未登记=0（外部直接依赖 19 个）`；`--self-negative` **14 臂全过**。

## 4. 边界

- 判据只查「依赖名在 ADR-017 文本里出现了」——**不查**该行有没有「版本 / 用途 / 替代方案评估」三列（形如台账表行或既有依赖行都算）。
- 只覆盖 `[dependencies]` 段（**dev-dependencies / build-dependencies 不查**；实测 `tempfile` 在 dev 段，但它在既有依赖行里所以恰好通过）。
- 依赖名匹配是**子串**（`d in txt`）—— 若某依赖名是另一个的子串（如 `serde` ⊂ `serde_json`）会放宽；当前 19 个里无此问题。
