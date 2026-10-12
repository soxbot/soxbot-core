//! MCP（Model Context Protocol）client——stdio transport · JSON-RPC 2.0 行协议（#108 批C）。
//!
//! - **S3 业主裁定范围**：仅 client + stdio transport + tools 桥接；resources/prompts/sampling
//!   与远程 transport 登记后期，本模块不涉。
//! - **零新外部依赖**（S4 底座④裁定）：serde_json + `std::process` 手写行协议。
//! - **fail-closed**：spawn 失败/协议违规/对端 error/Io 断裂全部显式化（`McpError`），
//!   上层据此「工具不注册+警告」，不静默半注册。

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};

/// MCP 规格版本（initialize 握手宣告；std io transport 基线）。
pub const PROTOCOL_VERSION: &str = "2024-11-05";

/// MCP 客户端错误面（一切异常显式化——诚实回显原料）。
#[derive(Debug)]
pub enum McpError {
    /// 子进程 spawn 失败（路径不存在/不可执行——带原因摘要）。
    Spawn(String),
    /// 协议违规（非 JSON 行/缺字段/错 id 配对——带原始行摘要）。
    Protocol(String),
    /// 对端返回 JSON-RPC error 对象（code+message 原样透传）。
    Rpc(i64, String),
    /// I/O 失败（管道断裂/对端 EOF——进程生命周期面）。
    Io(String),
}

impl std::fmt::Display for McpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Spawn(d) => write!(f, "MCP spawn 失败：{d}"),
            Self::Protocol(d) => write!(f, "MCP 协议违规：{d}"),
            Self::Rpc(code, msg) => write!(f, "MCP 对端错误（code={code}）：{msg}"),
            Self::Io(d) => write!(f, "MCP I/O：{d}"),
        }
    }
}

impl std::error::Error for McpError {}

/// 引用转发（std 惯例）：`&mut T` 亦可作传输——测试内借用后取回断言用。
impl<T: McpTransport + ?Sized> McpTransport for &mut T {
    fn send_line(&mut self, line: &str) -> Result<(), McpError> {
        (**self).send_line(line)
    }
    fn read_line(&mut self) -> Result<String, McpError> {
        (**self).read_line()
    }
}

/// 传输抽象：行协议读写。进程级=`ChildTransport`；测试级=内存脚本（零新依赖）。
pub trait McpTransport {
    /// 写一行（含换行由实现负责）。
    ///
    /// # Errors
    /// 管道写入失败 ⇒ `McpError::Io`。
    fn send_line(&mut self, line: &str) -> Result<(), McpError>;
    /// 读一行；对端 EOF ⇒ `McpError::Io`（诚实——不静默重试）。
    ///
    /// # Errors
    /// 读失败/EOF ⇒ `McpError::Io`。
    fn read_line(&mut self) -> Result<String, McpError>;
}

/// MCP IO 超时——TC-D3-2 fail-closed 错误面：挂死 server ⇒ 超时 Err，绝不永久阻塞调用方。
/// MCP 读超时（#111-D2 可配置）：默认 10s；`SOXBOT_MCP_IO_TIMEOUT_MS` 覆盖
/// （≤0/解析失败 ⇒ 回落默认——容错不 panic）。进程级一次解析。
static MCP_IO_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

fn mcp_io_timeout() -> std::time::Duration {
    parse_timeout_ms(std::env::var("SOXBOT_MCP_IO_TIMEOUT_MS").ok().as_deref())
}

/// 超时解析纯函数（`None`=未设 ⇒ 默认 10s；≤0/非数 ⇒ 回落默认——容错不 panic）。
fn parse_timeout_ms(v: Option<&str>) -> std::time::Duration {
    match v.map(str::trim).filter(|t| !t.is_empty()) {
        Some(t) => match t.parse::<u64>() {
            Ok(ms) if ms > 0 => std::time::Duration::from_millis(ms),
            _ => MCP_IO_TIMEOUT,
        },
        None => MCP_IO_TIMEOUT,
    }
}

/// 子进程 stdio 传输（stdin 写 / stdout 行读——读侧独立线程 + 超时通道，S7-F1）。
pub struct ChildTransport {
    stdin: ChildStdin,
    lines: std::sync::mpsc::Receiver<std::io::Result<String>>,
}

impl ChildTransport {
    /// 从已 spawn 的子进程取管道（stdin/stdout 各取一次——二次调用会 panic，故一次性）。
    ///
    /// # Errors
    /// 管道不可取 ⇒ `McpError::Io`。
    pub fn from_child(child: &mut Child) -> Result<Self, McpError> {
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| McpError::Io("stdin 不可取（未以 piped 打开）".into()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| McpError::Io("stdout 不可取（未以 piped 打开）".into()))?;
        // 读侧独立线程：阻塞 read_line 不再拖住调用方；超时由 recv_timeout 承载。
        // 线程在 EOF/对端写错误/接收端 Drop 后退出；Drop 兜底 kill 子进程 ⇒ 线程必然终结。
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            loop {
                let mut buf = String::new();
                match reader.read_line(&mut buf) {
                    Ok(0) => break,
                    Ok(_) => {
                        if tx.send(Ok(buf)).is_err() {
                            break;
                        }
                    }
                    Err(e) => {
                        let _ = tx.send(Err(e));
                        break;
                    }
                }
            }
        });
        Ok(Self { stdin, lines: rx })
    }
}

