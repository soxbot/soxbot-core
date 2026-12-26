# release-0.12.4 评审 · Round 4（只读核实 · 闭合确认）

- 仓库：`/Users/liangbo/Development/onedotnet/sox.bot`
- 分支：`release/0.12.4`；HEAD：`3445b0f`
- 性质：只读核实。未跑 `cargo test` / `gate.sh` / `negative-tests.sh` / `release-gate.sh`；
  未委派子代理；未改任何文件（除本报告）。
- 核实范围：round 3 评审（`docs/tasks/release-0.12.4-review-round3.md`）提出的 N1/N2/N3
  在 `d0f9aba` 与 `3445b0f` 两笔提交后的闭合情况 + 两件事实性核查（发布门 round 7/8 叙述、
  `3445b0f` 是否纯文档）。

## 1. 结论

**可放行但有 3 条不阻塞项**

N1 / N2 / N3 三点**全部闭合**（3/3，逐条带 `文件:行号` 证据）；发布门 round 7/8 的叙述与
`git log`、留盘失败现场自洽，未见夸大或自相矛盾；`3445b0f` 确为纯文档提交。
新发现 3 条均为**文档口径不一致 / 提交信息拼写**，不涉及代码、不涉及门禁、不阻塞发布。

## 2. N1 / N2 / N3 逐条

### N1 —— **闭合**

**① 测试已持全局锁**

- 测试函数：`crates/cli/src/tui_session.rs:20969` `fn d_wired_arms_dispatch_sweep() {`
- **锁行**：`crates/cli/src/tui_session.rs:20974` `let _g = crate::tui_style::test_lock_globals();`
  （位于函数体首部，注释 `:20970-20973` 明写理由与「round 3 评审 N1：R2-F2 整改漏项」出处）
- 锁获取位置有效性：`crates/cli/src/tui_style.rs:70` `pub(crate) fn test_lock_globals() -> GlobalLockGuard`
  —— 同 crate 内可见，`let _g` 绑定到函数结束（下一个 `fn` 在 `:21083`）⇒ 覆盖整段断言。
- 断言确为 zh-only i18n 文案（该测试确实需要锁）：`:21056 "── 状态 ──"`、`:21057 "消息：1 条"`、
  `:21061 "无助手回复可复制"`、`:21064 "正在压缩上下文"`。

**② ADR-093 §3b 已补记该测试名 + 已写明「非穷尽 / 读类拦不住」**

- `docs/design/decisions/adr-093-i18n-asserting-tests-must-hold-global-lock.md:90` 起为
  「**round 3 评审 N1 补记（2026-12-25）**」，`:91` 点名
  `d_wired_arms_dispatch_sweep`（`crates/cli/src/tui_session.rs`，断言 `无助手回复可复制`、
  `正在压缩上下文`、`状态`头、`消息：1 条` 等 zh-only 文案），`:93-94` 记「已补锁…
  故 **实补 35 条**、本节原列 34 条 + 本条 = 35」。
- 「不是穷尽声明」：`adr-093:87-88`「**措辞更正**：『11 条』是当时的**人工抽样**，不是判据的
  全量结果；本轮补后**仍不声称穷尽**…真正的闭合靠 §5 的机械守卫」（位于 §3b 段内）。
- 「读类测试的漏锁机械上拦不住」：`adr-093:105-108`（§5 边界）「现有守卫
  `tui_style::lang_writers_hold_lock` 只检查**写** `set_lang` 的测试是否持锁；它**不检查读**
  （断言 i18n 文案）的测试…**仍无机械守卫**」。
- Release Note 侧对应登记：`docs/tasks/release-0.12.4.md:316`（§4d N1 行，标「**已修**（`d0f9aba`）」，
  并引用「§3b 是**按判据扫出的清单**，不是穷尽声明；`读`类测试的漏锁在机械上拦不住（见 §5 边界）」）。

> 精确性注记（不影响闭合判定）：Release Note `:316` 那句引号内措辞是**概括**而非 ADR-093 逐字原文
> （ADR 内的等价表述分别在 `:87-88` 与 `:105-108`）。语义一致、且给了「见 §5 边界」的指向。

