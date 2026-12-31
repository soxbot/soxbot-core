//! codemode（Issue #192 / ADR-045）：QuickJS 沙箱代码执行工具（P1 最小形态）。
//!
//! # 安全模型（先于实现，务必先读）
//!
//! - **工具面**：`code` 不进 [`crate::tools::registry::TOOL_TABLE`]——沿 advisor/council/
//!   delegate 同款「动态条目 + 拦截臂」形态（D1① 先例：注册表字面量防线不被 C 依赖
//!   破坏；零配置下 `code` 不存在 ⇒ prompt 逐字节不变，AC-1）。`tools.codeTool` 配置
//!   存在时由 [`code_tool_def`] 产出 `ToolDef`，进可用集闸（`in_active_set` 同源过滤）。
//! - **嵌套执行 = 同一闸门**：脚本内 `tools.<name>(args)` 走 registry 同一执行面
//!   （mcp_ 前缀走桥接池）——审批闸门、角色策略、plan 围栏、沙箱、记账面与顶层
//!   **同一实例**（红线：审批不因沙箱豁免，AC-2/3）。
//! - **fail-closed**：沙箱只暴露 `tools`/`console` 两个入口；无 `process`/`require`/
//!   `os`（E2 负例同款钉板，AC-7）；超时经 QuickJS 中断处理器拒绝执行（AC-6）；
//!   输出超限截断（多字节安全，AC-4）。
//! - **无 tokio**：core 依赖白名单不含 tokio（Issue #4 §4.2）——沙箱为**同步**
//!   `Runtime`（spike 的 AsyncRuntime 桥不迁移）：嵌套工具本就同步分发
//!   （`registry::execute` 同步），同步模型语义等价；`await`/`Promise` 编排在 P1
//!   脚本面不可用是**登记偏差**（对照 ADR-045，并行编排交 P2）。
//!   超时/死循环由中断处理器 fail-closed 兜底（[`run_script`]）。
//!
//! # 脚本契约
//!
//! - 脚本体 = JS 程序体，包 IIFE 执行 ⇒ 支持顶层 `return`；
//! - `tools.<name>(argsObj)`：调用任意**已注册**工具（含 deferred 提升后与 `mcp_*`），
//!   返回工具文本；失败抛 JS 异常（可 try/catch，脚本可继续）；
//! - `console.log`：进宿主收集面，**不进**返回值（AC-5）；
//! - 返回值：字符串原样；非字符串 JSON 序列化；超 [`Options::max_output`] 截断 +
//!   标注（AC-4）。
//!
//! # 与 spike 的偏差（如实登记，对照 ADR-045）
//!
//! spike 用 AsyncRuntime 验证了 Promise 桥接与 allSettled 并行；P1 真实面 core 无
//! tokio，收敛为同步 Runtime。AC-1~7 均可在同步模型下达成（已逐条核对）。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rquickjs::{Context, Runtime};

use crate::tools::ToolOutput;
use crate::tools::error::{ToolError, ToolErrorCode, ToolErrorKind};

/// 工具名（wire 名；与 [`code_tool_def`] 同源）。
pub const CODE_TOOL_NAME: &str = "code";

/// 内存上限（字节）——防御脚本构造巨对象拖垮宿主。
const MEMORY_LIMIT: usize = 256 * 1024 * 1024;
/// JS 栈上限（字节）：QuickJS 用它拦截递归/深调用炸弹，fail-closed 为 RangeError。
const STACK_LIMIT: usize = 1024 * 1024;

/// 输出截断标注（`char` 计数 ⇒ 多字节安全）。
const TRUNCATE_PREFIX: &str = "…[truncated ";
const TRUNCATE_SUFFIX: &str = " chars]";

/// `code` 工具入参。
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct CodeParams {
    /// JS 脚本体（必填非空）。
    #[serde(default)]
    pub script: String,
    /// 逐调用覆盖（缺省取 [`CodeToolConfig`]）。
    #[serde(default)]
    pub options: Options,
}

/// `options` 面（JSON 形态对齐 pi `// @options`；camelCase wire 名）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Options {
    /// 输出上限（字符数；0/缺省 = 取配置缺省）。
    #[serde(default)]
    pub max_output: usize,
    /// 超时毫秒（0/缺省 = 取配置缺省）。
    #[serde(default)]
    pub timeout_ms: u64,
}

