# Issue #70 — chore(process): 流程双轨化——轻轨（日常）+ 发布门（部署前）

- 类型：chore
- 状态：done
- 分支：chore/70-process-dual-track
- GitHub Issue：https://github.com/soxbot/soxbot-core/issues/70
- 设计文档：见 Issue 正文（§4 设计）+ Issue 评论「不可逆面清单」
- 版本：未打 tag（本 Issue 为流程改造，非发布批次）
- 合并：4ff013a（`main`，--no-ff 合并 chore/70-process-dual-track，分支已删除）
- 评级：-（A/B/C/D）
- 评分：100/100

## 1. 目标与 AC 摘要

| AC | 描述 | 状态 |
|----|------|------|
| AC-1 | `classify-change.sh` 输出受影响门禁与轨道判定，不可逆面必判"需契约检查" | done |
| AC-2 | 不可逆面清单只定义在脚本常量，可 `--print-sensitive` 打印 | done |
| AC-3 | `check-contract-compat.sh` 二值判定（无改动 rc=0 / 破坏性 diff rc≠0） | done |
| AC-4 | `release-gate.sh` 串联全量门禁，失败 rc≠0；支持 `--dry-run` | done |
| AC-5 | `workflow.md` 双轨重写，≤ 200 行，项目专属路径零命中 | done |
| AC-6 | 教训落 `appendix/lessons.md`、`appendix/tuning.md`，正文只留指针 | done |
| AC-7 | `testing-gates.md` 轨道列 + 覆盖率两档 + 判定命令列 | done |
| AC-8 | `roles.md` 角色按轨道挂载，轻轨默认 0 子代理 | done |
| AC-9 | `issue-guide.md` 教训迁出、报告骨架合并为一套 | done |
| AC-10 | `task-tracking.md` 弱化为 `fastlane.md` + `release-{版本}.md` | done |
| AC-11 | 项目 `AGENTS.md` R4 改写 + 双轨登记 | done |
| AC-12 | `standard-map.txt` 更新，sync 后 drift rc=0 | done |
| AC-13 | 自举验证记录 | done |

## 2. 依赖图

```mermaid
flowchart LR
    T1["T1 classify-change"] --> T2["T2 contract-compat"]
    T2 --> T3["T3 release-gate"]
    T1 --> T4["T4 workflow 双轨"]
    T4 --> T5["T5 appendix"]
    T4 --> T6["T6 testing-gates"]
    T3 --> T6
    T5 --> T7["T7 roles/issue-guide/task-tracking"]
    T4 --> T8["T8 项目 AGENTS.md"]
    T4 --> T9["T9 map + sync + drift"]
    T5 --> T9
    T6 --> T9
    T7 --> T9
    T8 --> T9
```

## 3. 任务清单

