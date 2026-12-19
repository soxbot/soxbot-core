# Release Note — 0.11.1（首次运行自动初始化配置 + 安装器创建默认配置）

> **状态：发布门待跑**——本文件为发布门（B 轨）唯一文档产出。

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
| 2 | `04470e51` | feat(cli): 首次运行缺配置时询问并初始化（`missing_defaults` + `prompt_accepts` + `ensure_initialized_or_exit`，TUI / `-p` 双入口）；安装器安装后创建默认配置；i18n 3 个新键；README `docs/deploy/README.md` 同步；`web/install/install.sh` + `install.ps1` |

**用户可见变化**：
- 首次交互运行 `soxbot` 或 `soxbot -p …` 时，若 `~/.soxbot/config.json` 或 `models.json` 缺失，提示并询问 `[y/N]`；回答 `y`/`yes` 即创建默认配置并继续；其它输入不写盘并 exit 1。
- 非交互（stdin 或 stderr 非 TTY）行为不变：仍 fail-closed 报错并提示 `soxbot --init`。
- 安装器 `install.sh` 安装后幂等检查并创建 `~/.soxbot/` 默认配置（缺则调 `soxbot --init`，失败不中断安装并提示手动执行）。

**ADR 变动**：无。

## 2. 防漂移证据（定期全量门禁）

| 日期 | 命令 | 结果 |
| --- | --- | --- |
| 2026-12-19 | `bash scripts/gate.sh all` | PASS（见 §3） |

## 3. 发布门结果

（待执行）

## 4. 独立评审（MANUAL 步）

| 项 | 内容 |
| --- | --- |
| 评审者 | 独立子代理评审 |
| 评审范围 | `git diff v0.11.0..HEAD`（7 文件，+189/-16） |
| 结论 | 待填 |
| 产出文件 | `docs/tasks/release-0.11.1-review.md` |
| 未决 finding | 待填 |

## 5. 评分与评级

- 评级：待填
- 得分：待填 / 100

## 6. 风险与回滚

| 项 | 内容 |
| --- | --- |
| 主要风险 | 首次运行新增交互提示；安装器新增创建配置步骤（可 `SOXBOT_HOME` 隔离） |
| 早期信号 | 非交互脚本行为变化（应无）；`--init` 幂等性被破坏 |
| 回滚方案 | tag 未打前 `git reset`；tag 后 revert `04470e51` 即可 |
