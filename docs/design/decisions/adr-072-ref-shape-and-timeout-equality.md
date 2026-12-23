# ADR-072：ref 形状判据与两通道超时相等断言（ADR-071 剩余边界）

- **日期**：2026-12-23
- **状态**：已接受（落实 ADR-071「未做/边界」两条）
- **关联**：ADR-071（仓库坐标判据单点）、ADR-065（`update skills`）、ADR-069（版本检查通道）、
  `docs/tasks/release-0.12.2.md` §10
- **触发**：轻轨提交（0.12.2 发布后处置，第二回）

## 背景

ADR-071 收口时如实记下两条未做边界：

1. **`SOXBOT_SKILLS_REF` 无形状校验**：`prompt::official::git_ref` 只做 `trim()` 与非空，
   值会被 `format!` 进 `https://api.github.com/repos/{repo}/commits/{git_ref}`。
   `?`/`#`/`%`/`@`/`:` 或跨段 `..` 这类值能改写或截断那个 URL；空段（首尾 `/`）也会
   拼出畸形路径。当时未做的理由是「ref 形态比 `owner/name` 多，不是同一事实」——
   这个理由对「**不要误用 `is_repo_coord`**」成立，但对「不校验」不成立。
2. **两通道超时值相等无断言**：`OFFICIAL_SHA_TIMEOUT_SECS`（core）与
   `VERSION_CHECK_TIMEOUT_SECS`（runtime）同为 6，只是因为都打 `api.github.com`。
   相等没有测试钉住 ⇒ 谁改一个不改另一个，两条通道就不再同量级，且这种漂移在
   测试里看不见（两处各自的测试都只断言自己的常量）。

## 决定

1. **新增 `prompt::official::is_git_ref`**，并经 `core::prompt` 重导出为
   `official_is_git_ref`；`git_ref` 的过滤条件由 `!v.is_empty()` 改为 `is_git_ref(v)`。
   - 判据：`/` 分段，每段非空、不是 `.`/`..`、只含 ASCII 字母数字与 `_ . -`；
     整串长度 1..=255 字节。
   - **不复用 `is_repo_coord`**：后者要求「恰好两段」，而合法 ref 可以多段
     （`release/0.12`、`refs/tags/v1`）。两者共用的只是「每段字符集 + 排除 `.`/`..`」
     这条子规则——`is_git_ref` 在 doc 注释里写明这一点，避免将来被误合并。
   - **这是行为收紧**：畸形 ref 以前被原样拼进 URL，现在回落 `OFFICIAL_DEFAULT_REF`（`main`）。
2. **新增测试 `sha_timeout_matches_version_check_timeout`**（`version_check.rs`）：
   先断言两常量相等，再断言两条通道的 URL 主机同为 `api.github.com`。
   - **不合并两个常量**：它们分属不同模块、服务不同判据（commit sha vs 发布 tag），
     合并会把两个判据耦合到一处。按项目纪律「同一事实两个算点 ⇒ 要么走同一函数，
     要么补一条两处答案必须相等的测试」，这里选后者。
   - `VERSION_CHECK_TIMEOUT_SECS` 的 doc 注释补一句「相等由该测试钉住」。

## 契约影响（L2）

`classify-change.sh` 报 `contract_check=0`（同一路径近似盲区：清单只以
`crates/*/src/lib.rs` 认「公共 API 变化」）。实际影响：

- **新增公开项** `soxbot_core::prompt::official_is_git_ref(&str) -> bool`（经 `pub use` 重导出）。
- **行为变化**：`soxbot_core::prompt::official_git_ref(env)` 对畸形 ref 由「原样采用」改为
  「回落 `main`」。**收紧**。
- 无盘上格式变化、无协议改动、无新 i18n 键、无新错误变体。

## 影响面

- 合法 ref（`main`、`release/0.12`、`refs/tags/v1`、`v0.12.2`、短/全 sha）全部仍被接受，
  既有测试夹具（`SOXBOT_SKILLS_REF=v9.9.9`、`v1.2.3`）不受影响。
- 新增公开项只增不改既有签名；`prompt/mod.rs` 的 `pub use` 列表加一行。
- **不做**：不改 `v0.12.2` 发布物（tag 与 Release 资产已冻结）；不合并超时常量；
  不改 `net.denyDomains` 作用面（既有边界，见 ADR-069）。

## 验证（非恒真）

- `s5_ref_env_shape_validation`：把 `git_ref` 的过滤改回 `!v.is_empty()` ⇒ 该测试 **FAILED**，
  恢复后 13 passed。
- `sha_timeout_matches_version_check_timeout`：把 `VERSION_CHECK_TIMEOUT_SECS` 改成 7 ⇒
  该测试 **FAILED**，恢复后 11 passed。
