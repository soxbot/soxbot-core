# Issue #14 · chore(workflow): 标准机制补全（#8 未落地内容的返工载体）

- 状态：**closed（S8 归档）**；S6 ✅ **A（97/100）**；S7 ✅ **可合并（0 blocker / 0 major / 0 minor）**
- 分支：`chore/14-standard-mechanism`
- 里程碑：Epic #7 批 1
- 版本：`0.1.0-dev`
- 所属 Epic：[#7](https://github.com/soxbot/soxbot-core/issues/7)

## 1. 验收标准

见 Issue #14 §3（**AC-14-1 ~ AC-14-18**）：每条为**单一可执行命令**，判据 = **stdout 末行**；**发布后必须从 `body_html` 渲染视图验证 code span 完整并据此执行**。

## 2. 继承项承载表（AC-14-8 / Epic AC-E11 逐行校验）

> 格式要求：「覆盖方式」列（第 3 列）必须是 `已实现` / `已验收` / `豁免` 三值之一，且**紧邻** `TC-14-*` 列。
> **AC-14-8 的行级绑定即以此格式机械判定。**

| id | 内容 | 覆盖方式 | TC | 证据 |
| --- | --- | --- | --- | --- |
| A1 | manifest 基线：逐文件相对路径 + **提交对象** sha256 | 已实现 | TC-14-1 | `sync-standard.sh` 写 `.standard-version`（`repo_head` + 每文件 `git show HEAD:<src> \| shasum`） |
| A2 | `--uninstall`：只删 manifest 内文件（+ `.standard-version`），外部文件未动 | 已实现 | TC-14-2 | `sync-standard.sh --uninstall`；AC-14-5 / AC-14-6 |
| A3 | 预置外来同名文件 → fail-closed 拒绝、不覆盖 | 已实现 | TC-14-3 | 所有权判据＝上一版 manifest（业主裁定 3(a)）；AC-14-15 |
| A4 | 版本唯一来源 = 源仓 HEAD，禁手改 | 已实现 | TC-14-4 | manifest `repo_head=$(git rev-parse HEAD)`；`sync` 拒绝脏源 |
| A5 | 哈希命令写死（可复算） | 已实现 | TC-14-5 | `git show HEAD:<src> \| shasum -a 256`（唯一写法） |
| A6 | 写入前自动备份 | 已实现 | TC-14-6 | 备份到 `.standard-backup-<ts>-<PID>/`，含 `.standard-version` |
| B1 | 安装路径含 `docs/principles/red-lines.md` | 已实现 | TC-14-7 | 映射第 9 行；AC-14-10 四路径断言 |
| B2 | `.pi/agents/*` 与全局同名角色逐对哈希一致 | 已实现 | TC-14-18 | 映射末 4 行；AC-14-11 `cmp` 逐对 |
| B3 | 两处文档声明改机制性表述（含 `drift-check`） | 已实现 | TC-14-9 | `AGENTS.md` §4 与 `docs/README.md` 均含 drift-check；AC-14-14 |
| B4 | `gate.sh standard` 作为回归门禁 | 已实现 | TC-14-10 | `run_standard()` 含**覆盖数交叉断言**；AC-14-10 |
| B5 | scripts 交付清单登记（以实测核对，不写死数字） | 已实现 | TC-14-11 | 见本文 §4（`ls scripts/*.sh \| wc -l` 实测） |
| B6 | 旧草稿目录处置（`~/dev/soxbot-core-workflow-draft`） | 豁免 | TC-14-12 | **书面豁免 + 分机器更正（#17 F-2）**：本机（macOS）**不存在**该目录；但 **Linux 侧存在**（含 `.git/`、`docs/agents/`，mtime 2026-09-13 06:51）→ **须在 Linux 侧于批 3 前处置**（删除/迁移/书面豁免三选一并留痕）。原「本机不存在 → 无对象可处置」的表述**环境依赖、已更正** |
| B7 | 去项目化替换清单文件化（只列具体字面量） | 已实现 | TC-14-13 | `scripts/standard-replacements.txt`；AC-14-4 / AC-14-17 |
| C1 | 不得并存两套同步机制（去重断言） | 已实现 | TC-14-14 | 仅有 `sync-standard.sh` + `check-standard-drift.sh`（**未**新建 `install-global-workflow.sh`） |

## 3. 关键参数

```text
登记数=6
```

> `登记数` = 项目根 `AGENTS.md` 的 `^##` 章节数**上界**（AC-14-12 的 m-5 上界断言）。

## 4. scripts 交付清单（B5：以实测核对）

```text
ls scripts/*.sh | wc -l
```

清单（人工登记，须与上命令输出一致）：

| 脚本 | 用途 |
| --- | --- |
| `scripts/gate.sh` | 门禁总入口（`GATE SUMMARY`） |
| `scripts/check-deps.sh` | 依赖白名单机械检查 |
| `scripts/check-coverage-ignore.sh` | 覆盖率排除清单校验 |
| `scripts/negative-tests.sh` | 负向与回归用例 |
| `scripts/sync-standard.sh` | 标准单向同步 / `--uninstall` / `--list-orphans` |
| `scripts/check-standard-drift.sh` | 标准漂移检查（逐字节） |
| `scripts/standard-map.txt`（非 `.sh`） | 映射表（13 条） |
| `scripts/standard-replacements.txt`（非 `.sh`） | 去项目化替换清单（B7） |
| `scripts/coverage-ignore.txt`（非 `.sh`） | 覆盖率排除项 |

## 5. 真实 home 遗留文件登记（AC-14-16，业主裁定 1(a)）

**本 Issue 只登记 + 判据，不执行删除**；清理作为 **批 3 前置**。

| 路径 | 实测 | 判定 |
| --- | --- | --- |
| `~/.pi/agent/AGENTS.md` | 6059B，**≠** 仓库版（6301B@立案时点） | 9/12 手工产物，不在 manifest 内 → 批 3 安装前须处置 |
| `~/.pi/agent/agents/*.md` | 与 `.pi/agents/*.md` **4 对全 DIFF** | 同上 |
| `~/.pi/agent/docs/agents/*` | 由 #8 `sync` 生成（manifest 内） | 属本机制所有，无需处置 |

**★ 处置已完成（2026-09-14，业主批准 1(a)）**：

- 处置方式：**迁移留痕**（非删除）→ `~/.pi/agent/.legacy-20260912-backup/`（含 `AGENTS.md` 与 `agents/` 四个角色文件）
- 处置前指纹（sha256）：`AGENTS.md` = `9f85c72e74bde13dbe7cf7714c64db95b3da58d26a2cf154ece118176b1b0929`（93 行）；`coder.md` = `c96a73c2…`；`issue-reviewer.md` = `7518db4c…`；`pr-reviewer.md` = `a8e12b0b…`；`test-acceptor.md` = `b4a5e5a0…`
- 处置后：`scripts/sync-standard.sh` 成功（**9/13 同步、清理差集 1 个**——即陈旧的目标 `docs/agents/red-lines.md`，Z9 生效）
- 终态：`check-standard-drift.sh` → **OK（13 个文件与真源一致）**；`gate.sh all` → **`passed=4 failed=0 not_implemented=4`**（`standard` 已转绿）
- 结论：**批 3 的真实安装前置条件已清空**

## 6. 覆盖率与排除

本 Issue **无业务单测**；产物 = shell 脚本 + 标准文档。排除项：无（脚本以 `negative-tests.sh` 的行为用例覆盖，不适用行覆盖率）。

## 7. 门禁执行结果

```text
AC-14-1..18（body_html 渲染视图抽取后实跑）→ 18/18
negative-tests.sh                          → passed=64 failed=0
gate.sh all                                → passed=3 failed=1 not_implemented=4
    （standard FAIL 属 Epic 批 3 时序：真实 ~/.pi/agent 未同步；其前置是处置两个 9/12
      手工产物 —— 它们不在 manifest 内，会被本 Issue 新增的 A3 冲突拒绝挡住）
cargo test --workspace                     → 22 passed 0 failed
spikes/session-state-model                 → 22 passed 0 failed
```

### 7.1 独立评审发现并修复的缺陷（累计）

| # | 级别 | 内容 | 修复后复核 |
| --- | --- | --- | --- |
| F-1 | major（S6） | Z9 备份/清理循环缺越界守卫 → manifest 条目 `../x` **越界删除/越界备份** | ✅ 5 种形态全 fail-closed |
| F-2 | minor（S6） | AGENT_DIR 内**符号链接子目录**可写穿 | ✅ |
| F-2-a | minor（S6） | `mkdir` 先于断言 → 外部残留空目录 | ✅ 外部条目 0 |
| F-3 | minor（S6） | manifest 缺失时不重建（所有权静默丢失） | ✅ |
| F-7 | minor（S6） | 已装文件被换成**符号链接** → `cp` 跟随覆盖外部 | ✅ 4 形态 |
| **硬链接** | **blocker（S7）** | `[ -L ]` 只挡符号链接；**硬链接**被 `cp` 写穿共享 inode → 外部文件整体替换 | ✅ 写入改 **temp+rename**（不写穿 inode）+ 拒绝 `nlink>1` |
| — | minor（S7） | `--allow-dirty` 下工作树真源为符号链接可绕过 | ✅ |
| — | minor（S7） | 映射**重复 dst** 静默 last-wins | ✅ 写盘前拒绝 |

### 7.2 遗留 nit（评审方确认**不阻塞**）

1. `sync-standard.sh` 的 `mv -f` **失败路径**无 `rm -f "$tmp"`（触发条件极窄，理论 tmp 残留）。
2. **父目录级 TOCTOU**（断言与 `rename` 之间目录被换）为本地门禁的**固有边界**，已在 `docs/agents/standard-sync.md §5` 登记。

### 7.3 待改进项（承接至后续）

- **威胁向量 × 作用对象 的机械清单**（主 Agent 在 S7 复审后提出）：向量 {绝对路径 / `..` / TAB·换行 / 符号链接 / 硬链接 / TOCTOU / 大小写 / 空值} × 对象 {src / dst / 目标父目录 / manifest 条目 / backup 路径 / 临时文件}，每格须「已守卫」或「显式豁免+理由」。本轮连续 3 轮在同一族上被抓住（映射 vs manifest、父目录 vs 目标、符号链接 vs 硬链接），故建议将其落为规则 + 自检脚本。

## 8. 变更记录

| 日期 | 变更 |
| --- | --- |
| 2026-09-13 | 建文档（S4）；承载表 14 行落定 |
