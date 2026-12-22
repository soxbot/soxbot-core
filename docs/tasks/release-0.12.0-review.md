# Release 0.12.0 — 独立评审报告（MANUAL 步）

> 本文件是 `docs/tasks/release-0.12.0.md` §4「独立评审（MANUAL 步）」的产出，
> 也是 Release Note §5「评分与评级」与 §7 清单第 2 项的唯一判据来源。
> 评审方独立于实现者：**只读**仓库与 git，除本文件外未修改任何文件，未 commit / 未 push。

## 1. 评审者与范围

| 项 | 内容 |
| --- | --- |
| 评审者 | 独立评审子代理（reviewer 角色，只读） |
| 分支 | `release/0.12.0` |
| 范围 | `git diff v0.11.1..HEAD`（61 文件，+7803 / −437）；`git log --oneline v0.11.1..HEAD`（18 行，含 1 个 merge） |
| 评审基准 | `v0.11.1`（= `0c443b0`，0.11.1 发布门已通过并打 tag 的树） |
| 评审日期 | 2026-12-22 |
| 维度 | ① 安全 ② 资源 ③ 正确性 ④ 架构偏离 / 门禁强度 |
| 硬约束 | 铁律 R1（无 CI workflow）、R2（无 Co-authored-by）、R3（门禁不得弱化）、无明文 secret |
| 方法 | 读 diff + 读相关文件全文（未采样即下结论）；门禁判据逐函数读；硬约束用全仓字符串检索复核 |

**读过并用于判定的具体面**（不是"看起来没问题"，是逐条读过）：

- `scripts/gate.sh`（`COV_REGION_THRESHOLD` / `COV_INCR_THRESHOLD` / `coverage_increment_enforce` 全文 /
  `run_coverage` 调用次序）+ `scripts/negative-tests.sh` TC-G-4c 全文
- `crates/core/src/exposure.rs`（`default_for` / `exposure_of` / `split_defs` / 三个 S1 测试）
- `crates/core/src/tools/registry.rs`（`TOOL_TABLE` 表项逐条数、`apply_exposure`、`tool_search`、`build_with_mcp`、S1 截断测试）
- `crates/core/src/prompt/skills.rs`（`discover` / `scan_user_root` / `scan_root_filtered` / `SkillSource` / S2+S5 测试）
- `crates/core/src/prompt/official.rs`（URL 构造 / sha 解析 / 元数据读写 / 计数）
- `crates/core/src/prompt/builtin.rs`（v9→v10 指针）/ `prompt/assembly.rs` 黄金快照
- `crates/runtime/src/installer.rs`（`update_official_skills` / `check_official_update_status` / `copy_dir` / `run_tar` / `copy_dir` 条目过滤）
- `crates/cli/src/user_docs.rs`（`sync_docs` / `docs_are_current` / 8 条测试）+ `crates/cli/src/init.rs`（`run_init_with` / `sync_user_docs`）
- `crates/cli/src/tui_session.rs`（`spawn_startup_official_check` / `startup_check_line` / `runtime_paths_for_check` / 主循环 `try_recv`）
- `crates/cli/src/main.rs`（`ensure_initialized` 文档同步 + `cmd_update` 官方层拉取）
- `crates/core/src/provider/sync.rs::http_get_bytes`（限长/超时/状态码）+ `provider/oauth.rs` 环境变量常量位点
- `docs/tasks/release-0.12.0.md`（范围统计与台账声明 vs 实际）

## 2. 结论

**结论：不可发布（0 blocker / 1 major / 4 minor / 3 nit）。**

按 R3 的口径，blocker 数为 0 ⇒ 不存在「必须修否则门禁失真」的缺陷；但本报告有 **1 条 major**
会**实质性削弱本批的核心声明与发布记录的可信度**（见 M1：增量覆盖率判据在本批**一次都没有被真正应用**，
而 Release Note §3 把它写成了本批的门禁证据）。按本项目 0.10.0/0.11.1 的先例（0.11.1 第二轮
「不可发布 + 2 residual blocker」），评审方判定：**M1 需在打 tag 之前以文档增补方式处置**，
处置后可直接放行，无需重跑门禁、无需改动任何代码。

放行条件（逐条可机械核验）：

- [ ] M1：`docs/tasks/release-0.12.0.md` §3 的覆盖率证据行补一句「本批 0.12.0 的增量判据
      **未对 S1–S10 的 7803 行改动求值**（判据引入于 `cc867aa`，同一提交即被带入本批；
      运行发布门时的 base 已含该改动 ⇒ `NO_ADDED_PROD_REGIONS`）」，并说明该判据从下一批起生效。
- [ ] 其余 major/minor/nit：可留作轻轨待办，不阻塞本批（本报告第 5 节逐条给了建议改法）。

## 3. 检查过并判定无问题的面

