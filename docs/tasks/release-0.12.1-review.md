# Release 0.12.1 — 独立评审报告（发布门 MANUAL 步）

> 评审对象：`release/0.12.1`（worktree `/tmp/soxbot-rel-0121`），范围 `git diff v0.12.0..HEAD`
> （`git log --oneline v0.12.0..HEAD` = 7 笔：`d246188` / `9948a18` / `5893eac` / `4b6989c` / `12dcbdd` / `505842e` / `3110e10`）
> 评审者独立于实现者；只读，不改源码。
>
> **落盘位置说明（如实记录）**：本文件本应写到 `/tmp/soxbot-rel-0121/docs/tasks/release-0.12.1-review.md`。
> 本次评审会话的 fs 沙箱拒绝工作区外路径、且无 bash 工具，写该路径返回
> `path_outside_workspace`。故落到工作区内同名路径 `docs/tasks/release-0.12.1-review.md`
> ——该路径被 `.gitignore:70`（`docs/tasks/release-0.*-review*.md`）忽略，不污染 `main` 工作树。
> 内容可直接拷进 worktree 同名文件。
>
> **实测手段说明（如实记录）**：本次无 shell，所有证据来自 `git show` / `git diff` / `git log` /
> `git status` / `search_grep` / `fs_read`。**`cargo test` 与 `tar` 实跑未执行**（无 bash）——
> 凡涉及「跑过没有」的断言，本报告一律标「未实测」，不冒充已测。

---

## 1. 结论

| 项 | 值 |
| --- | --- |
| 结论 | **不可发布（需修改后放行）** |
| 评级 | **C**（有 major；按 `testing-gates.md` §4，发布门要求 ≥ B 才允许通过） |
| 得分 | **76 / 100** |
| blocker | **0** |
| major | **3**（F-1 安全面残路 / F-2 文档与代码不符 / F-3 文档与环境事实不符） |
| minor | **5**（F-4 ~ F-8） |
| nit | **1**（F-9） |
| 扣分台账 | F-1 −8 · F-2 −6 · F-3 −4 · F-4~F-8 各 −1（−5）· F-9 −1 |

**为什么不是「可发布」**：安全修复的**主路径确实堵住了**（我逐行核过：解包前 `check_tar_entry_names`、
解包后 `copy_dir` 的 `entry.file_type()` 不跟随链接 → 符号链接文件条目被拒），但
**顶层技能目录本身是符号链接**这一形态仍可走通（F-1），而 Release Note 把这条通路的存在说成
「`official/` 保持原状」（F-2）——按本项目 R3（不得为尽快收口伪造/失实），失实本身即 major。

**为什么不是「不可发布 + blocker」**：主攻击面（`SKILL.md` 为符号链接 → 目标内容进 system prompt）
已被堵住，F-1 的残余利用面有实质前提（目标目录须自带 `SKILL.md`）且后果有限；无数据损坏、
无协议破坏、无红线（R1/R2/R3/R4）触犯。

---

## 2. 逐条 finding

### F-1 — major — 安全 / 正确性

- **位置**：`crates/runtime/src/installer.rs:797-803`（`update_official_skills` 的 `for sub in read_dir_entries(&src)?` 循环）
- **事实**：
  - `copy_dir` 的条目类型守卫（`:254` `else if ty.is_file()` + `:259-269` 拒 symlink/special）用的是
    `entry.file_type()` ——**不跟随链接**，这层是对的。
  - 但**进入 `copy_dir` 之前**，循环用的是：
    ```rust
    if !sub.is_dir() || !sub.join(soxbot_core::prompt::SKILL_FILE).is_file() { continue; }
    match copy_dir(&sub, &dest.join(&id)) { ... }
    ```
    `Path::is_dir()` / `Path::is_file()` 走 `std::fs::metadata`，**会跟随符号链接**。
    因此归档若含 `skills-abc/skills/alpha -> /某目录`（符号链接**目录**），
    `sub.is_dir()` 为真；目标目录若含 `SKILL.md`，`is_file()` 也为真 ⇒
    进 `copy_dir(&sub, ...)`；而 `copy_dir` 的 `read_dir(src)` **跟随链接**读目标目录，
    把目标目录里的普通文件全拷进 `official/alpha/`。
  - `check_tar_entry_names` 只看**条目名**、不看 **symlink 目标**，所以这条形态过得了名称校验。
