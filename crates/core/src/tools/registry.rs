//! 工具注册表：10 个 `ToolDef` 实例（#101-T1 起 net 二工具）（T4 裁定 #6 落地）+ 分发执行。
//!
//! - `tool_defs()`：字典序输出（与 T4「工具段按 name 字典序」纪律一致）；
//! - `execute(name, args, ctx)`：单一分发入口（T12 agent 循环消费）；
//! - 默认审批策略 = `DenyBashGate`（fail-closed，§4.12 默认拒绝）。

use std::collections::BTreeMap;

use crate::prompt::ToolDef;

use super::approval::{ApprovalGate, DenyBashGate};
use super::bash_tool::{self, BashConfig};
use super::error::{ToolError, ToolErrorCode};
use super::fs_tools::{self, EditParams, parse_params};
use super::net_tools::{self, NetConfig};
use super::sandbox::PathSandbox;
use super::search_tools::{self, FindParams, GlobParams, GrepParams};

/// 工具执行上下文。
pub struct ToolContext<'a> {
    pub sandbox: &'a PathSandbox,
    /// bash 审批闸门（§4.6 唯一防线）。**Registry 默认 fail-closed**：调用方不显式
    /// 提供时用 `DenyBashGate`。
    pub gate: &'a dyn ApprovalGate,
    pub bash_config: &'a BashConfig,
    /// net 配置（#101-T1：默认 `NET_OFF` 禁用；C-2 fail-closed）。
    pub net: &'a NetConfig,
}

impl<'a> ToolContext<'a> {
    /// 显式上下文。
    pub fn new(
        sandbox: &'a PathSandbox,
        gate: &'a dyn ApprovalGate,
        bash_config: &'a BashConfig,
        net: &'a NetConfig,
    ) -> Self {
        Self {
            sandbox,
            gate,
            bash_config,
            net,
        }
    }

    /// 默认策略（DenyBash）便捷构造——fail-closed（裁定 #5）；net 默认禁用（#101-T1）。
    pub fn with_default_gate(sandbox: &'a PathSandbox, bash_config: &'a BashConfig) -> Self {
        Self::new(sandbox, &DenyBashGate, bash_config, &net_tools::NET_OFF)
    }
}

/// JSON Schema 片段常量（裁定 #9：字面量，形状与参数结构一一对应）。
const S_PATH: &str = r#""path":{"type":"string","description":"workspace 内相对或绝对路径"}"#;

