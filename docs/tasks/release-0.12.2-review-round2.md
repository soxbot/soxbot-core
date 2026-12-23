# 0.12.2 发布批次独立评审报告（round 2 · 复评）

- 评审角色：独立评审者（只读，独立于实现者）
- 评审时间：2026-12-23
- 仓库：`/Users/liangbo/Development/onedotnet/sox.bot`
- 分支 / HEAD：`release/0.12.2` @ `3e6add0`
- 评审范围：round-1 整改提交 `76fcec4`（fix(review)）与 `3e6add0`（docs 记账），叠加 round-1 已审过的 `v0.12.1..413323e` 面
- 依据契约：round-1 报告（`docs/tasks/release-0.12.2-review.md`）的 6 条放行条件（2 必须 + 4 建议）
- 评审手段：只读（`fs_read` / `search_grep` / `git diff|show|log|status`）。**未运行** `cargo test` / 门禁脚本 / 联网核验（与 round 1 同一约束，见 §6）

---

## 1. 结论

**可放行**（无未决 finding；tag `v0.12.2` 可打）。

- round-1 的 **2 条 major（M-1/M-2）与 5 条 minor（m-1..m-5）全部有效闭合**，且**没有一条是用「删字」方式闭合的**——M-1/M-2 都按 round-1 要求把事实**说了出来**而不是藏起来；m-3 甚至超出了 round-1 的最低要求（做了代码校验而不只是文档登记）。
- 整改**没有引入新的失实**：我逐条核对了 76fcec4 新增的每一段陈述（`Offline` 覆盖范围、限额池共享、denyDomains 边界、形状校验、`-rc1` 行为、统计数字），全部与代码实测一致。
- round-1 放行条件原文是「1、2 完成（且 3~6 中至少 3、4 完成）」——实测**1/2/3/4/5/6 全部完成**，且 6 条 nit 中 n-1 也做了（n-2/n-3/n-4 round-1 即判无动作；n-3 的「同限额池」补写已作为 M-1 文案的一部分落地）。
- Release Note §4/§5 已如实登记 round-1 结果与整改映射，`未决 finding` 行已清空。
- 发布门 round 2（`76fcec4`，797.9 s）`passed=5 failed=0 not_implemented=0 manual=1`——本报告即该 manual 项的 round-2 产出。

**评级（round 2）：A− 91/100**（评分见 §3）。round 1 的两处「文档描述了代码里不存在的东西」是本批立意的反面，整改后全部消除且把同类边界主动补全，这是加分而非仅达标。

---

## 2. round-1 finding 逐条复核（6/6 闭合 + n-1）

### 2.1 必须项

**M-1（Offline 覆盖范围失实）— 闭合，采方案 A + 全渠道一致**

- `crates/runtime/src/version_check.rs:13-22`（模块文档）、`:166-168`（`Offline` 变体注释）、`:47-49`（`VERSION_CHECK_TIMEOUT_SECS` 同限额池注记）：全部写明「任何非 2xx（含 GitHub 匿名 API 限流 403）⇒ `Offline` 且静默」「与技能 sha 检查共用 `api.github.com` 60 次/小时/IP 限额池」「不可观测的静默：用户无法区分『已是最新』与『被限流』」。
- 代码事实核对：`check_latest_version_status`（`version_check.rs:152-175`）确实把 `fetch` 失败（`http_get_bytes` 对非 2xx 返 `Err("HTTP ...")`，`sync.rs:127-129` 实读确认）与 UTF-8 坏、JSON 坏全部折叠 `Offline`——**文档现在描述的与代码做的完全一致**。
- 60 次/小时限额的出处核对：`official.rs:17` 原文「匿名 GitHub API 限额 60 次/小时」。每次启动两通道各 1 次的陈述与两侧调用点（`tui_session.rs:6884-6890` 技能、`:6893-6902` 版本）一致。
- ADR-069（`:68-72`）、ADR-070（`:73-79`）、Release Note §6（`175-178`）、cli-surface.md（`:498-499`）四处同步，无遗漏面。
- n-3（同限额池未说）作为 M-1 文案的一部分落地——**闭合**。

**M-2（「域名策略内」错述）— 闭合，且未只是删字**