/// `codeTool` 配置（`tools.codeTool` 配置节点；未配置 ⇒ `code` 不存在）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeToolConfig {
    /// 输出上限（字符数）。
    pub max_output: usize,
    /// 超时（毫秒）。
    pub timeout_ms: u64,
}

impl Default for CodeToolConfig {
    fn default() -> Self {
        Self {
            max_output: 20_000,
            timeout_ms: 30_000,
        }
    }
}

impl CodeToolConfig {
    /// 从 `tools.codeTool` JSON 节点解析（fail-closed：非法值域 ⇒ 结构化错误）。
    ///
    /// 允许部分键（缺省补 [`Self::default`] 对应值）；`maxOutput=0` / `timeoutMs=0`
    /// 视为未配置（回落缺省，Issue 草案 §4.5）。
    pub fn from_json(v: &serde_json::Value) -> Result<Self, ToolError> {
        let d = Self::default();
        let Some(obj) = v.as_object() else {
            return Err(invalid_params("codeTool config must be an object"));
        };
        let mut max_output = d.max_output;
        let mut timeout_ms = d.timeout_ms;
        if let Some(x) = obj.get("maxOutput") {
            let n = x.as_u64().ok_or_else(|| {
                invalid_params("codeTool.maxOutput must be a non-negative integer")
            })?;
            if n > 0 {
                max_output = usize::try_from(n)
                    .map_err(|_| invalid_params("codeTool.maxOutput out of range"))?;
            }
        }
        if let Some(x) = obj.get("timeoutMs") {
            let n = x.as_u64().ok_or_else(|| {
                invalid_params("codeTool.timeoutMs must be a non-negative integer")
            })?;
            if n > 0 {
                timeout_ms = n;
            }
        }
        Ok(Self {
            max_output,
            timeout_ms,
        })
    }
}

/// `code` 工具定义（`tools.codeTool` 配置存在时由 agent 循环注入可用集；
/// **不进 TOOL_TABLE**——动态条目，零配置 ⇒ 工具不存在 ⇒ prompt 逐字节不变）。
#[must_use]
pub fn code_tool_def() -> crate::prompt::ToolDef {
    crate::prompt::ToolDef {
        name: CODE_TOOL_NAME.to_string(),
        description: "Execute a JavaScript program in a QuickJS sandbox and return only its final value. Inside the script, call any registered tool with `tools.<name>(argsObject)` — approvals, sandbox and journaling apply exactly as for top-level calls; tool errors are thrown as JS exceptions you can catch. `console.*` output does not enter the result. Only the script's `return` value (string, or JSON for other types) enters the context; oversized results are truncated with a marker. Set `options: {maxOutput, timeoutMs}` to override limits (defaults from codeTool config). Scripts run synchronously — no top-level await/Promise orchestration in P1.".to_string(),
        parameters_schema: serde_json::json!({
            "type": "object",
            "properties": {
                "script": { "type": "string", "description": "JavaScript program body; use `return` for the final value" },
                "options": {
                    "type": "object",
                    "properties": {
                        "maxOutput": { "type": "integer", "description": "max returned chars (default from codeTool config)" },
                        "timeoutMs": { "type": "integer", "description": "execution timeout in ms (default from codeTool config)" }
                    }
                }
            },
            "required": ["script"]
        }),
    }
}

/// 解析后的有效参数（options 缺省已折算）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolved {
    pub script: String,
    pub max_output: usize,
    pub timeout_ms: u64,
}

/// 参数解析（fail-closed：缺 script / 空 script / 非法 options ⇒ 结构化错误）。
pub fn parse_args(args: &serde_json::Value, cfg: &CodeToolConfig) -> Result<Resolved, ToolError> {
    let p: CodeParams = serde_json::from_value(args.clone())
        .map_err(|e| invalid_params(&format!("invalid params: {e}")))?;
    if p.script.trim().is_empty() {
        return Err(invalid_params("script must not be empty"));
    }
    Ok(Resolved {
        script: p.script,
        max_output: if p.options.max_output == 0 {
            cfg.max_output
        } else {
            p.options.max_output
        },
        timeout_ms: if p.options.timeout_ms == 0 {
            cfg.timeout_ms
        } else {
            p.options.timeout_ms
        },
    })
}

