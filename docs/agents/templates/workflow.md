# 标准工作流（双轨：轻轨 / 发布门）

> 本文件是流程的**唯一权威定义**。`AGENTS.md` 中的表只是摘要，冲突时以本文件为准。
>
> **教训、事故记录与校准依据已下沉**到 [`appendix/lessons.md`](appendix/lessons.md) 与
> [`appendix/tuning.md`](appendix/tuning.md)：**按需读取**，不占常规上下文。
> 正文只留**规则本身 + 指针**；凡正文提到"为什么"，一律给指针，不展开。

## 1. 两条轨道

| 轨道 | 适用 | 流程 | 独立子代理 | 需业主批准 |
| --- | --- | --- | --- | --- |
| **A 轻轨**（默认） | 一切日常开发改动 | 改 → 跑受影响门禁 → 提交 | **0** | 否 |
| **B 发布门**（部署前） | 发布批次 / 部署 / 打 tag | 五步完整关卡 | **1** | **是**（唯一批准点） |

```mermaid
flowchart TD
    A["日常改动"] --> C["classify-change.sh 选门禁"] --> D["跑该门禁集合"] --> E{"全绿?"}
    E -->|否| A
    E -->|是| F["提交"] --> G{"发布触发?"}
    G -->|否| A
    G -->|是| H["release-gate.sh 五步（全量门禁 + TC 回放 + 契约检查 + 独立评审）"] --> L["版本号 + tag + Release Note"]
```

**核心原则**：流程开销随**发布风险**增长，不随**改动次数**增长。
轻轨省的是**流程开销**，不是**验证**——把验证从"每次改动"挪到"发布前集中一次"，
代价由**定期全量门禁**与**发布前冻结期**对冲（见 §2.5）。

## 2. 轻轨（A）

### 2.1 底线（不可协商，三条）

1. **禁止绕过、弱化、伪造门禁与测试**（红线 R1–R3 完好）。
2. **受影响门禁必须全绿**：受影响集合由**脚本机械选择**，不得由 Agent 自行判断"这个不用跑"。
3. **安全 / 资源类机械检查脚本必须绿**：安全不依赖"人评审"这条低效路径。

### 2.2 步骤

> **前置（仅新需求 / 模糊需求）**：先走**方案访谈**——`socratic-plan`（决策树前沿轮次 + 事实/决策二分 + 确认门）产出 `docs/tasks/plan-<slug>.md`，业主确认后 `to-backlog` 拆纵切片台账 `docs/tasks/backlog-<slug>.md`。台账条目即下面的轻轨工作单元；清晰小改无需访谈，直接进步骤 1。