### N2 —— **闭合**

- `docs/tasks/release-0.12.4.md:305`（§4c，R2-F5 行整改列末尾）已补：
  「（**随后由 `47f1599` / `5a569f9` 推进到 round 6** —— 见状态行与 §7 现文）」
  —— 既保留了「当时事实」（状态行改 round 5），又标出后续推进，不再与状态行打架。
- `docs/tasks/release-0.12.4.md:317`（§4d，N2 行处置）已明写：
  「保留当时事实；现文状态行/§7 已再推进到 **round 8**（见 §3）」。
- 与现文一致：状态行 `:3`「发布门 round 8 通过（`d0f9aba`）」；§7 首项 `:380`
  「发布门 `failed=0`（**round 8**，`d0f9aba`…）」。
- 且 `47f1599`（round 6 记录）/`5a569f9`（§7 引 round 6）两笔提交确实存在并早于 round 7/8
  （`git log --oneline` 顺序：`47f1599` → `5a569f9` → `6a7caf8` → `3445b0f`…）⇒ 叙述可核。

### N3 —— **闭合（形式）**，但表内 round 1 结论有误 → 见 §4 新发现 1

- `docs/tasks/release-0.12.4.md:325` 起 §5「评分与评级」，`:326-332` 为**三轮评级表**：

  | 轮次 | 报告 | 结论 | 得分 | finding |
  | --- | --- | --- | --- | --- |
  | round 1 | `docs/tasks/release-0.12.4-review.md` | 需修改 | **B 86/100** | F1–F7（2 中 / 4 低 / 1 极低），无 blocker |
  | round 2 | `docs/tasks/release-0.12.4-review-round2.md` | 需修改 | **B 84/100** | R2-F1..R2-F7，无 blocker |
  | round 3 | `docs/tasks/release-0.12.4-review-round3.md` | **可放行** | 未给分 | 7/7 整改项闭合 + N1/N2/N3 三条不阻塞项 |

- **`docs/tasks/release-0.12.4.md:334`**：「**最终评级：可放行（round 3）**」—— 明写，符合 N3 要求。
- 扣分台账已按轮次分列（`:337-350`）。

## 3. 发布门叙述一致性核查结果

**结论：自洽，未见自相矛盾或夸大。**

| 核查项 | 文中陈述 | 实测证据 | 判定 |
| --- | --- | --- | --- |
| 当前记录的发布门 | `:3` + `:252-266`：**round 8 通过（`d0f9aba`）** | `git rev-parse`/`git log -12`：HEAD `3445b0f`，其父 `d0f9aba`；round 8「于 `d0f9aba`」 | 一致 |
| round 7 也挂在同一提交 | `:224`「**round 7**（2026-12-26，于 `d0f9aba`，**未通过**…）」 | 同上；`d0f9aba..3445b0f` 只改 1 个 md（见下）⇒ round 7→8 之间无代码/门禁树变化 | 一致 |
| round 7 失败原因 | `:239-244`：`TC-AC3-2` 的 **BEFORE** 快照里 `unit` 偶发红（`passed=8 failed=1 not_implemented=3`），红项 `m3s3_wait_peer_no_run_returns_immediately` 报 `Connection refused (os error 61)` | 即场留痕目录 `target/neg-failures/20261226-091920-97666/`（mtime `Dec 26 09:24`）：`tc-ac3-2-before.log:6558 GATE SUMMARY  passed=8 failed=1 not_implemented=3`；`:2673 test intercom::m3s3_wait_tests::m3s3_wait_peer_no_run_returns_immediately ... FAILED`；panic 在 `crates/runtime/src/intercom.rs:1860`；`ECONNREFUSED` 见于 `tc-ac3-2-before.log` | 一致，且数字与文档**逐字吻合** |
| 测试存在性 | 红项测试名 | `crates/runtime/src/intercom.rs:1832 fn m3s3_wait_peer_no_run_returns_immediately()` | 一致 |
| 「既有 flake」定性 | `:245-248` 引 `fastlane.md` 历史登记 | `docs/tasks/fastlane.md:919`、`:924` 确有 `intercom::m3s3_wait_peer_*` 偶发失败的既有登记 | 一致（非新引入的说法有据） |
| 「未放宽任何判据、以零代码改动重跑通过」 | `:249-250`「**未做任何判据放宽**…处置方式是**重跑**（round 8）」；`:264`「round 7 → round 8 之间**零代码改动**（仅重跑）」 | `git diff --name-only d0f9aba 3445b0f` = 仅 `docs/tasks/release-0.12.4.md`；`git diff d0f9aba 3445b0f -- crates scripts Cargo.toml Cargo.lock` = **空** | 一致，**无夸大**：round 7 与 round 8 的受门禁树确实逐字节相同 |
| round 7 状态行与 §7 呼应 | `:224`「阻塞」；`:380` §7「round 7 于同提交因既有 socket flake 阻塞，零代码改动重跑通过 —— 见 §3」 | 同上 | 一致 |

