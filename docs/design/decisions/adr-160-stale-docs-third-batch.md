# ADR-160：过时表述清理（第三批）+ 删废弃的 `compact_report`

- 日期：2026-12-31
- 轨道：轻轨（`contract_check=0`，`gates=scoped,ci-check,i18n`）
- 状态：accepted

## 1. 背景与动机

连续几轮（ADR-152 / 153 / 158 §5 / 159 §5·§6）都在清同一类缺陷：**注释与文案说「未实现」，
而实现已经在了**。这类缺陷的代价不在于措辞——它会让读者（人或其他 AI）据文档得出**与代码相反
的结论**，正是 AGENTS.md §7 要求「文档 / 界面文案承诺某能力 ⇒ 先确认代码真能做到」的镜像违反。

本批继续扫 `crates/` 的「未实现 / 未接线 / 尚未 / 属 T<NN> / 欠账 / 归 T<NN>」，逐条核对现状，
**只订正确实与实现相反的**，准确的保留。

## 2. 本批处置（5 处 + 1 处删除）

### 2.1 `TuiRuntimeStartedLocal` 文案说「服务循环属 T10」（i18n 三语）

| | |
| --- | --- |
| 旧 zh | `（runtime 已自动拉起：锁已取得；服务循环属 T10，当前 TUI 以本地模式运行）` |
| 事实 | `BootstrapAction::StartThenEnter` 走 `lifecycle::start` 只**取锁**（`StartOutcome::BecameDaemon` 的 `lock` 在 `main.rs` 里被 `..` 丢掉）；daemon 服务循环由 `soxbot runtime start` 走 `daemon::serve_forever` 启动。**「属 T10」这个理由不成立**（T10 已交付），但结论「当前 TUI 以本地模式运行」**仍然成立** |
| 新 zh | `（runtime 已自动拉起：锁已取得；当前 TUI 以本地模式运行——daemon 服务循环由 \`soxbot runtime start\` 启动）` |

`en` / `ja` 同步。**`roster` 关键点**：保留结论、换掉理由——把「因为 T10 没做所以本地」改成
「本地是 `StartThenEnter` 的语义，daemon 要另外起」。`main.rs:2038` 那句注释引用了这个 key
作为理由，一并改写。

### 2.2 `provider/client.rs::anthropic_role` 说「tool_result 块属 T12/M1a 简化为文本」

事实：`anthropic_content` 的 `is_tool_output` 分支**已实现**结构化 `tool_result`
内容块（`AnthropicBlock::ToolResult`，带 `wrap_tool_output` 边界包裹），并有判据
`t8_anthropic_role_and_openai_arms` 与多条 wire 断言。改为陈述现已实现的结构。

### 2.3 `runtime/examples/smoke-host.rs` 说「CLI daemon 接线属 T12 欠账」

事实：CLI 侧的 daemon 接线**已存在**——`soxbot runtime start` 走
`soxbot_runtime::daemon::serve_forever`（`main.rs`）。保留「冒烟不伪造 CLI daemon、
以 `serve_until` 为宿主」的诚实边界，去掉「欠账」的错误理由。

### 2.4 删除废弃的 `compact_report` + 其测试 + `TuiCompactUnavail` key

三方同时过时且互相掩护：

| 物件 | 状态 |
| --- | --- |
| `tui_session.rs::compact_report` | `#[allow(dead_code)]` 标注「M3 起 `/compact` 接真实行为（`compact_now`），**本函数不再被调用**」——全仓唯一调用点是它自己的测试 |
| 其测试 `t_d_compact_report` | 断言输出含「未实现」——**把已经修好的事钉在了旧文案上** |
| i18n key `TuiCompactUnavail` | 正文「压缩（LLM 摘要）未实现」——`/compact` 早已走 `compact_now`（含异步后台线程，`SA::Compact` 分支） |

保留死代码 + 旧文案的代价：`cargo test` 会持续通过，读者见到「压缩未实现」会被误导。
处置：三个一起删（`Key::ALL` 由 `catalog!` 宏生成，自动随枚举变体增减；实测删除后
`i18n` 全套 23 条守卫仍全过，含 `all_keys_are_listed` 与 `catalog_size_is_not_below_floor`）。

### 2.5 核对后**保留**的（准确，不动）

| 位置 | 为何准确 |
| --- | --- |
| `i18n::RuntimeNotWired`（`runtime stop/restart/logs`） | `lifecycle` 只有 `probe_socket` / `start`，**确实没有 stop API**；`main.rs` 该分支仍 `exit EXIT_RUNTIME_NOT_WIRED` |
| `thinking.rs` 的「`thinkingLevelMap` 未实现」 | 本仓 `models.json` 无该字段；这是**有意登记的差异** |
| `provider/config.rs` 的 bedrock/vertex「签名链未实现」 | `ProviderApi::is_implemented()` 为假，加载期 fail-loud（有判据） |
| `provider/mod.rs`「e2e 真云属 T13」 | 计划指向，非「未实现」声明 |
| `tools/registry.rs` / `agent/run.rs` 的「`None` = 未接线」 | 描述**可选注入参数的语义**（seam 未装配 ⇒ fail-closed），与实现一致 |

## 3. 验证

| 命令 | 结果 |
| --- | --- |
| `bash scripts/classify-change.sh` | `files=5 track=light contract_check=0 gates=scoped,ci-check,i18n` |
| `bash scripts/test-scoped.sh` | **PASS**（局部测试全绿） |
| `cargo test -p soxbot-core --lib i18n` | **23 passed / 0 failed**（含 `all_keys_are_listed`、`catalog_size_is_not_below_floor`、`every_key_has_all_three_languages`） |
| `python3 scripts/check-i18n-hardcoded.py` | **0 行 == 基线 0 行** |
| `bash scripts/gate.sh ci-check` | **PASS** |

## 4. 边界

- **零生产行为改动**：4 处注释 / 1 处界面文案（措辞）+ 删 1 个**已无生产调用点**的函数与 1 个
  只被该函数测试引用的 i18n key。
- **改界面文案的取舍**：`TuiRuntimeStartedLocal` 是 stderr 提示（界面可见）。改它不改变行为，
  但如果某处文档/脚本断言旧文本会红——已 `grep` 全仓确认无此断言。
- **这类缺陷无法证明清零**：本批与 ADR-152/153/158/159 是同一动作的延续，每次都能再扫出几处。
  根因是「阶段编号（T2/T3/T12…）被写进注释当理由」，而阶段一旦交付，理由就过期。
  彻底解法是**不在注释里用阶段编号当理由**（改说「为什么这样做」）；本轮未做全局改写。
