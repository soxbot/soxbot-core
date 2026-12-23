# ADR-076：0.12.3 发布批次的契约兼容说明

- 状态：Accepted（2026-12-23）
- 关联：`docs/tasks/release-0.12.3.md`、ADR-071 / ADR-072（本批公开面变化的逐条登记）、
  ADR-073 / ADR-074 / ADR-075（本批判据面变化）、ADR-070（0.12.2 同形说明）

## 背景

0.12.3 是 `z` 段版本：相对 `v0.12.2` tag，**用户可见行为变化只有一处收紧**——
两个环境变量 `SOXBOT_SKILLS_REPO` / `SOXBOT_SKILLS_REF` 增加形状校验，畸形值回落缺省。
其余是判据面（`scripts/**`）与测试补齐，不进二进制能力集合。

## 批次范围

`git log --oneline v0.12.2..HEAD` 共 9 笔，其中两笔（`fdd8a69` 合并、`18d6903` 资产台账）
属于 **0.12.2 收口**，不是本批改动。**本批 = 7 笔**：

| # | commit | 主题 | 面 |
| --- | --- | --- | --- |
| 1 | `fe5b646` | `owner/name` 判据收敛单点 + 跨通道相等断言 + Release Note 统计改正 | `crates/**`（公开项）+ docs |
| 2 | `ea863d4` | `SOXBOT_SKILLS_REF` 形状校验 + 两通道超时相等断言 | `crates/**`（公开项） |
| 3 | `3de17fc` | 契约面判据收归单一真相源（消双份清单）+ `mod.rs` 入清单 | `scripts/**` |
| 4 | `ac25134` | `pub use` 重导出面按 diff 内容判（ADR-074） | `scripts/**` |
| 5 | `53f1bb7` | `pub use` 判据由行首放宽为语句级（ADR-075） | `scripts/**` |
| 6 | `df71f6f` | 有界 flake 复现器 `scripts/load-flake-repro.sh` | `scripts/**`（新增脚本） |
| 7 | `b1daa29` | negative-tests 编译缓存跨运行复用 | `scripts/**` |

**范围统计**（本批 7 笔 `fe5b646^..b1daa29`，复评 N-1/N-2 已改正）：

| 面 | 文件 | 行 |
| --- | --- | --- |
| 本批 7 笔合计 | 15 | **+1558 −71** |
| 仅 `crates/` | 3 | +317 −17 |
| 仅 `scripts/` | 4 | +682 −40 |
| 仅 `docs/` | 8 | **+559 −14** |

（`v0.12.2..de6c0b7` = 19 文件 / +1856 −81，含两笔 0.12.2 收口与 Note/ADR。
数字随 HEAD 增长会变；范围归属不依赖数字，依据是逐笔 `git show --stat`。）

## 契约面清单

1. **版本号**：`workspace.package.version` 0.12.2 → 0.12.3；`Cargo.lock` 六个 workspace 成员同步。
   递增段位 = `z`（缺陷/判据修复，无新能力面）。
2. **新增公开项 2 个**（`crates/core/src/prompt/mod.rs` 重导出）：
   - `soxbot_core::prompt::official_is_repo_coord`（`prompt::official::is_repo_coord`）
   - `soxbot_core::prompt::official_is_git_ref`（`prompt::official::is_git_ref`）
   两者**只增不改**：既有函数签名、`OfficialMeta` 结构、模块布局零变化。
   消费方仅本 workspace（`runtime::version_check` 走重导出），本仓 crate 不对外发布。
3. **行为收紧 2 处（环境变量形状校验）**：
   - `SOXBOT_SKILLS_REPO`：原先只 `trim()` + 非空；现须经 `is_repo_coord`
     （`owner/name` 恰两段、每段非空非 `.`/`..`、仅 `[A-Za-z0-9_.-]`），不合 ⇒ 回落 `OFFICIAL_REPO`。
   - `SOXBOT_SKILLS_REF`：原先只 `trim()` + 非空；现须经 `is_git_ref`
     （`/` 分段、每段非空非 `.`/`..`、仅 `[A-Za-z0-9_.-]`、整串 1..=255 字节），不合 ⇒ 回落 `main`。
   **为什么是收紧而不是破坏性变更**：此前畸形值会被 `format!` 原样拼进
   `https://api.github.com/repos/{repo}/commits/{ref}`，`?`/`#`/`%`/`@`/`:` 与跨段 `..`
   能改写或截断该 URL。合法值（含 `release/0.12`、`refs/tags/v1`、40 位 sha）行为不变。
