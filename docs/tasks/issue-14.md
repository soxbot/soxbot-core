# Issue #14 · chore(workflow): 标准机制补全（#8 未落地内容的返工载体）

- 状态：`in_progress`（批 1 实现中）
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
| B6 | 旧草稿目录处置（`~/dev/soxbot-core-workflow-draft`） | 豁免 | TC-14-12 | 本机**不存在** `~/dev`（`test ! -e` 空真）→ 无对象可处置；业主裁定 1(a) 记入批 3 前置清单 |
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

**批 3 前置条件**：处置上述 manifest 外文件（删除 / 迁移 / 业主书面豁免留痕），否则批 3 的真实安装会被 A3 冲突拒绝 fail-closed 挡住。

## 6. 覆盖率与排除

本 Issue **无业务单测**；产物 = shell 脚本 + 标准文档。排除项：无（脚本以 `negative-tests.sh` 的行为用例覆盖，不适用行覆盖率）。

## 7. 门禁执行结果

见 Issue #14 的实现报告评论（含 18 条 AC 从**渲染视图**的实跑输出、`gate.sh all`、`negative-tests.sh`）。

## 8. 变更记录

| 日期 | 变更 |
| --- | --- |
| 2026-09-13 | 建文档（S4）；承载表 14 行落定 |
