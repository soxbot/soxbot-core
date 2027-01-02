//! `config.json` 的 **M1a 子集**解析（T2 / Issue #74）。
//!
//! 判据来源：Epic #3 §4.10「`config.json` 的 M1a 子集 schema」与 §4.12（审批语义）。
//!
//! * M1a 只解析已登记的键；**未知键保留不报错**（前向兼容 ⇒ 不得加 `deny_unknown_fields`）。
//! * `concurrency.*` 的非法值**必须报错**（AC-11 · TC-AC11-3：解析成功 / 非法值报错）。
//! * 审批语义属 **T8**；本模块只把 `approval.mode` 解析为 §4.12 登记的两态（`ask` / `deny-bash`）。

use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::error::{ConfigKind, IoOp, RuntimeError};

/// `/model auto` 的**保留字**（backlog-model-auto-toggle D2）：模型列表里代表
/// 「意图路由开」的那一行，不是真实模型名。
///
/// 语义：选中 `auto` ⇔ 落盘 `decision.enabled=true`（`defaultModel` 不动，留作回落
/// 基准）；选中任何具体模型 ⇔ 落盘 `defaultModel=<名>` + `decision.enabled=false`。
/// 仅当 [`Config::decision_ready`] 为真时 `auto` 才进候选面与文本命令——
/// 未齐备时 fail-loud 拒绝，不半写、不静默回落主力。
///
/// 保留字优先于同名真实模型（若某 provider 恰好有叫 `auto` 的模型，`/model auto`
/// 仍走路由开关；该模型仍可用 `provider/auto` 全名从选择器选中）。
pub const AUTO_MODEL: &str = "auto";

/// `config.json`（M1a 子集）。
///
/// ⚠️ 键名**以 Epic #3 §4.10 逐字为准**：`schema_version` 是 snake_case，其余为 camelCase
/// （这正是 §4.11 黄金配置测试要钉住的点 —— 键名风格不一致是 spec 事实，不得“统一化”）。
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Config {
    /// schema 版本（M1a = 1）。**snake_case**（Epic §4.10 逐字）。
    #[serde(rename = "schema_version")]
    pub schema_version: u32,
    /// 默认 provider（如 `jingyuan`）。
    pub default_provider: String,
    /// 默认模型（如 `glm-5.3`）。
    pub default_model: String,
    /// 思考档位（**生效值**；#126 / [ADR-022](../docs/design/decisions/adr-022-thinking-level-wiring.md)）。
    ///
    /// 归并优先级 = `--thinking` > 角色 `<name>.toml [model].thinking` > 本字段；
    /// CLI 侧归并后写回本字段 ⇒ **下游唯一读点**（`AgentLoop.thinking`）。值域见
    /// `soxbot_core::provider::thinking::THINKING_LEVELS`；非法值 ⇒ 运行前 fail-loud。
    pub default_thinking_level: String,
    /// 会话目录（支持前导 `~`；落盘实现属 T3）。
    pub session_dir: String,
    /// 审批配置（语义属 T8）。
    pub approval: ApprovalConfig,
    /// 并发配置（ADR-014）。
    pub concurrency: ConcurrencyConfig,
    /// 日志配置（Epic §4.13）。
    pub logging: LoggingConfig,
    /// net 工具配置（#101-T4 + ADR-018：**缺省启用** = 开箱可用；外发仍逐次审批；camelCase 直对齐 core）。
    #[serde(default)]
    pub net: soxbot_core::tools::net_tools::NetConfig,
    /// keychain 凭据回退（C-1：解析顺序固定 ENV > keychain；缺省 false = M1a 行为）。
    #[serde(default)]
    pub use_keychain: bool,
    /// 图像处理配置（#131 T3.3：**全局缺省**；`models.json` 每模型可覆盖）。
    #[serde(default)]
    pub images: ImagesConfig,
    /// 全屏渲染模式（**#142 DOC-6**；pi `tuiMode`）：`regular` | `fullscreen`。
    ///
    /// 归并优先级 = `--tui-mode` > 本字段 > **缺省 `fullscreen`**（DOC-6 起翻转；
    /// 逃生舱 `--tui-mode regular` 保 #141 行为）。
    #[serde(default)]
    pub tui_mode: Option<String>,
    /// 全屏滚动条（pi `fullscreenScrollbar`）：`auto`（缺省）| `always` | `hidden`。
    #[serde(default)]
    pub fullscreen_scrollbar: Option<String>,
    /// 全屏滚轮行数（pi `fullscreenWheelScrollLines`）：`auto`（缺省）或正整数。
    #[serde(default)]
    pub fullscreen_wheel_scroll_lines: Option<serde_json::Value>,
    /// 选中即复制（pi `fullscreenCopyOnSelect`；缺省 **true**）。
    #[serde(default)]
    pub fullscreen_copy_on_select: Option<bool>,
    /// TUI 主题名（#112-P5b：dark/light/system/自定义名；缺省 None ⇒ TUI 探测默认）。
    #[serde(default)]
    pub theme: Option<String>,
    /// **顾问模型**（#151 D1~D7；选填；`provider/model` 或短名；缺省 = 无顾问 = 现状 AC-11）。
    ///
    /// 归并优先级 = `--advisor` > 本字段 > None；CLI 侧归并后写回本字段 ⇒ **下游唯一读点**。
    /// rank 配对校验在会话启动 / 顾问设定 / 主模型切换时执行（§4.2 触发点 4 处）。
    #[serde(default)]
    pub advisor_model: Option<String>,
    /// **分类器模型**（#176 T4；选填；`provider/model` 或短名；缺省 = 不挂载 = 现状）。
    ///
    /// 内部结构化判定（`classifier::classify`）专用——**不注入工具段**（模型不可见），
    /// 无消费面时仅作配置登记（Unclear/Unavailable 由消费方自定降级语义）。
    #[serde(default)]
    pub classifier_model: Option<String>,
    /// #152 §6.2：`T_total` 覆盖（秒，`config.timeoutTotalSecs`）。
    ///
    /// `None`（缺省）= 300s；`Some(n>0)` = `T_total=n`；`Some(0)` = **关闭看门狗**
    /// （三项全零，回退 T2 前行为——风险表「配置置 0 = 关闭看门狗」原话）。
    /// `T_first_byte` 有独立覆盖键 `timeoutFirstByteSecs`（见下）；`T_idle` 保持缺省。
    #[serde(default)]
    pub timeout_total_secs: Option<u64>,
    /// #152 §6.2：`T_first_byte` 覆盖（秒，`config.timeoutFirstByteSecs`）。
    ///
    /// `None`（缺省）= 120s（慢渠道友好）；`Some(n>0)` = `T_first_byte=n`；
    /// `Some(0)` = 单独关闭首字看门狗（`T_idle`/`T_total` 不受影响）。
    #[serde(default)]
    pub timeout_first_byte_secs: Option<u64>,
    /// **ADR-041 Amended**：API 错误自动重试次数上限（`config.retryMaxAttempts`）。
    ///
    /// `None`（缺省）= **10**（对齐 pi 预算）；`Some(n>0)` = 上限 `n`；
    /// `Some(0)` = **关闭自动重试**（与 `timeoutTotalSecs=0` 关看门狗同款 escape
    /// hatch 语义）。生效上限另受退避序列长度钳制（`min(本值, 序列长)`）。
    /// 分类：瞬时错误（网络/5xx/429-限流/首字·空闲超时/坏载荷/空响应）退避重试；
    /// 确定性错误（400/413/T_total/协议/配置）不重试；余额与凭据类暂停告知。
    #[serde(default)]
    pub retry_max_attempts: Option<u32>,
    /// **ADR-032**：上下文压缩配置（缺省即启用自动压缩）。
    #[serde(default)]
    pub compact: CompactConfig,
    /// **#173 多语言**：界面/prompt 语言覆盖（`zh` / `en` / `ja`）。
    ///
    /// 归并优先级 = 本字段 > `LC_ALL` > `LC_MESSAGES` > `LANG` > 平台探测 > `en`
    /// （见 `soxbot_core::i18n`）。`None`（缺省）= 不覆盖，走 locale 判定。
    ///
    /// ★ 非法值**在写入时**就 fail-closed（`config set lang fr` 直接报错）——不静默
    ///   写成脏值；手改配置留下脏值时由判定链回落 `en` 并在 `/settings` 显式标注。
    #[serde(default)]
    pub lang: Option<String>,
    /// **#198 T1**：footer 成本计算的价格源（`pricemon` 缺省 / `models-dev`）。
    ///
    /// pricemon.net（CNY 计价）缺省；models.dev（USD 计价）备选。
    /// ★ 非法值在写入时就 fail-closed（同 `lang` 判例）——不静默写成脏值。
    #[serde(default)]
    pub price_source: Option<String>,
    /// **#232 M1**：默认角色名（`<home>/roles/<name>.md` + 同名 sidecar）。
    ///
    /// 为什么需要这个键：daemon 侧（[`crate::run_driver`]）从来没有角色来源 ——
    /// TUI 的 `/role` 只改进程内 cell、`--role` 只作用当次进程，所以 daemon 装配时
    /// `role_prompt`/`role_policy`/`role_name` 长期是 `None`（与 TUI 能力不同源）。
    /// 本键把「默认角色」落成**跨入口可见的事实**：daemon 与 TUI 都能读到同一个值，
    /// 于是两边都走 [`crate::assembly::assemble_role`] 这一个装配点。
    ///
    /// `None`（缺省）= 无角色（**零行为变化**：与 #232 之前逐字节一致）。
    /// CLI 的 `--role` / TUI 的 `/role` 仍可覆盖本键（会话级覆盖，优先级更高）。
    /// 非法角色名在装配期 fail-loud（未知角色 ⇒ 报错并列可用清单，不静默降级）。
    #[serde(default)]
    pub role: Option<String>,
    /// **#198 T1**：footer 成本显示币种（8 选 1；缺省跟随平台 locale，未识别回落 USD）。
    ///
    /// ★ 与 `lang` **解耦**（业主裁定 A）：`locale→Currency` 用平台探测的原始串映射
    /// （不经 `Lang` 三语归一），`en-GB→GBP` 等 8 币种缺省全部可达；
    /// 非法值在写入时就 fail-closed（同 `lang` 判例）。
    #[serde(default)]
    pub currency: Option<String>,
    /// **#174**：工具暴露治理（`tools.exposure` 工具名→档位 + `tools.promptCharsLimit` 阈值）。
    ///
    /// 缺省分档（S1 起）：`mcp_` 前缀（MCP 工具池 wire 名 `mcp_<server>_<tool>`）缺省
    /// `Deferred`（只进 `tool_search` 索引，命中后按需注入）；内建工具缺省 `Full`。
    /// 显式 `tools.exposure` 覆盖优先（两个方向均可覆盖）。
    #[serde(default)]
    pub tools: ToolsExposureConfig,
    /// **ADR-033 D5（M5 前移，业主裁定 B→A）**：delegate 子代理预算与并发护栏。
    ///
    /// 缺省值 = 保守护栏（见 [`DelegateConfig`] 字段缺省）：单 Run 累计 8 个、并发 1
    /// （= 现状串行零变化）、单子 Run 无 token 上限、墙钟 600s。
    #[serde(default)]
    pub delegate: DelegateConfig,
    /// **#197 T2**：TypeSafe Jev（System One）意图路由配置段（`jev.*`）。
    ///
    /// **decision-model D4 迁移段**：0.8.1 发布形态（特殊渠道 + 自带凭据旁路）；
    /// 读取时警告 + 自动映射到 `decision` 段，两个版本后移除（业主裁定 4A）。
    #[serde(default)]
    pub jev: Option<JevConfig>,
    /// **decision-model D2**：决策面配置段（`decision.*`）——provider/endpoint/key
    /// 全部回归 models.json 统一体系，config 只做决策面选型 + 高/中/低分层指配。
    ///
    /// **缺段 = 完全不挂载**（AC-1 零配置不变式，同 `jev` 判例）：路由模块不构造、
    /// 不注入、journal 无 `intent-route` 行 ⇒ 主环行为逐字节一致。
    #[serde(default)]
    pub decision: Option<DecisionConfig>,
    /// **S3（longrun-stability）**：后台任务资源守卫（`bgTasks.*`）。
    ///
    /// 缺省 = 两个上限都不设 ⇒ **行为与 S3 之前逐字节一致**（AC：零配置零变化）。
    /// 超限 ⇒ 整组 SIGKILL 收口，死因记 [`soxbot_core::agent::bg_registry::DeathCause::ResourceLimit`]。
    #[serde(default)]
    pub bg_tasks: BgTasksConfig,
    /// **S3（longrun-stability）**：父 Run 活性护栏（`run.*`）。
    ///
    /// 父 Run 的「无进展判死」阈值入口（`run.idleTimeoutSecs`，缺省 300）。
    /// **孩子面同源**：`delegate.idleTimeoutSecs` 缺省仍取同一常量
    /// [`soxbot_core::agent::IDLE_FAIL_SECS`]（两处数值本就同源，见 plan「事实修订」）；
    /// 本段是**父 Run 的配置入口**，不是第二份阈值实现。
    #[serde(default)]
    pub run: RunSupervisionConfig,
}

/// **S3（longrun-stability）**：父 Run 活性护栏配置段（`run.*`，camelCase）。
///
/// 两个键：`idleTimeoutSecs`（无进展判死，缺省 300）与 `maxWallSecs`
/// （墙钟总预算，缺省 0 = 关闭）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunSupervisionConfig {
    /// 父 Run **无进展判死阈值**（秒）。`None`（缺省）= 300
    /// （[`soxbot_core::agent::IDLE_FAIL_SECS`]）；`Some(0)` = **关闭** idle 判据；
    /// `Some(n>0)` = `n` 秒。负值 ⇒ `validate` fail-closed 并定位到字段。
    ///
    /// 用 `Option<i64>` 而不是 `u64`：serde 对负输入只给行列号不定位字段，负值由
    /// [`Config::validate`] fail-closed 并定位到字段（同 `bgTasks.*` 判例）。
    #[serde(default)]
    pub idle_timeout_secs: Option<i64>,
    /// **S4**：父 Run **墙钟总预算**（秒）。`None`/`Some(0)`（缺省）= **关闭**
    /// （「一直往前」的缺省语义交给 idle + 轮次两轴）；`Some(n>0)` = 整轮总时长
    /// 上限，到点 ⇒ 取消本轮且**不续跑**（预算已耗尽，续跑必然立刻再超）。
    ///
    /// **缺省关闭的理由**：硬缺省值会砍掉正当长任务（长构建 / 长测试 / 大批量子代理），
    /// 而 idle 判据已经能抓「真卡住」。负值 ⇒ `validate` fail-closed。
    #[serde(default)]
    pub max_wall_secs: Option<i64>,
    /// **#232 T7（AC-6）**：事件总线**每客户端容量**（`EventsResume` 历史窗口同此值）。
    ///
    /// `None`（缺省）= [`crate::dispatch::DEFAULT_EVENT_CAPACITY`]（256）；
    /// `Some(n)` = `n`（下限 1，由 [`EventBus::with_backpressure`] 钳制）。
    /// 非正数 ⇒ `validate` fail-closed（同 `idleTimeoutSecs` 判例）。
    ///
    /// 用途：`EventsResume` 的**历史窗口**就是这个容量——窗口滑过之后重开的客户端
    /// 补不齐（`gap_from != 0`，ADR-136 §4 已登记的边界）。把容量做成可配置键，
    /// 运维面就能按会话规模调大，而不必改代码。
    #[serde(default)]
    pub event_capacity: Option<i64>,
    /// **#232 T7（AC-6）**：事件总线**背压策略**（`drop-oldest` | `disconnect`）。
    ///
    /// `None`（缺省）= `DropOldest`（丢最旧、保留最新；丢弃计数可观测）。
    /// `disconnect` = 断开慢消费者（其出口被摘除 ⇒ 客户端读到 EOF）。
    /// 非法值 ⇒ `validate` fail-closed（字段定位 `run.eventBackpressure`）。
    #[serde(default)]
    pub event_backpressure: Option<String>,
}

impl RunSupervisionConfig {
    /// 生效的 idle 判死阈值（秒；`0` = 关闭）。
    ///
    /// **唯一折算点**：配置 → 判定阈值只在这里发生（`Config::validate` 已保证非负），
    /// 调用方（runtime 看护 / TUI 巡检）拿到的都是秒数，不各自再判一遍。
    #[must_use]
    pub fn resolved_idle_timeout_secs(&self) -> u64 {
        match self.idle_timeout_secs {
            None => soxbot_core::agent::IDLE_FAIL_SECS,
            Some(v) => u64::try_from(v).unwrap_or(0),
        }
    }

    /// **S4**：生效的墙钟总预算（秒；`0` = 关闭）。
    ///
    /// 与 [`Self::resolved_idle_timeout_secs`] 同款「唯一折算点」纪律。
    #[must_use]
    pub fn resolved_max_wall_secs(&self) -> u64 {
        match self.max_wall_secs {
            None => 0,
            Some(v) => u64::try_from(v).unwrap_or(0),
        }
    }

    /// **#232 T7（AC-6）**：生效的事件总线容量（`EventsResume` 历史窗口同此值）。
    ///
    /// 唯一折算点（同 `resolved_*` 判例）：`None` ⇒ 缺省 256；`Some(n)` ⇒ `n`
    /// （`validate` 已保证 1..=MAX；`usize` 溢出或越界时回落缺省——不 panic）。
    #[must_use]
    pub fn resolved_event_capacity(&self) -> usize {
        match self.event_capacity {
            None => crate::dispatch::DEFAULT_EVENT_CAPACITY,
            Some(v) => usize::try_from(v)
                .ok()
                .filter(|n| *n > 0 && *n <= crate::dispatch::MAX_EVENT_CAPACITY)
                .unwrap_or(crate::dispatch::DEFAULT_EVENT_CAPACITY),
        }
    }

    /// **#232 T7（AC-6）**：生效的事件总线背压策略（`run.eventBackpressure`）。
    ///
    /// 唯一折算点（同 `resolved_*` 判例）：`None` ⇒ `DropOldest`；
    /// `Some(s)` ⇒ `BackpressurePolicy::parse(s)`，**解析不了回落 `DropOldest`**
    /// （`validate` 已经 fail-closed 拒掉非法值；这里是绕过 validate 的兜底）。
    #[must_use]
    pub fn resolved_event_backpressure(&self) -> crate::dispatch::BackpressurePolicy {
        match self.event_backpressure.as_deref() {
            None => crate::dispatch::BackpressurePolicy::DropOldest,
            Some(s) => crate::dispatch::BackpressurePolicy::parse(s)
                .unwrap_or(crate::dispatch::BackpressurePolicy::DropOldest),
        }
    }
}

/// **decision-model D2**：决策面配置段（`decision.*`，camelCase）。
///
/// 决策模型（`model`）与执行模型（`high`/`mid`/`low`）一律 `provider/model` 形式、
/// 一律在 models.json 登记（D1 `role` 标记）；**不存在独立凭据/端点旁路**——
/// 凭据解析全部走 provider 段（keychain/env 同 execution 判例）。
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DecisionConfig {
    /// 决策模型（`provider/model`；models.json 中须 `role: "decision"`）。
    #[serde(default)]
    pub model: Option<String>,
    /// 高档执行模型（`provider/model`；缺省 = 现役主力，即不替换）。
    #[serde(default)]
    pub high: Option<String>,
    /// 中档执行模型（`provider/model`；首版预留不消费，登记面先落）。
    #[serde(default)]
    pub mid: Option<String>,
    /// 低档执行模型（`provider/model`；即意图路由命中后的目标，原 cheapModel）。
    #[serde(default)]
    pub low: Option<String>,
    /// 意图路由总开关；**缺段即关**。`false` 与缺段等价（不挂载）。
    #[serde(default)]
    pub enabled: bool,
    /// 采信阈值（choice 概率下限；判据：noul≥0.7 且 choice_prob≥threshold）。
    #[serde(default = "decision_default_threshold")]
    pub threshold: f64,
    /// **3tier D4**：mid 档置信带下限（3A/4A——light 判档要求更高置信度，
    /// 否则一律取高档）。`midThreshold >= threshold`（值域校验）。
    #[serde(default = "decision_default_mid_threshold")]
    pub mid_threshold: f64,
    /// 判定超时（毫秒，缺省 800；超时 ⇒ fail-open 回落主力）。
    #[serde(default = "decision_default_timeout_ms")]
    pub timeout_ms: u64,
    /// TUI 状态栏显示独立开关（缺省 true；显示开关 ≠ 路由开关）。
    #[serde(default = "decision_default_show_in_tui")]
    pub show_in_tui: bool,
    /// #211 D5：审批辅助子段（缺段即关；复用 `decision.model` 单一决策模型）。
    #[serde(default)]
    pub approval_assist: Option<ApprovalAssistConfig>,
}

/// #211 D5：审批辅助配置——`decision.approvalAssist{enabled, threshold, timeoutMs}`。
/// 缺段/`enabled=false` ⇒ 审批路径逐字节不变（AC-1）。
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ApprovalAssistConfig {
    /// 子开关；缺段即关。`enabled` 要求 `decision.enabled=true` 且 `decision.model`
    /// 已配（复用同一决策模型与凭据）。
    #[serde(default)]
    pub enabled: bool,
    /// Noul 风险门阈值（缺省 0.7；值域 0.0..=1.0）。
    #[serde(default = "decision_default_threshold")]
    pub threshold: f64,
    /// 判定超时（毫秒，缺省 800；旁路超时 ⇒ 该次无建议，不阻塞提问）。
    #[serde(default = "decision_default_timeout_ms")]
    pub timeout_ms: u64,
}

fn decision_default_threshold() -> f64 {
    0.7
}

fn decision_default_mid_threshold() -> f64 {
    0.85
}

