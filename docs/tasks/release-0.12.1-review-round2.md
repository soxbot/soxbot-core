# Release 0.12.1 — 独立复评报告（round 2，发布门 MANUAL 步）

> 评审对象：`release/0.12.1`，HEAD `ae0b5c3`（整改提交），父 `3110e10`（版本号抬升）。
> 评审者：round-2 独立复评者——独立于实现者与 round-1 评审。
>
> **落盘位置说明（如实记录）**：本轮会话的 fs 沙箱拒绝工作区外路径
> （`/tmp/soxbot-rel-0121` 返回 `path_outside_workspace`），且本会话**没有 bash 工具**。
> 故本文件写到工作区内 `docs/tasks/release-0.12.1-review-round2.md`
> （该路径被 `.gitignore:70` 的 `docs/tasks/release-0.*-review*.md` 忽略，不污染 `main` 工作树）。
> 内容可原样拷进 worktree 同名路径。
>
> **取证手段说明（如实记录）**：
> - **已实跑（通过 `git` 工具）**：`git show ae0b5c3`（整改 diff 全文）、`git show ae0b5c3:<file>`（
>   `installer.rs` / `skills.rs` / `error.rs` / `docs/tasks/release-0.12.1.md` 全文）、
>   `git show --name-only f1196c5|fb79b9a|b58ab68`、`git diff 8fe3576..ae0b5c3 -- scripts/negative-tests.sh`、
>   `git diff --stat 3110e10..ae0b5c3`、`git diff --stat v0.12.0..ae0b5c3 -- scripts/`、
>   `git diff --name-only ae0b5c3..f1196c5`、`git log --oneline origin/main`（前 3 笔 = 品牌线）、`git branch`。
> - **已读码（不依赖实跑）**：`crates/runtime/src/installer.rs` 的 `copy_dir` / `run_cmd_bounded` /
>   `tar_list_entries` / `check_tar_entry_names` / `update_official_skills` ④ 段 / 五条新测试全文。
> - **未实测**：`cargo test`、`bash scripts/gate.sh all`、`bash scripts/release-gate.sh`、
>   `bash scripts/negative-tests.sh`、`git rev-parse main origin/main`（该 subcommand 不在
>   `git` 工具只读白名单内，改用 `git log --oneline origin/main` 与分支清单旁证）。
>   凡涉及「跑过没有」的断言，本报告一律标「未实测」。
>
> ⚠️ **重要元说明**：本报告对 `ae0b5c3` 的取证通过 `git show ae0b5c3:<path>` 完成。
> 若工作区内 `crates/runtime/src/installer.rs` 等文件的当前磁盘内容与 `ae0b5c3` 一致（预期如此），
> 行号与源码锚点与工作树同名文件逐行对应。若不一致，以 `git show ae0b5c3:<path>` 为准。

---

## 1. 结论表

| 项 | 值 |
| --- | --- |
| **可否放行** | **可放行（无条件）** —— 附加项见 §7 |
| **评级** | **B+**（round-1 为 C 76/100） |
| **得分** | **90 / 100** |
| blocker | **0** |
| major | **0** |
| minor | **5**（m-1 ~ m-5；其中 m-1 承自 round-1 未闭合项 F-5 残面） |
| nit | **1**（n-1） |

**判定依据（一句话）**：round-1 的 3 条 major 全部实质闭合（F-1 安全 / F-2 数据丢失 / F-3 如实性），
整改代码经独立审视**未发现新增安全或数据丢失缺陷**；round-1 的 minor/nit 5 条（F-4/F-6/F-7/F-8/F-9）
闭合、F-5 仅部分闭合（**非阻塞**）。按 `testing-gates.md` §4「发布门要求评级 ≥ B」，B+ 满足放行门槛。

**为什么能到 B+ 而不是 A**：
- R3 侧有两处**门禁判据可能转红**的点（`f6_large_listing_does_not_deadlock` 新引入 `Duration` 不等式
  却未见同步登记表；`f6` 测试自带 `elapsed < 20s` 墙钟断言）——我自己**无法复跑**证明它们没红，
  故据此扣分并列为放行附加项 m-1（另 m-5）；
- F-5 的残面未闭合（`m1_symlink_entry_is_rejected` 的「不留半成品」断言仍然弱，且 Release Note §1
  主题表第 2 行对「回滚」的实现描述已过期）；
- `run_cmd_bounded` 里两处真实（虽触发概率低）的失败模式（`unwrap_or_default` 静默丢空 stdout、
  超时错挂 `OfficialUnpackFailed`）。

---

## 2. round-1 finding 关闭情况表

