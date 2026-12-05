# ADR-051：双面能力注册表（CapabilitySpec）与 `/cap` `/verify` 人行面（#203）

> **状态：已裁定（业主 2026-12-05 选 A 后进入迭代执行）**。
> **关联**：Epic #202、#203、#206、#207、#204、#208；ADR-018（不静默）、ADR-037（文案表形态）。

## 1. 决策

新增 `soxbot_core::capabilities` 公共模块（**契约面扩展**，非破坏）：

1. `CapabilitySpec` + `CAPABILITIES` 静态注册表：`/` 命令面与模型工具面的**唯一真相源**。
2. `/cap`、`/verify <id|all>` 两个新 slash 命令（`SlashAction::Cap` / `SlashAction::Verify`）。
3. 能力卡片进 prompt 层 4（`BASE_PROMPT_VERSION` 8 → 9，**缓存前缀全量失效一次**——这是本
   ADR 登记的兼容性影响：所有会话的前缀缓存失效一次，无行为破坏）。
4. `scripts/check-capability-matrix.sh` 条件触发门禁（`classify-change.sh` 对
   `capabilities.rs` / `slash.rs` / 矩阵脚本自身变更机械触发；**不进 GATES_ALL**，
   沿用 `i18n`/`negative` 先例——#127 裁定「轻轨不新增门禁」）。

## 2. 兼容性影响

| 面 | 影响 | 兼容性 |
|---|---|---|
| `SlashAction` 枚举 | 新增 2 变体 | **非穷尽破坏**：下游 `match` 若无通配臂需补臂（仓库内已全部接线，TUI/CLI 编译通过） |
| prompt 层 4 | 追加 `<capabilities>` 卡片区 | 前缀缓存失效一次；六层结构与段头格式不变 |
| `COMMANDS` 补全表 | 44 → 46 | 追加，非破坏 |
| 模型工具面 | **零新增工具** | M1 只登记现有能力（不重构 vet 逻辑——#202 风险表第 1 行） |
| i18n `Key` | 新增 6 键 | 追加，非破坏 |

## 3. 三条不变式（机械判据）

- **I1 双面齐备**：`human_only=false` ⇒ `slash` 与 `tool` 都必须存在（矩阵脚本 + `audit()` 双实现，二处判据一致）。
- **I2 门禁同一**：两面走同一爆炸半径判定（G2 #206 落地）。
- **I3 证据同一**：两面产出同一 `EvidenceShape`（G3 #207 落地）。

**收紧分支**：`human_only=true` ⇒ `tool` 必须为 `None`（防模型自提权限——`policy` 唯一此类语义，`subagent_send`/`subagents`/`council`/`ask`/`tell`/`handover` 同类声明）。

## 4. 反假守卫（R3）

- 矩阵脚本 `--self-negative`：注入「只实现一面」的违规能力 ⇒ 必须检出（恒真门禁 = 伪造）。
- `/verify` 无自检 ⇒ **FAIL 而非 SKIP**（fail-closed）。
- 能力卡片禁命令语法：AC-5 机械断言（剥离 XML 标签后无 `/` 字面量）。
- 内置 prompt 段全英文判据（既有）：卡片文案英文化遵守（模型面语言纪律不破例）。

## 5. 未决（后续 Issue 承接）

- 行为级自检（真实 spawn / 真实 advisor 调用）由 #206/#207/#204 按 `selftest` 标识逐步接入。
- `council`/`ask`/`tell`/`handover` 等当前无模型面 —— `human_only=true` 是登记事实而非遗漏；
  若日后长出模型工具面，必须先改注册表（矩阵红 otherwise）。