唯一近似值：round 7 写「耗时约 10 分钟」（`:224`）而未给精确秒数——留痕目录时间戳
（`20261226-091920`，dir mtime 09:24）与之量级吻合，属可接受的估数，不构成夸大。

**`3445b0f` 是否为纯文档提交 —— 确认是。**

- `git show --stat 3445b0f`：`docs/tasks/release-0.12.4.md | 68 ++++…`，**1 file changed**。
- `git diff --name-only d0f9aba 3445b0f` 仅输出 `docs/tasks/release-0.12.4.md`。
- `d0f9aba` 侧（round 3 的 N1 整改）含代码改动 `crates/cli/src/tui_session.rs | 5 ++` + 2 份 ADR + 2 份 tasks 文档，与「N1 补锁」叙事吻合。

## 4. 新发现

均为**不阻塞**，其中 1 条与 N3 整改本身相关（评级表把 round 1 结论记反）。

1. **（低）§5 评级表把 round 1 结论记为「需修改」，与 round 1 报告原文及同文件 §4 矛盾。**
   - `docs/tasks/release-0.12.4.md:330`（§5 表 round 1 行）结论列写「需修改」；
   - 但 round 1 报告原文 `docs/tasks/release-0.12.4-review.md:10` 为
     「**可放行**（无阻塞 finding；有 2 条文档勘误建议…）」；
   - 同文件 `docs/tasks/release-0.12.4.md:274`（§4 结论行）也写
     「**可放行**，B 86/100…；round 2 复评 **需修改** B 84/100」；
   - `:334` 随之写「round 1/round 2 的『需修改』已由 `0ea3405`、`6a7caf8` 两笔整改闭合」——
     同样把 round 1 归入「需修改」。
   - 即：**N3 要求的三轮表本身引入了新的一处口径错**（round 1 应为「可放行 + 7 条建议」，
     round 2 才是「需修改」）。不影响「最终评级：可放行（round 3）」这一结论的正确性。

2. **（极低）「34 条 / 35 条」补锁计数在同一文件、同一 ADR 内仍并存，N1 补记未同步到 §4c 行。**
   - `docs/tasks/release-0.12.4.md:302`（§4c R2-F2 整改列）仍写「按判据**再补 34 条锁**」，
     未加 N1 脚注；
   - 而 `docs/tasks/release-0.12.4.md:346`（§5 round 2 台账）写「再补 **35** 条锁」，
     `adr-093:94` 写「**实补 35 条**」；
   - `adr-093:106`（§5 边界）亦仍写「本轮（§3b）已按静态判据再补 34 条锁」，
     与同文件 `:94` 的 35 条并存。
   - 这与 N2/N3 要求「当轮事实保留 + 明标后续变化」是同一类问题，§4c 那行未照办。

3. **（极低）`3445b0f` 提交信息里的报告路径拼写有误。**
   - 提交信息正文写 `documents/release-0.12.4-review-round3.md`，
     实际文件在 `docs/tasks/release-0.12.4-review-round3.md`（`ls docs/tasks/` 已核存在）。
   - 仅提交信息文本，文件内容与仓库状态不受影响；不可改写历史，登记即可。