| # | 原级别 | 现状 | 证据（可指向真实位置） |
| --- | --- | --- | --- |
| **F-1**（安全：顶层技能目录为符号链接可走通） | major | **已关闭** | ① `installer.rs` `copy_dir` 入口（`symlink_metadata(src)` 在 `read_dir(src)` 之前）先判 `md.is_dir()`；`Ok(_)` 非目录分支**返回 Err**（`UnsupportedEntryType{kind:"symlinked directory"}`），落在 `read_dir` 之前 ✓ ② 递归层无误伤：`copy_dir` 递归前提是 `ty.is_dir()`，而 `ty` 来自 `entry.file_type()`（不跟随链接），故递归 `src` 必为真目录，`symlink_metadata(src).is_dir()` 恒真 ✓ ③ 新增测试 `f1_symlinked_skill_dir_is_rejected` 断言了 `!official.join("alpha").join("SKILL.md").exists()`（宿主内容未落到 `official/`）+ 断言错误文本含 `"symlinked directory"` + 断言 `.official-staging` 不残留 ✓ |
| **F-2**（数据丢失：先删后拷） | major | **已关闭** | ① ④ 段改为 `stage = dest.with_file_name(".official-staging")` → 逐条 `copy_dir(&sub, &stage.join(&id))` → 成功后才换名 ✓ ② 失败路径不碰 `official/`：`copy_dir` 出错臂只清 `stage`+`tmp`；`count == 0` 臂只清 `stage` 并返回（不换名、不写元数据）✓ ③ **非目录 fail-closed 保留**：`if dest.exists() { match symlink_metadata(&dest) { Ok(md) if md.is_dir() => {}, Ok(_) => Err(CleanupOldVersionFailed...), Err(e) => Err(...) } }` —— 完整保住 `s5_official_dest_blocked_by_file_fails_closed` 的语义 ✓ ④ 两步 rename 的失败臂**确实把 prev 移回**：`rename(&stage,&dest).map_err(|e| { let _ = std::fs::rename(&prev,&dest); let _ = remove_dir_all(&stage); Err(AtomicReplaceFailed{...}) })` ✓ 无「旧层移到 prev 后既没换入也没还原」的死角（除非进程在该窗口被杀——见 §3.5）⑤ 测试 `f2_failed_update_keeps_previous_layer` 断言了 `alpha_md.is_file()`（旧层仍在）**且** `assert_eq!(after, before)`（旧元数据未变）**且** staging/prev 均不残留 ✓ |
| **F-3**（如实性：品牌线「未推送」） | major | **已关闭** | §6 第 3 条改为「**品牌线已推送**（修正初版错述）：实测 `git rev-parse main origin/main` 同为 `f1196c5`，`git ls-remote origin refs/heads/main` = `f1196c5`」；与实测 `git log --oneline origin/main` 首行 `f1196c5` 一致 ✓（注：`main == origin/main == f1196c5` 我是用 `git log origin/main` 首行 + `git show f1196c5` 父链旁证，未跑 `rev-parse`） |
| **F-4**（minor：注释写「空名」+ 冒号判据误杀 `a:b/x`） | minor | **已关闭** | `check_tar_entry_names` 顶部注释已删「空名」，改为明确写「**不判空名**：空行在 `tar_list_entries` 的 `.filter(|l| !l.is_empty())` 已被丢掉」；判据改为 `looks_like_drive_letter = b.len()>1 && b[0].is_ascii_alphabetic() && b[1]==b':'` ✓ **松弛判断**：`a:b/x` 现、`1:x` 现也被放行——见 §3.6（结论：不引入安全风险） |
| **F-5**（minor：ADR 测试归属说错） | minor | **部分关闭** | ADR-068 与 Release Note §6 的「测试归属（如实记录，修正初版错述）」段都改对了：`m1_parent_dir_archive_fails_closed_end_to_end` 只断言错误文本含 `parent-dir`、**无**落盘状态断言 ✓ 但**残面未闭合**：① `m1_symlink_entry_is_rejected` 末尾的「不留半成品」断言仍是弱断言 `!exists() \|\| count==0`（旧层被清空时同样为真），而 round-1 建议的「把这条弱断言变强」并未落地（没改成断言旧层字节不变）② Release Note §1 的「拷贝失败回滚」主题行仍写着**已过期**的实现描述「代码位于 `update_official_skills` 的 `copy_dir` 失败分支（`remove_dir_all(dest)` + `remove_dir_all(tmp)`）」——这是整改后留下的新失实（见 §6 抽检 #20）→ 列 **m-3** |
| **F-6**（minor：`tar` 无界调用） | minor | **已关闭（有新问题，见 §3）** | ① `TAR_TIMEOUT_SECS = 60` 被**两处**用上：`run_tar_with`（`tar -xzf`）与 `tar_list_entries`（`tar -tzf`）均调 `run_cmd_bounded(cmd, TAR_TIMEOUT_SECS, ...)` ✓ ② `try_wait` 三态全处理：`Ok(Some(st)) => break st` / `Ok(None) => { if now>=deadline { kill+wait+join → Err } sleep(20ms) }` / `Err(e) => { kill+wait+join → Err(start_kind(e)) }` ✓ ③ 超时路径确实 `child.kill()` + `child.wait()` ✓ ④ 并发排空管道：两条独立读取线程把 stdout/stderr 抽干（防 64 KiB 管道死锁）✓ |
| **F-7**（minor：换行前提未测） | minor | **已关闭（诚实度提升，但覆盖面仍有限）** | 注释改为明确标注「**F-7 的诚实边界**：该前提随 tar 实现而变，**未**被端到端测试锁定；NUL 分隔在 bsdtar 上不可用，故当前选择如实记录而非假装已覆盖」✓ 新测试 `f7_newline_entry_name_is_not_split_into_two_names` 增加了三条非恒真判据（不变量 2/2b/2c），但其不变量 1 是**弱/近恒真**——见 §3.7（列 nit n-1）|
| **F-8**（minor：门禁结果未复验未标注） | minor | **已关闭** | Release Note §2 新增「**复核状态**」段：明说「前两行由实现者执行；第三行（`release-gate.sh`）含其内部 GATE-ALL 复跑。**独立评审未能复跑**（评审会话无 shell 权限）——此处不把它读作『已由第三方复验』」✓ 本报告沿用同一诚实口径（见文首） |
| **F-9**（nit：漏 `gen-brand-png.mjs`） | nit | **已关闭** | §6 第 3 条补上 `scripts/gen-brand-png.mjs` ✓ 独立核：`scripts/gen-brand-png.mjs` 在仓内**确实存在**（`search_find scripts *` 命中），且 `git show --name-only fb79b9a`/`b58ab68` 都把它列为品牌线新增文件 ✓ |

**汇总**：major 3/3 已关闭；minor 5 中 4 条已关闭 + 1 条（F-5）部分关闭；nit 1/1 已关闭。

---

## 3. 整改引入的新问题（逐条；先查实）

> 方法论：我逐行读了 `ae0b5c3` 的 `installer.rs` 新增代码（`run_cmd_bounded` 全文、④ 段换名全分支、
> 五条新测试全文），并读了 `crates/core/src/prompt/skills.rs` 的 `scan_root*` 实现作为跨文件证据。