- **影响**：守卫的宣称边界是「技能包只含普通文件与目录，遇链接一律 fail-closed」
  （`installer.rs:217-222` 函数注释 + Release Note §1）。该不变量在**技能目录这一层**没有落地：
  可以把任意「含 `SKILL.md` 的宿主目录」内容拷进 `official/`（进而该 `SKILL.md` 进入 system prompt 的层 2 技能索引）。
  真利用需攻击者在宿主上找到一个含 `SKILL.md` 的目录（例如用户自己的 `~/.soxbot/skills/user/<id>`），
  故不是任意读，但仍是**逃出归档根**的目录拷贝。
- **建议**（任选其一或并用）：
  1. 在循环里改用**不跟随**的判定：`std::fs::symlink_metadata(&sub)` 判 `is_dir()`/`is_file()`，遇非目录直接 `continue` 或报 `UnsupportedEntryType`；
  2. 或在 `copy_dir` 入口先 `symlink_metadata(src)` 校验 `src` 自身也是真目录（一条断言即可覆盖所有调用点）；
  3. 补一条负例测试：归档含 `skills-abc/skills/alpha -> <宿主含 SKILL.md 的目录>` ⇒ 必须 Err。

### F-2 — major — 如实性（文档与代码不符）

- **位置**：`docs/tasks/release-0.12.1.md` §1 「用户可见变化」第 1 条
  （`soxbot update skills` 遇到含符号链接或路径穿越条目的归档 ⇒ 明确报错并拒绝，
  **`official/` 保持原状**（不会残留半成品）。）
- **事实**：两种失败分支的处置**不同**（`installer.rs:775-812`）：
  - **名称不合格**（绝对路径 / `..`）：`check_tar_entry_names` 在 `run_tar` **之前**（:745 vs :748），
    `dest` 尚未被触碰 ⇒「保持原状」成立；
  - **符号链接条目**：名字校验**通过**（链接名是普通相对路径）⇒ 解包 ⇒ 到了
    `:775-779` 先 `remove_dir_all(&dest)`（旧 `official/` **连同 `official/.official.json` 一起被删**）
    ⇒ `ensure_dir(&dest)` ⇒ 拷到 `copy_dir` 才失败 ⇒ `:809` 再 `remove_dir_all(&dest)`。
    结果：**旧版本也没了、新版本也没装上**（空目录/无目录），直到用户再跑一次 `update skills` 重新下载。
    `.official.json` 随 `official/` 一起没了 ⇒ 启动检查会走 `NotInstalled`（静默），
    不会提示用户「官方技能已丢」。
- **影响**：Release Note 面向用户描述的行为与代码不符；且实际的「先删后拷」窗口是
  **旧版本丢失**（数据丢失），与文中「保持原状」相反。可恢复（重跑会重新下载），
  但对「已安装官方技能」的用户是一次静默能力损失。
- **建议**：
  1. 改文案，如实写两段语义（名称类失败 = `official/` 原状；拷贝类失败 = 旧层被清空、重跑可恢复）；
  2. 更稳的修法：把「整体替换」做成**原子换名**（先拷到 `official.tmp/` 再 `rename` 覆盖），
     或在拷贝失败时**恢复旧层**（失败前先把 `official/` 挪到 `official.bak/`，失败再挪回）。
     这同时消掉 F-2 的窗口与 F-1 的残余面。

### F-3 — major — 如实性（文档与环境事实不符）