1. 改动代码 / 文档。
2. `bash scripts/classify-change.sh` → 得 `track` / `contract_check` / `gates`。
3. 跑 `gates` 给出的门禁集合（**逐条**，不得挑选）。
4. 若 `contract_check=1` → `bash scripts/check-contract-compat.sh`（见 §4）。
5. **提交并落地**：轻轨改动**合并到 `main` 不需要评审**——前置条件与分支规则见 [git-conventions.md §2.1](git-conventions.md#21-轻轨的提交与合并)。

> **参考实现**：`scripts/{classify-change,check-contract-compat,release-gate}.sh` 是本仓参考实现。
> 消费方要么沿用、要么按**同样契约**自行实现（机械判定 + 二值退出码 + 固定格式摘要行）。

### 2.3 轻轨的门禁与覆盖率口径

轻轨只在**既有门禁**中做子集选择，**不引入新门禁、不放松阈值**；门禁清单与判定命令见 [testing-gates.md](testing-gates.md)。
覆盖率：新增 / 修改代码**必须**有对应测试且**不得下降**（打印数字，**不阻塞**）；发布门才恢复硬阈值（§3）。

**条件触发门禁（Issue #87 方案 C）**：`negative`（全量负例回放，`scripts/negative-tests.sh`）只由
`classify-change.sh` 对 `scripts/**` 变更机械触发（非 scripts 变更不触发），**不进** `gate.sh all` 的 GATES_ALL。
该套件有**干净树守卫** ⇒ 触发时须在**已提交树**上跑（次序：改 → 提交 → 复跑受影响门禁含 `negative`）。

**随批随跑门禁（i18n 棘轮）**：`i18n`（裸中文界面文案基线棘轮，`scripts/gate.sh i18n`）与 `negative` 的差异在于——
它**在** `gate.sh all` 的 GATES_ALL 内（0.9.0 发布门评审后业主裁定纳入，`EXPECTED_GATE_COUNT` 10→11），
轻轨下同样由 `classify-change.sh` 机械选择；判定失败即红灯，**不得**以「只是文案」为由跳过。

### 2.5 记账与定期全量门禁

- **免 Issue，但逐条记账**到 `docs/tasks/fastlane.md`（日期 / commit / 一行说明）；**发布门必须有 Release Note**（见 §3.2）。
- **定期全量门禁（不得省略）**：每个 Epic 收口、或每日，跑一次 `bash scripts/gate.sh all`。
  这是本模型唯一的"漂移探测"机制（对冲问题暴露点后移）。
- **全量门禁补跑负例（Issue #87 方案 C）**：定期全量门禁时**补跑**一次 `bash scripts/negative-tests.sh`
  （`negative` **不在** `gate.sh all` 集合内，须单独跑；全套分钟级；须在已提交树上跑——套件有干净树守卫）。

## 3. 发布门（B）

### 3.1 触发（机械可判，三者任一）

| 触发 | 性质 |
| --- | --- |
| 当前分支为 `release/*` | 机械 |
| HEAD 有 tag / 打 tag 之前 | 机械（**建议做成 pre-push 强制**） |
| 业主明示"要部署 / 要发布" | 会话约定 |

**本步骤不产生 tag、不部署**——它只回答"能不能发"。

### 3.2 五步

| # | 步骤 | 内容 | 可机械判 |
| --- | --- | --- | --- |
| 1 | PREFLIGHT | 工作区干净 + Release Note 存在（`docs/tasks/release-<version>.md`） | 是 |
| 2 | GATE-ALL | `bash scripts/gate.sh all`（全量门禁，三态） | 是 |
| 3 | CONTRACT | `bash scripts/check-contract-compat.sh`（含 conformance 回放） | 是 |
| 4 | NEGATIVE | 全量 TC 回放 | 是 |
| 5 | MANUAL | **独立评审**：自上个 tag 以来的 diff（安全 / 资源 / 架构偏离） | **否（人工）** |

第 5 步机械不可判，故**不计入 rc**，但必须在 Release Note 中登记结论与产出路径；
**未完成时不得宣称发布已通过**。

进入发布门后**只允许修复**，不允许新功能；冻结期内新增改动 ⇒ **重新起算发布门**。

### 3.3 验收口径 = 回归口径（不是"新 AC 口径"）

轻轨期没有逐改动的 Issue，因而没有逐改动的 AC。发布门验收的是**这一批改动整体**：

全量门禁绿 → 全量既有 TC 回放 → 本批 diff 独立评审 → 冒烟 / e2e 主流程 → 版本号 + Release Note。

Release Note 即本批的唯一文档产出。

### 3.4 三态语义（与 `gate.sh` 对齐）

| 状态 | 含义 | 是否阻塞 |
| --- | --- | --- |
| `failed` | 门禁判据满足但执行失败 | **阻塞** |
| `not_implemented` | 门禁判据尚未满足 | **默认不阻塞**，但必须在摘要中显式可见；`--strict` 时阻塞 |
| `passed` | 判据满足且通过 | 不阻塞 |

**理由**：未实现的门禁**不可被伪造成通过**；把它算作阻塞会让早期阶段的发布门恒红而失去信号。
是否接受由业主在该次发布中**明示**。

### 3.5 输出与判定

摘要行：`RELEASE GATE SUMMARY version=<v> passed=N failed=M not_implemented=K manual=L skipped=S`。
`failed > 0` ⇒ 阻塞；`--strict` 且 `not_implemented > 0` ⇒ 阻塞。

## 4. 不可逆面（契约类）改动

### 4.1 清单

单一真相源 = `scripts/classify-change.sh` 内的**常量**。
**文档不得复制清单**——查看用 `bash scripts/classify-change.sh --print-sensitive`。

### 4.2 处置

不可逆面**不阻断轻轨**，但同一 commit 内必须附带兼容 / 迁移处理，
并由 `bash scripts/check-contract-compat.sh` 判定 rc（0 才可提交）。

兼容说明的载体：`docs/schema/**` 或 `docs/design/decisions/**`（ADR）的改动。
**治理类**不可逆面（标准与门禁脚本本身）不要求兼容说明。

### 4.3 机械近似边界（如实标注，不得越读）

未引入 `buf breaking` 之前，字段级检查只覆盖「字段号消失未 `reserved`」与「字段类型变更」
两类机械可判形态，**不覆盖**语义级兼容。
其结论**不得**被表述为"协议兼容性已证明"。

## 5. 失败与回流

| 失败位置 | 处理 |
| --- | --- |
| 轻轨：受影响门禁红 | 继续修，**禁止降低阈值 / 弱化断言**；阈值调整须业主批准并记录 |
| 轻轨：契约检查红 | 同 commit 内补兼容说明或迁移处理，重新判定 |
| 发布门：任一机械步骤红 | 修复后**重跑整个发布门**（不得只重跑失败步） |
| 发布门：MANUAL 评审有 finding | 修复 → 重新评审；同一 finding 复发须记录根因 |
| 定期全量门禁红 | 立即定位并修复；不得带着红灯进入下一批 |
| 流程被绕过 | 立即停止并记录；按 [testing-gates.md](testing-gates.md#5-评分与扣分) 扣分并说明整改 |
| 改动在发布门之后又发生 | 重新起算发布门（§3.6） |

> 门禁原则：门禁只能"通过"或"阻塞"，**不存在"带病通过"**。
>
> 有 Issue 的项目：每个 Issue 必须有终态（完成关闭 / 业主决定丢弃关闭），不留孤儿；
> 每次会话开始先 `gh issue list --state open` 检查。细则见 [issue-guide.md](issue-guide.md#9-issue-生命周期与关闭纪律)。

## 6. 角色挂载（按轨道）

| 轨道 | 子代理数 | 角色 |
| --- | --- | --- |
| **A 轻轨** | **0** | 主 Agent 直接实现；自审即可 |
| **B 发布门** | **1** | **一次独立评审**：验收 + PR 评审可合并为同一第三方（独立于实现者） |
| 大设计讨论 / 高风险方案 | 按需 | `issue-reviewer`（只读、独立） |

变化点（相对旧模型）：

- `issue-reviewer` **不再是每个 Issue 强制**；它现在服务于**发布门**与**大设计讨论**。
- `test-acceptor` 与 `pr-reviewer` 在发布门**可合并为一次独立评审**；
  高风险批次（触及不可逆面）建议仍然分开。
- 完整角色定义、模型与权限边界见 [roles.md](roles.md)。

## 7. 交付物清单（DoD）

| 轨道 | 交付物 | 存放位置 |
| --- | --- | --- |
| A 轻轨 | 代码 + 对应测试 + 受影响门禁全绿 | 仓库 + `docs/tasks/fastlane.md` 记账 |
| B 发布门 | Release Note（含 MANUAL 评审结论与路径）+ 全量门禁绿 + 版本号 | 仓库 + `docs/tasks/release-<version>.md` + tag |

发布门后的收尾：合并 / 推送 tag / 归档 / 按 [git-conventions.md](git-conventions.md#5-版本号) 递增版本号；
**合并后删除分支**（`git branch` 无残留、远端 `git ls-remote --heads origin` 仅 `main` 与 `release/*`）。

## 8. 相关文档

> **链接约定**（真源在仓库，故按**仓库布局**写相对链接）：同级 / 下层用相对链接；项目侧产物（根 `AGENTS.md`、
> `.github/`、`docs/tasks/`）一律写**纯文本路径**。安装布局缺陷见 [appendix/lessons.md §9](appendix/lessons.md#9-已知缺陷标准安装布局比真源浅一层)。

- 角色与模型：[roles.md](roles.md)
- 测试门禁、覆盖率与评分：[testing-gates.md](testing-gates.md)
- Issue 写法与模板（有 Issue 的项目）：[issue-guide.md](issue-guide.md)
- 任务追踪：[task-tracking.md](task-tracking.md)
- Git / Commit / PR / 版本号：[git-conventions.md](git-conventions.md)
- 红线与禁止事项（标准安装面）：[../../principles/red-lines.md](../../principles/red-lines.md)
- **教训** / **子代理校准依据**：[appendix/lessons.md](appendix/lessons.md)、[appendix/tuning.md](appendix/tuning.md)

## 9. 非交互与自动化

> 本节条款串是 **Issue #13 的逐字契约**（断言 `TC-13-4` / `TC-13-5`）：**改词即使契约失效**，须先立 Issue。

### 非交互与自动化（契约条款）

- **条款 A（只读启动白名单）**：非交互/自动化场景一律以只读白名单启动：
  `pi -p --tools read,grep,find,ls`。
- **条款 B（fail-closed）**：需写操作的自动化必须在**已获批准**的会话内运行；
  **无审批通道时不可批准，故拒绝执行**。裁决链逐字为：**无审批通道 → 不可批准 → 拒绝执行**。
- **例外（只读列举类会话）**：`subagent action=list` 等列举类会话**允许以登记工具集**启动；
  登记工具集 = `subagent,read`。
- **逃生（唯一）**：`-nc`（不加载上下文文件）；**使用时必须在关联 Issue 留痕**。
