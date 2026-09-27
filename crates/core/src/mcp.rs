//! MCP（Model Context Protocol）client——stdio transport · JSON-RPC 2.0 行协议（#108 批C）。
//!
//! - **S3 业主裁定范围**：仅 client + stdio transport + tools 桥接；resources/prompts/sampling
//!   与远程 transport 登记后期，本模块不涉。
//! - **零新外部依赖**（S4 底座④裁定）：serde_json + `std::process` 手写行协议。
//! - **fail-closed**：spawn 失败/协议违规/对端 error/Io 断裂全部显式化（`McpError`），
//!   上层据此「工具不注册+警告」，不静默半注册。

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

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

/// 子进程 stdio 传输（stdin 写 / stdout 行读）。
pub struct ChildTransport {
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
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
        Ok(Self {
            stdin,
            stdout: BufReader::new(stdout),
        })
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
        let mut buf = String::new();
        let n = self
            .stdout
            .read_line(&mut buf)
            .map_err(|e| McpError::Io(format!("读取失败：{e}")))?;
        if n == 0 {
            return Err(McpError::Io("对端关闭（EOF）".into()));
        }
        Ok(buf)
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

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
}
