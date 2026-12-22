# ADR-065：新增 `/update skills` 与 `soxbot update skills` 官方技能更新面

- **日期**：2026-12-22
- **状态**：已接受（业主裁决；计划文档 `docs/tasks/plan-skills-official-and-tool-surface.md` 确认稿）
- **关联**：ADR-034（技能分层与 `/skill copy`）、`docs/design/product/cli-surface.md` §6/§8
- **计划文档**：`docs/tasks/plan-skills-official-and-tool-surface.md`；
  台账：`docs/tasks/backlog-skills-official-and-tool-surface.md`

## 背景

v5 技能体系此前只有「用户自装」一层：`~/.soxbot/skills/<id>/SKILL.md`（平铺）与
`.registry.json` 登记的重拉通道（`soxbot update --skills`）。官方技能没有独立、
可随应用更新的落盘层；同时编译进二进制的 `builtin_skills.rs` 已被移除（S3），
技能来源完全依赖磁盘。

业主诉求：让官方技能有一套**可更新**的落盘层，并能用一条命令（CLI 与 TUI 两处）
把 `soxbot/skills` 官方仓库拉到本地。

## 决定

### 1. 技能层三子目录（S2 / S3）

用户技能根 `<root>/skills/` 下分三层子目录，同 id 各条目独立，不作为覆盖关系：

| 子目录 | 层标签 | 来源 |
| --- | --- | --- |
| `official/` | `official` | `soxbot/skills` 官方仓库（本 ADR 的更新通道） |
| `community/` | `community` | 预留（本批不实现拉取，仅目录结构） |
| `user/` | `user` | 用户自装 / `/skill copy` 复制目标 |

**向后兼容**：平铺旧布局 `<root>/skills/<id>/SKILL.md` 仍扫为 `user` 层
（不搬用户文件）；点前缀文件/目录（`.registry.json`、`.official.json`）不进错误清单。
`SkillSource::Builtin` 与 `builtin_skills.rs` 已删除（S3）：official 走更新通道，
编译进二进制的旧快照会静默遮蔽它，故按 expand→contract 顺序移除。

### 2. 命令面（S5 / S6）——**公开行为面新增**

- CLI：`soxbot update skills` 与既有的 `soxbot update --skills` **同义**（解析归一，
  同一函数）。行为：先拉官方层（`soxbot/skills` → `~/.soxbot/skills/official/`），
  再重拉 `.registry.json` 登记的用户自装技能。
- TUI：新增斜杠命令 `/update skills`（`SlashAction::Update`，参数子命令字只认
  `skills`）。执行后重载 `SkillLibrary` ⇒ `/skills` 立即可见 official 条目。
  子命令字非 `skills`（含空）⇒ fail-loud 回用法，不静默当无参、不猜用户意图。

### 3. 拉取协议

- 一次 `Accept: application/vnd.github.sha` 请求取 `main` 的 commit sha（~40 字节，
  免 GitHub API 匿名限流放大）；按 sha 固定内容用 `codeload` tarball 下载归档。
- tarball 顶层恒为单目录 `<repo>-<sha>/`，其中 `skills/<id>/SKILL.md`；解包后取该子树
  拷入 `official/`，写 `.official.json`（含 sha/repo/installed_at/count）作**唯一**更新判据。
- 官方仓库坐标与 ref 可用环境变量覆写（`SOXBOT_SKILLS_REPO` / `SOXBOT_SKILLS_REF`）。
- 网络失败只回一行告警，**不**使整条 `update` 失败（已装技能仍有效）；区分「从未安装」
  与「已装但本次检查失败」。

## 影响与兼容性

- **公开面变更**：新增两条等价命令（CLI 子命令形态 + TUI 斜杠命令）；不改既有命令语义。
  命令名表 `COMMANDS` 长度 51 → 52，`command_desc` 三语描述同步（防漂移断言 `TC-T6-1-3`）。
- **技能发现契约**：`SkillSource` 新增 `Official` / `Community` 变体；`label()`
  返回对应层名。旧平铺布局继续等价于 `user` 层，**不破坏**已有用户技能。
- **无数据/协议（proto）变更**：`docs/schema/**` 不受影响；本 ADR 即为同一提交内的
  契约类兼容说明（`check-contract-compat.sh` L2 判据）。

## 未覆盖 / 后续

- `community/` 层的**拉取通道**本批不实现（仅目录结构）。
- 官方技能仓库内容运营（技能是否含本仓特有路径）不在本仓库范围。
- Claude 订阅 OAuth 不在本批（技能/工具面瘦身之外）。