| # | 检查面 | 判据 / 证据 | 结论 |
| --- | --- | --- | --- |
| 1 | **R1：无 GitHub Actions / CI workflow** | `.github/` 只有 `ISSUE_TEMPLATE/` 与 `pull_request_template.md`；diff 中无 `.github/workflows` 新增 | 合规 |
| 2 | **R2：无 Co-authored-by** | 全仓 `search_grep "Co-authored-by"`（字面）零命中；`v0.11.1..HEAD` 的 18 个提交作者全为 `liangbo-odn <liangbo@onedotnet.com>` | 合规 |
| 3 | **R3 中的「无明文 secret」** | 全仓检索 `ghp_` / `sk-` / `AIza` / `GOCSPX-` / `BEGIN ... PRIVATE KEY` / `Co-authored`：`ghp_` 仅出现在 `crates/runtime/src/logging.rs` 的**脱敏前缀表**与脱敏测试断言（`redact("ghp_0123456789abcdef") == "ghp_***"`），非凭据；`sk-` 仅出现在 `crates/cli/src/onboard.rs` 的**测试夹具**（`sk-secret-xyz`、`sk-or-v1-oauth`、`sk-x/y/z`，均本地桩字符串） | 合规（无真实凭据） |
| 4 | **Google OAuth 凭据未内嵌** | `crates/core/src/provider/oauth.rs:1165/1167` 定义 `SOXBOT_GOOGLE_OAUTH_CLIENT_ID` / `..._SECRET` 两个**环境变量名**常量；`oauth.rs:1187-1188` 走 `lookup(...)` 读取，缺任一即 `Err`（`crates/cli/src/onboard.rs:2139` 测试 `run_oauth_flow_google_pkce_missing_client_fails_closed` 钉死 fail-closed 且错误文本点名两个变量）。Release Note 的承诺与代码一致 | 合规 |
| 5 | **`ExposureConfig::default_for` 不会让内建工具失去注入** | 逐条数 `registry.rs:579-683` 的 `TOOL_TABLE` 恰为 14 个表项（`bash` / `bash_bg` / `fetch` / `fs_edit` / `fs_list` / `fs_patch` / `fs_read` / `fs_write` / `git` / `search_find` / `search_glob` / `search_grep` / `skill` / `web`），无一以 `mcp_` 开头 ⇒ `default_for` 全返回 `Full`。`crates/runtime/src/run.rs:7144-7149` 断言「缺省配置下 `defs_gov.len() == tool_names().len()`」，即内建工具一个不少；`crates/runtime/src/run.rs:13340-13347` 交叉钉住「MCP 缺省进 deferred 索引、不进 defs」。显式覆盖双向可逆（`exposure.rs` 的 `s1_default_for_mcp_prefix_is_deferred` 覆盖两个方向） | 合规（工具数为 14 而非 15，见 m2） |
| 6 | **`MAX_SEARCH_HITS` 截断提示确实存在且可达** | `registry.rs:1066-1070` 在 `hits.len() > shown` 时追加 `ExpSearchHitTruncated`；`messages.rs:1216` 三语齐备（zh 文案含"仅加载前 {} 条"）。`registry.rs:1295` 的 `s1_tool_search_caps_hits_per_call` 用 20 个 MCP 桩工具真实走到该分支（`assert_eq!(loaded, MAX_SEARCH_HITS)` + `assert!(out.contains("仅加载前 12 条"))`），测试前提成立（不再被条件断言掩盖） | 合规 |
| 7 | **`SkillSource` 层序 + 平铺旧布局兼容（D6=A）** | `skills.rs:404-421` 的 `scan_user_root` 依次扫 `official/` → `community/` → `user/` → 平铺（`keep` 闭包排除三个保留子目录与点前缀条目）。层序**实现**与声明一致（读代码逐行核对）；`s2_layer_subdirectories_scan_into_their_own_sources`（`skills.rs:1428`）本意断言标签序列 `official/* → community/* → user/* → user/flat-*` 与两条真实盘上路径，**但该函数没有 `#[test]` 属性、不被测试框架收集**（见 n2）⇒ 本条是**读代码**判定，行为侧由 `s2_source_labels_include_official_and_community` 与 `s5_meta_file_inside_layer_dir_is_not_an_error` 两条活测试部分覆盖（它们只断言标签字面量与点文件过滤，不断言层序与平铺条目） | 实现合规；**测试空缺**（n2） |
| 8 | **官方技能「拉取失败 / 离线 / 未安装」三态** | `installer.rs:743-770`：无本地元数据 ⇒ `NotInstalled`（静默）；取远端 sha 失败 ⇒ `Offline`（回一行）；sha 相同 ⇒ `UpToDate`（静默）；不同 ⇒ `Update{from,to}`。`tui_session.rs:3033-3051` 的 `startup_check_line` 把三态映射为「至多一行」，`Update` 只说 sha→sha 不声称条目数（`s7_startup_line_maps_three_states` 断言 `!line.contains("个更新")`）。`installer.rs:641-660` 在**显式** `update skills` 路径上进一步区分「从未安装」(`RtInstOfficialUnavailable`) 与「已装但本次失败」(`RtInstOfficialFetchFailed`) | 合规 |
| 9 | **`user_docs` 的版本判据与失败处理** | `user_docs.rs:106-115` 的 `docs_are_current` = 标记可解析且 `== DOCS_VERSION` **且** 6 篇 `is_file()`；三条件任一不满足即重写（`s9_missing_file_triggers_rewrite` / `s9_corrupt_marker_rewrites` 钉住自愈）。版本一致 ⇒ 一个字节都不写（`s9_second_sync_does_not_rewrite` 用哨兵内容证明，不靠 mtime）。写失败 ⇒ `Err(路径 + 原因)`，`main.rs:130-132` 只 `eprintln!` 告警继续启动，`init.rs:318-322` 把 `Err` 吞成 `docs_written=false`（不阻断、不误报已写） | 合规（注释重复见 n1） |
| 10 | **S7 启动后台检查：不阻塞、不写文件、线程有界** | `tui_session.rs:3090-3100` 只 `thread::spawn` 一次并投递 mpsc 结果；主循环 `tui_session.rs:7700` 用 `try_recv`（非阻塞）消费，至多推一行。线程内只调 `check_official_update_status`（`#[must_use]` 纯读：`installer.rs:778-813` 只 `read_meta` + 一次 6s sha 请求，无任何写盘），测试 `s7_check_only_never_writes` / `s7_status_reads_do_not_mutate_files` 钉死。`runtime_paths_for_check` 对非 `<root>/skills` 形状返回 `None`（不起线程，`s7_spawn_startup_check_skips_without_user_root`） | 合规（线程无 join/reap，见 m3） |
| 11 | **官方 tarball 取回的长度与状态码 fail-closed** | `sync.rs:114-145` 的 `http_get_bytes`：`http_status_as_error(false)` + 显式 `!(200..300)` 判失败、`timeout_global` 覆盖整体、`take(max_bytes + 1)` 后判 `buf.len() > max_bytes` 即 `Err`（超限判失败而非静默截断）。调用点 `installer.rs:669-675` 传 `OFFICIAL_MAX_BYTES`（16 MiB）与 `OFFICIAL_TARBALL_TIMEOUT_SECS`（120s） | 合规（解包面见 m1） |
| 12 | **整体覆盖率阈值未被下调** | `gate.sh:47` `COV_REGION_THRESHOLD=94`（与 v0.11.1 一致，diff 只在行尾注释处加了新块，常量行未动）；`COV_BRANCH_THRESHOLD=90` 未动；`EXPECTED_GATE_COUNT=11` 未动；`GATES_ALL` 未改；新增判据在 `run_coverage` 末尾**追加**（`gate.sh:726-745`），在 `coverage_enforce_thresholds` **之后**调用，不替代整体判据 | 合规（判据自身有 issues，见 M1 / m4） |
| 13 | **新增判据非常量真值：完整性下确有鉴别力** | `coverage_increment_enforce` 不是恒真函数：TC-G-4c 用**真实 git 仓库夹具**（`git init` + 真实 commit/branch/origin ref）驱动，`(i)` 全覆盖 ⇒ rc=0、`(ii)` 零覆盖 ⇒ rc=1 且打印 `0.00% < 下限 90%`（成对反向对照，证明非恒真）、`(iii)` 缺 segments ⇒ rc=1。底线（`tot == 0` ⇒ 放行）是**显式登记的设计分支**（纯文档/纯测试改动本就无生产区域），并有负例 `(iv)` 钉住「新增行全在 `mod tests` 之后 ⇒ 不适用」 | 合规（判据适用范围声明不实，见 M1；假绿风险，见 m4） |
| 14 | **源码可编译性 / 交叉引用一致** | 工具多项目（`oauth_extra` 新字段在 3 处字面量补齐、`Api` 新臂在 `run.rs` 6 个 `match` 补齐、`main.rs:1654` 的 `api` 名映射补齐）目视穷举一致；`SkillSource::Builtin` 移除后全仓零残留引用；`crates/core/skills/` 成为**孤儿目录**（无源码引用，已登记在 Release Note §6 已知未闭环③，属既有遗产不构成本批缺陷） | 合规 |
| 15 | **架构一致性（ADR-034 / #174 exposure / ADR-065 / ADR-066）** | #174 exposure：`Deferred` 档位的既有语义（不进 prompt、进 `tool_search` 索引、命中后 promote、`Disabled` 执行面也不可见）一个字没改，S1 只是改了**缺省判定点**（新增 `default_for`，`exposure_of` 回落到它），并有 `disabled_tool_absent_from_execution_face` 等既有测试守门。ADR-034 渐进披露：`skill` 工具仍在、`location=skill:<id>` 形态不变、层 4 段文案由 `builtin N` 改为 `official N + community N`（`skills.rs:715-730`），与 ADR-034 的「索引 + 按需读」语义一致。ADR-065 记录 `/update skills` 命令面新增、加分用户面 52 命令与 `strs` 三语描述一致。ADR-066 记录「L2 契约兼容说明」 | 合规 |