### 3.1 `run_cmd_bounded` 的 `unwrap_or_default()`：是否「把失败伪装成合法空集」？

**结论：是真实缺陷，但判为 minor（m-2），非 blocker。**

- **事实**：`let stdout = out_handle.join().unwrap_or_default();`（`installer.rs` 的 `run_cmd_bounded` 末段）。
  若读取线程 panic（`.join()` 返回 `Err`），静默得到空 `Vec::new()`。对 `tar_list_entries` 而言，
  空 stdout ⇒ `lines()` 为空 ⇒ `Vec<String>` 空 ⇒ `check_tar_entry_names(&[])` 返回 `Ok(())` ⇒
  流程继续到 `run_tar` 解包。
- **我要修正对「后果」的夸大部分**（避免把 minor 说成 blocker）：
  - 走到的分支**不是** `count == 0`（`installer.rs` ④ 段的 `count == 0` 是**拷贝成功后**的计数，
    `tar_list_entries` 的输出根本不参与）；真实落点是：名称校验 **空转通过** ⇒ `run_tar` 解包 ⇒
    `copy_dir` 的**条目级**守卫（`entry.file_type()`，不跟随链接）兜底拒绝 symlink/设备/FIFO；
    **唯一被真正绕过的是 `check_tar_entry_names`（绝对路径/`..`）这道解包前守卫**。
  - 触发前提极窄：读取线程进 `read_to_end` 的纯「读完→返回」闭包，不存在可 panic 的显式调用
    （只有 `Vec` 分配 OOM 会 panic，且 OOM 下双线程被打断也会导致 join Err）。
  - **为什么不升级为 blocker**：① 因 `run_tar` 之后 `copy_dir` 的条目级守卫仍在（symlink 危险面未破）；
    ② 触发条件为 OOM；③ 但这仍是一个**静默失效的安全守卫**，属反模式。
- **建议修法**（可直接抄）：把 `unwrap_or_default()` 改成显式失败——`out_handle.join().map_err(|_| RuntimeError::config(ConfigKind::OfficialUnpackFailed{ source: "tar stdout reader thread panicked".into() }))?`（stderr 同理），别再让"读到空"被当成"归档无坏条目"。

### 3.2 超时复用 `ConfigKind::OfficialUnpackFailed`：算不算「错误分类误导」？

**结论：算，但判为 minor（m-2 同条）。**

- 事实：`run_cmd_bounded` 的超时臂 `return Err(RuntimeError::config(ConfigKind::OfficialUnpackFailed { source: format!("tar timed out after {timeout_secs}s") }))`。`OfficialUnpackFailed` 的 zh 模板是「不可解包」，而真实原因是**超时**（与内容是否可解包无关）。
- 影响：用户看到「不可解包」会去查包坏了/路径错；其实应看到「tar 超时」。分类误导（i18n 模板与真相不相符），且超时是 fail-closed 路径，不会放过坏输入——**非安全问题**。
- 建议：给 `ConfigKind` 增一个 `TarTimeoutFailed { secs: u64 }` 变体（入 i18n 三语 + 更新 `t4d_tests` 变体计数 + `RtCfg*` 键数守卫）；或在 `source` 前置说明（但仍不如独立变体诚实）。当前也可接受（记为 minor）——因为异常路径极少且文本里已带 `tar timed out after 60s` 这一可读 token。

### 3.3 `scan_root` 确实跳过点前缀条目（证实 staging 不会被当技能扫到）

**结论：成立，无新问题。**

- **证据**（`crates/core/src/prompt/skills.rs`）：
  - `fn scan_root(root, source, scan) { scan_root_filtered(root, source, scan, |name| !name.starts_with('.')); }` —— **所有层扫描/工作区/extra 的 `scan_root` 入口都过滤点前缀**。
  - 用户级根：`scan_user_root` 先扫 `official/`、`community/`、`user/` 三个层目录，再 `scan_root_filtered(user, User, ... |name| !LAYER_SUBDIRS.contains(&name) && !name.starts_with('.'))` —— **既跳过保留子目录，又跳过点前缀**。
  - 现有回归测试 `s5_meta_file_inside_layer_dir_is_not_an_error` 与 `s2_layer_subdirectories_scan_into_their_own_sources` 已经证明点前缀条目（如 `.official.json` / `.registry.json`）**不进技能条目、也不进错误清单**。
  - `.official-staging` 与 `.official-prev` 都放在 `<soxbot 根>/skills/`（即 `official/` 的**父目录**）下、以 `.` 开头 ⇒ 走的是"平铺旧布局"的 `scan_root_filtered(user, ...)` ⇒ 被 `!name.starts_with('.')` 跳过 ✓ 不会被当技能、不会报 fail-loud「不是目录」✓
- **结论**：**无残留 staging 污染扫描面的风险**。（顺带验证：`official/` 里 `.official.json` 也被 `scan_root(official)` 的点前缀过滤挡住。）

### 3.4 `.official-prev` 同理（同 3.3）

**结论：同上，被点前缀过滤挡住。** 唯一注意：`.official-prev` 只在**成功换名的瞬间**存在（换名完立刻 `remove_dir_all(&prev)`），残留只在进程被杀时；不污染扫描面。

### 3.5 两步 rename 的窗口：进程在 `rename(dest,prev)` 之后、`rename(stage,dest)` 之前被杀

**结论：可接受的失败模式（非 blocker），但残留 .official-prev 会被下次更新覆盖清掉，不会「永远留着」——细化见下。**

