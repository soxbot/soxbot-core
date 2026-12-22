# soxbot 用户文档（总览）

这 6 篇是**跟着二进制走**的本地配置手册：每次安装/更新 `soxbot` 后，程序会把它们写到
`~/.soxbot/docs/`（若设置了 `SOXBOT_HOME`，则是 `$SOXBOT_HOME/docs/`）。

系统提示里只放一句指针指向这个目录——**需要时按需读，不占用每轮上下文**。

| 文件 | 讲什么 |
| --- | --- |
| [config.md](config.md) | `config.json`：默认模型、审批、并发、工具暴露、界面、语言 |
| [models.md](models.md) | `models.json`：供应商、API 类型、凭据、OAuth、模型字段 |
| [skills.md](skills.md) | 技能：三层目录、官方技能更新、安装、`/skill copy` |
| [mcp.md](mcp.md) | `mcp.json`：挂 MCP server、旗标覆盖、工具暴露（deferred） |
| [troubleshooting.md](troubleshooting.md) | `doctor`、常见报错与定位、日志 |

## 三条改配置的路（按推荐顺序）

1. **向导**：`soxbot onboard` —— 选供应商 → 填 key 或登录 OAuth → 选默认模型，写完
   `config.json` / `models.json`。第一次启动时若两个文件缺失，交互终端会自动进这个向导。
2. **命令行**：`soxbot config get|set|list|path|edit` 改 `config.json`（写入前复验、原子落盘）。
3. **手改文件**：直接编辑 `~/.soxbot/config.json` 或 `~/.soxbot/models.json`；改完用
   `soxbot doctor` 或 `soxbot config list` 验证。

## 目录布局（`~/.soxbot/`）

```text
~/.soxbot/
├─ config.json          应用配置（见 config.md）
├─ models.json          供应商与模型目录（见 models.md）
├─ mcp.json             MCP server 声明（见 mcp.md）
├─ docs/                本目录（安装/更新时写入，勿改——改了下一次更新会被覆盖）
├─ roles/               角色预设（<name>.md 才构成角色，<name>.toml 是可选 sidecar）
├─ skills/              技能根（见 skills.md）
│  ├─ official/         官方层：`soxbot update skills` 拉到
│  ├─ community/        社区层（手工放入）
│  └─ user/             用户层（可改）；平铺 <id>/SKILL.md 旧布局仍扫描为用户层
├─ sessions/            会话存储
├─ logs/                日志
└─ runtime.sock|.lock   Runtime 生命周期（单实例）
```

项目级覆盖目录是 `<project>/.soxbot/`（可放 `config.json` / `roles/` / `skills/` / `mcp.json`），
以及 `<project>/AGENTS.md` 这类上下文文件。

## 两个开关先记住

- **`SOXBOT_HOME`**：覆盖根目录（默认 `~/.soxbot`）。隔离实验、多实例时用它。
- **`config.json` 键名风格**：`schema_version` 是 snake_case，其余顶层键是 camelCase；
  但 `concurrency.*` 内部的三个键**是 snake_case**（`max_concurrent_runs` /
  `per_session_max` / `queue_policy`）。这是规格事实，不要"顺手统一"。

## 升级

```text
soxbot update --self     # 只看当前版本与升级命令（零下载、零执行）
```

真正的升级动作是**重跑安装器**（它会拉 latest 并校验 SHA-256）：

```text
curl -fsSL https://sox.bot/install.sh | sh
```

TUI 里启动时会后台查一次新发布：只有远端确实有更新时才在会话开头推一行提示
（含上面这条命令）；离线或已是最新则静默，不打扰。

## 出问题时

```text
soxbot doctor            # 逐项自检，任一项失败 ⇒ 退出码 1
soxbot doctor --export   # 另存诊断包（脱敏）
```

详见 [troubleshooting.md](troubleshooting.md)。
