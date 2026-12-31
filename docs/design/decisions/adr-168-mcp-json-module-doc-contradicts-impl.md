# ADR-168：`mcp_config.rs` 模块文档与实现相反（说「对象 map 形」，实为 `{"servers":{…}}`）

- 日期：2026-12-31
- 轨道：轻轨（`contract_check=0`，`gates=scoped,ci-check,i18n`）
- 状态：accepted

## 1. 发现路径

第十轮自查：从 **`docs/user/*.md`**（跟着二进制走的本地手册）反查代码是否一致。
上一轮（ADR-167）已用同一入口查出 `known_keys` 缺 5 键。本轮沿同一条线核对手册里的
文件形态 / 子命令 / 环境变量，**大部分一致**，查出一处**模块文档与实现相反**。

## 2. 缺陷

`crates/core/src/mcp_config.rs` 模块头（`//!`）写：

> 真源：`$SOXBOT_HOME/mcp.json`；**对象 map 形（server name → 定义）**，对齐业界惯例
> （claude code / pi 均为 map 形）。

而**实现**（`parse_mcp_json`）与 `docs/schema/config/mcp-json.md`、`docs/user/mcp.md` 都要求：

```json
{ "servers": { "weather": { "path": "…", "args": ["…"] } } }
```

`parse_mcp_json` 第一句就是 `v.get("servers").ok_or_else(|| …ServersMissing…)` ——
**没有 `servers` 外层键就报错**。即：**照模块头写（裸 map）必然失败**，模块头与实现
方向相反。用户手册与 schema 文档是对的。

## 3. 修法

改模块头，明确形态是**带 `servers` 外层键**，并指向 `parse_mcp_json` 与
`docs/schema/config/mcp-json.md` 为真源。零行为改动。

## 4. 核对后保留（准确，不动）

| 手册内容 | 核对结果 |
| --- | --- |
| `docs/user/README.md`：`soxbot onboard` / `config get·set·list·path·edit` / `doctor [--export]` / `update --self` / `--list-models` / `--print-config-schema` | 全部在 `args.rs` 解析 |
| `docs/user/skills.md`：三层目录 `official/community/user`、`.official.json` / `.registry.json`、`/update skills`（= `soxbot update skills` / `--skills`）、`/skill copy <id>`、`install path:/git:/npm:`、`--no-skills` / `--skill` | `prompt/skills.rs`、`tui_session.rs`、`args.rs`、`help.rs` 均有对应；`SlashAction::Update` 存在 |
| `docs/user/models.md`：`api` 取值表（含 `bedrock` / `vertex` 标「已登记、传输层未实现」）、`apiKey` 只能 `$ENV_VAR`、keychain 引用、OAuth 四条流、`SOXBOT_GOOGLE_OAUTH_CLIENT_ID/SECRET` | `provider/config.rs::parse_api` 七个取值一致；`is_implemented()` 对 bedrock/vertex 为假 |
| `docs/user/mcp.md`：`servers` 形状、`[A-Za-z0-9._-]{1,128}` 名值域、`--mcp name=path` 覆盖、`--no-mcp`、`tools.exposure` deferred、`promptCharsLimit` | 与 `mcp_config.rs` / `config.rs` 一致 |
| `docs/user/troubleshooting.md`：各子命令、环境变量表、`approval.laneCConfirm` 残留告警 | 与 `args.rs` / `config.rs` 一致 |
| `docs/user/config.md` 的键面 | ADR-167 已修 5 个漏登记（本轮复核仍一致） |

## 5. 验证

| 命令 | 结果 |
| --- | --- |
| `bash scripts/test-scoped.sh` | PASS（`mcp_config` 模块判据） |
| `python3 scripts/check-i18n-hardcoded.py` | 0 行 |
| `bash scripts/gate.sh ci-check` | PASS |

## 6. 边界

- 本轮核对手册用的是**人工逐条对**（形态 / 子命令 / 枚举 / 环境变量），没有机械守卫。
  `doc-flags` 只管 `soxbot --flag` 形态的存在性；**子命令**（`update skills` / `install path:`）
  与**文件形状**（`servers` 外层键）都不在守卫内 ⇒ 这类仍靠人工。
- 只核了 `docs/user/` 六篇。`docs/design/**` 与 `docs/schema/**` 前几轮已扫过一部分，
  但**没有**做过同一口径的全量对账。
