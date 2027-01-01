# ADR-197：`doc-flags` 触发面补 `crates/*/Cargo.toml`（第九判据的输入）

- **状态**：已采纳（轻轨，`contract_check=1`）
- **日期**：2027-01-01
- **关联**：ADR-194（第九判据 依赖台账）· ADR-196（上一轮补 `sync-standard.sh` 触发面）

## 1. 问题

ADR-196 补了 `scripts/sync-standard.sh` 的触发面后，其 §3 登记了一条同型边界：**改 `crates/*/Cargo.toml` 时 `doc-flags` 也不触发** —— 而 ADR-194 的**第九判据 `dep_ledger_check`** 读的正是 `crates/*/Cargo.toml` 的 `[dependencies]`。⇒ 加一个外部依赖却忘了登 ADR-017 台账时，第九判据**不会跑**（正是它要抓的失败面）。

实测（改前）：`classify --files crates/core/Cargo.toml` ⇒ `scoped,ci-check,i18n`（不含 doc-flags）。

## 2. 改法

触发面加 `crates/*/Cargo.toml` 与根 `Cargo.toml`：

```
*.md | crates/cli/src/args.rs | proto/* | scripts/sync-standard.sh | crates/*/Cargo.toml | Cargo.toml) acc="${acc} doc-flags" ;;
```

**self-test 加断言 `⑪c`**：`crates/core/Cargo.toml` ⇒ `scoped,ci-check,i18n,doc-flags` ⇒ `classify --self-test` **29 → 30** 条全过。

**不误伤验证**：`crates/core/src/config.rs`（源码，非 toml）仍 ⇒ `scoped,i18n`（不含 doc-flags）✓。

## 3. 边界

- 触发面只加 **`Cargo.toml` 形态**（根 + `crates/*/Cargo.toml`）；`Cargo.lock` **未加**（锁文件变更不代表依赖集合变；第九判据只看 `Cargo.toml` 的 `[dependencies]`）。
- 这是「判据在、触发面缺」这个族的**第 3 例**（ADR-176 补 `proto/*`、ADR-196 补 `sync-standard.sh`、本文补 `Cargo.toml`）。**其余判据的输入是否都进了触发面，本轮未逐一复核**（例如第五判据的输入是 `proto/*` 与 `messages.md`，两者都已覆盖）。