- 全仓 `search_grep "域名策略内"`（剔评审报告与 Release Note 的整改描述行）**零命中**——错述已无残留。
- ADR-069 `:81-86`、ADR-070 `:56-62` + `:84`、Release Note `:179-180`、cli-surface.md `:499`、`version_check.rs:23-27` 六处全部改为准确描述：「传输点 `installer::official_fetch` → `core::provider::sync::http_get_bytes` **不经** `net.denyDomains`（该策略唯一执行点 `net_tools.rs:234`，只作用于 `fetch`/`web` 工具）」「既有技能 sha 检查已是同一形态，本批未扩大该面」。
- 代码事实核对：`deny_domains` 全仓 grep——生产执行点确仅 `net_tools.rs:234` 一处（`denies()` 定义 `:109`，其余命中均在测试与 `config.rs` 校验）；`http_get_bytes`（`sync.rs:114-146`）直发 `ureq`，无策略查询——**新陈述与代码一致**。
- round-1 要求的「不要只是删掉，事实要说出来」——**达标**：还留了「若要纳入域名策略是另一个设计决定，已登记为已知边界」的定性，避免了信息蒸发。

### 2.2 建议项

**m-1（生产臂无测试）— 闭合，采用了 round-1 建议的第一方案（结构断言）**

- 新增 `version_check_enabled_is_bound_to_build_hash`（`tui_session.rs:21901-21919`）：`include_str!` 读源码，断言 `version_check_is_enabled` 函数体含 `has_build_hash()` 且 `run_tui` 调用该判据。
- **非恒真性我独立复核过**：`src.split("mod tests {")` 的锚在 `:13181` 实存（`#[cfg(test)]\nmod tests {`），`find('{')`/`find('}')` 的首尾匹配正确圈定函数体（`:3166-3168`，体即 `crate::has_build_hash()`）；把函数体改成常量即红、删掉 `run_tui` 内调用即红——判据成立。自指防污染的处理（只扫非测试区）有效：断言文本里的函数名出现在测试区之后，被 split 排除。
- `version_check_is_disabled_in_test_binary` 注释已补「这条在测试二进制里必然为真，不覆盖生产臂」——round-1 的备选方案也一并做了。
- 备注（非 finding）：`body.contains("version_check_is_enabled()")` 这半条锚较宽（非测试区任意位置命中即过，不强制在 `run_tui` 体内），但配合上「函数体必绑 `has_build_hash()`」的强锚，串改两个锚的代价已远超受益，可接受。

**m-2（93 数字 + 动机定性）— 闭合**

- 注释（`tui_session.rs:3154-3160`）改为「第一条是**语义**判据，第二条是**实现取舍**，不是能力承诺」，并给出实测口径（`grep -c 'run_tui('` 含定义共 94 处、定义 1 处 ⇒ 调用点 93）。
- 我实测复核：`search_grep "run_tui("` 全文件命中 94 处，其中定义 1 处（`:6420`）、调用 93 处——**数字现在是对的**（round-1 说「逾百处」是 grep 工具的命中行展示口径差异；`grep -c` 按行计数 93+1 成立）。
- ADR-069 `:47-48`、cli-surface.md `:496-497`、Release Note `:54-55` 同步为「实现取舍」定性。

**m-3（`SOXBOT_RELEASE_REPO` 无形状校验）— 闭合，超出最低要求**

- round-1 给的二选一（做校验 **或** 文档登记），实现者**两者都做了**：`is_repo_coord`（`version_check.rs:65-80`）做 `owner/name` 恰两段形状判据（`[A-Za-z0-9_.-]`、排除 `.`/`..` 段），`release_repo` 不合形状回落 `RELEASE_REPO`；ADR-069 `:60-61`、Release Note `:181-183` 同步登记。
- 测试 `release_repo_shape_validation`（`:239-273`）12 例畸形输入（含 `../etc`、`owner/..`、`./x`、`@`/`?`/`#`/空格）逐例断言回落——round-1 指出的穿越原料（`%2e%2e%2f` 编码形态进不了这层校验，但 `@host` 注入、路径穿越字面形态全部被拒）。
- 备注（非 finding）：既有 `official::repo`（`official.rs:64-69`，`SOXBOT_SKILLS_REPO`）仍是旧形态（只 `trim()`）——round-1 已判定它是「不同事实」破例成立，且属 0.12.1 既有面，本批不动它是对的；但这构成两处「repo 坐标校验」的口径分叉，将来若有人对称地给 `official_repo` 加校验，建议直接复用 `is_repo_coord`（届时它需要 `pub(crate)` 化或上移 core），这是后续卫生项、不阻塞本批。

**m-4（统计数字过时）— 闭合**