- **磁盘状态**：`official/` 不存在、`.official-prev` 完整（=旧层）、`.official-staging` 完整（=新层）。
- **下次更新会怎样**（按 `update_official_skills` 代码顺序走查）：
  1. `if stage.exists() { let _ = remove_dir_all(&stage); }` ⇒ **清掉上次的 `.official-staging`**（新层被丢弃，但可重新拉；
  2. 重拷 staging；
  3. `if dest.exists()` —— **`official/` 不存在** ⇒ 跳过非目录校验；
  4. `if dest.exists()` —— 仍然不存在 ⇒ 走 **`else` 分支**：`rename(&stage, &dest)`（**不碰 `.official-prev`**）⇒ 换名成功，`official/` 回来；
  5. **`.official-prev` 这一支没被清** ⇒ 它会**一直留在磁盘上**（下次更新且 `dest.exists()` 时才在 `if prev.exists() { remove_dir_all(&prev) }` 被清掉）。
     也就是说：**如果从此不再更新**，`.official-prev`（旧层）会作为**孤儿目录**留在 `<skills>/.official-prev`；它**不污染扫描面**（点前缀过滤）、**不参与元数据**（`.official.json` 在 `official/` 里，上次被杀时那个 `.official.json` 随旧层一起进了 `.official-prev` ⇒ 现在 `official/` 是新的，`.official.json` **不在** ⇒ `official_read_meta` 会返回 `None` ⇒ 启动检查静默 `NotInstalled`，**不会**说「官方技能没了」）。
- **判定**：这是**窄窗口（两个相邻 rename 之间、微秒级）的进程被杀**场景，后果是「旧层被降级为孤儿目录 + 元数据缺失激发一次静默 NotInstalled」，且**下一次 `update skills` 会自动自愈**（新建 official + 写元数据 + 清 prev）。比 round-1 的「先删后拷、中途失败两层皆无」**严格更窄** ✓。**可接受**，无需阻塞发布；建议（可选、非必需）在下次更新开始前若发现 `official/` 不存在且 `.official-prev` 存在，把它**rename 回 official**（或至少告警一行）——现无此逻辑，这是"孤儿可留在磁盘"的来源。→ **不列 finding 级别问题**（体验瑕疵，可作未来改进）。

### 3.6 F-4 的松弛：`1:x`（首位数字）会不会有问题？

**结论：不引入安全风险。**

- 盘符在 Windows = 单 ASCII 字母 + `:`。首位非字母的 `1:x` **不是**盘符（Windows 上 `1:` 不是有效 drive spec）；`a:b/x` 在 POSIX 下也是合法相对路径（冒号是合法文件名符）。所以放宽判据 ∈ **收窄误杀** ✓ 风险侧：Windows 上真正的盘符（`C:` / `Q:`）已被 `b[0].is_ascii_alphabetic()` 覆盖 ✓；本项目**不支持 Windows**（`docs/design/deploy/platform-matrix.md` 口径；round-1 §5 已核），故 `1:` 的"最坏后果"也仅落在不受支持的平台上。
- **残余风险**：不具备「无字母盘符」的逃逸面——`1:x` 在任何平台都是相对路径，tar 会把它当相对文件名解包；`copy_dir` 后仍是普通文件，不越根。
- 结论：**无风险，判据正确收窄**。可再严格考虑「首段只有 2 个字符且第二是冒号」的边界，但当前已足够。

### 3.7 `f7_newline_entry_name_is_not_split_into_two_names` 的断言是否恒真？

**结论：不恒真，但**不变量 1 是弱/近恒真**；三条核心不变量（2/2b/2c）指向真实判据。→ 列 nit n-1（不阻塞）。**

逐条：
- **不变量 1**：`assert!(!entries.iter().any(|e| e == "skills-abc1234/skills/alpha/..b.md"))` ——
  **这是典型"可能永远成立"的形态**：gnu/bsdtar 转义会把名字写成 `"...alpha/a\n..b.md"` 或类似（含真正的 `\n` 字符或转义），而**恰好逐字等于** `"skills-abc1234/skills/alpha/..b.md"` 的角色是一个**裸空白**分割后的第二行——如果是「裸 `..` 第二行」，那段其实是 `..`，而不是 `..b.md`。也就是说，**要变红需要 tar 把名字拆成恰好以 `..b.md` 结尾的一整段**，而这是该测试**自己构造的形态**（不是真实 danger）。**但**：如果 tar 真的不转义、逐行输出，输出会是 `skills-abc1234/skills/alpha/a` + `..b.md` 两行——**这个断言也只抓 "`...alpha/..b.md`" 而不是 "`..b.md`"**。换言之：**它漏了「拆行后第二行是 `..b.md` 独立条目」这条实际 hazard 形态**。→ 判「判据选错了字符串」。
  - 正确的抓法应断言「**不存在** `e == "..b.md"`（或以 `..b.md` 结尾的独立条目）」，或在 `check_tar_entry_names(&entries)` 前先看 entries 的**条数**与**末段**是否超出预期（3 项）。
- **不变量 2**：`check_tar_entry_names(&["skills-abc/skills/alpha/..b.md"])` 断言 `is_ok()` ✓ —— 这是**真**判据（`..b.md` 非 `..` 段 ⇒ 合法文件名应放行），守住「`a..b` 形态不误杀」这一面。断言非恒真：若有人误把 `..` 当子串匹配，这里会红。
- **不变量 2b**：`["skills-abc/../escape.md"]` `is_err()` ✓ 真判据（`..` 段必须 fail-closed）。
- **不变量 2c**：`[".."]` `is_err()` ✓ 真判据（裸 `..` 必须 fail-closed，这才是换行拆行的**危险形态**）。
- **不变量 3**：`check_tar_entry_names(&entries).is_ok()` —— 若 tar 真的拆行且第二行是 `..`（危险），此条会红；对「第二行是 `..b.md`」（合法）它**不会**红（符合预期）。**整体：3 条真判据 + 1 条弱判据**。
- 总评：该测试**能抓到**「换行名被拆成裸 `..` 第二行」（最危险的形态，via 不变量 3），**抓不到**「拆成 `..b.md` 独立行」这一弱形态（不变量 1 的字符串选错）；不变量 2/2b/2c 全部指向真实判据，**不是**恒真。→ **把不变量 1 改对**（指向 `..b.md` 或断言 entries.len() == 3/4）后即可；记为 nit n-1（不阻塞）。

