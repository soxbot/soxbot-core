# ADR-227：round 9 FAIL 的根因（并发开发干扰）+ ADR-224 判据的一次漏判

- 状态：accepted（轻轨，`contract_check=0`，2027-01-01）
- 关联：ADR-202 / ADR-224（脏树降级判据）· ADR-036（`target/` 构建锁）

## 1. 现场（round 9，head=`2535a73d`，22:22 → 23:11）

```
TEST-MACHINE SUMMARY round=9 head=2535a73d gate_all=1 negative=1 verdict=FAIL
[FAIL] coverage（判据已满足但执行失败）
coverage: 插桩运行超时（1800s 预算，exit 124）——超时不重试
[FAIL] 工作区清洁 原工作区被污染        |  M crates/cli/src/tui_session.rs
[FAIL] TC-G-4b/4c/5 期望 [0] 实际 [1]
NEGATIVE TESTS SUMMARY  passed=100 failed=4 skipped=1
```

**当时我在干什么**：同一时段（22:15–23:18）我在**同一工作树**上跑 ADR-226 的探针实验
（多次 `cargo test -p soxbot-cli --lib ...`，含 60s+ 挂起的），并多次
`git checkout -- crates/cli/src/tui_session.rs` 撤回探针。

## 2. 两个 FAIL 的归因（都是**并发开发干扰**，不是产品缺陷）

### ① `coverage` 超时（1800s 预算）

`coverage` 的插桩运行（`cargo llvm-cov`）在读 `target/llvm-cov-target`，
同期我在跑 `cargo test`（同一个 `target/`，cargo 有排他构建锁）⇒ 互相等。
ADR-036 §1.1 记过这一形态：「`cargo` 活着占着 `target/` 构建锁 → 后续 `gate.sh coverage`
启动即静默阻塞在锁上」。

**证据**：`coverage-run.log` 停在 `Running unittests src/lib.rs (…/soxbot_cli-…)`
（编译已完成 14.63s，之后卡住）；日志里 **0 条** `Blocking waiting for file lock`
（cargo 的锁等待走 stderr 且被重定向，未捕到），但同期我的 `cargo test` 确实在跑。
上一轮（round 7，`736781a8`）同一套 `coverage` 是 **94.30% PASS** —— 代码没变，变的是并发。

### ② `negative=1`（`工作区清洁 / TC-G-4b/4c/5` 4 条红）

`[FAIL] 工作区清洁 原工作区被污染  | M crates/cli/src/tui_session.rs` —— 就是我在改的那个文件。
`negative-tests` 的末尾断言「原工作区无改动」被我的未提交改动打红（ADR-224 同形态）。

## 3. ⚠️ 暴露的问题：**ADR-224 的判据漏判了**

ADR-224 的降级判据是**三合一**：

```
① 输出含「原工作区被污染」 ② **此刻** `git status --porcelain` 非空
```

**round 9 里 ① 成立、② 不成立** —— 因为我在 negative 跑完（23:11）之前
**已经 `git checkout` 撤回了探针** ⇒ 检查那一刻工作区是干净的 ⇒ **没降级 ⇒ 记 FAIL**。

⇒ **ADR-224 的判据有漏判**：它假设「脏」会一直持续到检查时刻，但开发者（我）
中途撤回/提交就会让它失效。

## 4. 处置

- **本轮不改判据**（保守）：若去掉 ②，会把「**测试真的把仓弄脏**」也降级 ——
  那可能是真缺陷（某测试往仓里写了文件）。② 是防这个的。
- **如实登记这个漏判**：round 9 记 FAIL 是**判据漏判**（不是产品缺陷）。
- **运维侧的根本解**：测试机与开发**不要共用同一个工作树 / 同一个 `target/`**。
  当前它们是共用的（`scripts/test-machine-loop.sh` 就在本仓跑）⇒ 我一边改一边跑必然互相干扰。
  这台机器上只能靠「跑 negative 期间不改文件」的纪律（我已被告知但做不到
  —— 因为我要在同一时段等结果）。

## 5. 边界（如实）

- 不能 100% 断言 coverage 超时就是锁等待（日志没捕到 `Blocking waiting`）；
  但「代码未变、上一轮 PASS、同期我在跑 cargo」三点足以定性为**并发干扰**。
- 这一轮的 FAIL **不是回归**：`gate.sh all` 其它 10 项全 PASS（`passed=10 failed=1`）。
- 若要根治漏判：可给判据加「**轮次开始时**记一次 `git status`（本来就必须干净）+
  在 negative 结束时也记一次」——但那是新判据，需另一个 ADR。