## 4. Findings

### M1（major）— 增量覆盖率判据在本批**从未被求值**，但 Release Note §3 把它写成了本批的门禁证据

**定位**：`docs/tasks/release-0.12.0.md:97-98`（覆盖率证据行）；`scripts/gate.sh:560-562`
（`git merge-base "$base_ref" HEAD` 的 base 语义）

**事实**：

1. 判据 `coverage_increment_enforce` 由提交 `cc867aa`（S5）**引入**，而 S1–S10 的绝大部分生产代码
   也在同一个 `cc867aa` 之前的提交里（`e271202` … `cc867aa`）一并入树，最终随 `bccbe93` 合并进
   `main`，再由 `2b055bd` 抬版本、由 `8fe3576` 上线发布门结果。
2. 判据的基线是 `git -C "$ROOT_DIR" merge-base "$base_ref" HEAD`，`base_ref` 缺省 `origin/main`。
   在本批的发布门运行时刻，`origin/main` 已经指向 `bccbe93`（`git show origin/main` 实测 =
   `bccbe9382fd9b235750bf1cd80ae88e32ba7c38c`；`fastlane.md:903` 也记录了推送
   `914a1dc..bccbe93`）。⇒ `merge-base(origin/main, HEAD)` = `bccbe93` = S1–S10 全部改动之后的树。
3. 于是 `git diff <base> -- crates/*/src/*.rs` 对发布门当时跑的那棵树是**空 diff** ⇒
   `tot == 0` ⇒ 走 `gate.sh:536-539` 的 `NO_ADDED_PROD_REGIONS` 分支 ⇒ 打印
   「增量判据不适用」并 `return 0`。