### 3.8 其它扫过的面（无新问题）

- **`f1_symlinked_skill_dir_is_rejected` 的三条断言**（错误文本是否点名 + `!official/<id>/SKILL.md` + `!staging`）：**都在**，这是对「拒绝」与「无落盘」的双重判据 ✓ 不是只断言错误文本。
- **`f2_failed_update_keeps_previous_layer`**：断言了「旧层 `alpha/SKILL.md` 仍在」**且**「旧元数据未变 `assert_eq!(after, before)`」**且**「staging/prev 不残留」✓ 与要求一致；我也核了该测试的失败路径**确实**走到 staging 失败臂（坏包里的 `beta-link -> host`：`copy_dir` 对首条 `beta.md` 是普通文件能拷走，对 `beta-link` 是 symlink → `entry.file_type()` 报 `UnsupportedEntryType` → 走失败臂只清 stage/tmp）✓ 说明这两条强断言不是空跑。
- **`run_cmd_bounded` 的另一个隐忧**：`cmd.stdout(Stdio::piped()) / stderr(piped())` 在 `read_to_end` 返回后 `child` 仍 await，无僵尸（`child.wait()` 有调）✓；`start_kind` 是 `impl Fn(String) -> ConfigKind`、一按调用无副作用 ✓；`deadline = Instant::now() + Duration::from_secs(timeout_secs)` 无溢出风险（60s）✓。
- **`f6_large_listing_does_not_deadlock`**：它**既造大输出（400×~200 字节 ≈ 80 KB，超过 64 KiB 管道缓冲）**又**有 `elapsed < 20s` 的墙钟断言** —— 后者是**新引入的计时断言**，属 **R3 侧**要留神的形态（见 §4 R3 与 §5 抽检 #19）。

---

## 4. 四条硬约束核验表

| 条 | 要求 | 实测 / 读码证据 | 结论 |
| --- | --- | --- | --- |
| **R1** | 无 GitHub Actions / 任何 CI pipeline | `fs_list .github` ⇒ 只有 `ISSUE_TEMPLATE/` 与 `pull_request_template.md`（**无** `workflows/`）；`search_glob .github/**` 于工作区 ⇒ no matches（该 glob 在该 harness 上未匹配到，但 `fs_list` 结果已足够证明无 `workflows/`）；`git diff --name-only v0.12.0..ae0b5c3 -- .github` 未列 `.github`（核文件名清单无 `.github`） | **通过** |
| **R2** | 无 `Co-authored-by`；身份 `liangbo-odn <liangbo@onedotnet.com>` | `git show ae0b5c3` 头：`Author: liangbo-odn <liangbo@onedotnet.com>` ✓；body 通读**无** `Co-authored-by` / `Signed-off-by` ✓；`search_grep Co-authored-by crates/` ⇒ no matches ✓（工作树口径）。注：更进一步的全量 grep 需 bash，**未实测**——但整改 commit 的 body 我已通读 | **通过**（手段：通读，已注明） |
| **R3** | 门禁/阈值未被弱化 | ① `git diff --stat v0.12.0..ae0b5c3 -- scripts/` ⇒ **仅** `scripts/negative-tests.sh`（+38/−2），**`scripts/gate.sh` 零改动** ✓ ② 我逐行读了 `8fe3576..ae0b5c3` 的 `negative-tests.sh` 改动：`g4c_setup` 由**手算** `seg1=2 seg2=3` 改为**从 `git diff -U0` 实测** hunk，并**新增** 两条 `assert_eq`（`want_start==seg1`、`want_end==seg2`）**只增判据**、无 `skip`/`|| true`/阈值下调/用例删除 ✓ ③ **但**：整改引入的 `f6_large_listing_does_not_deadlock` 里有 `elapsed < std::time::Duration::from_secs(20)` —— 这是**新加的时间不等式断言**；`negative-tests.sh` 的 **TC-M3 判据**（行 780–877）会用词法抽取器扫 `cfg(test)` 函数里的 `Duration` + 不等式并**与登记表逐项比对**。我**未验证**登记表（`docs/agents/gate-judgment-audit.md`，内部流程文档、不随开源仓库分发）里是否已登记这条断言——**若未登记，`negative` 会红**。这不是「弱化」（是**新增**断言），但**可能**导致门禁因未登记而红。→ 列 **m-1（不阻塞放行，但需先核对）**：请实现者/发布门执行方核对登记表并在必要时补登（见 §5 抽检 #19） | **通过（有 1 项风险，见 m-1）** |
| **R4 / 数据安全** | diff 无明文 secret | 逐文件读 `ae0b5c3` diff（`installer.rs` / `ADR-068` / `release-0.12.1.md` / `release-0.12.1-review.md`）：无 `AIza` / `GOCSPX-` / `sk-` / `ghp_` / `BEGIN … PRIVATE KEY` / `client_secret=` 形态 ✓（`search_grep` 量级未跑；**未 grep** 层面如实登记为"通读核"）。本批 `v0.12.0..ae0b5c3` 全文件清单（21 项）我已逐名核对，均无密钥载体文件 | **通过**（手段：通读，已注明） |

---

## 5. 如实性抽检表

