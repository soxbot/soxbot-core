# ADR-044: M2 — plan 模式 bash 只读白名单 + /debug /review 升级重估

- 状态：**accepted**（业主裁定通过，M2 已落地：#188 `b3d389c` / #189 `c0a3876` / #190 `143f6ff`）
- 日期：2026-11-20
- 关联：ADR-043（会话级模式切换，M1 已落地 `ef41a04`/`7b2d1f5`）；ADR-031（bash 审批闸门与 `assess_bash`）；#123 F-4（围栏教训）；#185（工具围栏现状）

## 1. 背景与问题

ADR-043 裁定 2=A：plan 模式下 bash **整组禁用**（请求面裁减 + 执行面 `ModeBlocked`）。M1 已落地。负面清单明记：整组禁用损失便利（模型在 plan 模式下无法跑 `ls`/`cargo test` 等只读探查），白名单只读可部分弥补——M2 议题一。

议题二：ADR-043 §2.1 裁定 `/debug` `/review` 保持技能注入。M2 重估：是否有真实安全代价需升级为模式。

## 2. 决策（建议案，待批）

### 2.1 议题一：plan 模式 bash 只读白名单（建议：落地，双层判定）

plan 模式下 `bash` 从「整组禁用」改为「只读白名单放行」。**单一判定源 = 既有 `assess_bash`**（ADR-031 已有 fail-closed 白名单：`READ_COMMANDS` + `GIT_READ_SUBS` + 引号失衡/未知命令/重定向 ⇒ 写类），不另建白名单表。

但 `assess_bash` 在 ADR-031 语境只是**审批参考**（最终由 `approve_bash_assessed` 兜底），直接当 plan 模式唯一防线有一个已知缺口：`READ_COMMANDS` 内命令的 flag 级写面——`find -delete` / `find -exec rm` / `awk 'system(...)'` 会被判「只读」误放行。

**双层判定（plan 模式专用）**：

1. **层一**：`assess_bash(cmd).write_class == true` ⇒ 拒（既有白名单，零改动；已覆盖文件重定向 `>` `>>`、引号失衡、未知命令、子壳展开等 fail-closed 判据）；
2. **层二（新增 plan-mode flag 扫描，层一的真实增量）**：命令位在 `READ_COMMANDS` 内但其 flag 携带写面时拒——`sort` 的 `-o` / `--output`、`find` 的 `-delete` / `-exec` / `-execdir` / `-fprint`（含 `-fprintf`/`-fls` 前缀族）、`awk` 段含 `system(` / `open(`。黑名单显式登记、fail-closed（层一白名单内命令的隐性写 flag 是唯一漏面，黑名单方向宁可误拒）。注：`xargs` 不在 `READ_COMMANDS` 内，层一 fail-closed 已把一切 xargs 用法（含管道代执行）判写类，层二无需覆盖。

放行口径：双层全过 ⇒ `bash` 正常执行（仍走既有审批闸门，审批链不旁路）；任一命中 ⇒ `ToolErrorKind::ModeBlocked`（复用 #185 的 `TeMsg75` 形态，fail-loud、模型可感知）。

**接线点（三面同源，#185 形态）**：

- **执行面**：`registry.rs::execute` 的围栏臂改判——`bash`/`bash_bg` 组从「plan 一律拒」改为「plan + 双层白名单判定」，判定函数 `plan_bash_allowed(cmd: &str) -> bool` 单点真源（`bash_assess.rs` 内）；
- **请求面**：`active_tool_defs` 的 plan 裁减同步——`bash` 工具描述在 plan 模式下附注「只读命令可用」，工具本体保留（模型可见可调，写命令会被拒并引导）；
- **prompt 面**：`assembly.rs` 层 6 模式段文案更新——从「bash 不可用」改为「bash 仅限只读命令」；i18n 三语同步。

**不选**：另建 plan 专用白名单表（两表漂移风险）；flag 级白名单（枚举不全即漏，fail-open 方向）。

### 2.2 议题二：/debug /review 升模式（建议：维持技能注入，不升级）

ADR-043 §2.1 的判据是「有真实安全代价的语义才升级为模式」。重估：

- `/debug`（systematic-debug）：流程指导，无禁写语义——调试恰恰**需要**写（改代码验证假设），升 plan 类模式语义矛盾；
- `/review`（code-review / pr-review）：评审可改动面差异大（只读评审 vs 修复建议落地），业主已裁定 `/review` fail-loud 歧义不别名（1=C），模式化会叠加第二层歧义；
- 技能注入的漂移代价已由 M1 实测可接受（一次性流程指导，无安全后果）。

**结论：维持 ADR-043 裁定，M2 不为二者立模式。** 若未来出现「review 模式禁写」的真实需求，另立 ADR。

### 2.3 里程碑与验收口径（建议）

- **M2-A**：`plan_bash_allowed` 双层判定 + 单测（放行/层一拒/层二 flag 拒/`bash_bg` 同链）；
- **M2-B**：三面接线（执行面围栏改判 + 请求面描述 + prompt 文案三语）+ 测试更新（#185 的 plan 整组拒测试改为白名单口径）；
- **M2-C**：真机 PTY 冒烟（plan 下 `ls` 放行、`rm` 拒、`find -delete` 拒）+ 证据目录；fastlane 记账；Issue 闭合。

## 3. 备选方案与否决理由

| 方案 | 否决理由 |
| --- | --- |
| 维持整组禁用（不实施白名单） | 便利损失真实存在（plan 模式无法探查构建状态），且既有 `assess_bash` 白名单可直接复用，成本远低于收益 |
| flag 级白名单（枚举只读 flag） | fail-open 方向，枚举不全即漏写——安全判定不得 fail-open |
| `/debug` 升模式 | 调试需要写面，模式禁写语义与调试目标矛盾 |
| `/review` 升模式 | 业主已裁定 1=C fail-loud；模式化叠加歧义，无安全收益 |

## 4. 风险与缓解

- `assess_bash` 未来若被 ADR-031 侧修改（如 `READ_COMMANDS` 增删），plan 白名单口径随之变化——接受：单一判定源正是设计意图，两侧同表无漂移；测试钉住代表性命令集防意外。
- 层二黑名单漏新 flag（如 `find -fprintf`）：接受（plan 模式残留写路径的后果是评审/方案阶段偶发写入，业主在环可纠正；非静默，工具回显可见）。
- 回滚：M2 全部改动可独立 revert（不改 schema、不动 DB、不破快照）。

## 5. 待验证事项

- `cargo llvm-cov` 下 `plan_bash_allowed` 覆盖率 ≥ 阈值且不降；
- 黄金快照 TC-AC3-2/4 零破坏（模式段仅文案变更，仍在层 6 前缀外）；
- 真机冒烟三项（放行/拒/flag 拒）全 PASS 后证据入库。
