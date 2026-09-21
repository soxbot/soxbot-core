# 标准工作流的真源与生成物（同步 / 漂移检查）

> 本文件说明：**标准工作流文档谁是唯一真源、谁是从它生成的副本、改完必须做什么**。
> 目的：消除"双份维护"——那是文档与事实不一致（Q9 红线）的常见来源。

## 1. 单一真源

**仓库 `docs/` 下的标准文档是唯一真源**，用户级全局目录是**由它生成的副本**：

| 真源（仓库内） | 生成物（用户级全局，默认 `~/.pi/agent/`） |
| ------ | ------ |
| `docs/agents/templates/workflow.md` | `docs/agents/templates/workflow.md` |
| `docs/agents/templates/roles.md` | `docs/agents/templates/roles.md` |
| `docs/agents/templates/issue-guide.md` | `docs/agents/templates/issue-guide.md` |
| `docs/agents/templates/testing-gates.md` | `docs/agents/templates/testing-gates.md` |
| `docs/agents/templates/task-tracking.md` | `docs/agents/templates/task-tracking.md` |
| `docs/agents/templates/git-conventions.md` | `docs/agents/templates/git-conventions.md` |
| `docs/agents/templates/standard-sync.md`（本文件） | `docs/agents/templates/standard-sync.md` |
| `docs/agents/AGENTS.global.md` | `AGENTS.md` |
| `docs/principles/red-lines.md` | `docs/principles/red-lines.md` |
| `.pi/agents/*.md`（4 个角色） | `agents/*.md` |

映射表（唯一清单）：[`scripts/standard-map.txt`](../../scripts/standard-map.txt)（TAB 分隔；`#` 开头为注释）。

> **布局约定（#72 方案 a，2026-09-20）**：安装布局与真源**同深度**——`templates/` 段在安装侧**保留**，
> 使跨层相对链接（如 `../../principles/red-lines.md`）在两种布局下**均可达**。
> 迁移：改映射表后先 `sync-standard.sh --uninstall`（旧布局）再重新安装。

**全局 `AGENTS.md` 也有源**：**源 = `docs/agents/AGENTS.global.md` → 生成物 = `AGENTS.md`**（见上表首行）。
项目根 `AGENTS.md` **不是**该映射的目标——它是"项目增量 + 引用"（去重后不重复通用条款正文，见 Epic #7 §4.1 Z5(a)）。

**项目专有值不进标准**：**remote / 仓库路径 / 项目名**属项目专有，写在**该项目的 `AGENTS.md`**；标准正文用 `<REMOTE_URL>` 等占位。
**身份默认值例外（业主裁定 A，2026-09-13）**：`user.name` / `user.email` 的"**本机默认**"**可保留**在标准中——它是新项目 `git init` 的实用信息；真实值仍以该项目 `AGENTS.md` 为准。机械判据（AC-6）：

```bash
grep -rnE "<PROJECT>|<REMOTE_HOST>" "$HOME/.pi/agent/docs/agents/"   # 必须无输出（真实字面量见 scripts/standard-replacements.txt）
```

## 2. 两条硬规矩

1. **全局侧禁止手工编辑**——会被漂移检查检出；且下次同步会覆盖。
2. **改完真源必须同步**：运行 `scripts/sync-standard.sh`。否则 `gate.sh standard` 会失败——**这是设计意图，不是故障**。

## 3. 命令

```bash
scripts/sync-standard.sh --dry-run       # 只看将变更哪些文件；不写盘、不建备份
scripts/sync-standard.sh                 # 同步（写盘前自动备份）
scripts/sync-standard.sh --uninstall     # 只删 manifest 内文件（+ .standard-version）；manifest 外文件逐一未动
scripts/sync-standard.sh --list-orphans  # 纯查询：只列出 Z9 差集；不删除、不写盘
scripts/check-standard-drift.sh          # 逐字节比对；有漂移则非零退出
scripts/gate.sh standard                 # 门禁形式（见 §4）
```

`PI_AGENT_DIR` 可覆盖全局目录；`STANDARD_MAP` 可覆盖映射表（三处口径一致：`sync` / `check` / `gate`）。

### 3.1 隔离要求（强制；#57 的守卫）

`sync-standard.sh` 在**链接工作区**（`git worktree` 等：`.git` 是**文件**，或 `git rev-parse --git-dir` ≠ `git rev-parse --git-common-dir`）中运行时，
**若 `PI_AGENT_DIR` 未显式设为非空值** ⇒ **拒绝写入真实 `~/.pi/agent` 并非零退出**（并打印如何隔离的指引）。

**为什么**：`~/.pi/agent` 是**所有项目共用**的全局标准；而**注入/实验**常在临时 `worktree` 内进行，一旦忘记隔离就会**污染全局副本**（2026-09-15 已实际发生一次，见 Issue #54 的事故记录）。

**正确做法**：`PI_AGENT_DIR=$(mktemp -d) bash scripts/sync-standard.sh`（或任何隔离目录）。
**子代理、注入实验、任何 `worktree` 内的同步，都必须显式设置该变量。**

- **旁路**：确需在 `worktree` 内写真实目录时，显式 `SYNC_ALLOW_GLOBAL_WRITE=1` 或 `--allow-global-write`（**须有明确理由**）。
- **边界**：`PI_AGENT_DIR=""`（空串）**视同未设置**（`${PI_AGENT_DIR:-…}` 对空串回落默认值）；**主工作区**（非链接工作区）行为**不变**（日常同步照旧）；**非 git 上下文**由既有检查先行 fail-closed。
- **持续门禁**：`scripts/check-no-global-writes.sh` 检查本仓 `scripts/**` 是否出现「写向量 + 全局目录字面量」且未经 `PI_AGENT_DIR` 间接的硬编码，并纳入 `gate.sh standard`。

