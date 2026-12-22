# ADR-066：0.12.0 发布批次的契约兼容说明

- 状态：Accepted（2026-12-22）
- 关联：`docs/tasks/release-0.12.0.md`、ADR-064（同判例先例——0.11.1 发布批次）、ADR-065（本批内已交付的 `/update skills` 命令面 ADR）

## 背景

0.12.0 批次（`v0.11.1..release/0.12.0`，16 提交 + 版本号抬升）触及契约类不可逆面：

- `Cargo.toml` 版本号递增（`workspace.package.version` 0.11.1 → 0.12.0）；
- `crates/cli/src/lib.rs`（`pub mod user_docs` / `pub fn now_secs` 新增公开面）；
- `crates/core/src/lib.rs` 所在的 `crates/core` 公共枚举 `SkillSource` **删变体**（`Builtin`）并新增两变体；
- `config.json` 的 `tools.exposure` **缺省语义变更**（不新增键，但缺省行为变了）。

按 `check-contract-compat.sh` 的 L2 准入要求补本兼容说明。
（判例：ADR-062 是 0.10.0、ADR-064 是 0.11.1 的同形兼容说明；`Cargo.toml` 的版本号递增本身即在不可逆面清单内 ⇒ 每个发布批次都需要一份。）

## 契约面清单与兼容性

1. **版本号**：`workspace.package.version` 0.11.1 → 0.12.0（发布门语义，非 API 变更）。
   `Cargo.lock` 六个 workspace 成员同步（`chore(release)` 提交内）。
   递增段位 = `y`：本批完成一个发布批次（对外可用能力集合变化：官方技能可更新、工具面瘦身、本地用户文档）。
2. **`SkillSource` 删变体 `Builtin` / 新增 `Official`、`Community`**：
   该枚举是 `core::prompt::skills` 的**公开面**，但消费方仅在本仓内（`cli` / `shell-tui` / 测试），
   无外部 crate 消费方（`crates/*` 是本 workspace 成员，不对外发布）。
   兼容性影响：仓内 21 处引用已同批更新；**层 4 段头文案变更**（`builtin N + …` → `official N + community N + user N + workspace/extra N`），
   该段头是模型可见文本、不属机器契约；黄金前缀快照已重钉。
   向后兼容保留：**平铺旧布局 `<root>/skills/<id>/SKILL.md` 仍扫为 `user` 层**（D6=A）——
   既有用户技能目录不需要搬家，`/skill copy` 只写 `user/` 子目录。
3. **`config.json` 的 `tools.exposure` 缺省语义变更**（S1 / D4+D9）：
   旧：未显式配置 ⇒ 所有工具 `Full`（全量注入 system prompt）。新：`mcp_` 前缀工具 ⇒ `Deferred`，
   其余（内建）仍 `Full`。**键名与值域零变化**，`tools.exposure` 显式覆盖仍然优先且两个方向都可覆盖
   （可把某个 `mcp_*` 显式改回 `full`，也可把内建工具显式改 `deferred`）。
   兼容性判断：这是**行为缺省**变化而非契约形状变化；旧 `config.json` 逐字节有效、不需要迁移。
   影响面 = 装了 MCP server 的用户，其工具默认不再全量进 prompt，需要 `tool_search` 检索后按需加载
   （该机制在 #174 已落地，本次只是改缺省档位）。
4. **`tool_search` 单次命中上限**（S1）：`MAX_SEARCH_HITS = 12`，超出部分不注入并在尾部追加一行
   提示（新键 `ExpSearchHitTruncated`，三语）。理由：一次宽泛检索不得把工具面拉回原点。
   兼容性：`Registry::tool_search` 签名与返回类型不变（仍是 `String`）；`exposure::search_index`
   本身**不截断**（纯函数，调用方可自行取全集）。
5. **CLI 命令面**：新增无横线子命令形态 `soxbot update skills`，与 `soxbot update --skills` **同义**
   （同一函数、同一 `UpdateTarget`）。已有 `--skills` 行为不变；未知子命令字 fail-closed。
6. **TUI 斜杠命令**：新增 `/update skills`（`SlashAction::Update`），`COMMANDS` 51 → 52，
   `command_desc` 三语同步。无子命令或其它子命令 ⇒ 打一行用法（fail-loud），**不触网络**。
