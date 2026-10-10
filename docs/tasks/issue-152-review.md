# Issue #152 评审报告（S2·issue-reviewer）+ 主 Agent 独立复核

- 评审模型：`jingyuan/glm-5.3`（thinking high，只读工具集）
- 评审对象：Issue #152 @ 2026-10-10（初版正文，无评论）
- 运行：async run `e087f008-720e-4e4c-b45c-f428aa7602b5`（mission `4130599a`）
- 评审结论：**需修改**（2 blocker，7 major，9 minor）
- 复核人：主 Agent（本文 §2 为**主 Agent 自行复跑**的结果，非评审者转述）

> 纪律依据：`docs/tasks/issue-53.md` AC-1（评审产出必须落盘、主 Agent 机械对账、必要时逐条复跑关键断言）。

## 1. 评审 Findings（评审者原文，未改写）

| # | 严重级别 | 位置 | 问题 | 影响 | 建议 |
| --- | --- | --- | --- | --- | --- |
| B1 | blocker | §5.2 / §5.7 | `T_idle` 的**中断阻塞读机制未定义**：`ChatStream::next()` 调 `self.inner.read_line()`（阻塞），网关静默时永久阻塞，`last_activity + deadline` 无法被检查；ureq 的 `recv_body` 是**总预算**（官方文档："The budget is not restarted for each read"），无法表达 idle 语义 | 无法实现 T_idle；AC-1/2/11 不可达 | 补充具体中断方案（watchdog 线程 / 非阻塞读 / 换客户端），并说明与 `catch_unwind`/`join` 的交互 |
| B2 | blocker | §5.7 | 新增 `RunEvent::Retrying` 但**未列出需更新的穷举 match 点**（至少 3 处）；`RunEvent` 无 `#[non_exhaustive]` ⇒ 编译时破坏性变更 | 实现时编译失败；T3 范围被低估 | 显式列出 match 点；决定是否加 `#[non_exhaustive]` |
| M1 | major | §5.5 | 重试边界有**真空**："已产生 `ToolCallDelta`/`TextDelta` 但未执行工具""多轮中前序轮已执行工具""审批已放行未执行"三种中间态未被分类 | 可能重复副作用（重复执行已审批的 bash），或本可安全重试被误拒 | 明确「已产生任何有效载荷即不可重试」 |
| M2 | major | §5.2 | `T_total` 从 `maxTokens` 的**推导公式未定义**；`maxTokens=38400` 的 reasoning 可能数分钟 | AC-11 不可判定；误杀风险未真正解决 | 给公式或明确固定缺省值 + config 覆盖 |
| M3 | major | AC-11 | AC-11 **混淆** `T_total` 超时 与 `finish_reason:"length"` 自然结束（两种不同失败，③ 文案冲突） | AC-11 判定歧义 | 拆为两个子场景 |
| M4 | major | §3.3 A1 | A1 **事实错误**：`tui_session.rs:3015`（斜杠命令路径）**也未设** `awaiting_contract`；实际漏设 **两条**路径（3015 + 3121），只有 3308 设了 | A1 影响面被低估；修复会漏修斜杠路径 | 修正描述为两条路径 |
| M5 | major | §10 | **§10 断言不实**：Issue 称"没有任何 mock TCP 服务器"，实际 `client.rs:1437` 已有 `Mock`（`Mock::start` 被多处使用） | 逃逸分析可信度受损；T1/T2 可能重复造轮子 | 改为"既有 Mock 未覆盖 accept-silent / banner / empty-body 场景"，复用并扩展 |
| M6 | major | 全文 | **缺失 issue-guide §2 必填章节「范围（In/Out scope/非目标）」** | 范围蔓延风险 | 增加 §2 范围章节 |
| M7 | major | §5.5 | **退避总时长上限值缺失** | 与 T_total 交互不明 | 给出缺省值并说明与 T_total 的关系 |
| m1 | minor | §5.2 vs §5.3 | `T_idle` 措辞不一致（"响应字节" vs "不重置"） | 实现歧义 | 统一为"有效载荷 → 有效载荷" |
| m2 | minor | §5.3 | "`model/id` 不匹配"判定时机未定义（首 chunk 常无 `id`） | 合法流被误判 invalid | 明确从首个含该字段的 chunk 起检查 |
| m3 | minor | §5.3 | "未知 `event:`"仅适用 Anthropic，OpenAI SSE 无 `event:` | OpenAI 路径误判 | 注明 API 特异性 |
| m4 | minor | §5.4 | 规则 3（连续 N 中性载荷）与 `T_idle` 可同时触发，**优先级未定义** | 行为不确定 | 明确规则 3 优先（更早 fail-loud） |
| m5 | minor | §5.7 | 引用**不存在的** `proto/runtime.proto`（实际在 `proto/soxbot/v1/`） | 契约检查路径错误 | 改为 `proto/soxbot/v1/envelope.proto` |
| m6 | minor | §3.1 E8 | 行号 `1045-1048` 实为 tool_call 解析，非 EOF/continue | 证据行号错误 | 修正为 `433-436` + `450-452` |
| m7 | minor | §4/§5.6/§8 | 图缺"见图 X，说明……"引用 | 违反 issue-guide §4 | 每图加引用句 |
| m8 | minor | §11 vs §7 | 覆盖率口径自相矛盾（95% vs 轻轨"不得下降"），未声明轨道 | 实现者不知按哪套 | 声明轨道 |
| m9 | minor | §12 #3 | 把 `ProviderError::InvalidPayload`（错误）与 `RunEvent::Retrying`（事件）混为一体 | 业主确认项指向错误对象 | 拆为两条 |