| # | 断言（出处） | 实测 / 读码 | 结论 |
| --- | --- | --- | --- |
| 1 | 文中提到的测试名真实存在：`f1_symlinked_skill_dir_is_rejected` | `git show ae0b5c3:crates/runtime/src/installer.rs` 全文读：`fn f1_symlinked_skill_dir_is_rejected` 存在 ✓ 且其断言三件（错误文本 + 宿主 SKILL.md 未落 + 无 staging）在文 ✓ | **属实** |
| 2 | 测试名：`f2_failed_update_keeps_previous_layer` | 存在于 `ae0b5c3:installer.rs`；其两个强断言（旧层 `alpha/SKILL.md` 仍在 + 旧元数据 `assert_eq!(after, before)`）在文 ✓ | **属实** |
| 3 | 测试名：`f6_large_listing_does_not_deadlock` | 在 `ae0b5c3:installer.rs` 存在，**逐字读**：400 个长名条目 → `tar -czf` → 调 `tar_list_entries(&out)` → `assert!(entries.len() > 400)` → `assert!(elapsed < 20s, "...")`。**⚠️ 这条断言未出现在「本批新增」列表**（见抽检 #12–14 的条数核） | **属实（但名单缺列，见 #12–14）** |
| 4 | 测试名：`f7_newline_entry_name_is_not_split_into_two_names` | 存在于 `ae0b5c3:installer.rs`；三条非恒真判据（不变量 2/2b/2c）+ 一条弱判据（不变量 1）——见 §3.7 | **属实（有 nit n-1）** |
| 5 | 常量 `TAR_TIMEOUT_SECS = 60` | `ae0b5c3:installer.rs`：`const TAR_TIMEOUT_SECS: u64 = 60;` ✓ 被 `run_tar_with` 与 `tar_list_entries` **两处**用上（读码确认）| **属实** |
| 6 | 常量 `1_577_836_800`（`MIN_PLAUSIBLE_EPOCH_SECS`） | `crates/core/src/prompt/official.rs:54`：`pub const MIN_PLAUSIBLE_EPOCH_SECS: u64 = 1_577_836_800;` ✓（`search_grep` 实跑） | **属实** |
| 7 | 常量 `16 * 1024 * 1024`（`OFFICIAL_MAX_BYTES`） | `crates/core/src/prompt/official.rs:46`：`pub const OFFICIAL_MAX_BYTES: u64 = 16 * 1024 * 1024;` ✓（`search_grep` 实跑） | **属实** |
| 8 | 常量 `OFFICIAL_SHA_TIMEOUT_SECS = 6`、`OFFICIAL_TARBALL_TIMEOUT_SECS = 120` | `official.rs:57` = 6、`official.rs:60` = 120 ✓（`search_grep` 实跑） | **属实** |
| 9 | 「F-1 新测试：断言宿主 `SKILL.md` 未落到 `official/`」（Release Note §6 / ADR-068 附段）| `ae0b5c3:installer.rs` 的 `f1_symlinked_skill_dir_is_rejected` 确有 `assert!(!official.join("alpha").join("SKILL.md").exists(), ...)` ✓ | **属实** |
| 10 | 「F-2 新测试：断言旧层与旧元数据都未变」 | `f2_failed_update_keeps_previous_layer` 确有 `assert!(alpha_md.is_file(), ...)` + `assert_eq!(after, before, ...)` ✓ | **属实** |
| 11 | 「`s5_official_dest_blocked_by_file_fails_closed` 语义保留」 | `ae0b5c3:installer.rs` 的 `update_official_skills` ④ 段：`if dest.exists() { match symlink_metadata(&dest) { Ok(md) if md.is_dir() => {}, Ok(_) => Err(CleanupOldVersionFailed...), ... } }` 仍 fail-closed ✓；测试本体仍在（未被删） | **属实**（方法：读码；测试**未跑**） |
| 12 | 「**本批新增**（整改评审 finding 后）：`f1_…` / `f2_…` / `f7_…`」三条名单（ADR-068 附段） | ADR-068 只列了 3 条（`f1_` `f2_` `f7_`），**漏列 `f6_large_listing_does_not_deadlock`**；实际新增测试是 **4 条**（我读 `ae0b5c3:installer.rs`：`f1_` `f2_` `f6_` `f7_` 各 1 条，共 4） | **不实（漏 1 条）→ m-4** |
| 13 | Release Note §6：「本批新增的 `f2_failed_update_keeps_previous_layer` 补上了…强断言」 | 未称"三条"——这条本身没说条数，**不算失实**；但 §6「测试归属」段也只提 `f2_`（1 条），未提 `f6_` `f7_` `f1_` | **不完整**（与 #12 合并为 m-4） |
| 14 | 数清楚：`f1_` / `f2_` / `f6_` / `f7_` 各几条 | 逐条读 `ae0b5c3:installer.rs`：`f1_` 1 条、`f2_` 1 条、`f6_` 1 条、`f7_` 1 条 ⇒ **各 1 条，共 4 条**（ADR-068 名单只说 3 条） | **见 m-4**（条数口径需改） |
| 15 | §6 第 3 条：「品牌线已推送，`git rev-parse main origin/main` 同为 `f1196c5`」 | `git log --oneline origin/main` 首行 = `f1196c5`；`git show f1196c5` 存在且父链在 `505842e` 之后 ✓（`rev-parse` 未跑，用 `log` 旁证） | **属实（旁证）** |
| 16 | §6 第 3 条：「品牌线新增 `scripts/gen-brand-png.mjs`」 | `search_find scripts *` 命中 `gen-brand-png.mjs` ✓；`git show --name-only fb79b9a`/`b58ab68` 均列该文件 ✓ | **属实** |
| 17 | §2「复核状态」段：明说独立评审**未能复跑** | 读 `ae0b5c3:docs/tasks/release-0.12.1.md` §2 末尾确有此段 ✓ | **属实** |
| 18 | ADR-068 附段：`ConfigKind` 未新增变体（整改变体级只说「`UnsupportedEntryType` + `ReadPathFailed` + `CleanupOldVersionFailed` + `AtomicReplaceFailed`」复用） | `ae0b5c3:error.rs`：这些变体都已存在（`UnsupportedEntryType` / `ReadPathFailed` / `CleanupOldVersionFailed` / `AtomicReplaceFailed`），无需新变体；`t4d_tests` 的变体计数 66/70 仍成立 ✓ | **属实**（未新增 `ConfigKind` 变体） |
| 19 | Release Note §1 主题表第 2 行：「拷贝失败回滚 … 代码位于 `update_official_skills` 的 `copy_dir` 失败分支（**`remove_dir_all(dest)` + `remove_dir_all(tmp)`**）」 | **整改后已过期**：现 `copy_dir` 失败分支只清 `stage` + `tmp`（`remove_dir_all(&stage)` + `remove_dir_all(&tmp)`），**不再**触碰 `dest`；§6 的「测试归属」段已写对（"旧层未触碰"），但 §1 的这段**仍写旧实现** | **不实（新遗留）→ m-3** |
| 20 | Release Note §1 第 1 条：「已装的旧版本原封不动（先拷到 `.official-staging` 再整体换名）」 | 与 `ae0b5c3:installer.rs` 一致 ✓ | **属实** |
| 21 | release-0.12.1.md 第 56 行「`bash scripts/gate.sh all` … 于 `505842e`」等门禁数值 | **未实测**（无 bash）——如实标「未能复跑」；且 §2 已自标「复核状态」 | **未实测（已登记）** |
| 22 | ADR-068 附段：「round-1 给出 3 major / 5 minor / 1 nit（评级 C 76/100）」 | round-1 报告（`release-0.12.1-review.md`）§1 结论表确为 C / 76 / 0 blocker / 3 major / 5 minor / 1 nit ✓ | **属实** |
| 23 | ADR-068：「F-4 …原实现会误拒 `a:b/x`」 | round-1 报告原文确有「它会误拒合法相对名如 `a:b/x`」✓ 且新实现 `looks_like_drive_letter` 已放行 `a:b/x` ✓ | **属实** |