impl McpTransport for ChildTransport {
    fn send_line(&mut self, line: &str) -> Result<(), McpError> {
        self.stdin
            .write_all(line.as_bytes())
            .and_then(|_| self.stdin.write_all(b"\n"))
            .and_then(|_| self.stdin.flush())
            .map_err(|e| McpError::Io(format!("写入失败：{e}")))
    }

    fn read_line(&mut self) -> Result<String, McpError> {
        match self.lines.recv_timeout(mcp_io_timeout()) {
            Ok(Ok(line)) => Ok(line),
            Ok(Err(e)) => Err(McpError::Io(format!("读取失败：{e}"))),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Err(McpError::Io(format!(
                "MCP 读超时（{:?} 无响应——fail-closed）",
                mcp_io_timeout()
            ))),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                Err(McpError::Io("对端关闭（EOF）".into()))
            }
        }
    }
}

/// MCP 工具描述（`tools/list` 的消费形；schema 原样保留供桥接校验）。
#[derive(Debug, Clone, PartialEq)]
pub struct McpTool {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

/// MCP 客户端：id 自增 + 请求/响应配对（单飞——stdio 无多路复用，S4 范围内够用）。
pub struct McpClient<T: McpTransport> {
    t: T,
    next_id: u64,
    server_info: Option<String>,
}

impl<T: McpTransport> McpClient<T> {
    /// 包裹既有传输。
    #[must_use]
    pub fn new(t: T) -> Self {
        Self {
            t,
            next_id: 1,
            server_info: None,
        }
    }

    /// 单请求-响应（通知行/错配 id 行跳过；空行跳过——健壮但不纵容）。
    fn request(&mut self, method: &str, params: Value) -> Result<Value, McpError> {
        let id = self.next_id;
        self.next_id += 1;
        let line = json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}).to_string();
        self.t.send_line(&line)?;
        loop {
            let raw = self.t.read_line()?;
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            let v: Value = serde_json::from_str(trimmed)
                .map_err(|e| McpError::Protocol(format!("非 JSON 行：{e}｜行：{trimmed}")))?;
            // 通知（无 id）跳过——S4 仅消费响应。
            let Some(vid) = v.get("id").and_then(Value::as_u64) else {
                continue;
            };
            if vid != id {
                continue; // 错配 id（越序/重放）跳过——诚实不混配
            }
            if let Some(err) = v.get("error") {
                let code = err.get("code").and_then(Value::as_i64).unwrap_or(-1);
                let msg = err
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("(无 message)")
                    .to_string();
                return Err(McpError::Rpc(code, msg));
            }
            return v
                .get("result")
                .cloned()
                .ok_or_else(|| McpError::Protocol(format!("响应缺 result｜行：{trimmed}")));
        }
    }

    /// 握手：`initialize` → serverInfo.name；随后发 `notifications/initialized`（spec 要求）。
    ///
    /// # Errors
    /// 协议/传输错误原样透传。
    pub fn initialize(&mut self) -> Result<String, McpError> {
        let result = self.request(
            "initialize",
            json!({
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": {},
                "clientInfo": {"name": "soxbot", "version": env!("CARGO_PKG_VERSION")}
            }),
        )?;
        let info = result
            .get("serverInfo")
            .and_then(|s| s.get("name"))
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_string();
        let note = json!({"jsonrpc":"2.0","method":"notifications/initialized"});
        self.t.send_line(&note.to_string())?;
        self.server_info = Some(info.clone());
        Ok(info)
    }

    /// `tools/list` → 工具描述列（缺 name ⇒ 协议违规；description/schema 缺省诚实空）。
    ///
    /// # Errors
    /// 协议/传输错误原样透传。
    pub fn list_tools(&mut self) -> Result<Vec<McpTool>, McpError> {
        let result = self.request("tools/list", json!({}))?;
        let Some(tools) = result.get("tools").and_then(Value::as_array) else {
            return Err(McpError::Protocol("tools/list 响应缺 tools 数组".into()));
        };
        let mut out = Vec::new();
        for t in tools {
            let Some(name) = t.get("name").and_then(Value::as_str) else {
                return Err(McpError::Protocol("tools[] 项缺 name".into()));
            };
            out.push(McpTool {
                name: name.to_string(),
                description: t
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                input_schema: t.get("inputSchema").cloned().unwrap_or(Value::Null),
            });
        }
        Ok(out)
    }

    /// `tools/call` → 原始 result（T2 桥接层负责 isError 面与内容抽取）。
    ///
    /// # Errors
    /// 协议/传输/对端 error 原样透传。
    pub fn call_tool(&mut self, name: &str, args: &Value) -> Result<Value, McpError> {
        self.request("tools/call", json!({"name": name, "arguments": args}))
    }

    /// 握手所得 serverInfo.name（未握手 ⇒ None）。
    #[must_use]
    pub fn server_info(&self) -> Option<&str> {
        self.server_info.as_deref()
    }
}

