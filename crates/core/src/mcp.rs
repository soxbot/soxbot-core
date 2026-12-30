//! MCP（Model Context Protocol）client——stdio transport · JSON-RPC 2.0 行协议（#108 批C）。
//!
//! - **S3 业主裁定范围**：仅 client + stdio transport + tools 桥接；resources/prompts/sampling
//!   与远程 transport 登记后期，本模块不涉。
//! - **零新外部依赖**（S4 底座④裁定）：serde_json + `std::process` 手写行协议。
//! - **fail-closed**：spawn 失败/协议违规/对端 error/Io 断裂全部显式化（`McpError`），
//!   上层据此「工具不注册+警告」，不静默半注册。

/// 模块名（`core::lib::EXTRA_MODULES` 同款惯例）。
pub const NAME: &str = "mcp";

use crate::i18n::{Key, Lang};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};

/// MCP 规格版本（initialize 握手宣告；std io transport 基线）。
pub const PROTOCOL_VERSION: &str = "2024-11-05";

/// MCP 客户端错误面（一切异常显式化——诚实回显原料）。
///
/// # 为什么载荷是枚举而不是 `String`（T4 裁定 A）
///
/// 旧形态的 `Protocol(String)` / `Io(String)` 载荷是**我方在构造点预拼的中文串**
/// （`format!("写入失败：{e}")`、`format!("{path}：{e}")` …）。一旦外层模板按语言取词，
/// `lang=en` 就会产出「英文前缀 + 中文正文」——正是 §23.2 判例明禁的半翻译。
///
/// 故载荷拆成 [`McpProtoKind`] / [`McpIoKind`]：**模板归文案表，底层原因原样不译**。
/// 这与 `ProviderError` 的 `ConfigErrorKind` / `CapabilityErrorKind` 同构。
#[derive(Debug)]
pub enum McpError {
    /// 子进程 spawn 失败（路径 + 底层 io 原因，均原样）。
    Spawn {
        /// 可执行路径（原样）。
        path: String,
        /// 底层 io 原因（原样）。
        reason: String,
    },
    /// 协议违规（[`McpProtoKind`] 携带原始行摘要/名字等原样载荷）。
    Protocol(McpProtoKind),
    /// 对端返回 JSON-RPC error 对象（code+message 原样透传）。
    ///
    /// `message` 为空串 ⇒ 对端 error 对象缺 `message` 字段（渲染时用
    /// [`Key::McpRpcNoMessage`] 兜底，不再把中文兜底塞进载荷）。
    Rpc(i64, String),
    /// I/O 失败（[`McpIoKind`] 携带底层 io 原因等原样载荷）。
    Io(McpIoKind),
}

/// MCP I/O 失败类别（模板归文案表，底层 reason 原样）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum McpIoKind {
    /// stdin 句柄不可取。
    StdinUnavailable,
    /// stdout 句柄不可取。
    StdoutUnavailable,
    /// 写管道失败（底层 io reason，原样）。
    WriteFailed(String),
    /// 读管道失败（底层 io reason，原样）。
    ReadFailed(String),
    /// 读超时（超时时长文本，原样）。
    ReadTimeout(String),
    /// 对端关闭（EOF）。
    PeerClosed,
    /// 客户端互斥锁中毒。
    ClientLockPoisoned,
    /// 连接互斥锁中毒。
    ConnLockPoisoned,
    /// 已注册条目找不到对应连接（server 名，原样）。
    ServerConnMissing(String),
}

/// MCP 协议违规类别（模板归文案表，行摘要/名字等原样）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum McpProtoKind {
    /// 非 JSON 行（解析原因 + 原始行）。
    NotJson {
        /// 解析器给的原因（原样）。
        reason: String,
        /// 原始行（原样）。
        line: String,
    },
    /// 响应缺 `result` 字段（原始行，原样）。
    MissingResult {
        /// 原始行（原样）。
        line: String,
    },
    /// `tools/list` 响应缺 `tools` 数组。
    ToolsListMissingArray,
    /// `tools[]` 项缺 `name` 字段。
    ToolMissingName,
    /// 重复 server 名（S4 诚实拒）。
    DuplicateServer {
        /// server 名（原样）。
        name: String,
    },
    /// 未注册的 MCP 工具名。
    ToolNotRegistered {
        /// 完整前缀名（原样）。
        prefixed: String,
    },
}