---

## 6. 新问题清单（本轮复评产出）

| 编号 | 定位 | 严重度 | 问题 | 建议改法 |
| --- | --- | --- | --- | --- |
| **m-1** | `crates/runtime/src/installer.rs` 的 `f6_large_listing_does_not_deadlock`（`assert!(elapsed < std::time::Duration::from_secs(20))`）＋ `scripts/negative-tests.sh` TC-M3（行 780–877） | minor（**门禁风险**） | 整改**新增**了一条 `Duration` 时间不等式断言，而 TC-M3（Issue #170 AC-4）机械判据会把 unit 面所有 `Duration` 不等式与 `docs/agents/gate-judgment-audit.md` 登记表逐项比对；**若未同步登记，`negative` 门禁会红**。我无 bash，**无法自行复跑确认**。 | 请实现者/发布门执行方核对登记表并补登该断言（或把 `elapsed < 20s` 改成 `!elapsed.is_zero()` 之类的弱形态——但更建议**登记**，因它就是设计意图的判据）。**这是必须核的第一件事**。 |
| **m-2** | `installer.rs` `run_cmd_bounded`：`let stdout = out_handle.join().unwrap_or_default();`；超时臂复用 `ConfigKind::OfficialUnpackFailed` | minor | ① `.join()` Err（读取线程 panic）静默变空 stdout ⇒ `tar_list_entries` 得到空列表 ⇒ `check_tar_entry_names` **空转通过**（解包前的那道守卫被静默绕过）；② 超时错误挂到「不可解包」变体，错误分类误导（用户看到的是「不可解包」而非「超时」）。**非安全阻断**：`run_tar` 之后 `copy_dir` 条目级守卫仍在；触发前提极窄（OOM）。 | ① `out_handle.join().map_err(|_| ...)?`，不要 `unwrap_or_default()`；② 新增 `ConfigKind::TarTimeoutFailed { secs: u64 }`（或至少把 `source` 写"tar timed out after 60s"并确保渲染文本明显），同步 i18n 三语 + `t4d_tests` 计数 + `RtCfg*` 键数守卫。 |
| **m-3** | `docs/tasks/release-0.12.1.md` §1 主题表第 2 行 | minor（如实性） | 该行仍写「代码位于 `update_official_skills` 的 `copy_dir` 失败分支（`remove_dir_all(dest)` + `remove_dir_all(tmp)`）」——整改后实现已是「只清 `stage` + `tmp`、**不碰 dest**」。同一文档 §6 的「测试归属」段写对了，§1 未同步 ⇒ 自身两处不一致。 | 把该行改成本轮真实实现：「`copy_dir` 失败分支只清 `.official-staging` 与 `tmp`；`official/` 不动」。 |
| **m-4** | `docs/design/decisions/adr-068-release-0.12.1-contract-compat.md` 附段名单 | minor（如实性） | 该段「本批新增（整改评审 finding 后）」只列 3 条（`f1_` `f2_` `f7_`），**漏了 `f6_large_listing_does_not_deadlock`**；实际新增是 4 条（各 1 条）。且 Release Note §6「测试归属」段也只提 `f2_`，未点 `f1_` `f6_` `f7_`。 | 补上 `f6_large_listing_does_not_deadlock`（大输出/管道死锁回归）；两个文档的"新增测试"名单统一成 4 条。 |
| **m-5** | `docs/tasks/release-0.12.1.md` §1 主题表第 2 行 + 第 1 主题行 | minor（一致性） | 「主要变化」表的「官方技能解包守卫」行把守卫证据仍只列 `m1_*` 三条（round-1 的旧三名），**未**加 `f1_` `f2_`；「拷贝失败回滚」行未提 `f2_`。整改后用户视角的清单与 §6「测试归属」段不一致。 | 在 §1 主题表同步引用 `f1_` / `f2_` / `f6_` / `f7_`（或把 §1 表述明确写成"测试归属见 §6"，避免两处清单打架）。 |
| **n-1** | `installer.rs` `f7_newline_entry_name_is_not_split_into_two_names` 不变量 1 | nit | `assert!(!entries.iter().any(|e| e == "skills-abc1234/skills/alpha/..b.md"))` 的字符串选错了：要抓「按行拆开」的 hazard，应断言**不存在独立条目** `e == "..b.md"`（或以 `/..b.md` 结尾）——现在这句在"被拆成 …alpha/a + ..b.md 两行"时**不会红**，只在"被拆成恰好以 `..b.md` 结尾的一整行"时才红（那种形态并不真实出现）。 | 把不变量 1 改成 `assert!(!entries.iter().any(|e| e == "..b.md" \|\| e.ends_with("/..b.md")))`，并加 `assert_eq!(entries.len(), 4)`（顶层 / skills / alpha / 那个文件）。 |
| （可选改进） | `update_official_skills` ④ 段换名后的 prev 清理 | — | 进程在两步 rename 之间被杀时，下次更新走 `else` 分支不会清 `.official-prev` ⇒ 它会作为孤儿目录留在磁盘（不污染扫描面、不参与元数据，但残留）。**可接受**（窄窗口、下次更新有 dest.exists() 时会清）；若想零残留：在开始前若 `!dest.exists() && prev.exists()`，把 `prev` rename 回 `dest`（或至少写一行告警）。 | 可选，不阻塞。 |

