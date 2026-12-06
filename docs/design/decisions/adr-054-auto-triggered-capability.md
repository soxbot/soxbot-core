# ADR-054: 学习边自动触发型能力——I1 双面判据的第三形态

- 状态: Accepted
- 日期: 2026-12-06
- 关联: #208（Epic #202 M4）、#203（能力注册表）、ADR-051（注册表与双面性）

## 背景

#203 建立 I1 双面齐备判据：能力必须同时具备 `/` 显式面与模型工具面（`human_only=true`
除外）。#208 引入学习边（learning edge）能力：run 结算后自动蒸馏约束回注 brief，
**设计上既无模型工具面（自动触发，模型不选择它）也无人类介入面（零介入裁决）**。

若强制套用 I1 原判据，学习边无法登记；若登记为 `human_only=true`，则语义错误
（它不是人类专属，而是无人触发）。

## 决定

`CapabilitySpec` 新增 `auto_triggered: bool` 字段，I1 扩展为三形态：

1. `human_only=true` ⇒ `tool=None`（防模型自提权限；显式面必须存在）；
2. `human_only=false, auto_triggered=false` ⇒ slash + tool 双面齐备（原 I1）；
3. `human_only=false, auto_triggered=true` ⇒ slash 验证面（`/verify`）+
   证据面（`EvidenceShape::JournalTail`）必须存在，工具面必须缺席。

形态 3 的「双面」= 验证面 + 证据面。audit() 与 check-capability-matrix.sh
同步实现三形态（两处判据一致——单一真相源纪律）。

## 影响

- 注册表 10→11 项；能力卡片进 prompt 层 4（黄金快照同步，字面量钉死）；
- `/verify learning_edge` 自检 = 蒸馏/配额/衰减全链行为断言（AC-3/AC-4）；
- 矩阵归类文档 §1/§3 更新（11 项 + `/cap` 归类补充）。

## 理由

自动触发型能力是编排系统的必然形态（学习边、未来的自动衰减等）。给它们一个
显式登记形态而非塞进 human_only，保住的是：注册表仍是唯一真相源、矩阵门禁
仍能机械核对、`/verify` 仍 fail-closed。三个形态各有独立不变量，混用任何一个
都会让某个不变量失去机械判据。
