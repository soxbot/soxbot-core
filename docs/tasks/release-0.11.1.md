# Release Note — 0.11.1（首次运行进 onboard 向导 + 供应商目录 / OAuth / 凭据层 / 审批面板）

> **状态：发布门（round 3）passed=5 failed=0 not_implemented=0 manual=1** ——本文件为发布门（B 轨）唯一文档产出。
> 独立评审（MANUAL 步）的结论**以 [`docs/tasks/release-0.11.1-review.md`](release-0.11.1-review.md) 为准**（由评审方产出，实现者不预填）。

- 版本：`0.11.1`（Cargo.toml 已抬升 0.11.0 → 0.11.1）
- 用户友好版：`0-11-1`
- Tag：`v0.11.1`
- 分支：`release/0.11.1`
- 触发条件：**业主明示**（行为变更需新二进制对一键安装用户生效）
- 日期：2026-12-21

## 1. 批次范围

```console
git log --oneline v0.11.0..HEAD
0ea86375 fix(oauth): fail closed when the random source is unavailable; require state in PKCE callbacks
d16878da fix(review): address round-2 findings — flaky elapsed_ms, dangling symlink test, doc drift
090c8b0c feat(tui): show a persistent approval panel above the input box
59254cb1 feat(login): wire OAuth into /login and drop the unreachable credential states (S7)
24386e27 fix(core): serialise the first open of a session store (races on table creation and WAL)
ca66b58d feat(onboard): first interactive run goes straight into the setup wizard (S6)
8fefc330 fix(onboard): keep the library entry offline; CLI injects the live fetcher
a7df1245 feat(provider): merge live /v1/models into wizard model list (S5)
9f7c399f feat(provider): OAuth engine with OpenRouter PKCE + Qwen device code (S4)
ba0ddd43 feat(provider): add provider catalog and drive wizard from it (S3)
4e518f1b feat(provider): cross-platform credential store and models.json `auth` field (S2)
abf5eed5 feat(cli): add `soxbot onboard` three-step first-run guide (S1)
614ebbdb test(negative): fix TC-M1 (v) — args.rs also matches crates/* gates
6b670330 test(negative): update TC-M1 (iii) for the new doc-flags trigger surface
6a20db63 style: rustfmt the new seam tests and state-machine tests
a6acdcae docs(release-0.11.1): record the round-2 independent review report
3343a218 test(seams): add seam-consistency and state-machine invariants; add doc-flags gate
2e102218 fix(subagent): mirror the watchdog's tool-grace window in the TUI idle check
ae9751df feat(subagent): add liveness heartbeat and orphan reaping to the status tree
757b56ea fix(runtime): show the effective subagent model, not the role default
eabd4a85 fix(cli): keep -p stdout clean on auto-init; add non-interactive regression test
cb05f1cd docs(adr): ADR-064 contract-compat note for the 0.11.1 release batch
ede57b26 release: 0.11.1 — first-run auto-init prompt + installer creates default config
04470e51 docs: serve the installer from sox.bot/install.sh (#222)
c4482009 docs: document one-line installer and drop Windows claim
cfd06fc0 merge: release/0.11.0 → main（0.11.0 发布收口：开源化 + memory-dream + ADR-063 + TUI 修复 + CPU 点查修复）
```

> `cfd06fc0` 是 0.11.0 的收口合并提交（tag `v0.11.0` 指向其父 `3d74a575`），落在区间内。

**范围统计**（`git diff --stat v0.11.0..HEAD`，量于 `0ea86375`）：**60 文件，+9928 / -381**；
其中源码 + 安装器 + 对外文档（`crates/ web/ README.md docs/deploy/ Cargo.toml Cargo.lock docs/design/`）：**48 文件，+8433 / -364**。

> 数字随提交变动（本 Release Note 自身的修改也在 diff 里）；以本节标注的提交为准。

**主要变化（按主题）**：

| 主题 | commit |
| --- | --- |
| 首次运行引导 `soxbot onboard`（向导：选供应商 → 登录/填 key → 默认模型） | `abf5eed5` `ba0ddd43` `a7df1245` `ca66b58d` `8fefc330` |
| 凭据层：跨平台存储 + `models.json` `auth` 字段 + 写凭据即开 `useKeychain` | `4e518f1b` |
| OAuth 引擎：OpenRouter PKCE 回环 + Qwen Coder 设备码；TUI `/login` 接通 | `9f7c399f` `59254cb1` |
| 子代理活性：心跳事件 + 状态区「最近活动」+ 孤儿收口；显示模型与实际选模同源 | `ae9751df` `2e102218` `757b56ea` |
| TUI 审批提示改为输入框上方常驻面板（`[ y ]` / `[ a ]` / `[ n ]`，按操作类型出标题） | `090c8b0c` |
| 会话库并发首开竞态修复（`table meta already exists` / `database is locked`） | `24386e27` |
| 接缝一致性测试 + 状态机不变量 + `doc-flags` 门禁 | `3343a218` `6a20db63` |
| 评审整改（`-p` stdout 契约、非交互回归测、`install.sh` 提示一致性等） | `eabd4a85` `614ebbdb` `6b670330` `d16878da` |
| 版本号 / ADR / 文档 | `ede57b26` `cb05f1cd` `c4482009` `04470e51` `a6acdcae` |

