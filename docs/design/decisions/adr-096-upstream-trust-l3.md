# ADR-096：安全 L3 上游可信——`baseUrl` 强制 https + 响应 model 比对

- 状态：Accepted（2026-12-26）
- 关联：`docs/tasks/plan-longrun-stability.md`（S7）、`docs/tasks/backlog-longrun-stability.md`、
  ADR-095（安全 L1 工件边界）、ADR-030（数据边界）、
  `docs/principles/threat-matrix.md`（§5 模型侧威胁面）
- 触发本 ADR 的原因：新增两个公开枚举变体（`ProviderError::ModelMismatch`、
  `ConfigErrorKind::InsecureBaseUrl` / `MalformedBaseUrl`）。`classify-change.sh` 判
  `contract_check=0`（未动 `lib.rs`/`mod.rs` 的 `pub use` 面），但**穷举 `match` 的下游会被
  新增变体影响**，因此按更严口径同批附 ADR——门禁没要求，不等于可以不做说明。

## 背景：业主点名的第三类风险

> 「有的上游是中转平台，或者模型被改动了……最近的破限模型里植入了聊天模板来让 agent
> 获取机器的敏感信息，或者泄漏上下文中的敏感信息。」

S6（ADR-095）挡的是「**agent 去取数据**」。本 ADR 挡的是「**取到的数据发错了脑子**」——
两个方向不同，互为补集：

| 风险 | 谁挡 |
| --- | --- |
| agent 直读 `~/.ssh` 或把密钥拼进 URL | ADR-095（工件边界） |
| 中转平台把 system prompt 换掉 / 换成另一个模型 | **本 ADR**（上游可信） |
| 链路明文被旁观（凭据与 prompt 全裸） | **本 ADR**（https 强制） |

施工前实测（两条缺口都坐实）：

| # | 事实 | 定位 |
| --- | --- | --- |
| 1 | `baseUrl` 只校验**非空**，不校验 scheme ⇒ 非本地 `http://` 可加载，API key 与 prompt 明文过网 | `provider/config.rs:~290` |
| 2 | `InvalidReason::Mismatched` **零构造点**（枚举存在、功能未实现）⇒ 上游回了另一个模型的响应，soxbot 照收 | `provider/stream_contract.rs` |

## 决定

### 1. `baseUrl` scheme 校验：非本地必须 https（`InsecureBaseUrl`）

- 规则：`https` ⇒ 通过；**本地** host ⇒ 通过（http 也行，不出机器）；非本地 `http` ⇒
  fail-closed；不可解析 / 非 `http(s)` ⇒ `MalformedBaseUrl`（不猜）。
- 本地判定：`localhost`（含 `*.localhost`）、`127.0.0.0/8`（`Ipv4Addr::is_loopback`）、
  `::1` / `[::1]`。
- **校验位置在 provider 条目构造之后、`NoProviders` 之前**。理由：其余校验（api /
  baseUrl 非空 / apiVersion / 凭据 / models）的报错优先级与文案**必须保持不变**——
  否则 `unknown_entities_fail_with_actionable_messages` 一类既有守卫会因报错改口而
  失去鉴别力。已加测试 `s7_scheme_check_does_not_reorder_existing_diagnostics` 钉住。

### 2. 响应 model 比对（`ProviderError::ModelMismatch`）

- **单一比对点**：`ChatStream::next` 在首个 `data:` 载荷处核对（三协议共用），
  发现不符 ⇒ 立即终止，**该轮内容一律不采信**（不是「记一笔继续跑」）。
- **判据宽松精确**（`stream_contract::model_matches`）：
  - 无回显（空 / `None`）⇒ 通过（拿不到事实不许改判——多数自托管渠道与 codeassist 不回显）；
  - 相等 ⇒ 通过；
  - `<requested>-<suffix>` ⇒ 通过（官方快照名：请求 `gpt-4o` 回 `gpt-4o-2024-08-06` 属正常，
    严格相等会误杀全部快照）；
  - 其余 ⇒ 不符。
- **前缀陷阱已防**：比对到 `-` 边界，`gpt-4` 不会被 `gpt-4o` 蒙混通过。
- **Azure 显式跳过**（`send_and_stream(..., None)`）：Azure 的 `sel.model` 是**部署名**
  （`my-gpt4-deploy`），响应回显的是真实模型名（`gpt-4-0613`）——两者天然不同名，比对
  必假阳，会 100% 挡住 Azure 用户。用源码结构断言钉住（`s7_azure_transport_explicitly_skips_model_check`），
  防止日后「为一致性」改回 `Some(&sel.model)`。
- **不复用 `InvalidPayload`**：后者是「坏 SSE 载荷」的事实；model 不符是「响应不是我要的
  那个模型」的完全不同事实。混用会让诊断无法区分「上游协议坏了」与「上游换了脑子」。
- **不可重试**（`is_retryable = false`）：同一端点重发仍会回同一个错模型。

### 3. `Mismatched` 与 `model_matches` 是同一个事实

`InvalidReason::Mismatched` 此前是零构造点的死枚举。本批让
`model_matches == false` ⇔ 应产出 `Mismatched`，并用
`s7_mismatch_reason_and_matcher_are_the_same_fact` 钉住两者同口径——防止日后各自演化
（这正是 AGENTS.md §7「同一事实不得两处各自算」的判例）。

## 明确不做（以防虚假安全感）

| 不做 | 原因 |
| --- | --- |
| 校验响应 **body** 是否被篡改（签名/哈希） | 需要上游配合签署；对中转平台不成立 |
| 校验 **system prompt 完整性**（「模型是否被植入了聊天模板」） | soxbot 只能看到自己发出去的东西，看不到上游实际喂给模型的东西；可信通道缺失时不构成判据 |
| 校验响应 `id` | 各协议 id 语义不同（openai `chatcmpl-*`、anthropic `msg_*`、responses `resp_*`），且客户端不预知合法值；只有 `model` 有「请求声明过」这个可比对事实 |
| 对 `http://` 本地端口做 TLS 校验 | 本地 mock 与自托管模型（llama.cpp / ollama）就是 http；强制会打断既有工作流 |
| 阻止**业主自己**把 `baseUrl` 配成恶意中转 | 配置选择权在业主；本 ADR 保证的是「配错成 http 时 fail-closed，不静默裸奔」 |

★ **能力边界（诚实登记）**：model 比对能抓「上游换了模型」，但**抓不住**「上游用同一个
模型名、内里被系统提示替换」。后者需要 S6 的工件边界（数据出不去）+ 未来的 L2 上下文
注入检测，不是本 ADR 的射程。

## 后果

- 业主若真有非本地 http 端点（内网穿透 / 测试网关），升级后**会**被拒启，需要显式改
  https 或改用本地转发。这是有意的 fail-closed，报错文案点明例外范围与怎么改。
- 中转平台若回显的 model 与请求名不同且不是快照形态，soxbot 会**中止该轮**而不是照收。
  正常官方端点与快照名不受影响（有对照臂测试）。
- 既有测试夹具里 `http://a` / `http://b` / `http://c` / `http://mock` 四处改为 https
  （夹具修正：这些测试的意图都与 scheme 无关，断言本身一字未改）。

## 附：门禁实况

- `classify-change.sh`：`files=6 track=light contract_check=0 gates=unit,coverage,ci-check,i18n`
- **额外**跑 `check-contract-compat.sh`（因新增公开枚举变体，主动按更严口径核）：
  `passed=2 failed=0 warned=0`
- 非恒真反向验证 4 处（去流比对接线 / 去 scheme 闸门 / 改回严格相等 / Azure 改回比对）
  ——均按预期转红。