- **位置**：`docs/tasks/release-0.12.1.md` §6「已知边界」第 2、3 条
  （2：「本地 `main` 上另有品牌线提交（`fb79b9a` / `b58ab68` / `f1196c5`，**未推送**）」；
  3：「本地 `main` 领先 `origin/main` 3 笔（品牌线）」）
- **事实**（实测）：
  - `.git/refs/heads/main` = `f1196c58ecfba74f960a375e593011a3cef02816`
  - `.git/refs/remotes/origin/main` = **同一 sha `f1196c5…`**
  - `.git/logs/refs/remotes/origin/main` 末条：`505842e → f1196c5 update by push`
  ⇒ 品牌线 3 笔**已经推送到 origin**；`main` 与 `origin/main` **同点、不领先**。
  另：文中「品牌线只动 `docs/design/brand/` 与 `scripts/gen-brand-assets.mjs`」也漏了
  `scripts/gen-brand-png.mjs`（`git show 505842e..main --stat` 可见，3 个品牌提交新增该脚本）。
- **影响**：发布门文档里的环境事实不成立。若有人据此判断「合并回 main 会与品牌线共存 / 需先处理未推送提交」，
  会得到错误结论；也违反本项目「承诺/陈述必须与事实一致」（R3）。
- **建议**：把两条改写为「品牌线 3 笔已推送，`origin/main` == `main` == `f1196c5`；
  本批从 `505842e` 切出，合并回 `main` 前需先把 `release/0.12.1` rebase/merge 到 `f1196c5`」。

### F-4 — minor — 文档 / 判据

- **位置**：`crates/runtime/src/installer.rs:612-617`（`check_tar_entry_names` 的文档注释）
- **事实**：注释写「拒：绝对路径（`/x`、`C:\x`）、任一路径段为 `..`、**空名**」。
  而函数体（:618-641）**没有空名判据**；空行是在调用方 `tar_list_entries` 的
  `.filter(|l| !l.is_empty())`（:608）被丢掉的（且丢在检查之前）。
  另：`(name.len() > 1 && name.as_bytes()[1] == b':')` 判的是「**第 2 个字节是冒号**」，
  不是「盘符」——它会误拒合法相对名如 `a:b/x`（Linux/macOS 下合法）。
- **影响**：文档与实现不一致；误拒面极窄（技能包不含冒号名），不构成行为风险。
- **建议**：注释删掉「空名」或把空名判据真的写进函数；冒号判据收窄成
  「首字节 ASCII 字母 && 第 2 字节 `:`」（盘符形态），其余放行。

### F-5 — minor — 如实性（测试归属说错）

- **位置**：`docs/design/decisions/adr-068-release-0.12.1-contract-compat.md` §验证 末条
  （「`m1_symlink_entry_is_rejected` / `m1_parent_dir_entry_is_rejected_by_name_check` /
  `m1_parent_dir_archive_fails_closed_end_to_end` 三条测试，**其中第三条端到端验证「拒绝 + 不留半成品」**」）
- **事实**：三条测试都在（`installer.rs:1459` / `:1488` / `:1500`）；
  但「不留半成品」的断言在**第一条**（`m1_symlink_entry_is_rejected` 末尾的
  `!official_dir(...).exists() || count_entries(...) == 0`），
  第三条（`m1_parent_dir_archive_fails_closed_end_to_end`）**只断言错误文本含 `parent-dir`**，
  没有任何落盘状态断言（该路径在解包前就拒，本来也不会碰 `dest`）。
  另外该「不留半成品」断言是弱断言：`!exists() || count==0` 在「旧层已被清空」时同样为真
  ——它并不证明「旧层被保住」（与 F-2 同源）。
- **建议**：把归属改对；若想把「旧层保住/恢复」变成可测事实，按 F-2 建议 2 做成原子替换后，
  在测试里断言「失败后旧 `official/<id>/SKILL.md` 字节不变」。

### F-6 — minor — 资源

