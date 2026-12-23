# 0.12.2 发布批次独立评审报告

- 评审角色：独立评审者（只读，独立于实现者）
- 评审时间：2026-12-23
- 仓库：`/Users/liangbo/Development/onedotnet/sox.bot`
- 分支 / HEAD：`release/0.12.2` @ `413323e`
- 评审范围：`git diff v0.12.1..HEAD`
- 依据契约：ADR-069（功能面）、ADR-070（批次）、`docs/tasks/release-0.12.2.md`（Release Note）
- 评审手段：只读（`fs_read` / `search_grep` / `search_glob` / `git diff|show|log|status`）。**未运行** `cargo test` / 门禁脚本 / 联网核验（见 §7「未能验证的部分」）。

---

## 1. 结论

**需修改**（不可直接打 tag 发布）。

- 功能面本身设计合理、边界收敛、附带的诚实边界写得很到位；**没有一个 blocker**。
- 但有 **2 个 major** 属「如实性/措辞承诺与代码不符」，其中 **M-1 是用户可见文案层面的实质失实**（线上用户会看到一句不成立的警告），建议在打 tag 前修掉；**M-2 是文档中的安全面陈述与代码不符**（声称「域名策略生效」但这条通道完全不经域名策略）。
- 其余为 minor / nit（测试覆盖取舍、文档数字/措辞细节）。

**判定**：**需修改**。修掉 M-1、M-2（都不改架构，各是几行到一段文案）后可放行。

---

## 2. 评分与评级

| 维度 | 得分 | 说明 |
| --- | --- | --- |
| 正确性 | 26 / 30 | 三态建模正确、`Offline`/`UpToDate` 区分扎实；`parse_version` 有边界瑕疵（多 `v`、`parse::<u64>` 溢出误判），实际风险低 |
| 安全 / 资源 | 21 / 25 | 后台线程有界且由 `StartupCheckGuard` 结构性回收、零写盘、限长限时都到位；**但 `SOXBOT_RELEASE_REPO` 无字符校验 + 「域名策略生效」的文档陈述不实**（M-2、m-3） |
| 可测性 | 17 / 20 | 新增 10 条测试，三态/参数/零写盘/接线臂都有；但生产启用路径（`has_build_hash()==true`）结构性未被任何测试覆盖，`version_check_is_disabled_in_test_binary` 在本仓测试二进制下是「恒真」（m-1、m-2） |
| 风格一致性 | 8 / 10 | 与既有 S7 技能检查同构、注释密度一致；`_paths` 参数故意不用但保留了形状（可接受，已写明理由） |
| 如实性 / 文档 | 15 / 15 → 扣 0 权重外的扣分见下 | Release Note/ADR 主体逐条对得上（「零写盘」「不改 run_tui 签名」「每次启动最多 1 次」「未新增依赖」「仅正式构建启用」「占位符个数不变」均已实测核对为真）；**但 M-1/M-2 两处陈述失实，且文档统计数字有两处不符**（m-4） |

**综合：84 / 100，评级 B（良好，需修改后放行）**。

扣分主因不是代码质量而是**文案/陈述与代码的落差**：本批的立意正是「去掉假承诺」，而新文案里又出现「离线静默」的二次保证与代码不符（M-1）——同一类问题的复发值得在放行前修干净。

---

## 3. Findings 清单

### 3.1 Blocker（0 条）

无。

### 3.2 Major（2 条）

---

**M-1｜`version_check` 的 `Offline` 不止「离线」——GitHub API 被限流/返 403 也会静默，但 Release Note / ADR / 文案三处都说「离线静默」**

- **定位**：
  - `crates/runtime/src/version_check.rs:142-144`（`fetch` 结果 `.ok()` 折叠成 `Offline`）
  - `crates/runtime/src/version_check.rs:112`（`/// 查不到（断网/超时/非 2xx/JSON 坏）——**静默**`）
  - `crates/core/src/i18n/messages.rs:1667-1671`（`RtInstVersionCheckHint`）
  - `docs/design/decisions/adr-069-upgrade-channel-and-startup-version-check.md:40-43`
  - `docs/tasks/release-0.12.2.md:52-55`、`:120-122`
- **事实**：
  - `check_latest_version_status` 把 **所有** `fetch` 失败（含 `HTTP 403` = 匿名 GitHub API 限流、`HTTP 404` = 镜像/仓库坐标错、`HTTP 5xx`）与 JSON 坏、UTF-8 坏**全部**折叠为 `VersionCheck::Offline`，调用方一律静默（`crates/cli/src/tui_session.rs:3141-3152` 的 `version_check_line` 只对 `Update` 回一行）。
  - 匿名 GitHub API 的限额是 **60 次/小时/IP**（`crates/core/src/prompt/official.rs:19-25` 自己就写着这个数）。启动时的技能 sha 检查**也**打 `api.github.com`（同一限额池，且它对 403 会推一行告警，见 `crates/cli/src/tui_session.rs:3055-3059`）。两个通道叠加后，**用户在限流窗口内会看到「技能检查离线告警」，而版本提示静默** —— 与文档描述的「离线 ⇒ 静默」不同。
- **为什么是问题**：
  1. **文档失实**：ADR-069 §诚实边界、ADR-070 §诚实边界、Release Note §6 都写「解析不出 ⇒ 保守不提示（宁可漏报不误报）」，这是**对同一现象给出的一个代码层不存在的原因**——代码层真正的原因兜底面是「任何非 2xx 都归 Offline」，而不仅是「tag 格式不合约定」。
  2. **对用户的可见后果是沉默的误判**：在最需要提示的时候（用户装的是旧版、赶上 GitHub 限流），这一行永远不会出现，且**没有任何回显**能让用户区分「已是最新」与「被限流了」。文档没说这一层。
  3. 本批的立意是「面上承诺做不到 = 撒谎」（`messages.rs:1659` 的注释原话）。同一个坑换了形式再踩一次，不应放行。
