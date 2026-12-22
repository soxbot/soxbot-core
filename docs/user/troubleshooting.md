# 排障

## 第一件事：`soxbot doctor`

```text
soxbot doctor            # 逐项自检；任一项失败 ⇒ 退出码 1
soxbot doctor --export   # 另存诊断包（脱敏）
```

它按顺序检查并逐行给结论：版本/OS、根目录、`config.json` 是否可解析（有几条警告）、
`models.json` 是否可解析、各 provider 的凭据能否解析、以及角色/技能等目录是否就位。

注意 `doctor` 的输出是**机器可读面**（`doctor --export` 的 JSON 与它同源），所以即使你的
`lang` 设成英文，这一块的说明文字也可能保持中文——这是刻意设计，不是漏翻。

## 常见报错与处置

| 现象 | 原因 | 处置 |
| --- | --- | --- |
| 提示缺少 `config.json` / `models.json` | 还没配置 | 交互终端下跑 `soxbot onboard`（首次启动会自动进向导）；或 `soxbot --init` 生成最小模板 |
| 「缺凭据，缺环境变量 `XXX`」 | `models.json` 的 `apiKey` 是 `$XXX` 但该变量没设 | 把变量放进环境（`.env` 或 shell profile），或换一条凭据 |
| 加载 `models.json` 时报 R13 / 明文 key | `apiKey` 写了明文 | 改成 `$ENV_VAR` 引用（明文一律拒绝） |
| `config.json` 某个值被拒 | 枚举值写错 / 类型不对 | 按报错里的字段名改；`soxbot config set` 会在写入前复验 |
| 提示 `approval.laneCConfirm` 残留 | 用了已删除的旧键 | 删掉这一行即可（不报错、不拒启） |
| MCP server 起不来 / 握手失败 | `path` 不可执行或 `args` 不对 | 是 fail-closed 诚实报错；先确认那个 server 能单独跑起来 |
| `mcp.json` 解析报错 | 形态违规 | 报错会定位到字段（如 `servers.x.path: 缺失`）；一次修一个 |
| 官方技能没装 / 提示离线 | 没跑过 `update skills` 或没有网络 | 有网时跑 `soxbot update skills` 或 TUI 里 `/update skills` |
| 提示有官方技能更新 | 仓库有新 commit | `/update skills` 或 `soxbot update skills` 应用 |
| 想改官方技能被更新覆盖 | 直接改了 `skills/official/` | 改成 `/skill copy <id>` 复制到 user 层再改 |
| 改了技能没生效 | 没重载 | `/reload` |
| 非交互终端跑裸 `soxbot` 失败 | TUI 需要 TTY | 用 `soxbot -p "<任务>"` 做非交互执行 |

## 环境变量

| 变量 | 作用 |
| --- | --- |
| `SOXBOT_HOME` | 覆盖运行时根目录（默认 `~/.soxbot`） |
| `HOME` | 决定默认根目录位置 |
| `SOXBOT_GOOGLE_OAUTH_CLIENT_ID` | Google Code Assist OAuth 的 client_id（做 Gemini 订阅登录需要） |
| `SOXBOT_GOOGLE_OAUTH_CLIENT_SECRET` | 同上，client_secret（**缺它 Google token 端点会拒**） |
| `SOXBOT_NO_LIVE_MODELS` | 设为 `1` 则向导不做 `/v1/models` 实时拉取（离线/确定性场景） |
| `LC_ALL` / `LC_MESSAGES` / `LANG` | 界面语言的判定链（优先于 locale 探测） |

## 从日志入手

日志默认写到 `~/.soxbot/logs/`（`config.json` 的 `logging.dir` 可改）。
`config.json` 的 `logging.level` 可调到 `debug` 看更多细节。

## 恢复到一个干净状态

`~/.soxbot/docs/` 是**安装/更新时写入**的本地手册，被覆盖是正常的——不要去改它，
需要反馈文档问题请提 issue。配置想重来：`soxbot --init --force`（会先把原文件备份成 `.bak`），
然后重新 `soxbot onboard`。

## 自检命令速查

```text
soxbot doctor              # 环境自检
soxbot config list         # 键值平铺 + 警告
soxbot auth list           # 凭据形态
soxbot auth check          # 凭据是否都能解析（失败 exit 1）
soxbot --list-models       # 有哪些模型
soxbot --print-config-schema  # config.json 全量 schema
```
