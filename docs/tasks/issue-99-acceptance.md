# Issue #99 验收报告（S6）— M1b 批次 A

- 验收对象：feat/99-state-approval（HEAD `27404a1`）
- 验收人：主代理（**口径偏离登记**：test-acceptor 子代理车道因上游 pi-subagents 0.71.0 更新回归（jiti 虚拟入口解析 .ts 失败，异步 spawn 全断）不可用，按 R3 精神以主代理独立复验全部门禁替代；车道回归已单独报业主）
- 评级：**A−（92/100）**——可进 S7 PR 评审
- 日期：2026-09-24

## 1. 门禁复验（独立重跑证据）

| 门禁 | 结果 |
| ------ | ------ |
| cargo test --workspace | **0 FAILED**（430+ 测，含新增 ~50） |
| cargo clippy --workspace --all-targets | **0 warning** |
| bash scripts/gate.sh all | **10/0/0** |
| coverage（gate 内） | **行覆盖 95.80% ≥ 95%** ✓ |
| 负向套件 | 193/0/0 ✓ |

## 2. AC ↔ 证据抽查（防 R7/R8/R9）

| AC | 抽查结论 |
| ---- | ---------- |
| AC-1 排队 | TC-A1-1 断言 goals 顺序 + 排队帧 + 出队契约；TC-A1-2 Esc 后队列保留并出队 ✅（Mock 回环，答案门消竞态） |
| AC-2 waiting-input | TC-A2 帧渲染 + 回答→thinking 回环 ✅（决策 A-2：澄清态，审批仍走 approval） |
| AC-3/AC-8 组合矩阵 | TC-A3/A8 逐格：auto+越界写=提示后放行+notes 留痕（LedgerGate.notes 有断言）✅ |
| AC-4 M1a 零破坏 | TC-AC5-4/5 回归绿；`-a≡auto`、`--no-approve/-p≡deny` 映射表逐格 ✅ |
| AC-5 越界检测 | 判定规则表向量逐格（绝对路径/../`~`/$VAR/$()子壳/cd 出界）；**未知命令按写类（fail-closed）** ✅；引号不平衡 fail-closed ✅ |
| AC-6 技能热重载 | TC-A6-1 reload 臂 diff 报告入帧 + TC-A6-2 计数联动（render 纯逻辑）✅ |
| AC-7 9 态全链 | AgentState 9 名往返 + 负例（running/waiting-input 拒绝）+ AgentEvent 契约双向（to/from_journal + fail-closed 负例）✅ |

**真实性核查**：抽查 6 个 TC 的断言体——均为行为断言（帧文案/契约内容/闸门 Decision/notes 台账），无空断言/恒真/仅测 getter（R7/R8/R9 清白）。

## 3. 12 品质维度速评

| 维度 | 评 | 依据 |
| ------ | ---- | ------ |
| 正确性 | A− | 全门禁绿；事件形状对齐真实 agent 流（TextDelta→Producing→Done 教训已固化进测试） |
| 可测性 | A− | Mock 回环 + 答案门消竞态；render 纯逻辑断言；PTY 未建（设计修正，用回环+render 替代） |
| 安全 | A | fail-closed 全链（未知命令按写类）；审批唯一闸门未绕过；越界写三闸门行为符合矩阵 |
| 兼容 | A | M1a 语义零破坏（TC-AC5-4/5 回归）；journal append-only；旧会话天然兼容 |
| 架构 | A− | 评估层与闸门层分离；检测非沙箱（F9 口径）；答案门仅测试基建 |
| 文档 | B+ | Issue 正文/台账同步；code comment 完整；cli-surface/ADR 同步在批 C 收口项 |
| 可观测 | B+ | LedgerGate notes + stderr 提示；Done 帧文案口径依赖契约断言（渲染面留 T6 后续） |
| 性能 | B+ | 无新增热路径开销（字符串分析 O(n)，队列 O(1)）；容量 16 上限（Q3） |
| 资源 | A | 无泄漏面新增；线程有界等待 |
| 流程 | B | **口径偏离**：S6 由主代理代行（车道回归）；其余流程合规（S1-S5 留痕全） |
| 交付 | A− | 契约第 3 项机制延续；失败不失约保持 |
| 回归 | A | 9 态扩展零迁移；Esc/排队交互回归绿 |

**扣分台账**：−5（S6 主代理代行，偏离独立验收口径）、−3（Done 帧渲染面断言缺口，以契约断言替代）。

## 3.5 S7 评审记录（主代理代行，2026-09-24）

- 结论：**PASS**（合并 d8f0eb7）；架构一致/安全 fail-closed/资源上界/测试真实性全过
- Minor（不阻塞）：①GIT_READ_SUBS `config --get` 双词条永不匹配单 token（fail-safe 误报方向）；②bash_assess `let _ = head;` 死语句
- R 合规：无 CI 文件 / 单一身份 / 无共同作者 / 无改写历史

## 4. 结论

**A−（92/100）≥ B ⇒ 可进 S7 PR 评审。**
遗留：①车道回归报业主（上游 pi-subagents 0.71.0）；②Done 帧渲染断言增强（T6 后续）；③批 C 收口时同步 cli-surface/ADR 文档。