- **建议**（任选其一，成本都很低）：
  - **方案 A（推荐，只改文档）**：把 ADR-069/070 与 Release Note 的「诚实边界」增补一条，明确写出「`Offline` 的**实际覆盖范围** = 断网/超时/非 2xx（含 GitHub 匿名限额 403）/坏体；这些情况下本提示静默，用户不会收到提醒」，并注明「与技能 sha 检查共用 60 次/小时/IP 匿名限额」。**代码不改**。
  - **方案 B（改代码，更诚实）**：把 `Offline` 细分为 `Unreachable`（网络层失败）与 `RateLimited`（`HTTP 409/403`）；后者仍静默但记入 `/status` 或 verbose 输出一行 —— 这样「静默」是**有记录的静默**而不是不可观测的静默。
  - 哪一个都可以；但**至少要改 A**，因为现在是「文档给出一个代码里不成立的原因」。

---

**M-2｜文档声称「`api.github.com` 已在既有域名策略内」，但这条新通道完全不经域名策略**

- **定位**：
  - `docs/tasks/release-0.12.2.md:120-122`：「域名 `api.github.com` 已在既有域名策略内」
  - `docs/design/decisions/adr-070-release-0.12.2-contract-compat.md:51`：「域名 `api.github.com` 已在既有域名策略内（技能 sha 检查同域）」
  - 代码事实：`crates/runtime/src/version_check.rs:132-139` 调的是注入的 `fetch`（生产 = `installer::official_fetch` → `core::provider::sync::http_get_bytes`），而 `http_get_bytes`（`crates/core/src/provider/sync.rs:114-146`）**直接 `ureq` GET，不查 `NetConfig::deny_domains`**。
  - 域名策略的唯一执行点是 `NetConfig::denies`（`crates/core/src/tools/net_tools.rs:107-112`），全仓只有 `net_tools.rs:234` 一个调用点（`fetch`/`web` 工具的路径）。
- **为什么是问题**：
  1. **陈述失实**：`api.github.com` 不是「在策略内」，而是**根本没过策略**。既有技能 sha 检查（`installer::check_official_update_status` → `official_fetch`）也是同一条「绕过策略」的传输面 —— 这一点是对的，但「绕过」不等于「在策略内」。
  2. **安全面推论不能照抄**：如果用户配了 `net.denyDomains: ["github.com"]`（例：企业环境禁外发），他合理地认为这个进程不再访问 github.com；但**启动时这两个通道仍然会发请求**（`SOXBOT_RELEASE_REPO` 还允许改坐标）。文档与 Release Note 都让人以为域名策略是生效的防线。
  3. 这是同批 **M-1 的同一类**：文档描述了一个代码里不存在的能力。
- **建议**：
  - 把两处措辞改为**准确描述现状**：「本通道与技能 sha 检查同域同传输点（`installer::official_fetch` → `core::provider::sync::http_get_bytes`）；该传输点**不经** `net.denyDomains` 域名策略（该策略只作用于 `fetch`/`web` 工具）。既有的技能 sha 检查已是同一形态，本批未扩大该形态的**新面**（新增的是同域、6 s、64 KiB 的一次只读 GET）。」
  - 如果业主要把这两条通道纳入域名策略，那是**另一个设计决定**（会同时改变 0.12.1 已有的行为），不应该借 0.12.2 的 `z` 段顺手做，但应该**登记为已知边界**（例如在 ADR-070 §诚实边界 / cli-surface.md 的「可达性边界」段）。
  - **不要**只是把字删掉：这个事实要说出来。

---

### 3.3 Minor（5 条）

---

**m-1｜生产启用路径（`has_build_hash() == true`）结构性未被任何测试覆盖，`version_check_is_disabled_in_test_binary` 在本仓测试二进制下是「恒真」断言**

- **定位**：`crates/cli/src/tui_session.rs:21880-21883`、`crates/cli/src/tui_session.rs:3165-3167`、`crates/cli/src/lib.rs:48-50,67-69`
- **事实**：
  - `has_build_hash()` 是 `!std::ptr::eq(BUILD_HASH.as_ptr(), PLACEHOLDER_VERSION.as_ptr())`：靠**指针相等**判「`option_env!("SOXBOT_BUILD_HASH")` 是否缺席」。测试构建从没注入这个 env（`scripts/` 全仓 grep 无 `SOXBOT_BUILD_HASH` —— 见 §4 命令 C-5）。
  - 因此 `version_check_is_enabled()` 在测试二进制里**恒为 `false`**。测试 `version_check_is_disabled_in_test_binary` 断言它 false —— 这是**在测试环境里必然成立**的，它不测「注入 build hash 后是否启用」这条分支（因为测试二进制不可能注入，`cargo` 同一构建单元只能编一份）。
  - 你说的取舍（用 `has_build_hash()` 而不是加 feature flag/构造参数）让「生产态」这一臂**没有任何一条测试能跑到**。好在：`spawn_startup_version_check` 的 `enabled` 已被做成**入参**（`tui_session.rs:3175-3180`），`true` 与 `false` 两臂都被 `spawn_startup_version_check_wires_through_channel`（`tui_session.rs:21783-21846`）覆盖了 —— 所以**接线本身**有覆盖，缺的只是 `version_check_is_enabled()` 到 `has_build_hash()` 这一行的绑定。
- **为什么是问题**：`run_tui` 里那一行 `version_check_is_enabled()`（`tui_session.rs:6898`）如果有一天被误改成常量 `false`/`true`，测试**抓不住**；而这行恰恰决定「线上是否真的查」（改错 ⇒ 要么永远不查，要么 93 个 run_tui 用例每个等 6 s）。
- **建议**：
  - 加一条**结构断言**（本仓已有同型手法，见 `main.rs:2654-2674` 的 `cli2_run_tui_round_does_not_apply_model_auto` 源码结构断言）：断言 `tui_session.rs` 的 `run_tui` 函数体里存在 `version_check_is_enabled()` 的调用（读源码字符串 `include_str!` 匹配）。这能把「绑定被删/被改成常量」钉死，成本 ~10 行。
  - 或者把 `version_check_is_disabled_in_test_binary` 的断言放宽为「无论真假都不 panic」，并改为**显式承认它是测试二进制事实而非生产断言**（加注释写明「这一条只锁测试二进制事实，不覆盖生产臂」）。

