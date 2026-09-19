# Git / Commit / PR / 版本号约定

## 1. 身份与远端

| 项 | 值 |
| ---- | ----- |
| remote | 项目 `origin`（由业主提供；形如 `git@github.com:<owner>/<repo>.git`） |
| user.name | 业主指定；本机默认 `liangbo-odn` |
| user.email | 业主指定；本机默认 `liangbo@onedotnet.com` |

初始化（每个新项目一次，`<REMOTE_URL>` 由业主提供）：

> **本文件是通用标准。具体项目的取值（remote / 身份）见该项目的 `AGENTS.md`。**

```bash
git init -b main
git remote add origin <REMOTE_URL>
git config user.name "<GIT_USER>"
git config user.email "<GIT_EMAIL>"
```

硬性要求：

1. **禁止 Co-authored-by / Co-Authored-By / 任何共同作者尾注**；禁止伪造身份提交。
2. 不配置全局身份以外的替代身份；如发现其他身份提交，必须重写（rebase/amend）后再推送。
3. `push` / PR / merge 由主 Agent 执行；子 Agent 只能本地 `add`/`commit`。
4. 禁止 `git push --force`（`--force-with-lease` 亦须业主批准），禁止对 `main` 直接强推。

**身份来源优先级**：项目本地 `git config` > 全局 `git config`。提交前必须用 `git config user.name` / `user.email` 核对，禁止使用非业主身份提交。

## 2. 分支模型

分支模型：**`main` 禁止直推**；改动在分支上提交后合并；**合并后删除分支**。
**合并的前置条件随轨道不同**（轻轨见 §2.1；发布批次见 §2.2）。

| 分支 | 用途 | 命名 |
| ------ | ------ | ------ |
| `main` | 稳定主线；**只接受已满足对应轨道合并前置的合并** | `main` |
| 轻轨分支 | 日常改动（短生命周期，无 Issue 亦可） | `<type>/<slug>`（有 Issue 时 `<type>/<id>-<slug>`） |
| 发布分支 | 发布批次 | `release/<版本>` |
| 功能分支 | 有 Issue / Epic 的结构化改动 | `feat/<issue-id>-<slug>` |
| 缺陷分支 | Bug 修复 | `fix/<issue-id>-<slug>` |
| 测试分支 | 仅测试与门禁建设 | `test/<issue-id>-<slug>` |
| 文档/杂项 | 文档、脚本、依赖维护 | `chore/<issue-id>-<slug>` |

规则：

- 分支名全部小写 kebab-case；有 Issue 时 `<issue-id>` 为纯数字，无 Issue 的轻轨改动用描述性 `<slug>`。
- 分支生命周期结束于合并，合并后删除分支（本地与远端均不留）。

### 2.1 轻轨的提交与合并

轻轨改动**必须**在自己分支上提交；**合并到 `main` 不需要评审**，前置条件只有两条：

1. **受影响门禁全绿**——集合由 `scripts/classify-change.sh` **机械选定**，不得挑选；
2. **`docs/tasks/fastlane.md` 已记账**（该次提交一行）。

