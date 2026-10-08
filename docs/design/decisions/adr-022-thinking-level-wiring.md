# ADR-022：思考档位端到端接线（`off/minimal/low/medium/high/xhigh/max`）

- **状态**：accepted（业主 2026-10-05 裁定：「`xhigh`/`max` **透传**」+「这种事**参考 pi** 就好」）
- **归属**：Issue [#126](https://github.com/soxbot/soxbot-core/issues/126)（推理档位端到端未接线）
- **前置**：`#124` CLI-3 已立旗标面（值域校验 + 记录）；本 ADR 接下游。

## 1. 问题（#126 立案时的事实）

四条路径**全部空转**：`config.defaultThinkingLevel`、TUI `/thinking`、角色段 `[model]`、
`--thinking` —— 机械证据：`RequestNeed.wants_reasoning` **硬编码 `false`**、请求体**无**
`reasoning_effort`、`roles.rs` **不解析** `[model]`。CLI-3 因此只能打 stderr 告警（不静默假装生效）。

## 2. 口径（**抄自 pi，非本仓拟定**）

| 事实 | 取值 | pi 出处 |
| --- | --- | --- |
| 档位全集与顺序 | `off/minimal/low/medium/high/xhigh/max` | `pi-ai/dist/models.js:677` |
| 模型不支持推理 | **只剩 `off`** | `models.js:679-680` |
| openai-completions | `reasoning_effort` = **原样透传**（含 `xhigh`/`max`） | `api/openai-completions.js:716` |
| `off` | **不发该字段** | 同文件 `else if (!reasoningEffort)` 臂 |
| anthropic 预算表 | `minimal 1024 / low 2048 / medium 8192 / high 16384` | `api/simple-options.js:56-61` |
| `xhigh`/`max`（**预算面**） | **clamp 到 `high`** | `simple-options.js:57-59`（`clampReasoning`） |
| 预算与正文共享上限 | 正文至少留 `1024` token | `simple-options.js:55/63-72` |

## 3. 本仓取值

1. **归并优先级**：`--thinking` > 角色 `<name>.toml [model].thinking` > `config.defaultThinkingLevel` > 内置（= 不发送）。
   单一真源函数：`runtime::run::resolve_thinking_level`；结果写回 `config.default_thinking_level`（下游唯一读点）。
2. **编码**：`openai` 面发顶层 `reasoning_effort`（透传）；`anthropic` 面发
   `thinking: {type:"enabled", budget_tokens:N}`（表值，`xhigh`/`max` clamp 到 `high`）。
3. **模型不支持推理** ⇒ 档位不生效（`plan_request` 降级 + runtime **stderr 显式告警**，不静默）。
4. **落点**：`core::provider::thinking`（纯函数，100% 可测）→ `ChatRequest.thinking`（字段）→
   `AgentLoop.thinking` → 两个 transport 的请求体。
5. **缺省档位 = `medium`**（2026-10-08 对齐 pi）：pi bundle 实测 `DEFAULT_THINKING_LEVEL="medium"`
   （`var DEFAULT_THINKING_LEVEL="medium",THINKING_LEVEL_OPTIONS=["off",…]`）。此前本仓样例配置缺省为
   `low` ⇒ 与 pi 不一致；已改为 `medium`（`runtime::config` 样例 + 断言同步）。
   ⚠️ 副作用：pi 的 `thinkingLevel` 还决定 **TUI 边框色**（`thinkingOff` 灰 → `thinkingMax` 橙红，见
   epic #136/TUI-4）；缺省 `off` 时整个底部 chrome 是灰的 ⇒ 观感「黑白」。与 pi 对齐后缺省即带色。

## 4. 与本仓差异（有意登记）

| # | 差异 | 理由 |
| --- | --- | --- |
| D1 | **不实现 `thinkingLevelMap`**（本仓 `models.json` 无该字段）⇒ 不做 per-model 档位裁剪 | pi 有该字段；本仓没有 ⇒ 无裁剪；`xhigh`/`max` **透传**（业主裁定） |
| D2 | **预算装不下 ⇒ fail-loud**（`Err`，不发请求），pi 是 clamp 到 0 后 `\|\| 1024` 兜底 | 本仓纪律：不静默越界（ADR-018 教训）；`max_tokens` 至少需 `2048` 才允许 anthropic 思考 |
| D3 | 角色段形状 = sidecar 的 `[model] thinking`（同文件与 `tools_allow`/`tools_deny` 共存） | 与 `docs/design/product/roles.md` 的 `[model]` 形状对齐 |

## 5. 验收（已实测）

| # | 断言 | 测试 |
| --- | --- | --- |
| A1 | 七档全可解析、顺序严格递增、`off` ⇒ 不发任何字段 | `t126_all_levels_round_trip` / `t126_off_sends_nothing` |
| A2 | openai 面 `reasoning_effort` 原样透传（含 `xhigh`/`max`）；`off` / 模型不支持 ⇒ body 无该键 | `t126_openai_effort_is_passthrough` / `t126_openai_reasoning_effort_on_wire` |
| A3 | anthropic 面 `thinking.budget_tokens` = 表值；`xhigh`/`max` ⇒ `16384`；`off` ⇒ 不发 | `t126_anthropic_budget_table_and_clamp` / `t126_anthropic_thinking_block_on_wire` |
| A4 | 预算护栏：留白 `1024`；装不下 ⇒ `ProviderError::Capability`（**发请求前**） | `t126_anthropic_budget_respects_answer_room` / `t126_anthropic_budget_overflow_is_fail_loud` |
| A5 | 档位落 `ChatRequest`；模型不支持 ⇒ `Off` | `t126_thinking_level_reaches_request` |
| A6 | 归并优先级 + 非法值 fail-loud | `t126_resolve_thinking_precedence` |
| A7 | 角色 `[model] thinking`：缺文件/缺字段 ⇒ 不干预；非法 ⇒ fail-loud；与工具段共读同一文件 | `t126_role_thinking_section` |

## 6. 未决 / 后续

- **TUI 面档位热切换**（`/thinking` 改档是否立即对下一轮生效）属 `#112`「所有切换立即生效」验收面；
  当前实现 = 每轮从 `config`（`/thinking` 的写盘目标）重读 ⇒ 下一轮生效。
- **`thinkingLevelMap` 等价物**（若某渠道拒收 `xhigh`/`max`）⇒ 届时新增 `models.json` 字段并在此登记。