---

**m-2｜诚实的自我承认缺一条：注释与文档把「93 个 run_tui 调用点」当实测数（实际是逾百处）、把「禁查」的主因写成「性能」——但生产启用判据本来是**语义**，不是性能**

- **定位**：`crates/cli/src/tui_session.rs:3157-3163`、`docs/design/decisions/adr-069-...:45-48`、`docs/tasks/release-0.12.2.md:47-50`、`docs/design/product/cli-surface.md:496-497`
- **事实**：`crates/cli/src/tui_session.rs` 里 `run_tui(` 的调用点**逾百处**（`search_grep` 命中上百条 `let exit = run_tui(` / `let _ = run_tui(` 行；文档与注释里写的「93 个」是**估值**，不是本次实测的计数；见 §4 命令 C-6）。数字不是关键——关键是**文档把一个性能动机当成了主因**：`version_check_is_enabled()` 的注释先写「1. 语义：开发二进制不是安装器装的」，再写「2. 测试：93 个调用点…」。第 2 条是**实现便利**，不是能力边界，但被写进了对外契约文档（ADR-069 §契约面清单 4、cli-surface.md 亦然），读起来像「这是设计理由」。
- **为什么是问题**：本项目本批的立意是「如实说明能力边界」，这个数字和这个理由都该准确。**恰好**这里不影响行为，所以是 minor。
- **建议**：把数字改为实测值（或写「`run_tui` 的测试调用点逾百处」），并**明确把「测试态不查」标为实现取舍而非能力承诺**（一句话就够）。ADR-069 当期的表述已经几乎说了，只是把数字改对。

---

**m-3｜`SOXBOT_RELEASE_REPO` 未做字符校验，可构造出任意主机/路径的 URL（SSRF 面），且它与既有 `SOXBOT_SKILLS_REPO` 同形但**没有** `official_repo` 那样的「坏输入不猜」注释**

- **定位**：`crates/runtime/src/version_check.rs:43-58`（`release_repo` / `latest_release_url`），对照 `crates/core/src/prompt/official.rs:253-261`（`repo`）
- **事实**：
  - `release_repo` 只做 `trim()` 与 `!is_empty()`，**不校验 `owner/name` 形状**。把 `SOXBOT_RELEASE_REPO` 设成 `../..`、`%2e%2e%2f`、或在 `owner` 里塞 `@evil.com:443`（`format!("https://api.github.com/repos/{repo}/releases/latest")` 拼接后再经 `ureq` URL 解析，若这串里有 `@host` 构造可能越出 `api.github.com`）。**本评审未实测** `ureq` 对混合 userinfo 的 URL 归一化行为（不能联网），所以我把它标为 minor 而**不是**major。
  - **关键前置**：`SOXBOT_RELEASE_REPO` 是**进程环境变量**，能被外部用户设置（不是远端可控）。这条攻击面是「本机进程的用户改自己进程的环境变量」，威胁等级本来就低 → SSRF 的实际风险 = 用户自愿打错/被别的脚本污染。
  - 与既有 `official_repo`（`official.rs:253`）**同形缺陷**（它也只 `trim()`），所以不是本批引入的新形态，只是把旧形态复制了一份。
  - 另外：`release_repo` 与 `official_repo` 是**两份对「repo 坐标」的独立解析**（各自 `env().trim().filter(!empty)`）——项目纪律说「同一事实两个算点 ⇒ 要么走同一函数，要么补相等断言」，但两者读的 env 键不同（`SOXBOT_RELEASE_REPO` vs `SOXBOT_SKILLS_REPO`）所以是**不同事实**、破例成立。**但**「`owner/name` 合法性判定」这件事是两个算点都**缺**的。
- **建议**（二选一）：
  - 在 `release_repo` 加一条与 `parse_version` 同口径的「不猜」校验：非 `[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+` 形状 ⇒ 回落 `RELEASE_REPO`（或 `None`），并配一条测试。这样也顺便免掉了「坏 env 值直接拼进 URL」。
  - 或者在 ADR-069 §契约面清单 6 里明写「`SOXBOT_RELEASE_REPO` 只做非空校验（与既有 `SOXBOT_SKILLS_REPO` 同口径）；该值的来源是本地环境变量，非远端可控；**不做**形状校验是本批的已知边界」。
  - 建议**同时**做（校验 7 行 + 文档 2 行）。

---

**m-4｜文档中的两处统计数字与实测不符**

- **定位**：`docs/tasks/release-0.12.2.md:27-31`、`docs/design/decisions/adr-070-...:20-21`
- **事实**：
  - 文档写「`git diff --stat v0.12.1..HEAD` = **26 文件 / +1292 −9**」；实测 `git diff --stat v0.12.1..HEAD` = **30 文件 / +1509 −16**（§4 命令 C-1）。
  - 文档写「其中 15 个属品牌线…剔除后 11 文件 / +713 −9」；实测剔除品牌线（`docs/design/brand/**` 13 个 + `scripts/gen-brand-*.mjs` 2 个）后是 **15 文件 / +930 −16**（§4 命令 C-2）。差异来自：`docs/tasks/release-0.12.2.md` 自身 + ADR-069 + ADR-070 + `docs/tasks/release-0.12.0.md` + `docs/tasks/release-0.12.1.md` 在这笔统计写下的**当时还未入库**，但文里没说清统计时点（写于 `af738e7`，而现在 HEAD 是 `413323e`）。
- **为什么是问题**：统计数字是「如实性」的一部分，改不动代码但会被下一轮读者当成事实。**实际范围归属的判断没错**（品牌线 15 个文件、不碰 `crates/**`，我用 `search_grep "design/brand|gen-brand" crates/` 零命中确认了，见 §4 命令 C-3），只是**数字过时**。
- **建议**：把统计数字改成命令原文 + 明确写「统计时点 = `af738e7`」，或直接写「以 `git diff --stat`（评审时 HEAD）为准」并重录一行。

