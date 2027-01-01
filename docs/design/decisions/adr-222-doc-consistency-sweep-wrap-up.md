# ADR-222：文档 ⇄ 实现一致性自查线收官（三个新维度均 0 缺陷）

- 状态：accepted（轻轨，`contract_check=0`，2027-01-01）
- 关联：ADR-152…221（这条线的 20+ 轮）· `scripts/check-doc-flags.sh`（12 判据）

## 1. 为什么写这份

ADR-193 已做过一次「收官总结」，但之后又做了 28 份 ADR（194–221）。本轮**又探了 3 个
新维度、结果全部 0 缺陷** ⇒ 按上一轮的承诺（「若挖不出就直接报这一族收尾，不硬造工作」），
把结论落成文，免得下次再查一遍。

## 2. 本轮探的 3 个维度（全部 0 缺陷）

| # | 维度 | 实测 | 结论 |
| --- | --- | --- | --- |
| ① | **文档里的配置键 ⇄ `known_keys()`** | 抽到 81 个键名；`docs/user` + `docs/schema/config` 里 **35 个** camelCase 不在 `known_keys` —— 但逐个看**全是别的东西**：`models.json` 字段（`apiKey`/`apiVersion`/`contextWindow`/`supportsTools`/`thinkingMode`）、keybindings 动作名（`searchToggle`/`pageUp`/`halfPageUp`/`modelNext`…） | **不是配置键** ⇒ 无缺陷。**该维度不成立**（`known_keys` 只覆盖 `config.json`，而文档里同形的 camelCase 混着另两套 schema） |
| ② | **文档里的环境变量 ⇄ 代码** | 文档提到 16 个 `SOXBOT_*`；5 个不在 `crates/` ⇒ 查 `scripts/` 与 `web/` 后 **4 个真实存在**（`SOXBOT_ALLOW_DIRTY`/`SOXBOT_INSTALL_DIR`/`SOXBOT_NEG_NO_CACHE`/`SOXBOT_VERSION`）；剩 1 个 `SOXBOT_NO_INIT` 出现在 `docs/tasks/release-0.11.1-review.md` 的**评审建议**里（原话「或提供 `SOXBOT_NO_INIT=1` 跳过开关」）⇒ 是**提议**不是承诺 | **0 缺陷** |
| ③ | **`docs/schema/protocol` 的 proto 字段名 ⇄ proto** | 抽到 211 个 proto 字段名；文档里 22 个 snake_case 不在其中 —— 抽查全是 **Rust 函数名/概念名**（`ask_peer`/`handover_to_peer`/`rpc_call`/`by_session`/`queued_tasks`/`known_keys`/`scan_peers`…） | **不是 proto 字段** ⇒ **0 缺陷** |

（上一轮 ADR-221 已探「行号引用」：243 条但**活文档 0 条** ⇒ 不判。）

## 3. 收官判据（凭什么说挖尽）

- **可机械判定的形态已全部落地为 `doc-flags` 的 12 条判据**（旗标 / ADR 索引+死链 /
  相对链接 / 子命令 9+15 / 协议锚点 / schema 标识符 / 目录 README / self-sha256 /
  外部依赖台账 / 威胁矩阵语义锚 / 文档承诺路径（7 前缀 9 后缀）/ markdown 锚点），
  带 **17 臂 `--self-negative`** 反假自检。
- **近 4 个新维度全部 0 缺陷**（行号引用、配置键、环境变量、proto 字段名）——
  与 ADR-193 的收官判据同型：**新一批探不出东西了**。
- 剩下探不动的都是**语义正确性**（判据只能查名字/存在性/结构，查不了「这句话说得对不对」）
  与**历史记录**（`docs/tasks/**`、ADR 正文的当时事实）—— 两者都不该做判据。

## 4. 还没关的两条（如实）

- **`red-lines.md` §1 的 13 条旧 R 未重写**（只加了状态标注）—— 需业主裁定（删旧条 / 逐条改写 / 保持现状）。
- **残留 worktree `sox.bot-gui`**（分支 `feat/gui-surface` 已合并、worktree 干净）—— 需业主决定是否清。

这两条都是**要业主拍板**的，不是我这边可自主推进的。