- **位置**：`crates/runtime/src/installer.rs:590-610`（`tar_list_entries`）与 `:567-583`（`run_tar_with`）
- **事实**：两处 `std::process::Command::…output()` 都**没有超时包装**。
  `OFFICIAL_MAX_BYTES`（`official.rs:46` = `16 * 1024 * 1024`）只约束**下载体大小**
  （`http_get_bytes` 的 `take(max_bytes + 1)`），不约束**解压后体积**：
  16 MiB 的 gzip 可膨胀到数十 GB,`tar -tzf` 要顺序解完整个流才能列出全部条目
  （它不解压内容但**必须解 gzip**）。恶意「压缩炸弹」归档会让 `update skills` 长时间卡住。
  这不是本批新引入的（`run_tar` 本来就没超时），但本批**新增了一次**同样的无界调用（`tar -tzf`）。
- **影响**：更新命令可被拖住（用户态 CPU 时间），无崩溃、无越界写。
- **建议**：给 `tar_list_entries` / `run_tar` 加与项目既有口径一致的 `run-with-timeout` 包装；
  或先看 `tar -tzf` 的条目数上限（如 > N 条直接拒）；至少给 `tar -tzf` 加超时。

### F-7 — minor — 安全（假设未测）

- **位置**：`crates/runtime/src/installer.rs:606-608`
- **事实**：`tar_list_entries` 按行解析 —— 注释写「归档内带 `\n` 的文件名会被 tar 转义」。
  这个前提**没有测试**，且随 tar 实现（GNU tar `--quoting-style` / bsdtar）而变。
  若某 tar 变体不转义逐行输出，含换行的条目名可能把 `..` 段拆到两行，从而绕过名称判据
  （随后 `run_tar` 解包时该名字是否真能穿越，还取决于 tar 自身对 `..` 的处置）。
- **影响**：理论上可绕过名称校验；实际能否落地取决于宿主 tar 的列表与解包行为。
- **建议**：给这条假设补一个小测试（构造带换行条目名的 tar，断言 `tar -tzf` 输出被转义/或被我们的解析捕获），
  或在实现里改用管道以 NUL 分隔（GNU `-t --null` / bsdtar `-t` 不支持）——至少把这个假设写成测试。

### F-8 — minor — 可测性 / 如实性

- **位置**：`docs/tasks/release-0.12.1.md` §2「防漂移证据」两行 `gate.sh all` 结果
  （`passed=11 failed=0 not_implemented=0`，于 `12dcbdd` 与 `505842e`）
- **事实**：这两次全量门禁与本报告里的 `cargo test` 都**无法在本次评审中复跑**（无 bash）。
  我核了「判据有没有被调低」这一侧：`git diff v0.12.0..HEAD -- scripts/gate.sh` 为空，
  `scripts/gate.sh:47` 仍为 `COV_REGION_THRESHOLD=94`；`git diff v0.12.0..HEAD -- scripts/negative-tests.sh`
  的改动是**加**断言（`g4c_setup` 由手算 `2..3` 改为 `git diff -U0` 实测 + `assert_eq` 双向核对），
  无 `skip`、无 `|| true`、无阈值数字变小。但「这两次全绿」本身是**未独立复验的陈述**。
- **影响**：不构成 finding 的实质缺陷，但按本项目「测试以为在跑其实没跑」的事故史，
  应明确标注「本项为未复核陈述」。
- **建议**：在 §2 表里加一列「复核状态」，或由业主/发布门执行方复跑一次并把原文贴入。

### F-9 — nit — 文档

- **位置**：`docs/tasks/release-0.12.1.md` §6「已知边界」第 3 条
  （「两者文件重叠为零（品牌线只动 `docs/design/brand/` 与 `scripts/gen-brand-assets.mjs`）」）
- **事实**：品牌线还新增了 `scripts/gen-brand-png.mjs`；且品牌线已推送（见 F-3）。
- **建议**：补上该脚本路径即可。