4. 而 Release Note §3 的措辞是「增量判据『本次无新增生产区域 ⇒ 不适用』（版本号提交为**纯版本 + 文档面改动**）」，
   把「不适用」的原因归给了 `2b055bd` 的纯版本提交，读起来像"本批只有纯文档改动所以不适用"——
   与同本 Release Note §1 自报的「源码 + 脚本 + 版本面 44 文件，+6843 / −405」直接矛盾。
   同一条还泄漏给了 `release-0.12.0.md:99` 的覆盖率证据措辞与提交信息 `8fe3576` 的
   "incremental criterion n/a (version-only commit, no added production regions)"。

**影响**（为什么是 major 而不是 nit）：

- 本批的核心门禁创新（增量覆盖率判据）**从未对 S1–S10 这 7803 行代码做过任何求值**。
  它的第一份真实判决对象会是下一批——这本身在设计上可以接受（判据与改动同批引入，
  引入本身就是一次改动），但**发布记录必须如实写**。
- 按 R3「禁止为尽快收口而跳过、弱化、伪造门禁」，把一条从未求值的判据以"不适用"的形式计入
  §3 的覆盖率证据，等于让读者相信"新增代码覆盖率已被验证 ≥90%"。这是**记录失实**，
  不是代码缺陷，但在发布门语境里属于必须更正的严重项。
- 附带风险：判据里 `base_ref` 缺省 `origin/main` 这个选择，使得**任何已合并到 main 之后才跑的门禁**
  都会看到空 diff。换言之，发布门这一侧对增量判据天然失效（正是本次踩到的形态）。
  该设计选择需要显式登记为已知边界，否则下一个 0.x.0 会以同一种方式"通过"。

**建议**（二选一，取 A 即可放行）：

- **A（推荐，文档增补，零代码改动）**：`docs/tasks/release-0.12.0.md` §3 的覆盖率证据行改写为：
  「整体区域覆盖 94.02%（下限 94%）✓；增量判据 `coverage_increment_enforce` 于本批 `cc867aa` 引入，
  因 `origin/main` 已推进到 `bccbe93`，`merge-base` 与 `HEAD` 之间无新增生产区域 ⇒ 打印
  `NO_ADDED_PROD_REGIONS` 并放行。**结论：本批的 S1–S10 生产代码未被增量判据求值；
  该判据自下一批起对新增面生效**。已知边界：`COV_INCR_BASE_REF` 缺省 `origin/main`，
  对已合并到 main 之后重跑的门禁天然不适用；轻轨切片在分支上跑时该判据有效。」
  并在 Release Note §6「已知未闭环」加一条同内容登记。
- **B（改代码，不推荐本批做）**：把 `COV_INCR_BASE_REF` 的缺省值改为上一次发布 tag
  （`git describe --tags --abbrev=0`），使发布门也有基线。这是**判据语义变更**，应走
  设计讨论 + 轻轨记账，不宜在打 tag 前临时改门禁。

### m1（minor）— 官方 tarball 解包无路径遍历/链接守卫

**定位**：`crates/runtime/src/installer.rs:551-564`（`run_tar_with`，`tar -xzf <tgz> -C <dest>`）；
`installer.rs:249-256`（`copy_dir` 的 `std::fs::copy`）

**事实**：

- 解包直接调系统 `tar -xzf`，**未**传 `--no-same-owner` / `--no-same-permissions`，也**未**解包后
  校验任何条目路径落在 `<dest>` 内；`copy_dir` 的注释自承「`std::fs::copy` 跟随符号链接——
  技能包内不应有链接，若有按文件拷」，即符号链接被跟随并拷入 `official/`。
- 缓解现状：源固定为 `codeload.github.com/<repo>/tar.gz/<sha>`（`official.rs:97-100`），authenticity
  由 **sha 值本身**锚定（`official.rs` 从 `api.github.com` 取 sha 后再按 sha 取归档）。所以实际攻击面
  只有「官方仓库被投毒」或「`SOXBOT_SKILLS_REPO` 被用户自己指向镜像」两种。
- 但 `sha` 是从**同一网络面**取回的（`installer.rs:640-646`），无签名校验；`parse_sha` 只校验
  7–40 位十六进制，不校验 40 位全长。若将来默认仓库改为可被 MITM 的镜像，这条链上没有第二道防线。
- `OFFICIAL_MAX_BYTES = 16 MiB` 是**压缩体**上限（`installer.rs:671`），解压后无总量/条目数上限
  （zip-bomb 面；`tar` 自身也没有 `--max-...` 之类的护栏）。

**影响**：低。当前默认路径（GitHub HTTPS + 官方仓库）风险可接受；一旦用户把自己镜像写错或上游被
投毒，`official/` 会被写入任意路径（若 tar 条目含 `../`）。技能正文会进 system prompt，属可被利用的面。

**建议**（不阻塞本批，转轻轨待办）：

1. 解包后遍历 `extract` 目录，对每个条目 `symlink_metadata` 断言 `path.starts_with(extract)` 且
   非 symlink（或 `copy_dir` 里用 `file_type()` 判 `is_symlink()` 时拒并计数报错）。
2. `tar` 加 `--no-same-owner`（非 root 用户也建议），并考虑加 `--totals` 后核对；或解包前用
   `tar -tzf` 先列条目校验（`..` / 绝对路径直接拒，fail-closed）。
3. `parse_sha` 对**生产**路径要求 40 位（7–40 的宽口径只留给测试/手工 pin）。

### m2（minor）— Release Note 写「内建 15 个工具」，实测 14 个

**定位**：`docs/tasks/release-0.12.0.md:63-64`（"内建 15 个工具仍全量注入"）；
`crates/core/src/tools/registry.rs:579-683`（`TOOL_TABLE` 实际 14 项）

