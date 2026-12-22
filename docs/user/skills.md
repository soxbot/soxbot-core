# 技能（skills）

技能是**按需读的说明文档**（每篇一个 `SKILL.md`）。它们不会全文塞进系统提示——
系统提示里只有一份**索引**（名字 + 描述 + 位置），模型需要时用 `skill` 工具读全文。
所以技能再多，也不占每轮上下文。

## 三层目录

技能根：`~/.soxbot/skills/`（或 `$SOXBOT_HOME/skills/`）。下面是三个**保留子目录**：

| 目录 | 层 | 谁写 | 更新会覆盖吗 |
| --- | --- | --- | --- |
| `skills/official/` | 官方层 | `soxbot update skills` | **会**（所以不要直接改） |
| `skills/community/` | 社区层 | 你自己放 | 不会 |
| `skills/user/` | 用户层 | 你自己放 / `/skill copy` | 不会 |

约定形状：`skills/<层>/<id>/SKILL.md`，其中 `SKILL.md` 开头是 frontmatter：

```markdown
---
name: my-skill
description: 一句话说明这个技能什么时候该用（索引里显示的就是这句）
---

# 正文

这里写步骤、约定、检查表……
```

- `description` 很重要：它进索引，模型靠它判断该不该读这个技能。
- **旧的平铺布局** `skills/<id>/SKILL.md`（没有层目录）仍然被扫描，算作 **user 层**，
  不需要搬文件。
- 以 `.` 开头的条目会被忽略（例如 `.registry.json`、`.official.json`）。

## 优先级

**用户层优先于 official / community 层**。同名技能同时存在时，读的是用户层那份——
这也是为什么"要改官方技能，先复制到用户层"。

## 更新官方技能

官方技能来自公开仓库 `soxbot/skills`（布局 `skills/<id>/SKILL.md`）。

```text
soxbot update skills        # 也接受 soxbot update --skills
soxbot update --all         # 顺带重拉已安装的 registry 条目
```

在 TUI 里等价命令：

```text
/update skills
```

行为：

- 拉官方层到 `skills/official/`，打印**条目数**与 **commit sha**；已是最新则打印"已是最新"且不重新下载。
- 元数据记在 `skills/official/.official.json`（供下次比较是否更新）。
- 网络失败只回一行告警（**不会**清掉已安装的技能），已安装的仍然可用。
- 更新完成后自动重载；也可以手动 `/reload`。

**启动时**：TUI 启动会在后台查一次是否有官方技能更新（只查 40 字节的 commit sha）。
发现更新或离线，各回一行提示；**不会自动写文件，也不阻塞启动**。要应用就 `/update skills`。

## 查看技能

```text
/skills          # TUI：列出全部技能（含所在层）与错误清单
```

单条技能的详情可以用 `skill` 工具按 id 读。

## 复制官方/社区技能来改

官方层会被更新覆盖，所以改它之前先复制一份到用户层：

```text
/skill copy <id>
```

它会把 `skills/official/<id>/`（或 community）复制到 `skills/user/<id>/`，然后你改
`skills/user/<id>/SKILL.md`，再 `/reload` 生效。

- 用户层已有同名技能时**不覆盖**（先删掉目标再复制）。
- 复制后系统提示显示为 `official` 与 `user` 两条（用户层优先）。

## 安装外部技能

```text
soxbot install path:<本地目录>
soxbot install git:https://github.com/<owner>/<repo>.git
soxbot install npm:<package-name>
```

来源前缀必填（`path:` / `git:` / `npm:`），写错前缀会被拒绝并列合法形态。
安装记录在 `skills/.registry.json`；`soxbot update --skills` 会按它重拉。
`install` 对 git 只接受 `https://`、`git@`、`file://` 前缀。

## 关闭技能

```text
soxbot --no-skills            # 本次运行不加载任何技能
soxbot --skill <path>         # 额外加载一个指定路径的技能
```

## 相关配置

- `tools.exposure`：把某个技能工具设成 `deferred` 等（见 [config.md](config.md)）。
- 项目级技能：`<project>/.soxbot/skills/`。
