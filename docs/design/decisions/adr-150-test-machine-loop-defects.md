# ADR-150 专用测试机循环的两个真实缺陷（脏树守卫被 outbox/ 卡住、printf 缺 `--`）

- 状态：`accepted`（轻轨，2026-12-31）
- 日期：2026-12-31
- 相关：ADR-124（局部测试门禁）、ADR-149（收敛测试）

## 1. 背景：`target/test-machine/` 下两轮日志全是 SKIPPED

`ls target/test-machine/` 只有两份（12-30 16:02 / 16:02），末行都是：

```
TEST-MACHINE SUMMARY round=1 head=a0412a0a gate_all=SKIPPED negative=SKIPPED verdict=SKIPPED
```

正文写着「工作区有 2 项未提交改动 ⇒ 不切换、不跑负例」。

ADR-149 把 `negative` / `unit` / `coverage` 移出轻轨后，**全量测试只在这台机器上跑**；
也就是说：**专用测试机至今一轮全量都没跑过**。

## 2. 两个缺陷

### 2.1 `outbox/` 让工作树永远「脏」⇒ 脏树守卫每轮跳过

`outbox/` 是本地草稿出件箱（`skill:draft` 写的、永不入库），但**没进 `.gitignore`**。
`git status --porcelain` 把未跟踪目录算作一项 ⇒ 非空 ⇒

- `test-machine-loop.sh` 的脏树守卫（`dirty != 0 ⇒ SKIPPED`）每轮跳过；
- `negative-tests.sh` 的干净树守卫（第 141 行，`[ -n "$(git status --porcelain)" ] ⇒ exit 2`）同样会被卡。

**同一个形态在 `.gitignore` 里已有先例**（`*.profraw` 那条的注释写着
「不进 .gitignore 会污染工作树并卡住 negative-tests.sh 的干净树守卫 exit 2」）。

**处置**：`outbox/` 进 `.gitignore`（带同源理由注释）。提交后 `git status --porcelain`
为空 ⇒ 两处守卫都能真正往下走。

### 2.2 `printf '--- … ---'` 缺 `--` ⇒ 门禁 rc 行打不出来

探针驱动（把 `gate.sh` / `negative-tests.sh` 换成桩脚本，不跑全量）走到第 125 行时实测：

```
printf: --: invalid option
printf: usage: printf [-v var] format [arguments]
```

`printf` 把 `---` 开头当成选项 ⇒ `--- gate.sh all rc=%s ---` 与 `--- negative-tests rc=%s ---`
**两行都没进日志**。日志里只剩 `SUMMARY` 行 ⇒ 排查时看不见哪一步失败、rc 是多少。

**处置**：两处 `printf` 加 `--`（终止选项解析）。

## 3. 验证（**不跑全量**，探针驱动）

把 `gate.sh` / `negative-tests.sh` 换成 `exit 0` / `exit 1` 的桩脚本，`--once --no-fetch`：

| 探针 | 输出 | 结论 |
| --- | --- | --- |
| 桩 rc=(0, 1) | `HEAD=f93dfc88 ref=main` · `--- gate.sh all rc=0 ---` · `--- negative-tests rc=1 ---` · `verdict=FAIL` | 脏树守卫**已越过**；rc 行**能打出来**；FAIL 判定正确 |
| 同上（不看管道） | `exit=1` | `--once` 的 rc 传播正确（FAIL ⇒ 1） |
| 改脚本后未提交时 | `SKIPPED: 工作区有 1 项未提交改动` | 脏树守卫本身仍有效（不是把它关掉） |

## 4. 后果 / 未做

- **专用测试机现在能真正跑一轮**（脏树守卫不再被 `outbox/` 卡住），但**仍需业主在机器上启动**
  （`bash scripts/test-machine-loop.sh`；本机当前没有该循环进程，`ps` 实测无）。
- 本轮**没有**在本机跑全量（业主裁定：不要浪费他的时间）。ADR-149 §5 的「待验证」中
  `--lib`/`--test`/`--bin` 三条收窄**已实跑补齐**（见 ADR-149 §5 表：12 / 3 / 2 passed）。
- 一份 12-30 的 SKIPPED 日志仍在 `target/test-machine/`（历史事实，不删）。