impl McpIoKind {
    /// 文案键 + 载荷（**单一真源**）。
    fn key_and_args(&self) -> (Key, Vec<&str>) {
        match self {
            Self::StdinUnavailable => (Key::McpIoStdinUnavailable, vec![]),
            Self::StdoutUnavailable => (Key::McpIoStdoutUnavailable, vec![]),
            Self::WriteFailed(d) => (Key::McpIoWriteFailed, vec![d]),
            Self::ReadFailed(d) => (Key::McpIoReadFailed, vec![d]),
            Self::ReadTimeout(d) => (Key::McpIoReadTimeout, vec![d]),
            Self::PeerClosed => (Key::McpIoPeerClosed, vec![]),
            Self::ClientLockPoisoned => (Key::McpIoClientLockPoisoned, vec![]),
            Self::ConnLockPoisoned => (Key::McpIoConnLockPoisoned, vec![]),
            Self::ServerConnMissing(s) => (Key::McpIoServerConnMissing, vec![s]),
        }
    }
}

impl McpProtoKind {
    /// 文案键 + 载荷（**单一真源**）。
    fn key_and_args(&self) -> (Key, Vec<&str>) {
        match self {
            Self::NotJson { reason, line } => (Key::McpProtoNotJson, vec![reason, line]),
            Self::MissingResult { line } => (Key::McpProtoMissingResult, vec![line]),
            Self::ToolsListMissingArray => (Key::McpProtoToolsListMissingArray, vec![]),
            Self::ToolMissingName => (Key::McpProtoToolMissingName, vec![]),
            Self::DuplicateServer { name } => (Key::McpProtoDuplicateServer, vec![name]),
            Self::ToolNotRegistered { prefixed } => {
                (Key::McpProtoToolNotRegistered, vec![prefixed])
            }
        }
    }
}

impl McpError {
    /// 按语言渲染（**唯一多语言渲染入口**；`Display` 仍渲染 zh 面，见下）。
    ///
    /// 载荷（路径 / 底层 io reason / 原始行 / code / 对端 message）一律**原样透传**——
    /// 它们是底层事实与对端报文，翻译它们就是伪造证据。
    #[must_use]
    pub fn message(&self, lang: Lang) -> String {
        match self {
            Self::Spawn { path, reason } => Key::McpErrSpawn.render(lang, &[path, reason]),
            Self::Protocol(k) => {
                let (key, args) = k.key_and_args();
                // ★ 内层先渲染（同语言），**外层再套 `MCP 协议违规：` 模板** ——
                //   同一条链必须同一种语言；不套外层就丢前缀（zh 面会与迁移前不一致）。
                Key::McpErrProtocol.render(lang, &[&key.render(lang, &args)])
            }
            Self::Rpc(code, msg) => {
                let text = if msg.is_empty() {
                    Key::McpRpcNoMessage.render(lang, &[])
                } else {
                    msg.clone()
                };
                Key::McpErrRpc.render(lang, &[&code.to_string(), &text])
            }
            Self::Io(k) => {
                let (key, args) = k.key_and_args();
                // ★ 同上：外层保留 `MCP I/O：` 前缀（zh 面逐字节不变）。
                Key::McpErrIo.render(lang, &[&key.render(lang, &args)])
            }
        }
    }
}

impl std::fmt::Display for McpError {
    /// ★ 恒渲染 **zh** 面：`Display` 的消费点（`/mcp`、rpc 契约兜底）周围前缀仍是中文，
    ///   若随 `lang` 变化会出现「中文前缀 + 英文错误体」的半翻译行（§23.2 判例）。
    ///   需要多语言时走 [`McpError::message`]。
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message(Lang::Zh))
    }
}