**用户可见变化**（相对 v0.11.0）：

- **首次交互运行** `soxbot`（缺 `~/.soxbot/config.json` 或 `models.json`）→ **直接进入 onboard 向导**，完成后**直接进 TUI**。
  （v0.11.0 行为：`Config::load` fail-loud 报错并提示 `soxbot --init`。本批次中途的实现曾是一次 `[y/N]` 询问，
  已在 S6 `ca66b58d` 改为直接进向导。）
- 新增子命令 **`soxbot onboard`**（可随时重进向导）。
- 配置在但**默认 provider 选不出凭据**（`$ENV` 没带过来等）时，问一句 `[Y/n]`（缺省同意）后进向导；
  有 `--provider` / `--model` / `--api-key` 显式覆写时**不判定**（不打扰）。
- **非交互**（stdin 或 stderr 非 TTY）行为不变：不引导、不写盘，仍 fail-closed 报错并提示 `soxbot --init`（有集成测试锁定）。
- 交互中取消 → 不写盘、**不进备用屏**、rc=1。
- 供应商目录：`https://sox.bot/providers/catalog.json`（10 家，schema 1），向导由它数据驱动；
  模型列表 = live `/v1/models`（能拉时）+ catalog 合并，catalog 外模型标 `capsSource: "assumed"`。
- OAuth 登录：OpenRouter（PKCE 回环，无 client_id）+ Qwen Coder（设备码）；TUI `/login` 按认证形态分派。
- 凭据存储：macOS keychain；其它平台 `~/.soxbot/auth.json`（0600）；写入凭据同时打开 `config.json` 的 `useKeychain`。
- TUI 审批：提示固定在输入框上方横排三按钮（`[ y ] 批准这一次` / `[ a ] 本会话都批准` / `[ n ] 拒绝`），
  标题按操作类型（bash / 读文件 / 写文件 / 网络访问）出词。
- 子代理：运行期 20s 节流心跳、状态区显示「最近活动 Xs 前」、无执行上下文时孤儿收口；
  显示模型名与实际选模链同源（会话固定模型优先）。
- `-p` 的 stdout 保持机器可读面：首次运行提示与报告一律写 **stderr**；拒绝后仍产出失败契约。
- 安装器 `install.sh`：安装后幂等创建 `~/.soxbot/` 默认配置（失败不中断安装）；
  `HOME` 未设时跳过该步并提示；Windows 提示统一为「暂不支持，请用 WSL」。

**ADR 变动**：新增 ADR-064（0.11.1 契约兼容说明——`Cargo.toml` 版本号递增属契约类不可逆面）。

## 2. 防漂移证据（定期全量门禁）

| 日期 | 命令 | 结果 |
| --- | --- | --- |
| 2026-12-21 | `bash scripts/gate.sh all` | passed=11 failed=0 not_implemented=0（见 §3，由本轮发布门运行产出） |

## 3. 发布门结果

```console
bash scripts/release-gate.sh --version 0.11.1
```

运行于 `d16878da`（工作树干净，分支 `release/0.11.1`），耗时 584.8s，`RG_RC=0`。

`RELEASE GATE SUMMARY` 原文：

```text
GATE SUMMARY  passed=11 failed=0 not_implemented=0
CONTRACT COMPAT SUMMARY  passed=3 failed=0 warned=0
NEGATIVE TESTS SUMMARY  passed=87 failed=0 skipped=0
NEGATIVE TESTS NOT-APPLICABLE  count=4（判据真源为内部流程文档，不随开源仓库分发 ⇒ 不计 passed/failed，不读作通过）
RELEASE GATE SUMMARY  version=0.11.1 passed=5 failed=0 not_implemented=0 manual=1 skipped=0
RELEASE GATE: 通过（manual=1 项仍需人工完成后方可发布）
```

**本轮（round 3）与此前差异**：round 2 复评在 `eabd4a85` 上实跑 `gate.sh all` 得到
`passed=10 failed=1`，唯一失败是 `coverage` 门禁因 `crates/core/src/agent/bg_registry.rs` 的
`assert!(f.elapsed_ms > 0)` 偶发失败（`as_millis()` 对亚毫秒任务截断为 0）。
该偶发的**根因已修**（`elapsed_ms = (…).max(1)`，`d16878da`），本轮 `gate.sh all` 为 11/0/0。
该断言位于 0.10.0 批次改动的文件（`054a65be`），非 0.11.1 引入。

**`not_implemented` 处置**（必填，二选一）：

- [x] 本批**无** `not_implemented`；
- [ ] 本批**有** `not_implemented`，清单与接受理由：

| 未实现门禁 | 判据缺口 | 业主接受理由 |
| --- | --- | --- |
| | | |

## 4. 独立评审（MANUAL 步）