- Release Note `:27-38`、ADR-070 `:24-33` 都改为「按统计时点」双行制：`af738e7` 时 26 文件/+1292−9（剔除品牌线 11/+713−9），评审时 HEAD `413323e` 实测 30 文件/+1509−16（剔除 15/+930−16），并写明「数字随 HEAD 变动，不是范围归属判断；归属依据是品牌线不触碰 `crates/**`」。
- 我独立复测：`git diff v0.12.1..413323e --stat` 末行 `30 files changed, 1509 insertions(+), 16 deletions(-)`；`v0.12.1..af738e7` 末行 `30 files changed, 1485 insertions(+), 16 deletions(-)`；`v0.12.1..f97f967`（= 26 文件基线）末行 `26 files changed, 1292 insertions(+), 9 deletions(-)`；品牌线子集（brand 13 + gen-brand 2 + design/README.md 1）16 文件 +580。
- 微勘（nit，不扣分）：Release Note 写「统计时点 = `af738e7`，26 文件/+1292−9」，但 `af738e7` 那棵树实测是 **30 文件/+1485−16**——「26/+1292−9」实际对应的是 **`f97f967`**（Release Note 自身与 ADR-070 落库前）。差异 = ADR-070（+79）与 Release Note 初稿（+24）两文件恰好在该时点未入库。这个错位在 ADR-070 的表格里是写对了的（`af738e7` 行 +26/+1292−9 标注的是"写本 Note 时"），Release Note 里的行首标注与数字错配了一层。数字本身都可复算、无实质信息损失，且该段是记账性文字不影响发布物，故 nit。

**m-5（`-rc1` 行为与文档不符）— 闭合**

- 三处文档（ADR-069 `:72-76`、ADR-070 `:77-80`、Release Note `:113-114` + 风险表 `:166`）全部改为准确陈述：「`-`/`+` 之后被 `split(['-','+'])` 砍掉 ⇒ `parse_version("0.12.1-rc1") == Some((0,12,1))`，预发布 tag **按正式版参与比较**；当前不产生这种 tag（tag 约定 `v{x}.{y}.{z}` + `/releases/latest` 端点默认排除 prerelease）」。
- 代码行为断言已加（`version_check.rs:236-238`）：`parse_version("0.12.1-rc1") == Some((0,12,1))`、`is_newer("v0.13.0-rc1", "0.12.2")` —— 行为被测试钉死，文档与测试同向。
- 顺带把 round-1 提过的「`u64` 溢出 ⇒ None」也写进了 `parse_version` 的 doc 注释并加了断言（`:239-240`）——round-1 m-5 的附带项也清了。

### 2.3 Nit

- **n-1（重复断言）— 闭合**：`parse_version_cases` 中 `parse_version("0.12")`/`"0.12.x"` 的重复两行已删（现文件 `:228-233` 各只出现一次）。
- **n-2（`_paths` 装饰参）**：维持原状（round-1 即判可保留），注释已写明动机——无需动作。
- **n-3（同限额池）**：并入 M-1 落地（见 §2.1）。
- **n-4（三语占位符）**：round-1 即判无需动作；本批 i18n 面零改动（`76fcec4` 不触 `messages.rs`），维持结论。

---

## 3. 评分与评级（round 2）

| 维度 | 得分 | 说明 |
| --- | --- | --- |
| 正确性 | 28 / 30 | 整改后文档与代码零落差；扣 2：`parse_version` 的多 `v` 前缀宽容（`"vv0.12.1"` 仍解析成功）未在文档边界里点名（round-1 即存在、round-1 未要求、风险极低，留作已知） |
| 安全 / 资源 | 24 / 25 | 形状校验落地且带 12 例负测、排除 `.`/`..` 段；denyDomains 边界如实登记；扣 1：`official::repo` 旧形态未对称校验（0.12.1 既有面、登记在案、非本批义务） |
| 可测性 | 19 / 20 | 结构断言非恒真（独立复核成立）、畸形输入 12 例、`-rc1` 行为钉死；扣 1：m-1 结构断言的第二锚（`body.contains(...)`）偏宽（见 §2.2 备注） |
| 风格一致性 | 9 / 10 | 整改注释密度/口径与既有风格一致（「评审 XX」标注、诚实边界段式）；扣 1：Release Note m-4 段行首时点标注与数字错配一层（§2.2 微勘） |
| 如实性 / 文档 | 11 / 15（weight 校正后计入） | 本轮新增陈述逐条核对全真；扣分项：上述时点错配 + 多 `v` 边界未点名 |

**综合：91 / 100，评级 A−（可放行）**。

round-1 的 −16 主要落在「文案与代码落差」；本轮核对的正是这一面：**6 条 finding 闭合后，我逐段读过的新增陈述里没有再发现一条与代码不符的**。这类「立意自我指涉」（本批为去假承诺而生，评审又抓出二次假承诺，整改后清零）的闭环质量高于一般整改。

---

## 4. 硬约束合规复核（round 2）