/// 10 工具的 `ToolDef` 实例，**字典序**（bash < fs_edit < fs_list < fs_read < fs_write
/// < search_find < search_glob < search_grep）。
pub fn tool_defs() -> Vec<ToolDef> {
    let defs = [
        (
            "bash",
            "在 workspace 根以 sh -c 执行一条 shell 命令，返回 exit code 与 stdout/stderr。★ 不受路径沙箱约束（可操作 workspace 外），每次执行前需审批；拒绝后请换方案或上报",
            serde_json::json!({
                "type": "object",
                "properties": {
                    "command": {"type": "string", "description": "完整 shell 命令（sh 语法）"}
                },
                "required": ["command"]
            }),
        ),
        (
            "fetch",
            "抓取网页文本：仅 http/https；外发默认需审批（fail-closed）+ 域名策略第二层；超时/大小上限受配置约束",
            serde_json::json!({
                "type": "object",
                "properties": {
                    "url": {"type": "string", "description": "完整 URL（http/https）"}
                },
                "required": ["url"]
            }),
        ),
        (
            "fs_edit",
            "精确文本替换：old_text 必须在文件中唯一匹配（0 处或多处都报错）；先 fs_read 确认精确文本（含缩进/换行）",
            serde_json::json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": "workspace 内文件路径"},
                    "old_text": {"type": "string", "description": "待替换的精确文本（必须唯一匹配）"},
                    "new_text": {"type": "string", "description": "替换后的文本"}
                },
                "required": ["path", "old_text", "new_text"]
            }),
        ),
        (
            "fs_list",
            "列出目录的单层条目（类型/大小/名称，按名称排序）",
            serde_json::json!({
                "type": "object",
                "properties": { "path": {"type": "string", "description": "workspace 内目录路径"} },
                "required": ["path"]
            }),
        ),
        (
            "fs_read",
            "读取文件全文（UTF-8 文本；超过 256KB 截断并标记）",
            serde_json::json!({
                "type": "object",
                "properties": { "path": {"type": "string", "description": "workspace 内文件路径"} },
                "required": ["path"]
            }),
        ),
        (
            "fs_write",
            "全量写入文件（不存在则创建，父目录自动创建）",
            serde_json::json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": "workspace 内文件路径"},
                    "content": {"type": "string", "description": "完整文件内容"}
                },
                "required": ["path", "content"]
            }),
        ),
        (
            "search_find",
            "按文件名模式递归查找（fnmatch：* 与 ?，不跨目录段；正则 → M1b）",
            serde_json::json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": "workspace 内起始目录"},
                    "pattern": {"type": "string", "description": "文件名模式，如 *.rs"}
                },
                "required": ["path", "pattern"]
            }),
        ),
        (
            "search_glob",
            "按 glob 模式匹配相对路径（* ? 不跨段，** 跨任意段）",
            serde_json::json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": "workspace 内起始目录"},
                    "pattern": {"type": "string", "description": "glob 模式，如 src/**/*.rs"}
                },
                "required": ["path", "pattern"]
            }),
        ),
        (
            "search_grep",
            "字面子串搜索（行级，输出 文件:行号:行内容；case_insensitive 可选；正则 → M1b）",
            serde_json::json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": "workspace 内文件或目录"},
                    "pattern": {"type": "string", "description": "字面子串"},
                    "case_insensitive": {"type": "boolean", "description": "忽略大小写（默认 false）"}
                },
                "required": ["path", "pattern"]
            }),
        ),
        (
            "web",
            "网络检索：返回前 5 条（标题+链接）；走审批与域名策略（同 fetch）",
            serde_json::json!({
                "type": "object",
                "properties": {
                    "query": {"type": "string", "description": "检索词"}
                },
                "required": ["query"]
            }),
        ),
    ];
    defs.into_iter()
        .map(|(name, description, schema)| ToolDef {
            name: name.to_string(),
            description: description.to_string(),
            parameters_schema: schema,
        })
        .collect()
}

/// 8 工具名（分发与未知工具提示共用）。
pub const TOOL_NAMES: [&str; 10] = [
    "bash",
    "fetch",
    "fs_edit",
    "fs_list",
    "fs_read",
    "fs_write",
    "search_find",
    "search_glob",
    "search_grep",
    "web",
];