**事实**：`TOOL_TABLE` 逐条数得 14 项（`bash`、`bash_bg`、`fetch`、`fs_edit`、`fs_list`、
`fs_patch`、`fs_read`、`fs_write`、`git`、`search_find`、`search_glob`、`search_grep`、`skill`、`web`）。
`crates/runtime/src/run.rs:7147-7149` 的测试注释也写「内建工具应全部保持 full（15 个）」，
但断言用的是 `tool_names().len()`（派生值），所以这个数字从未被真正检查，只是**注释/文案里的硬编码数字**在漂。

**影响**：读者按 Release Note 数工具会对不上账（`/view-prompt` 出来的工具段是 14 个）。
数字不参与任何判据，但"声明≠实际"是本项目（lessons）反复登记的失败类型。

**建议**：把 Release Note §1「用户可见变化」的「15 个」改为「14 个」，并把
`run.rs:7147` 注释里的「（15 个）」改为「（`TOOL_TABLE` 全量）」——**不要**在测试里写死数字
（那会造出第二个真源）；`tool_names().len()` 派生即可。

### m3（minor）— S7 启动检查线程无 join / 无取消，`run_tui` 返回时线程仍可能活着

**定位**：`crates/cli/src/tui_session.rs:3096-3100`（`std::thread::spawn`，返回值被丢弃）

**事实**：`spawn_startup_official_check` 起的线程**只**通过 mpsc 送结果，没有任何 `JoinHandle`
保存或超时回收。线程内是 `check_official_update_status`（6s `timeout_global` 覆盖真实网络），
所以最坏情况是进程退出时有一个已阻塞 ≤6s 的线程仍在跑。`std::process::exit`
路径（TUI 的 `/quit` 走正常返回 + 线程 drop）会让进程等待或直接终止线程——不会 panic，
但**不属于"有界且可观测"**。

**影响**：低。`timeout_global(6s)` + 单次请求 ⇒ 泄漏量有界（一个线程、6 秒、一次 HTTP）。
不构成资源泄漏阻塞项，但违背本项目「后台线程须有界且能被观测」的既有纪律
（对照 bg_registry / subagent 的 join 语义）。

**建议**：保存 `JoinHandle` 到一个 `Option`，`run_tui` 正常返回前 `join()` 一次（有 6s 上限，不会卡死）；
或把该线程换成已有的「后台任务」基础设施（如果它已经有取消旗标）。此外，`tui_session.rs:3097`
的 `let _ = ...` 丢弃返回值，使得「线程是否起来了」在生产侧不可观测——建议至少把 `false`
（未起线程）这个分支打一行诊断（`-v` 级别），否则「用户说没看到更新提示」无法区分
「没起线程」与「线程离线」。

### m4（minor）— TC-G-4c 的夹具存在假绿面：hunk 行号写死在 `2..3`

**定位**：`scripts/negative-tests.sh:4955-4971`（`g4c_setup` 的 `seg1=2 seg2=3` 手算行号）

**事实**：夹具把 segment 的行号**硬编码**为 2 和 3，而真实行区间由
`{"// base\n"; printf 'fn f() {\n'; printf '}\n';}` 这 3 行推出（base=1 行，新增 2 行 ⇒ hunk = `+2,2`）。
它在今天是对的，但它不是从判据本身推导的：只要 `g4c_setup` 少写一个 `\n`、
或 `git diff -U0` 的 hunk 口径改一点（例如 base 文件多一行注释），
`seg` 就会落在不重叠的区间 ⇒ 判据走 `NO_ADDED_PROD_REGIONS` ⇒ **`(ii)` 零覆盖负例转绿**，
而 `(iv)` 的"新增行全在 mod tests 后"会一起转绿。恰恰是这次 `7b9eb7c` 修的
「桩 diff 与判据脱钩会假绿」同一类问题，只是从「桩 git」变成了「手算行号」。

**影响**：低-中。它不会让真代码假绿（`(ii)` 今天确实 rc=1），但它是一个**脆弱夹具**：
将来谁改了 `g4c_setup` 的写入形状，负例就会静默失去鉴别力。本项目（`scripts/gate.sh`
注释里）已多次把这种「夹具前提与判据脱钩」列为反复踩的坑。

**建议**：在 `g4c_setup` 里改为**先算后写**：
```sh
# 由 git diff 自己给出真实 hunk，再拿它的行号喂 segment（不手算）
hunk=$(git -C "$repo" diff -U0 -- crates/x/src/a.rs | sed -n 's/^@@ .* +\([0-9]*\),\([0-9]*\) @@.*/\1 \2/p')
```
或更简单：跑一遍 `git diff` 断言「解析出的 hunk 恰为 (2,2)」，把「手算值 = 实测值」写成一条
显式断言。这样行号一漂，夹具自己先红。

### n1（nit）— `main.rs` 有整段重复注释

**定位**：`crates/cli/src/main.rs:502-504`

两行 `// 避免每次 \`--init\` 都重复一行——\`UpToDate\` 时静默）。` 与上面两行几乎逐字重复
（`main.rs:498-501` 已有同一段）。删掉后两行即可。

### n2（nit）— `skills.rs` 里两条 `#[test]` 属性叠在同一个函数上

**定位**：`crates/core/src/prompt/skills.rs:1428`（`fn s2_layer_subdirectories_scan_into_their_own_sources` — 无 `#[test]`）；
两条 `#[test]` 相邻于 `skills.rs:1400` 与 `skills.rs:1406`，`fn s5_meta_file_inside_layer_dir_is_not_an_error` 在 `skills.rs:1407`