**`--list-orphans` 的只读语义**（#17 F-4 登记）：差集 = 上一版 manifest 有、本版映射无的文件。该模式**只列出**，
**不删除、不写盘**，且**无论是否存在差集都在写盘阶段之前退出**（存在差集时以非零退出，向调用方表示"有待清理项"）。
需要真正清理时**不加**该开关，走常规同步（差集清理发生在写盘阶段）。

## 4. 门禁语义

`gate.sh standard` 采用三态：

- **判据未满足**（映射表缺失/无有效条目/漂移检查脚本不可执行）→ `NOT IMPLEMENTED`
- **判据满足但执行失败**（存在漂移、全局目录缺失）→ `FAIL`
- **判据满足且执行通过**（零漂移）→ `PASS`

两侧都防：既不允许"机制不存在却算通过"，也不允许"一律非零的哑巴门禁"。

## 5. 溯源与回滚

- **溯源清单**：`$AGENT_DIR/.standard-version`，记录 `repo_head`、`synced_at`、`backup_dir`、`allow_dirty`、`working_tree_dirty`，以及**每个文件在 `HEAD` 中提交对象的 sha256**。
  **`backup_dir` 可为空（Issue #23）**：当本次**无任何文件被覆盖**（全新安装，且无既有 manifest）时，**不创建备份目录**，
  清单记 `backup_dir=`（**空值**）并同时记 `backup_note=本次无需备份（…）`。
  → 即：**清单要么不记路径，要么所记目录必然真实存在**，不会出现悬空回滚指引。
- **`repo_head` 的语义（易误读）**：它是**最近一次实际发生写入**时的 `HEAD`。若某次同步判定"无变更"（生成物已与真源一致），**不会重写清单**，故 `repo_head` 可能**滞后于当前 `HEAD`**——这不代表漂移，漂移以**内容逐字节比对**为准。
- **映射路径校验**：`src`/`dst` 拒绝**绝对路径**、任何 **`..` 分量**、含 **TAB/换行**的值；越界写入与越界读取都会在**写盘前**被拒绝。
- **为什么用提交对象而非工作区文件**：工作区可能含未提交改动；若按工作区取哈希，清单会声称一个**实际不存在的来源**（Issue #8 的 S6/F3 实例）。→ 因此 `sync-standard.sh` **默认拒绝**在真源有未提交改动时同步；确需时用 `--allow-dirty`（清单记 `allow_dirty=1` 并告警）。
- **备份**：每次同步前把将被覆盖的全局文件备份到 `$AGENT_DIR/.standard-backup-<时间戳>-<PID>/`（含 `PID` 是为了同秒多次同步产生**独立**备份目录，否则早先版本会被覆盖丢失）；**`.standard-version` 一并备份**（便于连同溯源一起回滚）。
  **无覆盖则无备份（Issue #23）**：若本次没有任何目标文件被覆盖且无既有 manifest，**不创建**该目录，清单的 `backup_dir` 记空值
  （原因见上条：空目录会被误读为「有备份可回滚」）。
- **manifest 不是安全边界（S7 结论）**：伪造 manifest 只能把**映射 dst 路径**纳入"自有"（A3 放行），且 `--uninstall` 的删除受 `rm_owned` 双守卫限制在 `AGENT_DIR` 内——**前提是攻击者已可写 `AGENT_DIR`**，故**不构成权限升级链**。
- **链接与 TOCTOU（S6/S7）**：拷贝**拒绝符号链接与硬链接（nlink>1）目标**；写入采用
- **临时文件 + rename**（`rename` 只替换目录项、**不写穿 inode**），据此收窄"断言与写入之间被替换"的竞态窗口，
  并使单文件写入**原子**（不再有部分写入的中间态）。残留竞态为本地门禁的固有边界。
- **回滚**：若清单的 `backup_dir` **非空**，从该目录拷回（它必存在）；若 `backup_dir` **为空**（本次无需备份），则回滚只能靠 `git revert` 对应提交后**重新同步**。
- **界内"看似越界"的值（n6 备忘）**：`dst` 中的 `~` **不会**展开（纯字符串拼接），`..\..\win.txt` 在 POSIX 下只是**字面文件名**——二者落点都在 `$AGENT_DIR` **界内**，不构成逃逸。真正的逃逸向量只有**绝对路径**与 **`..` 分量**，两者均已拒绝并有负向用例（TC-8-11~14）。

## 5.1 信任边界（如实声明）

`gate.sh standard` 的可信度**等于仓库脚本自身的可信度**：若有人把 `check-standard-drift.sh` 改成恒 `exit 0`，门禁会被骗过。这类"门禁自证"是所有本地门禁的固有边界，**靠流程（Issue + R3/S6/S7 独立评审）而非机制**兜住。因此：

- 门禁脚本的任何改动**必须走 Issue 与独立评审**（不得"顺手改一下门禁让它通过"）；
- 负向用例（`scripts/negative-tests.sh`）是防止门禁被弱化的第一道机械防线。

## 6. 相关流程

- 修改标准文档属于**通用规则变更**，仍须走 Issue（R4）与 S6/S7 独立评审。
- 门禁脚本本身：`scripts/gate.sh`（`standard` 判据）、`scripts/negative-tests.sh`（负向用例）。