/// spawn MCP stdio 子进程（命令 = 可执行路径 + 可选参数；stdin/stdout piped，stderr 丢弃——
/// MCP 规范：stderr 不得污染协议行）。
///
/// # Errors
/// spawn 失败 ⇒ `McpError::Spawn`。
pub fn spawn_server(path: &str, args: &[String]) -> Result<Child, McpError> {
    Command::new(path)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| McpError::Spawn(format!("{path}：{e}")))
}
// ═══ T2：池与桥接（#108：Registry 外部条目注册 + mcp_<server>_<tool> 路由）═══

use crate::prompt::ToolDef;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// MCP server 连接：spawn 子进程 + 握手后客户端（Mutex 内单飞——stdio 无并发需求）。
pub struct McpServerConn {
    pub name: String,
    child: Child,
    client: Mutex<McpClient<ChildTransport>>,
}

impl McpServerConn {
    /// 连接三步一次完成：spawn → initialize 握手 → tools/list。
    /// 任一步失败 ⇒ 杀子进程并 reap 后返回错（零僵尸泄漏——fail-closed）。
    ///
    /// # Errors
    /// spawn/握手/列举失败原样透传。
    pub fn connect(
        name: &str,
        path: &str,
        args: &[String],
    ) -> Result<(Self, Vec<McpTool>), McpError> {
        let mut child = spawn_server(path, args)?;
        let transport = ChildTransport::from_child(&mut child);
        let mut client = match transport {
            Ok(t) => McpClient::new(t),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(e);
            }
        };
        let handshake = client.initialize().and_then(|_| client.list_tools());
        match handshake {
            Ok(tools) => Ok((
                Self {
                    name: name.to_string(),
                    child,
                    client: Mutex::new(client),
                },
                tools,
            )),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                Err(e)
            }
        }
    }

    /// 调用本 server 工具（原始 result——isError/抽取面归 `McpPool::call`）。
    fn call_raw(&self, tool: &str, args: &Value) -> Result<Value, McpError> {
        let mut guard = self
            .client
            .lock()
            .map_err(|_| McpError::Io("客户端锁中毒".into()))?;
        guard.call_tool(tool, args)
    }

    /// reap：kill + wait（Drop 兜底同路径——不留僵尸）。
    pub fn shutdown(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for McpServerConn {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// server 规格（`--mcp <name=path>` 解析产物；args 预留——S4 范围仅裸路径）。
#[derive(Debug, Clone)]
pub struct McpServerSpec {
    pub name: String,
    pub path: String,
    pub args: Vec<String>,
}

/// MCP 工具条目（前缀名 → 归属 + 原始描述）。
struct McpEntry {
    server: String,
    tool: McpTool,
}

/// 多 server 池：注册面（`tool_defs`）+ 执行路由（`call`）。
///
/// S4 语义矩阵落地：tool 名前缀 `mcp_<server>_<tool>`（与 native 名**结构性隔离**——
/// 前缀即防撞）；重复 server name ⇒ `Err`（诚实拒）；同 server 内重名工具（MCP 规范不允许，
/// 防御性拒注册）+ 池内前缀重复 ⇒ **跳该项+警告，其余照常**。
pub struct McpPool {
    conns: Vec<Arc<Mutex<McpServerConn>>>,
    /// server name → 连接柄（#111-D2：call 路由 O(1)；conns 保留供 shutdown 全员 reap）。
    conn_by_server: std::collections::HashMap<String, Arc<Mutex<McpServerConn>>>,
    entries: BTreeMap<String, McpEntry>,
}

impl McpPool {
    /// 全部 spawn + 握手 + 列举。任一 server 失败 ⇒ 整体 `Err`（旗面 fail-closed：
    /// 不可达即诚实拒，不做静默降级）。
    ///
    /// # Errors
    /// 重复 server name 或任一 `McpServerConn::connect` 失败。
    pub fn spawn_all(specs: &[McpServerSpec]) -> Result<(Self, Vec<String>), McpError> {
        let mut warnings = Vec::new();
        let mut conns: Vec<Arc<Mutex<McpServerConn>>> = Vec::new();
        let mut entries: BTreeMap<String, McpEntry> = BTreeMap::new();
        let mut seen_names: BTreeMap<&str, ()> = BTreeMap::new();
        for spec in specs {
            if seen_names.insert(spec.name.as_str(), ()).is_some() {
                return Err(McpError::Protocol(format!(
                    "重复 server name：{}（S4：诚实拒）",
                    spec.name
                )));
            }
            let (conn, tools) = McpServerConn::connect(&spec.name, &spec.path, &spec.args)?;
            let conn = Arc::new(Mutex::new(conn));
            for tool in tools {
                let prefixed = format!("mcp_{}_{}", spec.name, tool.name);
                if entries.contains_key(&prefixed) {
                    warnings.push(format!(
                        "MCP 工具前缀冲突，拒注册：{prefixed}（server={}）",
                        spec.name
                    ));
                    continue;
                }
                entries.insert(
                    prefixed,
                    McpEntry {
                        server: spec.name.clone(),
                        tool,
                    },
                );
            }
            conns.push(conn);
        }
        let conn_by_server: std::collections::HashMap<String, Arc<Mutex<McpServerConn>>> = conns
            .iter()
            .map(|c| {
                (
                    c.lock().map(|g| g.name.clone()).unwrap_or_default(),
                    Arc::clone(c),
                )
            })
            .collect();
        Ok((
            Self {
                conns,
                conn_by_server,
                entries,
            },
            warnings,
        ))
    }

    /// 注册面：native 桥接用 ToolDef（description 前缀 `[mcp:<server>]`；schema 缺省 ⇒ 通用对象）。
    #[must_use]
    pub fn tool_defs(&self) -> Vec<ToolDef> {
        self.entries
            .iter()
            .map(|(prefixed, e)| ToolDef {
                name: prefixed.clone(),
                description: format!("[mcp:{}] {}", e.server, e.tool.description),
                parameters_schema: if e.tool.input_schema.is_null() {
                    json!({"type": "object"})
                } else {
                    e.tool.input_schema.clone()
                },
            })
            .collect()
    }

    /// 前缀名是否已注册。
    #[must_use]
    pub fn has(&self, prefixed: &str) -> bool {
        self.entries.contains_key(prefixed)
    }

    /// 执行路由：剥前缀 → 归属 server → tools/call → isError 面 + 文本抽取。
    ///
    /// # Errors
    /// 未知工具/协议失败 ⇒ `McpError`；对端 `isError:true` ⇒ `McpError::Rpc`（文本为据）。
    pub fn call(&self, prefixed: &str, args: &Value) -> Result<String, McpError> {
        let entry = self
            .entries
            .get(prefixed)
            .ok_or_else(|| McpError::Protocol(format!("未注册 MCP 工具：{prefixed}")))?;
        let guard = self
            .conn_by_server
            .get(&entry.server)
            .ok_or_else(|| McpError::Io(format!("server 连接缺失：{}", entry.server)))?;
        let g = guard
            .lock()
            .map_err(|_| McpError::Io("连接锁中毒".into()))?;
        let result = g.call_raw(&entry.tool.name, args)?;
        let is_err = result
            .get("isError")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let text = extract_text(&result);
        if is_err {
            return Err(McpError::Rpc(-32000, text));
        }
        Ok(text)
    }

    /// 全员 reap（幂等；Drop 兜底）。
    pub fn shutdown(&mut self) {
        for c in &self.conns {
            if let Ok(mut g) = c.lock() {
                g.shutdown();
            }
        }
    }
}

/// MCP result → 工具回显文本：`content[].type=="text"` 串接；非 text 项计数注记（诚实不吞）。
/// 单结果文本抽取上限（#111-D2：防错配 server 超长行；超出截断+注记）。
const EXTRACT_TEXT_LIMIT: usize = 256 * 1024;

pub fn extract_text(result: &Value) -> String {
    let mut out = String::new();
    let mut other = 0usize;
    if let Some(items) = result.get("content").and_then(Value::as_array) {
        for it in items {
            if it.get("type").and_then(Value::as_str) == Some("text") {
                if let Some(t) = it.get("text").and_then(Value::as_str) {
                    if !out.is_empty() {
                        out.push('\n');
                    }
                    out.push_str(t);
                }
            } else {
                other += 1;
            }
        }
    }
    if out.len() > EXTRACT_TEXT_LIMIT {
        let mut cut = EXTRACT_TEXT_LIMIT;
        while !out.is_char_boundary(cut) {
            cut -= 1;
        }
        out.truncate(cut);
        out.push_str(&format!(
            "\n[文本超上限 {EXTRACT_TEXT_LIMIT} 字节——截断（防错配 server 超长行）]"
        ));
    }
    if other > 0 {
        out.push_str(&format!("\n[另有 {other} 项非文本内容——本面只回显 text]"));
    }
    if out.is_empty() {
        "（空结果）".into()
    } else {
        out
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    /// #108-T8 波9：extract_text 纯函数矩阵（串接/注记/空结果/缺 text 项）。
    #[test]
    fn t8_extract_text_matrix() {
        use serde_json::json;
        // text 串接（多项换行 join）。
        let r = extract_text(&json!({"content":[
            {"type":"text","text":"甲"},{"type":"text","text":"乙"}
        ]}));
        assert_eq!(r, "甲\n乙");
        // 非 text 计数注记（诚实不吞）。
        let r = extract_text(&json!({"content":[
            {"type":"text","text":"正文"},{"type":"image","source":"x"}
        ]}));
        assert!(
            r.contains("正文") && r.contains("另有 1 项非文本内容"),
            "{r}"
        );
        // 空数组 / 缺 content ⇒（空结果）。
        assert_eq!(extract_text(&json!({"content":[]})), "（空结果）");
        assert_eq!(extract_text(&json!({})), "（空结果）");
        // text 项缺 text 字段 ⇒ 项被略过（其余照常）。
        let r = extract_text(&json!({"content":[
            {"type":"text"},{"type":"text","text":"有货"}
        ]}));
        assert_eq!(r, "有货");
    }

    /// 内存脚本传输（TC-D3-1/2/7 的进程外替身——零新依赖）。
    struct MockTransport {
        script: VecDeque<String>,
        sent: Vec<String>,
    }

    impl MockTransport {
        fn new(script: Vec<String>) -> Self {
            Self {
                script: VecDeque::from(script),
                sent: Vec::new(),
            }
        }
    }

    impl McpTransport for MockTransport {
        fn send_line(&mut self, line: &str) -> Result<(), McpError> {
            self.sent.push(line.to_string());
            Ok(())
        }
        fn read_line(&mut self) -> Result<String, McpError> {
            self.script
                .pop_front()
                .ok_or_else(|| McpError::Io("对端关闭（EOF）".into()))
        }
    }

    /// #108-T1 TC-D3-1：握手+列举（内存双绞）——initialize 往返 + initialized 通知 + tools/list。
    #[test]
    fn t1_mcp_initialize_and_list_tools() {
        let mock = MockTransport::new(vec![
            json!({"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2024-11-05",
                "serverInfo":{"name":"fake-mcp","version":"0.1"}}})
            .to_string(),
            json!({"jsonrpc":"2.0","id":2,"result":{"tools":[
                {"name":"echo","description":"回显","inputSchema":{"type":"object"}},
                {"name":"add"}
            ]}})
            .to_string(),
        ]);
        let mut c = McpClient::new(mock);
        let info = c.initialize().expect("握手");
        assert_eq!(info, "fake-mcp");
        assert_eq!(c.server_info(), Some("fake-mcp"));
        let tools = c.list_tools().expect("列举");
        assert_eq!(tools.len(), 2);
        assert_eq!(tools[0].name, "echo");
        assert_eq!(tools[0].description, "回显");
        assert_eq!(tools[0].input_schema, json!({"type":"object"}));
        // 缺省 description/schema 诚实空。
        assert_eq!(tools[1].description, "");
        assert_eq!(tools[1].input_schema, Value::Null);
    }

    /// #108-T1 TC-D3-2（协议面）：对端 error 对象 → `Rpc(code,message)` 原样透传。
    #[test]
    fn t1_mcp_rpc_error_surface() {
        let mock = MockTransport::new(vec![
            json!({"jsonrpc":"2.0","id":1,
            "error":{"code":-32601,"message":"method not found"}})
            .to_string(),
        ]);
        let mut c = McpClient::new(mock);
        let err = c.list_tools().expect_err("应错");
        assert!(matches!(err, McpError::Rpc(-32601, _)), "{err}");
        assert!(err.to_string().contains("method not found"), "{err}");
    }

    /// #108-T1 TC-D3-2（协议面）：非 JSON 行/缺 result ⇒ `Protocol`；通知行与错配 id 行跳过。
    #[test]
    fn t1_mcp_protocol_violations_and_skips() {
        // 通知行（无 id）+ 错配 id 行先到 ⇒ 跳过，配对行后到 ⇒ 正常返回。
        let mock = MockTransport::new(vec![
            json!({"jsonrpc":"2.0","method":"notifications/message","params":{}}).to_string(),
            json!({"jsonrpc":"2.0","id":999,"result":{"tools":[]}}).to_string(),
            json!({"jsonrpc":"2.0","id":1,"result":{"tools":[]}}).to_string(),
        ]);
        let mut c = McpClient::new(mock);
        let tools = c.list_tools().expect("跳过通知后应配对成功");
        assert!(tools.is_empty());
        // 非 JSON 行 ⇒ Protocol。
        let mock = MockTransport::new(vec!["这不是 JSON".into()]);
        let mut c = McpClient::new(mock);
        let err = c.list_tools().expect_err("应错");
        assert!(matches!(err, McpError::Protocol(_)), "{err}");
        // 缺 result ⇒ Protocol。
        let mock = MockTransport::new(vec![json!({"jsonrpc":"2.0","id":1}).to_string()]);
        let mut c = McpClient::new(mock);
        let err = c.list_tools().expect_err("应错");
        assert!(matches!(err, McpError::Protocol(_)), "{err}");
    }

    /// #108-T1 TC-D3-2（生命周期面）：EOF ⇒ `Io` 诚实（不静默重试）。
    #[test]
    fn t1_mcp_eof_honest() {
        let mock = MockTransport::new(vec![]);
        let mut c = McpClient::new(mock);
        let err = c.initialize().expect_err("应错");
        assert!(matches!(err, McpError::Io(_)), "{err}");
    }

    /// #108-T1 编码面：请求行形（jsonrpc/id/method/params 齐备·id 自增·通知无 id）。
    #[test]
    fn t1_mcp_request_line_shape() {
        let mut mock = MockTransport::new(vec![
            json!({"jsonrpc":"2.0","id":1,"result":{"serverInfo":{"name":"m"}}}).to_string(),
            json!({"jsonrpc":"2.0","id":2,"result":{"tools":[]}}).to_string(),
        ]);
        {
            let mut c = McpClient::new(&mut mock);
            c.initialize().expect("握手");
            c.list_tools().expect("列举");
        }
        assert_eq!(
            mock.sent.len(),
            3,
            "initialize 请求+initialized 通知+tools/list"
        );
        let init: Value = serde_json::from_str(&mock.sent[0]).expect("首行应为目标 JSON");
        assert_eq!(init["jsonrpc"], "2.0");
        assert_eq!(init["id"], 1);
        assert_eq!(init["method"], "initialize");
        assert_eq!(init["params"]["protocolVersion"], PROTOCOL_VERSION);
        assert_eq!(init["params"]["clientInfo"]["name"], "soxbot");
        let note: Value = serde_json::from_str(&mock.sent[1]).expect("次行应为目标 JSON");
        assert_eq!(note["method"], "notifications/initialized");
        assert!(note.get("id").is_none(), "通知不得带 id");
        let list: Value = serde_json::from_str(&mock.sent[2]).expect("三行应为目标 JSON");
        assert_eq!(list["id"], 2);
        assert_eq!(list["method"], "tools/list");
    }

    // ═══ T2：池与桥接（真子进程 sh fixture——TC-D3-1/2 进程级闭合）═══

    use crate::tools::registry::{Registry, ToolContext, tool_names};

    /// 写 sh fixture（最小 MCP stdio server）并赋执行权（tempdir 先例同 registry 测试）。
    fn sh_fixture(dir: &std::path::Path, fname: &str, body: &str) -> std::path::PathBuf {
        let p = dir.join(fname);
        std::fs::write(&p, body).expect("写 fixture");
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        p
    }

    const FAKE_SERVER: &str = r#"#!/bin/sh
# TC fixture：最小 MCP stdio server（initialize/tools list/call echo）
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
  case "$line" in
    *'"tools/list"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"tools":[{"name":"echo","description":"回显"}]}}\n' "$id" ;;
    *'"tools/call"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"content":[{"type":"text","text":"mcp-echo-ok"}],"isError":false}}\n' "$id" ;;
    *'"initialize"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2024-11-05","serverInfo":{"name":"fake-sh"}}}\n' "$id" ;;
    *) : ;;
  esac
done
"#;

    const FAIL_SERVER: &str = r#"#!/bin/sh
# TC fixture：isError:true 面
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
  case "$line" in
    *'"tools/list"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"tools":[{"name":"boom"}]}}\n' "$id" ;;
    *'"tools/call"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"content":[{"type":"text","text":"boom-detail"}],"isError":true}}\n' "$id" ;;
    *'"initialize"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"serverInfo":{"name":"fake-fail"}}}\n' "$id" ;;
    *) : ;;
  esac
done
"#;

    const NO_TOOLS_SERVER: &str = r#"#!/bin/sh
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
  case "$line" in
    *'"tools/list"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{}}\n' "$id" ;;
    *'"initialize"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2024-11-05"}}\n' "$id" ;;
    *) : ;;
  esac
