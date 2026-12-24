# ADR-079：negative-tests 失败现场留痕（失败快照落 `target/neg-failures/<RUN_ID>/`）

- 状态：Accepted（2026-12-24）
- 关联：ADR-078（同批排查）；`scripts/negative-tests.sh` 的 `cleanup` / `TMP_BASE` / `TC-AC3-2`

## 背景：9 次 `91/1` 之后，我们手里只剩一行用例名

negative 套件先后出现过两次「首跑 91/1、复跑 92/0」的偶发失败（0.12.1 批次、0.12.2→0.12.3
之间），失败项为 `TC-AC3-2 M2 复用未生效`。事后复盘时，**全部可用证据只有一行用例名**，
因为三处机制把日志吃掉了：

1. `cleanup()` 里的 `rm -rf "$TMP_BASE"` —— 用例把 `tc-ac3-2-before.log` /
   `tc-ac3-2-after.log` 写在 `$TMP_BASE`，进程退出即删。
2. `$WT/target/gate-logs/*.log` 会被**下一轮**门禁覆盖（`TC-AC3-2` 的 AFTER 会盖掉 BEFORE
   的 `coverage-run.log`），到断言失败、打印诊断时，要看的日志已经不存在。
3. 结尾只有 `失败用例：<用例名>` 一行，不含任何日志或环境量。

失败诊断里那句 `· 诊断：AFTER 落盘=…/tc-ac3-2-after.log（trap 清理前可查）` 说的是实话，
但「trap 清理前」没有任何人有机会看。

## 决定

**失败才留，成功不留**，产物落在 `.gitignore` 管理的 `target/` 内：

- `cleanup()` 在 `FAIL != 0` 时把整个 `$TMP_BASE` 拷进 `target/neg-failures/<RUN_ID>/`
  （`RUN_ID = 日期-时间-PID`），并写 `forensics-summary.txt`（HEAD / `NEG_CACHE_ACTIVE` /
  `WT` / `NEG_TARGET` / `FAILED_CASES`）。
- 新增 `snapshot_forensics <tag>`：在「日志还在的那一刻」把 `$WT/target/gate-logs/` 与
  `$WT/target/coverage/{coverage.src.sha,coverage.json}` 拷进 `$TMP_BASE/forensics/<tag>/`。
  `TC-AC3-2` 在 BEFORE 与 AFTER 各调一次，因此两轮的 `coverage-run.log` 都在。
- 提示行写到 **stderr**：SUMMARY 是最后一行 stdout（AC-17-3 的 `tail -1` 契约），`cleanup`
  在 EXIT 时跑，往 stdout 写会破坏该契约。
- 成功路径行为不变：`$TMP_BASE` 照旧删光，`target/neg-failures/` 不产生新目录。

## 验收（实测，非声明）

用一份**只含探针的脚本副本**（去掉干净树守卫）跑了两遍：

1. 直接 `ko` 后 `exit 1` ⇒ rc=1，`target/neg-failures/20261224-100722-88675/` 下三个文件齐全：
   `tc-ac3-2-before.log`、`forensics/before/coverage-run.log`、`forensics-summary.txt`，
   内容与探针写入一致。
2. 走到 SUMMARY 再失败 ⇒ stdout 末行仍是
   `NEGATIVE TESTS SUMMARY  passed=0 failed=1 skipped=0`，留痕提示出现在 stderr。

## 首次实战：建成当次就抓到 `95/2`（同一个 `91/1` 形态）

ADR 落地后的第一次 `negative` 运行（`0f08b11`，2026-12-24 10:08）就失败了：`95/2`。
`target/neg-failures/20261224-100834-89916/`（1.6 MB）**第一次**给出了完整的现场：

- `tc-ac3-2-before.log` 的 `GATE SUMMARY  passed=8 failed=1 not_implemented=3`，唯一红项是
  `[FAIL] unit（判据已满足但执行失败…）`；
- `forensics/before/unit-run.log`（195 KB）指名失败用例与 panic：
  ```
  test run::tests::delegate_resume_no_role_with_budget_guard ... FAILED
  thread '…' panicked at crates/runtime/src/run.rs:11520:9:
  resume 成功：网络请求失败（http://127.0.0.1:54044/v1/chat/completions）：
  io: Connection refused (os error 61)——本地模型请确认 server 已启动
  重试 3 次；末次原因：…  重试退避累计耗时 7440 ms
  ```
- 断言侧：`[FAIL] TC-AC3-2 断言失败：passed（+1）期望 [9] 实际 [10]` 与
  `failed（不变）期望 [1] 实际 [0]` —— 即**前两次记录的那个形态**（BEFORE 的 failed 不是 0
  而是 1，delta 断言随之错位）。

由此可确认的两点（此前只能猜）：

1. **`91/1` 的直接成因是 `unit` 门禁失败**，失败用例是
   `delegate_resume_no_role_with_budget_guard`，不是 `coverage`、不是 `i18n`、不是缓存 WT。
   前次记录里「失败项是 coverage」是**汇总层面的描述**（`unit` 失败后 `gate.sh all` 的总体
   红项报在 coverage 阶段），与这次以 `unit` 为直接红项是同一件事的两面。
2. **失败是网侧瞬时的 ECONNREFUSED，而非断言逻辑错**：测试起本地 mock SSE server（4 连接
   + 3 次重试退避 7440 ms），期间连接被拒。单跑该用例 **8/8 通过**、整 crate `--lib`
   连跑 **4/4 通过**（493 passed），说明是并发环境相关的偶发。

**仍未定位的部分（如实）**：为什么并发下这条 mock server 的连接会被拒。已排除的假说：
端口占用（每次 `bind(":0")` 取随机端口）；`ulimit -n` 耗尽（把 fd 上限压到 96 可稳定复现
`Too many open files`，但那是**另一副症状**：101 failed 且 panic 在 `installer.rs` /
`queue.rs`，与本案的 `Connection refused` 不同形）；缓存 WT 停在旧 HEAD（已由 ADR-077 F-1
修掉并在 summary 里断言）。

### 取证过程中一个必须记下的副作用

为定位机理，我把 fd 上限压到 96 跑了 `cargo test -p soxbot-runtime --lib`（期望复现 `os
error 24`）。结果如预期出现 101–104 failed，但**其中两条是走到网络的**（
`installer::tests::t8_update_git_and_npm_failure_lines` 去 `https://invalid.invalid`，
`queue::tests::acquire_then_drop_returns_active_to_zero` 建 Runtime）⇒ 在 fd 饥饿下它们
**等 DNS/网超时**，单次运行从 ~9s 拖到 **327s**，连跑两次把我的一次 900s 超时打满。
记录此点是为了避免后人把「压 fd 上限」当成复现手段：代价不可控。

## 边界

- 失败目录不自动回收（`target/` 整体可删）。单次失败快照约等于 `$TMP_BASE` 的大小，
  本次实测 **1.6 MB**。
- `snapshot_forensics` 在 `WT` 缺 `target/gate-logs` 时静默跳过（`|| true` 语义），
  不构成断言，也不参与判据。
- 留痕只在**失败**时发生；成功路径不产生目录（避免 `target/` 无界增长）。