## 5. 取证命令清单（便于复核）

```sh
# 0 定位与提交历史
git status --short; git branch --show-current; git log --oneline -12

# 1 两笔整改提交的范围
git show --stat 3445b0f; git show --stat d0f9aba
git show --stat 47f1599; git show --stat 5a569f9

# 2 N1 ①：锁行与函数体
grep -n "d_wired_arms_dispatch_sweep" -A 14 crates/cli/src/tui_session.rs | head -40
awk 'NR>=20969 && NR<=21120 && /fn /{print NR": "$0}' crates/cli/src/tui_session.rs | head -4
awk 'NR>=20969 && NR<=21100' crates/cli/src/tui_session.rs | grep -n "正在压缩上下文\|无助手回复可复制\|状态\|消息："
grep -rn "fn test_lock_globals" crates/cli/src/

# 3 N1 ②：ADR-093 §3b/§5
cat -n docs/design/decisions/adr-093-i18n-asserting-tests-must-hold-global-lock.md
grep -n "d_wired_arms_dispatch_sweep" -B 3 docs/design/decisions/adr-093-...md

# 4 N2 / N3：Release Note 结构、行号、轮次标题
grep -n '^#\+ ' docs/tasks/release-0.12.4.md; wc -l docs/tasks/release-0.12.4.md
sed -n '1,40p;40,74p;80,175p;175,268p;268,282p;294,352p;352,387p' docs/tasks/release-0.12.4.md
grep -n "随后由 \`47f1599\` / \`5a569f9\` 推进到 round 6\|已再推进到 \*\*round 8\*\*\|状态：发布门 round 8 通过" docs/tasks/release-0.12.4.md
grep -n "三轮评审的口径收敛\|最终评级：可放行（round 3）\|B 86/100\|B 84/100" docs/tasks/release-0.12.4.md
grep -n "^\*\*round [0-9]\*\*" docs/tasks/release-0.12.4.md

# 5 各轮评审报告原文结论（核 round 1 是「可放行」）
grep -n "需修改\|可放行" docs/tasks/release-0.12.4-review.md
grep -n "需修改\|可放行" docs/tasks/release-0.12.4-review-round2.md
sed -n '1,16p' docs/tasks/release-0.12.4-review-round3.md
grep -n "N1" docs/tasks/release-0.12.4-review-round3.md | head -20

# 6 round 7 失败现场的即时留痕（BEFORE 快照 + m3s3 红项 + ECONNREFUSED）
ls target/neg-failures/; ls target/neg-failures/20261226-091920-97666/
grep -rn "GATE SUMMARY" target/neg-failures/20261226-091920-97666/ | head -5
grep -rn "m3s3_wait_peer_no_run_returns_immediately" target/neg-failures/20261226-091920-97666/ | head -5
grep -rln "ECONNREFUSED\|Connection refused (os error 61)" target/neg-failures/20261226-091920-97666/ | head -5
grep -rn "m3s3_wait_peer" --include=*.md docs/ | head -8
grep -rn "fn m3s3_wait_peer_no_run_returns_immediately" crates/ | head -3
ls -ld target/neg-failures/20261226-091920-97666

# 7 「零代码改动重跑」与「3445b0f 纯文档」
git diff --name-only d0f9aba 3445b0f
git diff --stat d0f9aba 3445b0f -- crates scripts Cargo.toml Cargo.lock | wc -l
git log --oneline ae620b5..HEAD | wc -l
git log -1 --format=%B 3445b0f | grep -n "documents/"
ls docs/tasks/ | grep review

# 8 34/35 计数并存
grep -n "再补 34 条锁\|再补 35 条锁" docs/tasks/release-0.12.4.md
grep -n "34 条锁\|35 条\|实补 35" docs/design/decisions/adr-093-...md
```

**未核实项**：无。上表所有判定均取得直接证据；
唯一未复跑的是门禁/测试的实际运行结果（本次按硬约束只做只读取证），
故 round 7/8 的 `RELEASE GATE SUMMARY` 以「留盘失败现场日志 + 文档记录」交叉采信，
不声称独立复跑。
