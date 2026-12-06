# ADR-053：Lane C 文案 i18n 化（棘轮修复）——白名单锚点形态变更

- 状态：已采纳（2026-12-06）
- 关联：ADR-052（Lane C 硬拒）、Issue #206 后续、Epic #202
- 判据：`contract_check=1`（tools 公共面文案形态变更）

## 背景与问题

ADR-052 落地时，Lane C 拒绝理由把「英文标签 + 中文可逆性依据」写成单一中文字符串
（如 `L3 rm -rf 工作区外递归删除：目标不可恢复`）。这违反本仓库两条既有纪律：

1. **i18n 棘轮**：用户面文案必须出自 `i18n::Key` 文案表（en/zh/ja 三语），不得在
   代码里内联中文串（`gate.sh locale-robust` 判据）；
2. **内置 prompt 段全英文**（#203 实测拦截的同类判据）。

## 决定

1. 中文可逆性依据移入 `i18n::Key` 文案表（`BlastLaneWhyPushForce` …
   `BlastLaneWhyKillOther` + `BlastLaneBNote` 三语齐备）；
2. `LANE_C_PATTERNS` 表项改为三元组 `(模式, 依据键, 英文标签)`；英文标签
   （`L1 git push --force` 等）**保留为追溯锚点**——`check-lane-c.sh` AC-6 白名单
   比对、`/verify` 输出、台账留痕共用此形态；
3. `lane_c_reason` 返回 `<英文标签>：<中文载荷>`（语种策略单一真源：审批面恒
   `Lang::Zh`，同 `approval.rs` 判例）；行为断言 `t196_m2_stack_modes` 的
   `Lane C` + `L3` 匹配继续成立，语义零变化；
4. `APPROVED_LANES` 清单同步为英文标签形态（脚本内注释标注中文对照位置）。

## 影响与不变量

- **硬拒语义零变化**：`LaneCPattern` 六个匹配式逐字节未动；负例集 0 误伤断言通过；
  六档 × 白名单行为断言通过。
- **AC-6 阈值不可单方调宽**：清单只是形态迁移（中文→英文标签），条目一一对应；
  任何条目增删仍须业主明示确认。
- 删除 `LANE_C_LABELS` 冗余常量（无消费方；锚点在模式表内）与无消费方的
  `LANE_B_NOTE`。

## 后果

- Lane C 拒绝文案从此三语可用；en/ja 面供后续面（模型卡片、S 层报告）消费。
- `check-lane-c.sh` ③ 的 grep 锚点从中文形态切换为英文标签形态——属形态变更，
  已在本 ADR 留痕，非静默。