fn decision_default_timeout_ms() -> u64 {
    800
}

fn decision_default_show_in_tui() -> bool {
    true
}

/// **decision-model D4**：旧 `jev` 段（0.8.1 形态，兼容迁移）。
///
/// 读取即警告 + 按 D4 映射到 [`DecisionConfig`]：`cheapModel → decision.low`、
/// `threshold/timeoutMs/showInTui` 平移、`apiKeyRef/provider/baseUrl` 因 provider 化
/// **弃用**（凭据改走 provider 段）。两个版本后移除本段与映射逻辑。
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JevConfig {
    #[serde(default)]
    pub provider: Option<String>,
    #[serde(default)]
    pub api_key_ref: Option<String>,
    #[serde(default)]
    pub base_url: Option<String>,
    /// 旧意图路由旋钮段（映射平移到 `decision.*`）。
    #[serde(default)]
    pub intent_routing: Option<LegacyIntentRouting>,
}

/// 旧 `jev.intentRouting.*`（映射平移面；语义不变）。
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LegacyIntentRouting {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub cheap_model: Option<String>,
    #[serde(default = "decision_default_threshold")]
    pub threshold: f64,
    #[serde(default = "decision_default_timeout_ms")]
    pub timeout_ms: u64,
    #[serde(default = "decision_default_show_in_tui")]
    pub show_in_tui: bool,
}

impl JevConfig {
    /// D4 映射：旧段 → 新 `DecisionConfig`（缺字段走新段缺省；`apiKeyRef/provider/
    /// baseUrl` 弃用不映射）。**纯函数**，load 后即调（警告与映射在 config 加载面）。
    #[must_use]
    pub fn to_decision(&self) -> DecisionConfig {
        let ir = self.intent_routing.clone().unwrap_or_default();
        DecisionConfig {
            model: None,
            high: None,
            mid: None,
            low: ir.cheap_model,
            enabled: ir.enabled,
            threshold: ir.threshold,
            mid_threshold: decision_default_mid_threshold(),
            timeout_ms: ir.timeout_ms,
            show_in_tui: ir.show_in_tui,
            approval_assist: None,
        }
    }
}

/// **ADR-033 D5**：delegate 预算/并发护栏配置段（`delegate.*`，camelCase）。
///
/// 设计口径（与 #152 `timeoutTotalSecs` 同源语义）：
/// - `0` = 关闭该项护栏（显式 escape hatch；不静默，运行前 stderr 告警）；
/// - 缺省（用户未写配置）= 保守护栏**开**——delegate 是成本放大器（一个 `delegate`
///   工具调用 = 一整次模型会话），无护栏即 fork 炸弹面（ADR-033 D5「预算硬上限」）。
///
/// ★ `Default` **手写**（不得 derive）：`Config.delegate` 字段级 `#[serde(default)]`
///   走 `DelegateConfig::default()`——derive 出来是全 0 = 护栏静默全关
///   （实测踩过：e2e 假红暴露 maxSubagents=0 触发关闭告警）。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DelegateConfig {
    /// 单次主 Run 累计可派生子代理总数（全部 `delegate` 调用之和）。
    /// 超限 ⇒ fail-closed：该 `delegate` 调用返回错误文本入 tool_result（模型可换方案）。
    /// `0` = 关闭总数护栏。
    #[serde(default = "delegate_default_max_subagents")]
    pub max_subagents: u32,
    /// 同时运行的子代理数上限。
    /// **缺省 4（T2，业主裁定「该用就用」）**——旧缺省 1 使 fanout 实际串行（worker
    /// 池大小 = max(1, max_concurrent)，tasks 并行名存实亡）；单发路径不受此值影响
    /// 顺序语义。`0` 视作 1（并发 0 = delegate 永远失败，无意义）。
    #[serde(default = "delegate_default_max_concurrent")]
    pub max_concurrent: u32,
    /// 单个子 Run 墙钟上限（秒）。超时 ⇒ 子 Run 被取消，结果 `ok=false`（诚实交付）。
    /// `0` = 关闭（子 Run 跟随父 Run 的 T_total 看门狗与 cancel 通道）。
    ///
    /// **业主 2026-11**：原缺省 600s 对长任务是假护栏（长任务被硬截断，而卡死的
    /// 却不被发现）。现在缺省提到 3600s，真正的「卡住」看门交给
    /// [`Self::idle_timeout_secs`]（无进展 300s 判死）。
    #[serde(default = "delegate_default_timeout_secs")]
    pub timeout_secs: u64,
    /// **业主 2026-11**：子代理**无进展**判定阈值（秒）。
    ///
    /// 口径：子 Run 每发生一个事件（轮次开始 / 工具调用 / 正文增量…）即重置 idle 计时；
    /// 连续 `idleTimeoutSecs` 秒没有任何事件 ⇒ 判定子代理卡住，取消它并如实交回失败
    /// （`ok=false` + 原因文本）。缺省 300；`0` = 关闭（只靠墙钟）。
    #[serde(default = "delegate_default_idle_timeout_secs")]
    pub idle_timeout_secs: u64,
    /// 单个子 Run token 上限（input+output 累计，经 `Usage` 事件聚合）。
    /// 超限 ⇒ 子 Run 提前终止（`ok=false`，结果文本注明预算超限）。`0` = 关闭。
    #[serde(default)]
    pub max_tokens: u64,
    /// **ADR-033 M3（D3 传送，Q1 裁定）**：intercom 投递语义段（`delegate.intercom.*`）。
    #[serde(default)]
    pub intercom: IntercomConfig,
    /// **ADR-033 M4（D4 council，OQ-10 裁定）**：council 评审成员数上限
    /// （`delegate.councilMembers`）。缺省 3；`0` = council 关闭（工具不注入）；
    /// 值域 `0..=MAX_COUNCIL_MEMBERS(8)`，调用面钳制到 8（`core::agent::council`
    /// `MAX_COUNCIL_MEMBERS`；超过视角数 3 的成员循环复用视角）。
    /// **并发语义（评审 M-2 如实口径）**：council N 路 advisor 单轮并行**不经**
    /// `maxConcurrent` 闸——成员上限 8 即并发上界（只读单轮请求，无工具面），
    /// `DelegateBudgetState` 仅约束 delegate 子代理，两闸互不相干。
    #[serde(default = "delegate_default_council_members")]
    pub council_members: u32,
    /// **ADR-033 M4（D4 rolling，OQ-11/14 裁定）**：rolling 接力链棒数上限
    /// （`delegate.chainMaxSteps`）。缺省 16；超限 ⇒ 启动即拒（fail-closed，
    /// 不截链——诚实口径：直接不受理，不给跑一半才断）。
    /// **`0` = 不设上限（评审 M-5 如实口径）**：哨兵语义与 `maxSubagents=0`/
    /// `timeoutSecs=0` 同族（关闭护栏）；上限校验在 TUI `start_chain` 层，
    /// `run_delegate_chain` 本身不设限（当前唯一调用方即 TUI，函数 doc 已注明）。
    /// 每棒墙钟/token 预算沿用 `timeoutSecs`/`maxTokens` 独立起算（B 批 resume
    /// 现状，零新机制）。
    #[serde(default = "delegate_default_chain_max_steps")]
    pub chain_max_steps: u32,
    /// **delegate 全局派生开关**（业主裁定：无角色也可用 subagent——「该用就用」）。
    ///
    /// `true` ⇒ **无角色**的主会话也注入 delegate seam（工具表含 `delegate`，
    /// 模型可 `delegate(goal)` 自由派生——子 role 恒 None ⇒ config 缺省模型）。
    /// 缺省 `false` = 现状零变化（AC-6：门控仍锚在角色 sidecar `can_delegate`）。
    ///
    /// 优先级（主会话侧，`run_once`）：**角色 sidecar 显式声明优先**——
    /// `role_name = Some(rn)` 时仍走 `load_role_can_delegate`（sidecar 存在但未开
    /// `can_delegate` ⇒ 不因全局开关翻真——角色方明示「此角色不派生」是更近的意图）；
    /// `role_name = None`（无角色/`-p` 裸跑/TUI 默认）时读本开关。
    /// 子代理侧不受本键影响（深度=1 防环不变——child 的 seam 恒 None）。
    #[serde(default)]
    pub enabled: bool,
}

/// **ADR-033 M3（D3 传送）**：`/tell` 跨会话插话的投递语义（Q1 业主裁定）。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IntercomConfig {
    /// 对端**空闲**收到 follow_up ⇒ 自动开新 run（pi `send` 语义）。
    /// `false` = 仅角标提示，待业主确认后才开轮（诚实边界：本批两种均只落盘配置，
    /// 行为接线在 TUI 空闲臂）。缺省 `true`。
    #[serde(default = "intercom_default_auto_run")]
    pub auto_run: bool,
}

impl Default for IntercomConfig {
    fn default() -> Self {
        Self {
            auto_run: intercom_default_auto_run(),
        }
    }
}

fn intercom_default_auto_run() -> bool {
    true
}

impl Default for DelegateConfig {
    fn default() -> Self {
        Self {
            max_subagents: delegate_default_max_subagents(),
            max_concurrent: delegate_default_max_concurrent(),
            timeout_secs: delegate_default_timeout_secs(),
            idle_timeout_secs: delegate_default_idle_timeout_secs(),
            max_tokens: 0,
            intercom: IntercomConfig::default(),
            council_members: delegate_default_council_members(),
            chain_max_steps: delegate_default_chain_max_steps(),
            enabled: false,
        }
    }
}

fn delegate_default_chain_max_steps() -> u32 {
    16
}

fn delegate_default_max_subagents() -> u32 {
    8
}
fn delegate_default_max_concurrent() -> u32 {
    4
}
fn delegate_default_timeout_secs() -> u64 {
    3600
}

/// 子代理无进展阈值缺省（业主 2026-11：idle 300s 判卡住）。
const fn delegate_default_idle_timeout_secs() -> u64 {
    soxbot_core::agent::IDLE_FAIL_SECS
}
fn delegate_default_council_members() -> u32 {
    3
}

/// #174：工具暴露配置段。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ToolsExposureConfig {
    /// 工具名 → 档位（`full` / `deferred` / `disabled`；缺省 full）。
    #[serde(default)]
    pub exposure: std::collections::BTreeMap<String, String>,
    /// 组装后工具段字符数上限（`0` = 不设限——缺省；`>0` 超限 fail-closed）。
    #[serde(default)]
    pub prompt_chars_limit: u64,
    /// #192 codemode：`codeTool` 配置（None = 未配置 = `code` 工具不存在 = 现状）。
    #[serde(default)]
    pub code_tool: Option<CodeToolNode>,
}

/// #192 codemode：`tools.codeTool` 节点（存在即注入 `code` 工具）。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodeToolNode {
    /// 输出上限（字符数；0/缺省 = 20000）。
    #[serde(default)]
    pub max_output: u64,
    /// 脚本超时（毫秒；0/缺省 = 30000）。
    #[serde(default)]
    pub timeout_ms: u64,
}

impl CodeToolNode {
    /// → core [`soxbot_core::tools::codemode::CodeToolConfig`]（0 回落缺省）。
    #[must_use]
    pub fn to_core(&self) -> soxbot_core::tools::codemode::CodeToolConfig {
        let d = soxbot_core::tools::codemode::CodeToolConfig::default();
        soxbot_core::tools::codemode::CodeToolConfig {
            max_output: if self.max_output == 0 {
                d.max_output
            } else {
                usize::try_from(self.max_output).unwrap_or(d.max_output)
            },
            timeout_ms: if self.timeout_ms == 0 {
                d.timeout_ms
            } else {
                self.timeout_ms
            },
        }
    }
}

/// 图像处理配置（#131 T3.3：`images.autoResize`）。
///
/// ★ 这里只是**全局缺省**；`models.json` 的每模型 `images.autoResize` 优先。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImagesConfig {
    /// 超过 `RESIZE_TRIGGER_PX`（2000）时是否自动降采样（**只缩不放**）。
    ///
    /// `false` ⇒ **不缩**，大图按原样送（仍受体积/硬上限约束并 fail-loud）
    /// —— 这是 AC-11 的「用户可以把压缩关掉」。
    #[serde(default = "images_default_auto_resize")]
    pub auto_resize: bool,
}

impl Default for ImagesConfig {
    fn default() -> Self {
        Self { auto_resize: true }
    }
}

/// **ADR-032**：上下文压缩配置。
///
/// 缺省值 = 自动阈值 0.8 / 保留 0.25 / 摘要上限 4096 / 最少保留 0。
/// `threshold = 0.0` ⇒ **关闭自动压缩**（仅 `/compact` 手动）。
///
/// **#175**：`reserveTokens` / `keepRecentTokens`（绝对 token 数）与
/// `modelOverrides`（按 provider/model 覆盖）加入参数面；缺省 = 与 #175 之前
/// 行为逐字节一致（AC-3 零配置零变化）。
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompactConfig {
    /// 自动触发阈值（装配后估算占 `context_window` 比例）。
    ///
    /// `estimate_tokens` 为字符级粗估（误差最坏约 ±20%）；阈值 0.8 ⇒ 估算命中阈值时
    /// 实际占用最坏 0.96，仍低于 1.0——20% 裕量即为此设计。
    #[serde(default = "compact_default_threshold")]
    pub threshold: f64,
    /// 尾部保留比例（占 `context_window`）；小窗口回退时减半。
    #[serde(default = "compact_default_keep_ratio")]
    pub keep_ratio: f64,
    /// 压缩摘要请求的 `max_tokens` 上限。
    #[serde(default = "compact_default_max_summary_tokens")]
    pub max_summary_tokens: u64,
    /// 保留段最少消息条数（0 = 允许全压缩）。
    #[serde(default)]
    pub min_keep_messages: usize,
    /// **#175**：为压缩预留的 tokens（`threshold × window − reserveTokens`
    /// 为触发线；保留预算同样扣减；0 = 不预留——缺省）。
    ///
    /// 用 `i64` 承接：serde 对负值报行列号不报字段，负值由 [`Config::validate`]
    /// fail-closed 并定位到字段（AC-5）。
    #[serde(default)]
    pub reserve_tokens: i64,
    /// **#175**：压缩时保留的最近消息 tokens **下限**（0 = 无下限——缺省）。
    #[serde(default)]
    pub keep_recent_tokens: i64,
    /// **#175**：按 provider/model 的压缩参数覆盖（撞号取最具体匹配，见
    /// [`CompactConfig::params_for`]；缺省 = 空，AC-3 零配置零变化）。
    #[serde(default)]
    pub model_overrides: Vec<CompactModelOverride>,
    /// **#175 T3**：摘要生成请求独立参数（对齐 pi `branchSummary`：摘要过程与
    /// 会话参数解耦；缺省全 `None` ⇒ 落回主参数，AC-3）。
    #[serde(default)]
    pub branch_summary: BranchSummaryConfig,
}

fn compact_default_threshold() -> f64 {
    0.8
}
fn compact_default_keep_ratio() -> f64 {
    0.25
}
fn compact_default_max_summary_tokens() -> u64 {
    4096
}

impl Default for CompactConfig {
    fn default() -> Self {
        Self {
            threshold: compact_default_threshold(),
            keep_ratio: compact_default_keep_ratio(),
            max_summary_tokens: compact_default_max_summary_tokens(),
            min_keep_messages: 0,
            reserve_tokens: 0,
            keep_recent_tokens: 0,
            model_overrides: Vec::new(),
            branch_summary: BranchSummaryConfig::default(),
        }
    }
}

/// **S3（#bg-governance）**：后台任务资源守卫配置（`bgTasks.*`，camelCase）。
///
/// 语义（业主 O1 拍板「零依赖保守实现」、S3 验收列）：
/// - 两个上限**都缺省 = 不限**（`None`）⇒ 零配置零变化；
/// - 任一上限被设置 ⇒ 监控线程在既有 250ms 采样节拍上比对，**超限即整组 SIGKILL**
///   （走 `terminate_group`，不留残余），死因记 `ResourceLimit`；超时口径不受影响；
/// - 采样**失败**（`ps` 不可用等）⇒ 该次不判超限（降级为「不设限」并留诊断），
///   **绝不**因为采不到数就杀任务——避免误杀。
///
/// 用 `i64` 承接负值：serde 对负输入只给行列号不定位字段，负值由
/// [`Config::validate`] fail-closed 并定位到字段（同 `compact.reserveTokens` 判例）。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BgTasksConfig {
    /// 单任务进程组峰值 RSS 上限（MiB）。`None`（缺省）= 不限。
    #[serde(default)]
    pub max_rss_mb: Option<i64>,
    /// 单任务进程组累计 CPU 秒数上限。`None`（缺省）= 不限。
    #[serde(default)]
    pub max_cpu_seconds: Option<i64>,
}

impl Default for BgTasksConfig {
    fn default() -> Self {
        Self {
            max_rss_mb: None,
            max_cpu_seconds: None,
        }
    }
}

impl BgTasksConfig {
    /// 折算成 core 侧的资源上限（`None` = 不限；非正值一律视为「不限」——
    /// `0` 在语义上是「一启动就杀」，无意义，按不限处理并在 validate 里 fail-closed）。
    #[must_use]
    pub fn limits(&self) -> soxbot_core::agent::bg_registry::ResourceLimits {
        soxbot_core::agent::bg_registry::ResourceLimits {
            max_rss_mb: self
                .max_rss_mb
                .and_then(|v| u64::try_from(v).ok())
                .filter(|v| *v > 0),
            max_cpu_seconds: self
                .max_cpu_seconds
                .and_then(|v| u64::try_from(v).ok())
                .filter(|v| *v > 0),
        }
    }
}

impl CompactConfig {
    /// **#175 T2**：按 provider/model 取压缩参数（取参**单一真源**）。
    ///
    /// `modelOverrides` 按「provider 精确 > provider 通配 > 仅 model 精确」优先
    /// 命中最具体覆盖（同一优先级内后条胜出——配置语义「后写的覆盖先写的」）；
    /// 未命中 ⇒ 基础段原样产出（AC-2 / AC-3）。热切换后以当前 `sel` 调用即生效。
    #[must_use]
    pub fn params_for(
        &self,
        provider: &str,
        model: &str,
    ) -> soxbot_core::agent::compact::CompactParams {
        let base = soxbot_core::agent::compact::CompactParams {
            threshold: self.threshold,
            keep_ratio: self.keep_ratio,
            max_summary_tokens: self.max_summary_tokens,
            min_keep_messages: self.min_keep_messages,
            reserve_tokens: self.reserve_tokens.max(0) as u64,
            keep_recent_tokens: self.keep_recent_tokens.max(0) as u64,
            summary: soxbot_core::agent::compact::SummaryParams {
                max_summary_tokens: self.branch_summary.max_summary_tokens,
                thinking: self
                    .branch_summary
                    .thinking
                    .as_deref()
                    .map(|t| soxbot_core::provider::thinking::ThinkingLevel::parse(t))
                    .transpose()
                    .ok()
                    .flatten(),
            },
        };
        let mut best: Option<(u8, &CompactModelOverride)> = None;
        for ov in &self.model_overrides {
            // 评审 M-B4：仅-model 条目（provider 缺省/未设）原 rank=0 永不命中 = 死配置。
            // 修正后语义：model 精确 > model 通配；同维 provider 精确 > provider 通配。
            // rank：4 双精确 > 3 provider 精确+model 精确条目碰撞位 > 2 仅 provider 精确
            // > 1 通配（provider=* 或双缺省维度）。此处按「最具体者胜、后条平级胜出」。
            let prov_exact = ov.provider.as_deref() == Some(provider);
            let prov_wild = ov.provider.as_deref() == Some("*") || ov.provider.is_none();
            let model_exact = ov.model.as_deref() == Some(model);
            let model_wild = ov.model.is_none();
            let rank: u8 = match (prov_exact, prov_wild, model_exact, model_wild) {
                (true, _, true, _) => 4, // provider+model 双精确
                (true, _, _, true) => 2, // provider 精确 + model 通配
                (_, true, true, _) => 2, // provider 通配 + model 精确（仅-model 条目在此真实命中）
                (_, true, _, true) => 1, // 双通配
                _ => 0,                  // provider 精确但 model 不匹配（未命中）
            };
            if rank > 0 && best.map_or(true, |(r, _)| rank >= r) {
                best = Some((rank, ov));
            }
        }
        let Some((_, ov)) = best else {
            return base;
        };
        soxbot_core::agent::compact::CompactParams {
            threshold: ov.threshold.unwrap_or(self.threshold),
            keep_ratio: ov.keep_ratio.unwrap_or(self.keep_ratio),
            max_summary_tokens: ov.max_summary_tokens.unwrap_or(self.max_summary_tokens),
            min_keep_messages: ov.min_keep_messages.unwrap_or(self.min_keep_messages),
            reserve_tokens: ov
                .reserve_tokens
                .map_or(base.reserve_tokens, |v| v.max(0) as u64),
            keep_recent_tokens: ov
                .keep_recent_tokens
                .map_or(base.keep_recent_tokens, |v| v.max(0) as u64),
            summary: base.summary,
        }
    }
}

/// **#175**：按 provider/model 的压缩参数覆盖。
///
/// `provider` / `model` 均可缺省（缺省 = 通配该维度）；`provider = "*"` 为显式通配。
/// 数值字段用 `i64` 承接负值（[`Config::validate`] fail-closed 定位字段，AC-5）。
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompactModelOverride {
    /// provider 名（缺省/* = 通配）。
    #[serde(default)]
    pub provider: Option<String>,
    /// model 名（缺省 = 通配；精确匹配按整串比对）。
    #[serde(default)]
    pub model: Option<String>,
    /// 覆盖：自动触发阈值。
    #[serde(default)]
    pub threshold: Option<f64>,
    /// 覆盖：尾部保留比例。
    #[serde(default)]
    pub keep_ratio: Option<f64>,
    /// 覆盖：摘要 `max_tokens` 上限。
    #[serde(default)]
    pub max_summary_tokens: Option<u64>,
    /// 覆盖：最少保留消息条数。
    #[serde(default)]
    pub min_keep_messages: Option<usize>,
    /// 覆盖：预留 tokens（`i64` 承接负值 ⇒ validate 拒）。
    #[serde(default)]
    pub reserve_tokens: Option<i64>,
    /// 覆盖：保留最近 tokens 下限（`i64` 承接负值 ⇒ validate 拒）。
    #[serde(default)]
    pub keep_recent_tokens: Option<i64>,
}