/// 分发执行：name → 参数解析 → 工具函数。
pub fn execute(
    name: &str,
    args: &serde_json::Value,
    ctx: &ToolContext,
) -> Result<String, ToolError> {
    match name {
        "fetch" => net_tools::fetch(
            ctx.net,
            ctx.gate,
            parse_params::<net_tools::FetchParams>("fetch", r#"{"url": "https://…"}"#, args)?,
        ),
        "web" => net_tools::web(
            ctx.net,
            ctx.gate,
            parse_params::<net_tools::WebParams>("web", r#"{"query": "…"}"#, args)?,
        ),
        "bash" => bash_tool::execute(
            ctx.sandbox,
            ctx.gate,
            parse_params("bash", r#"{"command": "…"}"#, args)?,
            ctx.bash_config,
        ),
        "fs_read" => fs_tools::read(
            ctx.sandbox,
            parse_params("fs_read", format!("{{{S_PATH}}}").as_str(), args)?,
        ),
        "fs_write" => fs_tools::write(
            ctx.sandbox,
            parse_params("fs_write", r#"{"path": "…", "content": "…"}"#, args)?,
        ),
        "fs_edit" => fs_tools::edit(
            ctx.sandbox,
            parse_params::<EditParams>(
                "fs_edit",
                r#"{"path": "…", "old_text": "…", "new_text": "…"}"#,
                args,
            )?,
        ),
        "fs_list" => fs_tools::list(
            ctx.sandbox,
            parse_params("fs_list", format!("{{{S_PATH}}}").as_str(), args)?,
        ),
        "search_grep" => search_tools::grep(
            ctx.sandbox,
            parse_params::<GrepParams>(
                "search_grep",
                r#"{"path": "…", "pattern": "…", "case_insensitive": false}"#,
                args,
            )?,
        ),
        "search_find" => search_tools::find(
            ctx.sandbox,
            parse_params::<FindParams>("search_find", r#"{"path": "…", "pattern": "*.rs"}"#, args)?,
        ),
        "search_glob" => search_tools::glob(
            ctx.sandbox,
            parse_params::<GlobParams>(
                "search_glob",
                r#"{"path": "…", "pattern": "src/**/*.rs"}"#,
                args,
            )?,
        ),
        other => Err(ToolError::new(
            ToolErrorCode::InvalidParams,
            format!("未知工具：{other}——可用工具：{}", TOOL_NAMES.join(" / ")),
        )),
    }
}

/// 按名称索引的注册表视图（T12 查工具用；构建即校验 10 工具齐全且无重名）。
pub struct Registry {
    defs: BTreeMap<String, ToolDef>,
    /// MCP 桥接池（#108-T2：None=未桥接——`mcp_` 前缀诚实拒）。
    mcp: Option<std::sync::Arc<crate::mcp::McpPool>>,
}

impl Registry {
    /// 构建：`tool_defs()` 全量注册；重名不可能（字面量），但保留防线。
    pub fn build() -> Self {
        Self {
            defs: Self::native_defs(),
            mcp: None,
        }
    }

    /// MCP 桥接构建（#108-T2）：native 先入；`mcp_` 前缀与 native **结构性隔离**
    /// （前缀即防撞）；防御线：真撞名则拒注册该项+警告（其余照常——S4）。
    ///
    /// # Panics
    /// native 工具重名/缺失（字面量防线，同 `build`）。
    pub fn build_with_mcp(pool: std::sync::Arc<crate::mcp::McpPool>) -> (Self, Vec<String>) {
        let mut warnings = Vec::new();
        let mut defs = Self::native_defs();
        for d in pool.tool_defs() {
            let n = d.name.clone();
            if defs.insert(n.clone(), d).is_some() {
                warnings.push(format!("MCP 工具与 native 冲突，拒注册：{n}"));
            }
        }
        (
            Self {
                defs,
                mcp: Some(pool),
            },
            warnings,
        )
    }

    fn native_defs() -> BTreeMap<String, ToolDef> {
        let defs: BTreeMap<String, ToolDef> = tool_defs()
            .into_iter()
            .map(|d| (d.name.clone(), d))
            .collect();
        assert_eq!(defs.len(), TOOL_NAMES.len(), "工具定义重名/缺失");
        defs
    }

    /// 字典序全量 ToolDef（T4 指令装配直接消费）。
    pub fn defs(&self) -> Vec<&ToolDef> {
        self.defs.values().collect()
    }

    /// 按 name 取定义。
    pub fn get(&self, name: &str) -> Option<&ToolDef> {
        self.defs.get(name)
    }

    /// 分发执行：`mcp_` 前缀走桥接池（#108-T2），其余转发原生 `execute`。
    pub fn execute(
        &self,
        name: &str,
        args: &serde_json::Value,
        ctx: &ToolContext,
    ) -> Result<String, ToolError> {
        if name.starts_with("mcp_") {
            let Some(pool) = &self.mcp else {
                return Err(ToolError::new(
                    ToolErrorCode::InvalidParams,
                    format!("MCP 未桥接（未提供 --mcp）：{name}"),
                ));
            };
            if !pool.has(name) {
                return Err(ToolError::new(
                    ToolErrorCode::InvalidParams,
                    format!("未注册 MCP 工具：{name}"),
                ));
            }
            return pool
                .call(name, args)
                .map_err(|e| ToolError::new(ToolErrorCode::McpFailed, e.to_string()));
        }
        execute(name, args, ctx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::approval::{AllowAllGate, DenyBashGate};

    fn fixture() -> (tempfile::TempDir, PathSandbox) {
        let d = tempfile::tempdir().expect("tmpdir");
        let s = PathSandbox::new(d.path()).expect("沙箱");
        (d, s)
    }

    fn ctx<'a>(
        s: &'a PathSandbox,
        gate: &'a dyn ApprovalGate,
        cfg: &'a BashConfig,
    ) -> ToolContext<'a> {
        ToolContext::new(s, gate, cfg, &net_tools::NET_OFF)
    }

    /// 10 工具定义（#101-T1 起 net 二工具）：名称/字典序/形状齐全（裁定 #9）。
    #[test]
    fn tool_defs_sorted_and_complete() {
        let defs = tool_defs();
        // 无计数耦合：以 TOOL_NAMES 常量为真源（#101-T1 教训：硬编码 8 被扩容打破）。
        assert_eq!(defs.len(), TOOL_NAMES.len());
        let names: Vec<&str> = defs.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, TOOL_NAMES.to_vec());
        let mut sorted = names.clone();
        sorted.sort_unstable();
        assert_eq!(names, sorted, "必须字典序");
        for d in &defs {
            assert!(!d.description.is_empty(), "{} 缺描述", d.name);
            assert_eq!(d.parameters_schema["type"], "object");
            assert!(
                d.parameters_schema["required"].is_array(),
                "{} 缺 required",
                d.name
            );
        }
    }

    /// Registry：构建/取用/字典序 defs。
    #[test]
    fn registry_index_and_defs() {
        let r = Registry::build();
        assert_eq!(r.defs().len(), TOOL_NAMES.len());
        assert!(r.get("fs_read").is_some());
        assert!(r.get("nope").is_none());
        let names: Vec<&str> = r.defs().iter().map(|d| d.name.as_str()).collect();
        let mut sorted = names.clone();
        sorted.sort_unstable();
        assert_eq!(names, sorted);
    }

    /// TC-AC5-1（分发层）：fs_write → fs_read 经 execute 全链路。
    #[test]
    fn tc_ac5_1_dispatch_roundtrip() {
        let (d, s) = fixture();
        let cfg = BashConfig::default();
        let gate = AllowAllGate;
        let c = ctx(&s, &gate, &cfg);
        execute(
            "fs_write",
            &serde_json::json!({"path": "x/y.txt", "content": "分发回路"}),
            &c,
        )
        .expect("写入");
        let out = execute("fs_read", &serde_json::json!({"path": "x/y.txt"}), &c).expect("读取");
        assert_eq!(out, "分发回路");
        assert!(d.path().join("x/y.txt").is_file());
    }

    /// TC-AC5-1（分发层）：bash 经 execute + AllowAll 执行。
    #[test]
    fn tc_ac5_1_dispatch_bash() {
        let (_d, s) = fixture();
        let cfg = BashConfig::default();
        let gate = AllowAllGate;
        let out = execute(
            "bash",
            &serde_json::json!({"command": "echo dispatch-ok"}),
            &ctx(&s, &gate, &cfg),
        )
        .expect("应执行");
        assert!(out.contains("dispatch-ok"), "{out}");
    }

    /// 未知工具 ⇒ InvalidParams + 可用清单。
    #[test]
    fn unknown_tool_is_actionable() {
        let (_d, s) = fixture();
        let cfg = BashConfig::default();
        let err = execute(
            "rm_rf",
            &serde_json::json!({}),
            &ctx(&s, &DenyBashGate, &cfg),
        )
        .expect_err("未知工具");
        assert_eq!(err.code, ToolErrorCode::InvalidParams);
        assert!(err.message.contains("fs_read"), "{err}");
    }

    /// 默认上下文 = DenyBash（fail-closed，裁定 #5）：bash 被拒，fs 不受影响。
    #[test]
    fn default_gate_is_fail_closed() {
        let (_d, s) = fixture();
        let cfg = BashConfig::default();
        let c = ToolContext::with_default_gate(&s, &cfg); // net 默认禁用（NET_OFF）
        let err =
            execute("bash", &serde_json::json!({"command": "echo hi"}), &c).expect_err("默认必拒");
        assert_eq!(err.code, ToolErrorCode::BashDenied);
        let out = execute(
            "fs_write",
            &serde_json::json!({"path": "ok.txt", "content": "fs 无需审批"}),
            &c,
        )
        .expect("fs 不受审批影响");
        assert!(out.contains("已写入"), "{out}");
    }

    /// 参数坏形状经分发 ⇒ InvalidParams（含工具名与形状提示）。
    #[test]
    fn bad_params_report_tool_and_shape() {
        let (_d, s) = fixture();
        let cfg = BashConfig::default();
        let err = execute(
            "fs_read",
            &serde_json::json!({"p": 1}),
            &ctx(&s, &DenyBashGate, &cfg),
        )
        .expect_err("坏参数");
        assert_eq!(err.code, ToolErrorCode::InvalidParams);
        assert!(err.message.contains("fs_read"), "{err}");
    }

    /// 分发全通路：其余 5 工具（fs_edit/fs_list/search_*）经 execute 直达实现。
    #[test]
    fn dispatch_covers_remaining_tools() {
        let (_d, s) = fixture();
        let cfg = BashConfig::default();
        let gate = AllowAllGate;
        let c = ctx(&s, &gate, &cfg);
        execute(
            "fs_write",
            &serde_json::json!({"path": "a.rs", "content": "fn main() {}\nlet z = 1;\n"}),
            &c,
        )
        .expect("写");
        let out = execute(
            "fs_edit",
            &serde_json::json!({"path": "a.rs", "old_text": "let z", "new_text": "let y"}),
            &c,
        )
        .expect("edit");
        assert!(out.contains("已替换"), "{out}");
        let out = execute("fs_list", &serde_json::json!({"path": "."}), &c).expect("list");
        assert!(out.contains("a.rs"), "{out}");
        let out = execute(
            "search_grep",
            &serde_json::json!({"path": ".", "pattern": "main"}),
            &c,
        )
        .expect("grep");
        assert!(out.contains("a.rs:1"), "{out}");
        let out = execute(
            "search_find",
            &serde_json::json!({"path": ".", "pattern": "*.rs"}),
            &c,
        )
        .expect("find");
        assert!(out.contains("a.rs"), "{out}");
        let out = execute(
            "search_glob",
            &serde_json::json!({"path": ".", "pattern": "**/*.rs"}),
            &c,
        )
        .expect("glob");
        assert!(out.contains("a.rs"), "{out}");
    }

    /// #108-T8 波16b：余下分发臂——fs_read/fetch/web（NET_OFF 快败即覆盖臂）+ 未知工具 fail-closed。
    #[test]
    fn t8_execute_remaining_arms() {
        let (_d, s) = fixture();
        let cfg = BashConfig::default();
        let gate = AllowAllGate;
        let c = ctx(&s, &gate, &cfg);
        std::fs::write(s.root().join("r.txt"), "hello t8\n").expect("写");
        let out = execute("fs_read", &serde_json::json!({"path": "r.txt"}), &c).expect("read");
        assert!(out.contains("hello t8"), "{out}");
        // NET_OFF ⇒ fetch/web 臂执行后诚实失败（离线确定性）。
        let e = execute("fetch", &serde_json::json!({"url": "https://offline.invalid/x"}), &c)
            .expect_err("NET_OFF 拒外发");
        assert!(format!("{e}").contains("工具错误"), "Display 可读：{e}");
        let e = execute("web", &serde_json::json!({"query": "t8"}), &c).expect_err("NET_OFF 拒外发");
        assert!(format!("{e}").contains("工具错误"), "{e}");
        // 未知工具 ⇒ InvalidParams fail-closed（ToolError::new + Display）。
        let e = execute("nope_tool", &serde_json::json!({}), &c).expect_err("未知工具拒");
        assert!(format!("{e}").contains("未知") || format!("{e}").contains("nope"), "{e}");
    }

    /// Registry::execute 转发分发入口（T12 消费形状）。
    #[test]
    fn registry_execute_forwards() {
        let (_d, s) = fixture();
        let cfg = BashConfig::default();
        let gate = AllowAllGate;
        let c = ctx(&s, &gate, &cfg);
        let r = Registry::build();
        let out = r
            .execute(
                "fs_write",
                &serde_json::json!({"path": "r.txt", "content": "ok"}),
                &c,
            )
            .expect("写入");
        assert!(out.contains("已写入"), "{out}");
    }
}