/// 工具执行闭包面（嵌套分发的唯一入口——由调用方用 registry 面构造）。
///
/// **owned 共享**（`Arc`，隐含 `'static`）。
///
/// 为什么必须 `'static`：QuickJS native 函数闭包的有效生命期 = Context 存活期，
/// rquickjs 编译器侧保守要求 `'static`（实测 `Ctx<'js>` 为 Invariant，借用闭包
/// 注册即 E0521——qjs-probe 复现判据）；workspace `forbid(unsafe_code)` ⇒ 无借用
/// 强转。故嵌套执行器由**调用方 owned 化**（runtime 把闸门/registry/沙箱/配置
/// move 进 `Arc`，闭包体内借用构造 `ToolContext`——闸门与 registry 与顶层**同一
/// 实例**）。★ 无 Send/Sync 约束（非 parallel feature）：沙箱单线程同步执行，
/// 闭包仅在注册线程被调。
pub type Executor =
    std::sync::Arc<dyn Fn(&str, &serde_json::Value) -> Result<ToolOutput, ToolError>>;

/// 脚本执行产物。
///
/// **不含 `console`**：`console.*` 是宿主侧收集面（AC-5：不进返回值）——收集在
/// `run_script` 内完成，只用于「不进结果」这一判据；把它搬进结构体再无人读，
/// 只是个死字段（#232 清理时删）。
struct ScriptOutcome {
    value: Option<String>,
}

/// 嵌套执行 seam：`code` 拦截臂消费的完整执行环境（**owned**）。
///
/// runtime 装配点构造：`registry` / `gate` / `sandbox` / 配置全部 move 进 Arc
/// （闸门与 registry 与顶层**同一实例**——嵌套调用走完全相同的审批/策略/围栏/
/// 沙箱/记账面，红线：审批不因沙箱豁免）。`run`/`bash_config` 等值字段复制。
/// **线程语义**：闭包只在注册线程（脚本执行线程）被调——无 Send/Sync 约束
/// （非 parallel feature 下 rquickjs 不要求；若未来开 parallel 需加约束）。
pub struct CodeSeam {
    /// `codeTool` 配置（maxOutput/timeoutMs 缺省）。
    pub config: CodeToolConfig,
    /// 嵌套工具分发器（owned；体内用自有依赖构造 `ToolContext` 并调 registry 面）。
    pub executor: Executor,
    /// AC-3 超时臂共享预算（PendingGate 消费）：`execute()` 每次按脚本 `timeoutMs`
    /// 写入（UNIX ms 绝对时刻，0 = 无预算——顶层交互语义不变）。见 [`DeadlineCell`]。
    pub deadline_ms: DeadlineCell,
}

/// 共享 deadline 槽（`Arc<AtomicU64>`；0 = 无预算）。
pub type DeadlineCell = std::sync::Arc<std::sync::atomic::AtomicU64>;

/// deadline 打包（UNIX ms 绝对时刻 = now + timeout；0 = 无预算哨兵）。
#[must_use]
pub fn pack_deadline(timeout_ms: u64) -> u64 {
    now_unix_ms().saturating_add(timeout_ms)
}

/// 当前 UNIX 毫秒（[`pack_deadline`] / `PendingGate` 预算扣减共用；时钟倒退时 0）。
#[must_use]
pub fn now_unix_ms() -> u64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

impl CodeSeam {
    /// 带 owned deadline 槽的构造（单一构造点——`DeadlineCell::default()` 即 0）。
    #[must_use]
    pub fn new(config: CodeToolConfig, executor: Executor) -> Self {
        Self {
            config,
            executor,
            deadline_ms: DeadlineCell::default(),
        }
    }
}

impl std::fmt::Debug for CodeSeam {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CodeSeam")
            .field("config", &self.config)
            .field("deadline_ms", &self.deadline_ms.load(Ordering::SeqCst))
            .finish_non_exhaustive()
    }
}