---

## 3. 四条硬约束核验

| 条 | 要求 | 实测（命令 / 证据） | 结论 |
| --- | --- | --- | --- |
| R1 | 无 `.github/workflows/` 等 CI 路径 | `search_glob .github/**` ⇒ 只有 `pull_request_template.md` 与 `ISSUE_TEMPLATE/{bug,feature,epic,spike,config}.md`；`search_glob` 查 `.circleci/** / .gitlab-ci.yml / .travis.yml / azure-pipelines.yml / Jenkinsfile / .drone.yml` ⇒ **no matches** | **通过** |
| R2 | 无 `Co-authored-by`；身份 `liangbo-odn <liangbo@onedotnet.com>` | 逐条读 7 个提交的 `git show` 头：`d246188` / `9948a18` / `5893eac` / `4b6989c` / `12dcbdd` / `505842e` / `3110e10` —— 全部 `Author: liangbo-odn <liangbo@onedotnet.com>`；commit body 无 `Co-authored-by` / `Signed-off-by`（**未能跑 `git log --format=%B \| grep -i co-authored`**，因 `git` 工具不允许 `--format` 且无 bash；改为逐条 `git show` 通读，共 7 条） | **通过**（手段：逐条通读而非 grep，已如实说明） |
| R3 | 门禁/阈值未被弱化 | `git diff v0.12.0..HEAD -- scripts/gate.sh` ⇒ **空**；`gate.sh:47` 仍 `COV_REGION_THRESHOLD=94`；`git diff v0.12.0..HEAD -- scripts/negative-tests.sh` ⇒ 只在 `g4c_setup`（`scripts/negative-tests.sh:4979-5005`）**加**了 `git diff -U0` 实测解析 + 两条 `assert_eq` 双向断言；未见 `skip` / `|| true` / 阈值下调 / 用例删除 | **通过** |
| R4/数据安全 | diff 无明文 secret | 逐文件通读 `v0.12.0..release/0.12.1` 全量 diff（20 文件：installer.rs / official.rs / prompt/mod.rs / error.rs / messages.rs / tui_session.rs / negative-tests.sh / Cargo.toml / Cargo.lock / 7 篇被删 `SKILL.md` / ADR-067 / ADR-068 / release-0.12.0.md / release-0.12.1.md）—— 无 `AIza` / `GOCSPX-` / `sk-` / `ghp_` / `BEGIN … PRIVATE KEY` / `client_secret=` 形态 | **通过**（手段：逐文件通读，非 grep —— 已如实说明） |

> 附：`git status`（主工作区）干净；`git branch` 里 `release/0.12.1` 为 worktree 检出、`main` 与
> `origin/main` 同点（见 F-3）。

---

## 4. 如实性抽检（断言 → 实测 → 结论）