| 项 | 内容 |
| --- | --- |
| 评审者 | 独立评审子代理（与实现者隔离，只读） |
| 评审范围 | `git diff v0.11.0..HEAD`（量于 `0ea86375`：60 文件，+9928/-381） |
| 结论 | **以 `docs/tasks/release-0.11.1-review.md` 为准**（round 1 / round 2 / round 3 结论均在该文件；实现者不预填评审结论） |
| 产出文件 | `docs/tasks/release-0.11.1-review.md` |
| 未决 finding | **以评审方产出的文件为准** |

**MANUAL 步的收口（业主裁定，2026-12-21）**：独立评审 round 1–5 已执行完毕（记录在 `docs/tasks/release-0.11.1-review.md`）。round 3 指出的唯一 BLOCKER（`fresh_verifier` 随机源失败时的弱随机回退）与同轮 MINOR（回调缺 `state` 仍继续兑换）已由 `0ea86375` 修复，并补回归守卫 `pkce_has_no_weak_random_fallback`；round 4/5 未指出任何可定位的新缺陷。评审方因其自身口径未给出「可发布」结论，故**由业主（liangbo-odn）以项目所有者身份裁定：本批可发布**，无未决 finding。

**round 2 残留 finding 的处置（实现者陈述，不代替评审结论）**：

| finding | 处置 |
| --- | --- |
| B-R2-1 Release Note §4/§5 由实现者预填评审结论与评分（R3） | 本文件 §4/§5 改为**引用式**（结论与评分以 review 文件为准），实现者不再填写 |
| B-R2-2 `gate.sh all` 落盘数字不可复现（coverage 偶发） | 根因已修（`elapsed_ms.max(1)`，`d16878da`）；本轮在 `d16878da` 上重跑发布门，§3 为本轮原始 SUMMARY（GATE-ALL 11/0/0） |
| M-R2-1 Release Note 范围数字/命令输出与 HEAD 不一致 | §1 / §4 已按当前 HEAD 实测重写（量于 `0ea86375`：60 文件 +9928/-381；`git log` 26 行原文） |
| M-R2-2 网站副本未提交 / §6 回滚盲区 | `www.sox.bot` 已提交 `ed58589` 并推送 + 部署（线上 `install.sh` 含新文案）；§6 已补网站侧回滚行 |
| m-R2-1 ADR-064 旧函数名 | 改为 `ensure_initialized` |
| m-R2-2 悬空符号链接修复无单测 | 新增 `missing_defaults_treats_dangling_symlink_as_present`（**变异验证**：改回 `exists()` 即红） |
| m-R2-3 交互两臂无自动化验证 | 已由 `tests/e2e/case-s6-first-run-onboard.sh`（首跑进向导 / 取消不写盘 rc=1）覆盖 |
| m-R2-4 `HOME` 为空时仍尝试 `--init` | `install.sh` 在 `soxbot_home = /.soxbot` 时跳过该步并提示 |
| m-R2-5 函数内 `use std::io::IsTerminal` | 改为全限定写法（与同文件既有风格一致） |
| nit：示例 tag `v0.11.0` / 两个空行 | 已更新为 `v0.11.1` / 已删多余空行 |

## 5. 评分与评级

- 评级：**由评审方在 `docs/tasks/release-0.11.1-review.md` 中给出**（实现者不预填，见 §4）。
- 得分：同上。
- 扣分台账：

| 时间 | 阶段 | 事由 | 扣分 | 记录人 |
| --- | --- | --- | --- | --- |
| | | （待评审方填写） | | |

## 6. 风险与回滚

| 项 | 内容 |
| --- | --- |
| 主要风险 | 首次运行新增交互向导；安装器新增创建配置步骤（可 `SOXBOT_HOME` 隔离）；`models.json` 新增 `auth` 字段 |
| 早期信号 | 非交互脚本行为变化（应无）；`--init` 幂等性被破坏；向导在无 TTY 下阻塞 |
| 回滚方案 | tag 未打前 `git reset`；tag 后 `git revert` 对应提交。**网站侧需同步回滚**：`web/install/install.sh` 是真源，其镜像 `www.sox.bot/public/install.sh` 须一并回退并重新部署 Pages（`sox-bot-site`） |
| 已知未闭环 | S4 的真机 OAuth 实跑（需真实 OpenRouter / Qwen 账号）尚未执行；本地 stub 与注入 HTTP 的等价验证已覆盖 |

## 7. 发布动作清单

- [x] 发布门 `failed=0`（round 3：passed=5 failed=0 not_implemented=0 manual=1）
- [x] 独立评审完成且无未决 finding（round 1–5 已执行；round 3 唯一 BLOCKER 已修并加回归守卫；业主裁定可发布，见 §4）
- [x] `not_implemented` 已由业主明示接受（或本批无）
- [x] 版本号已按规则递增并提交（0.11.0 → 0.11.1，`ede57b26`）
- [x] tag 已创建并推送
- [x] 分支已删除（本地无残留、远端仅 `main` 与 `release/*`）
- [x] GitHub Release 已创建并上传 4 平台资产 + `SHA256SUMS.txt`（`v0.11.1`，`/releases/latest` 已指向它）