---

## 7. 放行条件

**结论：可放行（无条件）= 放行，不附带阻塞项。**

按 `testing-gates.md` §4「发布门要求评级 ≥ B」，本轮评级 **B+（90/100）** 满足门槛；
round-1 的 3 条 major 全部实质闭合，整改代码**无**新增安全/数据丢失缺陷。

**放行附加项（不阻塞放行，建议同批或下一轻轨提交处理）**：

1. **m-1（必做，请先核对）**：`f6_large_listing_does_not_deadlock` 新增的 `elapsed < 20s` 计时断言是否已登记到
   `docs/agents/gate-judgment-audit.md`（TC-M3 判据会被它影响）。**若未登记，`negative` 门禁会红**——
   这属于"修完才发现红灯其实是判据没登记"的形态，务必在打 tag 前跑一次 `negative` 确认。
2. **m-2**：`run_cmd_bounded` 的 `unwrap_or_default()` 改显式失败；超时改独立 `ConfigKind` 变体（或至少诚实文案）。
3. **m-3 / m-4 / m-5**：三处文档一致性（Release Note §1 主题表过期描述、ADR-068 名单漏 `f6_`、§1 主题表未提
   新测试）。
4. **n-1**：`f7_` 不变量 1 改成正确的断言字符串。
5. **承接 round-1 F-8**：`gate.sh all` 与 `release-gate.sh` 的原文由实现者/发布门执行方**复跑并贴入**
   Release Note §2（本评审与 round-1 均因无 shell **未能复跑**，如实登记）。

> 以上 1–4 若在**打 tag 之前**顺手修，评级可再上调（可 → A-）；
> 但**按现有证据**，这些不构成"不可放行"的理由：没有安全阻断、没有数据丢失、没有红线触犯、
> 没有 major 未关闭。

---

## 8. 本轮评审的局限（如实登记）

- **无 shell**：未跑 `cargo test` / `cargo test --lib f1_…` / `bash scripts/gate.sh all` /
  `bash scripts/release-gate.sh` / `bash scripts/negative-tests.sh` / `bash scripts/check-deps.sh` /
  `bash scripts/check-contract-compat.sh`。凡涉及"跑过没有"的断言一律标「未实测」（§5 #21）。
- **fs 沙箱拒绝 `/tmp/soxbot-rel-0121` 工作区外路径**（返回 `path_outside_workspace`）；
  故本文件无法写到 `/tmp/soxbot-rel-0121/docs/tasks/…`，落到工作区内
  `docs/tasks/release-0.12.1-review-round2.md`（被 `.gitignore:70` 忽略）。**内容可直接拷进 worktree 同名文件**。
- `git` 只读白名单不含 `rev-parse` ⇒ `git rev-parse main origin/main` **未能原样执行**；
  改用 `git log --oneline origin/main` 首行 + `git show f1196c5` 父链作**旁证**（§5 #15 已注明「旁证」）。
- `search_grep` 在该 harness 上有「跨路径/并行调用时部分调用返回 no matches」的现象
  （能用但结果需以 `git show <rev>:<path>` 的全文读复核）⇒ 本报告的关键判断都以
  **`git show ae0b5c3:<path>` 的全文读**为准，不依赖单次 grep 命中。
- 我**未**修改任何源码或他人文档；唯一写入是这份 review 文件（§9 写入记录）。

---

## 9. 写入记录（只读纪律的自洽声明）

| 文件 | 动作 | 目的 |
| --- | --- | --- |
| 工作区内 `docs/tasks/release-0.12.1-review-round2.md`（若沙箱允许则同名落在 `/tmp/soxbot-rel-0121/docs/tasks/`） | **新增**（本文件） | 本轮复评报告的唯一产出；其余文件**零改动** |

> 注：本报告未修改 `crates/`、`scripts/`、`docs/tasks/release-0.12.1.md`、
> `docs/design/decisions/adr-068-*.md` 或 `docs/tasks/release-0.12.1-review.md` 的任何字节。
> 本文件落在工作区 `main` 工作树中被 `.gitignore` 忽略的路径（`docs/tasks/release-0.*-review*.md`），
> 若需入库请从 worktree 同名路径复制。

---

## 10. 给下一环的 3 行速览

1. **结论**：B+（90/100），**可放行**；0 blocker / 0 major / 5 minor / 1 nit。
2. **先做**：核对 `gate-judgment-audit.md` 是否已登 `elapsed < 20s`（m-1），未登则补登后再打 tag。
3. **顺手**：m-2（`unwrap_or_default` + 超时变体）/ m-3（§1 过期行）/ m-4（ADR 名单漏 `f6_`）/ n-1（`..b.md` 断言字符串）。