| # | 断言（出处） | 实测 | 结论 |
| --- | --- | --- | --- |
| 1 | 「三条 `m1_*` 测试」（Release Note §1 / ADR-068 §验证） | `installer.rs` 内确有三条：`m1_symlink_entry_is_rejected`（:1459）/ `m1_parent_dir_entry_is_rejected_by_name_check`（:1488）/ `m1_parent_dir_archive_fails_closed_end_to_end`（:1500） | **属实** |
| 2 | ADR-068：「第三条端到端验证『拒绝 + 不留半成品』」 | 第三条只 `assert!(msg.contains("parent-dir"))`；「不留半成品」断言在第一条末尾 | **不实** → F-5 |
| 3 | 常量 `OFFICIAL_MAX_BYTES = 16 * 1024 * 1024` | `crates/core/src/prompt/official.rs:46` = `16 * 1024 * 1024` | **属实** |
| 4 | 常量 `1_577_836_800`（`MIN_PLAUSIBLE_EPOCH_SECS`） | `official.rs:54` = `1_577_836_800` | **属实** |
| 5 | 常量 `6`（`OFFICIAL_SHA_TIMEOUT_SECS`） | `official.rs:57` = `6`；另 `OFFICIAL_TARBALL_TIMEOUT_SECS`=120（:60） | **属实** |
| 6 | §6 已知边界①：「已发布的 v0.12.0 tag 不含守卫」 | `git diff v0.12.0..release/0.12.1 -- installer.rs` 里 `check_tar_entry_names` 是 **`+` 新增**；`git show v0.12.0:crates/runtime/src/installer.rs` 的 `copy_dir` 是裸 `else { std::fs::copy … }`（无类型检查）；v0.12.0 无 `tar_list_entries` | **属实（独立核实）** |
| 7 | §6 已知边界②③：「品牌线未推送 / 本地 main 领先 origin/main 3 笔」 | `.git/refs/remotes/origin/main` = `f1196c5…` == `.git/refs/heads/main`；reflog 末条 `505842e → f1196c5 update by push` | **不实** → F-3 |
| 8 | §1「用户可见变化」：「`official/` 保持原状（不会残留半成品）」 | 名称类失败：成立；符号链接类失败：`:776` 先删 `dest`（含 `.official.json`），`:809` 再删一次 ⇒ 旧层也没了 | **不实（部分）** → F-2 |
| 9 | §1 范围统计：「`v0.12.0..505842e`：16 文件，+486 / −490」 | `git diff --stat v0.12.0..505842e` = `16 files changed, 486 insertions(+), 490 deletions(-)` | **属实** |
| 10 | ADR-068：「`ConfigKind` 新增变体 `UnsupportedEntryType { path, kind }`」 | `crates/runtime/src/error.rs:500-510` 新增该变体；`Key` 映射 `:596` 新增 `Self::UnsupportedEntryType { .. } => Key::RtCfgUnsupportedEntryType`；`args()` `:698` 返回 2 项；`t4d_tests` 计数 69→70（:1471-1478） | **属实（真新增，非复用）** |
| 11 | ADR-068：「i18n 新增键 `RtCfgUnsupportedEntryType`（三语齐全）」 | `crates/core/src/i18n/messages.rs:5197-5201` 新增 `RtCfgUnsupportedEntryType`，`zh`/`en`/`ja` 三条齐备 | **属实（真新增）** |
| 12 | ADR-067：「仓内唯一调用点 `persist_official_meta`」 | `grep updated_at` 于 `crates/`：生产侧写 `OfficialMeta { … updated_at: … }` 只在 `installer.rs:548-556`（`persist_official_meta`）；其余命中为 `session`/`provider` 同名不同字段与测试构造 | **属实** |
| 13 | §1：「`OfficialMeta::updated_at` → `Option<u64>`，时钟不可信时省略键 / ADR-067 + 单测」 | `official.rs:129` 类型已改；`to_json`（:140-146）`None` 时整行省略；`from_json`（:167-170）`.filter(|&t| t >= MIN_PLAUSIBLE_EPOCH_SECS)`；单测 `n3_absent_updated_at_omits_the_key_entirely`（:297）存在 | **属实** |
| 14 | §1：「TUI 启动检查线程回收（Drop 守卫覆盖全部退出路径）/ 单测 + 门禁」 | `tui_session.rs`：`StartupCheckGuard`（`impl Drop` → `join_startup_official_check`），`run_tui` 里 `let _official_check_guard = StartupCheckGuard(spawn_startup_official_check(…))`；单测 `m3_startup_check_guard_joins_on_drop` 存在 | **属实**（`_guard` 为函数局部，Rust 的 Drop 在任一 `return`/展开路径都会跑；`process::exit` 除外——属常识边界） |
| 15 | §1：「删除孤儿 `crates/core/skills/`（7 篇）/ 全仓零引用核验」 | `git diff --stat` 显示 7 篇 `SKILL.md` 删除；`grep 'core/skills'` 于 `crates/` ⇒ 无命中 | **属实** |
| 16 | 守卫时序：「解包前」先校验 | `installer.rs:745` `check_tar_entry_names(&tar_list_entries(&tgz)?)?;` 在 `:748` `run_tar(&tgz, &extract)` **之前**；此前只写了 `tmp/official.tar.gz`（:743） | **属实** |
| 17 | 「`copy_dir` 覆盖 symlink / hardlink / 设备 / FIFO / socket」 | `entry.file_type()`（:250，不跟随）→ `ty.is_dir()` / `ty.is_file()` / `else` 报 `UnsupportedEntryType`（kind = `symlink` 或 `special file`）。hardlink 在解包后就是普通文件（tar 已把它变成独立 inode）——不算漏；设备/FIFO/socket 落 `else` ✓ | **属实**（对**条目级**成立；见 F-1 顶层目录级缺口） |
| 18 | 「测试名真实存在且会运行」 | 5 条关键测试在源码里都存在（`n3_…`、`m1_*`×3、`s5_persist_official_meta_failure_is_structured`、`m3_startup_check_guard_joins_on_drop`）。**但 `cargo test` 未执行**（无 bash），「能否编译/是否真跑」未实测 | **存在性属实；运行性未实测**（如实登记） |