/// `code` 工具执行核（agent 循环拦截臂调用）。
pub fn execute(args: &serde_json::Value, seam: &CodeSeam) -> Result<ToolOutput, ToolError> {
    let resolved = parse_args(args, &seam.config)?;
    // AC-3 超时臂：脚本预算（timeoutMs）同时是**嵌套审批挂起**的兜底预算——
    // QuickJS 中断处理器只在 JS 指令簇间被询，嵌套调用阻塞在 native 侧（UI 应答）
    // 期间不被询 ⇒ 无此预算 hook 永不返回时脚本无限挂死。deadline 由
    // [`crate::tools::approval::PendingGate`] 消费（0 = 顶层无预算语义不变）。
    seam.deadline_ms
        .store(pack_deadline(resolved.timeout_ms), Ordering::SeqCst);
    let outcome = run_script(&resolved, &seam.executor)?;
    let raw = match outcome.value {
        Some(v) => v,
        None => String::new(),
    };
    let text = truncate_with_marker(&raw, resolved.max_output);
    Ok(ToolOutput::text(text))
}

/// 执行脚本（同步 QuickJS + 中断处理器超时兜底）。
///
/// # 中断模型
///
/// `Runtime::set_interrupt_handler` 在 QuickJS 指令簇间被询；到点返回 true ⇒ 正在
/// 执行的 JS 抛 `Error`（宿主侧识别为超时，AC-6 fail-closed）。嵌套工具侧的长阻塞
/// （如 bash 长命令）由工具自身超时面兜底，与本中断正交。
fn run_script(resolved: &Resolved, executor: &Executor) -> Result<ScriptOutcome, ToolError> {
    let deadline = Instant::now() + Duration::from_millis(resolved.timeout_ms);
    let hit_timeout = Arc::new(AtomicBool::new(false));

    let rt = Runtime::new().map_err(js_err)?;
    {
        let flag = hit_timeout.clone();
        rt.set_interrupt_handler(Some(Box::new(move || {
            if Instant::now() >= deadline {
                flag.store(true, Ordering::SeqCst);
                true // 中断：正在执行的 JS 立即抛错
            } else {
                false
            }
        })));
    }
    rt.set_memory_limit(MEMORY_LIMIT);
    // 显式栈上限：递归/深调用炸弹在 native 栈溢出（进程级段错误）之前由 QuickJS
    // RangeError fail-closed——比超时中断更早、更干净的失败形态（AC-6）。
    rt.set_max_stack_size(STACK_LIMIT);
    let ctx = Context::full(&rt).map_err(js_err)?;

    let console: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));

    // 执行结果经 std::cell::RefCell 传出（ctx.with 同步返回，无跨线程借用）。
    let out_value: std::cell::RefCell<Option<String>> = std::cell::RefCell::new(None);

    // ★ 实现提成泛型函数 `setup_and_run`（'js 显式绑定）：borrowed executor 捕获在
    //   Func 闭包内——IntoJsFunc 约束 'js（非 'static，rquickjs into_func.rs 判据），
    //   借用只在 ctx.with 栈帧内存活，结构上无逃逸。
    let run =
        ctx.with(|ctx| setup_and_run(ctx, resolved, executor, &console, &out_value, &hit_timeout));

    if let Err(_e) = run {
        // 超时中断优先归类（中断处理器置位 ⇒ CodeTimeout，fail-closed）。
        if hit_timeout.load(Ordering::SeqCst) {
            return Err(ToolError::new(
                ToolErrorCode::CodeTimeout,
                ToolErrorKind::CodeTimeout {
                    ms: resolved.timeout_ms.to_string(),
                },
            ));
        }
        // 否则取 JS 异常详情（message 原样透传——同 Foreign 边界）。
        let detail = ctx.with(|ctx| {
            let v = ctx.catch();
            v.clone()
                .into_string()
                .map(|s| s.to_string().unwrap_or_default())
                .unwrap_or_else(|| format!("{v:?}"))
        });
        return Err(ToolError::new(
            ToolErrorCode::CodeScriptFailed,
            ToolErrorKind::CodeScriptFailed { source: detail },
        ));
    }

    Ok(ScriptOutcome {
        value: out_value.into_inner(),
    })
}

