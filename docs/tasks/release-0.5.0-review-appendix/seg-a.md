# soxbot 0.5.0 发布门评审 — 分段 A（provider/重试/降档面）

- 评审者：分段 A 独立评审（非实现者）
- 范围：`crates/core/src/provider/client.rs`（#176 azure transport + 看门狗）、`crates/core/src/agent/run.rs`（#179 重试 / #180 降档链）、`crates/core/src/provider/config.rs`（azure fail-loud）
- 批次抽样 commit：`8cb7f08`（#176 T3/T4）、`430e79f`（#179）、`0d2f054`（#180 B3）
- **结论：有条件通过**（无 B 级；2 项 m 建议合入前修，其余 m/n 可随批）

## Findings 表

| # | 级别 | 文件:行 | 问题 | 证据 | 影响 | 建议 |
|---|------|---------|------|------|------|------|
| A1 | m | crates/core/src/agent/run.rs:599 | `saw_reasoning` 是 run 级变量，跨轮不清零 | 211 行声明、474 行 `saw_reasoning = true` 后无逐轮重置；599 行 `Some("length") if round_text.is_empty() && saw_reasoning` | 早期工具轮收过推理增量后，后续某轮零载荷 length 截断会被误判为「仅推理」而触发无效降档链（最多 6 次重发） | 改为逐轮局部变量，或与 `round_text` 同生命周期 |
| A2 | m | crates/core/src/agent/run.rs:600 | `plan.use_reasoning == false` 时降档空转 | 388-393 行 `thinking: if plan.use_reasoning { thinking_now } else { ThinkingLevel::Off }`；600-618 行降档只改 `thinking_now` 并 `continue` | 模型不支持推理但返回 reasoning_content+length 时，请求恒为 Off，降档逐级走完 4~6 次重发、结果完全相同（无退避所以是快循环） | 降档分支加 `plan.use_reasoning` 前置条件，否则直接诚实失败 |
| A3 | m | crates/core/src/provider/client.rs:1166-1172 | Azure URL 拼接未做百分号编码 | `format!("{}/openai/deployments/{}/chat/completions?api-version={}", sel.base_url…, sel.model, version)` | 部署名/版本含空格或 `&`/`#` 时产生畸形 URL 或查询参数注入（来源是本地 models.json，属配置面注入，风险有限） | 对 path/query 分量做 percent-encoding |
| A4 | n | crates/core/src/provider/config.rs:260 | apiVersion 存原值未 trim | fail-loud 判空用 `.map(str::trim)`（207-210 行），落库却是 `p.api_version.filter(\|s\| !s.trim().is_empty())`，未 trim 存储 | `" 2024-10-21 "` 通过校验但 URL 变成 `api-version=%20…` 形态（配合 A3 成为请求失败） | 存 `trim().to_string()` |
| A5 | n | crates/core/src/agent/run.rs:285-289 + 600-618 | 降档重发不重置 `attempt` | `attempt` 仅在 `!is_retry_pass` 时清零（286-289 行）；降档走 retry pass，继承原轮 send 重试已耗的次数 | 降档后若再遇 send 失败，可用重试次数少于此轮名义额度；与「降档是新参数的请求」语义不对称（ADR-041 自己也强调换参 ≠ 原样重发） | 降档分支同步 `attempt = 0` 或在 ADR-041 里写明继承是有意的 |
| A6 | n | crates/core/src/agent/run.rs:496 | `final_answer` 可能是中断半截文本 | `final_answer.clone_from(&round_text)`（496 行）发生在 stream_error 判定（516 行）之前；text_only 重试耗尽时未回滚 `final_answer` | ① 结论摘要可能取到已被 StreamInterrupted 声明无效的半截正文 | 重试路径同步回滚 `final_answer` 或失败时改取上一完整轮 |
| A7 | n | crates/core/src/provider/client.rs:1162-1164 | `api_key` 缺失时静默无鉴权头发送 | `if let Some(key) = &sel.api_key { req = req.header("api-key", key); }` | transport 层 fail-open；因 config 层 select 已保证 `$ENV` 解析失败即 `EnvVarMissing`（error.rs:378 归不可重试），实际风险低，属纵深不足 | 无 key 时显式返回 Config 错（与 anthropic 臂 1453-1456 行同判） |
| A8 | m(风格) | crates/core/src/agent/run.rs:246-249、787-792 | `finish()` 15 个位置参数 | `retry_total, last_retry_reason, retry_elapsed_ms, degrade_total, risk_notes, on_event` 等全为位置传参 | 参数序错位编译器无法拦截（#179 新增 3 参已两处调用点都要改） | 收拢为 `RunLedger` 结构体 |
| A9 | n(风格) | crates/core/src/agent/run.rs:303 | `if !is_retry_pass && let Some(bg) = self.bg_registry {                while let …` 单行挤压 | let-chain 后直接内联 `while`，与全文件排版不一致 | 可读性 | rustfmt 归位 |

