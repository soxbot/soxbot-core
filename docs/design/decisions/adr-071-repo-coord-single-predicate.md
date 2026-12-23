# ADR-071：仓库坐标判据收敛为单点（`prompt::official_is_repo_coord`）

- **日期**：2026-12-23
- **状态**：已接受（落实 `release-0.12.2` 复评卫生项 ①②）
- **关联**：ADR-069（`version_check` 模块）、`docs/tasks/release-0.12.2-review-round2.md` §5「后续卫生项」、
  `docs/tasks/release-0.12.2.md`
- **触发**：轻轨提交（0.12.2 发布后处置）

## 背景

0.12.2 复评留下两条不阻塞的卫生项：

1. **「仓库坐标」判据有两个算点，口径分叉**：
   - `runtime::version_check::release_repo`（`SOXBOT_RELEASE_REPO`）做 `owner/name` 形状校验；
   - `core::prompt::official::repo`（`SOXBOT_SKILLS_REPO`）**只做 `trim()` 与非空**，
     不做形状校验。

   两者读的环境变量不同（是两件事），但「什么算合法的 `owner/name`」是**同一件事**。
   项目纪律：`同一事实两个算点 ⇒ 要么走同一函数，要么补一条「同一输入下两处答案必须相等」的测试`。
   此前两处各写一份判据，将来一方改了另一方不会跟着变。

2. **两条通道对 `Offline` 的成因归类没有相等断言**：
   `version_check::check_latest_version_status` 与
   `installer::check_official_update_status` 各自把「fetch 失败 / 坏体 / 非 2xx」折叠成 `Offline`。
   当前两边答案相等（两处都折进 Offline），但这是巧合式的相等，没有断言钉住。

## 决定

1. **判据收敛为单点**：把 `owner/name` 形状判据（`is_repo_coord`）的实现上移到
   `core::prompt::official`，以 `pub use official::{is_repo_coord as official_is_repo_coord}`
   从 `core::prompt` 重导出；`runtime::version_check::is_repo_coord` 改为**委托调用**它
   （函数保留作 `runtime` 内部命名，实现只剩一行）。
   `prompt::official::repo` 的过滤条件由 `!v.is_empty()` 改为 `is_repo_coord(v)`——
   **这是行为变化**：`SOXBOT_SKILLS_REPO` 以前接受任意非空串，现在畸形坐标回落 `OFFICIAL_REPO`。
2. **补相等断言**（`version_check.rs` 测试模块）：
   - `both_channels_agree_on_repo_coord_validation`：12 个畸形输入逐例断言两条通道
     判别函数给出同一答案、且都回落各自缺省；3 个合法坐标都采用。
   - `both_channels_agree_on_offline_causes`：fetch 失败与坏体两种输入下，
     两条通道都归 `Offline`（技能 `OfficialCheck::Offline`、版本 `VersionCheck::Offline`）。
   - `core` 侧新增 `s5_repo_env_shape_validation`（原先只测「空白回落缺省」，
     未覆盖畸形坐标）。

## 契约影响（L2）

`classify-change.sh` 报 `contract_check=0`——不可逆面清单用 `crates/*/src/lib.rs` 作
「公共 API 变化」的**路径近似**，覆盖不到 `prompt/mod.rs` 的公开重导出（清单注释自承
该边界不得读作已穷尽）。实际影响：

- **新增公开项** `soxbot_core::prompt::official_is_repo_coord(&str) -> bool`（经 `pub use` 重导出）。
- **行为变化**：`soxbot_core::prompt::official_repo(env)` 对畸形 `owner/name` 由
  「原样采用」改为「回落 `OFFICIAL_REPO`」。这是**收紧**（畸形值不再被拼进
  `https://api.github.com/repos/{repo}/...` 与 `https://codeload.github.com/{repo}/...`）。
- 无盘上格式变化、无协议改动、无新 i18n 键。

## 影响面与理由

- **收紧是安全的**：合法的 `owner/name`（`[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+`，排除 `.`/`..` 段）
  全部仍被接受（既有测试 `s5_env_overrides_fall_back_to_defaults` 的 `me/mirror` 仍通过）。
  不合形状的值原先会被直接拼进 URL（`owner/na@me` 可做 host 注入原料），现在被拒。
- **不新增模块、不新增依赖**：只在既有 `prompt::official` 上加一个 `pub fn` 与一行 `pub use`。
- **替代方案（未采纳）**：只在 `version_check.rs` 里留一份判据、`official.rs` 不动。
  未采纳的理由：那等于把「两个算点口径分叉」这件事原样留在仓里，只是换了个位置记录它。

## 未做/边界（如实记录）

> **后续（同一批发布后处置的第二回，见 ADR-072）**：下面两条已补上——超时相等断言
> 与 `SOXBOT_SKILLS_REF` 形状校验。保留原文以记录当时为何未做。

- 没有为「两通道的超时值必须相等」加断言：`OFFICIAL_SHA_TIMEOUT_SECS` 与
  `VERSION_CHECK_TIMEOUT_SECS` 现同为 6，但它们是**各自的常量**（都打 `api.github.com`、
  共享匿名限额池）。相等是巧合而非约定；是否要合并为单点属另一个决定，本批不动。
  ⇒ **已由 ADR-072 §2 处置**（补相等断言，仍不合并常量）。
- 未给 `SOXBOT_SKILLS_REF`（ref 参数）加形状校验：ref 形态更多（分支名 / tag / 短 sha），
  与 `owner/name` 不是同一事实；`parse_sha` 已对 sha 形态有判据。
  ⇒ **已由 ADR-072 §1 处置**（新增 `is_git_ref`，不误用 `is_repo_coord`）。