/// MCP 装配警告（T4：从**预拼中文串**改为**结构化键 + 载荷**）。
///
/// # 为什么必须结构化
///
/// 旧形态是 `Vec<String>`，警告在产出点（`spawn_all` / `build_with_mcp`）就铸成中文；
/// 而它有**三个**消费点（`main.rs` stderr、`runtime/run.rs` stderr、`/view-prompt`
/// 注记），其中两个在 `lang=en` 时必须出英文 —— 预拼串做不到。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum McpWarning {
    /// 池内前缀重复（`prefixed` 工具名 + `server` 名，均原样）。
    PrefixConflict {
        /// 完整工具名（`mcp_{server}_{tool}`）。
        prefixed: String,
        /// server 名。
        server: String,
    },
    /// 与 native 工具撞名（工具名原样）。
    NativeConflict {
        /// 冲突的工具名。
        name: String,
    },
}

impl McpWarning {
    /// 文案键（**单一真源**：`render` 与扫描门禁共用）。
    #[must_use]
    pub fn key(&self) -> Key {
        match self {
            McpWarning::PrefixConflict { .. } => Key::McpWarnPrefixConflict,
            McpWarning::NativeConflict { .. } => Key::McpWarnNativeConflict,
        }
    }

    /// 按语言渲染（**唯一渲染入口**）。
    #[must_use]
    pub fn render(&self, lang: Lang) -> String {
        match self {
            McpWarning::PrefixConflict { prefixed, server } => {
                self.key().render(lang, &[prefixed, server])
            }
            McpWarning::NativeConflict { name } => self.key().render(lang, &[name]),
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
            .ok_or(McpError::Io(McpIoKind::StdinUnavailable))?;
        let stdout = child
            .stdout
            .take()
            .ok_or(McpError::Io(McpIoKind::StdoutUnavailable))?;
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
            .map_err(|e| McpError::Io(McpIoKind::WriteFailed(e.to_string())))
    }

    fn read_line(&mut self) -> Result<String, McpError> {
        match self.lines.recv_timeout(mcp_io_timeout()) {
            Ok(Ok(line)) => Ok(line),
            Ok(Err(e)) => Err(McpError::Io(McpIoKind::ReadFailed(e.to_string()))),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Err(McpError::Io(
                McpIoKind::ReadTimeout(format!("{:?}", mcp_io_timeout())),
            )),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                Err(McpError::Io(McpIoKind::PeerClosed))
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
            let v: Value = serde_json::from_str(trimmed).map_err(|e| {
                McpError::Protocol(McpProtoKind::NotJson {
                    reason: e.to_string(),
                    line: trimmed.to_string(),
                })
            })?;
            // 通知（无 id）跳过——S4 仅消费响应。
            let Some(vid) = v.get("id").and_then(Value::as_u64) else {
                continue;
            };
            if vid != id {
                continue; // 错配 id（越序/重放）跳过——诚实不混配
            }
            if let Some(err) = v.get("error") {
                let code = err.get("code").and_then(Value::as_i64).unwrap_or(-1);
                // 缺 `message` ⇒ 空串（兜底文案在 `message(lang)` 里按语言取词，
                // 不在载荷里预铸中文——见 `McpRpcNoMessage` 的文档）。
                let msg = err
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                return Err(McpError::Rpc(code, msg));
            }
            return v.get("result").cloned().ok_or_else(|| {
                McpError::Protocol(McpProtoKind::MissingResult {
                    line: trimmed.to_string(),
                })
            });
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
            return Err(McpError::Protocol(McpProtoKind::ToolsListMissingArray));
        };
        let mut out = Vec::new();
        for t in tools {
            let Some(name) = t.get("name").and_then(Value::as_str) else {
                return Err(McpError::Protocol(McpProtoKind::ToolMissingName));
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
        .map_err(|e| McpError::Spawn {
            path: path.to_string(),
            reason: e.to_string(),
        })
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
            .map_err(|_| McpError::Io(McpIoKind::ClientLockPoisoned))?;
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
///
/// `PartialEq/Eq`（#232 M1）：装配相等断言（「同一输入下 TUI 与 daemon 的装配参数逐字段
/// 相等」）需要规格本身可比——否则判据只能退化成「看起来一样」。
#[derive(Debug, Clone, PartialEq, Eq)]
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
    pub fn spawn_all(specs: &[McpServerSpec]) -> Result<(Self, Vec<McpWarning>), McpError> {
        let mut warnings = Vec::new();
        let mut conns: Vec<Arc<Mutex<McpServerConn>>> = Vec::new();
        let mut entries: BTreeMap<String, McpEntry> = BTreeMap::new();
        let mut seen_names: BTreeMap<&str, ()> = BTreeMap::new();
        for spec in specs {
            if seen_names.insert(spec.name.as_str(), ()).is_some() {
                return Err(McpError::Protocol(McpProtoKind::DuplicateServer {
                    name: spec.name.clone(),
                }));
            }
            let (conn, tools) = McpServerConn::connect(&spec.name, &spec.path, &spec.args)?;
            let conn = Arc::new(Mutex::new(conn));
            for tool in tools {
                let prefixed = format!("mcp_{}_{}", spec.name, tool.name);
                if entries.contains_key(&prefixed) {
                    warnings.push(McpWarning::PrefixConflict {
                        prefixed,
                        server: spec.name.clone(),
                    });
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
        let entry = self.entries.get(prefixed).ok_or_else(|| {
            McpError::Protocol(McpProtoKind::ToolNotRegistered {
                prefixed: prefixed.to_string(),
            })
        })?;
        let guard = self
            .conn_by_server
            .get(&entry.server)
            .ok_or_else(|| McpError::Io(McpIoKind::ServerConnMissing(entry.server.clone())))?;
        let g = guard
            .lock()
            .map_err(|_| McpError::Io(McpIoKind::ConnLockPoisoned))?;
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
        out.push_str(
            &crate::i18n::Key::McpExtractTruncated
                .render(crate::i18n::Lang::Zh, &[&EXTRACT_TEXT_LIMIT.to_string()]),
        );
    }
    if other > 0 {
        out.push_str(
            &crate::i18n::Key::McpExtractNonText
                .render(crate::i18n::Lang::Zh, &[&other.to_string()]),
        );
    }
    if out.is_empty() {
        crate::i18n::Key::McpExtractEmpty
            .get(crate::i18n::Lang::Zh)
            .into()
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
                .ok_or(McpError::Io(McpIoKind::PeerClosed))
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
    ///
    /// #223 M3：fixture 是 `#!/bin/sh` 脚本 + chmod 0755 ⇒ 仅 Unix。
    #[cfg(unix)]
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
    #[cfg(unix)]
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
    #[cfg(unix)]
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
    #[cfg(unix)]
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
        // ★ 断言**用户可见文本**（`Display`/`message`），不断言 `Debug` ——
        //   `Debug` 是内部形态（改成枚举载荷后更不可读），拿它当判据是脆弱的。
        let shown = err.to_string();
        assert!(shown.contains("超时"), "用户可见文本须点名超时：{shown}");
        assert!(
            shown.contains("MCP I/O"),
            "须带 MCP I/O 前缀（同链同语言）：{shown}"
        );
        assert!(
            t0.elapsed() < std::time::Duration::from_secs(30),
            "读超时必须生效（不得永久阻塞）：{:?}",
            t0.elapsed()
        );
    }

    /// #108-T8 波16b：build_with_mcp 全链——MCP 工具以 mcp_{server}_{tool} 前缀注册，
    /// 与 native 名空间天然隔离（「与 native 冲突」警告臂为防御性不可达——
    /// 前缀化 + spawn 同名拒双保险，诚实注记不强测）。
    #[cfg(unix)]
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
    #[cfg(unix)]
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
            warns.iter().any(|w| {
                let s = w.render(Lang::Zh);
                s.contains("前缀冲突") && s.contains("mcp_ns_ok")
            }),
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
    #[cfg(unix)]
    #[test]
    fn t8_display_and_list_tool_arms() {
        assert!(
            format!(
                "{}",
                McpError::Spawn {
                    path: "x".into(),
                    reason: "r".into()
                }
            )
            .contains("spawn 失败")
        );
        assert!(
            format!(
                "{}",
                McpError::Protocol(McpProtoKind::ToolsListMissingArray)
            )
            .contains("协议违规")
        );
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
    #[cfg(unix)]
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
    #[cfg(unix)]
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

    /// T4：`McpError::message(lang)` 三语渲染 + 载荷原样；`Display` 恒 zh。
    ///
    /// # 为什么要钉「`Display` 恒 zh」
    ///
    /// `Display` 的消费点（`/mcp`、rpc 契约兜底）周围前缀仍是中文。若让它随 `lang` 变，
    /// 就会出现「中文前缀 + 英文错误体」的半翻译行（§23.2 判例）。
    /// 本测试把这条**设计决定**钉住：`lang=en` 时 `message` 出英文，而 `Display` 仍是中文。
    #[test]
    fn t4_mcp_error_message_is_language_aware_display_is_zh() {
        let cases: Vec<(McpError, &str, &str, &str)> = vec![
            (
                McpError::Spawn {
                    path: "x".into(),
                    reason: "r".into(),
                },
                "spawn",
                "spawn failed",
                "spawn",
            ),
            (
                McpError::Protocol(McpProtoKind::DuplicateServer { name: "y".into() }),
                "协议违规",
                "protocol violation",
                "プロトコル違反",
            ),
            (
                McpError::Rpc(-32000, "z".into()),
                "对端错误",
                "peer error",
                "対向エラー",
            ),
            (
                McpError::Io(McpIoKind::WriteFailed("w".into())),
                "MCP I/O",
                "MCP I/O",
                "MCP I/O エラー",
            ),
        ];
        for (err, zh_m, en_m, ja_m) in cases {
            let zh = err.message(Lang::Zh);
            let en = err.message(Lang::En);
            let ja = err.message(Lang::Ja);
            assert!(zh.contains(zh_m), "zh 面：{zh}");
            assert!(en.contains(en_m), "en 面：{en}");
            assert!(ja.contains(ja_m), "ja 面：{ja}");
            // 载荷原样（不翻译底层原因）。
            assert!(
                zh.contains('x') || zh.contains('y') || zh.contains("32000") || zh.contains('w')
            );
            // en 面不得含汉字。
            assert!(
                !en.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)),
                "en 面不得含汉字：{en}"
            );
            // ★ Display 恒 zh（设计决定，不是漏译）。
            assert_eq!(format!("{err}"), zh, "Display 必须恒等于 zh 面");
        }
    }

    /// T4：`McpWarning` 结构化后三语渲染 + 载荷原样（同链三消费点共用）。
    #[test]
    fn t4_mcp_warning_renders_three_languages_with_raw_payload() {
        let w = McpWarning::PrefixConflict {
            prefixed: "mcp_srv_tool".into(),
            server: "srv".into(),
        };
        for (lang, marker) in [
            (Lang::Zh, "前缀冲突"),
            (Lang::En, "prefix conflict"),
            (Lang::Ja, "接頭辞が衝突"),
        ] {
            let s = w.render(lang);
            assert!(s.contains(marker), "{lang} 缺 {marker}：{s}");
            assert!(s.contains("mcp_srv_tool"), "载荷必须原样：{s}");
            assert!(s.contains("srv"), "server 名必须原样：{s}");
        }
        let n = McpWarning::NativeConflict {
            name: "fs_read".into(),
        };
        for (lang, marker) in [
            (Lang::Zh, "native 冲突"),
            (Lang::En, "native tool"),
            (Lang::Ja, "native と衝突"),
        ] {
            let s = n.render(lang);
            assert!(s.contains(marker), "{lang} 缺 {marker}：{s}");
            assert!(s.contains("fs_read"), "载荷必须原样：{s}");
        }
        // key() 是单一真源：两个变体各指向自己的键。
        assert_eq!(w.key(), Key::McpWarnPrefixConflict);
        assert_eq!(n.key(), Key::McpWarnNativeConflict);
    }

    /// T4-A：`McpIoKind` / `McpProtoKind` **每个变体**整链三语可切，en 面不得含 CJK。
    ///
    /// # 为什么必须逐变体遍历
    ///
    /// 本片的核心缺陷形态是「英文前缀 + 中文正文」：外层模板译了、内层载荷没译。
    /// 只测几个代表变体会漏掉余下的变体（每个变体的载荷都是独立构造点）。
    /// 本测试**穷尽两个枚举的全部变体**，任何一个载荷留中文都会红。
    ///
    /// 变异：把任一 `McpIo*` / `McpProto*` 键的 en 面写成中文 ⇒ 本测试红。
    #[test]
    fn t4a_every_mcp_kind_renders_cjk_free_english() {
        let ios = vec![
            McpIoKind::StdinUnavailable,
            McpIoKind::StdoutUnavailable,
            McpIoKind::WriteFailed("reason".into()),
            McpIoKind::ReadFailed("reason".into()),
            McpIoKind::ReadTimeout("10s".into()),
            McpIoKind::PeerClosed,
            McpIoKind::ClientLockPoisoned,
            McpIoKind::ConnLockPoisoned,
            McpIoKind::ServerConnMissing("srv".into()),
        ];
        let protos = vec![
            McpProtoKind::NotJson {
                reason: "reason".into(),
                line: "line".into(),
            },
            McpProtoKind::MissingResult {
                line: "line".into(),
            },
            McpProtoKind::ToolsListMissingArray,
            McpProtoKind::ToolMissingName,
            McpProtoKind::DuplicateServer { name: "srv".into() },
            McpProtoKind::ToolNotRegistered {
                prefixed: "mcp_a_b".into(),
            },
        ];
        let is_cjk = |c: char| {
            matches!(c as u32,
                0x3040..=0x30ff | 0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xf900..=0xfaff)
        };
        let check = |err: McpError, payload: &str, what: &str| {
            let zh = err.message(Lang::Zh);
            let en = err.message(Lang::En);
            let ja = err.message(Lang::Ja);
            // en 面**整行不得含 CJK**——这正是半翻译的判据。
            assert!(
                !en.chars().any(is_cjk),
                "{what} 的 en 面含 CJK（半翻译）：{en}"
            );
            // ja 面必须真有日文（假名），不能是 zh 面照抄。
            assert!(
                ja.chars().any(|c| matches!(c as u32, 0x3040..=0x30ff)),
                "{what} 的 ja 面缺假名（疑似照抄 zh）：{ja}"
            );
            // 三面互异（防漏译）。
            assert_ne!(zh, en, "{what}：zh 与 en 相同");
            assert_ne!(zh, ja, "{what}：zh 与 ja 相同");
            assert_ne!(en, ja, "{what}：en 与 ja 相同");
            // 载荷原样透传（不翻译底层事实）。
            if !payload.is_empty() {
                for lang_text in [&zh, &en, &ja] {
                    assert!(
                        lang_text.contains(payload),
                        "{what} 丢了原样载荷 {payload:?}：{lang_text}"
                    );
                }
            }
        };
        for k in ios {
            let payload = match &k {
                McpIoKind::WriteFailed(d)
                | McpIoKind::ReadFailed(d)
                | McpIoKind::ReadTimeout(d)
                | McpIoKind::ServerConnMissing(d) => d.clone(),
                _ => String::new(),
            };
            let what = format!("{k:?}");
            check(McpError::Io(k), &payload, &what);
        }
        for k in protos {
            let payload = match &k {
                McpProtoKind::NotJson { reason, .. } => reason.clone(),
                McpProtoKind::MissingResult { line } => line.clone(),
                McpProtoKind::DuplicateServer { name } => name.clone(),
                McpProtoKind::ToolNotRegistered { prefixed } => prefixed.clone(),
                _ => String::new(),
            };
            let what = format!("{k:?}");
            check(McpError::Protocol(k), &payload, &what);
        }
    }

    /// T4-A：`Rpc` 缺 `message` ⇒ 兜底文案按语言取词，且 `Display` 恒 zh 面。
    ///
    /// 旧实现把 `"(无 message)"` 直接塞进载荷 ⇒ `lang=en` 出「英文前缀 + 中文兜底」。
    #[test]
    fn t4a_rpc_missing_message_falls_back_per_language() {
        let err = McpError::Rpc(-32601, String::new());
        let en = err.message(Lang::En);
        assert!(!en.contains("无 message"), "en 面不得出现中文兜底：{en}");
        assert!(en.contains("(no message)"), "{en}");
        let zh = err.message(Lang::Zh);
        assert!(zh.contains("（无 message）"), "{zh}");
        // Display 恒 zh（设计决定）。
        assert_eq!(err.to_string(), zh);
    }
}