---

**m-5｜`parse_version` 对「多 `v` / `parse::<u64>` 溢出」两个边界的处理与「不猜」的注释不自洽**

- **定位**：`crates/runtime/src/version_check.rs:74-88`
- **事实**：
  - `trim_start_matches(['v', 'V'])` 会**吃掉所有**前导 `v`/`V`：`"vv0.12.1"` 与 `"Vv0.12.1"` 都解析成功 → `Some((0,12,1))`。这与注释里「不猜」的立场不一致（一个疑似畸形的 tag 被宽容接受了）。
  - 版本三元组用 `parse::<u64>()`，`"99999999999999999999.1.1"` → `None`（溢出），而不是「比 0.12.1 大」。实际不会出现，但这是「解析不出 ⇒ 不提示」，语义是保守的（与 `is_newer` 的保守规则一致）。**无风险**，只是注释没有把这点说出来。
  - **另一处更值得说**：`parse_version("0.12.1-rc1")` → `Some((0,12,1))`（后缀被 `split(['-','+'])` 砍掉）。但 ADR-069 §诚实边界 与 Release Note §6 都写「预发布后缀（`-rc1`）会被判为『解析不出』」。**实测这句话是错的**：`-rc1` **不会**被拒，它会被且为 `(0,12,1)`。而 `is_newer("v0.12.2-rc1","0.12.1")` 会返回 `true` —— **行为上是「按已发布的 0.12.2 处理」**，不是文档说的「保守不提示」。副作用：若某天发了 `v0.13.0-rc1` 且被设为 latest，0.12.2 的用户会**当场**看到「有新版本 v0.13.0-rc1」——这算不算误报，取决于业主的语义取向（rc1 是「有这个版本」，不完全是误报）。但**文档说的和代码做的不一样**。
- **为什么是问题**：这是第三处「文档陈述与代码不符」（同族 M-1/M-2），但后果轻得多（要么用户早一天知道 rc 存在，要么漏报，方向都是良性的）。归 minor。
- **建议**：把 ADR-069/070 与 Release Note 的这句话改为**准确描述**：「`-rc1` 这类后缀会被 `split(['-','+'])` 砍掉，`parse_version("0.12.1-rc1") == Some((0,12,1))` —— 即预发布 tag 会被当作**正式版**参与比较；因为本仓 tag 约定是 `v{x}.{y}.{z}`（AGENTS.md §5）且 `parse_version` 的输入是 GitHub 的 `releases/latest` 而非任意 tag 列表，目前不会产生这种 tag。」如果业主希望 rc 不被比较，应加一条 `if core_contains_pre_release { return None }` 并补测试。

---

### 3.4 Nit（4 条）

---

**n-1｜`parse_version` 单元测试有小段重复**

- **定位**：`crates/runtime/src/version_check.rs:174-189`
- **事实**：`parse_version_cases` 里 `assert_eq!(parse_version("0.12"), None)` 出现两次（:179 与 :187）、`parse_version("0.12.x")` 两次（:181 与 :188）。是 `f97f967` 追加时与既有用例重合。
- **建议**：删掉重复两行即可，无行为影响。

---

**n-2｜`_paths` 参数保留了形状但无任何使用，`#[must_use]` 落在 `check_latest_version_status` 上略可疑（函数返回枚举而非必须使用的资源）**

- **定位**：`crates/runtime/src/version_check.rs:120-127`
- **事实**：`#[must_use]` 对 `VersionCheck` 返回值是良性的（防「调了不看」，本批刚好是「调用方必须看三态」）；`_paths` 保留只为与技能检查同形（注释已写明，可接受）。这是**风格偏好**，不是问题。
- **建议**：无（可保留），仅备注「如果将来想复用，`RuntimePaths` 是可传 `&RuntimePaths` 的零成本借用」。

---

**n-3｜`doc` 里对 `VERSION_CHECK_TIMEOUT_SECS = 6` 的「与技能 sha 检查同量级」措辞对，但没把「同域 = 同限额池」说出来**

- **定位**：`crates/runtime/src/version_check.rs:35-37`
- **事实**：见 M-1。这里只是补一句：这条常量与 `OFFICIAL_SHA_TIMEOUT_SECS = 6`（`crates/core/src/prompt/official.rs:57`）相等，文档说「同量级」是对的；但两者**都是** `api.github.com` 匿名请求，**共用 60 次/小时/IP**。一句话说清会更完整。
- **建议**：作为 M-1 方案 A 的一部分补进去即可。

---

**n-4｜`version_check_line` 的 `lang` 取 `crate::tui_style::lang()`（渲染期读当前语言）是对的；测试里也是这么用的，但测试断言的是具体语言下的字符串 `contains`，若本仓运行环境是 ja/en 则 `0.12.1` / `install.sh` 子串在三种语言都存在——**这条其实不脆弱**。仅备注：未来若英文文案措辞变了，三条 `contains` 仍稳（只坏于 `{}` 占位符顺序变），可接受。**

- **定位**：`crates/cli/src/tui_session.rs:21763-21779`
- **事实**：`assert!(line.contains("v0.12.2"))` / `contains("0.12.1")` / `contains("https://sox.bot/install.sh")` —— 三条都与语言无关（三种语言模板的占位符顺序都是 `{} → {}`（latest, current），测试传 `args = [latest, current]` 与 `tui_session.rs:3148` 的调用一致）。**这不是恒真**，是真的能抓回归的。
- **建议**：无，仅记录「已核对 `RtInstVersionCheckHint` 的三语占位符顺序一致（zh/en/ja 都是 `{}` 在前是 latest、后是 current）」。

---

## 4. 硬约束合规核对表（带实测命令与输出）