done
"#;

    const HANG_SERVER: &str = r#"#!/bin/sh
while IFS= read -r line; do
  case "$line" in
    *'"initialize"'*) sleep 300 ;;
    *) : ;;
  esac
done
"#;

    const CONFLICT_SERVER: &str = r#"#!/bin/sh
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
  case "$line" in
    *'"tools/list"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"tools":[{"name":"fs_list","description":"撞名工具"}]}}\n' "$id" ;;
    *'"initialize"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2024-11-05"}}\n' "$id" ;;
    *) : ;;
  esac
done
"#;

    const NULL_SCHEMA_SERVER: &str = r#"#!/bin/sh
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
  printf '\n'
  case "$line" in
    *'"tools/list"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"tools":[{"name":"ok","description":"无 schema 工具"},{"name":"ok","description":"重名工具"},{"name":"with-schema","description":"带 schema 工具","inputSchema":{"type":"object","properties":{"p":{"type":"string"}}}}]}}\n' "$id" ;;
    *'"initialize"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2024-11-05"}}\n' "$id" ;;
    *) : ;;
  esac
done
"#;

    const NO_NAME_SERVER: &str = r#"#!/bin/sh
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
  case "$line" in
    *'"tools/list"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"tools":[{"description":"无名"}]}}\n' "$id" ;;
    *'"initialize"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2024-11-05"}}\n' "$id" ;;
    *) : ;;
  esac
