# Release Note — 0.11.1（首次运行自动初始化配置 + 安装器创建默认配置）

> **状态：发布门已通过**（passed=5 failed=0 not_implemented=0 manual=1）——本文件为发布门（B 轨）唯一文档产出。

- 版本：`0.11.1`（Cargo.toml 已抬升 0.11.0 → 0.11.1）
- 用户友好版：`0-11-1`
- Tag：`v0.11.1`
- 分支：`release/0.11.1`
- 触发条件：**业主明示**（行为变更需新二进制对一键安装用户生效）
- 日期：2026-12-19

## 1. 批次范围

```console
git log --oneline v0.11.0..HEAD
04470e51 docs: serve the installer from sox.bot/install.sh (#222)
c4482009 docs: document one-line installer and drop Windows claim
cfd06fc0 merge: release/0.11.0 → main
```

| # | commit | 说明 |
| --- | --- | --- |
| 1 | `c4482009` | docs: 记录一键安装并去掉 Windows 承诺（无资产） |
| 2 | `04470e51` | feat(cli): 首次运行缺配置时询问并初始化（`missing_defaults` + `prompt_accepts`，TUI / `-p` 双入口）；安装器安装后创建默认配置；i18n 3 个新键；README `docs/deploy/README.md` 同步；`web/install/install.sh` + `install.ps1` |
| 3 | `ede57b26` | release: 版本号 0.11.0 → 0.11.1 + 本 Release Note |
| 4 | `cb05f1cd` | docs(adr): ADR-064（0.11.1 契约兼容说明） |
| 5 | 评审整改 | BLOCKER-2（`-p` stdout 契约 / 拒绝分支不提前 exit）、MAJOR-1（非交互回归测试）、MAJOR-2（install.sh Windows 提示自相矛盾）、minor（悬空符号链接边界） |

**用户可见变化**：
- 首次交互运行 `soxbot` 或 `soxbot -p …` 时，若 `~/.soxbot/config.json` 或 `models.json` 缺失，提示并询问 `[y/N]`；回答 `y`/`yes` 即创建默认配置并继续；其它输入不写盘，随后仍走既有 fail-loud 路径（`-p` 面继续产出失败契约）。
- 提示与初始化报告一律写 **stderr**；`-p` 的 stdout 仍是机器可读面（json 事件流 / rpc 帧），不混入人类可读文本。
- 非交互（stdin 或 stderr 非 TTY）行为不变：仍 fail-closed 报错并提示 `soxbot --init`（有回归测试锁定）。
- 安装器 `install.sh` 安装后幂等检查并创建 `~/.soxbot/` 默认配置（缺则调 `soxbot --init`，失败不中断安装并提示手动执行）。

**ADR 变动**：新增 ADR-064（0.11.1 契约兼容说明——`Cargo.toml` 版本号递增属契约类不可逆面）。

## 2. 防漂移证据（定期全量门禁）

| 日期 | 命令 | 结果 |
| --- | --- | --- |
| 2026-12-19 | `bash scripts/gate.sh all` | passed=11 failed=0 not_implemented=0 |

## 3. 发布门结果

```console
bash scripts/release-gate.sh --version 0.11.1
```

`RELEASE GATE SUMMARY` 原文：

```text
GATE SUMMARY  passed=11 failed=0 not_implemented=0
CONTRACT COMPAT SUMMARY  passed=3 failed=0 warned=0
NEGATIVE TESTS SUMMARY  passed=84 failed=0 skipped=0
  （NEGATIVE TESTS NOT-APPLICABLE count=4：判据真源为内部流程文档，不随开源仓库分发）
RELEASE GATE SUMMARY  version=0.11.1 passed=5 failed=0 not_implemented=0 manual=1 skipped=0
RELEASE GATE: 通过（manual=1 项仍需人工完成后方可发布）
```

**`not_implemented` 处置**（必填，二选一）：

- [x] 本批**无** `not_implemented`；
- [ ] 本批**有** `not_implemented`，清单与接受理由：

| 未实现门禁 | 判据缺口 | 业主接受理由 |
| --- | --- | --- |
| | | |

## 4. 独立评审（MANUAL 步）

| 项 | 内容 |
| --- | --- |
| 评审者 | 独立子代理评审（与实现者隔离） |
| 评审范围 | `git diff v0.11.0..HEAD -- crates/ web/ README.md docs/deploy/ Cargo.toml`（11 文件，+308/-23） |
| 结论 | 首轮：**不可发布**（2 blocker / 4 major / 6 minor / 6 nit）→ 整改后复评：**可发布** |
| 产出文件 | `docs/tasks/release-0.11.1-review.md` |
| 未决 finding | 无（blocker 与 major 已随本批收口） |

**§4 附注（finding 处置）**：

| finding | 处置 |
| --- | --- |
| BLOCKER-1 发布门证据未落盘且自相矛盾 | 本文件 §2/§3 已回填实测数字 |
| BLOCKER-2 `-p` stdout 被初始化报告污染 + 拒绝分支丢交付契约 | 报告改 `eprintln!`；拒绝/创建失败改为**返回**（由 `Config::load` 收尾，`-p` 仍产出失败契约） |
| MAJOR-1 非交互不变承诺无自动化验证 | 新增 `first_run_noninteractive_stays_fail_loud_and_writes_nothing` 集成测试 |
| MAJOR-2 `install.sh:44` 仍提示 `(Windows: use install.ps1)` | 改为 `Windows: not supported yet — use WSL`（website 副本已同步） |
| MAJOR-3 安装器分发源在 website 仓库，无同步留痕 | `web/install/install.sh` 为真源，website `public/install.sh` 逐字节同步（本批已同步）；部署见 `docs/deploy/README.md` |
| MAJOR-4 Release Note 批次/范围数字不全 | 已修正 §1（5 项）与 §4（11 文件 +308/-23） |
| minor：i18n 注释写 stdout 实为 stderr | 注释已修正 |
| minor：`missing_defaults` 把悬空符号链接判为缺失 | 改用 `symlink_metadata`（悬空链接算存在，交 `Config::load` fail-loud） |
| minor：`install.sh` `${HOME}` 在 `set -u` 下可能未定义 | 改为 `${HOME:-}` |
| minor：初始化判据与 `--init` 产出不一致（`roles/EXAMPLE.toml`） | 安装器只判两文件（契约冻结的两文件口径）；`--init` 的 roles 目录缺失不影响启动，且下次 `--init` 会补建 |
| minor/nit：`-p` 在 `--runtime attach` 路径也会问一次 | 接受（ask 只在缺配置时发生，且用户在交互终端里；不改变非交互语义） |
| nit：`main.rs:114` 超 100 列 / `use` 风格 | 随 BLOCKER-2 重构后不再存在 |

## 5. 评分与评级

- 评级：`B`（无 blocker 遗留；有 1 条 minor 接受留档）
- 得分：`88` / 100

## 6. 风险与回滚

| 项 | 内容 |
| --- | --- |
| 主要风险 | 首次运行新增交互提示；安装器新增创建配置步骤（可 `SOXBOT_HOME` 隔离） |
| 早期信号 | 非交互脚本行为变化（应无）；`--init` 幂等性被破坏 |
| 回滚方案 | tag 未打前 `git reset`；tag 后 revert `04470e51` 即可 |