fn images_default_auto_resize() -> bool {
    true
}

/// **#175 T3**：摘要生成请求独立参数（`compact.branchSummary`）。
///
/// 语义对齐 pi `branchSummary`：摘要过程与触发/切割参数解耦——摘要正文进会话
/// 历史，思考不落盘；独立 `maxSummaryTokens` / `thinking` 可单独配。缺省全
/// `None` ⇒ 落回主参数（AC-3 零配置零变化）。
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BranchSummaryConfig {
    /// 摘要请求 `max_tokens` 上限（`None` = 落回 `compact.maxSummaryTokens`）。
    #[serde(default)]
    pub max_summary_tokens: Option<u64>,
    /// 摘要请求思考档位（`None` = `off`；值域同 `defaultThinkingLevel`）。
    /// 非法值 fail-closed（validate 拒，AC-5）。
    #[serde(default)]
    pub thinking: Option<String>,
}

/// 审批模式（§4.12；ADR-027 起三态）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ApprovalMode {
    /// **缺省（ADR-027，业主裁定「对齐 pi」）**：bash 自动放行，**不逐条审批**。
    ///
    /// pi 的口径是「不对每次工具调用征求批准」（`docs/security.md`），其闸门只有
    /// **项目信任**（进项目时问一次是否加载项目本地文件）。本仓无项目信任面 ⇒
    /// 缺省即无闸门；风险与回退开关见 ADR-027。
    Auto,
    /// 交互内联确认（`y` / `a` / `n`）；**显式选择**才有。
    Ask,
    /// 一律拒绝 bash（agent 须换方案或明确上报，**不静默绕过**）。
    DenyBash,
    /// #196 M2 auto 档：读放行、文件写入需同意（`/policy auto-mode`）。
    AutoMode,
    /// #196 M2 strict 档：bash/net/fs 读写全需同意（`/policy strict`）。
    Strict,
}

impl ApprovalMode {
    /// 映射到 CLI 面四值策略（TUI 消费；`-p` 面另有旗标级联）。
    #[must_use]
    pub fn to_policy(self) -> crate::run::ApprovalPolicy {
        match self {
            Self::Auto => crate::run::ApprovalPolicy::Auto,
            Self::Ask => crate::run::ApprovalPolicy::Ask,
            Self::DenyBash => crate::run::ApprovalPolicy::Deny,
            Self::AutoMode => crate::run::ApprovalPolicy::AutoFs,
            Self::Strict => crate::run::ApprovalPolicy::Strict,
        }
    }
}

/// 审批配置（语义属 T8；T2 只解析）。
///
/// **`laneCConfirm` 已删除**（`plan-lane-c-option` S1 / 业主裁决 4C）：Lane C 不再需要
/// 「业主先改配置文件才给放行选项」。现行为：交互档（`ask` / `auto-mode` / `strict`）
/// 命中 L1–L6 一律弹确认；`bypass` 直接放行；无交互面（`deny-bash` 等）保持硬拒。
/// 旧配置残留的 `approval.laneCConfirm` 键**被忽略并告警一行**（不报错、不拒启），
/// 告警逻辑在 [`Config::from_json_with_warnings`]。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalConfig {
    /// 审批模式（**默认 `auto`** = 不逐条审批，ADR-027；`ask` = 逐条问，
    /// `deny-bash` = 一律拒绝）。
    pub mode: ApprovalMode,
    /// 审批应答超时毫秒（**T12 T2 daemon 面**：`ApprovalAnswer` 未达 ⇒ fail-closed
    /// Deny——distinct reason 不冒充用户拒绝；`None` = daemon 侧缺省 120s。
    /// CLI/TUI 面不受影响——它们的 hook 无超时语义）。
    #[serde(default)]
    pub answer_timeout_ms: Option<u32>,
}

impl ApprovalConfig {
    /// 已删除的配置键名（残留告警的单一真源：告警与 schema 均引用此处）。
    pub const REMOVED_LANE_C_CONFIRM_KEY: &'static str = "laneCConfirm";
}

/// 并发配置（ADR-014）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct ConcurrencyConfig {
    /// **全局**同时执行的 Run 数上限（跨会话；默认 1）。
    pub max_concurrent_runs: usize,
    /// 单会话同时执行的 Run 数上限（默认 1）。
    pub per_session_max: usize,
    /// 队列策略（M1a 仅 `fifo`）。
    pub queue_policy: QueuePolicy,
}

impl ConcurrencyConfig {
    /// 全局信号量的许可数（`tokio::sync::Semaphore`）。
    #[must_use]
    pub fn global_permits(&self) -> usize {
        self.max_concurrent_runs
    }

    /// 单会话并发窗口。
    #[must_use]
    pub fn per_session_permits(&self) -> usize {
        self.per_session_max
    }
}

/// 队列策略。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QueuePolicy {
    /// 先进先出（M1a 唯一实现；其它值在解析期即报错）。
    Fifo,
}

/// 日志级别。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    /// 最详细。
    Trace,
    /// 调试。
    Debug,
    /// 常规。
    Info,
    /// 警告。
    Warn,
    /// 错误。
    Error,
}

impl LogLevel {
    /// JSONL 日志里使用的名字。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Trace => "trace",
            Self::Debug => "debug",
            Self::Info => "info",
            Self::Warn => "warn",
            Self::Error => "error",
        }
    }
}

/// 日志配置（Epic §4.13）。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoggingConfig {
    /// 日志级别。
    pub level: LogLevel,
    /// 日志目录（支持前导 `~`）。
    pub dir: String,
}

impl Config {
    /// 从 JSON 字符串解析（**不校验**；校验见 [`Config::validate`]）。
    ///
    /// # Errors
    /// JSON 语法错误 / 必需键缺失 / 枚举值非法 ⇒ [`RuntimeError::Config`]。
    pub fn from_json(json: &str) -> Result<Self, RuntimeError> {
        serde_json::from_str(json).map_err(|e| {
            RuntimeError::config(ConfigKind::JsonParse {
                source: e.to_string(),
            })
        })
    }
    /// 从文件读取并解析。
    ///
    /// # Errors
    /// 读取失败 ⇒ [`RuntimeError::Io`]；解析失败 ⇒ [`RuntimeError::Config`]。
    pub fn load(path: &Path) -> Result<Self, RuntimeError> {
        let raw = std::fs::read_to_string(path)
            .map_err(|e| RuntimeError::io(IoOp::ReadConfigJson, path, e))?;
        let mut cfg = Self::from_json(&raw)?;
        cfg.migrate_legacy_jev();
        // ADR-018：托管强制关（环境变量优先于 config 文件）。
        cfg.apply_env_overrides()?;
        Ok(cfg)
    }

    /// decision-model D4：旧 `jev` 段兼容迁移（load 面单一入口）。
    ///
    /// 有 `jev` 段且**未**配置 `decision` 段 ⇒ 按映射规则自动转换并就地挂上；
    /// 两者同存 ⇒ `decision` 优先（用户已迁移），旧段忽略。**不校验**、不 fail——
    /// 迁移面只做机械映射，旋钮非法值由 [`Self::validate`] 统一把关。
    pub fn migrate_legacy_jev(&mut self) {
        if self.decision.is_some() {
            return;
        }
        if let Some(legacy) = &self.jev {
            self.decision = Some(legacy.to_decision());
        }
    }

    /// **backlog-model-auto-toggle**：`/model auto` 当前是否可用（`auto` 进候选面的判据）。
    ///
    /// 齐备条件 = `decision` 段存在 **且** `decision.model` 与 `decision.low` trim 后都非空。
    /// 缺任一项 ⇒ `false`：此时 `auto` 不进选择器/补全/循环，`/model auto` 当场拒绝
    /// （**不半写**——半写会让用户以为路由开了，实际装配期 fail-open 回落主力）。
    ///
    /// 注意与 [`Config::validate`] 的口径差别：validate 只在 `enabled=true` 时要求 `low`，
    /// 本谓词**不管 `enabled`**——`enabled=false` 正是「配好了但关着」的常态（选 `auto`
    /// 要把它翻成 true）。`model` 之所以也要求非空：没有裁断模型就没有路由可开。
    #[must_use]
    pub fn decision_ready(&self) -> bool {
        let Some(dec) = self.decision.as_ref() else {
            return false;
        };
        let non_empty = |v: &Option<String>| v.as_deref().is_some_and(|s| !s.trim().is_empty());
        non_empty(&dec.model) && non_empty(&dec.low)
    }

