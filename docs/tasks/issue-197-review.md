# Issue #197 评审报告（S2）

- 评审模型：**主 Agent 代评（偏离 roles.md §2 的 glm-5.3 锁定）**——本会话无 delegate/runs 工具，无法挂载 issue-reviewer 子代理；业主 2026-11-26 会话内明示选择代评（选项 A）。评审强度折扣如实登记：单一评审者、无独立模型交叉。
- 评审对象：Issue #197 正文（立案版，187 行）+ 本地台账 `issue-197.md`
- 评审结论：**需修改**（0 blocker / 2 major / 3 minor）
- 产出文件：`docs/tasks/issue-197-review.md`（本文件）

## Findings

| # | 严重级别 | 位置 | 问题 | 影响 | 建议 |
|---|----------|------|------|------|------|
| F1 | major | §4.2 / §4.5 / D2 / AC-2、AC-3 | **Unclear 判定通道双轨矛盾（契约级）**：正文把 `unclear` 放进 choice 候选集（三目），同时 companion Noul 又判「是否恰有一个选项适用」⇒ Unclear 有两个来源且正文未定义以哪个为准。spike 判例（`spikes/jev-classify/src/main.rs:173-174`：choice **永远有值**，采信与否由 companion noul 决定；候选集只含真实选项）下，「无选项适用」正是 Noul 的判定面——若 `unclear` 本身是候选项，Noul 的「恰有一个适用」判定被架空，且 `noul ≤ 0.3 / 0.3~0.7 / > 0.7` 三分支与 choice 结果的组合矩阵未定义 | 实现者会自行发明组合逻辑；「全部不适用」场景可能静默误判为 Classified（spike 已实证 choice 会硬选） | choice 候选集收敛为 **trivial / work 两目**；Unclear **唯一来源 = companion Noul**（≤0.3 无适用 / 0.3~0.7 中间带）。业主拍板的「三目」指**路由结果三态**，不是 choice 候选数——此修正是对 D2 的正确技术落实，非推翻 |
| F2 | major | §4.3 vs AC-9 / TC-AC9-1 | **AC-9 的独立开关旋钮未定义**：AC-9 要求 TUI 显示「可独立关闭」，但 §4.3 config 段只有 `provider/apiKeyRef/enabled/cheapModel/threshold`，无 TUI 显示旋钮字段 ⇒ AC-9 的 Given 无法成立、TC-AC9-1 不可判定 | 实现时字段名与缺省值无约定，验收无判据 | §4.3 补 `intentRouting.showInTui`（缺省 true：启用路由即显示；显示开关 ≠ 路由开关） |
| F3 | minor | §5 TC 表 | TC-AC8-2 实质是 **AC-2 的 live 版**（真机命中路由走 cheapModel），挂在 AC-8（出域最小化）名下造成 AC→TC 映射失真 | 验收对账时 AC-8 有 2 条 TC 而 AC-2 的 live 面缺席 | 改名 `TC-AC2-2` 并注明 live 门禁 |
| F4 | minor | §1 / §4.4 | B1「每轮路由」与「run 入口解析一次、整 run 复用」的**对应关系未钉板**：若 run ≠ 单用户轮，两措辞矛盾 | 实现者可能做成跨用户轮复用判定 | 加一句钉板：run = 单用户轮处理周期（`run_with_history` 每用户轮调用一次），故「每 run 一次判定」与 B1 等价；工具轮跟随即 AC-5 |
| F5 | minor | §4.2 / §4.3 | 超时默认 800ms 在 config 段**无对应字段**，R3 缓解措施「实测后可关」缺调节旋钮 | 实测调优需改代码 | §4.3 补 `intentRouting.timeoutMs`（缺省 800） |

## 主 Agent 复核台账（可复现）

- **F1**：`spikes/jev-classify/src/main.rs` 173-174 行「choice 永远有值（可能硬选错）；采信与否由 companion noul 决定（官方三分支）」+ 官方判例（台灯消息 0.96 硬选 desk_pro）⇒ 候选集含 `unclear` 与 Noul 判定面冲突，成立。
- **F2**：对 Issue 正文 §4.3 jsonc 段逐字段核对——无任何 TUI 旋钮 ⇒ AC-9 Given 悬空，成立。
- **F4 前置事实**：`self.model` 5 处使用点（run.rs 526/533/539/716/753）全部位于 `run_with_history`（485 起）单一函数体（716/753 在其内部闭包）⇒ 局部变量 `active` 方案可行；「run = 单用户轮」的对应关系需在正文钉死措辞（min 或实现时以 journal 时序验证）。
- **事实断言核验（评审前完成，5/5 吻合）**：`ModelDef.supports_tools`（provider/config.rs:84）、`ModelDef.rank`（config.rs:90）、明文 key 拒载（runtime/config.rs 1546-1550 判例）、0.7/0.3 三处一致、`self.model` ×5 吻合。

## 待业主确认（≤3，各带默认推荐）

| # | 事项 | 选项 | 影响 | 默认推荐（业主不回复则按此执行） |
|---|------|------|------|------|
| 1 | F1 修复方式 | (a) 候选集收敛 trivial/work 两目，Unclear 唯一来源 = Noul (b) 保留三目候选集，Noul 只判「恰有一个适用」（组合矩阵需另行定义） | 映射复杂度 vs 业主「三目」字面 | **(a)**——三目指结果三态，spike 契约直接复用 |
| 2 | AC-9 旋钮（F2） | (a) `showInTui` 缺省 true (b) 缺省 false | 启用即见 vs 最小呈现 | **(a)** |
| 3 | 超时旋钮（F5） | (a) `timeoutMs` 可配置缺省 800 (b) 固定 800 不可配 | 灵活 vs 配置面最小 | **(a)** |

## 结论与流转

- **结论：需修改**（0 blocker / 2 major / 3 minor）。
- 处置：主 Agent 已按 F1–F5 同轮修订 Issue #197 正文（评论「S2 修订」留痕），待业主确认项按默认推荐先行落入、业主可随时推翻。
- 门禁纪律：**major 未清零前不进 S3**（issue-guide §5）——F1/F2 修订后即清零；F3–F5 为 minor 不阻塞。