## 面评（provider/重试/降档面）

1. **#179 重试语义是本批次质量最高的部分**：run.rs:270-283 把 `attempt` 提升到 run 级并注明修的是「重试计数每轮重置 ⇒ 中途可重试错误无限循环」的既有缺陷；send 失败重试环（404-433 行）以 `is_retryable()`（error.rs:363-382，429/5xx 与 FirstByte/Idle 可重试、Total 显式排除）+ 零载荷前提双闸门，fail-closed 边界清晰。`sleep_backoff_interruptible`（103-121 行）返回实际休眠毫秒，取消提前醒不虚记台账，`retry_elapsed_ms` 的「零退避 ⇒ 0 ⇒ 契约不写行」诚实语义（3507-3511 行断言）是少见的较真。
2. **#180 降档链设计正确但有两条边界漏网（A1/A2）**：599 行触发条件（`length` + 零正文 + 有过推理）符合「推理预算挤占正文预算」的因果假设，`downgrade()`（thinking.rs:100-110）七档穷举、Off 返回 None 终止，链有界（≤6 次）；台账 `degrade_total` 与 `retry_total` 分列（215-216 行）落实了 ADR-041「换参 ≠ 原样重发」。但 `saw_reasoning` 跨轮污染与 `use_reasoning=false` 空转两处说明边界测试只覆盖了「模型支持推理」的主路径。
3. **#176 Azure transport 的复用策略值得肯定**：client.rs:1111-1174 只差 URL 与鉴权两点、wire/SSE 全走 openai 同构路径（718-721 行并臂穷举防御），看门狗因此零新增分支；`check_watchdog`（561-590 行）T_total 优先于阶段预算、中性载荷不重置 T_idle（606-612 行注释明确 §6.3 依据）。config.rs:205-230 的 azure 必带 apiVersion + bedrock/vertex 加载期拒绝是标准 fail-loud 写法，仅 A4 的 trim 细节欠账。安全面：api-key 只进请求头，错误路径只带 url（不带 key）+ 响应体 300 字节限长摘要（1500-1506 行），无敏感数据泄漏路径。

## 抽查测试真实性结论

| 测试 | 位置 | 结论 |
|------|------|------|
| `tc_179_retry_elapsed_ms_accounted_and_rendered` | run.rs:3520 | **真实**。行为级：注入 1ms×3 退避表驱动真实退避路径，断言 `retry_count==3`、`retry_elapsed_ms>0`、契约含「累计耗时」行（3583-3591 行）；配套的零退避对照测试断言 `!joined.contains("累计耗时")`。无空断言/恒真。sleep 计入实际值（113 行 `t0.elapsed().as_millis()`）使断言确定性成立 |
| 降档链 e2e（`t180_reasoning_only_degrades_then_succeeds` / `t180_degrade_ladder_exhausts_then_honest_failure`） | run.rs:4109 / 4162 | **真实**。脚本化 transport（第 1 请求仅推理截断、第 2 请求成功），断言 `degrade_count==1`、`retry_count==0`、精确降档序列 `("high","medium")`、`rounds==1`；耗尽链测试断言 4 步精确序列 + Off 终局诚实失败（4202-4208 行）。`.filter(|_\| !note.is_empty())`（4145 行）把 note 非空藏进 filter 略弱，但主断言独立成立 |
| Azure e2e（`t176_azure_endpoint_end_to_end`） | crates/runtime/src/run.rs:3461 | **真实**。本地 TCP 桩全链 run_once，断言 `POST /openai/deployments/az-dep/chat/completions?api-version=2024-10-21`、`api-key: az-key` 存在且 `authorization` 不存在（3489-3499 行），并验证正文「你好」送达事件面。断言在 spawn 线程内 panic 后经 `server.join().expect`（3596 行）正确传播。小瑕疵：workspace 临时目录用固定名 `soxbot-176-t3-ws`（3543 行）不带 pid，并行测试有碰撞风险（n 级，未单列 finding） |

## 未决与发布建议

- 建议合入前修：A1、A2（均为 #180 新引入的边界，非 pre-existing）。
- 可随批修：A3-A7、A8-A9（风格）。
- 抽查三测均无空断言/恒真，行为级且确定性达标。