/// 装配沙箱全局（console/tools 桥）并执行脚本（'js 绑定的泛型函数——见 run_script 注）。
fn setup_and_run<'js>(
    ctx: rquickjs::Ctx<'js>,
    resolved: &Resolved,
    executor: &Executor,
    console: &Arc<Mutex<Vec<String>>>,
    out_value: &std::cell::RefCell<Option<String>>,
    _hit_timeout: &Arc<AtomicBool>,
) -> Result<(), rquickjs::Error> {
    let globals = ctx.globals();

    // ① console（收集面，不进返回值——AC-5）。
    let sink = console.clone();
    let console_obj = rquickjs::Object::new(ctx.clone())?;
    console_obj.set(
        "log",
        rquickjs::function::Func::new(move |msg: String| {
            sink.lock().expect("console 锁").push(msg);
        }),
    )?;
    globals.set("console", console_obj)?;

    // ② tools 桥：分发闭包捕获 owned Executor（Arc clone ⇒ 'static ✓）。
    let executor_fn = executor.clone();
    let tools_obj = rquickjs::Object::new(ctx.clone())?;
    // dispatch(name, argsJson) → 文本或抛错。args 经 JSON 字符串跨桥（Value 不实现
    // IntoJs 的全形态；字符串面最稳，也天然规避 rquickjs 值转换的边界）。
    tools_obj.set(
        "dispatch",
        rquickjs::function::Func::new(
            move |name: String,
                  args_json: String|
                  -> std::result::Result<String, rquickjs::Error> {
                let args: serde_json::Value = serde_json::from_str(&args_json)
                    .unwrap_or(serde_json::Value::Object(serde_json::Map::new()));
                match executor_fn(&name, &args) {
                    Ok(out) => Ok(out.text),
                    Err(e) => Err(rquickjs::Error::FromJs {
                        from: "tool".into(),
                        to: "tools".into(),
                        message: Some(e.message_in(crate::i18n::Lang::Zh)),
                    }),
                }
            },
        ),
    )?;
    globals.set("tools", tools_obj)?;

    // ③ 执行：prepend `tools` 便捷代理（tools.<name>(args) ⇒ dispatch(name, JSON)）
    //    + 包 IIFE（支持顶层 return；无 await——P1 同步语义）。
    let wrapped = format!(
        "(function(){{\nconst tools = new Proxy(globalThis.tools, {{\n  get(t, p) {{\n    if (typeof p !== 'string' || p === 'dispatch') return t[p];\n    return (args) => t.dispatch(p, JSON.stringify(args ?? {{}}));\n  }}\n}});\n{}\n}})()",
        resolved.script
    );
    let v: rquickjs::Value = ctx.eval(wrapped)?;
    if !v.is_undefined() && !v.is_null() {
        let s = if let Some(st) = v.as_string() {
            st.to_string()?
        } else {
            match ctx.json_stringify(v.clone()) {
                Ok(Some(s)) => s.to_string()?,
                _ => "[unserializable]".to_string(),
            }
        };
        *out_value.borrow_mut() = Some(s);
    }
    Ok(())
}

/// 截断 + 标注（char 计数 ⇒ 多字节安全；未超限原样）。
#[must_use]
pub fn truncate_with_marker(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_string();
    }
    let kept: String = s.chars().take(max_chars).collect();
    let over = s.chars().count() - max_chars;
    format!("{kept}{TRUNCATE_PREFIX}{over}{TRUNCATE_SUFFIX}")
}

fn invalid_params(source: &str) -> ToolError {
    ToolError::new(
        ToolErrorCode::InvalidParams,
        ToolErrorKind::ParamsInvalid {
            tool: CODE_TOOL_NAME.to_string(),
            source: source.to_string(),
            shape: r#"{"script": "...", "options": {"maxOutput": n, "timeoutMs": n}}"#.to_string(),
        },
    )
}