    /// ADR-018：解析 `SOXBOT_NET_ENABLED` 取值。
    ///
    /// 接受（大小写不敏感）：`0`/`false`/`off` ⇒ `Some(false)`；`1`/`true`/`on` ⇒ `Some(true)`。
    ///
    /// # Errors
    /// 取值非法 ⇒ [`RuntimeError::Config`]（fail-loud，不得静默当未设）。
    pub fn parse_net_enabled_env(raw: &str) -> Result<Option<bool>, RuntimeError> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "0" | "false" | "off" => Ok(Some(false)),
            "1" | "true" | "on" => Ok(Some(true)),
            other => Err(RuntimeError::config(ConfigKind::NetEnabledEnvInvalid {
                raw: other.to_string(),
            })),
        }
    }

    /// 应用环境变量覆盖（托管入口；优先级 **env > config 文件**）。
    ///
    /// # Errors
    /// 环境变量取值非法 ⇒ [`RuntimeError::Config`]。
    pub fn apply_env_overrides(&mut self) -> Result<(), RuntimeError> {
        if let Ok(raw) = std::env::var("SOXBOT_NET_ENABLED")
            && let Some(v) = Self::parse_net_enabled_env(&raw)?
        {
            self.net.enabled = v;
        }
        Ok(())
    }

    /// 语义校验（在解析之后调用；**fail-closed**）。
    ///
    /// # Errors
    /// `schema_version != 1`、并发值 < 1 ⇒ [`RuntimeError::Config`]。
    pub fn validate(&self) -> Result<(), RuntimeError> {
        if self.schema_version != 1 {
            return Err(RuntimeError::config(ConfigKind::SchemaVersion {
                got: self.schema_version,
            }));
        }
        if self.default_provider.trim().is_empty() {
            return Err(RuntimeError::config(ConfigKind::DefaultProviderEmpty));
        }
        if self.default_model.trim().is_empty() {
            return Err(RuntimeError::config(ConfigKind::DefaultModelEmpty));
        }
        if self.concurrency.max_concurrent_runs == 0 {
            return Err(RuntimeError::config(ConfigKind::MaxConcurrentRunsZero));
        }
        if self.concurrency.per_session_max == 0 {
            return Err(RuntimeError::config(ConfigKind::PerSessionMaxZero));
        }
        if self.concurrency.per_session_max > self.concurrency.max_concurrent_runs {
            return Err(RuntimeError::config(ConfigKind::PerSessionExceedsGlobal {
                per_session: self.concurrency.per_session_max,
                global: self.concurrency.max_concurrent_runs,
            }));
        }
        // `plan-lane-c-option` S1：`approval.laneCConfirm` 已删除 ⇒ 无值域校验；
        // 残留键由 `from_json_with_warnings` 告警（不拒启）。
        // #174：tools.exposure 档位值域 fail-closed（同 lang 判例——写配置即拒）。
        for (name, lit) in &self.tools.exposure {
            if soxbot_core::exposure::Exposure::parse(lit).is_none() {
                return Err(RuntimeError::config(ConfigKind::ExposureValueUnknown {
                    key: name.clone(),
                    value: lit.clone(),
                    domain: "full | deferred | disabled".to_string(),
                }));
            }
        }
        // #175 AC-5：compact 段数值域 fail-closed（字段路径进错误文案；负值必须显式拒——
        // serde 对 u64/usize 的负输入只给行列号，不定位字段，故数值字段用 i64 承接后校验）。
        {
            const NON_NEG: &str = ">= 0";
            let check_i64 = |field: &str, got: i64| -> Result<(), RuntimeError> {
                if got < 0 {
                    return Err(RuntimeError::config(ConfigKind::CompactValueInvalid {
                        field: field.to_string(),
                        got: got.to_string(),
                        domain: NON_NEG.to_string(),
                    }));
                }
                Ok(())
            };
            let check_ratio = |field: &str, got: f64| -> Result<(), RuntimeError> {
                if !(0.0..=1.0).contains(&got) {
                    return Err(RuntimeError::config(ConfigKind::CompactValueInvalid {
                        field: field.to_string(),
                        got: got.to_string(),
                        domain: "0.0 ..= 1.0".to_string(),
                    }));
                }
                Ok(())
            };
            if let Some(t) = &self.compact.branch_summary.thinking {
                if soxbot_core::provider::thinking::ThinkingLevel::parse(t).is_err() {
                    return Err(RuntimeError::config(ConfigKind::CompactValueInvalid {
                        field: "compact.branchSummary.thinking".to_string(),
                        got: t.clone(),
                        domain: soxbot_core::provider::thinking::THINKING_LEVELS.join(" | "),
                    }));
                }
            }
            check_i64("compact.reserveTokens", self.compact.reserve_tokens)?;
            check_i64("compact.keepRecentTokens", self.compact.keep_recent_tokens)?;
            check_ratio("compact.threshold", self.compact.threshold)?;
            check_ratio("compact.keepRatio", self.compact.keep_ratio)?;
            for (i, ov) in self.compact.model_overrides.iter().enumerate() {
                let pfx = format!("compact.modelOverrides[{i}]");
                if let Some(v) = ov.reserve_tokens {
                    check_i64(&format!("{pfx}.reserveTokens"), v)?;
                }
                if let Some(v) = ov.keep_recent_tokens {
                    check_i64(&format!("{pfx}.keepRecentTokens"), v)?;
                }
                if let Some(v) = ov.threshold {
                    check_ratio(&format!("{pfx}.threshold"), v)?;
                }
                if let Some(v) = ov.keep_ratio {
                    check_ratio(&format!("{pfx}.keepRatio"), v)?;
                }
                // 覆盖条目必须至少命中一个维度（provider/model 至少一项有值），
                // 否则是无效果配置——fail-closed 防静默无效覆盖。
                if ov.provider.is_none() && ov.model.is_none() {
                    return Err(RuntimeError::config(ConfigKind::CompactValueInvalid {
                        field: pfx,
                        got: "(empty)".to_string(),
                        domain: "provider or model must be set".to_string(),
                    }));
                }
            }
        }
        // **S3（#bg-governance）**：`bgTasks.*` 值域 fail-closed——负数/0 无意义
        // （0 = 一启动就杀），显式拒并定位字段（同 compact 判例）。
        {
            let check_positive = |field: &str, got: Option<i64>| -> Result<(), RuntimeError> {
                if let Some(v) = got
                    && v <= 0
                {
                    return Err(RuntimeError::config(ConfigKind::CompactValueInvalid {
                        field: field.to_string(),
                        got: v.to_string(),
                        domain: "> 0 (omit to disable)".to_string(),
                    }));
                }
                Ok(())
            };
            check_positive("bgTasks.maxRssMb", self.bg_tasks.max_rss_mb)?;
            check_positive("bgTasks.maxCpuSeconds", self.bg_tasks.max_cpu_seconds)?;
            // **S3（longrun-stability）**：`run.idleTimeoutSecs` 值域 fail-closed ——
            // 负值无意义（同 compact 判例）；**`0` 合法**（= 关闭 idle 判据，与
            // `timeoutTotalSecs=0` / `retryMaxAttempts=0` 同款 escape hatch 语义）。
            if let Some(v) = self.run.idle_timeout_secs
                && v < 0
            {
                return Err(RuntimeError::config(ConfigKind::CompactValueInvalid {
                    field: "run.idleTimeoutSecs".to_string(),
                    got: v.to_string(),
                    domain: ">= 0 (0 disables the idle judgement)".to_string(),
                }));
            }
            // **S4**：`run.maxWallSecs` 同款值域（负值 fail-closed；0 = 关闭）。
            if let Some(v) = self.run.max_wall_secs
                && v < 0
            {
                return Err(RuntimeError::config(ConfigKind::CompactValueInvalid {
                    field: "run.maxWallSecs".to_string(),
                    got: v.to_string(),
                    domain: ">= 0 (0 disables the wall-clock budget)".to_string(),
                }));
            }
            // **#232 T7（AC-6）**：`run.eventCapacity` 值域（1..=MAX；容量 0 会让
            // 历史窗口恒空 ⇒ `EventsResume` 永远补不齐；超 MAX 会让 ring 与每客户端
            // channel 预分配撑爆 ⇒ OOM/panic，评审 M-1）。负值 / 0 / 超上限都 fail-closed。
            if let Some(v) = self.run.event_capacity
                && !(1..=crate::dispatch::MAX_EVENT_CAPACITY as i64).contains(&v)
            {
                return Err(RuntimeError::config(ConfigKind::CompactValueInvalid {
                    field: "run.eventCapacity".to_string(),
                    got: v.to_string(),
                    domain: format!(
                        "1..={} (event bus capacity / EventsResume history window)",
                        crate::dispatch::MAX_EVENT_CAPACITY
                    ),
                }));
            }
            // **#232 T7（AC-6）**：`run.eventBackpressure` 值域 fail-closed
            // （写错的策略名必须让用户看见，不静默回落缺省）。
            if let Some(v) = &self.run.event_backpressure
                && crate::dispatch::BackpressurePolicy::parse(v).is_none()
            {
                return Err(RuntimeError::config(ConfigKind::CompactValueInvalid {
                    field: "run.eventBackpressure".to_string(),
                    got: v.clone(),
                    domain: "drop-oldest | disconnect".to_string(),
                }));
            }
            // **S5**：`approval.answerTimeoutMs` 值域 fail-closed。
            //
            // `u32` 已经排除负值，这里补「0」：0ms 超时等于「问了立刻拒」——
            // 那不是「等待」而是「秒拒」，语义上应该用缺省（`None` = 不超时）。
            if self.approval.answer_timeout_ms == Some(0) {
                return Err(RuntimeError::config(ConfigKind::CompactValueInvalid {
                    field: "approval.answerTimeoutMs".to_string(),
                    got: "0".to_string(),
                    domain: ">= 1 (omit the key for no timeout)".to_string(),
                }));
            }
        }
        // #173：lang 值域 fail-closed（写配置即拒；不静默存脏值）。
        if let Some(raw) = &self.lang
            && soxbot_core::i18n::Lang::parse(raw).is_none()
        {
            return Err(RuntimeError::config(ConfigKind::LangInvalid {
                raw: raw.to_string(),
                supported: soxbot_core::i18n::Lang::ALL
                    .map(soxbot_core::i18n::Lang::tag)
                    .join(" ")
                    .to_string(),
            }));
        }
        // #198 T1：priceSource / currency 值域 fail-closed（同 lang 判例）。
        if let Some(raw) = &self.price_source
            && !matches!(raw.as_str(), "pricemon" | "models-dev")
        {
            return Err(RuntimeError::config(ConfigKind::PriceSourceInvalid {
                raw: raw.to_string(),
                supported: "pricemon models-dev".to_string(),
            }));
        }
        if let Some(raw) = &self.currency
            && !matches!(
                raw.as_str(),
                "CNY" | "USD" | "GBP" | "EUR" | "JPY" | "SGD" | "AUD" | "KRW"
            )
        {
            return Err(RuntimeError::config(ConfigKind::CurrencyInvalid {
                raw: raw.to_string(),
                supported: "CNY USD GBP EUR JPY SGD AUD KRW".to_string(),
            }));
        }
        // #101-T4（AC-3）：net 段 fail-closed 校验（字段路径进错误文案）。
        if self.net.enabled {
            if self.net.timeout_secs == 0 {
                return Err(RuntimeError::config(ConfigKind::NetTimeoutZero));
            }
            if self.net.max_retries > 2 {
                return Err(RuntimeError::config(ConfigKind::NetMaxRetries {
                    got: self.net.max_retries,
                }));
            }
            for d in &self.net.deny_domains {
                if d.is_empty() || d.contains(|c: char| c.is_whitespace() || c == '/' || c == '\\')
                {
                    return Err(RuntimeError::config(ConfigKind::NetDenyDomainInvalid {
                        entry: d.to_string(),
                    }));
                }
            }
            // #119：检索 provider fail-closed 校验（未知 provider / searxng 缺 baseUrl /
            // 明文凭据一律拒启）。
            let sp = &self.net.search.provider;
            if !soxbot_core::tools::net_tools::SEARCH_PROVIDERS.contains(&sp.as_str()) {
                return Err(RuntimeError::config(ConfigKind::NetSearchProviderUnknown {
                    provider: sp.to_string(),
                    available: soxbot_core::tools::net_tools::SEARCH_PROVIDERS
                        .join(" ")
                        .to_string(),
                }));
            }
            if sp == "searxng" && self.net.search.base_url.is_none() {
                return Err(RuntimeError::config(
                    ConfigKind::NetSearchSearxngNeedsBaseUrl,
                ));
            }
            if let Some(r) = &self.net.search.api_key_ref
                && !(r.starts_with('$') || r.starts_with("keychain://"))
            {
                return Err(RuntimeError::config(
                    ConfigKind::NetSearchApiKeyRefInvalid { raw: r.to_string() },
                ));
            }
        }
        // decision-model D2/S3：decision 段 fail-closed 校验（缺段 = 关闭 = 直接跳过）。
        // ★ 仅值域校验（threshold/timeout/low 指配）——模型存在性/role/凭据是**装配期**
        //   fail-open 面（S3：不中止会话），不得在 validate 里 fail-loud。
        if let Some(dec) = &self.decision
            && dec.enabled
        {
            if !(0.0..=1.0).contains(&dec.threshold) {
                return Err(RuntimeError::config(ConfigKind::DecisionThresholdInvalid {
                    got: dec.threshold.to_string(),
                }));
            }
            // 3tier D4：midThreshold 值域 + 与 threshold 的序（序错 ⇒ mid 档永不
            // 命中，比 fail-loud 更危险的静默失效，必须在配置期拦住）。
            if !(0.0..=1.0).contains(&dec.mid_threshold) {
                return Err(RuntimeError::config(ConfigKind::DecisionThresholdInvalid {
                    got: dec.mid_threshold.to_string(),
                }));
            }
            if dec.mid_threshold < dec.threshold {
                return Err(RuntimeError::config(
                    ConfigKind::DecisionMidThresholdBelowThreshold {
                        mid: dec.mid_threshold.to_string(),
                        threshold: dec.threshold.to_string(),
                    },
                ));
            }
            if dec.timeout_ms == 0 {
                return Err(RuntimeError::config(ConfigKind::DecisionTimeoutZero));
            }
            let low = dec.low.as_deref().unwrap_or("").trim();
            if low.is_empty() {
                return Err(RuntimeError::config(ConfigKind::DecisionLowEmpty));
            }
        }
        Ok(())
    }

    /// 已知键清单（F6 未知键告警的对照面；**不含即告警**，不拒启）。
    pub(crate) fn known_keys() -> serde_json::Map<String, serde_json::Value> {
        let props = |inner: &[(&str, &str)]| {
            inner
                .iter()
                .map(|(k, t)| ((*k).to_string(), serde_json::json!({ "type": t })))
                .collect::<serde_json::Map<String, serde_json::Value>>()
        };
        serde_json::json!({
            "schema_version": {"type":"integer"}, "defaultProvider": {"type":"string"},
            "defaultModel": {"type":"string"}, "defaultThinkingLevel": {"type":"string"},
            "sessionDir": {"type":"string"}, "useKeychain": {"type":"boolean"},
            "theme": {"type":"string"}, "advisorModel": {"type":"string"},
            "tuiMode": {"type":"string"},
            "fullscreenScrollbar": {"type":"string"},
            "fullscreenWheelScrollLines": {"type":["string","integer"]},
            "fullscreenCopyOnSelect": {"type":"boolean"},
            "classifierModel": {"type":"string"},
            "role": {"type":"string"},
            "lang": {"type":"string"},
            "priceSource": {"type":"string"},
            "currency": {"type":"string"},
            "timeoutTotalSecs": {"type":"integer"},
            "timeoutFirstByteSecs": {"type":"integer"},
            "retryMaxAttempts": {"type":"integer"},
            "approval": {"type":"object","properties": props(&[("mode","enum"),("answerTimeoutMs","integer")])},
            "concurrency": {"type":"object","properties": props(&[("max_concurrent_runs","integer"),("per_session_max","integer"),("queue_policy","enum")])},
            "logging": {"type":"object","properties": props(&[("level","enum"),("dir","string")])},
            "net": {"type":"object","properties": props(&[("enabled","boolean"),("requireApproval","boolean"),("denyDomains","array"),("timeoutSecs","integer"),("maxBodyBytes","integer"),("maxRetries","integer"),("search","object")])},
            "images": {"type":"object","properties": props(&[("autoResize","boolean")])},
            "tools": {"type":"object","properties": props(&[("exposure","object"),("promptCharsLimit","integer")])},
            "delegate": {"type":"object","properties": props(&[("maxSubagents","integer"),("maxConcurrent","integer"),("timeoutSecs","integer"),("maxTokens","integer"),("councilMembers","integer"),("chainMaxSteps","integer"),("enabled","boolean"),("intercom","object")])},
            "compact": {"type":"object","properties": props(&[("threshold","number"),("keepRatio","number"),("maxSummaryTokens","integer"),("minKeepMessages","integer"),("reserveTokens","integer"),("keepRecentTokens","integer"),("modelOverrides","array"),("branchSummary","object")])},
            "jev": {"type":"object","properties": props(&[("provider","string"),("apiKeyRef","string"),("baseUrl","string"),("intentRouting","object")])},
            "decision": {"type":"object","properties": props(&[("model","string"),("high","string"),("mid","string"),("low","string"),("enabled","boolean"),("threshold","number"),("midThreshold","number"),("timeoutMs","integer"),("showInTui","boolean"),("approvalAssist","object")])},
            "bgTasks": {"type":"object","properties": props(&[("maxRssMb","integer"),("maxCpuSeconds","integer")])},
            "run": {"type":"object","properties": props(&[("idleTimeoutSecs","integer"),("maxWallSecs","integer"),("eventCapacity","integer"),("eventBackpressure","enum")])}
        })
        .as_object()
        .cloned()
        .unwrap_or_default()
    }

    /// #101-T4（AC-3/F6）：解析 + 校验 + **未知键告警**（容忍不拒启，前向兼容）。
    ///
    /// # Errors
    /// 同 [`Self::from_json_validated`]。
    pub fn from_json_with_warnings(
        json: &str,
    ) -> Result<(Self, Vec<crate::error::RuntimeWarning>), RuntimeError> {
        let value: serde_json::Value = serde_json::from_str(json).map_err(|e| {
            RuntimeError::config(ConfigKind::JsonParse {
                source: e.to_string(),
            })
        })?;
        let mut warnings = Vec::new();
        // `plan-lane-c-option` S1（4C）：已删除的 `approval.laneCConfirm` 残留 ⇒ 告警一行，
        // 不报错、不拒启（serde 对未登记键本就忽略；这里只说清「它已失效」）。
        if let Some(approval) = value.get("approval").and_then(|v| v.as_object())
            && approval.contains_key(ApprovalConfig::REMOVED_LANE_C_CONFIRM_KEY)
        {
            warnings.push(crate::error::RuntimeWarning::ConfigRemovedKey {
                key: format!("approval.{}", ApprovalConfig::REMOVED_LANE_C_CONFIRM_KEY),
            });
        }
        let known = Self::known_keys();
        if let Some(obj) = value.as_object() {
            for k in obj.keys() {
                if !known.contains_key(k) {
                    warnings
                        .push(crate::error::RuntimeWarning::ConfigUnknownKey { key: k.clone() });
                }
            }
        }
        let c = Self::from_json_validated(json)?;
        Ok((c, warnings))
    }

    /// schema 美化文本（cli `--print-config-schema` 消费；cli 不引 serde_json——零新依赖纪律）。
    #[must_use]
    pub fn json_schema_pretty() -> String {
        serde_json::to_string_pretty(&Self::json_schema())
            .expect("schema 序列化不可失败（Value 静态构造）")
    }

    /// 全量配置 schema 导出（AC-3「schema 化」；`--print-config-schema` 消费）。
    ///
    /// T5-E：description 走文案表（`SchemaDoc*` 键，固定 zh——LLM 消费 schema 语义，
    /// 语种稳定利于解析一致；§26.4 判例）。键名本体（`"defaultProvider"` 等）**不在**本片范围。
    #[must_use]
    pub fn json_schema() -> serde_json::Value {
        use soxbot_core::i18n::Key;
        let sdoc = |k: Key| crate::error::doc_fixed_zh(k, &[]);
        serde_json::json!({
            "$comment": sdoc(Key::SchemaDocComment),
            "type": "object",
            "required": ["schema_version", "defaultProvider", "defaultModel", "defaultThinkingLevel", "sessionDir", "approval", "concurrency", "logging"],
            "properties": {
                "schema_version": {"type": "integer", "const": 1, "description": sdoc(Key::SchemaDocSchemaVersion)},
                "defaultProvider": {"type": "string", "description": sdoc(Key::SchemaDocDefaultProvider)},
                "defaultModel": {"type": "string", "description": sdoc(Key::SchemaDocDefaultModel)},
                "defaultThinkingLevel": {"type": "string", "description": sdoc(Key::SchemaDocDefaultThinking)},
                "sessionDir": {"type": "string", "description": sdoc(Key::SchemaDocSessionDir)},
                "useKeychain": {"type": "boolean", "default": false, "description": sdoc(Key::SchemaDocUseKeychain)},
                "theme": {"type": "string", "description": sdoc(Key::SchemaDocTheme)},
                "tuiMode": {"enum": ["regular", "fullscreen"], "default": "fullscreen", "description": sdoc(Key::SchemaDocTuiMode)},
                "fullscreenScrollbar": {"enum": ["auto", "always", "hidden"], "default": "auto", "description": sdoc(Key::SchemaDocFullscreenScrollbar)},
                "fullscreenWheelScrollLines": {"type": ["string", "integer"], "default": "auto", "description": sdoc(Key::SchemaDocFullscreenWheelScrollLines)},
                "fullscreenCopyOnSelect": {"type": "boolean", "default": true, "description": sdoc(Key::SchemaDocFullscreenCopyOnSelect)},
                "advisorModel": {"type": "string", "description": sdoc(Key::SchemaDocAdvisorModel)},
                "role": {"type": "string", "description": sdoc(Key::SchemaDocRole)},
                "classifierModel": {"type": "string", "description": sdoc(Key::SchemaDocClassifierModel)},
                "lang": {"enum": ["zh", "en", "ja"], "description": sdoc(Key::SchemaDocLang)},
                "priceSource": {"enum": ["pricemon", "models-dev"], "default": "pricemon", "description": sdoc(Key::SchemaDocPriceSource)},
                "currency": {"enum": ["CNY", "USD", "GBP", "EUR", "JPY", "SGD", "AUD", "KRW"], "description": sdoc(Key::SchemaDocCurrency)},
                "jev": {"type": "object", "description": sdoc(Key::SchemaDocJev), "properties": {
                    "provider": {"type": "string"},
                    "apiKeyRef": {"type": "string", "description": sdoc(Key::SchemaDocApiKeyRef)},
                    "baseUrl": {"type": "string"},
                    "intentRouting": {"type": "object", "properties": {
                        "enabled": {"type": "boolean", "default": false},
                        "cheapModel": {"type": "string"},
                        "threshold": {"type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.7},
                        "timeoutMs": {"type": "integer", "minimum": 1, "default": 800},
                        "showInTui": {"type": "boolean", "default": true}}}}},
                "decision": {"type": "object", "description": sdoc(Key::SchemaDocDecision), "properties": {
                    "model": {"type": "string", "description": sdoc(Key::SchemaDocDecisionModel)},
                    "high": {"type": "string", "description": sdoc(Key::SchemaDocDecisionHigh)},
                    "mid": {"type": "string", "description": sdoc(Key::SchemaDocDecisionMid)},
                    "midThreshold": {"type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.85, "description": sdoc(Key::SchemaDocDecisionMidThreshold)},
                    "low": {"type": "string", "description": sdoc(Key::SchemaDocDecisionLow)},
                    "enabled": {"type": "boolean", "default": false},
                    "threshold": {"type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.7},
                    "timeoutMs": {"type": "integer", "minimum": 1, "default": 800},
                    "showInTui": {"type": "boolean", "default": true},
                    "approvalAssist": {"type": "object", "additionalProperties": false, "properties": {
                        "enabled": {"type": "boolean", "default": false, "description": sdoc(Key::SchemaDocDecisionApprovalAssistEnabled)},
                        "threshold": {"type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.7, "description": sdoc(Key::SchemaDocDecisionApprovalAssistThreshold)},
                        "timeoutMs": {"type": "integer", "minimum": 1, "default": 800}}}}},
                "approval": {"type": "object", "required": ["mode"], "properties": {
                    "mode": {"enum": ["auto", "ask", "deny-bash", "auto-mode", "strict"], "description": sdoc(Key::SchemaDocApprovalMode)},
                    // **S5**：`answerTimeoutMs` 此前**字段存在、schema/known_keys 未登记**
                    // ⇒ 业主配置它会收到「未知键」告警（而它其实是有效键）。补登记，
                    // 并把语义写清：缺省 = 不超时（单一键同源，TUI/daemon 一致）。
                    "answerTimeoutMs": {"type": "integer", "minimum": 1, "description": sdoc(Key::SchemaDocApprovalAnswerTimeoutMs)}}},
                "concurrency": {"type": "object", "required": ["max_concurrent_runs", "per_session_max", "queue_policy"], "properties": {
                    "max_concurrent_runs": {"type": "integer", "minimum": 1, "description": sdoc(Key::SchemaDocMaxConcurrent)},
                    "per_session_max": {"type": "integer", "minimum": 1, "description": sdoc(Key::SchemaDocPerSession)},
                    "queue_policy": {"enum": ["fifo"], "description": sdoc(Key::SchemaDocQueuePolicy)}}},
                "logging": {"type": "object", "required": ["level", "dir"], "properties": {"level": {"enum": ["trace","debug","info","warn","error"]}, "dir": {"type": "string"}}},
                "images": {"type": "object", "default": {"autoResize": true}, "description": sdoc(Key::SchemaDocImages), "properties": {
                    "autoResize": {"type": "boolean", "default": true, "description": sdoc(Key::SchemaDocAutoResize)}}},
                "net": {"type": "object", "default": {"enabled": true, "requireApproval": false}, "description": sdoc(Key::SchemaDocNet), "properties": {
                    "enabled": {"type": "boolean", "default": true, "description": sdoc(Key::SchemaDocNetEnabled)},
                    "requireApproval": {"type": "boolean", "default": false, "description": sdoc(Key::SchemaDocRequireApproval)},
                    "denyDomains": {"type": "array", "items": {"type": "string"}, "default": [], "description": sdoc(Key::SchemaDocDenyDomains)},
                    "timeoutSecs": {"type": "integer", "minimum": 1, "default": 30},
                    "maxBodyBytes": {"type": "integer", "default": 2000000},
                    "maxRetries": {"type": "integer", "maximum": 2, "default": 2, "description": sdoc(Key::SchemaDocMaxRetries)},
                    "search": {"type": "object", "description": sdoc(Key::SchemaDocSearchProvider), "properties": {
                        "provider": {"enum": ["ddg", "searxng"], "default": "ddg", "description": sdoc(Key::SchemaDocSearchSource)},
                        "baseUrl": {"type": "string", "description": sdoc(Key::SchemaDocSearchBaseUrl)},
                        "apiKeyRef": {"type": "string", "description": sdoc(Key::SchemaDocApiKeyRef)},
                        "topN": {"type": "integer", "default": 5, "description": sdoc(Key::SchemaDocTopN)}}}}},
                // **顶层键集一致性守卫**（`known_keys_and_json_schema_top_level_sets_agree`）：
                // 下面 7 个键长期只在 `known_keys()` 里、不在 schema —— `config set/get`
                // 认它们，`--print-config-schema` 却不列（用户照 schema 写配置写不出这些键）。
                "timeoutTotalSecs": {"type": "integer"},
                "timeoutFirstByteSecs": {"type": "integer"},
                "retryMaxAttempts": {"type": "integer"},
                "tools": {"type": "object", "properties": {
                    "exposure": {"type": "object"},
                    "promptCharsLimit": {"type": "integer"}}},
                "delegate": {"type": "object", "properties": {
                    "maxSubagents": {"type": "integer"},
                    "maxConcurrent": {"type": "integer"},
                    "timeoutSecs": {"type": "integer"},
                    "maxTokens": {"type": "integer"},
                    "councilMembers": {"type": "integer"},
                    "chainMaxSteps": {"type": "integer"},
                    "enabled": {"type": "boolean"},
                    "intercom": {"type": "object"}}},
                "compact": {"type": "object", "properties": {
                    "threshold": {"type": "number"},
                    "keepRatio": {"type": "number"},
                    "maxSummaryTokens": {"type": "integer"},
                    "minKeepMessages": {"type": "integer"},
                    "reserveTokens": {"type": "integer"},
                    "keepRecentTokens": {"type": "integer"},
                    "modelOverrides": {"type": "array"},
                    "branchSummary": {"type": "object"}}},
                "bgTasks": {"type": "object", "properties": {
                    "maxRssMb": {"type": "integer"},
                    "maxCpuSeconds": {"type": "integer"}}},
                "run": {"type": "object", "properties": {
                    "idleTimeoutSecs": {"type": "integer", "minimum": 0, "default": 300, "description": sdoc(Key::SchemaDocRunIdleTimeoutSecs)},
                    "maxWallSecs": {"type": "integer", "minimum": 0, "default": 0, "description": sdoc(Key::SchemaDocRunMaxWallSecs)},
                    "eventCapacity": {"type": "integer", "minimum": 1, "default": 256, "description": sdoc(Key::SchemaDocRunEventCapacity)},
                    "eventBackpressure": {"type": "string", "enum": ["drop-oldest", "disconnect"], "default": "drop-oldest", "description": sdoc(Key::SchemaDocRunEventBackpressure)}}}
            }
        })
    }

    /// 解析 + 校验（推荐入口）。
    ///
    /// # Errors
    /// 见 [`Config::from_json`] 与 [`Config::validate`]。
    pub fn from_json_validated(json: &str) -> Result<Self, RuntimeError> {
        let c = Self::from_json(json)?;
        c.validate()?;
        Ok(c)
    }

    /// `concurrency` 三键的便捷访问。
    #[must_use]
    pub const fn concurrency(&self) -> &ConcurrencyConfig {
        &self.concurrency
    }

    /// 会话目录的原始配置值（`~` 展开由 [`crate::paths::RuntimePaths::expand`] 负责）。
    #[must_use]
    pub fn session_dir_raw(&self) -> &str {
        &self.session_dir
    }

    /// 日志目录的绝对化路径（`~` 展开交由调用方传入 home）。
    ///
    /// 无 home 且配置带 `~` ⇒ 落到 `root/~/…`（**可判定**，不静默猜，见 `paths` 的纪律）。
    #[must_use]
    pub fn log_dir_path(&self, home: Option<&std::ffi::OsStr>, root: &Path) -> PathBuf {
        match crate::paths::strip_tilde_prefix(&self.logging.dir) {
            Some(rest) => match home.filter(|h| !h.is_empty()) {
                Some(h) => PathBuf::from(h).join(rest),
                None => root.join(self.logging.dir.as_str()),
            },
            None => {
                let p = PathBuf::from(&self.logging.dir);
                if p.is_absolute() { p } else { root.join(p) }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::RuntimeWarning;
    use soxbot_protocol::v1::ErrorCode;

    /// Epic §4.10 的样例配置（逐键照抄，作为黄金输入）。
    const GOLDEN: &str = r#"{
  "schema_version": 1,
  "defaultProvider": "jingyuan",
  "defaultModel": "glm-5.3",
  "defaultThinkingLevel": "medium",
  "sessionDir": "~/.soxbot/sessions",
  "approval": { "mode": "auto" },
  "concurrency": { "max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo" },
  "logging": { "level": "info", "dir": "~/.soxbot/logs" }
}"#;

    #[test]
    fn golden_config_parses_and_validates() {
        let c = Config::from_json_validated(GOLDEN).expect("黄金配置必须可用");
        assert_eq!(c.schema_version, 1);
        assert_eq!(c.default_provider, "jingyuan");
        assert_eq!(c.default_model, "glm-5.3");
        assert_eq!(c.default_thinking_level, "medium");
        assert_eq!(c.session_dir, "~/.soxbot/sessions");
        assert_eq!(c.approval.mode, ApprovalMode::Auto);
        // `plan-lane-c-option` S1 / TC-LCC-2-3：配置键 `laneCConfirm` 已删除 ⇒ 黄金配置无此面。
        assert!(
            !Config::json_schema().to_string().contains("laneCConfirm"),
            "schema 不得再登记已删除的 laneCConfirm"
        );
        assert_eq!(c.concurrency.max_concurrent_runs, 1);
        assert_eq!(c.concurrency.per_session_max, 1);
        assert_eq!(c.concurrency.queue_policy, QueuePolicy::Fifo);
        assert_eq!(c.logging.level, LogLevel::Info);
        assert_eq!(c.logging.dir, "~/.soxbot/logs");
        assert_eq!(c.concurrency().global_permits(), 1);
        assert_eq!(c.session_dir_raw(), "~/.soxbot/sessions");
        // ADR-033 D5：用户未写 `delegate` 段 ⇒ 缺省保守护栏（8/4/600s/0）。
        assert_eq!(c.delegate.max_subagents, 8, "缺省 maxSubagents = 8");
        assert_eq!(
            c.delegate.max_concurrent, 4,
            "缺省 maxConcurrent = 4（T2：并行真生效，旧缺省 1 使 fanout 实际串行）"
        );
        assert_eq!(
            c.delegate.timeout_secs, 3600,
            "缺省 timeoutSecs = 3600（业主 2026-11：600s 对长任务是假护栏，卡住由 idleTimeoutSecs 判）"
        );
        assert_eq!(
            c.delegate.idle_timeout_secs, 300,
            "缺省 idleTimeoutSecs = 300（业主 2026-11：idle 300s 判卡住）"
        );
        assert_eq!(c.delegate.max_tokens, 0, "缺省 maxTokens = 0（关闭）");
        assert!(
            c.delegate.intercom.auto_run,
            "缺省 intercom.autoRun = true（Q1）"
        );
        assert_eq!(
            c.delegate.council_members, 3,
            "缺省 councilMembers = 3（OQ-10）"
        );
        assert_eq!(
            c.delegate.chain_max_steps, 16,
            "缺省 chainMaxSteps = 16（OQ-11/14）"
        );
        assert!(
            !c.delegate.enabled,
            "缺省 enabled = false（零配置零变化，AC-6）"
        );
    }

    /// ADR-033 M4（OQ-10）：`councilMembers` 显式配置生效；`0` = council 关闭。
    #[test]
    fn council_members_config_overrides() {
        let json = r#"{
  "schema_version": 1,
  "defaultProvider": "jingyuan",
  "defaultModel": "glm-5.3",
  "defaultThinkingLevel": "medium",
  "sessionDir": "~/.soxbot/sessions",
  "approval": { "mode": "auto" },
  "concurrency": { "max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo" },
  "logging": { "level": "info", "dir": "~/.soxbot/logs" },
  "delegate": { "councilMembers": 0 }
}"#;
        let c = Config::from_json_validated(json).expect("councilMembers=0 合法（关闭）");
        assert_eq!(c.delegate.council_members, 0, "0 = council 关闭");
    }

    /// ADR-033 D5：`delegate` 段显式配置逐键生效；`0` = 关闭该护栏（escape hatch）。
    #[test]
    fn delegate_config_overrides_and_zero_disables() {
        let json = r#"{
  "schema_version": 1,
  "defaultProvider": "jingyuan",
  "defaultModel": "glm-5.3",
  "defaultThinkingLevel": "medium",
  "sessionDir": "~/.soxbot/sessions",
  "approval": { "mode": "auto" },
  "concurrency": { "max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo" },
  "logging": { "level": "info", "dir": "~/.soxbot/logs" },
  "delegate": { "maxSubagents": 3, "maxConcurrent": 2, "timeoutSecs": 0, "maxTokens": 50000, "enabled": true }
}"#;
        let c = Config::from_json_validated(json).expect("显式 delegate 段必须可用");
        assert_eq!(c.delegate.max_subagents, 3);
        assert_eq!(c.delegate.max_concurrent, 2);
        assert_eq!(c.delegate.timeout_secs, 0, "0 = 关闭墙钟护栏");
        assert_eq!(c.delegate.max_tokens, 50_000);
        assert!(c.delegate.enabled, "enabled=true 显式生效（全局派生开关）");
        // schema 登记面（config set / 未知键告警的对照面）。
        assert!(
            Config::known_keys().contains_key("delegate"),
            "delegate 必须在 known_keys"
        );
    }

    /// 守卫：`known_keys()` 必须覆盖 `Config` 的**全部顶层字段**（否则用户写
    /// 合法键会被误报 `ConfigUnknownKey`）。
    ///
    /// 实测缺过 5 个：`tuiMode` / `fullscreenScrollbar` / `fullscreenWheelScrollLines` /
    /// `fullscreenCopyOnSelect` / `classifierModel`——它们在 `Config` 结构里真存在，
    /// 却不在 `known_keys`（`tuiMode`/`fullscreenScrollbar`/`classifierModel` 只在
    /// `json_schema` 里）⇒ 写这几个键会得到「未知键」告警。
    #[test]
    fn known_keys_covers_all_config_fields() {
        let json = r#"{
            "schema_version": 1, "defaultProvider": "p", "defaultModel": "m",
            "defaultThinkingLevel": "off", "sessionDir": "/tmp/s",
            "approval": {"mode": "ask"},
            "concurrency": {"max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo"},
            "logging": {"level": "info", "dir": "/tmp/l"},
            "tuiMode": "fullscreen", "fullscreenScrollbar": "auto",
            "fullscreenWheelScrollLines": "auto", "fullscreenCopyOnSelect": true,
            "classifierModel": "p/m", "role": "r", "theme": "dark",
            "advisorModel": "p/m", "lang": "zh", "priceSource": "pricemon",
            "currency": "USD", "timeoutTotalSecs": 300, "timeoutFirstByteSecs": 120,
            "retryMaxAttempts": 10, "useKeychain": false, "images": {"autoResize": true},
            "tools": {"exposure": {}, "promptCharsLimit": 20000},
            "delegate": {"enabled": false}, "compact": {"threshold": 0.8},
            "decision": {"enabled": false}, "bgTasks": {}, "jev": {},
            "run": {"eventCapacity": 256, "eventBackpressure": "drop-oldest"},
            "net": {"enabled": true}
        }"#;
        let (_c, ws) = Config::from_json_with_warnings(json).expect("应可解析");
        let unknown: Vec<&str> = ws
            .iter()
            .filter_map(|w| match w {
                crate::error::RuntimeWarning::ConfigUnknownKey { key } => Some(key.as_str()),
                _ => None,
            })
            .collect();
        assert!(unknown.is_empty(), "known_keys 漏登记（会被报未知键）：{unknown:?}");
    }

    /// 守卫：`known_keys()` 与 `json_schema()` 的**顶层键集**必须一致
    /// （前者驱动 `config set/get` 的点路径校验，后者驱动 `--print-config-schema`）。
    ///
    /// 实测缺过 1 个嵌套键 `compact.branchSummary`（`CompactConfig` 真字段，
    /// 两处清单都没登记）——故另加 `known_keys_nested_props_are_consistent`。
    #[test]
    fn known_keys_and_json_schema_top_level_sets_agree() {
        let kk: std::collections::BTreeSet<String> = Config::known_keys().keys().cloned().collect();
        let schema = Config::json_schema();
        let props = schema["properties"].as_object().expect("properties 对象");
        let js: std::collections::BTreeSet<String> = props.keys().cloned().collect();
        let only_kk: Vec<&String> = kk.difference(&js).collect();
        let only_js: Vec<&String> = js.difference(&kk).collect();
        assert!(
            only_kk.is_empty() && only_js.is_empty(),
            "known_keys 与 json_schema 顶层键集不一致：仅 known_keys={only_kk:?} 仅 schema={only_js:?}"
        );
    }

    /// 守卫：两处清单的**嵌套 `properties`** 也要一致（只查顶层会漏掉
    /// `compact.branchSummary` 这类只在一侧登记的嵌套键）。
    ///
    /// 只比 `known_keys` 里标了 `type: object` 且有 `properties` 的键
    /// （`exposure`/`intercom`/`modelOverrides` 这类自由形对象两侧都无 `properties`，跳过）。
    #[test]
    fn known_keys_nested_props_are_consistent() {
        let kk = Config::known_keys();
        let schema = Config::json_schema();
        let mut drift: Vec<String> = Vec::new();
        for (top, kk_val) in &kk {
            let Some(kk_props) = kk_val.get("properties").and_then(|v| v.as_object()) else {
                continue;
            };
            let Some(js_props) = schema["properties"][top]
                .get("properties")
                .and_then(|v| v.as_object())
            else {
                drift.push(format!("{top}: known_keys 有 properties 而 schema 无"));
                continue;
            };
            let kk_set: std::collections::BTreeSet<&String> = kk_props.keys().collect();
            let js_set: std::collections::BTreeSet<&String> = js_props.keys().collect();
            let only_kk: Vec<&&String> = kk_set.difference(&js_set).collect();
            let only_js: Vec<&&String> = js_set.difference(&kk_set).collect();
            if !only_kk.is_empty() || !only_js.is_empty() {
                drift.push(format!(
                    "{top}: 仅 known_keys={only_kk:?} 仅 schema={only_js:?}"
                ));
            }
        }
        assert!(drift.is_empty(), "嵌套 properties 两侧不一致：{drift:#?}");
    }

    /// 守卫：同一键在两份清单里的**类型**不能漂移（ADR-171 §4 的第三条边界）。
    ///
    /// 归一规则（JSON Schema 的合法简写）：
    /// - schema 侧只写 `enum` 不写 `type` ⇒ 视作 `string`（枚举值都是字符串，实测 5 键如此）；
    /// - schema 侧 `type` 可以是字符串或**数组**（如 `["string","integer"]`）⇒ 折成集合；
    /// - `known_keys` 侧的 `type` 也可能是数组 ⇒ 同样折成集合。
    ///
    /// 只比**顶层**（嵌套段同型检查见 `known_keys_nested_props_are_consistent` 的键集部分）。
    #[test]
    fn known_keys_and_json_schema_types_agree() {
        fn type_set(v: &serde_json::Value) -> std::collections::BTreeSet<String> {
            match v.get("type") {
                Some(serde_json::Value::String(s)) => [s.clone()].into_iter().collect(),
                Some(serde_json::Value::Array(a)) => a
                    .iter()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .collect(),
                _ => {
                    // 只写 enum 的简写 ⇒ 值都是字符串 ⇒ 视作 string。
                    if v.get("enum").is_some() {
                        ["string".to_string()].into_iter().collect()
                    } else {
                        std::collections::BTreeSet::new()
                    }
                }
            }
        }

        let kk = Config::known_keys();
        let schema = Config::json_schema();
        let mut drift: Vec<String> = Vec::new();
        for (top, kk_val) in &kk {
            let a = type_set(kk_val);
            let b = type_set(&schema["properties"][top]);
            if a != b {
                drift.push(format!("{top}: known_keys={a:?} schema={b:?}"));
            }
        }
        assert!(drift.is_empty(), "两份清单的类型漂移：{drift:#?}");
    }

    /// 守卫：`json_schema()["required"]` 必须**恰好**等于 `Config` 结构里**没有**
    /// `#[serde(default)]` 的顶层字段（camelCase 归一后）。
    ///
    /// 为什么值得守：`required` 是给用户/工具看的「这些键不写就解析失败」承诺；
    /// 字段加了 `#[serde(default)]` 而 `required` 没删（或反之）⇒ schema 说谎，
    /// 照 schema 写配置的人会以为某键必填。
    ///
    /// 取景 = `include_str!` 读本文件，切出 `pub struct Config { … }` 体（体内无嵌套
    /// 大括号，实测只有首尾各一个），按行抽「`pub <name>: …` 且其上最近一条属性里
    /// 没有 `#[serde(default)]`」的字段名。
    #[test]
    fn json_schema_required_matches_fields_without_serde_default() {
        let src = include_str!("config.rs");
        let start = src.find("pub struct Config {").expect("Config 结构体");
        let body_start = src[start..].find('{').expect("左括号") + start;
        let body_end = src[body_start..].find("\n}").expect("右括号") + body_start;
        let body = &src[body_start + 1..body_end];

        // 逐行扫：遇到 `pub <ident>:` 就定字段名；向上回看属性块里有没有 serde(default)。
        let mut required_by_struct: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        let mut saw_default = false;
        for line in body.lines() {
            let t = line.trim();
            if t.starts_with("#[") {
                if t.contains("serde(default") {
                    saw_default = true;
                }
                continue;
            }
            if t.starts_with("///") || t.starts_with("//") {
                continue;
            }
            if let Some(rest) = t.strip_prefix("pub ") {
                if let Some((ident, _)) = rest.split_once(':') {
                    let ident = ident.trim();
                    if !saw_default {
                        // snake_case → camelCase（`schema_version` 例外：显式 rename）。
                        let camel = if ident == "schema_version" {
                            ident.to_string()
                        } else {
                            let mut out = String::new();
                            let mut up = false;
                            for ch in ident.chars() {
                                if ch == '_' {
                                    up = true;
                                } else if up {
                                    out.extend(ch.to_uppercase());
                                    up = false;
                                } else {
                                    out.push(ch);
                                }
                            }
                            out
                        };
                        required_by_struct.insert(camel);
                    }
                    saw_default = false;
                }
            }
        }

        let schema = Config::json_schema();
        let required: std::collections::BTreeSet<String> = schema["required"]
            .as_array()
            .expect("required 数组")
            .iter()
            .map(|v| v.as_str().expect("字符串").to_string())
            .collect();

        assert!(
            required == required_by_struct,
            "required 与无 serde(default) 的字段不一致：仅 required={:?} 仅结构={:?}",
            required.difference(&required_by_struct).collect::<Vec<_>>(),
            required_by_struct.difference(&required).collect::<Vec<_>>(),
        );
    }

    /// 反向对照：**真正的**未知键仍被报出（防上条恒真）。
    #[test]
    fn truly_unknown_key_is_still_reported() {
        let json = r#"{
            "schema_version": 1, "defaultProvider": "p", "defaultModel": "m",
            "defaultThinkingLevel": "off", "sessionDir": "/tmp/s",
            "approval": {"mode": "ask"},
            "concurrency": {"max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo"},
            "logging": {"level": "info", "dir": "/tmp/l"},
            "noSuchKeyXyz": 1
        }"#;
        let (_c, ws) = Config::from_json_with_warnings(json).expect("应可解析");
        assert!(
            ws.iter().any(|w| matches!(w, crate::error::RuntimeWarning::ConfigUnknownKey { key } if key == "noSuchKeyXyz")),
            "真未知键必须被报出，否则守卫恒真：{ws:?}"
        );
    }

    /// 前向兼容：未知键**保留不报错**（不得加 deny_unknown_fields）。
    #[test]
    fn unknown_keys_are_tolerated() {
        let json = r#"{
  "schema_version": 1,
  "defaultProvider": "jingyuan",
  "defaultModel": "glm-5.3",
  "defaultThinkingLevel": "medium",
  "sessionDir": "~/.soxbot/sessions",
  "approval": { "mode": "auto", "futureKey": 1 },
  "concurrency": { "max_concurrent_runs": 2, "per_session_max": 1, "queue_policy": "fifo", "per_run_max_agents": 3 },
  "logging": { "level": "info", "dir": "~/.soxbot/logs", "rotate": true },
  "unknownTopLevel": { "x": 1 }
}"#;
        let c = Config::from_json_validated(json).expect("未知键必须被容忍");
        assert_eq!(c.concurrency.max_concurrent_runs, 2);
    }

    /// AC-11 · TC-AC11-3：`concurrency.*` 非法值必须报错（fail-closed）。
    #[test]
    fn invalid_queue_policy_is_rejected() {
        let json = GOLDEN.replace("\"fifo\"", "\"lifo\"");
        let err = Config::from_json_validated(&json).expect_err("非法 queue_policy 必须报错");
        assert!(matches!(err, RuntimeError::Config { .. }));
        assert_eq!(err.protocol_code(), ErrorCode::DecodeError);
    }

    /// #174：Config::validate 对 exposure 值域 fail-closed（写配置即拒——同 lang 判例）。
    #[test]
    fn config_validate_rejects_bad_exposure() {
        let json = GOLDEN.replace(
            "\"logging\":",
            "\"tools\": {\"exposure\": {\"fetch\": \"sometimes\"}}, \"logging\":",
        );
        let c = Config::from_json(&json).expect("解析应成功（校验在 validate）");
        let e = c.validate().expect_err("fail-closed");
        assert!(e.to_string().contains("tools.exposure.fetch"), "{}", e);
        assert!(e.to_string().contains("sometimes"), "{}", e);
    }

    /// **#175 T1**：compact 段全量解析（camelCase 新键 + modelOverrides）。
    #[test]
    fn compact_section_parses_full_shape() {
        let json = GOLDEN.replace(
            "\"logging\":",
            "\"compact\": {\"threshold\": 0.9, \"keepRatio\": 0.3, \"reserveTokens\": 2000, \
             \"keepRecentTokens\": 500, \"minKeepMessages\": 2, \
             \"modelOverrides\": [{\"provider\": \"jingyuan\", \"model\": \"glm-5.3\", \
             \"threshold\": 0.95}]}, \"logging\":",
        );
        let c = Config::from_json_validated(&json).expect("合法 compact 段必须通过");
        assert!((c.compact.threshold - 0.9).abs() < f64::EPSILON);
        assert_eq!(c.compact.reserve_tokens, 2000);
        assert_eq!(c.compact.keep_recent_tokens, 500);
        assert_eq!(c.compact.min_keep_messages, 2);
        assert_eq!(c.compact.model_overrides.len(), 1);
        assert_eq!(
            c.compact.model_overrides[0].provider.as_deref(),
            Some("jingyuan")
        );
    }

    /// **#175 AC-3**：零配置缺省 = 与 #175 之前行为一致（reserve/keepRecent=0、无 override）。
    #[test]
    fn compact_section_defaults_unchanged() {
        let c = Config::from_json_validated(GOLDEN).expect("黄金配置必须可用");
        let cc = &c.compact;
        assert!((cc.threshold - 0.8).abs() < f64::EPSILON);
        assert!((cc.keep_ratio - 0.25).abs() < f64::EPSILON);
        assert_eq!(cc.max_summary_tokens, 4096);
        assert_eq!(cc.min_keep_messages, 0);
        assert_eq!(cc.reserve_tokens, 0);
        assert_eq!(cc.keep_recent_tokens, 0);
        assert!(cc.model_overrides.is_empty());
        let p = cc.params_for("jingyuan", "glm-5.3");
        assert_eq!(p.reserve_tokens, 0);
        assert_eq!(p.keep_recent_tokens, 0);
    }

    /// **#175 AC-5**：compact 数值域 fail-closed 矩阵（负值/超域 ratio/空 override 条目），
    /// 错误文案必须定位到字段路径。
    #[test]
    fn compact_validate_fail_closed_matrix() {
        // ① 负 reserveTokens（serde 用 i64 承接 ⇒ 必须报字段而不是行列号）。
        let json = GOLDEN.replace(
            "\"logging\":",
            "\"compact\": {\"reserveTokens\": -1}, \"logging\":",
        );
        let c = Config::from_json(&json).expect("解析应成功（校验在 validate）");
        let e = c.validate().expect_err("负值必须拒");
        assert!(e.to_string().contains("compact.reserveTokens"), "{}", e);
        // ② 负 keepRecentTokens。
        let json = GOLDEN.replace(
            "\"logging\":",
            "\"compact\": {\"keepRecentTokens\": -5}, \"logging\":",
        );
        let e = Config::from_json(&json)
            .expect("解析应成功")
            .validate()
            .expect_err("负值必须拒");
        assert!(e.to_string().contains("compact.keepRecentTokens"), "{}", e);
        // ③ threshold 超出 0..=1。
        let json = GOLDEN.replace(
            "\"logging\":",
            "\"compact\": {\"threshold\": 1.5}, \"logging\":",
        );
        let e = Config::from_json(&json)
            .expect("解析应成功")
            .validate()
            .expect_err("超域必须拒");
        assert!(e.to_string().contains("compact.threshold"), "{}", e);
        // ④ override 条目负 reserveTokens——字段路径带下标。
        let json = GOLDEN.replace(
            "\"logging\":",
            "\"compact\": {\"modelOverrides\": [{\"provider\": \"x\", \
             \"reserveTokens\": -9}]}, \"logging\":",
        );
        let e = Config::from_json(&json)
            .expect("解析应成功")
            .validate()
            .expect_err("负值必须拒");
        assert!(
            e.to_string()
                .contains("compact.modelOverrides[0].reserveTokens"),
            "{}",
            e
        );
        // ⑤ override 条目无 provider/model ⇒ 无效果配置，拒。
        let json = GOLDEN.replace(
            "\"logging\":",
            "\"compact\": {\"modelOverrides\": [{\"threshold\": 0.9}]}, \"logging\":",
        );
        let e = Config::from_json(&json)
            .expect("解析应成功")
            .validate()
            .expect_err("空维度 override 必须拒");
        assert!(
            e.to_string().contains("provider or model must be set"),
            "{}",
            e
        );
    }

    /// **#175 AC-2**：`params_for` 覆盖优先级——provider+model 双精确 > 仅 provider
    /// 精确 > provider 通配；未命中 ⇒ 基础段原样。
    #[test]
    fn params_for_override_priority() {
        let json = GOLDEN.replace(
            "\"logging\":",
            "\"compact\": {\"reserveTokens\": 100, \"modelOverrides\": [\
             {\"provider\": \"*\", \"threshold\": 0.7}, \
             {\"provider\": \"jingyuan\", \"threshold\": 0.9}, \
             {\"provider\": \"jingyuan\", \"model\": \"glm-5.3\", \"reserveTokens\": 300}]}, \
             \"logging\":",
        );
        let c = Config::from_json_validated(&json).expect("合法配置必须通过");
        let cc = &c.compact;
        // 双精确命中（rank 3）⇒ reserve 300 + threshold 落回基础 0.8。
        let p = cc.params_for("jingyuan", "glm-5.3");
        assert_eq!(p.reserve_tokens, 300);
        assert!((p.threshold - 0.8).abs() < f64::EPSILON);
        // 仅 provider 精确（rank 2）——第三条 model 精确不匹配 "other-model" ⇒ 未命中
        //（评审 M-B4 修正：provider 精确但 model 不匹配的条目不再命中）。
        // 命中条目2 ⇒ threshold 0.9、reserve 落回基础 100。
        // 语义：覆盖条目**整体替换**，不做字段级合并。
        let p = cc.params_for("jingyuan", "other-model");
        assert!(
            (p.threshold - 0.9).abs() < f64::EPSILON,
            "命中条目2（provider 精确）"
        );
        assert_eq!(
            p.reserve_tokens, 100,
            "条目3 model 不匹配未命中 ⇒ reserve 落基础"
        );
        // provider 通配（rank 1）⇒ threshold 0.7。
        let p = cc.params_for("other-provider", "glm-5.3");
        assert!((p.threshold - 0.7).abs() < f64::EPSILON);
        // 同优先级后条胜出（配置语义「后写的覆盖先写的」）。
        let json2 = GOLDEN.replace(
            "\"logging\":",
            "\"compact\": {\"modelOverrides\": [\
             {\"provider\": \"a\", \"threshold\": 0.6}, \
             {\"provider\": \"a\", \"threshold\": 0.7}]}, \"logging\":",
        );
        let c2 = Config::from_json_validated(&json2).expect("合法配置必须通过");
        assert!(
            (c2.compact.params_for("a", "m").threshold - 0.7).abs() < f64::EPSILON,
            "同 rank 后条胜出"
        );
    }

    /// **评审 M-B4**：仅-model 覆盖条目（provider 缺省）真实命中——原实现 rank=0
    /// 永不匹配 = 死配置。修正后 model 精确 > model 通配（provider 通配维度内）。
    #[test]
    fn params_for_model_only_override_hits() {
        let json = GOLDEN.replace(
            "\"logging\":",
            "\"compact\": {\"modelOverrides\": [\
             {\"model\": \"glm-5.3\", \"reserveTokens\": 500}]}, \"logging\":",
        );
        let c = Config::from_json_validated(&json).expect("合法配置必须通过");
        let p = c.compact.params_for("jingyuan", "glm-5.3");
        assert_eq!(p.reserve_tokens, 500, "仅-model 条目必须真实命中");
        let p = c.compact.params_for("jingyuan", "other-model");
        assert_eq!(p.reserve_tokens, 0, "model 不匹配 ⇒ 未命中");
    }

    /// **#175 T3（AC-2）**：热切换后按当前模型取参（modelOverrides 命中目标模型）。
    #[test]
    fn params_for_follows_hot_switched_selection() {
        let json = GOLDEN.replace(
            "\"logging\":",
            "\"compact\": {\"reserveTokens\": 100, \"modelOverrides\": [\
             {\"provider\": \"jingyuan\", \"model\": \"glm-5.3\", \"reserveTokens\": 4096}]}, \
             \"logging\":",
        );
        let c = Config::from_json_validated(&json).expect("合法配置必须通过");
        // 热切换基建（#112 P2）语义：当前 sel 是谁就按谁取参——模拟切换前后。
        let before = c.compact.params_for("mock", "m1");
        assert_eq!(before.reserve_tokens, 100, "切换前：未命中覆盖 ⇒ 基础段");
        let after = c.compact.params_for("jingyuan", "glm-5.3");
        assert_eq!(after.reserve_tokens, 4096, "切换后：覆盖命中目标模型");
    }

    /// **#175 T3**：branchSummary 摘要独立参数投影（None 落回主参数；有值生效）。
    #[test]
    fn branch_summary_projection() {
        // ① 缺省：全 None ⇒ 落回主参数（AC-3）。
        let c = Config::from_json_validated(GOLDEN).expect("黄金配置必须可用");
        let p = c.compact.params_for("mock", "m1");
        assert_eq!(p.summary.max_summary_tokens, None);
        assert_eq!(p.summary.thinking, None);
        // ② 显式配置：maxSummaryTokens + thinking 生效。
        let json = GOLDEN.replace(
            "\"logging\":",
            "\"compact\": {\"branchSummary\": {\"maxSummaryTokens\": 8192, \
             \"thinking\": \"low\"}}, \"logging\":",
        );
        let c2 = Config::from_json_validated(&json).expect("合法配置必须通过");
        let p2 = c2.compact.params_for("mock", "m1");
        assert_eq!(p2.summary.max_summary_tokens, Some(8192));
        assert_eq!(
            p2.summary.thinking,
            Some(soxbot_core::provider::thinking::ThinkingLevel::Low)
        );
        // ③ modelOverrides 命中不改摘要参数（条目级替换不含 summary 维度）。
        let json3 = GOLDEN.replace(
            "\"logging\":",
            "\"compact\": {\"branchSummary\": {\"thinking\": \"low\"}, \
             \"modelOverrides\": [{\"provider\": \"mock\", \"threshold\": 0.5}]}, \
             \"logging\":",
        );
        let c3 = Config::from_json_validated(&json3).expect("合法配置必须通过");
        let p3 = c3.compact.params_for("mock", "m1");
        assert!((p3.threshold - 0.5).abs() < f64::EPSILON);
        assert_eq!(
            p3.summary.thinking,
            Some(soxbot_core::provider::thinking::ThinkingLevel::Low),
            "覆盖命中不影响摘要参数"
        );
    }

    /// **#175 T3（AC-5）**：branchSummary.thinking 非法档位 fail-closed。
    #[test]
    fn branch_summary_thinking_fail_closed() {
        let json = GOLDEN.replace(
            "\"logging\":",
            "\"compact\": {\"branchSummary\": {\"thinking\": \"ultra\"}}, \"logging\":",
        );
        let e = Config::from_json(&json)
            .expect("解析应成功（校验在 validate）")
            .validate()
            .expect_err("非法思考档位必须拒");
        assert!(
            e.to_string().contains("compact.branchSummary.thinking"),
            "{}",
            e
        );
    }

    #[test]
    fn zero_max_concurrent_runs_is_rejected() {
        let json = GOLDEN.replace("\"max_concurrent_runs\": 1", "\"max_concurrent_runs\": 0");
        let c = Config::from_json(&json).expect("解析应成功（校验在 validate）");
        let err = c.validate().expect_err("0 必须被拒绝");
        assert!(err.to_string().contains("max_concurrent_runs"), "{}", err);
    }

    #[test]
    fn zero_per_session_max_is_rejected() {
        let json = GOLDEN.replace("\"per_session_max\": 1", "\"per_session_max\": 0");
        let c = Config::from_json(&json).expect("解析应成功");
        assert!(c.validate().is_err());
    }

    /// 单会话上限不得突破全局上限（否则 `max_concurrent_runs=1` 的排队语义被架空）。
    #[test]
    fn per_session_exceeding_global_is_rejected() {
        let json = GOLDEN
            .replace("\"max_concurrent_runs\": 1", "\"max_concurrent_runs\": 2")
            .replace("\"per_session_max\": 1", "\"per_session_max\": 3");
        let c = Config::from_json(&json).expect("解析应成功");
        let err = c
            .validate()
            .expect_err("per_session_max > 全局上限必须被拒绝");
        assert!(err.to_string().contains("per_session_max"), "{}", err);
    }

    #[test]
    fn wrong_schema_version_is_rejected() {
        let json = GOLDEN.replace("\"schema_version\": 1", "\"schema_version\": 2");
        let c = Config::from_json(&json).expect("解析应成功");
        let err = c.validate().expect_err("M1a 只认 1");
        assert!(err.to_string().contains("schema_version"));
    }

    #[test]
    fn empty_provider_or_model_is_rejected() {
        // ★逐键显式替换（不做循环内拼串）：本仓已有「replace 静默无效」教训（§9.2）。
        let no_provider = GOLDEN.replace(
            "\"defaultProvider\": \"jingyuan\"",
            "\"defaultProvider\": \"\"",
        );
        let c = Config::from_json(&no_provider).expect("解析应成功");
        assert!(c.validate().is_err(), "defaultProvider 为空必须被拒绝");

        let no_model = GOLDEN.replace("\"defaultModel\": \"glm-5.3\"", "\"defaultModel\": \"\"");
        let c = Config::from_json(&no_model).expect("解析应成功");
        assert!(c.validate().is_err(), "defaultModel 为空必须被拒绝");
    }

    #[test]
    fn malformed_json_is_config_error() {
        let err = Config::from_json("{ not json }").expect_err("坏 JSON 必须报错");
        assert!(matches!(err, RuntimeError::Config { .. }));
        assert!(err.to_string().contains("解析失败"));
    }

    #[test]
    fn missing_required_key_is_rejected() {
        let json = GOLDEN.replace("\"defaultModel\": \"glm-5.3\",", "");
        assert!(Config::from_json_validated(&json).is_err());
    }

    #[test]
    fn approval_mode_kebab_case_and_log_levels() {
        let json = GOLDEN
            .replace("\"mode\": \"auto\"", "\"mode\": \"deny-bash\"")
            .replace("\"level\": \"info\"", "\"level\": \"warn\"");
        let c = Config::from_json_validated(&json).expect("deny-bash / warn 必须可解析");
        assert_eq!(c.approval.mode, ApprovalMode::DenyBash);
        assert_eq!(c.logging.level.as_str(), "warn");
    }

    /// ADR-027：三态齐全 + 映射到 CLI 面策略（缺省 = `auto` = 不问）。
    ///
    /// `plan-lane-c-option` S1 / TC-LCC-2-1（改写）：旧配置残留的 `approval.laneCConfirm`
    /// 必须**被忽略**（不报错、不拒启），`approval` 其余字段照常解析。
    #[test]
    fn t_lcc_2_lane_c_confirm_parses_and_roundtrips() {
        let json = GOLDEN.replace(
            "\"approval\": { \"mode\": \"auto\" }",
            "\"approval\": { \"mode\": \"ask\", \"laneCConfirm\": [\"L2\", \"L4\"] }",
        );
        let c = Config::from_json_validated(&json).expect("残留键必须被容忍");
        assert_eq!(c.approval.mode, ApprovalMode::Ask, "同段其余字段照常生效");
    }

    /// `plan-lane-c-option` S1 / TC-LCC-2-2（改写）：残留键无论值为何都**不得报错**
    ///（旧实现的值域 fail-closed 已随配置键删除而作废）。
    #[test]
    fn t_lcc_2_lane_c_confirm_invalid_values_no_longer_rejected() {
        let cases: [(&str, &str); 3] = [
            ("旧合法值", "\"laneCConfirm\": [\"L9\"]"),
            ("任意值", "\"laneCConfirm\": [\"whatever\"]"),
            ("错类型", "\"laneCConfirm\": \"L2\""),
        ];
        for (name, frag) in cases {
            let json = GOLDEN.replace(
                "\"approval\": { \"mode\": \"auto\" }",
                &format!("\"approval\": {{ \"mode\": \"ask\", {frag} }}"),
            );
            let c = Config::from_json_validated(&json)
                .unwrap_or_else(|e| panic!("{name}：残留键不得报错，实际：{e}"));
            assert_eq!(c.approval.mode, ApprovalMode::Ask);
        }
    }

    /// `plan-lane-c-option` S1 / TC-LCC-2-4（新增）：残留键必须产生**一行告警**，
    /// 告警载荷定位到字段路径；无残留 ⇒ 零条此类告警。
    #[test]
    fn t_lcc_2_removed_key_warns_once() {
        let with = GOLDEN.replace(
            "\"approval\": { \"mode\": \"auto\" }",
            "\"approval\": { \"mode\": \"ask\", \"laneCConfirm\": [\"L2\"] }",
        );
        let (_c, warnings) = Config::from_json_with_warnings(&with).expect("残留配置必须可解析");
        let removed: Vec<_> = warnings
            .iter()
            .filter(|w| matches!(w, crate::error::RuntimeWarning::ConfigRemovedKey { .. }))
            .collect();
        assert_eq!(removed.len(), 1, "恰好一行残留键告警：{warnings:?}");
        let msg = removed[0].message(soxbot_core::i18n::Lang::Zh);
        assert!(
            msg.contains("approval.laneCConfirm"),
            "告警应定位到字段路径：{msg}"
        );

        // 无残留 ⇒ 零条。
        let (_c2, warnings2) = Config::from_json_with_warnings(GOLDEN).expect("黄金配置");
        assert!(
            !warnings2
                .iter()
                .any(|w| matches!(w, crate::error::RuntimeWarning::ConfigRemovedKey { .. })),
            "无残留时不得告警：{warnings2:?}"
        );
    }

    #[test]
    fn approval_mode_maps_to_policy_and_default_is_auto() {
        assert_eq!(
            Config::from_json_validated(GOLDEN).unwrap().approval.mode,
            ApprovalMode::Auto
        );
        assert_eq!(
            ApprovalMode::Auto.to_policy(),
            crate::run::ApprovalPolicy::Auto
        );
        assert_eq!(
            ApprovalMode::Ask.to_policy(),
            crate::run::ApprovalPolicy::Ask
        );
        assert_eq!(
            ApprovalMode::DenyBash.to_policy(),
            crate::run::ApprovalPolicy::Deny
        );
        let json = GOLDEN.replace("\"mode\": \"auto\"", "\"mode\": \"ask\"");
        assert_eq!(
            Config::from_json_validated(&json).unwrap().approval.mode,
            ApprovalMode::Ask
        );
    }

    #[test]
    fn unknown_approval_mode_is_rejected() {
        let json = GOLDEN.replace("\"mode\": \"auto\"", "\"mode\": \"yolo\"");
        assert!(
            Config::from_json(&json).is_err(),
            "未知审批模式必须报错（ADR-027 只登记三态：auto/ask/deny-bash）"
        );
    }

    /// TC-C3-1（#101 AC-3）：net 段非法值 fail-closed + 字段路径进文案。
    #[test]
    fn tc_c3_1_net_section_rejected_with_field_path() {
        for (bad, expect) in [
            ("\"timeoutSecs\": 30", "net.timeoutSecs"),
            ("\"maxRetries\": 2", "net.maxRetries"),
        ] {
            let _ = (bad, expect); // 占位防误删（下面逐 case 构造）
        }
        let timeout0 = GOLDEN.replace(
            "\"logging\"",
            "\"net\": { \"enabled\": true, \"timeoutSecs\": 0 },\"logging\"",
        );
        let e = Config::from_json_validated(&timeout0).expect_err("timeout 0 必须拒");
        assert!(e.to_string().contains("net.timeoutSecs"), "{e}");
        let retries3 = GOLDEN.replace(
            "\"logging\"",
            "\"net\": { \"enabled\": true, \"maxRetries\": 3 },\"logging\"",
        );
        let e2 = Config::from_json_validated(&retries3).expect_err("maxRetries 3 必须拒");
        assert!(e2.to_string().contains("net.maxRetries"), "{e2}");
        let bad_domain = GOLDEN.replace(
            "\"logging\"",
            "\"net\": { \"enabled\": true, \"denyDomains\": [\"a b.com\"] },\"logging\"",
        );
        let e3 = Config::from_json_validated(&bad_domain).expect_err("非法域名必须拒");
        assert!(e3.to_string().contains("net.denyDomains"), "{e3}");
    }

    /// #119 TC-AC7-1：`net.search` fail-closed 校验（未知 provider / searxng 缺 baseUrl /
    /// 明文凭据）+ 向后兼容（缺 search 段 ⇒ 默认 ddg）。
    #[test]
    fn t119_ac7_search_section_validation() {
        let unknown = GOLDEN.replace(
            "\"logging\"",
            "\"net\": { \"enabled\": true, \"search\": { \"provider\": \"nope\" } },\"logging\"",
        );
        let e = Config::from_json_validated(&unknown).expect_err("未知 provider 必拒");
        assert!(e.to_string().contains("net.search.provider"), "{e}");
        assert!(e.to_string().contains("searxng"), "应列可用：{e}");

        let no_base = GOLDEN.replace(
            "\"logging\"",
            "\"net\": { \"enabled\": true, \"search\": { \"provider\": \"searxng\" } },\"logging\"",
        );
        let e2 = Config::from_json_validated(&no_base).expect_err("searxng 缺 baseUrl 必拒");
        assert!(e2.to_string().contains("baseUrl"), "{e2}");

        let plaintext_key = GOLDEN.replace(
            "\"logging\"",
            "\"net\": { \"enabled\": true, \"search\": { \"apiKeyRef\": \"sk-明文\" } },\"logging\"",
        );
        let e3 = Config::from_json_validated(&plaintext_key).expect_err("明文凭据必拒");
        assert!(e3.to_string().contains("apiKeyRef"), "{e3}");

        // 合法：searxng + baseUrl；env 引用凭据可接受。
        let ok = GOLDEN.replace(
            "\"logging\"",
            "\"net\": { \"enabled\": true, \"search\": { \"provider\": \"searxng\", \"baseUrl\": \"https://searx.example\", \"apiKeyRef\": \"$SEARX_KEY\" } },\"logging\"",
        );
        let (c, _) = Config::from_json_with_warnings(&ok).expect("合法应过");
        assert_eq!(c.net.search.provider, "searxng");

        // 向后兼容：缺 search 段 ⇒ 默认 ddg（探测兼 schema 已知键）。
        let (c0, none) = Config::from_json_with_warnings(GOLDEN).expect("黄金配置");
        assert_eq!(c0.net.search.provider, "ddg");
        assert!(none.is_empty(), "search 已是已知键，不得告警：{none:?}");
        let schema = Config::json_schema();
        assert!(
            schema["properties"]["net"]["properties"]["search"].is_object(),
            "schema 应含 net.search"
        );
    }

    /// #173：`lang` 值域 fail-closed——支持的三种语言放行，列表外一律报错（写配置即拒）。
    #[test]
    fn t173_lang_accepts_only_supported_and_rejects_others() {
        // 缺省（不写 lang）⇒ None（不覆盖 locale 判定）。
        let c = Config::from_json_validated(GOLDEN).expect("黄金配置");
        assert_eq!(c.lang, None, "缺省 = 不覆盖");

        // 三种支持语言（含常见 locale 形态）全部放行，并归一到规范标签。
        for (raw, tag) in [
            ("zh", "zh"),
            ("en", "en"),
            ("ja", "ja"),
            ("zh-CN", "zh"),
            ("ja_JP.UTF-8", "ja"),
        ] {
            let json = GOLDEN.replace(
                "\"sessionDir\"",
                &format!("\"lang\": \"{raw}\",\"sessionDir\""),
            );
            let c = Config::from_json_validated(&json)
                .unwrap_or_else(|e| panic!("{raw} 应被接受：{e}"));
            assert_eq!(
                soxbot_core::i18n::Lang::parse(c.lang.as_deref().unwrap()),
                Some(soxbot_core::i18n::Lang::parse(tag).unwrap()),
                "{raw}"
            );
        }

        // 列表外 ⇒ fail-closed（文案里列出值域，便于用户自助修正）。
        for bad in ["fr", "de-DE", "ko", "", "zhx"] {
            let json = GOLDEN.replace(
                "\"sessionDir\"",
                &format!("\"lang\": \"{bad}\",\"sessionDir\""),
            );
            let err = Config::from_json_validated(&json).expect_err(&format!("{bad} 必须被拒绝"));
            let msg = err.to_string();
            assert!(msg.contains("lang"), "{msg}");
            assert!(
                msg.contains("zh") && msg.contains("ja"),
                "文案须列值域：{msg}"
            );
        }
    }

    /// **#198 T1**：`priceSource` / `currency` 值域 fail-closed（同 `lang` 判例）。
    #[test]
    fn t198_price_source_and_currency_value_domain() {
        // 缺省（不写两键）⇒ None（footer 层再落缺省 pricemon / locale→Currency）。
        let c = Config::from_json_validated(GOLDEN).expect("黄金配置");
        assert_eq!(c.price_source, None, "缺省 = None（展示层落 pricemon）");
        assert_eq!(c.currency, None, "缺省 = None（展示层落 locale 映射）");

        // 合法值全放行。
        for (key, val) in [
            ("priceSource", "pricemon"),
            ("priceSource", "models-dev"),
            ("currency", "CNY"),
            ("currency", "USD"),
            ("currency", "GBP"),
            ("currency", "EUR"),
            ("currency", "JPY"),
            ("currency", "SGD"),
            ("currency", "AUD"),
            ("currency", "KRW"),
        ] {
            let json = GOLDEN.replace(
                "\"sessionDir\"",
                &format!("\"{key}\": \"{val}\",\"sessionDir\""),
            );
            let (c, warnings) = Config::from_json_with_warnings(&json)
                .unwrap_or_else(|e| panic!("{key}={val} 应被接受：{e}"));
            assert!(warnings.is_empty(), "{key}={val} 不应告警：{warnings:?}");
            let got = if key == "priceSource" {
                c.price_source.as_deref()
            } else {
                c.currency.as_deref()
            };
            assert_eq!(got, Some(val), "{key}={val} 应原样落盘");
        }

        // 非法值 ⇒ fail-closed，文案列出值域。
        for (key, bad) in [
            ("priceSource", "x"),
            ("currency", "cny"),
            ("currency", "RMB"),
        ] {
            let json = GOLDEN.replace(
                "\"sessionDir\"",
                &format!("\"{key}\": \"{bad}\",\"sessionDir\""),
            );
            let err =
                Config::from_json_validated(&json).expect_err(&format!("{key}={bad} 必须被拒绝"));
            let msg = err.to_string();
            assert!(msg.contains(key), "{msg}");
        }
        let json = GOLDEN.replace("\"sessionDir\"", "\"priceSource\": \"x\",\"sessionDir\"");
        let msg = Config::from_json_validated(&json)
            .expect_err("priceSource 非法必拒")
            .to_string();
        assert!(
            msg.contains("pricemon") && msg.contains("models-dev"),
            "{msg}"
        );
        let json = GOLDEN.replace("\"sessionDir\"", "\"currency\": \"RMB\",\"sessionDir\"");
        let msg = Config::from_json_validated(&json)
            .expect_err("currency 非法必拒")
            .to_string();
        assert!(msg.contains("KRW"), "{msg}");
    }

    /// **#198 T1**：两键是已知键（不告警）+ 进 schema enum。
    #[test]
    fn t198_price_source_and_currency_known_keys_and_schema() {
        assert!(Config::known_keys().contains_key("priceSource"));
        assert!(Config::known_keys().contains_key("currency"));
        let schema = Config::json_schema();
        assert_eq!(
            schema["properties"]["priceSource"]["enum"],
            serde_json::json!(["pricemon", "models-dev"])
        );
        assert_eq!(
            schema["properties"]["currency"]["enum"],
            serde_json::json!(["CNY", "USD", "GBP", "EUR", "JPY", "SGD", "AUD", "KRW"])
        );
        let (c, warnings) = Config::from_json_with_warnings(GOLDEN).expect("黄金配置");
        assert!(warnings.is_empty(), "两键缺省不告警：{warnings:?}");
        assert_eq!(c.price_source, None);
        assert_eq!(c.currency, None);
    }

    /// **#198 T1**：locale→币种映射（业主裁定 A：7 条 + fallback USD；与 `Lang` 解耦）。
    #[test]
    fn t198_currency_for_locale_mapping() {
        for (locale, want) in [
            ("zh_CN", "CNY"),
            ("zh", "CNY"),
            ("ja_JP", "JPY"),
            ("ja", "JPY"),
            ("ko-KR", "KRW"),
            ("ko", "KRW"),
            ("en_GB", "GBP"),
            ("en-GB", "GBP"),
            ("en_AU", "AUD"),
            ("en-SG", "SGD"),
            ("de_DE", "EUR"),
            ("fr", "EUR"),
            ("es-ES", "EUR"),
            ("it_IT", "EUR"),
            ("en_US", "USD"),
            ("en", "USD"),
            ("", "USD"),
            ("xx_YY", "USD"),
        ] {
            assert_eq!(
                soxbot_core::i18n::currency_for_locale(locale),
                want,
                "locale {locale}"
            );
        }
    }

    #[test]
    fn t173_lang_is_known_key_and_in_schema() {
        assert!(Config::known_keys().contains_key("lang"));
        let schema = Config::json_schema();
        assert_eq!(
            schema["properties"]["lang"]["enum"],
            serde_json::json!(["zh", "en", "ja"])
        );
        let json = GOLDEN.replace("\"sessionDir\"", "\"lang\": \"ja\",\"sessionDir\"");
        let (c, warnings) = Config::from_json_with_warnings(&json).expect("合法");
        assert_eq!(c.lang.as_deref(), Some("ja"));
        assert!(warnings.is_empty(), "lang 已是已知键：{warnings:?}");
    }

    /// TC-C3-2（#101 F6）：未知键容忍 + 告警浮出；无未知键 ⇒ 零告警。
    #[test]
    fn tc_c3_2_unknown_key_warns_not_rejects() {
        let json = GOLDEN.replace("\"logging\"", "\"futureSection\": { \"x\": 1 },\"logging\"");
        let (c, warnings) = Config::from_json_with_warnings(&json).expect("未知键必须容忍");
        assert_eq!(c.default_provider, "jingyuan");
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(
            matches!(&warnings[0], RuntimeWarning::ConfigUnknownKey { key } if key == "futureSection"),
            "{warnings:?}"
        );
        let (_, none) = Config::from_json_with_warnings(GOLDEN).expect("黄金配置");
        assert!(none.is_empty(), "{none:?}");
    }

    /// #101-T4 + ADR-018：schema 导出含全部已知键（含 net/useKeychain）+ 向后兼容
    /// （旧配置缺 net 段 ⇒ 走 Default：**缺省启用**，开箱可用）。
    #[test]
    fn tc_c3_2_schema_and_backward_compat() {
        let schema = Config::json_schema();
        let props = schema["properties"].as_object().expect("schema properties");
        for k in [
            "schema_version",
            "defaultProvider",
            "defaultModel",
            "defaultThinkingLevel",
            "sessionDir",
            "approval",
            "concurrency",
            "logging",
            "net",
            "images",
            "useKeychain",
        ] {
            assert!(props.contains_key(k), "schema 缺键 {k}");
        }
        assert_eq!(
            schema["properties"]["net"]["properties"]["maxRetries"]["maximum"],
            2
        );
        // ADR-019：`requireApproval` 已登记于 schema，缺省 false（免审批）。
        assert_eq!(
            schema["properties"]["net"]["properties"]["requireApproval"]["default"],
            false
        );
        // ADR-018：schema 声明的缺省值必须与 `NetConfig::default()` 一致（防两处漂移）。
        assert_eq!(
            schema["properties"]["net"]["properties"]["enabled"]["default"],
            true
        );
        assert_eq!(schema["properties"]["net"]["default"]["enabled"], true);
        // 向后兼容：GOLDEN 无 net 段 ⇒ 走 Default（ADR-018：缺省启用）；
        // 无 useKeychain ⇒ 缺省 false（M1a 行为不变）。
        let c = Config::from_json_validated(GOLDEN).expect("黄金配置");
        assert!(c.net.enabled, "ADR-018：缺省启用");
        assert!(!c.use_keychain);
    }

    /// ADR-018：`SOXBOT_NET_ENABLED` 解析（托管强制关，优先级 env > config）；
    /// 非法值 fail-loud（不得静默当未设）。
    #[test]
    fn adr018_net_enabled_env_parse() {
        for (raw, want) in [
            ("0", false),
            ("false", false),
            ("off", false),
            ("1", true),
            ("true", true),
            ("on", true),
            (" 0 ", false),
            ("TRUE", true),
        ] {
            assert_eq!(
                Config::parse_net_enabled_env(raw).expect("合法取值"),
                Some(want),
                "{raw}"
            );
        }
        assert!(
            Config::parse_net_enabled_env("yes").is_err(),
            "非法值必须报错（fail-loud）"
        );
        assert!(Config::parse_net_enabled_env("").is_err(), "空串也非法");
    }

    #[test]
    fn log_dir_path_uses_root_when_relative() {
        let c = Config::from_json_validated(GOLDEN).expect("黄金配置");
        let root = Path::new("/tmp/iso");
        // `~/.soxbot/logs` 无 home ⇒ 展开为 root 下的 `~` 目录（可判定，见 paths 的纪律）。
        assert_eq!(c.log_dir_path(None, root), root.join("~/.soxbot/logs"));
    }

    /// #131 T3.3：`images.autoResize` 解析、缺省、schema 一致性、未知键告警面。
    #[test]
    fn t131_images_config_parse_default_and_schema() {
        let d: ImagesConfig = serde_json::from_str("{}").expect("空对象 ⇒ 缺省");
        assert!(d.auto_resize, "缺省 = 开（>2000px 会缩）");
        assert_eq!(d, ImagesConfig::default());
        let off: ImagesConfig = serde_json::from_str(r#"{"autoResize": false}"#).expect("显式关");
        assert!(!off.auto_resize, "AC-11：用户可关掉压缩");

        // schema 声明的缺省必须与 `Default` 一致（同 ADR-018 的防漂移做法）。
        let schema = Config::json_schema();
        assert_eq!(
            schema["properties"]["images"]["properties"]["autoResize"]["default"],
            true
        );
        assert_eq!(
            schema["properties"]["images"]["default"]["autoResize"],
            true
        );

        // `images` 已登记为已知键 ⇒ 不得被「未知键」告警（前向兼容面不受影响）。
        let (_, warns) = Config::from_json_with_warnings(GOLDEN).expect("黄金配置");
        assert!(
            !warns.iter().any(|w| matches!(
                w,
                RuntimeWarning::ConfigUnknownKey { key } if key == "images"
            )),
            "{warns:?}"
        );
    }

    // ============ #197 T2：jev 段 ============

    const GOLDEN_JEV: &str = r#"{
  "schema_version": 1,
  "defaultProvider": "jingyuan",
  "defaultModel": "glm-5.3",
  "defaultThinkingLevel": "medium",
  "sessionDir": "~/.soxbot/sessions",
  "approval": { "mode": "auto" },
  "concurrency": { "max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo" },
  "logging": { "level": "info", "dir": "~/.soxbot/logs" },
  "jev": {
    "apiKeyRef": "$TYPESAFE_API_KEY",
    "intentRouting": {
      "enabled": true,
      "cheapModel": "jingyuan/haiku-class",
      "threshold": 0.7,
      "timeoutMs": 800,
      "showInTui": true
    }
  }
}"#;

    /// TC-AC1-1（配置面）：黄金配置（无 jev 段）⇒ `jev == None`——零配置不变式。
    #[test]
    fn t197_jev_absent_means_none() {
        let c = Config::from_json_validated(GOLDEN).expect("黄金配置");
        assert!(c.jev.is_none(), "缺段 = None = 路由不挂载");
        // 缺段校验零错误（fail-closed 链不触发）。
        c.validate().expect("缺段必须通过校验");
    }

    /// 合法 jev 段：解析 + 缺省值钉板（threshold=0.7 / timeoutMs=800 / showInTui=true）。
    #[test]
    fn t197_jev_parse_defaults_and_values() {
        let c = Config::from_json_validated(GOLDEN_JEV).expect("合法 jev 段");
        let jev = c.jev.as_ref().expect("段存在");
        assert_eq!(jev.api_key_ref.as_deref(), Some("$TYPESAFE_API_KEY"));
        assert_eq!(jev.provider, None, "provider 缺省 = typesafe（None 承载）");
        let ir = jev.intent_routing.as_ref().expect("ir");
        assert!(ir.enabled);
        assert_eq!(ir.cheap_model.as_deref(), Some("jingyuan/haiku-class"));
        assert!((ir.threshold - 0.7).abs() < 1e-9);
        assert_eq!(ir.timeout_ms, 800);
        assert!(ir.show_in_tui);
        c.validate().expect("合法值必须过校验");
    }

    /// 缺省旋钮：只写 enabled+cheapModel ⇒ threshold/timeoutMs/showInTui 走缺省。
    #[test]
    fn t197_jev_minimal_segment_defaults() {
        let json = GOLDEN.replace(
            "\"sessionDir\"",
            "\"jev\": {\"intentRouting\": {\"enabled\": true, \"cheapModel\": \"jingyuan/m\"}},\"sessionDir\"",
        );
        let c = Config::from_json_validated(&json).expect("最小段合法");
        let ir = c
            .jev
            .as_ref()
            .expect("jev")
            .intent_routing
            .as_ref()
            .expect("ir");
        assert!((ir.threshold - 0.7).abs() < 1e-9, "threshold 缺省 0.7");
        assert_eq!(ir.timeout_ms, 800, "timeoutMs 缺省 800（S2 F5）");
        assert!(ir.show_in_tui, "showInTui 缺省 true（S2 F2）");
    }

    /// decision-model D2：凭据不再走 config 段（旧 `jev.apiKeyRef` 已弃用）——
    /// 凭据统一由 models.json provider 段解析（keychain / $ENV），config 面
    /// 不存在明文 key 字段，故 R13 不再需要在 config 侧设闸。
    #[test]
    fn t_decision_has_no_credential_field() {
        let schema = Config::json_schema();
        let props = schema["properties"]["decision"]["properties"]
            .as_object()
            .expect("decision properties");
        for forbidden in ["apiKey", "apiKeyRef", "baseUrl"] {
            assert!(
                !props.contains_key(forbidden),
                "decision 段不得有凭据/端点字段：{forbidden}（D2 provider 化）"
            );
        }
    }

    /// threshold 超界（1.5 / -0.1）⇒ fail-closed 定位到字段。
    #[test]
    fn t_decision_threshold_out_of_range_rejected() {
        for bad in ["1.5", "-0.1"] {
            let json = GOLDEN.replace(
                "\"sessionDir\"",
                &format!(
                    "\"decision\": {{\"enabled\": true, \"low\": \"jingyuan/m\", \"threshold\": {bad}}},\"sessionDir\""
                ),
            );
            let err = Config::from_json_validated(&json).expect_err("超界必须拒绝");
            assert!(err.to_string().contains("threshold"), "{bad}: {err}");
        }
    }

    /// timeoutMs=0 ⇒ fail-closed（每轮必超时的配置没有意义，写配置即拒）。
    #[test]
    fn t_decision_timeout_zero_rejected() {
        let json = GOLDEN.replace(
            "\"sessionDir\"",
            "\"decision\": {\"enabled\": true, \"low\": \"jingyuan/m\", \"timeoutMs\": 0},\"sessionDir\"",
        );
        let err = Config::from_json_validated(&json).expect_err("0 必须拒绝");
        assert!(err.to_string().contains("timeoutMs"), "{err}");
    }

    /// enabled=true 但 low 缺失/空 ⇒ fail-closed。
    #[test]
    fn t_decision_low_required() {
        for seg in [
            "{\"enabled\": true}",
            "{\"enabled\": true, \"low\": \"\"}",
            "{\"enabled\": true, \"low\": \"  \"}",
        ] {
            let json = GOLDEN.replace(
                "\"sessionDir\"",
                &format!("\"decision\": {seg},\"sessionDir\""),
            );
            let err = Config::from_json_validated(&json).expect_err("缺 low 必须拒绝");
            assert!(err.to_string().contains("decision.low"), "{seg}: {err}");
        }
    }

    /// enabled=false 时其余旋钮不校验（路由未开，旋钮值不影响行为——缺省即关）。
    #[test]
    fn t_decision_disabled_skips_knob_validation() {
        let json = GOLDEN.replace(
            "\"sessionDir\"",
            "\"decision\": {\"enabled\": false, \"threshold\": 9.9, \"timeoutMs\": 0},\"sessionDir\"",
        );
        let c = Config::from_json_validated(&json).expect("enabled=false 时旋钮不校验");
        c.validate().expect("同上");
    }

    /// `decision` 是已知键（不产生「未知顶层键」告警）。
    #[test]
    fn t_decision_is_known_key() {
        assert!(Config::known_keys().contains_key("decision"));
    }

    /// `jev` 是已知键 + 进 schema（不产生「未知顶层键」告警）。
    #[test]
    fn t197_jev_known_key_and_in_schema() {
        assert!(Config::known_keys().contains_key("jev"));
        let schema = Config::json_schema();
        let props = schema["properties"]["jev"]["properties"]
            .as_object()
            .expect("jev properties");
        for k in ["provider", "apiKeyRef", "baseUrl", "intentRouting"] {
            assert!(props.contains_key(k), "schema 缺 jev.{k}");
        }
        let ir = schema["properties"]["jev"]["properties"]["intentRouting"]["properties"]
            .as_object()
            .expect("intentRouting properties");
        for k in [
            "enabled",
            "cheapModel",
            "threshold",
            "timeoutMs",
            "showInTui",
        ] {
            assert!(ir.contains_key(k), "schema 缺 intentRouting.{k}");
        }
        let (_, warns) = Config::from_json_with_warnings(GOLDEN_JEV).expect("合法");
        assert!(warns.is_empty(), "jev 已是已知键：{warns:?}");
    }

    /// decision-model S2：`decision` 段解析 + 缺省旋钮 + schema 登记。
    #[test]
    fn t_decision_config_parses_with_defaults() {
        let json = GOLDEN.replace(
            "\"sessionDir\"",
            "\"decision\": {\"model\": \"jingyuan/jev-latest\", \"low\": \"jingyuan/haiku-class\", \"enabled\": true},\"sessionDir\"",
        );
        let c = Config::from_json(&json).expect("parse");
        let d = c.decision.as_ref().expect("decision 段");
        assert_eq!(d.model.as_deref(), Some("jingyuan/jev-latest"));
        assert_eq!(d.low.as_deref(), Some("jingyuan/haiku-class"));
        assert!(d.enabled);
        assert!((d.threshold - 0.7).abs() < f64::EPSILON, "缺省 threshold");
        assert_eq!(d.timeout_ms, 800, "缺省 timeoutMs");
        assert!(d.show_in_tui, "缺省 showInTui");
        assert!(d.high.is_none() && d.mid.is_none());
        c.validate().expect("值域合法");
        let schema = Config::json_schema();
        let props = schema["properties"]["decision"]["properties"]
            .as_object()
            .expect("decision properties");
        for k in [
            "model",
            "high",
            "mid",
            "low",
            "enabled",
            "threshold",
            "timeoutMs",
            "showInTui",
        ] {
            assert!(props.contains_key(k), "schema 缺 decision.{k}");
        }
    }

    /// decision-model S2 + 3tier D4：值域校验（threshold/midThreshold 超界、
    /// timeout=0、low 缺失、midThreshold < threshold 序错）。
    #[test]
    fn t_decision_validate_value_domain() {
        let cases: [(&str, bool); 6] = [
            ("\"threshold\": 1.5", false),
            ("\"timeoutMs\": 0", false),
            ("\"low\": \"\"", false),
            // 0.8 < midThreshold 缺省 0.85 ⇒ 合法。
            ("\"threshold\": 0.8", true),
            // threshold > midThreshold 缺省 ⇒ 序错（mid 档永不命中）。
            ("\"threshold\": 0.9", false),
            ("\"threshold\": 0.7, \"midThreshold\": 0.6", false),
        ];
        for (snippet, ok) in cases {
            // low 只在「low 为空」用例里由 snippet 提供，避免重复字段。
            let extra = if snippet.starts_with("\"low\"") {
                String::new()
            } else {
                "\"low\": \"p/m\", ".to_string()
            };
            let json = GOLDEN.replace(
                "\"sessionDir\"",
                &format!("\"decision\": {{ \"enabled\": true, {extra}{snippet} }},\"sessionDir\""),
            );
            let c = Config::from_json(&json).expect("parse");
            assert_eq!(c.validate().is_ok(), ok, "snippet={snippet}");
        }
        // enabled=false ⇒ low 缺失不拦（路由关闭 = 不消费）。
        let off = Config::from_json(&GOLDEN.replace(
            "\"sessionDir\"",
            "\"decision\": { \"enabled\": false },\"sessionDir\"",
        ))
        .expect("parse");
        assert!(off.validate().is_ok());
    }

    /// decision-model D4：旧 jev 段 load 期自动迁移为 decision 段；decision 优先。
    #[test]
    fn t_legacy_jev_migration() {
        let legacy = GOLDEN.replace(
            "\"sessionDir\"",
            "\"jev\": {\"apiKeyRef\": \"$OLD\", \"intentRouting\": {\"enabled\": true, \"cheapModel\": \"jingyuan/haiku-class\", \"threshold\": 0.8}},\"sessionDir\"",
        );
        let c = Config::from_json(&legacy).expect("parse");
        assert!(c.decision.is_none(), "from_json 不迁移（迁移在 load 面）");
        let mut c = c;
        c.migrate_legacy_jev();
        let d = c.decision.as_ref().expect("迁移后应有 decision 段");
        assert_eq!(d.low.as_deref(), Some("jingyuan/haiku-class"));
        assert!(d.enabled);
        assert!((d.threshold - 0.8).abs() < f64::EPSILON);
        assert!(d.model.is_none(), "旧段无决策模型选型");
        c.validate().expect("迁移产物值域合法");

        // decision 段已存在 ⇒ 旧段忽略。
        let both = GOLDEN.replace(
            "\"sessionDir\"",
            "\"decision\": {\"enabled\": true, \"low\": \"jingyuan/haiku-class\"}, \"jev\": {\"intentRouting\": {\"enabled\": true, \"cheapModel\": \"old/m\"}},\"sessionDir\"",
        );
        let mut c2 = Config::from_json(&both).expect("parse");
        c2.migrate_legacy_jev();
        assert_eq!(
            c2.decision.as_ref().expect("decision 优先").low.as_deref(),
            Some("jingyuan/haiku-class")
        );
    }

    /// **TC-MAT-1-1**：`decision_ready()` 的判据——`decision` 段存在 **且**
    /// `model` 与 `low` trim 后都非空。
    ///
    /// 三个反例（缺段 / `model` 缺 / `low` 空白）都必须 false——`auto` 若在其中任一
    /// 情形下出现在候选面，用户选它就会得到「路由开着但装配期 fail-open 回落主力」
    /// 的静默失望（D2：fail-loud 拒绝，不半写）。
    #[test]
    fn t_mat_decision_ready_requires_model_and_low() {
        let with_seg = |seg: &str| -> Config {
            let json = GOLDEN.replace(
                "\"sessionDir\"",
                &format!("\"decision\": {seg},\"sessionDir\""),
            );
            Config::from_json(&json).expect("解析应成功（value 非法时才在校验层拒）")
        };

        // 正例：model + low 齐备（enabled=false 也算——「配好但关着」正是要能被 auto 打开的状态）。
        assert!(
            with_seg(r#"{"enabled": false, "model": "jingyuan/jev", "low": "jingyuan/m"}"#)
                .decision_ready(),
            "model+low 齐备（即使 enabled=false）⇒ 可选 auto"
        );
        assert!(
            with_seg(r#"{"enabled": true, "model": "jingyuan/jev", "low": "jingyuan/m"}"#)
                .decision_ready(),
            "enabled=true 且齐备 ⇒ 可选 auto"
        );

        // 反例①：缺 decision 段（零配置不变式）。
        assert!(
            !Config::from_json(GOLDEN).expect("parse").decision_ready(),
            "缺段 ⇒ false"
        );
        // 反例②：只有 low，没有 model。
        assert!(
            !with_seg(r#"{"enabled": true, "low": "jingyuan/m"}"#).decision_ready(),
            "缺 model ⇒ false（没有裁断模型就没有路由可开）"
        );
        // 反例③：low 是空白串 / 缺 model 是空白串。
        assert!(
            !with_seg(r#"{"enabled": true, "model": "jingyuan/jev", "low": "  "}"#)
                .decision_ready(),
            "low 空白 ⇒ false"
        );
        assert!(
            !with_seg(r#"{"enabled": true, "model": "  ", "low": "jingyuan/m"}"#).decision_ready(),
            "model 空白 ⇒ false"
        );
        // 反例④：model 与 low 都缺。
        assert!(
            !with_seg(r#"{"enabled": true}"#).decision_ready(),
            "都缺 ⇒ false"
        );
    }

    // ══ S3（#bg-governance）：bgTasks 段（缺省旁路 + 值域 fail-closed）══

    /// S3 验收：缺省 `bgTasks` ⇒ 两个上限都不设（守卫旁路，零配置零变化）。
    #[test]
    fn s3_bg_tasks_default_is_unlimited() {
        let c = Config::from_json(&GOLDEN).expect("黄金配置应可解析");
        c.validate().expect("缺省 bgTasks 必须合法");
        let limits = c.bg_tasks.limits();
        assert_eq!(limits.max_rss_mb, None, "缺省不设 RSS 上限");
        assert_eq!(limits.max_cpu_seconds, None, "缺省不设 CPU 上限");
        assert!(!limits.is_active(), "缺省 ⇒ 守卫完全旁路");
    }

    /// S3 验收：显式配置 ⇒ 正确折算（camelCase 键名逐字）。
    #[test]
    fn s3_bg_tasks_explicit_limits_mapped() {
        let json = GOLDEN.replace(
            "\"logging\":",
            "\"bgTasks\": {\"maxRssMb\": 2048, \"maxCpuSeconds\": 600}, \"logging\":",
        );
        let c = Config::from_json(&json).expect("解析应成功");
        c.validate().expect("正值必须合法");
        let limits = c.bg_tasks.limits();
        assert_eq!(limits.max_rss_mb, Some(2048));
        assert_eq!(limits.max_cpu_seconds, Some(600));
        assert!(limits.is_active());
    }

    /// S3 验收：负值与 0 一律 fail-closed，错误文案定位到字段路径。
    #[test]
    fn s3_bg_tasks_invalid_values_fail_closed() {
        for (body, field) in [
            ("{\"maxRssMb\": -1}", "bgTasks.maxRssMb"),
            ("{\"maxCpuSeconds\": -3}", "bgTasks.maxCpuSeconds"),
            ("{\"maxRssMb\": 0}", "bgTasks.maxRssMb"),
            ("{\"maxCpuSeconds\": 0}", "bgTasks.maxCpuSeconds"),
        ] {
            let json = GOLDEN.replace(
                "\"logging\":",
                &format!("\"bgTasks\": {body}, \"logging\":"),
            );
            let e = Config::from_json(&json)
                .expect("解析应成功（校验在 validate）")
                .validate()
                .expect_err("非法值必须拒");
            assert!(e.to_string().contains(field), "{field} 未定位：{e}");
        }
    }

    // ══ S3（longrun-stability）：`run` 段（父 Run 活性护栏）══

    /// S3 验收①-a：缺省 `run` 段 ⇒ `idleTimeoutSecs` 折算回 300（core 常量单源）。
    #[test]
    fn s3_run_idle_timeout_defaults_to_core_const() {
        let c = Config::from_json_validated(GOLDEN).expect("黄金配置");
        assert_eq!(c.run.idle_timeout_secs, None, "缺省不写键");
        assert_eq!(
            c.run.resolved_idle_timeout_secs(),
            soxbot_core::agent::IDLE_FAIL_SECS,
            "缺省必须等于 core 常量（数值单一真源）"
        );
        assert_eq!(c.run.resolved_idle_timeout_secs(), 300);
        // known_keys 与 schema 双登记（config set / 未知键告警的对照面）。
        assert!(
            Config::known_keys().contains_key("run"),
            "run 必须在 known_keys"
        );
        let schema = Config::json_schema();
        assert_eq!(
            schema["properties"]["run"]["properties"]["idleTimeoutSecs"]["type"], "integer",
            "schema 须登记 run.idleTimeoutSecs"
        );
    }

    /// S3 验收①-b：显式 `0` = 关闭 idle 判据（**合法**，不是非法值）。
    #[test]
    fn s3_run_idle_timeout_zero_disables() {
        for body in ["{\"idleTimeoutSecs\": 0}"] {
            let json = GOLDEN.replace("\"logging\":", &format!("\"run\": {body}, \"logging\":"));
            let c = Config::from_json_validated(&json).expect("0 必须合法（关闭语义）");
            assert_eq!(c.run.idle_timeout_secs, Some(0));
            assert_eq!(c.run.resolved_idle_timeout_secs(), 0, "0 = 关闭");
        }
        // 显式正值原样生效。
        let json = GOLDEN.replace(
            "\"logging\":",
            "\"run\": {\"idleTimeoutSecs\": 600}, \"logging\":",
        );
        let c = Config::from_json_validated(&json).expect("正值合法");
        assert_eq!(c.run.resolved_idle_timeout_secs(), 600);
    }

    /// S3 验收①-c：负值 fail-closed，错误文案定位到字段路径。
    #[test]
    fn s3_run_idle_timeout_negative_fails_closed() {
        for bad in ["-1", "-300"] {
            let json = GOLDEN.replace(
                "\"logging\":",
                &format!("\"run\": {{\"idleTimeoutSecs\": {bad}}}, \"logging\":"),
            );
            let e = Config::from_json(&json)
                .expect("解析应成功（校验在 validate）")
                .validate()
                .expect_err("负值必须拒");
            assert!(
                e.to_string().contains("run.idleTimeoutSecs"),
                "未定位字段：{e}"
            );
        }
    }

    // ══ S5（longrun-stability）：`approval.answerTimeoutMs`（单一键同源）══

    /// **S5 验收③-a**：`answerTimeoutMs` **在 `known_keys` 与 `json_schema` 里都登记了**。
    ///
    /// ★ **事实纠正（S5 施工中自查改口）**：我在 S5 方案里说过「未登记 ⇒ 业主配了会收到
    /// 「未知键」告警」，**这句对嵌套键不成立**。实际行为（已读码 + 既有测试钉死）：
    /// * `ConfigUnknownKey` 只遍历**顶层**键（`from_json_with_warnings`）⇒
    ///   嵌套未登记的键**静默容忍**、**不告警**；
    /// * 有测试钉死这一前向兼容口径：`unknown_keys_are_tolerated`
    ///   （`"approval": {"mode":"auto","futureKey":1}` 必须正常加载）。
    ///
    /// 那 `known_keys` 的嵌套部分到底服务于谁？——它是**三处消费面**的真源：
    /// ① `config_ops::set/get/list` 的点路径顶层校验（`known_keys().contains_key(head)`）；
    /// ② `tui_session::t178_settings_table_matches_schema` 的防漂移断言（设置面板的键
    ///    必须都能在 schema 里查到）；
    /// ③ `--print-config-schema` 的人读面（业主据此知道该键**合法存在**）。
    ///
    /// 因此本测试的**真实理由**是「让这个键在机器可读的合法键清单里可见」，
    /// 不是「防告警」——后者是我说错的那半句。
    #[test]
    fn s5_approval_answer_timeout_is_registered() {
        assert!(
            Config::known_keys()
                .get("approval")
                .and_then(|v| v.get("properties"))
                .and_then(|v| v.as_object())
                .is_some_and(|o| o.contains_key("answerTimeoutMs")),
            "approval.answerTimeoutMs 必须在 known_keys.properties（config ops / 设置面板 / schema 的真源）"
        );
        let schema = Config::json_schema();
        assert_eq!(
            schema["properties"]["approval"]["properties"]["answerTimeoutMs"]["type"], "integer",
            "schema 须登记 approval.answerTimeoutMs"
        );
        assert_eq!(
            schema["properties"]["approval"]["properties"]["answerTimeoutMs"]["minimum"], 1,
            "0 毫秒超时 = 秒拒（语义上应用缺省不超时）——schema 下限必须为 1"
        );
    }

    /// **S5 验收③-b**：缺省 = **不超时**（基线）；显式配置才生效。
    #[test]
    fn s5_approval_answer_timeout_default_is_no_timeout() {
        let c = Config::from_json_validated(GOLDEN).expect("黄金配置");
        assert_eq!(
            c.approval.answer_timeout_ms, None,
            "缺省必须是 None（不超时）——这是 TUI 与 daemon 的共同基线"
        );
        // 显式值原样生效。
        let json = GOLDEN.replace(
            "\"approval\": { \"mode\": \"auto\" }",
            "\"approval\": { \"mode\": \"auto\", \"answerTimeoutMs\": 30000 }",
        );
        let c2 = Config::from_json_validated(&json).expect("显式超时合法");
        assert_eq!(c2.approval.answer_timeout_ms, Some(30_000));
    }

    /// **S5 验收③-c**：`answerTimeoutMs: 0` fail-closed，错误定位到字段。
    ///
    /// 0ms 不是「等 0 毫秒」，而是「问了立刻拒」——那不是等待而是秒拒，
    /// 语义上应省略该键（= 不超时）。故拒绝并给出改法。
    #[test]
    fn s5_approval_answer_timeout_zero_fails_closed() {
        let json = GOLDEN.replace(
            "\"approval\": { \"mode\": \"auto\" }",
            "\"approval\": { \"mode\": \"auto\", \"answerTimeoutMs\": 0 }",
        );
        let e = Config::from_json(&json)
            .expect("解析应成功（校验在 validate）")
            .validate()
            .expect_err("0 必须拒");
        assert!(
            e.to_string().contains("approval.answerTimeoutMs"),
            "未定位字段：{e}"
        );
    }

    // ══ S4（longrun-stability）：`run.maxWallSecs`（墙钟总预算）══

    /// **S4 验收④**：`maxWallSecs` 缺省 = 0（关闭）⇒ 行为与现状一致（旁路基线）。
    #[test]
    fn s4_run_max_wall_secs_defaults_to_disabled() {
        let c = Config::from_json_validated(GOLDEN).expect("黄金配置");
        assert_eq!(c.run.max_wall_secs, None, "缺省不写键");
        assert_eq!(
            c.run.resolved_max_wall_secs(),
            0,
            "缺省 0 = 关闭（不砍正当长任务）"
        );
        let schema = Config::json_schema();
        assert_eq!(
            schema["properties"]["run"]["properties"]["maxWallSecs"]["type"], "integer",
            "schema 须登记 run.maxWallSecs"
        );
    }

    /// **S4 验收④-b**：显式值生效；负值 fail-closed 并定位字段。
    #[test]
    fn s4_run_max_wall_secs_positive_and_negative() {
        let json = GOLDEN.replace(
            "\"logging\":",
            "\"run\": {\"maxWallSecs\": 3600}, \"logging\":",
        );
        let c = Config::from_json_validated(&json).expect("正值合法");
        assert_eq!(c.run.resolved_max_wall_secs(), 3600);
        // 两键同段并存（`run` 段可同时配 idle 与 wall）。
        let json = GOLDEN.replace(
            "\"logging\":",
            "\"run\": {\"idleTimeoutSecs\": 120, \"maxWallSecs\": 900}, \"logging\":",
        );
        let c = Config::from_json_validated(&json).expect("两键并存合法");
        assert_eq!(c.run.resolved_idle_timeout_secs(), 120);
        assert_eq!(c.run.resolved_max_wall_secs(), 900);

        for bad in ["-1", "-60"] {
            let json = GOLDEN.replace(
                "\"logging\":",
                &format!("\"run\": {{\"maxWallSecs\": {bad}}}, \"logging\":"),
            );
            let e = Config::from_json(&json)
                .expect("解析应成功（校验在 validate）")
                .validate()
                .expect_err("负值必须拒");
            assert!(e.to_string().contains("run.maxWallSecs"), "未定位字段：{e}");
        }
    }

    // ══ #232 T7（AC-6）：`run.eventCapacity`（事件总线容量 / EventsResume 历史窗口）══

    /// **#232 T7 判据**：缺省 = `DEFAULT_EVENT_CAPACITY`；显式值生效；
    /// **0 / 负值 fail-closed**；known_keys 与 json_schema 都登记。
    ///
    /// 为什么 `0` 必须拒：容量 0 ⇒ 历史窗口恒空 ⇒ `EventsResume` 永远补不齐
    /// （ADR-136 §4 的边界会从「窗口滑过才补不齐」退化为「永远补不齐」）。
    #[test]
    fn t7_run_event_capacity_default_and_validation() {
        let c = Config::from_json_validated(GOLDEN).expect("黄金配置");
        assert_eq!(c.run.event_capacity, None, "缺省不写键");
        assert_eq!(
            c.run.resolved_event_capacity(),
            crate::dispatch::DEFAULT_EVENT_CAPACITY,
            "缺省 = 256"
        );
        // 登记面（known_keys + json_schema 双登记）。
        assert!(
            Config::known_keys()
                .get("run")
                .and_then(|v| v.get("properties"))
                .and_then(|p| p.get("eventCapacity"))
                .is_some(),
            "known_keys 须登记 run.eventCapacity"
        );
        assert_eq!(
            Config::json_schema()["properties"]["run"]["properties"]["eventCapacity"]["type"],
            "integer"
        );

        // 显式值生效（含同段并存）。
        let json = GOLDEN.replace(
            "\"logging\":",
            "\"run\": {\"idleTimeoutSecs\": 120, \"eventCapacity\": 1024}, \"logging\":",
        );
        let c = Config::from_json_validated(&json).expect("容量正整数合法");
        assert_eq!(c.run.resolved_event_capacity(), 1024);
        assert_eq!(c.run.resolved_idle_timeout_secs(), 120, "同段其他键不受影响");

        // 0 与负值都 fail-closed 并定位字段。
        for bad in ["0", "-1"] {
            let json = GOLDEN.replace(
                "\"logging\":",
                &format!("\"run\": {{\"eventCapacity\": {bad}}}, \"logging\":"),
            );
            let e = Config::from_json(&json)
                .expect("解析应成功（校验在 validate）")
                .validate()
                .expect_err("0/负值必须拒");
            assert!(e.to_string().contains("run.eventCapacity"), "未定位字段：{e}");
        }
    }

    /// **#232 T7（AC-6）**：`run.eventBackpressure`——缺省 `drop-oldest`；显式值生效；
    /// **非法值 fail-closed**；`parse`/`as_str` 互逆；known_keys + json_schema 双登记。
    ///
    /// 非恒真：同时断言「非法值**不会**被静默当缺省」——`validate` 必须拒，
    /// 而 `resolved_event_backpressure`（绕过 validate 时）回落缺省但不 panic。
    #[test]
    fn t7_run_event_backpressure_default_and_validation() {
        let c = Config::from_json_validated(GOLDEN).expect("黄金配置");
        assert_eq!(c.run.event_backpressure, None, "缺省不写键");
        assert_eq!(
            c.run.resolved_event_backpressure(),
            crate::dispatch::BackpressurePolicy::DropOldest,
            "缺省 = drop-oldest"
        );
        // 登记面双写。
        assert!(
            Config::known_keys()
                .get("run")
                .and_then(|v| v.get("properties"))
                .and_then(|p| p.get("eventBackpressure"))
                .is_some(),
            "known_keys 须登记 run.eventBackpressure"
        );
        assert_eq!(
            Config::json_schema()["properties"]["run"]["properties"]["eventBackpressure"]["type"],
            "string"
        );

        // 显式值生效（disconnect）。
        let json = GOLDEN.replace(
            "\"logging\":",
            "\"run\": {\"eventBackpressure\": \"disconnect\"}, \"logging\":",
        );
        let c = Config::from_json_validated(&json).expect("disconnect 合法");
        assert_eq!(
            c.run.resolved_event_backpressure(),
            crate::dispatch::BackpressurePolicy::Disconnect
        );

        // 大小写不敏感（配置面宽容读）+ 非法值 fail-closed 并定位字段。
        let json = GOLDEN.replace(
            "\"logging\":",
            "\"run\": {\"eventBackpressure\": \"Disconnect\"}, \"logging\":",
        );
        let c = Config::from_json_validated(&json).expect("大小写不敏感");
        assert_eq!(
            c.run.resolved_event_backpressure(),
            crate::dispatch::BackpressurePolicy::Disconnect
        );
        for bad in ["drop_all", "", "nope"] {
            let json = GOLDEN.replace(
                "\"logging\":",
                &format!("\"run\": {{\"eventBackpressure\": \"{bad}\"}}, \"logging\":"),
            );
            let e = Config::from_json(&json)
                .expect("解析应成功（校验在 validate）")
                .validate()
                .expect_err("非法策略名必须拒");
            assert!(
                e.to_string().contains("run.eventBackpressure"),
                "未定位字段：{e}"
            );
        }
    }

    /// **非恒真对照**：`parse` / `as_str` 互逆（否则「写下去再读回来」会漂）。
    #[test]
    fn t7_backpressure_parse_and_as_str_are_inverse() {
        use crate::dispatch::BackpressurePolicy as P;
        for p in [P::DropOldest, P::Disconnect] {
            assert_eq!(P::parse(p.as_str()), Some(p), "as_str → parse 必须回原值");
        }
        assert_eq!(P::parse("drop-oldest"), Some(P::DropOldest));
        assert_eq!(P::parse("disconnect"), Some(P::Disconnect));
        assert_eq!(P::parse("DROP-OLDEST"), Some(P::DropOldest), "大小写不敏感");
        assert_eq!(P::parse("drop_oldest"), Some(P::DropOldest), "下划线别名");
        assert_eq!(P::parse("nope"), None, "非法值必须 None（不静默回落）");
        assert_eq!(P::parse(""), None);
    }

    /// **非恒真对照**：`resolved_event_capacity` 不会把坏值静默当缺省——
    /// 若有人绕过 `validate` 直接构造 `Some(0)`，折算点是**缺省 256**（不是 0），
    /// 因为容量 0 会让历史窗口恒空。
    #[test]
    fn t7_resolved_event_capacity_never_returns_zero() {
        let mut cfg = Config::from_json_validated(GOLDEN).expect("黄金配置");
        cfg.run.event_capacity = Some(0);
        assert_eq!(
            cfg.run.resolved_event_capacity(),
            crate::dispatch::DEFAULT_EVENT_CAPACITY,
            "绕过 validate 的 0 也必须折算成缺省（不得产出 0 容量）"
        );
        cfg.run.event_capacity = Some(7);
        assert_eq!(cfg.run.resolved_event_capacity(), 7);
    }

    /// **评审 M-1**：`run.eventCapacity` 超上限 fail-closed（`validate` 拒、
    /// `resolved_*` 绕过 validate 时回落缺省、`with_backpressure` 钳制）——
    /// 三处收口同一 [`MAX_EVENT_CAPACITY`]，超大值不得触发预分配 OOM/panic。
    #[test]
    fn event_capacity_over_max_is_rejected_and_clamped() {
        let over = crate::dispatch::MAX_EVENT_CAPACITY as i64 + 1;
        let json = GOLDEN.replace(
            "\"logging\":",
            &format!("\"run\": {{\"eventCapacity\": {over}}}, \"logging\":"),
        );
        let e = Config::from_json(&json)
            .expect("解析应成功（校验在 validate）")
            .validate()
            .expect_err("超上限必须拒");
        assert!(e.to_string().contains("run.eventCapacity"), "未定位字段：{e}");

        let mut cfg = Config::from_json_validated(GOLDEN).expect("黄金配置");
        cfg.run.event_capacity = Some(over);
        assert_eq!(
            cfg.run.resolved_event_capacity(),
            crate::dispatch::DEFAULT_EVENT_CAPACITY,
            "绕过 validate 的超上限值也必须回落缺省"
        );

        let bus = crate::dispatch::EventBus::with_backpressure(over as usize, Default::default());
        let rx = bus.attach();
        drop(rx);
        assert_eq!(
            bus.capacity(),
            crate::dispatch::MAX_EVENT_CAPACITY,
            "with_backpressure 必须钳制到上限"
        );
    }

    /// **#232 AC-6 端到端**：从 `config.run.{eventCapacity,eventBackpressure}` 出来的两个值
    /// 直接喂给 `EventBus::with_backpressure`，验证**配置面真的能驱动总线行为**
    /// （ADR-139 §4 登记的那条边界：「`Disconnect` 在 daemon 路径的端到端行为未实测」）。
    ///
    /// 判据取**行为**而不是取字面量：容量 4 + `disconnect` ⇒ 慢消费者被摘除（`disconnect_count()==1`、
    /// `client_count()==1`）且健康客户端**全量**送达；反向对照：同容量 + `drop-oldest` ⇒
    /// **不**摘除（`disconnect_count()==0`）且 `dropped_events()>0`。
    #[tokio::test]
    async fn t7_config_drives_event_bus_backpressure_end_to_end() {
        use crate::dispatch::{BackpressurePolicy, EventBus};

        // ① Disconnect 路径：配置 → 总线 → 慢消费者被摘除。
        let json = GOLDEN.replace(
            "\"logging\":",
            "\"run\": {\"eventCapacity\": 4, \"eventBackpressure\": \"disconnect\"}, \"logging\":",
        );
        let c = Config::from_json_validated(&json).expect("配置合法");
        let bus = std::sync::Arc::new(EventBus::with_backpressure(
            c.run.resolved_event_capacity(),
            c.run.resolved_event_backpressure(),
        ));
        assert_eq!(
            c.run.resolved_event_backpressure(),
            BackpressurePolicy::Disconnect
        );
        let mut healthy = bus.attach();
        let slow = bus.attach();
        std::mem::forget(slow); // 从不消费
        let reader = tokio::spawn(async move {
            let mut n = 0usize;
            while healthy.recv().await.is_some() {
                n += 1;
            }
            n
        });
        for i in 0..9 {
            bus.publish_body(soxbot_protocol::v1::envelope::Body::RunStateChanged(
                soxbot_protocol::v1::RunStateChanged {
                    run_id: format!("run-{i}"),
                    status: soxbot_protocol::v1::RunStatus::Running as i32,
                    detail: String::new(),
                },
            ))
            .expect("发布");
            tokio::time::sleep(std::time::Duration::from_millis(2)).await;
        }
        assert_eq!(bus.disconnect_count(), 1, "慢消费者被摘除（Disconnect 生效）");
        assert_eq!(bus.client_count(), 1, "摘除后仅剩健康客户端");
        drop(bus);
        assert_eq!(reader.await.expect("reader"), 9, "健康客户端全量送达");

        // ② 反向对照：同容量 + drop-oldest ⇒ 不摘除，但丢弃计数可观测（>0）。
        let json = GOLDEN.replace(
            "\"logging\":",
            "\"run\": {\"eventCapacity\": 4, \"eventBackpressure\": \"drop-oldest\"}, \"logging\":",
        );
        let c = Config::from_json_validated(&json).expect("配置合法");
        let bus = EventBus::with_backpressure(
            c.run.resolved_event_capacity(),
            c.run.resolved_event_backpressure(),
        );
        let slow = bus.attach();
        std::mem::forget(slow);
        for i in 0..9 {
            bus.publish_body(soxbot_protocol::v1::envelope::Body::RunStateChanged(
                soxbot_protocol::v1::RunStateChanged {
                    run_id: format!("run-{i}"),
                    status: soxbot_protocol::v1::RunStatus::Running as i32,
                    detail: String::new(),
                },
            ))
            .expect("发布");
        }
        assert_eq!(bus.disconnect_count(), 0, "drop-oldest 不摘除消费者");
        assert!(
            bus.dropped_events() > 0,
            "drop-oldest ⇒ 丢弃计数必须可观测（实测 {}）",
            bus.dropped_events()
        );
    }
}