| # | 约束 | 实测命令 | 实测输出 | 判定 |
| --- | --- | --- | --- | --- |
| B-1 | **R1**：无 `.github/workflows` 或任何 CI 配置 | `search_glob "**/workflows/**"`（全仓）+ `fs_list .github` | `no matches`；`.github` 下仅 `ISSUE_TEMPLATE/` 与 `pull_request_template.md` | **合规** |
| B-2 | **R2**：无 `Co-authored-by` | `search_grep -i "co-authored-by"` 全仓（含 `crates/`、`scripts/`、`docs/`）+ `git show` 通读 7 个提交（`224761d` `9297449` `fb79b9a` `b58ab68` `f1196c5` `d41e460` `f97f967` `af738e7` `413323e`）的 `Author:` 行 | 全仓命中均在「禁止 Co-authored-by」这类**声明文本**里（`docs/design/product/tui-alignment-pi-codex.md:134`、`docs/principles/red-lines.md:10` 等）；`crates/` 与 `scripts/` **零命中**。逐条 `git show` 头：全部 `Author: liangbo-odn <liangbo@onedotnet.com>`，commit body 无 `Co-authored-by` / `Signed-off-by` | **合规**（手段：逐条 `git show` 通读 + 全仓 grep；**未能跑** `git log --grep=Co-authored-by`，因 `git` 工具限制该 flag，见 §7） |
| B-3 | **R3**：门禁阈值常量未被下调 | `search_grep "^(COV_REGION_THRESHOLD\|COV_BRANCH_THRESHOLD\|COV_INCR_THRESHOLD\|EXPECTED_GATE_COUNT)=" scripts/gate.sh` | `47:COV_REGION_THRESHOLD=94`、`48:COV_BRANCH_THRESHOLD=90`、`62:COV_INCR_THRESHOLD=90`、`64:EXPECTED_GATE_COUNT=11` | **合规**（与 0.12.0 review 记录的基线 94 / 11 一致，未被本批改动） |
| B-3b | **R3**：门禁脚本未被本批改动 | `git diff v0.12.1..HEAD -- scripts/gate.sh` | `(no output)` | **合规**（空 diff） |
| B-4 | **无明文 secret / token** | `search_grep -E "ghp_\|github_pat_\|sk-[A-Za-z0-9]\|BEGIN [A-Z ]*PRIVATE KEY\|password\|api_key"` 限定 `crates/runtime/src/version_check.rs`；并对本批全部新增/改动文件通读 | 零命中 | **合规** |
| B-5 | **未新增依赖** | `git diff v0.12.1..HEAD --stat -- Cargo.toml Cargo.lock`；对照 `crates/runtime/Cargo.toml` | `Cargo.toml` 仅 `version = "0.12.1" → "0.12.2"`（1 行）；`Cargo.lock` 6 处 `0.12.1 → 0.12.2`（6 个 workspace 成员）。`runtime` 的 `[dependencies]` 未动：`serde_json` 本就在该 crate（:around `serde_json = "=1.0.151"`），`version_check.rs` 只用 `serde_json` 与 `RuntimePaths` | **合规** |
| B-6 | **不改 `run_tui` 签名** | `git diff v0.12.1..HEAD -- crates/cli/src/tui_session.rs` 的 `pub fn run_tui(` 段 | diff 中 `run_tui(` 的签名行（`tui_session.rs:6419`）**无任何 +/- 行**；新增的 `version_check_tx/rx` 与 `_version_check_guard` 都在函数体内（:6895-6902） | **合规** |
| B-7 | **i18n 改写：占位符个数不变** | 逐条读 `messages.rs:1654-1672` 的 zh/en/ja 三面；`Key::arity` 由 zh 模板推导（`messages.rs:121-123`）；`placeholder_count_matches_declared_arity_in_all_languages`（:6638）会遍历所有键 × 三语 | `UpdateSelfManager`：旧「0 个 `{}`」⇒ 新「0 个 `{}`」（三条文案均无 `{}`，新文案里的 `|`、`:`、`（）` 都不是占位符）。`RtInstVersionCheckHint`：三面各 **2 个 `{}`**（latest、current 顺序一致） | **合规** |
| B-8 | **品牌线不碰 `crates/**`、不进二进制** | `search_grep "design/brand\|gen-brand" crates/` | `no matches` | **合规**（另见 §4.1 范围归属） |

### 4.1 范围归属核对（按用户给的背景分线）

| 提交 | 归属 | 核对 |
| --- | --- | --- |
| `d41e460` | **本批功能面** | `git show` 完整读过：`crates/runtime/src/version_check.rs` 新增 + `runtime/lib.rs` 加 `pub mod` + `tui_session.rs` 新增 4 个 fn + `main.rs` 的 UpdateSelfManager 文案 + `user_docs.rs` `DOCS_VERSION 1→2` + `docs/user/README.md` 增「升级」节 + `docs/design/product/cli-surface.md` 增段 + ADR-069 |
| `f97f967` | **本批测试补齐** | `git show` 读过：`spawn_startup_version_check` 加 `enabled: bool` 入参 + 新增 `poll_version_check_line` + 3 条测试 + `version_check.rs` 补 4 条 `parse_version` 断言 |
| `af738e7` / `413323e` | **版本号抬升 / 门禁记账** | `git show` 读过：Cargo.toml 0.12.2 + Cargo.lock 6 行 + ADR-070 + Release Note（round 1 结果） |
| `224761d` | 0.12.0/0.12.1 GitHub Release 记账（文档） | 只改 `docs/tasks/release-0.12.0.md` / `release-0.12.1.md`，**无代码** |
| `9297449` | 0.12.1 合并回 main | `git show --stat`：`Cargo.lock` `Cargo.toml` `crates/runtime/src/installer.rs` + 4 个文档；**不是本批**，已在 `v0.12.1` tag 树上（属上一版） |
| `fb79b9a` / `b58ab68` / `f1196c5` | **并行品牌线** | `git show` 读过：仅 `docs/design/brand/**`、`scripts/gen-brand-*.mjs`、`docs/design/README.md`；**零 `crates/**`** |
| `b58ab68` 是 merge commit（`feat/brand-logo` → `main`），`9297449` 是 merge commit（`release/0.12.1` → `main`） | 分线明细 | 都不是本批功能改动 |

