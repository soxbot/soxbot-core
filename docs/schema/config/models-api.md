# models.json：provider api 面（#176）

> 状态：现行。本文是 `~/.soxbot/models.json` 的 `api` 键枚举与各形态字段契约的唯一真源；
> 变更须经发布门并同步 `crates/core/src/provider/config.rs`。

## api 枚举

| 值 | 状态 | 传输语义 |
| --- | --- | --- |
| `openai-completions` | ✅ 现行 | `POST {baseUrl}/v1/chat/completions`，`Authorization: Bearer`（云 + 本地 llama.cpp/Ollama 兼容端点，非常规字段容错见 #176 T1 实测） |
| `anthropic-messages` | ✅ 现行 | `POST {baseUrl}/v1/messages`，`x-api-key` + `anthropic-version: 2023-06-01` |
| `azure-openai` | ✅ 现行（#176 T3） | `POST {baseUrl}/openai/deployments/{部署名}/chat/completions?api-version={v}`，`api-key` 头（**非 Bearer**）；wire 体与 SSE 解析与 openai **完全同构** |
| `bedrock` | ⛔ 已识别未实现 | SigV4 签名链属后续批次（加载期 fail-loud，不静默当其他类型跑） |
| `vertex` | ⛔ 已识别未实现 | OAuth2 JWT 签名链属后续批次（同上） |

## azure-openai 专有规则

- **`apiVersion` 必带**（fail-loud：缺失 ⇒ models.json 加载失败，不猜缺省）；
- `models` 键 = Azure **部署名**（deployment），wire 体 `model` 字段即部署名；
- 非 azure provider 携带 `apiVersion` ⇒ 容忍、忽略（前向兼容，与未知键容忍同风格）。

## 运行期兜底

- transport 构造以 `SelectedModel.api_version` 优先，构造值兜底（恒非空——加载期保证）；
- `bedrock`/`vertex` 若绕过加载期（理论不可达）⇒ 运行期防御臂显式报「传输层未实现」。

## 判例

- AC-2 达标口径：三选一端到端可用（Azure 本地桩 e2e `t176_azure_endpoint_end_to_end`，deployments URL + `api-key` 头 + openai 同构解析全链断言）。
- 未实现 api 的错误文案：`ProvErrConfigApiNotImplemented`（i18n 三语；指向本 Issue 分批裁定）。