/// rquickjs 错误 ⇒ 结构化 ToolError（JS 异常文本原样透传，同 Foreign 边界）。
fn js_err(e: rquickjs::Error) -> ToolError {
    ToolError::new(
        ToolErrorCode::CodeScriptFailed,
        ToolErrorKind::CodeScriptFailed {
            source: e.to_string(),
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 测试 seam：cfg + fake executor（不经 registry——单测面）。
    fn fake_seam(fail_on: &[&str]) -> CodeSeam {
        CodeSeam::new(CodeToolConfig::default(), fake_executor(fail_on))
    }

    /// 测试执行器：按名字查回固定输出/错误（不经 registry——单测面；owned Arc）。
    fn fake_executor(fail_on: &[&str]) -> Executor {
        let fail: Vec<String> = fail_on.iter().map(|s| s.to_string()).collect();
        std::sync::Arc::new(move |name: &str, _args: &serde_json::Value| {
            if fail.iter().any(|f| f == name) {
                return Err(ToolError::new(
                    ToolErrorCode::BashDenied,
                    ToolErrorKind::BashDenied {
                        reason: "denied by test".to_string(),
                    },
                ));
            }
            Ok(ToolOutput::text(format!("ran:{name}")))
        })
    }

    // ── 参数面 ─────────────────────────────────────────────────────────

    /// TC-CT3：options 缺省折算（0 = 取配置缺省）。
    #[test]
    fn tc_ct3_options_default_folding() {
        let cfg = CodeToolConfig {
            max_output: 500,
            timeout_ms: 4000,
        };
        let r = parse_args(&serde_json::json!({"script": "return 1"}), &cfg).expect("ok");
        assert_eq!(r.max_output, 500);
        assert_eq!(r.timeout_ms, 4000);
        let r2 = parse_args(
            &serde_json::json!({"script": "return 1", "options": {"maxOutput": 10, "timeoutMs": 99}}),
            &cfg,
        )
        .expect("ok");
        assert_eq!(r2.max_output, 10);
        assert_eq!(r2.timeout_ms, 99);
    }

    /// TC-CT3：空 script / 缺 script ⇒ fail-closed。
    #[test]
    fn tc_ct3_empty_script_fails() {
        let cfg = CodeToolConfig::default();
        assert!(parse_args(&serde_json::json!({"script": "  "}), &cfg).is_err());
        assert!(parse_args(&serde_json::json!({}), &cfg).is_err());
    }

    /// TC-CT3：codeTool 配置解析（非法值域 fail-closed；0 回落缺省）。
    #[test]
    fn tc_ct3_codetool_config_parsing() {
        let ok = CodeToolConfig::from_json(&serde_json::json!({"maxOutput": 100})).expect("ok");
        assert_eq!(ok.max_output, 100);
        assert_eq!(ok.timeout_ms, CodeToolConfig::default().timeout_ms);
        let zero = CodeToolConfig::from_json(&serde_json::json!({"maxOutput": 0})).expect("0=缺省");
        assert_eq!(zero.max_output, CodeToolConfig::default().max_output);
        assert!(CodeToolConfig::from_json(&serde_json::json!("x")).is_err());
        assert!(CodeToolConfig::from_json(&serde_json::json!({"maxOutput": "x"})).is_err());
    }

    // ── 执行面 ─────────────────────────────────────────────────────────

    /// TC-CT1：脚本 return 字符串 ⇒ 原样返回。
    #[test]
    fn tc_ct1_script_return_string() {
        let out = execute(
            &serde_json::json!({"script": "return 'hello ' + 42"}),
            &fake_seam(&[]),
        )
        .expect("ok");
        assert_eq!(out.text, "hello 42");
    }

    /// TC-CT1：嵌套工具调用 `tools.fs_read({...})` ⇒ 走 executor（同一闸门面的闭包）。
    #[test]
    fn tc_ct1_nested_tool_call_dispatches() {
        let out = execute(
            &serde_json::json!({"script": "const r = tools.fs_read({path: 'a'}); return r"}),
            &fake_seam(&[]),
        )
        .expect("ok");
        assert_eq!(out.text, "ran:fs_read");
    }

    /// TC-CT1：嵌套工具失败 ⇒ JS 异常可捕获、脚本继续（deny 可捕获语义）。
    #[test]
    fn tc_ct1_nested_tool_error_catchable() {
        let out = execute(
            &serde_json::json!(
                {"script": "let seen='none'; try { tools.bash({command:'x'}); } catch(e) { seen=String(e); } return seen + '|continued'"}
            ),
            &fake_seam(&["bash"]),
        )
        .expect("ok");
        assert!(out.text.contains("denied by test"), "got: {}", out.text);
        assert!(out.text.ends_with("|continued"));
    }

    /// TC-CT4：多次嵌套调用（executor 归还后可复用——非一次性）。
    #[test]
    fn tc_ct4_repeated_dispatch() {
        let out = execute(
            &serde_json::json!(
                {"script": "let a = tools.fs_list({}); let b = tools.fs_read({path:'b'}); return a + '/' + b"}
            ),
            &fake_seam(&[]),
        )
        .expect("ok");
        assert_eq!(out.text, "ran:fs_list/ran:fs_read");
    }

    /// TC-CT1：非字符串返回值 ⇒ JSON 序列化。
    #[test]
    fn tc_ct1_nonstring_return_serialized() {
        let out = execute(
            &serde_json::json!({"script": "return {a: 1, b: [2,3]}"}),
            &fake_seam(&[]),
        )
        .expect("ok");
        assert_eq!(out.text, r#"{"a":1,"b":[2,3]}"#);
    }

    /// TC-CT4：语法错 / 运行时异常 ⇒ CodeScriptFailed（异常文本透传）。
    #[test]
    fn tc_ct4_syntax_and_runtime_errors() {
        let e1 = execute(&serde_json::json!({"script": "return (("}), &fake_seam(&[]))
            .expect_err("语法错");
        assert_eq!(e1.code, ToolErrorCode::CodeScriptFailed);

        let e2 = execute(
            &serde_json::json!({"script": "throw new Error('boom-xyz')"}),
            &fake_seam(&[]),
        )
        .expect_err("运行时异常");
        assert_eq!(e2.code, ToolErrorCode::CodeScriptFailed);
        assert!(e2.to_string().contains("boom-xyz"), "异常文本透传");
    }

    /// TC-CT4：死循环 ⇒ 中断处理器 fail-closed（CodeTimeout）。
    #[test]
    fn tc_ct4_infinite_loop_times_out() {
        let seam = CodeSeam::new(
            CodeToolConfig {
                max_output: 100,
                timeout_ms: 200,
            },
            fake_executor(&[]),
        );
        let e =
            execute(&serde_json::json!({"script": "while(true){}"}), &seam).expect_err("必须超时");
        assert_eq!(e.code, ToolErrorCode::CodeTimeout);
    }

    /// TC-CT4：逃逸负例矩阵（E2 同款——无 process/require/os/Deno；原型链无泄漏）。
    #[test]
    fn tc_ct4_escape_probes() {
        let out = execute(
            &serde_json::json!(
                {"script": "return JSON.stringify({p: typeof process, r: typeof require, o: typeof os, d: typeof Deno, pl: typeof Object.getPrototypeOf(globalThis).tools})"}
            ),
            &fake_seam(&[]),
        )
        .expect("ok");
        let v: serde_json::Value = serde_json::from_str(&out.text).expect("json");
        for k in ["p", "r", "o", "d", "pl"] {
            assert_eq!(v[k], "undefined", "escape probe {k} must be undefined");
        }
    }

    /// TC-CT3：输出截断（char 计数 ⇒ 多字节安全）。
    #[test]
    fn tc_ct3_truncate_marker_multibyte() {
        let t = truncate_with_marker(&"你".repeat(100), 50);
        assert!(t.contains("…[truncated 50 chars]"), "got: {t}");
        assert!(t.starts_with('你'));
        assert!(t.chars().count() <= 50 + TRUNCATE_PREFIX.len() + 2 + TRUNCATE_SUFFIX.len());
        // 未超限原样。
        assert_eq!(truncate_with_marker("abc", 10), "abc");
    }

    /// TC-CT3：超限截断走执行核（maxOutput 逐调用覆盖）。
    #[test]
    fn tc_ct3_max_output_override() {
        let out = execute(
            &serde_json::json!({"script": "return 'x'.repeat(1000)", "options": {"maxOutput": 100}}),
            &fake_seam(&[]),
        )
        .expect("ok");
        assert!(
            out.text.contains("…[truncated 900 chars]"),
            "got: {}",
            out.text
        );
    }

    /// TC-CT3：console 不进返回值（AC-5；收集面在宿主侧——返回值无 console 内容）。
    #[test]
    fn tc_ct3_console_not_in_result() {
        let out = execute(
            &serde_json::json!(
                {"script": "console.log('SHOULD-NOT-APPEAR'); return 'clean'"}
            ),
            &fake_seam(&[]),
        )
        .expect("ok");
        assert_eq!(out.text, "clean");
    }

    /// 工具定义形状（name/schema required）。
    #[test]
    fn tool_def_shape() {
        let d = code_tool_def();
        assert_eq!(d.name, "code");
        assert_eq!(d.parameters_schema["required"][0], "script");
    }

    // ── TC-CT4 补齐：资源防线与 drop 卫生 ─────────────────────────────
    fn test_seam() -> CodeSeam {
        CodeSeam::new(
            CodeToolConfig::default(),
            Arc::new(|name: &str, args: &serde_json::Value| {
                Ok(ToolOutput::text(format!("ran:{name}:{args}")))
            }),
        )
    }

    /// TC-CT4：递归炸弹 ⇒ 栈上限 fail-closed（RangeError 归类 CodeScriptFailed，
    /// 先于超时中断触发——进程不段错误）。
    #[test]
    fn tc_ct4_recursion_bomb_stack_limit() {
        let script = "function f(){ return f() + 1 } return f()";
        let args = serde_json::json!({"script": script, "options": {"timeoutMs": 3000}});
        let seam = test_seam();
        let err = execute(&args, &seam).expect_err("must fail");
        assert_eq!(err.code, ToolErrorCode::CodeScriptFailed, "got: {err}");
        assert!(
            !matches!(err.message, ToolErrorKind::CodeTimeout { .. }),
            "栈上限应先于超时触发"
        );
    }

    /// TC-CT4：内存炸弹 ⇒ memory limit fail-closed（归类 CodeScriptFailed，
    /// 无 panic、无宿主资源泄漏路径）。
    #[test]
    fn tc_ct4_memory_bomb_fails_closed() {
        // 256MB 上限内构造大字符串拼接——分配超出即 fail-closed。
        let script = "let a = 'x'; for (let i = 0; i < 30; i++) a = a + a; return a.length";
        let args = serde_json::json!({"script": script, "options": {"timeoutMs": 5000}});
        // 断言不 panic 且返回 Err（内存上限触发）——具体形态随 QuickJS 分配器实现，
        // 允许 CodeScriptFailed 或 CodeTimeout（分配慢时被中断），但绝不 panic/挂死。
        let seam = test_seam();
        let r = execute(&args, &seam);
        assert!(r.is_err(), "memory bomb must fail-closed");
        if let Err(e) = r {
            assert!(
                matches!(
                    e.message,
                    ToolErrorKind::CodeScriptFailed { .. } | ToolErrorKind::CodeTimeout { .. }
                ),
                "got: {e}"
            );
        }
    }

    /// TC-CT4：drop 卫生——超时失败后的后继调用状态新鲜（每次调用新建 Runtime
    /// 即弃的结构性保证 + 黑盒等价断言：失败不污染后继执行）。
    #[test]
    fn tc_ct4_state_fresh_after_timeout() {
        let dead = serde_json::json!({"script": "while(true){}", "options": {"timeoutMs": 50}});
        let seam = test_seam();
        assert!(execute(&dead, &seam).is_err());
        // 后继调用一切正常——无残留状态/泄漏影响。
        let ok = serde_json::json!({"script": "return 1 + 1"});
        let out = execute(&ok, &seam).expect("post-timeout call must work");
        assert_eq!(out.text, "2");
    }

    /// TC-CT4：异常路径后 console/桥面不残留（连续 3 次失败后正常调用仍干净）。
    #[test]
    fn tc_ct4_state_fresh_after_failures() {
        let seam = test_seam();
        for _ in 0..3 {
            let bad = serde_json::json!({"script": "throw new Error('x')"});
            assert!(execute(&bad, &seam).is_err());
        }
        let ok = serde_json::json!({"script": "console.log('noise'); return 'fresh'"});
        let out = execute(&ok, &seam).expect("must work");
        assert_eq!(out.text, "fresh");
    }
}