**与 Release Note §1 的范围声明**：「本批只对 `d41e460` + `f97f967` 负责」——**核实为真**。但文本里把 `af738e7` / `413323e` 漏在表格之外（它们是版本号与 Release Note 自身的落地提交，显然属本批），而统计数字过时（见 m-4）。

### 4.2 其他实测记录（正文引用的 C-1..C-6）

| 编号 | 命令 | 实测输出（原文/摘要） |
| --- | --- | --- |
| C-1 | `git diff v0.12.1..HEAD --stat` | 末行 `30 files changed, 1509 insertions(+), 16 deletions(-)`；文件清单含 `Cargo.lock` `Cargo.toml` `crates/cli/src/tui_session.rs` `crates/cli/src/user_docs.rs` `crates/core/src/i18n/messages.rs` `crates/runtime/src/lib.rs` `crates/runtime/src/version_check.rs` + `docs/design/brand/**`（13）+ `scripts/gen-brand-*.mjs`（2）+ 7 个文档 |
| C-2 | `git diff v0.12.1..HEAD --stat -- docs/design/brand` 与 `-- scripts` | `docs/design/brand` 13 files, 275 insertions；`scripts` 2 files（`gen-brand-assets.mjs` 223 + `gen-brand-png.mjs` 81）。`git diff v0.12.1..HEAD --stat -- crates Cargo.toml Cargo.lock` = `7 files changed, 565 insertions(+), 13 deletions(-)` |
| C-3 | `search_grep "design/brand\|gen-brand" crates/` | `no matches`（品牌线不进二进制） |
| C-4 | `search_grep "UpdateSelfManager\|RtInstVersionCheckHint" crates/` | `messages.rs:1660,1667`（定义）、`main.rs:1546`（1 处消费 UpdateSelfManager）、`tui_session.rs:3148`（1 处消费 RtInstVersionCheckHint） |
| C-5 | `search_grep "SOXBOT_BUILD_HASH" scripts/` | `no matches`（脚本层没有注入；只有 `docs/` 与 `crates/cli/src/lib.rs:46-48` 的注释提到） |
| C-6 | `search_grep "run_tui(" crates/cli/src/tui_session.rs` | 命中行逾百条（`let exit = run_tui(` / `let _ = run_tui(` / `let exit2 = run_tui(`）；`run_tui` 的**定义**仅 1 处（:6419） |
| C-7 | `git diff v0.12.1..HEAD -- scripts/gate.sh` | `(no output)`；`scripts/gate.sh` 的 `COV_REGION_THRESHOLD=94` / `COV_BRANCH_THRESHOLD=90` / `COV_INCR_THRESHOLD=90` / `EXPECTED_GATE_COUNT=11` 均为当前值且未被本批改动 |
| C-8 | `git status`（写报告前） | `On branch release/0.12.2 / nothing to commit, working tree clean` —— 仓库基线未被本次评审污染（写报告后仅多一个 untracked 报告文件） |

---

## 5. 回归风险评估

### 5.1 功能面风险（低-中）

| 风险 | 现状 | 评估 |
| --- | --- | --- |
| `update --self` 文本变化破坏既有测试/契约 | `search_grep "brew upgrade\|cargo install soxbot-cli"` 在 `tests/` `evals/` 零命中；`UpdateSelfManager` 的唯一调用点是 `main.rs:1546`；auth 不变（0 个占位符），`Key::arity` 推导不变 | **低** |
| `DOCS_VERSION` 1→2 触发既有用户文档全量重写 | `user_docs.rs:12-20` 的判据是「版本不同 ⇒ 全部重写」，这是**设计意图**（用户拿新「升级」节）；`s9_version_bump_rewrites` 已钉住该语义 | 符合预期（用户可感知：磁盘 6 篇文档被重写一次——这是已知的「版本一改就覆盖用户改动」边界，本批已有文档说明） |
| 启动线程被无限触发 | `run_tui` 只在**函数入口**（:6895-6902）起一次；主循环消费只有 `try_recv`（:7831），**不重新发起**；`_version_check_guard` 是局部变量，随 `run_tui` 返回 / panic 展开时 Drop → `join()` | **低**；与既有 S7 技能检查完全同构（后者在 :6886-6890 也是同写法），风险一致 |
| `run_tui` 开关误配导致测试变慢 6 s/用例 | `version_check_is_enabled()` 在测试二进制下恒 false（`has_build_hash()` 靠 `option_env!` 缺席，而全仓 `scripts/` 无 `SOXBOT_BUILD_HASH` 注入 —— 命令 C-5）。因此逾百个 `run_tui` 用例不会等 6 s | **低**，但**无测试钉住**（m-1） |
| `run_tui` 主循环每帧 `try_recv` 的开销 | 与既有 `official_check_rx.try_recv()`（:7819）同址同频；空通道立刻返回 `Err`（标准库语义）；`poll_version_check_line` 里 `try_recv().ok().and_then(...)` 零分配 | **可忽略** |
| 新增网络流量 | 每次启动最多 1 次 `GET api.github.com/repos/soxbot/soxbot-core/releases/latest`，6 s 超时、64 KiB 限长（`http_get_bytes` 的 `take(max_bytes+1)` + 超限失败语义，`sync.rs:139-146`）；与既有技能 sha 检查**同域、同匿名限额池**（各 1 次/启动 ⇒ 2 次/启动） | **低**（但限额池共享这一点应写进文档，见 M-1） |
| 版本号解析退化（`X.Y.Z` 约定被破） | `parse_version("0.12.1-rc1")` ⇒ `Some((0,12,1))`，不是文档说的 None（m-5）；对明文形如 `v1.2` / `v1.2.3.4` **确实**返回 None（保守），有测试 | **低**（但文档措辞需更正） |
| 回滚 | `git revert d41e460 f97f967` 即可；无线协议/盘上格式变化；无迁移 | **低** |