`skills.rs:1398-1400` 是 **S2 的 doc + `#[test]`**，紧接着 `1401-1406` 是 **S5 的 doc + `#[test]`**，
然后是 S5 的函数体（`1407`）；而 S2 的函数体（`1428`）**没有** `#[test]` 属性——它只是一个裸 `fn`。
结果：

- S2 层序测试**不被测试框架收集**（它是一段死代码，编译器默认只 warn `dead_code`），
  第 3 节第 7 行的「层序已被测试钉住」其实靠的是 `s2_source_labels_include_official_and_community`
  与 `s5_meta_file_inside_layer_dir_is_not_an_error`，**不是**这条层序断言。
- 两个 `#[test]` 连写会触发 `duplicate_macro_attributes` 警告（不稳定特性）或直接编译告警。

**影响**：这是本次评审最接近「真缺陷」的 nit——它让一条**自称 S2 验收**的测试静默失效，
而这条测试恰恰是 D6=A 兼容性的唯一行为断言。`cargo test` 输出里不会出现它的名字，
`git diff` 读起来又像是「S2 与 S5 各有一条测试」。

**建议**（一行修复，severity 定为 nit 是因为层序行为另有两条测试覆盖，不是完全无保护）：
把 S5 的 `#[test]` + doc + fn 块**整体移到** S2 那个 `#[test]` 之后，让两个函数各自完整。

> 注：如果只允许改本报告文件，请把这条转轻轨待办（它是**代码**改动）。

### n3（nit）— `/update` 的官方技能拉取只用本地 `now_secs` 做 trace，无单调性检查

**定位**：`crates/cli/src/main.rs:1560-1577`（`cmd_update` 的 `UpdateTarget::Skills` 臂）

`now_secs()` 在时钟异常时回落 0（`lib.rs:59-64`，注释也说"仅供 trace 字段"），
被原样写入 `.official.json` 的 `updated_at`。`from_json` 把 `updated_at` 读成 `u64`
且不参与判定（`official.rs:159-166`），所以**无正确性风险**——但「时钟回拨 ⇒ 元数据写 0」
这种退化值进了盘上文件，将来若有人拿它排序会得到"最旧"。建议 `now_secs()` 在
`< 2020-01-01` 时**不落**该字段（或写 `null` / 省略），而不是写 0，免得后人在
"字段缺失"与"字段为 0"之间再做一次猜谜。

## 5. 未决事项

| # | 未决事项 | 归属 | 是否阻塞发布 |
| --- | --- | --- | --- |
| U1 | M1 要求的 §3 覆盖率证据行改写 + §6 已知边界登记 | 实现者 | **是**（唯一放行条件） |
| U2 | m1 解包路径校验 / m3 线程回收 / m4 夹具行号 / n2 S2 测试失活 / n3 `updated_at` 退化值 —— 转轻轨待办并记 `fastlane.md` | 实现者 | 否 |
| U3 | Release Note §6「已知未闭环」原有四项目（`soxbot/skills` 三篇正文含本仓路径、ChatGPT/Gemini 实账号 OAuth 未验、`crates/core/skills/` 孤儿目录、既有 time-based flake `attach_watch_approval_answer_roundtrip`） | 实现者（已如实登记在案） | 否（既有登记，评审方确认属实） |
| U4 | 本报告只读、无代码改动 ⇒ **未重新运行**任何门禁 / 测试 / 覆盖率（按 `workflow.md` 的只读非交互启动约定）。报告中的「检查过」均为**读代码**判定，非跑测判定 | 评审方 | 否（Release Note §3 记录的 `gate.sh all` 11/0/0 与 `release-gate.sh` rc=0 由实现者举证，评审方只核了其证据与判定逻辑，未复跑） |

### 关于 `add_watch` flake（U3 第 4 项）的复核说明

评审方读 `docs/tasks/release-0.12.0.md` §6 提到既有 time-based flake
`attach_watch_approval_answer_roundtrip`（20s deadline，`crates/cli/tests/cli_entry.rs`）。
本批 diff **未触碰**该测试（`git diff --stat` 中无 `crates/cli/tests/cli_entry.rs`），
判定为**既有遗留**，与本批无因果，按既定口径继续跟踪。

## 6. 评级与评分

| 项 | 值 |
| --- | --- |
| 评级 | **C（需修改后放行）** |
| 评分 | 78 / 100 |
| 扣分台账 | M1 记录失实（−12）；m1 解包无守卫（−4）；m3 线程无回收（−3）；m4 夹具行号手算（−2）；n2 S2 验收测试失活（−1） |
| blocker 数 | **0** |
| major 数 | **1** |
| minor 数 | **4** |
| nit 数 | **3** |

> 评分口径与 0.10.0/0.11.1 评审一致：无 blocker 时仍可因记录失实与守卫缺失扣分；
> 若 M1 的文档增补在打 tag 前落地，可上调至 B（88）并放行。

## 7. 复评（round 2）

> **本轮只核「round 1 的 finding 是否已被如实处置」，不重做首轮全量评审。**
> 复核对象：`6d4a8bb`（代码 + 文档整改）、`b5344d6`（发布门 round 2 记账与评级照抄）；
> 比对区间 `git diff 8fe3576..HEAD`（= 6 文件，+339 / −23）。
> 评审方仍为**只读**：除本文件第 7 节外未修改任何文件，未 commit / 未 push。
> 与首轮不同的一点：本轮**跑了命令做实测**（首轮 U4 声明未复跑），需实测的两项（M1 的 diff 事实、
> n2 的测试收集与运行）已用真实命令核验，命令与输出逐条列在下方证据列。

### 7.1 逐条核验表

