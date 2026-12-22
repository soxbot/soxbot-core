# ADR-068：0.12.1 发布批次的契约兼容说明

- 状态：Accepted（2026-12-22）
- 关联：`docs/tasks/release-0.12.1.md`、ADR-066（0.12.0 同形说明）、ADR-067（本批的安全修复所登记契约变更）、ADR-064 / ADR-062（同判例先例）

## 背景

0.12.1 是**补丁版**（`z` 段），只包含 v0.12.0 之后的一批**安全修复与评审遗留处置**，
不含新功能面。批次范围：`v0.12.0..release/0.12.1`，即 `d246188`（0.12.0 收口合并）之后、
`505842e` 及其祖先 `5893eac` / `4b6989c` / `12dcbdd` / `9948a18`。

**为什么单独发一版**（而非并入下一批）：`v0.12.0` 的 tag 树上**没有**解包守卫
（实测：`git show v0.12.0:crates/runtime/src/installer.rs | grep -c check_tar_entry_names` = 0；
`505842e` 上为 7）。缺失的守卫允许 `.tar.gz` 中的符号链接条目被以下路径利用：
`tar` 解出符号链接 → `copy_dir` 中的 `std::fs::copy` **跟随链接** → 链接目标的内容被当作技能正文
拷入 `official/` → 该内容进入 system prompt（层 2 技能索引）。这是**从远端归档到模型上下文的
数据通路**，属安全面缺陷，不应跨批次拖延。

## 契约面清单与兼容性

1. **版本号**：`workspace.package.version` 0.12.0 → 0.12.1；`Cargo.lock` 六个 workspace 成员同步。
   递增段位 = `z`：只含缺陷修复，无新能力面（对外能力集合与 0.12.0 相同）。
2. **`OfficialMeta::updated_at` 类型变更 `u64` → `Option<u64>`**：这是本批**唯一的公开 API 形状变化**。
   - `OfficialMeta` 经 `pub mod prompt` → `pub use OfficialMeta`（见 `crates/core/src/prompt/mod.rs`）
     暴露为 `soxbot-core` 的公开面。**消费方仅本 workspace 成员**（`cli` / `runtime` / 测试），
     本仓 crates 不对外发布，无第三方 crate 消费方。
   - 语义变化：时钟不可信（系统时间早于 2020-01-01）时**省略该键**，而非写 `0`。
     理由：盘上的 `0` 会被将来「按更新时间排序」的消费者读成「最旧」，与「从未可靠记录」是两件事。
   - **盘上格式向后兼容**：`.official.json` 中既有的 `"updated_at": 0` 在读取时视为
     「未可靠记录」（`from_json` 映射为 `None`）；缺少该键同样读作 `None`。旧文件逐字节有效，
     **无需迁移**。
   - 为何走 ADR 而非仅依赖机械判定：`scripts/classify-change.sh` 的不可逆面清单用
     `crates/*/src/lib.rs` 作**公共 API 变化的路径近似**，覆盖不到其它模块的 pub 重导出
     （清单注释自承该边界「不得被读作已穷尽」）。本次改动落在该盲区 ⇒ 机械判定给出
     `contract_check=0`，但事实是公开类型变了。按 R3（不凭机械判定代替事实核查）显式登记。
     详版见 **ADR-067**。
3. **`ConfigKind` 新增变体 `UnsupportedEntryType { path, kind }`**（见 `crates/runtime/src/error.rs`
   `5893eac` 的 diff）：本批**确实新增了错误变体**。`kind` 取值 `symlink` / `special file` /
   `absolute` / `parent-dir`。该枚举是进程内错误面（`RuntimeError::config` 的载荷），
   无外部 API 消费方；只增不改，既有变体与匹配臂不变。
4. **i18n 新增键 `RtCfgUnsupportedEntryType`**（三语齐全，编译器强制；`{0}` = 条目路径，
   `{1}` = 违规原因）：本批**确实新增了 i18n 键**。既有键措辞不动。
5. **`~/.soxbot/skills/official/` 盘上布局零变化**：守卫只**拒绝**不合法归档，不改变合法归档的
   落盘路径与文件集合。合法归档的解包结果与 0.12.0 逐字节相同。
6. **`crates/core/skills/` 目录删除**（7 篇 `SKILL.md`）：该目录在 S3 移除编译内置层后已无任何
   引用（`crates/`、`scripts/`、`build.rs`、`include_str!` 均零命中）。它不是公开 API、
   不参与构建、不进二进制。删除属仓库清理，无兼容性影响。
7. **`updated_at` 省略语义的可观测面**：`soxbot update skills` 之后 `.official.json` 可能不含
   `updated_at` 键。**判据**：该字段是诊断信息，不是功能开关；缺键与 `0` 等价（均读作 None）。
8. **`scripts/negative-tests.sh` 判据增补**（治理面，登记以便追溯）：TC-G-4c 的 hunk 行数改为
   `git diff` 实测推导（手算值降级为核对锚点），并新增「手算值 == 实测值」断言。
   负例总数不变（断言只在失败时计入 FAIL）。
9. **无协议层变更**：`*.proto` 改动数为 0；`config.json` 无新键、无改名。

## 兼容性结论

- **无破坏性变更**：公开面唯一形状变化是 `updated_at` 的类型，且无第三方消费方；
  盘上格式对旧文件向后兼容（`0` / 缺键均读作 None）。
- 合法归档的解包行为与落盘结果不变；守卫只拒绝原本会**静默污染**的归档。
- 删除 `crates/core/skills/` 无构建与 API 影响。
- L1 满足；L2 = 本 ADR + ADR-067。

## 验证

- 全量门禁 `gate.sh all`：见 `docs/tasks/release-0.12.1.md` §3
- 契约兼容：`check-contract-compat.sh` rc=0
- 负例全量回放：`negative-tests.sh`（含 TC-G-4c 的三条反向对照与新增等式断言）
- 守卫的实测证据：`m1_symlink_entry_is_rejected` / `m1_parent_dir_entry_is_rejected_by_name_check` /
  `m1_parent_dir_archive_fails_closed_end_to_end` 三条测试，其中第三条端到端验证
  「拒绝 + 不留半成品」