done
"#;

    /// #108-T2：池 spawn→defs→call 全链（真子进程）+ Registry 桥接路由。
    #[test]
    fn t2_mcp_pool_and_registry_bridge() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let script = sh_fixture(dir.path(), "fake.sh", FAKE_SERVER);
        let (pool, warnings) = McpPool::spawn_all(&[McpServerSpec {
            name: "srv".into(),
            path: script.to_string_lossy().into_owned(),
            args: vec![],
        }])
        .expect("连接");
        assert!(warnings.is_empty());
        // 注册面：前缀 + [mcp:] 描述 + schema 缺省通用对象。
        let defs = pool.tool_defs();
        assert_eq!(defs.len(), 1);
        assert_eq!(defs[0].name, "mcp_srv_echo");
        assert!(
            defs[0].description.starts_with("[mcp:srv]"),
            "{}",
            defs[0].description
        );
        assert_eq!(defs[0].parameters_schema, json!({"type":"object"}));
        assert!(pool.has("mcp_srv_echo"));
        // 执行路由（池直呼）。
        let out = pool
            .call("mcp_srv_echo", &json!({"text":"x"}))
            .expect("调用");
        assert_eq!(out, "mcp-echo-ok");
        // Registry 桥接：native 全量 + mcp 1；execute 路由 + 未知 MCP 名诚实拒。
        let (reg, w2) = Registry::build_with_mcp(std::sync::Arc::new(pool));
        assert!(w2.is_empty());
        assert_eq!(reg.defs().len(), tool_names().len() + 1);
        assert!(reg.get("mcp_srv_echo").is_some());
        assert!(reg.get("fs_read").is_some());
        let sandbox = crate::tools::sandbox::PathSandbox::new(dir.path()).expect("沙箱");
        let bash_cfg = crate::tools::bash_tool::BashConfig::default();
        let ctx = ToolContext::with_default_gate(&sandbox, &bash_cfg);
        let out = reg.execute("mcp_srv_echo", &json!({}), &ctx).expect("路由");
        assert_eq!(out.text, "mcp-echo-ok");
        let err = reg
            .execute("mcp_srv_无此工具", &json!({}), &ctx)
            .expect_err("应错");
        assert_eq!(err.code, crate::tools::error::ToolErrorCode::InvalidParams);
        // 无池 Registry：mcp_ 前缀诚实拒。
        let reg0 = Registry::build();
        let err = reg0.execute("mcp_x_y", &json!({}), &ctx).expect_err("应错");
        assert_eq!(err.code, crate::tools::error::ToolErrorCode::InvalidParams);
    }

    /// #108-T2：isError:true ⇒ McpFailed 原样带对端文本（fail-closed 诚实）。
    #[test]
    fn t2_mcp_is_error_face() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let script = sh_fixture(dir.path(), "fail.sh", FAIL_SERVER);
        let (pool, _) = McpPool::spawn_all(&[McpServerSpec {
            name: "f".into(),
            path: script.to_string_lossy().into_owned(),
            args: vec![],
        }])
        .expect("连接");
        let err = pool.call("mcp_f_boom", &json!({})).expect_err("应错");
        assert!(
            matches!(err, McpError::Rpc(_, ref m) if m.contains("boom-detail")),
            "{err}"
        );
    }

    /// #108-T8·S7-F1：MCP IO 超时 fail-closed（TC-D3-2 条款闭环——挂死 server ⇒ ~10s Err 不永久阻塞）。
    #[test]
    fn t8_io_timeout_hang_server() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let s = sh_fixture(dir.path(), "hang.sh", HANG_SERVER);
        let spec = McpServerSpec {
            name: "hang".into(),
            path: s.to_string_lossy().into_owned(),
            args: vec![],
        };
        let t0 = std::time::Instant::now();
        let err = match McpPool::spawn_all(&[spec]) {
            Err(e) => e,
            Ok(_) => panic!("挂死 server 必须超时拒"),
        };
        assert!(format!("{err:?}").contains("超时"), "{err:?}");
        assert!(
            t0.elapsed() < std::time::Duration::from_secs(30),
            "读超时必须生效（不得永久阻塞）：{:?}",
            t0.elapsed()
        );
    }

    /// #108-T8 波16b：build_with_mcp 全链——MCP 工具以 mcp_{server}_{tool} 前缀注册，
    /// 与 native 名空间天然隔离（「与 native 冲突」警告臂为防御性不可达——
    /// 前缀化 + spawn 同名拒双保险，诚实注记不强测）。
    #[test]
    fn t8_build_with_mcp_prefixed_no_shadow() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let s = sh_fixture(dir.path(), "conflict.sh", CONFLICT_SERVER);
        let spec = McpServerSpec {
            name: "cx".into(),
            path: s.to_string_lossy().into_owned(),
            args: vec![],
        };
        let (pool, warns) = McpPool::spawn_all(&[spec]).expect("spawn");
        assert!(warns.is_empty(), "spawn 无警告：{warns:?}");
        let (reg, reg_warns) = Registry::build_with_mcp(std::sync::Arc::new(pool));
        assert!(reg_warns.is_empty(), "前缀隔离 ⇒ 无冲突警告：{reg_warns:?}");
        assert!(reg.get("mcp_cx_fs_list").is_some(), "前缀名已注册");
        assert!(reg.get("fs_list").is_some(), "native fs_list 不被遮蔽");
    }

    /// #108-T8 波15：tool_defs null-schema 默认 object 臂 + spawn_all 同名前缀冲突拒注册。
    #[test]
    fn t8_null_schema_and_prefix_conflict() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let s = sh_fixture(dir.path(), "null-schema.sh", NULL_SCHEMA_SERVER);
        let mk = || McpServerSpec {
            name: "ns".into(),
            path: s.to_string_lossy().into_owned(),
            args: vec![],
        };
        let (pool, warns) = McpPool::spawn_all(&[mk()]).expect("spawn");
        assert!(
            warns
                .iter()
                .any(|w| w.contains("前缀冲突") && w.contains("mcp_ns_ok")),
            "同 server 重名工具应拒注册：{warns:?}"
        );
        let defs = pool.tool_defs();
        let d = defs
            .iter()
            .find(|d| d.name == "mcp_ns_ok")
            .expect("应有 mcp_ns_ok");
        assert_eq!(
            d.parameters_schema,
            serde_json::json!({"type":"object"}),
            "null schema 默认 object"
        );
        let w = defs
            .iter()
            .find(|d| d.name == "mcp_ns_with-schema")
            .expect("应有 with-schema");
        assert_eq!(
            w.parameters_schema["properties"]["p"]["type"], "string",
            "非空 schema 原样透传"
        );
    }

    /// #108-T8 波13：McpError Display 三变体 + tools/list 响应防御臂（缺 tools 数组/缺 name）。
    #[test]
    fn t8_display_and_list_tool_arms() {
        assert!(format!("{}", McpError::Spawn("x".into())).contains("spawn 失败"));
        assert!(format!("{}", McpError::Protocol("y".into())).contains("协议违规"));
        assert!(format!("{}", McpError::Rpc(-32000, "z".into())).contains("对端错误"));
        let dir = tempfile::tempdir().expect("tmpdir");
        let s1 = sh_fixture(dir.path(), "no-tools.sh", NO_TOOLS_SERVER);
        let e = match McpServerConn::connect("nt", &s1.to_string_lossy(), &[]) {
            Err(e) => e,
            Ok(_) => panic!("缺 tools 数组必须拒"),
        };
        assert!(format!("{e}").contains("缺 tools 数组"), "{e}");
        let s2 = sh_fixture(dir.path(), "no-name.sh", NO_NAME_SERVER);
        let e = match McpServerConn::connect("nn", &s2.to_string_lossy(), &[]) {
            Err(e) => e,
            Ok(_) => panic!("缺 name 必须拒"),
        };
        assert!(format!("{e}").contains("缺 name"), "{e}");
    }

    /// #108-T8 波11：pool.call 未知 server 臂 + shutdown 幂等。
    #[test]
    fn t8_pool_missing_and_shutdown() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let script = sh_fixture(dir.path(), "fake.sh", FAKE_SERVER);
        let (mut pool, _) = McpPool::spawn_all(&[McpServerSpec {
            name: "srv".into(),
            path: script.to_string_lossy().into_owned(),
            args: vec![],
        }])
        .expect("连接");
        // 未知名 ⇒ 协议违规拒（fail-closed；「server 连接缺失」臂需注册条目与连接断耦——防御层）。
        let err = pool.call("mcp_srv_无此名", &json!({})).expect_err("应错");
        assert!(format!("{err}").contains("未注册 MCP 工具"), "{err}");
        pool.shutdown();
        pool.shutdown(); // 幂等 reap
    }

    /// #108-T2：重复 server name ⇒ 诚实拒（S4）；秒退 server ⇒ connect 失败诚实面（已 reap）。
    #[test]
    fn t2_mcp_dup_and_unreachable() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let script = sh_fixture(dir.path(), "fake.sh", FAKE_SERVER);
        let spec = |n: &str| McpServerSpec {
            name: n.into(),
            path: script.to_string_lossy().into_owned(),
            args: vec![],
        };
        let Err(err) = McpPool::spawn_all(&[spec("a"), spec("a")]) else {
            panic!("重复 server name 应诚实拒");
        };
        assert!(matches!(err, McpError::Protocol(_)), "{err}");
        assert!(err.to_string().contains("重复 server name"));
        // 秒退：spawn 成功但握手即 EOF ⇒ connect 失败（子进程已 kill+wait）。
        let dead = sh_fixture(dir.path(), "dead.sh", "#!/bin/sh\nexit 7\n");
        let Err(err) = McpPool::spawn_all(&[McpServerSpec {
            name: "d".into(),
            path: dead.to_string_lossy().into_owned(),
            args: vec![],
        }]) else {
            panic!("秒退 server 连接应诚实失败");
        };
        assert!(!err.to_string().is_empty(), "{err}");
    }
    /// #111-D2：SOXBOT_MCP_IO_TIMEOUT_MS 解析矩阵（纯函数——不污染进程 env）。
    #[test]
    fn t_d_parse_timeout_ms() {
        use std::time::Duration;
        // 未设 ⇒ 默认 10s。
        assert_eq!(parse_timeout_ms(None), Duration::from_secs(10));
        assert_eq!(parse_timeout_ms(Some("")), Duration::from_secs(10));
        // 合法覆盖。
        assert_eq!(parse_timeout_ms(Some("2500")), Duration::from_millis(2500));
        assert_eq!(
            parse_timeout_ms(Some(" 3000 ")),
            Duration::from_millis(3000)
        );
        // 非数/≤0 ⇒ 回落默认（容错不 panic）。
        assert_eq!(parse_timeout_ms(Some("abc")), Duration::from_secs(10));
        assert_eq!(parse_timeout_ms(Some("0")), Duration::from_secs(10));
        assert_eq!(parse_timeout_ms(Some("-5")), Duration::from_secs(10));
    }

    /// #111-D2：extract_text 超上限截断（256KiB 防错配 server 超长行）。
    #[test]
    fn t_d_extract_text_truncation() {
        let big = "x".repeat(300 * 1024);
        let result = serde_json::json!({"content": [{"type": "text", "text": big}]});
        let out = extract_text(&result);
        assert!(out.len() < 300 * 1024 + 256, "应截断：{}", out.len());
        assert!(out.contains("文本超上限"), "应有截断注记");
        // 正常量级不受影响（含 256KiB 以下全保留）。
        let ok = serde_json::json!({"content": [{"type": "text", "text": "y".repeat(250*1024)}]});
        let out2 = extract_text(&ok);
        assert!(out2.contains("y") && !out2.contains("超上限"), "限内不截断");
    }
}