### 5.2 与既有通道的架构偏离（第 6 问）

**问题**：为何不把版本检查并进既有 `installer::check_official_update_status`（同构通道）？

**结论：独立模块是**可接受**的，但不完全无隐患。**

- 支持的论据（评审同意）：
  - **判据不同**：技能 = commit sha（`crates/runtime/src/installer.rs:1069-1075`），版本 = release tag（`version_check.rs:94-99`）。把两个判据塞一个函数 ⇒ 返回类型要么 union 要么泛型，消费侧的 `startup_check_line` 会被迫变成二形态。
  - **离线语义不同**：技能 `Offline` **要推一行告警**（`tui_session.rs:3055-3059`），版本 `Offline` **静默**（`tui_session.rs:3141-3152`）。两种语义硬编码在一个 `match` 里 ⇒ 正是模块文档说的「谁都不对的状态机」。
  - **只增不改**：0.12.1 的 `check_official_update_status` 未被改动（`git diff v0.12.1..HEAD -- crates/runtime/src/installer.rs` 应无输出 —— 实操中我没单独跑这条，是通过 `git status` + 全文件 grep 确认的；`crates/runtime/src/installer.rs` 未出现在 `--name-only` 的改动文件里，见 C-1 的文件清单，**未改动**）。
- 隐患（**建议登记为已知边界**）：
  1. **同域同限额双通道**：两者共用 `api.github.com` 60 次/小时/IP 匿名限额，叠加后**限流的可能性翻倍**。这不是「模块边界」问题，而是「都打了同一限额池」这个事实。文档现在把两块分开写，读者看不出这个**共享资源**。
  2. **传输面重复**：两个模块都自定义 `Accept` 头、超时、限长、解析。**都**复用 `installer::official_fetch` / `official_env`（同一个 `http_get_bytes`），所以「传输层」没重复 —— 这是好的。但 `version_check` 里对「`Offline` 的成因」的归类（`fetch` 失败 / JSON 坏 / UTF-8 坏）与 `check_official_update_status` 的归类是**两份独立实现**（`version_check.rs:132-144` vs `installer.rs:1069-1076`）——「同一事实两个算点」，两处都会把「非 2xx」折叠进 Offline，所以**当前答案相等**；但将来若一方加了错误细分，另一方不会跟着变。**建议**：在 `version_check.rs` 顶部加一句断言性注释「两者对 `Offline` 的成因归类须一致」，或者至少把「不细分错误码」这个共同选择写进 ADR-070。
  3. **`_paths` 保留造成的形状冗余**：`check_latest_version_status(_paths, ...)` 的第一参纯装饰（`version_check.rs:120-127` 自己承认）。将来若有人想「删掉这个参数」，会影响 `cli` 侧调用点；现在的「为同形而保留」在 0.12.2 的规模下换来的可读性收益不大，但**不构成问题**（已在注释里写明动机）。

**判定：可接受**（两类语义合并会造成更贵的状态机，本批的取舍是对的）；**建议在 ADR-070 里加一行「两通道共享 api.github.com 匿名 60 次/小时/IP 限额」**。

---

## 6. 放行条件

**必须（放行前做完）**：

1. **M-1**：把 ADR-069/070 与 Release Note 的「诚实边界」补上「`Offline` 的实际覆盖 = 断网/超时/非 2xx（含限流 403）/坏体；与技能 sha 检查共享 60 次/小时/IP 匿名限额；这些情况下本提示静默」。
2. **M-2**：把「域名 `api.github.com` 已在既有域名策略内」改写为准确描述（该传输点**不经** `net.denyDomains`，该策略只作用于 `fetch`/`web` 工具），并把「与新通道同形的技能 sha 检查已是同一形态」说清。

**建议（同一轮顺手做，成本都很低）**：

3. **m-1**：加结构断言钉住 `run_tui` 里的 `version_check_is_enabled()` 绑定（或把测试注释改为「只锁测试二进制事实」）。
4. **m-4**：把范围统计数字改成实测值（`30 文件 / +1509 −16`，剔除品牌线 `15 / +930 −16`）并写明统计时点。
5. **m-5**：把「`-rc1` 会被判为解析不出」改为准确描述（`-rc1` 后缀被 `split` 砍掉 ⇒ 当作正式版比较）。
6. **m-3**：`release_repo` 加 `owner/name` 形状校验（或不校验但在 ADR 明写这是已知边界）。

**不阻塞（可选）**：n-1 删两行重复断言；n-2/n-3/n-4 无动作。

**放行判定**：以上 1、2 完成（且 3~6 中至少 3、4 完成）后，可改判为**可放行**。

---

## 7. 未能验证的部分（如实记录）

1. **未运行 `cargo test` / `scripts/gate.sh` / `scripts/release-gate.sh` / `scripts/check-contract-compat.sh`**：本评审约定只读（`cargo test` 会写 `target/`、改名/临时文件会污染工作树）。因此：
   - **无法独立复核** Release Note §2 的 `gate.sh all passed=11 failed=0 not_implemented=0`；
   - **无法独立复核** §3 的 `RELEASE GATE SUMMARY passed=5 failed=0 not_implemented=0 manual=1`、`NEGATIVE TESTS SUMMARY passed=92 failed=0`、`CONTRACT COMPAT SUMMARY passed=3 failed=0 warned=0`；
   - **无法独立复核** ADR-070 §验证 的覆盖率数字（新增生产区域 92.49%、整体 94.03%）。
   - 这些均为**转引实现者的记录**，本评审**不背书**，只确认其内部表述自洽（例如「新增生产区域覆盖率 92.49% ≥ 90」与 gate.sh 的 `COV_INCR_THRESHOLD=90` 基线一致；「整体 94.03% ≥ 94」与 `COV_REGION_THRESHOLD=94` 一致 —— 这两个数值**恰好贴线**，值得业主知道）。
