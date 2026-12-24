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

## 边界

- **它只保住「下次」的证据**，不解释已发生的两次 `91/1`。已排查并排除的两条（`i18n` 的
  `target` 子串判据 → ADR-078；缓存 WT 停在旧 HEAD → ADR-077 F-1）都不是 `91/1` 的成因：
  那两次失败项是 `coverage`，不是 `i18n`。「`TC-AC3-2 M2 复用未生效` 的确定性根因」**仍
  未定位**。
- 失败目录不自动回收（`target/` 整体可删）。单次失败快照约等于 `$TMP_BASE` 的大小，
  通常远小于 1 MB；但若失败发生在 `gate.sh all` 中途，`forensics/` 下的 `gate-logs` 可能
  有数十 MB。
- `snapshot_forensics` 在 `WT` 缺 `target/gate-logs` 时静默跳过（`|| true` 语义），
  不构成断言，也不参与判据。
