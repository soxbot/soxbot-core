# `models.json` 参考

路径：`~/.soxbot/models.json`（或 `$SOXBOT_HOME/models.json`）。它回答两件事：
**有哪些供应商**、**每个供应商下有哪些模型**，以及**凭据从哪来**。

最容易的做法是让向导写它：

```text
soxbot onboard
```

向导会按内置供应商目录（`provider-catalog.json`，编进二进制）列出可选供应商，
按该供应商的认证方式走 API key 或 OAuth，认证完成后尝试拉一次 `GET <baseUrl>/v1/models`
补全模型清单（失败就回落目录，**不阻塞**），最后写好 `models.json` 与 `config.json`。
线上镜像目录在 `https://sox.bot/providers/catalog.json`。

## 结构

```json
{
  "providers": {
    "openai": {
      "api": "openai-completions",
      "baseUrl": "https://api.openai.com",
      "apiKey": "$OPENAI_API_KEY",
      "models": {
        "gpt-4o": {
          "name": "GPT-4o",
          "reasoning": false,
          "contextWindow": 128000,
          "maxTokens": 16384
        }
      }
    }
  }
}
```

顶层只有 `providers`（对象：provider 名 → 定义）。未知键容忍（前向兼容）。

## provider 级字段

| 字段 | 必填 | 说明 |
| --- | --- | --- |
| `api` | 是 | 传输协议，取值见下表 |
| `baseUrl` | 是 | 非空；该供应商的 API 根地址 |
| `apiKey` | 否 | **只能是 `$ENV_VAR` 引用**（如 `"$OPENAI_API_KEY"`）。写明文 key 会在加载时报错 |
| `auth` | 否 | OAuth 凭据的**指针**（不是 token 本体），见下一节。与 `apiKey` 互斥 |
| `apiVersion` | 否 | 仅 `azure-openai` 需要（`api-version` 查询参数） |
| `models` | 是 | 该供应商下的模型表（id → 定义） |

`api` 取值：

| 值 | 含义 |
| --- | --- |
| `openai-completions` | OpenAI chat/completions 兼容（云 + 本地 llama.cpp server） |
| `anthropic-messages` | Anthropic messages API |
| `azure-openai` | Azure OpenAI（须同时给 `apiVersion`） |
| `openai-responses` | OpenAI Responses API（ChatGPT 订阅 OAuth 的后端） |
| `gemini-code-assist` | Google Code Assist（Gemini 订阅 OAuth 的后端） |
| `bedrock` / `vertex` | 已登记、**传输层未实现**，加载期直接报错 |

## 凭据从哪来

解析顺序固定：**环境变量 > keychain**（`useKeychain: true` 时回落 keychain）。

- `apiKey` 写成 `$ENV_VAR`：运行时读该环境变量。变量没设 ⇒ 报「缺凭据」并指名变量。
- keychain 条目：写 `keychain://<service>/<account>`（细节见 `docs/schema/config/models-api.md`）。
- **明文 `apiKey` 一律拒绝**（红线 R13）。

跨平台凭据存储：macOS = 系统 keychain；其余平台 = `~/.soxbot/auth.json`（权限 0600，原子写）。

## OAuth 供应商

OAuth 的 **token 本体不进 `models.json`**，只存在凭据存储里；`models.json` 里只放一个指针：

```json
{
  "providers": {
    "qwen": {
      "api": "openai-completions",
      "baseUrl": "https://...",
      "auth": { "kind": "oauth", "account": "qwen" },
      "models": { }
    }
  }
}
```

- `auth` 与 `apiKey` **互斥**：同时给 ⇒ 加载期报错。
- 未知 `kind` 容忍（前向兼容）；`kind: "oauth"` 缺 `account` ⇒ 报错。
- 四条 OAuth 流程都由 `soxbot onboard` 驱动：回环 PKCE（OpenRouter）、设备码
  （Qwen Coder / ChatGPT 订阅）、Google Code Assist PKCE。**Google 的 client_id /
  client_secret 不进仓库**，运行时从环境变量 `SOXBOT_GOOGLE_OAUTH_CLIENT_ID` 与
  `SOXBOT_GOOGLE_OAUTH_CLIENT_SECRET` 读取；缺任一就在发起网络请求前报错并指名这两个变量。

## 模型级字段

| 字段 | 缺省 | 说明 |
| --- | --- | --- |
| `name` | 模型 id | 显示名 |
| `reasoning` | `false` | 是否支持思考档位（不支持 ⇒ 只有 `off`） |
| `contextWindow` | 必填 | 上下文窗口（token） |
| `maxTokens` | 必填 | 单次最大输出（token） |
| `supportsTools` | `true` | 是否支持工具调用 |
| `images` | 跟全局 | `{ "autoResize": true \| false }` |
| `rank` | 无 | 能力序（用于排序/配对） |
| `thinkingMode` | `budget` | `budget` 或 `adaptive` |
| `role` | `execution` | `execution` 或 `decision`（决策路由专用） |

## 看当前有哪些模型

```text
soxbot --list-models                 # 列出全部
soxbot --list-models --search gpt    # 过滤
```

## 同步目录（可选）

```text
soxbot models sync [--url <u>] [--out <file>]
```

拉聚合平台的模型目录，生成候选片段供**人工审阅后合并**（不直接改 `models.json`；
无网络时 fail-closed）。

## 检查凭据

```text
soxbot auth list    # 逐 provider 报 api / baseUrl / 凭据形态
soxbot auth check   # 实际解析凭据；任一缺失 ⇒ 退出码 1
```

`auth check` 是只读的，适合脚本里当健康检查。

## 常见改法

- **换默认模型**：改 `config.json` 的 `defaultProvider` / `defaultModel`（或
  `soxbot config set defaultModel <provider>/<model>`）。
- **加一个本地模型**：在 `providers` 下新增一项，`api` 用 `openai-completions`，
  `baseUrl` 指到本地 server，`apiKey` 可省（无鉴权）。
- **加自定义网关**：同样新增一项；`apiKey` 写 `$MY_GATEWAY_KEY`，把变量放进环境。
