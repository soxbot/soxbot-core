# ADR-196：`doc-flags` 的触发面漏了 `scripts/sync-standard.sh`（第十判据无触发）

- **状态**：已采纳（轻轨，`contract_check=1`）
- **日期**：2027-01-01
- **关联**：ADR-195（第十判据）· ADR-176（第五判据补 proto 触发面，同型）

## 1. 问题

`scripts/classify-change.sh` 的 `doc-flags` 触发面是：

```
*.md | crates/cli/src/args.rs | proto/*
```

ADR-195 新增的**第十判据**校验「`threat-matrix.md` 的语义锚 ⇄ `scripts/sync-standard.sh` 实现 + 基准 sha256」。实测：

```
$ classify --files scripts/sync-standard.sh
gates=locale-robust,ci-check        ← 不含 doc-flags
```

⇒ **改 `sync-standard.sh` 而矩阵不重核时，第十判据根本不会跑** —— 正是它要抓的那个失败面（与 ADR-176 补 `proto/*` 触发面同型：判据挂上了，但触发面缺一半）。

## 2. 改法

触发面加 `scripts/sync-standard.sh`：

```
*.md | crates/cli/src/args.rs | proto/* | scripts/sync-standard.sh) acc="${acc} doc-flags" ;;
```

**self-test 加一条断言** `⑪b sync-standard.sh 选中 doc-flags`（期望 `locale-robust,ci-check,doc-flags`）⇒ `classify --self-test` **28 → 29** 条全过。

实测：`classify --files scripts/sync-standard.sh` ⇒ `gates=locale-robust,ci-check,doc-flags` ✓。

## 3. 边界

- 只补了 `sync-standard.sh` 这一条（第十判据的直接输入）；第九判据的输入是 `crates/*/Cargo.toml`——**改 Cargo.toml 时 `doc-flags` 也不触发**（实测 `classify --files crates/core/Cargo.toml` 给 `scoped,…` 不含 doc-flags）。这条**本轮未补**（改 Cargo.toml 会触发 `scoped` 回落全量，但依赖台账判据仍不会被跑）。记录在此供后续裁定。
- 触发面是 `case "${path}"` 的 glob 匹配，`scripts/sync-standard.sh` 精确路径（不是 `scripts/*`）⇒ 不会误挂到其它脚本。