**为何不直推 `main`**：`main` 同一时间只能在一个工作树签出，而并行会话各用独立 worktree
（见 [appendix/tuning.md §4](appendix/tuning.md#4-并行与编排派发子代理时)「写入隔离」）——
保留“分支 + 合并”才能让并行改动互不阻塞。

### 2.2 发布批次的合并

发布批次走 `release/<版本>` 分支，合并前置 = **发布门通过**（见 [workflow.md §3](workflow.md#3-发布门b)）。

**可核验执行点**（规则早已存在，缺的是核验；2026-09-13 事故后新增）：

| 时点 | 检查 | 命令 |
| ------ | ------ | ------ |
| 轻轨提交前 | 当前分支 **≠ `main`** | `git rev-parse --abbrev-ref HEAD` |
| 轻轨合并前 | 受影响门禁全绿 + `fastlane.md` 已记账 | `bash scripts/classify-change.sh` 并逐条复跑该集合 |
| 发布批次合并前 | 发布门通过 | `bash scripts/release-gate.sh` |

> **事故记录（PA-1）**：Issue #6 的 T0b 全部变更（20+ 提交）**未建分支、未开 PR，直接推送 `main`**，违反本 §2 与 §7。**教训：规则缺失与规则不被遵守是两类问题**——对后者加"再写一遍规则"无效，必须加**机械可核验的执行点**。

## 3. Commit 规范

格式（Conventional Commits + Issue 引用）：

```text
<type>(<scope>): <中文简述> (#<issue-id>)

<可选正文：为什么这么改、关键决策、影响面>
```

| type | 用途 |
| ------ | ------ |
| `feat` | 新功能 |
| `fix` | 缺陷修复 |
| `test` | 测试与门禁 |
| `docs` | 文档 |
| `refactor` | 重构（不改行为） |
| `perf` | 性能优化 |
| `chore` | 构建、依赖、杂项 |

要求：

- 一个提交只做一件事；禁止把无关改动混入。
- 提交信息用中文描述（专业术语保留英文）。
- **不得出现** `Co-authored-by:` 等尾注。
- 禁止 `--no-verify` 跳过钩子（如存在）。
- 提交前必须通过本地门禁（至少单测），未通过不得提交"待修"状态到共享分支。

## 4. PR 规范

PR 正文必须包含：

```markdown
## 关联
- Closes #<issue-id>

## 变更摘要
- 

## 设计与实现的对应关系
- AC-1 → 实现位置 → 测试用例

## 门禁执行结果
| 门禁 | 命令 | 结果 | 覆盖率 |
|------|------|------|--------|

## 验收结论
- test-acceptor 评级：A/B/C/D
- 评分：<score>/100

## 风险与回滚
- 

## 评审 checklist
- [ ] 与 Issue 设计一致
- [ ] 无安全隐患（注入/越权/密钥/依赖）
- [ ] 无资源隐患（内存/句柄/溢出/并发）
- [ ] 可观测性完备
- [ ] 测试真实且与 AC 对应
- [ ] 文档与版本号已更新
```

PR 流程：

```mermaid
flowchart LR
    P["推送分支 + 创建 PR"] --> R["pr-reviewer 评审"]
    R -->|有 finding| F["主 Agent 修复并重跑门禁"]
    F --> R
    R -->|干净| M["Squash merge 到 main"]
    M --> C["关闭 Issue + 删除分支 + 打 Tag"]
```

合并方式（**已确认**）：默认 **Squash merge**，squash 提交信息沿用 `<type>(<scope>): <简述> (#<issue-id>)`，保证 `main` 线性可读。合并前必须确认：CI 无要求（本仓库不使用 CI）、本地门禁全通过、评审无未决 finding。

## 5. 版本号

### 5.1 三种形态

| 形态 | 格式 | 示例 | 用途 |
| ------ | ------ | ------ | ------ |
| 完整版 | `x.y.z-{commit-short-hash}` | `1.4.0-9f2c1ab` | 构建产物、日志、诊断、Bug 报告必填 |
| 用户友好版 | `x-y-z` | `1-4-0` | 界面展示（About / 设置页 / 状态栏） |
| 简化版 | `V{x}.{y}` | `V1.4` | 对外宣传、演示、文档标题 |

`{commit-short-hash}` 为构建时 `git rev-parse --short HEAD`（7 位）。

### 5.2 递增语义（已确认）

| 段 | 递增条件 |
| ---- | ---------- |
| `x` | 架构级变更或不兼容变更（需迁移说明） |
| `y` | 完成一个 Epic 或一个发布批次（对外可用能力集合变化） |
| `z` | 完成单个 Feature / Bug Issue |

示例演进：`1.0.0` →（完成 feature issue）`1.0.1-abc1234` →（完成 epic）`1.1.0-def5678` →（不兼容重构）`2.0.0-0123abc`。

### 5.3 落地点

- 版本号必须由**单一来源**生成（构建时读取 `git describe`/`HEAD`），禁止多处硬编码。
- 界面显示的友好版必须由完整版派生，不允许独立手工维护。
- 发布时打 Tag：`v{x}.{y}.{z}`；Tag 仅由主 Agent 在 S8 创建。

## 6. 常用命令备忘

```bash
# 初始化（仅首次）
git init -b main && git remote add origin <REMOTE_URL>
git config user.name "<GIT_USER>" && git config user.email "<GIT_EMAIL>"

# 分支
git switch -c feat/12-scheduler-retry

# 提交（注意：无 co-author 尾注）
git add -A && git commit -m "feat(scheduler): 增加任务重试与退避策略 (#12)"

# 推送与 PR
git push -u origin feat/12-scheduler-retry
gh pr create --repo <owner>/<repo> --base main \
  --title "feat(scheduler): 增加任务重试与退避策略 (#12)" \
  --body-file /tmp/pr-12.md

# 合并（评审干净后）
gh pr merge <PR-ID> --repo <owner>/<repo> --squash --delete-branch
```

## 7. 禁止事项速查

- 禁止 GitHub Actions / 任何 CI pipeline 配置（不得存在 `.github/workflows/`）。
- 禁止 Co-authored-by / 共同作者 / 伪造身份。
- 禁止向 `main` 直接推送（除仓库初始化首个提交）。
- 禁止 `push --force`（例外需业主书面批准并记录）。
- 禁止在未关联 Issue 的情况下提交代码。
- 禁止提交密钥、凭证、真实用户数据（含测试夹具中的真实数据）。
- **禁止用 `git commit -m "..."` 写含反引号 / `$()` 的提交说明**：shell 会把它当**命令替换**执行，导致说明被替换为空（Issue #8 的 PA-2 实例：`` `gate.sh ci-check` `` → 语句不通且**已推送**）。**提交说明一律写入文件后用 `git commit -F <file>`**。
- **禁止 `git add -A` / `git commit -a`**：提交必须使用**显式路径列表**（`git add <path>...`）。**根因**：编辑器 / linter 会在回合外自动改写文件，`add -A` 会把**未经审阅的格式化改动**裹入提交，导致提交说明与改动不符（Issue #6 期间实际发生 5 次，均由事后 `git show --stat` 核对发现）。若确有回合外改写，**须单独一次提交**并在说明中注明"自动格式化，语义等价"。
- **提交后工作区必须为空**：每次 `git commit` 之后跑 `git status --porcelain`；**非空即视为漏提交的变更**，必须按 [`workflow.md`](workflow.md) 的「提交后自动格式化的处置」纪律处置（**比对等价 → 重新验证 → 单独提交**；涉及标准映射面时还须重新 `sync` 并复检 `drift`）。 **（#59 补充）**：若该自动格式化落在**处于哈希/行号快照断言之下的文件**上（本仓至少 `scripts/sync-standard.sh`），则**不适用**本节的"单独一次提交"默认——须按 [`workflow.md`](workflow.md) 的「提交后自动格式化的处置（强制）」**第 5 要素**执行：**(i) 采纳该格式化并「同提交」重核断言**（sha256 / 行号 / `self-sha256` / `MX_SPEC`），或 **(ii) 显式丢弃**（`git checkout --`）；两者就同一事件冲突时**以第 5 要素为准**。