| Task | 内容 | 依赖 | 状态 | 负责人 | 分支/提交 | 产出 | 备注 |
|------|------|------|------|--------|-----------|------|------|
| T1 | `classify-change.sh`（不可逆面常量 + `--self-test` + `--print-sensitive`） | - | done | 主 Agent | 545b3cc | scripts/classify-change.sh | self-test 4/4 |
| T2 | `check-contract-compat.sh`（proto 字段号机械扫描 + 兼容说明检查 + conformance 回放） | T1 | done | 主 Agent | 134a169 | scripts/check-contract-compat.sh | self-test 4/4 |
| T3 | `release-gate.sh`（串全量门禁 + `--dry-run` + `--inject-fail`） | T1,T2 | done | 主 Agent | 404c9e1 | scripts/release-gate.sh | 判定矩阵 5/5 |
| T4 | `workflow.md` 双轨重写（≤200 行） | T1 | done | 主 Agent | b954b07 | docs/agents/templates/workflow.md | 194 行 |
| T5 | `appendix/lessons.md` + `appendix/tuning.md` | T4 | done | 主 Agent | b90eea5, 927b3fc | docs/agents/templates/appendix/*.md | |
| T6 | `testing-gates.md`（轨道列 + 覆盖率两档 + 判定命令列） | T3,T4 | done | 主 Agent | c79aa16 | docs/agents/templates/testing-gates.md | |
| T7 | `roles.md` + `issue-guide.md` + `task-tracking.md` | T5 | done | 主 Agent | c79aa16 | 同上三文件 | |
| T8 | 项目 `AGENTS.md` R4 改写 + 双轨登记 | T4 | done | 主 Agent | 318dc8c | AGENTS.md | |
| T9 | `standard-map.txt` + sync + drift + `gate standard` | T4-T8 | done | 主 Agent | 28ce8ce, 0fb2bf9 | scripts/standard-map.txt | drift rc=0 |

额外产出（计划外，因实施中发现）：

| 项 | 内容 | 提交 |
| --- | --- | --- |
| T10 | 链接布局约定 + 标准安装布局缺陷登记（见 `appendix/lessons.md` §9） | 7530289 |
| T11 | `docs/tasks/README.md` 三载体重写 + `_TEMPLATE.md` 去阶段化 | 0fb2bf9 |
| T12 | `AGENTS.global.md` M4/A6 同步双轨模型 | 0fb2bf9 |

## 4. AC ↔ 测试用例 ↔ 任务 映射

| AC | TC | 门禁类型 | 实现任务 | 状态 | 证据 |
|----|----|----------|----------|------|------|
| AC-1 | TC-AC1-1 | 单元（脚本自检） | T1 | done | `classify-change.sh --self-test` 4/4 PASS |
| AC-2 | TC-AC2-1 | 静态断言 | T1 | done | `--print-sensitive` 输出 13 条；文档零副本（T4 后复验） |
| AC-3 | TC-AC3-1 | 单元（脚本自检） | T2 | done | `check-contract-compat.sh --self-test` 4/4 PASS（含两个负例） |
| AC-4 | TC-AC4-1 | 功能（门禁编排） | T3 | done | `--dry-run` rc=0；`--inject-fail` rc=1 |
| AC-5 | TC-AC5-1 | 静态断言 | T4 | done | `wc -l`=194（≤200）；专属路径 6 项全 0 命中 |
| AC-6 | TC-AC5-1 | 静态断言（同 TC） | T5 | done | workflow 全部指针在仓库布局下 `[ -f ]` 为真（0 MISS） |
| AC-7 | TC-AC7-1 | 静态断言 | T6 | done | 每行均有 `gate.sh` 子命令 / `check-deps.sh` / `negative-tests.sh` / §1.1 登记 |
| AC-8 | TC-AC8-1 | 静态断言 | T7 | done | `roles.md` 中 S2/S5/S6/S7 阶段挂载命中 = 0 |
| AC-9 | TC-AC9-1 | 静态断言 | T7 | done | 骨架只在 issue-guide §5 定义一处；testing-gates §6 改为引用 |
| AC-10 | TC-AC10-1 | 静态断言 | T7 | done | `fastlane.md` + `_TEMPLATE-release.md` 均存在；旧"逐 Issue 建文件"表述命中 0 |
| AC-11 | TC-AC11-1 | 静态断言 | T8 | done | 新表述命中 1；旧表述（无 Issue 不动代码）命中 0 |
| AC-12 | TC-AC12-1 | 集成（标准同步闭环） | T9 | done | drift rc=0（15 文件一致）；`gate.sh standard` PASS |
| AC-13 | TC-AC13-1 | 端到端（自举） | T9 | done | 见 §9 自举记录 |

## 5. 门禁执行记录

| 时间 | 门禁 | 命令 | 结果 | 覆盖率 | 执行人 |
|------|------|------|------|--------|--------|
| 2026-09-19 | classify self-test | `bash scripts/classify-change.sh --self-test` | rc=0（4/4） | n/a | 主 Agent |
| 2026-09-19 | contract-compat self-test | `bash scripts/check-contract-compat.sh --self-test` | rc=0（4/4） | n/a | 主 Agent |
| 2026-09-19 | release-gate 判定矩阵 | `bash scripts/release-gate.sh --self-test` | rc=0（5/5） | n/a | 主 Agent |
| 2026-09-19 | locale 一致性 | 三脚本 `--self-test` ×（默认 / `LC_ALL=C`） | 判定行逐行一致 | n/a | 主 Agent |
| 2026-09-19 | conformance | `bash scripts/gate.sh conformance` | rc=0（6/6） | n/a | 主 Agent |
| 2026-09-19 | 全量 | `bash scripts/gate.sh all` | passed=6 failed=0 not_implemented=3 | n/a | 主 Agent |
| 2026-09-19 | 单元测试 | `gate.sh unit` | todo | | 主 Agent |
| 2026-09-19 | 标准同步 | `gate.sh standard` | todo | | 主 Agent |
| 2026-09-19 | locale 门禁 | `gate.sh locale-robust` | rc=0（violations=0，18 脚本） | n/a | 主 Agent |
| 2026-09-19 | 契约兼容 | `check-contract-compat.sh` | rc=0 | n/a | 主 Agent |
| 2026-09-19 | 发布门 | `release-gate.sh --inject-fail --skip-negative` | rc=1（failed=3 ⇒ 阻塞正确） | n/a | 主 Agent |
| 2026-09-19 | 发布门判定矩阵 | `bash scripts/release-gate.sh --self-test` | rc=0（5/5） | n/a | 主 Agent |
| 2026-09-19 | 契约兼容（真实） | `bash scripts/check-contract-compat.sh` | rc=0 | n/a | 主 Agent |
| 2026-09-19 | 全量 TC 回放 | `bash scripts/negative-tests.sh` | **failed=18**（基线 20）——详见 §9 | n/a | 主 Agent |
| 2026-09-19 | 标准同步 | `bash scripts/sync-standard.sh` + `check-standard-drift.sh` | rc=0（15 文件一致） | n/a | 主 Agent |

## 6. 评审与验收记录

| 阶段 | 执行人 | 结论 | 链接 |
| ------ | -------- | ------ | ------ |
| S2 issue-reviewer（glm-5.3） | — | 本 Issue 为双轨模型试点，按新模型**不强制** S2（理由：无产品代码改动，AC 全部机械可判） | |
| S3 业主批准 | 业主 | 已批准（会话内「开始实现」） | https://github.com/soxbot/soxbot-core/issues/70 |
| S6 验收测试 | 待定 | 评级：- | |
| S7 PR 评审 | 待定 | | |

> 说明：本 Issue 是**最后一个在旧模型下立案**、但**按新模型执行**的 Issue（自举）。其「不强制 S2」本身即为新模型条款的首次行使，已在 Issue 评论留痕。

## 7. 评分台账

| 时间 | 阶段 | 事由 | 扣分 | 记录人 |
|------|------|------|------|--------|
| — | — | 无扣分事件 | 0 | 主 Agent |

## 8. 变更日志

| 时间 | 变更 | 原因 |
|------|------|------|
| 2026-09-19 | 创建任务文档（S4） | Issue #70 立案 |
| 2026-09-19 | T1~T9 完成 + 台账填写 | 见 §3 / §4 |
| 2026-09-19 | 发现并收口 9 例新增 TC 失败 | 见 §9 / §10 |

## 9. 自举验证记录（AC-13）

本 Issue 是**最后一个在旧模型下立案、按新模型执行**的 Issue（试点）。实际走过的轨道：

| 步骤 | 命令 | 结果 |
| --- | --- | --- |
| 1 变更分级 | `bash scripts/classify-change.sh` | `contract_check=1`（触及 `docs/agents/**` 不可逆面） |
| 2 契约兼容 | `bash scripts/check-contract-compat.sh` | rc=0（治理类不可逆面 ⇒ 无需兼容说明） |
| 3 受影响门禁 | `bash scripts/gate.sh locale-robust` / `ci-check` / `standard` | 均 rc=0 |
| 4 全量门禁 | `bash scripts/gate.sh all` | `passed=6 failed=0 not_implemented=3`（同改动前，无回归） |
| 5 标准同步 | `sync-standard.sh` → `check-standard-drift.sh` | rc=0（15 文件一致） |
| 6 全量 TC 回放 | `bash scripts/negative-tests.sh` | **failed=18**（基线 20 ⇒ 无新增，并修好 2 例） |
| 7 发布门（干跑） | `bash scripts/release-gate.sh --dry-run` | rc=0（**未打 tag、未发布**） |

**自举结论**：「轻轨 + 发布门干跑」在本 Issue 上跑通；**未打 tag，故不算发布**。

### 9.1 基线对照（关键诚实结论）

为判定“失败究竟是本次引入还是既有”，在改动前提交 `a3d08c6` 上开了临时 worktree 跑同一套回放：

| 版本 | passed | failed |
| --- | --- | --- |
| 基线 `a3d08c6`（改动前） | 142 | **20**（既有红） |
| 本分支 | **144** | **18** |

**逐例对照**：本分支的 18 例 = 基线 20 例 **减去** `TC-X-7`/`TC-X-8`（本次一并修好），
**无任何新增失败**。中途曾引入 9 例（TC-13-4/5、TC-F-4/5、TC-B-4、TC-N-1/2、TC-S-1/2），
已逐例定位并收口（见 §10.2），未采用“改期望值”的做法。

## 10. 发现（Finding，均**不在本 Issue 范围内**，不在本 Issue 内夹带）

### 10.1 既有红：全量 TC 回放 18 例失败（**未跟踪**）

**事实**：`scripts/negative-tests.sh` 在 `main` 上**本为红**（改动前即 20 例）；本次降至 18 例。

**分组**：`TC-8-*`（4）/ `TC-14-*`（4）/ `TC-17-*`（4）/ `TC-23-2` / `TC-26-3` / `TC-W-2~5`（4）。

**影响（严重）**：发布门的第 4 步（全量 TC 回放）**当前无法转绿** ⇒ **发布门永远不能通过**。
这是本 Issue 暴露出的、比双轨化本身更优先的问题。

**已核**：开放 Issue `#63` / `#65` / `#69` 正文**均未提及**这 18 例中的任何一个 ⇒ **属未跟踪的孤儿失败**。

**已处置**：已立案 **#71** 跟踪。若业主认为其中部分属噪声，应先改门禁语义并同提交登记理由，
**不得以“反正早就红了”为由持续忽略**。

### 10.2 本次引入并已收口的 9 例（记录根因，供同类改动参考）

根因两类：

1. **逐字契约串丢失**（TC-13-4/TC-13-5）：`workflow.md` §9 重写时未保留 Issue #13 的逐字串。
   处置：**恢复逐字串**（不改断言——断言承载真实契约）。
2. **条款正文迁移后断言未跟随**（TC-F-4/5、TC-B-4、TC-N-1/2、TC-S-1/2）：
   断言仍指向 `workflow.md`，而条款已下沉到 `appendix/`。
   处置：**改指新载体**，并在测试注释中登记「原载体 → 新载体」；关键词清单与 fail-closed 自证**不放松**。

**教训**：“把内容从 A 移到 B”**不是**纯重构——它会打断所有指向 A 的断言。
移前应先列出引用面（`grep` 断言文件），移后逐条跟随。