4. **判据面（`scripts/**`，不进二进制）**：`classify-change.sh` 的不可逆面清单新增
   `crates/*/src/mod.rs` 与 `crates/*/src/*/mod.rs`，并新增 `pub use` 的 **diff 内容判据**
   （语句级）；`check-contract-compat.sh` 的私抄清单删除、改由 `classify --print-contract-sensitive`
   派生（fail-closed）；新增 `--sensitive-stdin` / `--pub-use-files` / `--print-contract-sensitive`。
   **对开源使用者的影响**：`scripts/` 不在分发包内（`include_str!` 无 `scripts/**`），
   故对二进制无影响；对仓库贡献者的影响是「改 `mod.rs` 或增删 `pub use` 会被要求同批带 ADR」。
5. **新增脚本 `scripts/load-flake-repro.sh`**（不入分发包）：有界负载复现器，三参数有上限
   （iterations ≤10 / hog_secs ≤60 / hogs ≤4），自终止循环 + `trap cleanup`。
6. **无可逆面变化**：`*.proto` 改动数 **0**；`config.json` 无新键无改名；`models.json` 无变化；
   `docs/user/**` 未改（`DOCS_VERSION` 仍 2）；i18n 键未增未改（`i18n` 门禁实测 0 行 == 基线 0）。

## 诚实边界

- **`SOXBOT_SKILLS_REPO` / `SOXBOT_SKILLS_REF` 的形状校验会拒掉此前被接受的值**：
  任何非 `[A-Za-z0-9_.-]` 字符（含空格、Unicode、`+`）现在一律回落缺省。
  这是**有意的收紧**；此前这类值本就无法形成合法 GitHub API URL。
- **判据面仍有未穷尽边界**（ADR-074/075 已登记）：只看 diff ⇒ 历史上已存在且本次未改动的
  `pub use` 不在判据内；`crates/*/src/**/mod.rs` 之外的文件（如 `src/foo.rs` 里的
  `pub use`）由内容判据覆盖，但**跨文件移动**只在 `--name-status -M` 的 `R*` 行上判。
- **本批的 `standard` 门禁曾 FAIL**：原因是上一轮把教训 L-X 写入仓库真源
  `docs/agents/templates/appendix/lessons.md` 后**未同步**到全局副本；
  而 `scripts/sync-standard.sh` 因 `docs/agents/` 已在开源化提交（`4bffb17` / `d2addbd`）
  被移出 Git 跟踪，`git cat-file -e HEAD:<src>` 失败 ⇒ 同步脚本 fail-closed 拒绝执行。
  处置：手工备份后对齐全局副本（见 `docs/tasks/release-0.12.3.md` §3），门禁恢复 PASS；
  **同步脚本的这个缺口未修**（属另一件事，已如实登记）。

## 兼容性结论

- **无破坏性变更**：公开面只增 2 个纯函数；两处环境变量形状校验是收紧，
  非法值此前无法形成合法 URL。
- L1 满足；L2 = 本 ADR + ADR-071 / ADR-072。

## 验证

- 全量门禁 `gate.sh all`：`passed=11 failed=0 not_implemented=0`
- 契约兼容：`check-contract-compat.sh` rc=0
- 区域覆盖 94.04%（下限 94）；新增生产代码区域覆盖 100.00%（下限 90）
- 新增测试：`s5_repo_env_shape_validation`（**11 畸形** —— 评审 F-3 改正；另有 2 条合法值断言）、`s5_ref_env_shape_validation`
  （8 合法 + 17 畸形 + 255/256 边界）、`both_channels_agree_on_repo_coord_validation`、
  `both_channels_agree_on_offline_causes`、`sha_timeout_matches_version_check_timeout`
  —— 每条均已**反向验证非恒真**（改坏实现后转红）