**评审者「已核对项」**：9 项全部标记 [x]；红线 R1–R6 全部合规。

## 2. 主 Agent 独立复核台账

> 方法：对**推翻我方断言**的 finding（M4/M5/m6）与**定性性** finding（B1/B2/m5）逐条自行复跑；
> 命令与输出见下（可复现）。**结论：评审者全部正确**，初版 Issue 有 **4 处实错**（M4 少算一条、M5 断言不实、m5 路径不存在、m6 行号错）。

### 2.1 M4 —— ✅ **评审者正确，我方错**

```bash
grep -n "awaiting_contract = true" crates/cli/src/tui_session.rs
# 1937:                        awaiting_contract = true;   ← 技能(SA::Skill)路径
# 3308:                awaiting_contract = true;            ← 出队路径
```

- `3015` 处（斜杠命令路径）在 `running = Some((cancel, handle));` 之后**无** `awaiting_contract = true`；
- `3121` 处（纯文本路径）同样缺失；
- ⇒ **漏设两条路径**，初版写"技能与排队都设了"是把 `3015` 误标为技能路径。

### 2.2 M5 —— ✅ **评审者正确，我方 §10 断言为假**

```bash
grep -n "struct Mock\|impl Mock\|fn start" crates/core/src/provider/client.rs
# 1437:    struct Mock {
# 1442:    impl Mock {
# 1444:        fn start(response: &'static str) -> Mock {
grep -c "Mock::start" crates/core/src/provider/client.rs
# 18                              ← 多于评审者所述「10+」
```

⇒ mock TCP 基建**已存在且被 18 处使用**。真实缺口是**场景未覆盖**（accept 后静默 / banner / 空体 / 慢首字节）。
**T1/T2 必须复用并扩展既有 `Mock`，不得新建。**

### 2.3 m6 —— ✅ **评审者正确，我方行号错**

```bash
sed -n '433,436p' crates/core/src/provider/client.rs   # Ok(0) ⇒ finished=true ⇒ Done{None}   ← 真正的 EOF⇒Done
sed -n '450,452p' crates/core/src/provider/client.rs   # strip_prefix("data:") else continue    ← 真正的非-data:⇒continue
sed -n '1045,1048p' crates/core/src/provider/client.rs # tool_calls 解析（与 EOF 无关）
```

### 2.4 B1 —— ✅ **评审者正确；主 Agent 追加一条更强证据**

```bash
grep -rn -A8 "recv_body" ~/.cargo/.../ureq-3.4.2/src/config.rs
# line 813: /// Max total duration for receiving the response body.
# line 815: /// This starts when the response headers have been received
# line 931:  pub recv_body: Option<Duration>,
```

评审者引述的 "budget is not restarted for each read" 与源码注释（**total** duration）一致 ⇒ **ureq 无法表达 idle 语义**。

**主 Agent 追加（决定 B1 处置方式的关键）**：

```bash
grep -n "connector" ~/.cargo/.../ureq-3.4.2/src/config.rs   # 仅注释命中，无字段、无 ConfigBuilder::connector()
grep -rn "pub fn with_parts" ~/.cargo/.../ureq-3.4.2/src/agent.rs
# agent.rs:130: pub fn with_parts(config: Config, connector: impl Connector, resolver: impl Resolver) -> Self
grep -rn "pub trait Connector" ~/.cargo/.../ureq-3.4.2/src/unversioned/transport/mod.rs
# mod.rs:120: pub trait Connector<In: Transport = ()>
```