| finding | 是否已处置 | 证据（实测，非文档自述） |
| --- | --- | --- |
| **M1**（major）增量判据未对本批求值，却被写成门禁证据 | **成立（主结论）**；但 round 1 放行条件的第二半未落地，见 R2-m1 | `git rev-parse origin/main` = `bccbe9382fd9b235750bf1cd80ae88e32ba7c38c`；`git merge-base origin/main HEAD` = **同一个 `bccbe93`** ⇒ 基线即 S1–S10 之后的树。round 1 门禁时点 `HEAD=2b055bd`：`git diff --stat bccbe93..2b055bd` 只有 `Cargo.lock` / `Cargo.toml` / `adr-066` / `release-0.12.0.md`，**`crates/*/src/*.rs` 零文件** ⇒ `git diff -U0 base -- crates/*/src/*.rs` 为空 ⇒ `gate.sh` 的 python 段 `tot==0` ⇒ 打印 `NO_ADDED_PROD_REGIONS` 并 `return 0`。**§3 新增的「诚实边界」块与本实测一致**（判据引入于 `cc867aa`、基线已含 S1–S10、本批 7803 行未被求值） |
| **n2**（round 1 定性为真缺陷：S2 验收测试从未被收集） | **成立（已修，且确已被收集）** | ① 结构：`crates/core/src/prompt/skills.rs:1399-1405` 是 S5 完整块（doc + `#[test]` + `fn s5_meta_file_inside_layer_dir_is_not_an_error`），`1426-1428` 是 S2 完整块（doc + `#[test]` + `fn s2_layer_subdirectories_scan_into_their_own_sources`），不再有裸 `fn`。② **收集实测**：`cargo test -p soxbot-core --lib -- --list` 过滤 `prompt::skills::tests::(s2｜s5)` → 3 条，其中含 `s2_layer_subdirectories_scan_into_their_own_sources: test`。③ **运行实测**：`cargo test -p soxbot-core --lib -- <两条名字>` → `running 2 tests` / `s5... ok` / `s2_layer_subdirectories... ok` / `test result: ok. 2 passed; 0 failed; 0 ignored; 1281 filtered out`。⇒ 本次二次失效的典型形态（修了但仍没被收集）**未发生** |
| **m2**（三处硬编码「15 个工具」） | **成立（无新硬编码）** | `TOOL_TABLE`（`registry.rs:579-683`）逐条 14 项，与 `${...}` 无关的 `name:` 行数 = 14（`bash`/`bash_bg`/`fetch`/`fs_edit`/`fs_list`/`fs_patch`/`fs_read`/`fs_write`/`git`/`search_find`/`search_glob`/`search_grep`/`skill`/`web`）⇒ 文档的 14 正确。三处：`release-0.12.0.md:65` = 「内建 **14** 个工具仍全量注入」；`run.rs:7145` 注释 = 「内建工具全部仍在」、断言失败文案 = 「（`TOOL_TABLE` 全量）」；`registry.rs:1296` 注释 = 「native 工具数量少」。全仓 `15 个` 现存命中仅 2 处且都无关：`tui_session.rs:1907`（`config_set_key` 的调用点数）、`release-0.12.0.md:152`（处置表里**引用** round 1 finding 原文）。代码侧未引入新的硬编码数字 |
| **n1**（`main.rs` 重复注释） | **成立** | `crates/cli/src/main.rs:498-503` 现在只有一个注释块（`git show 6d4a8bb` 明确删除重复的 2 行 `@@ -503,2 +502,0 @@`） |
| **§5 评分照抄、不得自我上调** | **成立** | `b5344d6` 的 §5 抄录「**C（需修改后放行）78 / 100**」+ 5 行扣分台账（−12/−4/−3/−2/−1），并显式写「实现者不做自我评分」「处置是否足以改变评级属评审方判定，不由实现者上调」。`release-0.12.0.md:148` 把处置表标注为「实现者陈述，不代替评审结论」。**未发现实现者自行改评级** |
| **整改是否夹带无关改动 / 门禁是否被放宽** | **无** | `git diff --stat 8fe3576..HEAD` = 6 文件：4 个 finding 命中文件 + 本评审报告 + Release Note。`git diff --stat 8fe3576..HEAD -- scripts/` **空输出** ⇒ `scripts/gate.sh` 自 round 1 记账点起逐字节未动 ⇒ `GATES_ALL`(第 34 行，11 项)、`COV_REGION_THRESHOLD=94`(47)、`COV_INCR_THRESHOLD=90`(62)、`EXPECTED_GATE_COUNT=11`(64) **全部未变**。另：本评审报告由 `6d4a8bb` 创建（283 行）后**未被再次修改**（`b5344d6` 只动 `release-0.12.0.md`） |

### 7.2 本轮新发现（round 1 未列）