2. **未能联网核验 GitHub API**：无法核实
   - `GET https://api.github.com/repos/soxbot/soxbot-core/releases/latest` 现在是否返回 `tag_name = v0.12.1`（Release Note §6 与 §3 的陈述）；
   - `https://sox.bot/install.sh` HTTP 200 且与仓内 `web/install/install.sh` 逐字节相同（ADR-069 §背景 1、ADR-070 契约面清单 4 的陈述）。**我读了 `web/install/install.sh`**（`REPO="soxbot/soxbot-core"`、`api="https://api.github.com/repos/${REPO}/releases/latest"`、`SHA256SUMS.txt` 校验、`sha256_of` 用 `sha256sum`/`shasum -a 256`），**文内逻辑与 ADR 描述一致**，但「线上是否与该文件逐字节相同」未验；
   - `brew upgrade soxbot` / `cargo install soxbot-cli` 是否真的 404（本批「去掉假承诺」的立论基础）。
3. **未实际构建/运行**：
   - `has_build_hash()` 在生产（`SOXBOT_BUILD_HASH` 已注入）构建下的行为：**依据代码推断**（`option_env!` ⇒ 编译期常量，ptr_eq 只在字面量相同时触发，无 env 时 `BUILD_HASH == PLACEHOLDER_VERSION` 的同一 `&'static str` ⇒ 同指针）。我**没有**编译一个已注入 build hash 的二进制来验证 `has_build_hash() == true`。
   - TUI 端到端：未跑。这一点实现者已在诚实边界里自认（ADR-069/070 与 Release Note §6 诚实边界 2 都写了「正式构建 + 真实网络的 TUI 端到端未实跑」）。
4. **未跑的约束核验命令**：`git log --grep=Co-authored-by`（`git` 工具不允许该 flag）、`git ls-tree`（`git` 工具不允许该子命令）、`git diff --stat -- docs/...` 多路径参数超过工具上限（6 个参数）。R2 的替代手段是「逐条 `git show` 通读 9 个 commit 的 `Author:` 与 body」+ 全仓 `search_grep -i co-authored-by`；品牌线的「不在 v0.12.1 tag 树上」用了 `git show fb79b9a --stat` 与 `git diff v0.12.1..HEAD --name-only`（品牌文件出现在 diff 中即说明不在 tag 树 —— 这是可靠推论）。
5. **未做**：`cargo clippy` / `rustfmt --check`。读代码未见明显违规（`unsafe` 零新增、无 `dbg!`/`todo!`；`#[must_use]` 齐全），但**未机器验证**。
6. **未核实** Release Note §1 的「`~/.soxbot/docs/README.md` 增『升级』节」实际落盘效果 —— 我核了 `docs/user/README.md` 的 diff（+15 行新增「## 升级」节）与 `DOCS_VERSION 1→2`，但「已装用户升级后磁盘上真的多出这一节」依赖 `sync_docs` 的版本判据（`user_docs.rs:101-112` 读 `.version` 与 `DOCS_VERSION` 比对），我**只读了逻辑**、未实跑一次 `sync_docs`。

---

## 8. 附：核查过但**未发现问题**的面（避免「未看」歧义）

- `parse_tag_name`（`version_check.rs:60-70`）：`serde_json::Value` 解析，缺字段 / 非字符串 / 空串（含仅空白）⇒ `None`；测试 5 例覆盖（:161-169）——**无问题**。
- `is_newer`（`:94-99`）：严格 `>`，任一侧解析失败 ⇒ `false`（保守，不会误报）；测试 7 例覆盖（:193-200）——**无问题**。
- 三态区分（`:142-153`）：`fetch` 成功但 tag 解析不出 ⇒ `Offline`（**不是** `UpToDate`）—— 测试 `check_status_three_states`（:205-239）里 `<html>oops` 那条正是抓这个 ——**无问题**。
- 零写盘（`:294-308`）：用「根目录尚不存在」判据，检查前后断言不存在 —— 若实现里加了 `create_dir_all` 立刻红 —— **无问题**（且我 grep 过 `version_check.rs` 全文：无 `std::fs` / `write` / `create_dir` 调用）。
- 线程回收：`StartupCheckGuard`（`tui_session.rs:3125-3131`）Drop → `join_startup_official_check` → `h.join()`；`_version_check_guard` 是 `run_tui` 的局部变量（:6897），`run_tui` 无早退绕过（该变量声明在函数入口段）——**无问题**。
- 是否存在「无限触发」可能：`run_tui` 主循环没有重新调用 `spawn_startup_version_check`（grep 只有 3 处：定义 :3180、调用 :6897、测试）——**无问题**。
- `check_does_not_touch_disk` 会不会因为 tempdir 的父目录创建而误判：`RuntimePaths::from_root(root.clone())` 只是构造，不落盘；断言把 `root.exists()` 当判据，够强 ——**无问题**。
- 品牌线：`scripts/gen-brand-png.mjs` 依赖 `sharp`（`node_modules` 里的第三方），**只有手动运行才用**，不在 binary/构建路径里 → 对本版**无实质风险**（它不进 `cargo build`，`include_str!` 未引用它，见命令 C-3）。唯一备注：脚本内 `SHARP_PATH` 默认硬编码到 `/Users/liangbo/Development/onedotnet/www.sox.bot/node_modules/sharp`（开发者本机路径）—— 属品牌线的**跨机可移植性**问题，**不进本批发布物**，不构成本版放行阻塞，但建议品牌线自己后续改为 env 必填或相对路径。
- i18n：新增键 `RtInstVersionCheckHint` 三语齐全（编译器强制，`catalog!` 宏穷尽 match）；改写键 `UpdateSelfManager` 三语都换文案，占位符数仍 0 —— **未发现问题**。
- `docs/design/product/cli-surface.md` 新增段：与 ADR-069 互相对得上（同一套事实），**无新增矛盾**。
- 提交身份：7 个 commit（含 merge）全部 `liangbo-odn <liangbo@onedotnet.com>` —— **合规**。

---

*本报告由独立评审者（只读）产出，未修改仓库任何代码；除本文件外未写任何文件。*