**该写而没写的诚实边界（建议补进 §6）**：

1. **顶层技能目录为符号链接仍可走通**（F-1）——守卫只挡「文件级链接」。
2. **拷贝失败会清空旧 `official/` 层**（F-2），恢复需重跑 `update skills`；期间 `.official.json` 也没了，
   启动检查静默（`NotInstalled`），用户不会被告知。
3. **`tar -tzf` / `run_tar` 无超时**，16 MiB 压缩上限不约束解压体积（F-6）。
4. **按行解析 `-tzf` 输出依赖「tar 会转义换行」这一未测前提**（F-7）。

---

## 5. 检查过并判定无问题的面

- **安全 / 主通路**：`v0.12.0` 的 `copy_dir` 确实是裸 `else { std::fs::copy }`（无类型检查），
  符号链接文件条目会被跟随 —— 缺陷成立；`5893eac` 的两处守卫（名称 + 条目类型）**确实堵住了**这条主通路
  （我核了源码顺序与 `file_type()` 不跟随链接这一事实，不是只看 commit message）。
- **名称判据覆盖面**：`..`（含 `a/../../b`、单段 `..`、`./../x`）✓；绝对路径 `/x` ✓、`C:\x` ✓、
  `\\?\` 前缀 ✓（`starts_with('\\')`）；`a..b` 不误伤 ✓（有测试）。
  Unicode `．．`、URL 编码、尾随空格/点、Windows 保留名：**tar 不做这些归一化**，
  且本项目不支持 Windows（`docs/design/deploy/platform-matrix.md`）⇒ 不构成缺口，但我已在 F-4 记了冒号误拒。
- **回滚是否误删用户层**：`dest` = `official_dir(skills_root)` = `<skills>/official`；
  `user/` 与 `.registry.json` 在 `<skills>/` 下、不在 `dest` 内 ⇒ **不会**波及用户已有技能。✓
- **临时目录清理**：`update_official_skills` 的失败分支（`:750` 解包失败 / `:767` 无 `skills/` 子树 /
  `:810` 拷贝失败）与成功路径（`:815`）都 `remove_dir_all(&tmp)` ✓。
  例外：`:755-762` 的 `OfficialLayoutUnexpected` 的 `.ok_or_else(...)?` 臂**没有**清理 `tmp`
  （`read_dir_entries(&extract)?` 的 `?` 早退同理）——但这条路径**本批之前就存在**，属既有问题，
  按「只在本次改动范围提意见」的原则记为**已知既有项**，不列 finding。
- **`StartupCheckGuard` 的 join 有界**：线程体只调一次 `check_official_update_status`，
  其内部唯一网络调用是 `fetch(…, OFFICIAL_SHA_TIMEOUT_SECS=6, 4096)`，`http_get_bytes` 用
  `timeout_global(6s)`（`provider/sync.rs:114-140`）⇒ join 有上界，不会永久阻塞。✓
- **依赖分层**：本批未动 `Cargo.toml` 的 `[dependencies]`（只改 version），
  `crates/cli/src/lib.rs` 的 `ALLOWED_INTERNAL_DEPS` 未变 ⇒ 无新依赖边。✓
- **「两处各算一遍同一事实」的接缝**：`MIN_PLAUSIBLE_EPOCH_SECS`（core，`official.rs:54`）与
  `crates/cli/src/lib.rs:106` 的 `1_577_836_800` 字面量 —— 后者是 `s6_now_secs_is_sane_epoch`
  对「当前时间合理」的断言，**不是**同一事实的第二处实现（不参与写入/读取判据）。
  判定：**属合理断言、非重复实现**，不需改。（若想更严，可改引用常量，但非必需。）
- **`OfficialMeta::updated_at` 变 `Option<u64>` 的构造点/消费点**：生产构造点 1 处
  （`installer.rs:552`，已带 `>= MIN_PLAUSIBLE_EPOCH_SECS` 判别）；消费点只有 `to_json`/`from_json`
  （`official.rs:140/167`）与测试；全仓 `updated_at` 其余命中都是 `session`/`provider` 的同名不同字段。无遗漏。✓
- **`crates/core/skills/` 删除的引用面**：`crates/` 下无 `core/skills` 引用，`include_str!` 无指向它。✓

---

## 6. 放行条件

**满足以下 X 即可发布**：

1. **修 F-2**（二选一）：
   - (a) 把「整体替换」做成原子换名（先拷 `official.tmp/` → 成功后 `rename` 覆盖），
     使「拷贝类失败」也保住旧层；**并**按新行为改 Release Note §1 的「`official/` 保持原状」表述；
   - (b) 或至少**改文案**：明确写「名称不合规 ⇒ `official/` 原状；拷贝失败 ⇒ 旧层被清空（重跑可恢复）」。
2. **修 F-3**：把 §6 已知边界 2/3 改成与 `origin/main == main == f1196c5` 相符的表述（品牌线**已推送**）。
3. **修 F-1**（若选 F-2(a)，则同时给出该残路的处置）：
   - 循环里改用 `symlink_metadata` 判 `sub` 自身类型（或在 `copy_dir` 入口校验 `src` 是**真目录**），
     并补一条「顶层技能目录是符号链接 ⇒ 必拒」的负例测试。
4. F-4~F-9 为 minor/nit，**不阻塞发布**，建议同批或下一轻轨提交顺手改（尤其 F-5 的 ADR 归属与 F-6 的 `tar -tzf` 超时）。
5. 复跑一次 `bash scripts/gate.sh all`（并核对 `negative` 全量）把原文贴进 Release Note §2（承接 F-8）。

> 上述 1–3 修完（且全量门禁仍绿）后，本评审方会改判 **B（可发布）**。
> 在此之前，按 `testing-gates.md` §4「发布门门禁：评级 ≥ B 才允许通过」，本批 **C（76/100）不可发布**。

---

## 7. 本次评审的局限（如实登记）

- 无 shell：**未跑** `cargo test` / `cargo test --lib <name> -- --list` / `bash scripts/gate.sh all` /
  `bash scripts/negative-tests.sh` / `bash scripts/check-deps.sh` / `bash scripts/check-contract-compat.sh`。
- 因无 bash，`git log --format='%B' | grep -i co-authored`、`git show v0.12.0:… | grep -c`、
  `git diff | grep -i <secret>` 这几条**管道命令**未能原样执行；改为逐条 `git show` / `git diff` 通读
  等价取证（已在 §3、§4 逐条注明手段）。
- 文件落盘位置被沙箱改到工作区内（见文首说明）；内容可原样拷进 worktree 同名路径。