| # | 严重度 | 定位 | 事实与改法 |
| --- | --- | --- | --- |
| **R2-m1** | minor | `docs/tasks/release-0.12.0.md` §3「诚实边界」块末句；§6 已知未闭环 | 块末句写「该判据**对下一批**（基线已是本批之后的 main）起生效」，**缺限定**。本批的实际形态是「代码先并 `main` 并推 `origin/main`（`bccbe93`），最后才在 `release/0.12.0` 上跑发布门」——下一批若照同一形态，发布门侧看到的仍是空 diff，会以完全相同的方式再次 `NO_ADDED_PROD_REGIONS`。且 round 1 放行条件明确要求「**并在 §6「已知未闭环」加一条同内容登记**」，实际 §6 第 ⑤ 项登记的是 4 条转轻轨的 minor/nit，**未登记该边界**。改法：块末句改为「该判据对**分支上的切片门禁**生效（`merge-base` 与 `HEAD` 之间确有新增生产区域时）；任何**已把代码并回 `main` 之后**再跑的门禁，本判据仍会打印 `NO_ADDED_PROD_REGIONS`」，并在 §6 补第 ⑥ 项同内容登记。**不阻塞打 tag**（§3 已如实写出「本批未被求值」这一核心结论，R3 的可信度缺陷已消除；此处是记录完备性与向前表述的精度） |
| **R2-n1** | nit | `docs/tasks/release-0.12.0.md` §4 处置表 m2 行 | 该行称「Release Note §1 与 `runtime/run.rs`、`tools/registry.rs` 三处硬编码数字**改为不写死数字**」，但 Release Note `:65` 实际写的是「内建 **14** 个工具」——仍是硬编码数字（这本身符合 round 1 的建议 A「把 15 改为 14」，但**与处置表的描述不符**）。改法：把该行改成「Release Note §1 的数字更正为 14（**仍为硬编码**，仅供人读）；两处代码注释改为不写死数字，断言继续由 `tool_names().len()` 派生」 |
| **R2-n2** | nit | `docs/tasks/release-0.12.0.md` §3「诚实边界」块 | 块内称 S1–S10 的新增生产代码覆盖为「**96.12–98.37%**」。实测台账（`docs/tasks/fastlane.md:901`，`15bdc0d`/S10）为「新增生产代码 **95.47%**」⇒ 正确区间是 **95.47–98.37%**。这个块的全部用途就是如实留痕，区间上界以下漏掉一个更低的值，方向上是把记录写得比实际更好看。改法：改为 95.47–98.37%（区域区间 94.00–94.02% 已核对无误） |

### 7.3 新结论

**可发布。**（0 blocker / 0 major / 1 新 minor / 2 新 nit）

判定理由（逐条对应核验结果）：

1. round 1 的唯一放行条件 M1 的**实质要件成立**：§3 已如实写明「本批 0.12.0 的增量判据没有对 S1–S10 那 7803 行求过值」以及成因（基线 `origin/main` 已含 `bccbe93`）。我用命令复现了这条事实（见 7.1），**不是只读文档**。R3 意义上的「记录失实」已消除。
2. round 1 定性为真缺陷的 **n2 确已修好且确已被收集**——这是首轮之后的典型二次失效点，本轮实测两条测试都在 `--list` 里并在真实运行中 `2 passed`。
3. m2 / n1 处置成立；代码侧未引入新的硬编码数字。
4. §5 未自我上调评级，处置表明确标注为「实现者陈述，不代替评审结论」。
5. `scripts/` 自 round 1 记账点起零改动 ⇒ 门禁强度未被放宽（4 个关键常量逐字节未变）。
6. 未发现新的 blocker / major。新发现的 3 条里只有 1 条 minor（R2-m1），且是**向前表述的限定语与 §6 登记缺失**，不改变「本批覆盖率证据已如实」这一结论。

若业主坚持逐字执行 round 1 放行条件清单（含 §6 那一句登记），则 R2-m1 需在打 tag 前补一行才算完全闭合；**评审方判定它属于记录完备性而非可信度缺陷，故不阻塞**。

### 7.4 评级（评审方判定，非实现者）

| 项 | 值 |
| --- | --- |
| round 1 原始评级 | C（需修改后放行）78 / 100 |
| 复评后评级 | **B（可放行）87 / 100** |
| blocker / major / minor / nit | 0 / 0 / 1（R2-m1）/ 2（R2-n1、R2-n2） |

分数推导（逐项可核）：

| 项 | 变动 | 累计 |
| --- | --- | --- |
| round 1 基线 | — | 78 |
| M1 实质处置（记录已如实，实测复核） | +12 | 90 |
| n2 已修且已实证被收集 | +1 | 91 |
| R2-m1「下一批起生效」缺限定 + §6 未登记 | −2 | 89 |
| R2-n1 处置表描述与事实不符 | −1 | 88 |
| R2-n2 新增覆盖区间最小值写错（95.47 → 被写成 96.12） | −1 | **87** |

> 比 round 1 预告的上限（88）低 1 分，原因是本轮新发现的 3 条文字瑕疵——它们都出现在为「如实留痕」而新增的那一段里，
> 按 R3 的口径不应按「已完美处置」记满分。

### 7.5 本轮未复核 / 不在本轮范围

| # | 说明 |
| --- | --- |
| V1 | **未复跑** `scripts/release-gate.sh` / `gate.sh all`（全量门禁 ~9.5 分钟/轮，超出只读复评的合理成本）。`b5344d6` §2 的「round 2 于 `6d4a8bb` passed=5 failed=0、575.9s、rc=0」与 §3 的「区域 94.06%」由**实现者举证**，评审方只核了其内部一致性与记账形态（与 `fastlane.md:910` 吻合），未独立复现 |
| V2 | round 1 的 4 条非阻塞项（m1 解包路径守卫 / m3 线程回收 / m4 夹具行号 / n3 `updated_at` 退化值）本轮**不重审**：它们在 `6d4a8bb` 被如实登记为「转轻轨待办」（Release Note §6 第 ⑤ 项 + `fastlane.md:910`），属既定处置，与「是否如实处置」无关 |
| V3 | 本轮**未做**首轮那种全量面扫描（安全 / secret / R1 / R2 / 架构一致性等），仅复核 6 个文件的改动及其上下文；首轮第 3 节的 15 条合规结论继续有效（`8fe3576..HEAD` 未触及这些面，`scripts/` 与 `.github/` 零改动可证） |