7. **`/skill copy <id>` 语义**（D6=A）：可复制来源由「builtin」改为「official / community」，
   目标恒为 `user/<id>/SKILL.md`。旧平铺技能（扫为 `user` 层）**不再是可复制来源**（它们已经在用户层，
   复制无意义）；无此 id 时的提示如实列出当前可复制的 official/community 条目。
8. **新增 `~/.soxbot/docs/` 落盘面**（S3 / D10=A）：6 篇用户文档随二进制 `include_str!` 编译，
   在 `--init` 与启动入口（`ensure_initialized`）写入 `<root>/docs/`，带 `.version` 标记。
   **判据**：版本一致且 6 篇齐全 ⇒ 一个字节都不写（用户改过的文档不被静默覆盖）；
   版本变化 / 缺文件 / 标记损坏 ⇒ 全部重写。写盘失败只打一行告警、**不阻断启动**（与配置类 fail-closed 刻意不同）。
   兼容性：新增目录，不改既有路径语义；`SOXBOT_HOME` 覆盖时跟随 `$SOXBOT_HOME/docs/`。
9. **基座提示 v9 → v10**：层 1 新增 `## Local docs` 段（一句英文指针指向 `~/.soxbot/docs/` 或
   `$SOXBOT_HOME/docs/`）。**只放指针不内联正文**；层 1–4 仍零 CJK（`t173` 断言仍绿）。
   影响：缓存前缀字节必然漂移一次（显式升版 + 黄金快照重钉，与 ADR-034/035/051 同判例）。
10. **`crates/cli/src/lib.rs` 新增公开面**：`pub mod user_docs`（文档落盘）+ `pub fn now_secs()`
    （纪元秒单点真源，`main.rs` 的 `update` 子命令与 `tui_session.rs` 的 `/update skills` 共用）。
    只增不改；`now_secs` 是**新增函数**，不改任何既有签名。
11. **i18n 新增 19 键**（三语齐全，编译器强制）：`HelpUpdateSkillsAlias` / `OnboardOAuthMissingGoogleClient` /
    `ExpSearchHitTruncated` / `InitDocsHint` / `DocsSyncWarn` / `RtInstOfficial*` 六键 /
    `RtCfgOfficial*` 三键 / `TuiSkillCopyNoId` / `TuiSkillNoId` / `TuiSkillCopied` / `TuiUpdateUsage`。
    既有键不动（`RtInstOfficialCheckHint` 措辞由「N 个更新」改为 sha→sha——原措辞在新判据下不成立）。
12. **`RuntimeError` / `ConfigKind` 新增三变体**：`OfficialFetchFailed` / `OfficialUnpackFailed` /
    `OfficialLayoutUnexpected`（进程内错误面，无外部 API 消费方）。
13. **门禁脚本增补**（治理面，不要求兼容说明，此处登记以便追溯）：`gate.sh` 新增
    `coverage_increment_enforce` 增量覆盖率判据与 `COV_INCR_THRESHOLD=90`（业主 2026-12-22 明示批准）；
    整体阈值 94% **不下调**。判据口径与整体同源（文件集合取自 `--summary-only` 产物 ⇒ 排除清单已生效；
    region-entry 落在 diff hunk 内；排除 `mod tests` 之后测试代码）；缺基线 / 缺 segments 一律 fail-closed。

## 兼容性结论

- **协议层无字段级变更**（L3 已核：`*.proto` 改动数为 0）。
- `config.json` **无新键、无键改名**；唯一变化是 `tools.exposure` 的**缺省档位**，旧配置文件逐字节有效。
- 用户技能目录**向后兼容**：平铺 `<id>/SKILL.md` 仍扫为 `user` 层，不需要搬家。
- 公开面变更集中在 `SkillSource` 枚举（仓内消费，无外部 crate 消费方）与错误枚举新增变体（只增）。
- 新增目录（`~/.soxbot/docs/`）与新增命令形态（`update skills`）均为**只增**。
- L1 满足；L2 = 本 ADR。

## 验证

- 全量门禁 `gate.sh all`：见 `docs/tasks/release-0.12.0.md` §3（SUMMARY 原文）
- 契约兼容：`check-contract-compat.sh` rc=0（L2 本 ADR + ADR-065 + L3 无 proto 改动 + L4 conformance 回放）
- 负例全量回放：`negative-tests.sh`（含 TC-G-4c 增量覆盖率三条反向对照）