⇒ 结论：**ureq 3.4.2 的 `Config`/`ConfigBuilder` 不提供 `connector()`**，自定义连接器只能走
`Agent::with_parts`，且必须**穿过 TLS 连接器链**（`Connector::chain`）才能让 `TcpStream::set_read_timeout`
生效。这涉及 rustls 在 read 超时时的行为（是否判连接 poisoned）、以及 `Transport` trait 的既有约束——
**不是可在设计文档里拍定的问题，必须实测**。⇒ B1 的正确处置是**前置 spike（T0）+ ADR**，而非直接选方案。

### 2.5 B2 —— ✅ **评审者正确，且影响面更大**

```bash
grep -n "^    [A-Z][A-Za-z]*" crates/core/src/agent/events.rs   # 11 变体；其上 derive 无 #[non_exhaustive]
sed -n '21,60p' crates/cli/src/tui_bridge.rs                     # translate_run_event：无通配臂 ⇒ 新增变体必编译失败
sed -n '145,168p' crates/runtime/src/run.rs                      # make_journal_sink：需逐臂核对
sed -n '1108,1120p' crates/runtime/src/run.rs                    # RpcProjector::project：末臂为显式列举 + return None ⇒ 无通配臂
```

⇒ **至少 2 处无通配臂**（`tui_bridge.rs:21`、`runtime/run.rs:1037`）。B2 成立。
**决定：`RunEvent` 不加 `#[non_exhaustive]`**——本仓为单 workspace，编译期强制更新更安全；
加 `#[non_exhaustive]` 会迫使下游写通配臂，反而**掩盖新变体的漏处理**。

### 2.6 m5 —— ✅ **评审者正确，我方路径不存在**

```bash
ls -1 proto/soxbot/v1/   # client.proto  common.proto  envelope.proto  server.proto
```

⇒ 无 `proto/runtime.proto`；`Retrying` 若上 wire 应在 `Envelope.oneof body`（`envelope.proto`）新增字段。

### 2.7 其余 finding（M1/M2/M3/M6/M7、m1–m4、m7–m9）—— 采纳

均为设计推理或规范缺口，主 Agent 复核未发现反驳证据，**全部采纳**。
另：评审者指出"任务描述称 14 条 AC，实际 13 条"——**正确**，是我派发时的口误（Issue 正文本身为 13 条）。

### 2.8 评审质量评价

- 命中 4 处**我方实证错误**（M4/M5/m5/m6），其中 M5 直接推翻了逃逸分析的立论基础 ⇒ **评审有效，不可降级**。
- 2 blocker 均指向"设计缺实现基石"，符合 blocker 定义。
- 唯一需业主裁量的是三个阈值/方案取舍（评审者已各带默认推荐，见 §3）。

## 3. 评审者的「待业主确认」（≤3，各带默认推荐）

| # | 事项 | 选项 | 影响 | 评审者推荐 |
| --- | --- | --- | --- | --- |
| 1 | `T_total` 推导方式（M2） | (a) 公式 `maxTokens × 50ms` ≈ 32min (b) 固定 300s + config 覆盖 (c) 不设，仅 T_idle + T_first_byte | 误杀率 vs 卡死时长 | **(b)** |
| 2 | "已产生有效载荷但未执行工具"是否可重试（M1） | (a) 禁止（保守，零副作用） (b) 允许但丢弃已收载荷 | 副作用安全 vs 体验 | **(a)** |
| 3 | 阻塞读中断方案（B1） | (a) watchdog 线程 drop reader (b) 非阻塞 IO (c) 换客户端 | 改动量 vs 可靠性 | **(a)** |

> **主 Agent 附加意见（与评审者 #3 不同）**：B1 的三个选项**在 ureq 3.4.2 下都不能靠推理定案**
> （§2.4：无 `ConfigBuilder::connector`，必须走 `Agent::with_parts` 穿 TLS 链）。
> 建议在采数后由 **ADR** 决定，而非现在选 (a)。

## 4. 结论与流转

- **结论：需修改**（2 blocker + 7 major）。
- 处置：主 Agent 已按 §1/§2 修订 Issue #152 正文（见该 Issue 评论「S2 修订」），
  blocker/major 清除情况逐条登记；B1 以**前置 spike** 处置（待业主批准后立 Issue）。
- 门禁：**blocker 与 major 未清零前，Issue #152 不得进入 S3**（issue-guide §5 严重级别定义）。