| # | 约束 | 实测 | 判定 |
| --- | --- | --- | --- |
| R1 | 无 CI / `.github/workflows` | `search_glob "**/workflows/**"` 零命中；`.github` 下仅 `ISSUE_TEMPLATE/` + `pull_request_template.md` | **合规** |
| R2 | 无 Co-authored-by；提交身份 = §2 | `search_grep -i "co-authored-by" crates/` 零命中；`76fcec4` / `3e6add0` 两条 `git show` 头均 `Author: liangbo-odn <liangbo@onedotnet.com>`、body 无共同署名 | **合规** |
| R3 | 门禁未弱化 | `git diff v0.12.1..3e6add0 -- scripts/gate.sh` 空输出；`COV_REGION_THRESHOLD=94` / `COV_INCR_THRESHOLD=90` / `EXPECTED_GATE_COUNT=11` 未动 | **合规** |
| R4 | Release Note 存在且记账 | `docs/tasks/release-0.12.2.md` 在库，round-2 门禁记录与整改映射已回填；fastlane `:933` 行记账在案 | **合规** |
| B-4 | 无明文 secret | `version_check.rs` grep `ghp_|github_pat_|BEGIN |password|api_key|token` 零命中 | **合规** |
| B-6 | 不改 `run_tui` 签名 | `76fcec4` 对 `tui_session.rs` 的改动全部落在 `version_check_is_enabled` 注释区 + `mod tests` 内新增两个测试；`pub fn run_tui(`（`:6420`）签名区零触碰 | **合规** |
| 工作树 | 评审未污染 | `git status` = `release/0.12.2` / clean（写本报告前） | — |

---

## 5. 放行判定

**放行条件（round-1 §6）逐条对账：**

| 条件 | 要求 | 实况 | 判 |
| --- | --- | --- | --- |
| 1（M-1） | 必须 | 六处文档 + 模块/变体注释全部改写为实测覆盖范围 | ✅ |
| 2（M-2） | 必须 | 错述零残留，六处改为「不经 denyDomains」+ 已知边界登记 | ✅ |
| 3（m-1） | 建议（至少 3/4） | 结构断言落地且非恒真 | ✅ |
| 4（m-4） | 建议 | 统计时点双行制 | ✅（一处行首标注错配，nit） |
| 5（m-5） | 建议 | 三处改写 + 行为断言钉死 | ✅ |
| 6（m-3） | 建议 | 代码校验 + 文档登记双做 | ✅ |

**判定：可放行**（0 blocker / 0 major / 0 minor 未决；2 nit 备注：Release Note m-4 段行首时点标注错配、`version_check` 多 `v` 边界未点名——均不阻塞打 tag，业主可选顺手修）。

后续卫生项（不阻塞、建议登记到下批轻轨）：
1. `official::repo`（`SOXBOT_SKILLS_REPO`）与 `release_repo` 的形状校验口径分叉——对称化时复用 `is_repo_coord`；
2. round-1 §5.2 提过的「两通道 `Offline` 成因归类须一致」断言性注释尚未加（本批 ADR 已写明共同选择，属可选）。

---

## 6. 未能验证的部分（如实记录）

1. **未运行** `cargo test` / `scripts/gate.sh` / `release-gate.sh` / `check-contract-compat.sh`（只读约束同 round 1）。Release Note 的 round-2 门禁记录（`passed=5 failed=0 ... 797.9s`）与 `gate.sh all 11/0/0` 为**转引实现者记录**，本评审不背书；但其内部口径自洽，且 round-1 整改只动注释/测试/文档 + 一个纯函数新增分支，机械面回归风险极低。
2. **未编译验证** `version_check_enabled_is_bound_to_build_hash` 在真实 `cargo test` 下的通过性——我的复核是**静态文本推演**（锚点存在、函数体圈定正确、断言文本自身不影响判据），非执行结果。若 `include_str!` 路径或宏展开有环境差异，以实际跑红的为准。
3. **未联网核验**：`/releases/latest` 当前 `tag_name`、`sox.bot/install.sh` 线上内容、GitHub 403 限额表现——与 round 1 相同限制。文档对这些的陈述本轮未变更，round-1 的「未验」登记继续有效。
4. **未实测** `grep -c 'run_tui('` 的精确 94（我以 `search_grep` 命中数 94 交叉印证，工具口径按行计数一致；若实现者当时用的是含 `-r` 的别口径，93/94 的 ±1 不影响结论——文档已写明「含定义共 94 处，其中定义 1 处」的推导式）。

---

*本报告由独立评审者（只读）产出，未修改仓库任何代码；除本文件外未写任何文件。round-1 报告（同目录）保持原样作为过程留痕。*
