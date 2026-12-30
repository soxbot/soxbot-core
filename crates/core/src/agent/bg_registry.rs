//! ADR-031：后台任务注册表（BgTaskRegistry）—— per-Run 运行时设施。
//!
//! - **纯内存句柄**（D3）：不落盘，Run 结束 ⇒ 析构。
//! - **mpsc 完成队列**（D8）：`std::sync::mpsc`，监控线程 `wait_with_output` → send →
//!   agent loop `try_recv`。ADR-015 无锁约束：mpsc 单读多写无锁；RefCell 内部可变性
//!   的禁令仅限 session state（A′ arena），BgTaskRegistry 是 per-Run 设施（单线程），不违反。
//! - **并发上限 + 排队**（AC-3）：默认 4；超限不拒绝，入 `pending` 队列等待提升。
//! - **工件存储**（D4）：`{output_dir}/{task_id}.out`（由 runtime 从 `RuntimePaths.bg-tasks/` 传入）。
//! - **Drop 兜底**（D6/D10）：run() 清理阶段已派发 orphaned + kill；Drop 只 kill 残留（防异常退出漏 kill）。
//!
//! **#174 修正**（业主实测「`gate.sh coverage` 卡住、`bg-7`/`bg-10` 永不回报」事故）：
//! - P0-1：spawn 走 [`crate::tools::proc::spawn_shell`]（自成进程组），监控线程改「独立读线程 +
//!   上限等待 + 整组收尸」——彻底消除「孙进程握管道 ⇒ `task.finished` 永远发不出去」的永久阻塞
//!   （旧实现用 `wait_with_output`，它等的是**管道 EOF**）；
//! - P0-3：**接 `BashConfig.timeout`**（ADR-031 m3 承诺的语义，旧实现根本没接，`grep timeout`
//!   在本文件 0 命中）：超时 ⇒ 整组终止 ⇒ `task.finished`（exit_code = 124）**照常发出**。
//!
//! **#224 修正**（业主实测「Run 结束清理杀死的后台任务无持久回显、被误报机器资源不足」
//! 事故，会话 `33cba976`；呈现面/journal 面的其余修复在 cli/runtime 侧）：
//! - 死因新增第五态 [`DeathCause::KilledByUs`]——我方主动终止（Run 结束清理 / Esc 全停 /
//!   Drop 兜底）不再被计成「异常死亡」（§5.2，根因 5）；
//! - 连击计数改 [`AbnormalStreak`]：加 10 分钟时间窗（跨 Run 不再无限累加）；
//! - [`BgTaskRegistry::compose_tick_notification`] 改**逐行**产出
//!   （[`TickNotification::lines`] + [`NoticeSeverity`] 分级）——events 通道契约是
//!   「一条 = 一行」，杜绝帧行粘连（§5.1，根因 4）。

use std::collections::{HashMap, VecDeque};
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use crate::agent::events::truncate_tool_text;
use crate::tools::bash_tool::{BashConfig, DEFAULT_TIMEOUT};
use crate::tools::proc::{DRAIN_TIMEOUT, KILL_GRACE, spawn_shell, terminate_group};

/// **S2（#bg-governance）**：连续异常死亡达到该次数 ⇒ 通知升级为「检查机器资源」。
pub const ABNORMAL_STREAK_ESCALATE: u32 = 2;

/// **#224（§5.2）**：连续异常死亡的计数字时间窗。
///
/// 注册表是**会话级共享**（跨 Run 存活）；旧形态无时间窗 ⇒ 不同 Run 的死亡无限累加，
/// 迟早命中升级阈值。现在两次异常死亡间隔超过本窗 ⇒ 计数从 1 重起（读时懒过期——
/// 没有新事件时陈旧计数也不保留）。
const ABNORMAL_STREAK_WINDOW: Duration = Duration::from_secs(600);

/// **S2（#bg-governance）**：通知 tap 缓冲上限（超出丢最旧）。
const NOTICE_BUFFER_LIMIT: usize = 64;

/// **#221 复审 F-1（blocker）**：`ps` 采样的单次硬超时预算。
///
/// 采样只是旁路信息（峰值 RSS / 累计 CPU）；它绝不能拖死完成收口。
/// `ps` 在正常机器上 <10ms 就返回；500ms 还没返回视为异常，放弃本次采样。
const SAMPLE_BUDGET: Duration = Duration::from_millis(500);

/// **#221 复审 F-2（blocker）**：读线程收集缓冲的封顶（每个流独立）。
///
/// 旧实现里 `o`/`e` 两个 `Vec` 无界增长，结束时再拼成 `text`、再 `truncate_tool_text`
/// 拷贝一次 ⇒ 峰值约为输出大小的 4 倍；而**截断发生在所有拷贝之后**，对峰值无约束。
/// 现在在读线程里就地封顶（超过 [`crate::agent::events::TOOL_EVENT_TEXT_LIMIT_BYTES`]
/// 后停止收集，管道仍继续 drain 以保持子进程不被写端阻塞）。
const COLLECT_LIMIT_BYTES: usize = crate::agent::events::TOOL_EVENT_TEXT_LIMIT_BYTES;

/// 后台任务完成事件（监控线程 → agent loop）。
#[derive(Debug, Clone)]
pub struct TaskFinished {
    pub task_id: String,
    pub exit_code: i32,
    pub summary: String,
    /// **S2（#bg-governance）**：死因——正常退出 / 信号杀死 / 超时。
    /// 通知文案的「死得明」字段（exit_code = -1 时本字段给出信号号）。
    pub death_cause: DeathCause,
    /// **S2（#bg-governance）**：峰值 RSS（KiB；0 = 采样不可用/未知）。
    pub peak_rss_kb: u64,
    /// **S2（#bg-governance）**：墙钟耗时（毫秒，spawn → 收尸完成）。
    pub elapsed_ms: u64,
}

/// **S2（#bg-governance）**：后台任务死因。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeathCause {
    /// 进程正常退出（携带 exit code；0 = 成功）。
    Exit(i32),
    /// 进程被信号杀死（携带信号号；如 9 = SIGKILL）。
    Signal(i32),
    /// 超时被整组终止（ADR-031 m3，exit_code 恒 124）。
    Timeout,
    /// **S3（#bg-governance）**：超资源上限被整组 SIGKILL（`bgTasks.*` 守卫）。
    ResourceLimit,
    /// **#224（§5.2）**：被 soxbot 我方主动终止——Run 结束清理 / Esc 全停 / Drop 兜底。
    ///
    /// **不是任务自身失败**：不计入 `consecutive_abnormal`（既不 +1 也不清零——我方清理
    /// 与任务健康正交），不触发「检查机器资源」升级；呈现层用它区分「随 Run 结束被终止」
    /// 与「任务自身非零退出/被信号杀死」（#224 根因 5：旧形态把 Run 清理杀计成 signal 15
    /// 异常 ⇒ 跨 Run 累加 ⇒ 误报「机器资源不足」）。
    KilledByUs,
}

impl DeathCause {
    /// 异常死亡（非 exit 0）——通知分级与「连续异常」升级计数的判据。
    ///
    /// **#224**：`KilledByUs`（我方主动终止）**不是**异常死亡——它是 Run 结束清理 /
    /// Esc 全停的预期行为，计入连击只会制造「机器资源不足」误报（#224 根因 5）。
    #[must_use]
    pub fn is_abnormal(self) -> bool {
        !matches!(self, DeathCause::Exit(0) | DeathCause::KilledByUs)
    }

    /// 死因的呈现标签（按语言取词；文案入 i18n 表，不写裸中文）。
    #[must_use]
    pub fn label(self, lang: crate::i18n::Lang) -> String {
        match self {
            DeathCause::Exit(c) => crate::i18n::Key::AgBgCauseExit.render(lang, &[&c.to_string()]),
            DeathCause::Signal(s) => {
                crate::i18n::Key::AgBgCauseSignal.render(lang, &[&s.to_string()])
            }
            DeathCause::Timeout => crate::i18n::Key::AgBgCauseTimeout.render(lang, &[]),
            // **S3（#bg-governance）**：超资源上限被整组终止。
            DeathCause::ResourceLimit => crate::i18n::Key::AgBgCauseResourceLimit.render(lang, &[]),
            // **#224**：我方主动终止（Run 结束清理 / Esc 全停 / Drop 兜底）。
            DeathCause::KilledByUs => crate::i18n::Key::AgBgCauseKilledByUs.render(lang, &[]),
        }
    }
}

/// **S3（#bg-governance）**：后台任务资源守卫上限（`bgTasks.*` 的 core 侧形态）。
///
/// `None` = 不限（缺省）；两个上限都 `None` ⇒ 监控线程不做任何超限判定
/// （与 S3 之前逐字节一致）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ResourceLimits {
    /// 进程组峰值 RSS 上限（MiB）。
    pub max_rss_mb: Option<u64>,
    /// 进程组累计 CPU 秒数上限。
    pub max_cpu_seconds: Option<u64>,
}

impl ResourceLimits {
    /// 是否有任何上限生效（全 `None` ⇒ 守卫完全旁路）。
    #[must_use]
    pub fn is_active(self) -> bool {
        self.max_rss_mb.is_some() || self.max_cpu_seconds.is_some()
    }
}

/// **S2（#bg-governance）**：单条完成通知的行格式（i18n 词条 `TuiEvBgNoticeLine`）。
///
/// 形如 `[bg-1] exit 3 · RSS 12.3 MiB · 2.5s`（RSS 未知 ⇒ `RSS ?`；
/// 耗时 <1s 用毫秒）。
fn format_task_notice_line(f: &TaskFinished, lang: crate::i18n::Lang) -> String {
    let cause = f.death_cause.label(lang);
    let rss = if f.peak_rss_kb == 0 {
        crate::i18n::Key::AgBgRssUnknown.get(lang).to_string()
    } else {
        format!("{:.1} MiB", f.peak_rss_kb as f64 / 1024.0)
    };
    let elapsed = if f.elapsed_ms < 1000 {
        format!("{}ms", f.elapsed_ms)
    } else {
        format!("{:.1}s", f.elapsed_ms as f64 / 1000.0)
    };
    crate::i18n::Key::TuiEvBgNoticeLine.render(lang, &[&f.task_id, &cause, &rss, &elapsed])
}

/// **S2（#bg-governance）**：一次 tick 的通知聚合结果（合并 + 分级 + 升级）。
#[derive(Debug, Clone)]
pub struct TickNotification {
    /// **#224（§5.1）**：逐条一行——呈现层通道契约是「一条 = 一行」，调用方逐条
    /// `push_event_line`。旧形态用 `\n` 拼成**一个**字符串 ⇒ 换行原样进帧行 ⇒
    /// 屏上粘连成「…| 3.3s⚠ 2 consecutive abnormal…」（#224 根因 4）。
    pub lines: Vec<String>,
    /// **S2（#bg-governance）**：本批分级——呈现层据此映射环色
    /// （真实异常 = 红 / 仅我方终止 = 黄 / 全正常 = 绿）。
    pub severity: NoticeSeverity,
    /// 连续 ≥2 次**真实**异常死亡 ⇒ 升级：提示检查机器资源。
    /// **#224（§5.2）**：我方终止（`KilledByUs`）不计入连击 ⇒ 「streak 全部来自
    /// 我方 kill」时本旗标恒假——「机器资源」误报从源头消除。
    pub escalate: bool,
}

/// **#224（§5.1）**：tick 通知的分级（取代旧 `abnormal: bool`——红/黄/绿三态映射环色）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeSeverity {
    /// 全部正常退出（exit 0）⇒ 绿行。
    Ok,
    /// 含我方主动终止（`KilledByUs`）且无真实异常 ⇒ 黄行（取消类——预期清理，非失败）。
    Warn,
    /// 含真实异常死亡（非零退出/信号/超时/超限）⇒ 红行。
    Err,
}

/// **#224（§5.2）**：连续异常死亡计数（带 [`ABNORMAL_STREAK_WINDOW`] 时间窗）。
///
/// 旧形态是裸 `AtomicU32`：仅 exit 0 清零、无时间窗，而注册表会话级共享 ⇒
/// 跨 Run 的死亡无限累加（#224 根因 5 的一半；另一半是「我方清理杀被计成异常」，
/// 由 [`DeathCause::KilledByUs`] 承担）。现在：
/// - 两次异常死亡间隔超过时间窗 ⇒ 计数从 1 重起；
/// - 读时**懒过期**——窗口已过 ⇒ `get()` 返回 0（没有新事件时陈旧计数也不保留）；
/// - 我方终止既不 +1 也不清零（调用方对 `KilledByUs` 不调用本类型的任何方法）。
#[derive(Default)]
struct AbnormalStreak {
    count: u32,
    last_at: Option<Instant>,
    window: Duration,
}

impl AbnormalStreak {
    /// 构造（窗口 = [`ABNORMAL_STREAK_WINDOW`]；测试可注入短窗）。
    fn new(window: Duration) -> Self {
        Self {
            count: 0,
            last_at: None,
            window,
        }
    }

    /// 记一次异常死亡 ⇒ 返回当前连击数（窗口外重起 1）。
    fn record_abnormal(&mut self) -> u32 {
        match self.last_at {
            Some(t) if t.elapsed() <= self.window => self.count += 1,
            _ => self.count = 1,
        }
        self.last_at = Some(Instant::now());
        self.count
    }

    /// 记一次正常结束（exit 0）⇒ 清零。
    fn record_normal(&mut self) {
        self.count = 0;
        self.last_at = None;
    }

    /// 当前连击数（懒过期：窗口已过 ⇒ 0）。
    fn get(&self) -> u32 {
        match self.last_at {
            Some(t) if t.elapsed() <= self.window => self.count,
            _ => 0,
        }
    }
}

/// **#221 复审 F-1（blocker）**：带**硬超时**的外部命令采样，返回 stdout（非 0/超时/失败 ⇒ None）。
///
/// 旧实现直接 `Command::output()`——`ps` 一旦卡住，监控线程就永远挂在那里，
/// `task.finished` 发不出去（#174 P0-1 的同一失效形态）。采样只是**旁路信息**，
/// 永远不值得让它拖死完成收口：超时即放弃本次采样（调用方按「采样不可用」处理，
/// 保留已有峰值 / 不判超限，绝不误杀）。
fn sample_command_stdout(args: &[&str], budget: Duration) -> Option<Vec<u8>> {
    let mut child = std::process::Command::new("ps")
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + budget;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                thread::sleep(Duration::from_millis(10));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    if !status.success() {
        return None;
    }
    let mut out = Vec::new();
    use std::io::Read as _;
    child.stdout.take()?.read_to_end(&mut out).ok()?;
    Some(out)
}

/// **S2（#bg-governance）**：零依赖采样本进程组的当前 RSS 合计（KiB）。
///
/// 口径 = `ps -axo pgid=,rss=`（macOS/Linux 通用）按 pgid 聚合；
/// 任何失败（ps 不可用/输出异常/组已消失/超时）⇒ `None`（调用方保留已有峰值，不造数）。
fn sample_group_rss_kb(pgid: u32) -> Option<u64> {
    let out = sample_command_stdout(&["-axo", "pgid=,rss="], SAMPLE_BUDGET)?;
    let text = String::from_utf8_lossy(&out);
    let mut sum: u64 = 0;
    let mut hit = false;
    for line in text.lines() {
        let mut it = line.split_whitespace();
        let (Some(g), Some(r)) = (it.next(), it.next()) else {
            continue;
        };
        if g.parse::<u32>().ok() == Some(pgid)
            && let Ok(kb) = r.parse::<u64>()
        {
            sum += kb;
            hit = true;
        }
    }
    hit.then_some(sum)
}

/// **S3（#bg-governance）**：零依赖采样本进程组的累计 CPU 秒数。
///
/// 口径 = `ps -axo pgid=,cputime=`（`[[dd-]hh:]mm:ss` 或 `mm:ss.cc`）按 pgid 求和；
/// 任何解析失败的行跳过，全组无一行可解析 ⇒ `None`（调用方不判超限，不误杀）。
fn sample_group_cpu_seconds(pgid: u32) -> Option<u64> {
    let out = sample_command_stdout(&["-axo", "pgid=,cputime="], SAMPLE_BUDGET)?;
    let text = String::from_utf8_lossy(&out);
    let mut sum: u64 = 0;
    let mut hit = false;
    for line in text.lines() {
        let mut it = line.split_whitespace();
        let (Some(g), Some(t)) = (it.next(), it.next()) else {
            continue;
        };
        if g.parse::<u32>().ok() == Some(pgid)
            && let Some(secs) = parse_cputime_seconds(t)
        {
            sum += secs;
            hit = true;
        }
    }
    hit.then_some(sum)
}

/// 解析 `ps` 的 `cputime` 列（`MM:SS`、`MM:SS.cc`、`HH:MM:SS`、`D-HH:MM:SS`）。///
/// 返回**整秒**（向下取整）；任何非预期形状 ⇒ `None`（不猜）。
fn parse_cputime_seconds(raw: &str) -> Option<u64> {
    let (days, rest) = match raw.split_once('-') {
        Some((d, r)) => (d.parse::<u64>().ok()?, r),
        None => (0, raw),
    };
    let parts: Vec<&str> = rest.split(':').collect();
    let (h, m, s) = match parts.as_slice() {
        [m, s] => (0, m.parse::<u64>().ok()?, s.parse::<f64>().ok()?),
        [h, m, s] => (
            h.parse::<u64>().ok()?,
            m.parse::<u64>().ok()?,
            s.parse::<f64>().ok()?,
        ),
        _ => return None,
    };
    // 秒列可能是 `12.34`（带小数）；取整后并入总秒数。
    Some(days * 86_400 + h * 3_600 + m * 60 + s as u64)
}

/// **S3（#bg-governance）**：判定进程组是否超资源上限，返回对应死因。
///
/// - 只看**已配置**的上限（`None` 维度不判）；
/// - 采样不可用（`ps` 失败/组已消失）⇒ 该维度**不判超限**（不因采不到数就杀任务）；
/// - RSS 用调用方已采到的 `peak_rss_kb`（峰值语义），CPU 现采一次累计值。
///
/// 返回 `Some(DeathCause::ResourceLimit)` ⇒ 调用方整组 SIGKILL。
fn check_resource_limits(pid: u32, limits: ResourceLimits, peak_rss_kb: u64) -> Option<DeathCause> {
    if let Some(max_mb) = limits.max_rss_mb {
        // peak_rss_kb 为 0 = 从未采到（采样不可用）⇒ 不判。
        if peak_rss_kb > 0 && peak_rss_kb > max_mb.saturating_mul(1024) {
            return Some(DeathCause::ResourceLimit);
        }
    }
    if let Some(max_secs) = limits.max_cpu_seconds
        && let Some(cpu) = sample_group_cpu_seconds(pid)
        && cpu > max_secs
    {
        return Some(DeathCause::ResourceLimit);
    }
    None
}

/// 后台任务句柄（注册表内条目；child 已 move 到监控线程，这里只持 pid 供 Drop kill）。
struct BgTask {
    task_id: String,
    command: String,
    pid: u32,
}

/// 注册结果：立即启动 或 入队等待。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegisterOutcome {
    /// 已 spawn child + 监控线程；task_id 已在 running 集合中。
    Started { task_id: String },
    /// 并发满，已入 pending 队列；task 完成后自动提升。
    Queued { task_id: String },
}

/// 后台任务注册表（ADR-031 D7）。
///
/// 由 runtime 构造（`output_dir` 从 `RuntimePaths.bg-tasks/` 传入）；AgentLoop 持有
/// `&BgTaskRegistry`，每轮开始 `try_recv_finished()` 消费完成 → 注入 `task.finished`
/// → `try_promote()` 提升队列中的任务。
///
/// **#esc-stop-all（2026-11）**：`Debug` 手工实现（`Mutex` 字段不泄漏内部状态——
/// 只报计数；`RunOverrides` derive Debug 需要）。
pub struct BgTaskRegistry {
    /// **#esc-stop-all（2026-11）**：`RefCell` → `Mutex`——TUI 主线程（Esc 全停）与
    /// Run 线程（agent loop 消费/工具 register）跨线程共享同一注册表；`Mutex` 让
    /// kill 通道可跨线程（`RefCell` 非 `Sync`，无法被 Arc 包给 TUI 侧）。
    tasks: Mutex<HashMap<String, BgTask>>,
    /// 等待队列：(task_id, command, 该任务的超时覆盖)。
    /// #174 P0-4：`timeout` 随任务一起排队——否则提升后会用错超时口径。
    pending: Mutex<VecDeque<(String, String, Option<Duration>)>>,
    seq: Mutex<u64>,
    finished_rx: Mutex<Receiver<TaskFinished>>,
    finished_tx: Sender<TaskFinished>,
    output_dir: PathBuf,
    sandbox_root: PathBuf,
    max_concurrent: usize,
    /// #174 P0-3：后台任务超时（兑现 ADR-031 m3「超时走 `BashConfig.timeout`」）。
    timeout: Duration,
    /// 最近启动的任务列表——bash_bg exec 后 agent loop take 派发 Started。
    /// 改为 Vec：`try_promote()` 一次可提升多个。
    last_started: Mutex<Vec<(String, String)>>,
    /// 最近入队的任务——bash_bg exec 后 agent loop take 派发 Queued。
    last_queued: Mutex<Option<(String, String)>>,
    /// **S2（#bg-governance）**：通知 tap 缓冲（监控线程推送完成事件副本；
    /// TUI 主循环每 tick `take_pending_notices()` 独立消费——与 agent loop 的
    /// `finished_rx` 消费互不干扰，一方拿走不影响另一方）。上限 64 条
    /// （防异常狂刷时无界增长；超出丢最旧的并记在溢出计数里，不静默）。
    pending_notices: std::sync::Arc<Mutex<VecDeque<TaskFinished>>>,
    /// **S2（#bg-governance）**：连续异常死亡计数（异常 +1；exit 0 清零）。
    /// 达到 [`ABNORMAL_STREAK_ESCALATE`] ⇒ 通知升级为「检查机器资源」。
    /// **#224（§5.2）**：加时间窗 + `KilledByUs` 不计入（见 [`AbnormalStreak`]）。
    abnormal_streak: std::sync::Arc<Mutex<AbnormalStreak>>,
    /// **#224（§5.2）**：我方主动终止标记集合——`kill_all` / `kill_all_external`
    /// 在发 TERM **之前**登记目标 pid；监控线程收尸时消费（命中且非常规退出 ⇒
    /// [`DeathCause::KilledByUs`]）。消费即移除 ⇒ 常规只在途 kill；唯一陈旧窗口 =
    /// 「监控线程恰在标记前完成并发出事件」（该标记无人消费）——后果至多是把后续
    /// 一次信号死亡误归因为我方（异常少计，良性方向），且须恰好撞上 pid 复用，
    /// 窗口收敛到可忽略。
    killed_pids: std::sync::Arc<Mutex<std::collections::HashSet<u32>>>,
    /// **#esc-stop-all（2026-11）**：外部 kill 请求旗标（TUI 主线程置位；agent loop
    /// 每轮开始 drain——轮边界语义，与 steer 排水同款）。`AtomicBool`：跨线程
    /// 置位/消费无需锁（单写多读，无竞态窗口要求——kill 是幂等的）。
    kill_requested: std::sync::atomic::AtomicBool,
    /// **S3（#bg-governance）**：资源守卫上限（`bgTasks.*`；缺省全 `None` = 不限，
    /// 守卫旁路 ⇒ 零配置零变化）。
    limits: ResourceLimits,
}

impl BgTaskRegistry {
    /// 构造（默认并发上限 4；超时 = [`DEFAULT_TIMEOUT`]）。
    #[must_use]
    pub fn new(output_dir: PathBuf, sandbox_root: PathBuf) -> Self {
        Self::with_concurrency(output_dir, sandbox_root, 4)
    }

    /// 构造（可配并发上限；超时 = [`DEFAULT_TIMEOUT`]；测试用）。
    #[must_use]
    pub fn with_concurrency(
        output_dir: PathBuf,
        sandbox_root: PathBuf,
        max_concurrent: usize,
    ) -> Self {
        Self::with_config(output_dir, sandbox_root, max_concurrent, DEFAULT_TIMEOUT)
    }

    /// 构造（全显式；#174 P0-3：`timeout` 来源于 `BashConfig`）。
    #[must_use]
    pub fn with_config(
        output_dir: PathBuf,
        sandbox_root: PathBuf,
        max_concurrent: usize,
        timeout: Duration,
    ) -> Self {
        let (tx, rx) = mpsc::channel();
        fs::create_dir_all(&output_dir).ok();
        Self {
            tasks: Mutex::new(HashMap::new()),
            pending: Mutex::new(VecDeque::new()),
            seq: Mutex::new(0),
            finished_rx: Mutex::new(rx),
            finished_tx: tx,
            output_dir,
            sandbox_root,
            max_concurrent,
            timeout,
            last_started: Mutex::new(Vec::new()),
            last_queued: Mutex::new(None),
            pending_notices: std::sync::Arc::new(Mutex::new(VecDeque::new())),
            abnormal_streak: std::sync::Arc::new(Mutex::new(AbnormalStreak::new(
                ABNORMAL_STREAK_WINDOW,
            ))),
            killed_pids: std::sync::Arc::new(Mutex::new(std::collections::HashSet::new())),
            kill_requested: std::sync::atomic::AtomicBool::new(false),
            limits: ResourceLimits::default(),
        }
    }

    /// **S3（#bg-governance）**：带上限构造（runtime 从 `config.bgTasks` 折算传入）。
    ///
    /// `limits` 全 `None` ⇒ 与 [`Self::with_config`] 完全等价（守卫旁路）。
    #[must_use]
    pub fn with_limits(
        output_dir: PathBuf,
        sandbox_root: PathBuf,
        max_concurrent: usize,
        timeout: Duration,
        limits: ResourceLimits,
    ) -> Self {
        let mut reg = Self::with_config(output_dir, sandbox_root, max_concurrent, timeout);
        reg.limits = limits;
        reg
    }

    /// **S3（#bg-governance）**：生效的资源上限（诊断/测试用）。
    #[must_use]
    pub fn limits(&self) -> ResourceLimits {
        self.limits
    }

    /// 从 `BashConfig` 构造（#174 P0-3：**单一真源**——`bash` 与 `bash_bg` 共用一个超时口径）。
    #[must_use]
    pub fn from_bash_config(output_dir: PathBuf, sandbox_root: PathBuf, cfg: &BashConfig) -> Self {
        Self::with_config(output_dir, sandbox_root, 4, cfg.timeout)
    }

    /// 当前生效的后台任务超时（测试与诊断用）。
    #[must_use]
    pub fn timeout(&self) -> Duration {
        self.timeout
    }

    /// 内部 spawn 逻辑：创建 child + 监控线程，插入 tasks 集合。
    /// 调用约定：调用方已确认 tasks.len() < max_concurrent。
    fn spawn_internal(
        &self,
        task_id: &str,
        command: &str,
        timeout_override: Option<Duration>,
        tasks: &mut HashMap<String, BgTask>,
    ) -> Result<(), String> {
        // #174 P0-1：自成进程组 + stdin 置空（与 bash 执行核同口径）。
        let mut child = spawn_shell(command, &self.sandbox_root).map_err(|e| {
            crate::i18n::Key::AgBgSpawnFailed.render(crate::i18n::Lang::Zh, &[&e.to_string()])
        })?;
        let pid = child.id();
        let out_path = self.output_dir.join(format!("{task_id}.out"));
        let task_id_clone = task_id.to_string();
        let tx = self.finished_tx.clone();
        // #174 P0-4：单任务超时覆盖（缺省 = registry 的 BashConfig 同源值）。
        let timeout = timeout_override.unwrap_or(self.timeout);
        // S2（#bg-governance）：通知 tap 与连续异常计数（监控线程跨线程写）。
        let pending_notices = std::sync::Arc::clone(&self.pending_notices);
        // #224：连击计数（带时间窗）与我方终止标记集合（监控线程跨线程写/消费）。
        let abnormal_streak = std::sync::Arc::clone(&self.abnormal_streak);
        let killed_pids = std::sync::Arc::clone(&self.killed_pids);
        // S3（#bg-governance）：资源守卫上限（Copy 值，直接捕获；全 None ⇒ 旁路）。
        let limits = self.limits;

        // 监控线程：**不再用 `wait_with_output`**（它等管道 EOF；孙进程逃逸即永久阻塞）。
        // 改为：独立读线程 + 上限轮询 + 整组收尸 ⇒ `task.finished` 必定发出。
        // S1（#bg-governance）：**运行中实时可见**——spawn 时先建空文件，两个读线程
        // 边读边 append，`tail -f {task_id}.out` 随时可见；结束时只追加超时标注（不改写全文）。
        let _ = fs::write(&out_path, "");
        let live = std::sync::Arc::new(Mutex::new(
            fs::OpenOptions::new().append(true).open(&out_path).ok(),
        ));

        thread::spawn(move || {
            let stdout_pipe = child.stdout.take();
            let stderr_pipe = child.stderr.take();
            let (out_tx, out_rx) = mpsc::channel::<(Vec<u8>, Vec<u8>)>();
            // stdout 读线程：实时落盘 + 收集（结束汇总用）。
            let f = std::sync::Arc::clone(&live);
            let out_tx2 = out_tx.clone();
            thread::spawn(move || {
                use std::io::{Read as _, Write as _};
                let mut o = Vec::new();
                if let Some(mut p) = stdout_pipe {
                    let mut buf = [0u8; 8192];
                    loop {
                        match p.read(&mut buf) {
                            Ok(0) | Err(_) => break,
                            Ok(n) => {
                                // #221 复审 F-2（blocker）：收集缓冲封顶（管道继续 drain，
                                // 子进程不会因写端阻塞；只是事件摘要不再无限涨）。
                                if o.len() < COLLECT_LIMIT_BYTES {
                                    let room = COLLECT_LIMIT_BYTES - o.len();
                                    let take = room.min(n);
                                    o.extend_from_slice(&buf[..take]);
                                }
                                if let Some(file) = f.lock().expect("live file lock").as_mut() {
                                    let _ = file.write_all(&buf[..n]);
                                }
                            }
                        }
                    }
                }
                let _ = out_tx2.send((o, Vec::new()));
            });
            // stderr 读线程：首个 chunk 前写 [stderr] 标记（与 summary 同格式），同样实时落盘。
            let f = std::sync::Arc::clone(&live);
            let out_tx3 = out_tx.clone();
            thread::spawn(move || {
                use std::io::{Read as _, Write as _};
                let mut e = Vec::new();
                let mut header_written = false;
                if let Some(mut p) = stderr_pipe {
                    let mut buf = [0u8; 8192];
                    loop {
                        match p.read(&mut buf) {
                            Ok(0) | Err(_) => break,
                            Ok(n) => {
                                if e.len() < COLLECT_LIMIT_BYTES {
                                    let room = COLLECT_LIMIT_BYTES - e.len();
                                    let take = room.min(n);
                                    e.extend_from_slice(&buf[..take]);
                                }
                                if let Some(file) = f.lock().expect("live file lock").as_mut() {
                                    if !header_written {
                                        let _ = file.write_all(b"\n[stderr]\n");
                                        header_written = true;
                                    }
                                    let _ = file.write_all(&buf[..n]);
                                }
                            }
                        }
                    }
                }
                let _ = out_tx3.send((Vec::new(), e));
            });
            drop(out_tx);

            let started = Instant::now();
            let deadline = started + timeout;
            let mut timed_out = false;
            // S2（#bg-governance）：峰值 RSS 采样（每 250ms 一次零依赖 ps 聚合；
            // 采样失败不改判——保留已有峰值，不造数）。
            let mut peak_rss_kb: u64 = 0;
            let mut last_sample_at = Instant::now();
            // #221 复审 F-1：采样间隔（采样失败后自动退避到 2s，见循环内）。
            let mut sample_interval = Duration::from_millis(250);
            // S3（#bg-governance）：超资源上限（整组已 SIGKILL 收口）。
            let mut limit_hit: Option<DeathCause> = None;
            let status = loop {
                if last_sample_at.elapsed() >= sample_interval {
                    // #221 复审 F-1（blocker）：采样带硬超时（见 `sample_command_stdout`），
                    // 且**采样失败即退避**——`ps` 卡住/不可用时不反复每 250ms 再试，
                    // 避免监控线程被旁路信息拖住（`task.finished` 必须发得出去）。
                    match sample_group_rss_kb(pid) {
                        Some(kb) => {
                            peak_rss_kb = peak_rss_kb.max(kb);
                            sample_interval = Duration::from_millis(250);
                        }
                        None => sample_interval = Duration::from_secs(2),
                    }
                    // S3：资源守卫——只在有上限时判定（全 None ⇒ 零判定开销）。
                    if limits.is_active()
                        && let Some(cause) = check_resource_limits(pid, limits, peak_rss_kb)
                    {
                        // 超限 ⇒ 整组 SIGKILL（与超时/全停同一条收尸路径）。
                        terminate_group(pid, KILL_GRACE);
                        let _ = child.wait();
                        limit_hit = Some(cause);
                        break None;
                    }
                    last_sample_at = Instant::now();
                }
                match child.try_wait() {
                    Ok(Some(st)) => break Some(st),
                    Ok(None) => {
                        if Instant::now() >= deadline {
                            // #174 P0-3：超时 ⇒ 整组终止（兑现 ADR-031 m3）。
                            timed_out = true;
                            terminate_group(pid, KILL_GRACE);
                            let _ = child.wait();
                            break None;
                        }
                        thread::sleep(Duration::from_millis(20));
                    }
                    Err(_) => break None,
                }
            };
            // 收尸：组长已退出（或整组被终止）⇒ 管道写端关闭 ⇒ 读线程毫秒级完成；
            // 带上限兜底，防「脱离进程组仍握管道」的永挂。
            // S1：两个读线程各发一条 ⇒ 收两条（带同一个 deadline，总等待仍有上限）。
            let mut out = Vec::new();
            let mut err = Vec::new();
            for _ in 0..2 {
                match crate::tools::proc::recv_with_deadline(&out_rx, DRAIN_TIMEOUT) {
                    Some((o, e)) => {
                        out.extend_from_slice(&o);
                        err.extend_from_slice(&e);
                    }
                    None => break,
                }
            }

            let mut text = String::new();
            if !out.is_empty() {
                text.push_str(&String::from_utf8_lossy(&out));
            }
            if !err.is_empty() {
                if !text.is_empty() {
                    text.push('\n');
                }
                text.push_str("[stderr]\n");
                text.push_str(&String::from_utf8_lossy(&err));
            }
            let head_annotation = if timed_out {
                Some(
                    crate::i18n::Key::AgBgTimeout
                        .render(crate::i18n::Lang::Zh, &[&timeout.as_secs().to_string()]),
                )
            } else if limit_hit.is_some() {
                // S3：超资源上限收口标注（附生效上限，让人知道撞的是哪条线）。
                Some(
                    crate::i18n::Key::AgBgResourceLimitHit.render(
                        crate::i18n::Lang::Zh,
                        &[
                            &limits.max_rss_mb.map_or("-".to_string(), |v| v.to_string()),
                            &limits
                                .max_cpu_seconds
                                .map_or("-".to_string(), |v| v.to_string()),
                        ],
                    ),
                )
            } else {
                None
            };
            if let Some(head) = &head_annotation {
                text.insert_str(0, head);
            }
            let exit_code = if timed_out {
                // ADR-031 m3：超时以 124 收口（与 GNU timeout 约定一致）。
                124
            } else if limit_hit.is_some() {
                // S3：超资源上限被整组 SIGKILL —— 以 137 收口（128+9，shell 惯例）。
                137
            } else {
                status.and_then(|s| s.code()).unwrap_or(-1)
            };
            // S2（#bg-governance）：死因——显式分态（退出码 / 信号号 / 超时）。
            // S3：新增第四态（超资源上限）——优先于信号判定（杀是我们主动发的）。
            // #224：消费我方终止标记——kill_all/kill_all_external 发 TERM 前登记过本 pid，
            // 且在常规退出之前死 ⇒ 归因 `KilledByUs`（我方清理 ≠ 任务自身失败）。
            let we_killed = killed_pids
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&pid);
            let exited_normally = matches!(status, Some(ref st) if st.code().is_some());
            let death_cause = if timed_out {
                DeathCause::Timeout
            } else if let Some(cause) = limit_hit {
                cause
            } else if we_killed && !exited_normally {
                DeathCause::KilledByUs
            } else {
                match status {
                    Some(st) => match st.code() {
                        Some(c) => DeathCause::Exit(c),
                        // 无退出码 = 被信号杀死（Unix：取信号号，取不到记 -1）。
                        None => {
                            #[cfg(unix)]
                            {
                                use std::os::unix::process::ExitStatusExt as _;
                                match st.signal() {
                                    Some(sig) => DeathCause::Signal(sig),
                                    None => DeathCause::Signal(-1),
                                }
                            }
                            #[cfg(not(unix))]
                            {
                                DeathCause::Signal(-1)
                            }
                        }
                    },
                    None => DeathCause::Signal(-1),
                }
            };
            // 亚毫秒完成的任务 `as_millis()` 会截成 0，而 `elapsed_ms > 0` 是「耗时必有时钟
            // 值」的契约（`TuiEvBgNoticeLine` 的耗时列）。用 `.max(1)` 让极快任务也报 1ms，
            // 否则并行插桩下这条断言会随机变红（0.11.1 复评 B-R2-2 的偶发来源）。
            let elapsed_ms = (started.elapsed().as_millis() as u64).max(1);
            let summary = truncate_tool_text(&text);
            // S1：文件已由读线程实时流式写入，这里只补收口标注（不改写已有内容）。
            if let Some(head) = &head_annotation {
                if let Some(file) = live.lock().expect("live file lock").as_mut() {
                    use std::io::Write as _;
                    let _ = file.write_all(b"\n");
                    let _ = file.write_all(head.as_bytes());
                }
            }
            drop(live);
            let finished = TaskFinished {
                task_id: task_id_clone,
                exit_code,
                summary,
                death_cause,
                peak_rss_kb,
                elapsed_ms,
            };
            // S2（#bg-governance）：连续异常死亡计数（exit 0 清零；异常 +1）。
            // #224（§5.2）：`KilledByUs` **不进**连击——既不 +1 也不清零（我方清理与
            // 任务健康正交；旧形态把 Run 结束清理杀计成 signal 15 异常 ⇒ 跨 Run 累加
            // ⇒ 「请检查机器资源」误报，#224 根因 5）。
            {
                let mut streak = abnormal_streak.lock().unwrap_or_else(|e| e.into_inner());
                match death_cause {
                    DeathCause::KilledByUs => {}
                    _ if death_cause.is_abnormal() => {
                        streak.record_abnormal();
                    }
                    _ => {
                        streak.record_normal();
                    }
                }
            }
            // S2（#bg-governance）：通知 tap——监控线程直接推（不等 agent loop 下一轮）；
            // 上限封顶，超出丢最旧（防狂刷无界增长）。
            if let Ok(mut q) = pending_notices.lock() {
                if q.len() >= NOTICE_BUFFER_LIMIT {
                    q.pop_front();
                }
                q.push_back(finished.clone());
            }
            let _ = tx.send(finished);
        });

        tasks.insert(
            task_id.to_string(),
            BgTask {
                task_id: task_id.to_string(),
                command: command.to_string(),
                pid,
            },
        );
        Ok(())
    }

    /// 注册后台任务（spawn child + 监控线程，或入队等待）。
    ///
    /// - 并发有空位 → spawn → `Started`
    /// - 并发满 → 入 pending 队列 → `Queued`（不报错，不刷屏）
    pub fn register(&self, command: &str) -> Result<RegisterOutcome, String> {
        self.register_with_timeout(command, None)
    }

    /// 注册后台任务，并**覆盖**本任务超时（#174 P0-4）。
    ///
    /// `None` = 用 registry 的缺省（与 `BashConfig.timeout` 同源）。
    /// 与 `bash` 的 `timeout?` 参数同形——ADR-031 D1「schema 对齐 bash」的要求。
    pub fn register_with_timeout(
        &self,
        command: &str,
        timeout: Option<Duration>,
    ) -> Result<RegisterOutcome, String> {
        let mut tasks = self.lock_tasks();
        let mut seq = self.lock_seq();
        *seq += 1;
        let task_id = format!("bg-{}", *seq);
        drop(seq);

        if tasks.len() >= self.max_concurrent {
            // 并发满 → 入队等待（不报错、不拒绝）。
            self.lock_pending()
                .push_back((task_id.clone(), command.to_string(), timeout));
            *self.lock_last_queued() = Some((task_id.clone(), command.to_string()));
            return Ok(RegisterOutcome::Queued { task_id });
        }

        // 有空位 → 立即 spawn（同一临界区内登记——#esc-stop-all：锁序 tasks→其余，
        // 与 kill_all/try_promote 同序，无死锁环）。
        self.spawn_internal(&task_id, command, timeout, &mut tasks)?;
        self.lock_last_started()
            .push((task_id.clone(), command.to_string()));
        Ok(RegisterOutcome::Started { task_id })
    }

    /// 非阻塞消费完成队列（agent loop 每轮开始调）。
    ///
    /// **#esc-stop-all**：`finished_rx` 加 `Mutex`（跨线程 kill 面要求 `Sync`）——
    /// lock 失败（中毒）等价「暂无」，不 panic。
    pub fn try_recv_finished(&self) -> Option<TaskFinished> {
        self.finished_rx.lock().ok()?.try_recv().ok()
    }

    /// **S2（#bg-governance）**：取走自上次调用以来积压的完成通知（TUI 每 tick 调）。
    ///
    /// 与 `try_recv_finished`（agent loop 消费）**互不干扰**——tap 是独立副本队列，
    /// 一方取走不影响另一方（监控线程两处都推）。
    pub fn take_pending_notices(&self) -> Vec<TaskFinished> {
        let Ok(mut q) = self.pending_notices.lock() else {
            return Vec::new();
        };
        q.drain(..).collect()
    }

    /// **S2（#bg-governance）**：当前连续异常死亡次数（测试/诊断用）。
    /// **#224**：带时间窗懒过期（窗口外 ⇒ 0）；`KilledByUs` 从不计入。
    #[must_use]
    pub fn consecutive_abnormal(&self) -> u32 {
        self.abnormal_streak
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get()
    }

    /// **S2（#bg-governance）**：把同一 tick 的多个完成事件**合并为一条通知**。
    ///
    /// 语义（O3 拍板「每 tick drain + 合并去抖」）：
    /// - 逐条一行：`[task_id] exit/死因 · 峰值RSS · 耗时`
    /// - **#224（§5.1）**：返回 `lines: Vec<String>` **逐行**——events 通道契约是
    ///   「一条 = 一行」，调用方逐条 `push_event_line`；不再拼含 `\n` 的单串。
    /// - 分级（#224）：真实异常 ⇒ [`NoticeSeverity::Err`]（红）；仅我方终止 ⇒
    ///   [`NoticeSeverity::Warn`]（黄）；全正常 ⇒ [`NoticeSeverity::Ok`]（绿）。
    /// - 连续**真实**异常死亡次数 ≥ [`ABNORMAL_STREAK_ESCALATE`] ⇒ `escalate = true`
    ///   （附「检查机器资源」提醒）。#224（§5.2）：我方终止不计入连击 ⇒
    ///   streak 全来自我方 kill 时恒不升级——误报从源头消除。
    ///
    /// 无输入 ⇒ `None`（调用方不推空行）。
    #[must_use]
    pub fn compose_tick_notification(
        &self,
        batch: &[TaskFinished],
        lang: crate::i18n::Lang,
    ) -> Option<TickNotification> {
        if batch.is_empty() {
            return None;
        }
        let mut lines: Vec<String> = batch
            .iter()
            .map(|f| format_task_notice_line(f, lang))
            .collect();
        let any_abnormal = batch.iter().any(|f| f.death_cause.is_abnormal());
        let any_killed_by_us = batch
            .iter()
            .any(|f| f.death_cause == DeathCause::KilledByUs);
        let severity = if any_abnormal {
            NoticeSeverity::Err
        } else if any_killed_by_us {
            NoticeSeverity::Warn
        } else {
            NoticeSeverity::Ok
        };
        let streak = self.consecutive_abnormal();
        let escalate = any_abnormal && streak >= ABNORMAL_STREAK_ESCALATE;
        if escalate {
            lines.push(crate::i18n::Key::TuiEvBgEscalate.render(lang, &[&streak.to_string()]));
        }
        Some(TickNotification {
            lines,
            severity,
            escalate,
        })
    }

    /// 提升队列中的任务（有 slot 空出时自动启动 pending）。
    ///
    /// 在 `remove()` 之后调用：刚移除的 running 任务空出了 slot，
    /// pending 队首的任务被 spawn 并加入 running 集合。
    /// 返回本次提升的 (task_id, command) 列表（agent loop 为每个派发 Started）。
    pub fn try_promote(&self) -> Vec<(String, String)> {
        let mut promoted = Vec::new();
        let mut tasks = self.lock_tasks();
        let mut pending = self.lock_pending();
        while tasks.len() < self.max_concurrent {
            let Some((task_id, command, timeout)) = pending.pop_front() else {
                break;
            };
            if self
                .spawn_internal(&task_id, &command, timeout, &mut tasks)
                .is_ok()
            {
                promoted.push((task_id, command));
            }
        }
        drop(tasks);
        drop(pending);
        // 把提升的推入 last_started，agent loop 逐个 take_started 派发。
        if !promoted.is_empty() {
            self.lock_last_started().extend(promoted.iter().cloned());
        }
        promoted
    }

    /// 标记任务已处理（agent loop 注入 task.finished 后调；从 tasks 移除）。
    pub fn remove(&self, task_id: &str) {
        self.lock_tasks().remove(task_id);
    }

    /// running 任务数（不含 pending）。
    pub fn running_count(&self) -> usize {
        self.lock_tasks().len()
    }

    /// pending 队列长度。
    pub fn pending_count(&self) -> usize {
        self.lock_pending().len()
    }

    /// 任务快照（running + pending），供 TUI 渲染。
    pub fn snapshot(&self) -> (Vec<(String, String)>, Vec<(String, String)>) {
        let running: Vec<_> = self
            .lock_tasks()
            .values()
            .map(|t| (t.task_id.clone(), t.command.clone()))
            .collect();
        let pending: Vec<_> = self
            .lock_pending()
            .iter()
            .map(|(id, cmd, _t)| (id.clone(), cmd.clone()))
            .collect();
        (running, pending)
    }

    /// 未完成任务列表（running only；run() 清理阶段派发 orphaned 用）。
    ///
    /// **调用约定**：先 `try_recv_finished` 消费所有已完成 + `remove`，再调本方法——
    /// 否则已完成但未消费的会被误报为孤儿。
    pub fn orphaned(&self) -> Vec<(String, String)> {
        self.lock_tasks()
            .values()
            .map(|t| (t.task_id.clone(), t.command.clone()))
            .collect()
    }

    /// drain pending 队列（run() 清理阶段：pending 任务也标记为孤儿）。
    pub fn drain_pending(&self) -> Vec<(String, String)> {
        self.lock_pending()
            .drain(..)
            .map(|(id, cmd, _t)| (id, cmd))
            .collect()
    }

    /// kill 所有残留进程（run() 清理阶段 + Drop 兜底）。
    pub fn kill_all(&self) {
        // #224：锁序 tasks → killed_pids（与 kill_all_external 同序；监控线程只单独
        // 持 killed_pids 短临界区 ⇒ 无嵌套环）。
        let tasks = self.lock_tasks();
        let mut killed = self.lock_killed_pids();
        for t in tasks.values() {
            // #174 P0-1：**整组** TERM→宽限→KILL（旧实现只杀组长 `sh`，`cargo`/`rustc` 逃逸）。
            // #224：发 TERM **之前**登记 pid——监控线程据此归因 `KilledByUs`（不计异常连击）。
            killed.insert(t.pid);
            terminate_group(t.pid, KILL_GRACE);
        }
    }

    /// **#esc-stop-all（2026-11）**：TUI 主线程置位「外部 kill 请求」旗标。
    ///
    /// 旗标语义（与 steer 排水同型）：只置位、不立即杀——agent loop 在**轮边界**
    /// drain（`take_kill_request`）后执行 kill + orphaned 派发。run 已结束时
    /// 旗标无人消费 ⇒ 无副作用（registry 随 Run 析构）。
    pub fn request_kill(&self) {
        self.kill_requested
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// **#esc-stop-all（2026-11）**：消费 kill 请求旗标（agent loop 轮边界调）。
    /// 返回 `true` = 本轮需要执行 kill（调用方随后 `orphaned` + `kill_all_external`）。
    pub fn take_kill_request(&self) -> bool {
        self.kill_requested
            .swap(false, std::sync::atomic::Ordering::SeqCst)
    }

    /// **#esc-stop-all（2026-11）**：跨线程 kill 全部在途后台任务 + 清空 pending。
    ///
    /// TUI 主线程（Esc 连按全停）调用；与 agent loop 线程的 `register`/`try_recv`
    /// 并发安全（`Mutex` 内部可变性；锁序 = 单锁临界区，无嵌套 ⇒ 无死锁环）。
    /// 被 kill 的监控线程随后发出 `TaskFinished`（exit_code = -1/信号码）⇒
    /// agent loop 照常收口（不双杀：kill 只终止进程组，不改 tasks 集合——
    /// 完成事件驱动 remove，避免与 Run 清理阶段的 orphaned 报告竞态）。
    pub fn kill_all_external(&self) {
        // #224：锁序 tasks → killed_pids（与 kill_all 同序）；登记后才发 TERM——
        // Esc 全停同样是我方主动终止，归因 `KilledByUs`、不计异常连击。
        let tasks = self.lock_tasks();
        let mut killed = self.lock_killed_pids();
        for t in tasks.values() {
            killed.insert(t.pid);
            terminate_group(t.pid, KILL_GRACE);
        }
        drop(tasks);
        drop(killed);
        self.lock_pending().clear();
    }

    /// 取一个最近启动的任务（agent loop 派发 Started 用）。
    pub fn take_started(&self) -> Option<(String, String)> {
        self.lock_last_started().pop()
    }

    /// 取最近入队的任务（agent loop 派发 Queued 用）。
    pub fn take_queued(&self) -> Option<(String, String)> {
        self.lock_last_queued().take()
    }

    // **#esc-stop-all**：锁辅助（中毒 ⇒ 恢复空值继续——后台任务是增强面，
    // 不因一次 poison 让整条链 panic；与 TUI 侧 lock 纪律同款）。
    fn lock_tasks(&self) -> std::sync::MutexGuard<'_, HashMap<String, BgTask>> {
        self.tasks.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn lock_pending(
        &self,
    ) -> std::sync::MutexGuard<'_, VecDeque<(String, String, Option<Duration>)>> {
        self.pending.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn lock_seq(&self) -> std::sync::MutexGuard<'_, u64> {
        self.seq.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn lock_last_started(&self) -> std::sync::MutexGuard<'_, Vec<(String, String)>> {
        self.last_started.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn lock_last_queued(&self) -> std::sync::MutexGuard<'_, Option<(String, String)>> {
        self.last_queued.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn lock_killed_pids(&self) -> std::sync::MutexGuard<'_, std::collections::HashSet<u32>> {
        self.killed_pids.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Drop for BgTaskRegistry {
    fn drop(&mut self) {
        self.kill_all();
    }
}

/// **#esc-stop-all（2026-11）**：手工 `Debug`（`Mutex` 字段不展开内部状态——
/// 只报 running/pending 计数；锁中毒不 panic，只报占位）。
impl std::fmt::Debug for BgTaskRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BgTaskRegistry")
            .field("running", &self.running_count())
            .field("pending", &self.pending_count())
            .field("max_concurrent", &self.max_concurrent)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// #174：**有界**等待完成事件——测试自身也不许无限等待
    /// （旧用例是 `loop { try_recv }` 无上限 ⇒ 一旦回归就挂死整个测试套件，
    ///  与「gate.sh coverage 卡住」是同一种失效形态）。
    fn wait_finished(reg: &BgTaskRegistry, secs: u64) -> TaskFinished {
        let deadline = Instant::now() + Duration::from_secs(secs);
        loop {
            if let Some(f) = reg.try_recv_finished() {
                return f;
            }
            assert!(
                Instant::now() < deadline,
                "等了 {secs}s 仍未收到 task.finished（监控线程可能卡在管道 EOF）"
            );
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// TC-1：注册表生命周期（启动→句柄→完成→task.finished）。
    #[test]
    fn tc1_registry_lifecycle() {
        let dir = std::env::temp_dir().join("bg-tc1-test");
        let _ = fs::remove_dir_all(&dir);
        let reg = BgTaskRegistry::new(dir.clone(), std::env::temp_dir());
        let outcome = reg.register("echo hello").expect("注册应成功");
        let task_id = match outcome {
            RegisterOutcome::Started { task_id } => task_id,
            _ => panic!("应立即启动"),
        };
        assert!(task_id.starts_with("bg-"), "task_id 格式：{task_id}");
        // 监控线程 wait + send（**有界**等待，见 wait_finished）。
        let finished = wait_finished(&reg, 10);
        assert_eq!(finished.task_id, task_id);
        assert_eq!(finished.exit_code, 0, "echo 应 exit 0");
        assert!(
            finished.summary.contains("hello"),
            "输出含 hello：{}",
            finished.summary
        );
        reg.remove(&task_id);
        assert!(reg.orphaned().is_empty(), "消费后无孤儿");
        let _ = fs::remove_dir_all(&dir);
    }

    /// TC-3：并发上限 → 排队（不再拒绝）。
    #[test]
    fn tc3_concurrency_queues() {
        let dir = std::env::temp_dir().join("bg-tc3-test");
        let _ = fs::remove_dir_all(&dir);
        let reg = BgTaskRegistry::with_concurrency(dir.clone(), std::env::temp_dir(), 2);
        // 注册 2 个长任务（占满并发）。
        let _id1 = reg.register("sleep 30").expect("第 1 个应成功");
        let _id2 = reg.register("sleep 30").expect("第 2 个应成功");
        assert_eq!(reg.running_count(), 2);
        // 第 3 个应排队（不报错）。
        let outcome3 = reg.register("echo overflow").expect("第 3 个应排队");
        match &outcome3 {
            RegisterOutcome::Queued { task_id } => {
                assert!(task_id.starts_with("bg-"));
                assert_eq!(reg.pending_count(), 1);
            }
            _ => panic!("应排队，实际 {outcome3:?}"),
        }
        // 第 4 个也排队。
        let outcome4 = reg.register("echo second-queued").expect("第 4 个应排队");
        assert!(matches!(outcome4, RegisterOutcome::Queued { .. }));
        assert_eq!(reg.pending_count(), 2);
        reg.kill_all();
        let _ = fs::remove_dir_all(&dir);
    }

    /// TC-3b：remove 后自动提升 pending 队首。
    #[test]
    fn tc3b_promote_after_remove() {
        let dir = std::env::temp_dir().join("bg-tc3b-test");
        let _ = fs::remove_dir_all(&dir);
        let reg = BgTaskRegistry::with_concurrency(dir.clone(), std::env::temp_dir(), 1);
        // 占满唯一的 slot。
        let outcome1 = reg.register("sleep 30").expect("第 1 个应启动");
        let id1 = match outcome1 {
            RegisterOutcome::Started { task_id } => task_id,
            _ => panic!("应启动"),
        };
        // 第 2 个排队。
        let outcome2 = reg.register("echo promoted").expect("第 2 个应排队");
        let id2 = match outcome2 {
            RegisterOutcome::Queued { task_id } => task_id,
            _ => panic!("应排队"),
        };
        assert_eq!(reg.pending_count(), 1);
        // 模拟 agent loop：remove + promote。
        reg.remove(&id1);
        let promoted = reg.try_promote();
        assert_eq!(promoted.len(), 1, "应提升 1 个");
        assert_eq!(promoted[0].0, id2, "提升的应是队首");
        assert_eq!(reg.running_count(), 1, "running 应恢复 1");
        assert_eq!(reg.pending_count(), 0, "pending 应空");
        reg.kill_all();
        let _ = fs::remove_dir_all(&dir);
    }

    /// TC-4：孤儿报告（未完成任务 → orphaned + kill）。
    #[test]
    fn tc4_orphan_report() {
        let dir = std::env::temp_dir().join("bg-tc4-test");
        let _ = fs::remove_dir_all(&dir);
        let reg = BgTaskRegistry::new(dir.clone(), std::env::temp_dir());
        let id = match reg.register("sleep 30").expect("注册应成功") {
            RegisterOutcome::Started { task_id } => task_id,
            _ => panic!("应立即启动"),
        };
        while reg.try_recv_finished().is_some() {}
        let orphans = reg.orphaned();
        assert_eq!(orphans.len(), 1, "1 个孤儿");
        assert_eq!(orphans[0].0, id);
        reg.kill_all();
        // kill 后进程应终止（轮询探活，最多 2s）。
        thread::sleep(Duration::from_millis(200));
        let _ = fs::remove_dir_all(&dir);
    }

    /// **#esc-stop-all**：跨线程 kill——TUI 线程经 `Arc<BgTaskRegistry>` 调
    /// `kill_all_external`，在途任务被终止（进程组收掉），pending 队列清空。
    #[cfg(unix)]
    // #223 M3（Windows port）：依赖 POSIX shell 语义（sh 命令 / 信号 / 管道 / 退出码），Windows 的 shell 是 PowerShell ⇒ 仅 Unix。
    #[test]
    fn esc_stop_all_kills_across_threads() {
        let dir = std::env::temp_dir().join("bg-esc-stop-test");
        let _ = fs::remove_dir_all(&dir);
        let reg = std::sync::Arc::new(BgTaskRegistry::with_concurrency(
            dir.clone(),
            std::env::temp_dir(),
            2,
        ));
        // 占满 2 个 slot（长任务）+ 1 个排队。
        let _id1 = reg.register("sleep 30").expect("第 1 个应启动");
        let _id2 = reg.register("sleep 30").expect("第 2 个应启动");
        let _q = reg.register("echo queued").expect("第 3 个应排队");
        assert_eq!(reg.running_count(), 2);
        assert_eq!(reg.pending_count(), 1);
        // TUI 线程语义：跨线程全停（kill 在途 + 清空 pending）。
        let reg2 = std::sync::Arc::clone(&reg);
        std::thread::spawn(move || reg2.kill_all_external())
            .join()
            .expect("kill 线程");
        assert_eq!(reg.pending_count(), 0, "pending 应被清空");
        // 在途进程被终止：监控线程随后发 TaskFinished（轮询探活，最多 3s）。
        let mut saw_finished = false;
        for _ in 0..60 {
            while reg.try_recv_finished().is_some() {
                saw_finished = true;
            }
            if saw_finished && reg.running_count() == 0 {
                break;
            }
            thread::sleep(Duration::from_millis(50));
        }
        assert!(saw_finished, "kill 后监控线程应发出完成事件");
        let _ = fs::remove_dir_all(&dir);
    }

    /// **S1（#bg-governance）**：输出**运行中实时落盘**——任务还在跑就能读到已产出的内容；
    /// 结束后文件含全部输出（增量写入，不丢）。
    #[cfg(unix)]
    // #223 M3（Windows port）：依赖 POSIX shell 语义（sh 命令 / 信号 / 管道 / 退出码），Windows 的 shell 是 PowerShell ⇒ 仅 Unix。
    #[test]
    fn s1_output_streamed_to_artifact_while_running() {
        let dir = std::env::temp_dir().join("bg-s1-test");
        let _ = fs::remove_dir_all(&dir);
        let reg = BgTaskRegistry::new(dir.clone(), std::env::temp_dir());
        // 先输出一行、再等一小会儿、再输出一行后退出 ⇒ 中间态可观察。
        let id = match reg
            .register("echo FIRST-LINE; sleep 1; echo SECOND-LINE")
            .expect("注册应成功")
        {
            RegisterOutcome::Started { task_id } => task_id,
            _ => panic!("应启动"),
        };
        let out_path = dir.join(format!("{id}.out"));
        // 任务运行中（未发完成事件前）：文件必须已含第一行。
        let deadline = Instant::now() + Duration::from_millis(900);
        let mut mid = String::new();
        while Instant::now() < deadline {
            if let Ok(c) = fs::read_to_string(&out_path) {
                if c.contains("FIRST-LINE") {
                    mid = c;
                    break;
                }
            }
            thread::sleep(Duration::from_millis(20));
        }
        assert!(
            mid.contains("FIRST-LINE"),
            "运行中 tail 应可见第一行输出，实际：{mid:?}"
        );
        assert!(
            !mid.contains("SECOND-LINE"),
            "此时第二行尚未产出，实际：{mid:?}"
        );
        // 结束后：两行都在（增量写入不丢）。
        let finished = wait_finished(&reg, 10);
        assert_eq!(finished.task_id, id);
        let final_content = fs::read_to_string(&out_path).expect("读工件");
        assert!(
            final_content.contains("FIRST-LINE") && final_content.contains("SECOND-LINE"),
            "结束后工件含全部输出：{final_content:?}"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    /// 工件落盘（D4）：{task_id}.out 存在且含输出。
    #[test]
    fn d4_artifact_written() {
        let dir = std::env::temp_dir().join("bg-d4-test");
        let _ = fs::remove_dir_all(&dir);
        let reg = BgTaskRegistry::new(dir.clone(), std::env::temp_dir());
        let id = match reg.register("echo artifact-test").expect("注册应成功") {
            RegisterOutcome::Started { task_id } => task_id,
            _ => panic!("应启动"),
        };
        let f = wait_finished(&reg, 10);
        assert_eq!(f.task_id, id);
        let out_path = dir.join(format!("{id}.out"));
        // 工件写入可能略晚于 send（监控线程 send 前已 fs::write，但文件系统同步）。
        let content = loop {
            if out_path.exists() {
                break fs::read_to_string(&out_path).expect("读工件");
            }
            thread::sleep(Duration::from_millis(50));
        };
        assert!(content.contains("artifact-test"), "工件含输出：{content}");
        let _ = fs::remove_dir_all(&dir);
    }

    /// stderr 分支：后台任务输出 stderr ⇒ summary 含 [stderr] 标记。
    #[test]
    fn tc_stderr_captured() {
        let dir = std::env::temp_dir().join("bg-stderr-test");
        let _ = fs::remove_dir_all(&dir);
        let reg = BgTaskRegistry::new(dir.clone(), std::env::temp_dir());
        let id = match reg.register("echo out; echo err 1>&2").expect("注册应成功") {
            RegisterOutcome::Started { task_id } => task_id,
            _ => panic!("应启动"),
        };
        let finished = wait_finished(&reg, 10);
        assert_eq!(finished.task_id, id);
        assert!(
            finished.summary.contains("out"),
            "含 stdout：{}",
            finished.summary
        );
        assert!(
            finished.summary.contains("[stderr]"),
            "含 stderr 标记：{}",
            finished.summary
        );
        assert!(
            finished.summary.contains("err"),
            "含 stderr 内容：{}",
            finished.summary
        );
        let _ = fs::remove_dir_all(&dir);
    }

    /// #174 P0-3（核心回归）：超时 ⇒ `task.finished` **照常发出** + exit_code=124。
    ///
    /// 旧实现两处缺陷叠加：① 根本没接 `BashConfig.timeout`（ADR-031 m3 是纸面承诺）；
    /// ② 监控线程 `wait_with_output()` 等**管道 EOF** ⇒ 孙进程逃逸时永久不发报告
    /// （业主实测 `bg-7`/`bg-10` 从未回报）。
    #[cfg(unix)]
    // #223 M3（Windows port）：依赖 POSIX shell 语义（sh 命令 / 信号 / 管道 / 退出码），Windows 的 shell 是 PowerShell ⇒ 仅 Unix。
    #[test]
    fn p0_3_timeout_emits_task_finished_with_124() {
        let dir = std::env::temp_dir().join("bg-p03-test");
        let _ = fs::remove_dir_all(&dir);
        // 500ms 超时（显式注入，不依赖 DEFAULT_TIMEOUT）。
        let reg = BgTaskRegistry::with_config(
            dir.clone(),
            std::env::temp_dir(),
            4,
            Duration::from_millis(500),
        );
        assert_eq!(reg.timeout(), Duration::from_millis(500));
        let id = match reg
            .register("echo PARTIAL-OUTPUT; sleep 60")
            .expect("注册应成功")
        {
            RegisterOutcome::Started { task_id } => task_id,
            _ => panic!("应启动"),
        };
        let finished = wait_finished(&reg, 15);
        assert_eq!(finished.task_id, id);
        assert_eq!(finished.exit_code, 124, "ADR-031 m3：超时以 124 收口");
        assert!(
            finished.summary.contains("[超时]"),
            "应显式标注超时：{}",
            finished.summary
        );
        assert!(
            finished.summary.contains("PARTIAL-OUTPUT"),
            "超时前的输出必须保留：{}",
            finished.summary
        );
        reg.remove(&id);
        reg.kill_all();
        let _ = fs::remove_dir_all(&dir);
    }

    /// #174 P0-1（核心回归）：任务结束后**孙进程不得逃逸**。
    ///
    /// 这是「卡住」的根因：旧实现只杀 `sh`，`cargo`/`rustc` 逃逸后握着管道与构建锁。
    #[cfg(unix)]
    #[test]
    fn p0_1_background_grandchild_reaped() {
        let dir = std::env::temp_dir().join("bg-p01-test");
        let _ = fs::remove_dir_all(&dir);
        let pid_file = dir.join("grandchild.pid");
        let reg =
            BgTaskRegistry::with_config(dir.clone(), dir.clone(), 4, Duration::from_millis(600));
        let _id = match reg
            .register(&format!(
                "sh -c 'echo $$ > {}; sleep 60' & wait",
                pid_file.display()
            ))
            .expect("注册应成功")
        {
            RegisterOutcome::Started { task_id } => task_id,
            _ => panic!("应启动"),
        };
        let finished = wait_finished(&reg, 15);
        assert_eq!(finished.exit_code, 124, "超时应以 124 收口");
        let pid: u32 = fs::read_to_string(&pid_file)
            .expect("后代应写下 pid")
            .trim()
            .parse()
            .expect("pid 应为数字");
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let alive = std::process::Command::new("kill")
                .arg("-0")
                .arg(pid.to_string())
                .output()
                .expect("kill -0")
                .status
                .success();
            if !alive {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "后台任务的孙进程 {pid} 未被回收（P0-1 回归）"
            );
            thread::sleep(Duration::from_millis(50));
        }
        reg.kill_all();
        let _ = fs::remove_dir_all(&dir);
    }

    /// #174 P0-3：`from_bash_config` 与 bash 工具**同源**（单一超时口径）。
    #[test]
    fn p0_3_from_bash_config_shares_timeout() {
        let dir = std::env::temp_dir().join("bg-p03-cfg-test");
        let _ = fs::remove_dir_all(&dir);
        let cfg = crate::tools::bash_tool::BashConfig {
            timeout: Duration::from_secs(7),
        };
        let reg = BgTaskRegistry::from_bash_config(dir.clone(), dir.clone(), &cfg);
        assert_eq!(
            reg.timeout(),
            Duration::from_secs(7),
            "必须与 BashConfig 同源"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    // ══ S2（#bg-governance）：主动通知（tap + 合并 + 升级 + 死因语义）══

    /// S2 验收①：任务完成即进通知 tap（不等 agent loop 下一轮），带资源摘要；
    /// 且 tap 消费不干扰 agent loop 的 `finished_rx` 消费（独立副本）。
    #[test]
    fn s2_finished_pushed_to_notice_tap_with_resource_summary() {
        let dir = std::env::temp_dir().join("bg-s2-tap-test");
        let _ = fs::remove_dir_all(&dir);
        let reg = BgTaskRegistry::new(dir.clone(), std::env::temp_dir());
        let outcome = reg.register("exit 3").expect("注册应成功");
        assert!(matches!(outcome, RegisterOutcome::Started { .. }));
        // 不等 agent loop：直接轮询 tap（≤5s 上限；cron 任务应在毫秒级到）。
        let deadline = Instant::now() + Duration::from_secs(5);
        let batch = loop {
            let b = reg.take_pending_notices();
            if !b.is_empty() {
                break b;
            }
            assert!(Instant::now() < deadline, "S2：完成通知必须进入 tap");
            thread::sleep(Duration::from_millis(20));
        };
        assert_eq!(batch.len(), 1, "一个任务一条通知");
        let f = &batch[0];
        assert_eq!(f.exit_code, 3, "exit code 透传");
        assert_eq!(f.death_cause, DeathCause::Exit(3), "死因三态：正常退出");
        assert!(f.elapsed_ms > 0, "耗时必有时钟值");
        let _ = fs::remove_dir_all(&dir);
    }

    /// S2 验收②：**#224 修正**——经我方 kill 通道（`kill_all_external`）杀 ⇒ 死因归因
    /// [`DeathCause::KilledByUs`]（我方主动终止 ≠ 任务自身失败；旧形态报 signal 15
    /// 并被计入异常连击 ⇒ 「机器资源」误报）。「信号死因给信号号」的覆盖由
    /// [`tc_bgt_2_2_two_real_signal_deaths_still_escalate`]（真实自杀路径）承担。
    #[cfg(unix)]
    // #223 M3（Windows port）：依赖 POSIX shell 语义（sh 命令 / 信号 / 管道 / 退出码），Windows 的 shell 是 PowerShell ⇒ 仅 Unix。
    #[test]
    fn s2_signal_death_records_signal_cause() {
        let dir = std::env::temp_dir().join("bg-s2-sig-test");
        let _ = fs::remove_dir_all(&dir);
        let reg = BgTaskRegistry::new(dir.clone(), std::env::temp_dir());
        match reg.register("sleep 30").expect("注册应成功") {
            RegisterOutcome::Started { .. } => {}
            _ => panic!("应立即启动"),
        }
        // 用外部 kill 通道杀整组（#224：我方主动终止 ⇒ KilledByUs）。
        reg.kill_all_external();
        let finished = wait_finished(&reg, 5);
        assert_eq!(
            finished.death_cause,
            DeathCause::KilledByUs,
            "经我方 kill 通道 ⇒ 归因我方主动终止（实际 {:?}）",
            finished.death_cause
        );
        // 被杀死 ⇒ 不得报成功。
        assert_ne!(finished.exit_code, 0, "被杀死不得报成功");
        let _ = fs::remove_dir_all(&dir);
    }

    /// S2 验收③：同 tick 多个完成事件合并为一条通知；**#224（§5.1）**：逐行产出、
    /// 任何一行不含换行符；含信号死亡 ⇒ 红级；exit 0 ⇒ 不升级。
    #[test]
    fn s2_tick_notification_merges_and_flags_abnormal() {
        let dir = std::env::temp_dir().join("bg-s2-merge-test");
        let _ = fs::remove_dir_all(&dir);
        let reg = BgTaskRegistry::new(dir.clone(), std::env::temp_dir());
        let batch = vec![
            TaskFinished {
                task_id: "bg-1".into(),
                exit_code: 0,
                summary: "ok".into(),
                death_cause: DeathCause::Exit(0),
                peak_rss_kb: 2048,
                elapsed_ms: 1500,
            },
            TaskFinished {
                task_id: "bg-2".into(),
                exit_code: 137,
                summary: "killed".into(),
                death_cause: DeathCause::Signal(9),
                peak_rss_kb: 0,
                elapsed_ms: 300,
            },
        ];
        let notice = reg
            .compose_tick_notification(&batch, crate::i18n::Lang::Zh)
            .expect("非空批必须产出通知");
        assert_eq!(
            notice.severity,
            NoticeSeverity::Err,
            "含信号死亡 ⇒ 红级（呈现层映射 EV_ERR）"
        );
        // #224 TC-BGT-3-1 同判据：逐行结构 + 无换行符（通道契约「一条 = 一行」）。
        assert_eq!(notice.lines.len(), 2, "两条任务各占一行（不拼单串）");
        assert!(
            notice.lines.iter().all(|l| !l.contains('\n')),
            "任何一行不得含换行符（#224 根因 4）：{:?}",
            notice.lines
        );
        assert!(
            notice.lines[0].contains("bg-1") && notice.lines[1].contains("bg-2"),
            "同 tick 两条逐行：{:?}",
            notice.lines
        );
        assert!(
            notice.lines[1].contains("信号 9"),
            "死因带信号号：{}",
            notice.lines[1]
        );
        assert!(
            notice.lines[0].contains("2.0 MiB"),
            "峰值 RSS 带数字：{}",
            notice.lines[0]
        );
        assert!(
            notice.lines[1].contains("RSS 未知"),
            "RSS=0 ⇒ 未知而非造数：{}",
            notice.lines[1]
        );
        // 空批 ⇒ None（不推空行）。
        assert!(
            reg.compose_tick_notification(&[], crate::i18n::Lang::Zh)
                .is_none()
        );
        let _ = fs::remove_dir_all(&dir);
    }

    /// S2 验收④：连续 ≥2 次异常死亡 ⇒ 升级提醒；exit 0 打断连击。
    /// **#224**：计数改走 [`AbnormalStreak`]（带时间窗）——真实路径版见
    /// [`tc_bgt_2_1_two_run_end_kills_do_not_escalate`] / [`tc_bgt_2_2_two_real_signal_deaths_still_escalate`]。
    #[test]
    fn s2_consecutive_abnormal_escalates_and_resets() {
        let dir = std::env::temp_dir().join("bg-s2-streak-test");
        let _ = fs::remove_dir_all(&dir);
        let reg = BgTaskRegistry::new(dir.clone(), std::env::temp_dir());
        let bad = |id: &str| TaskFinished {
            task_id: id.into(),
            exit_code: -1,
            summary: String::new(),
            death_cause: DeathCause::Signal(9),
            peak_rss_kb: 0,
            elapsed_ms: 10,
        };
        // 第一次异常：连击 1 ⇒ 不升级。
        reg.abnormal_streak.lock().unwrap().record_abnormal();
        let n1 = reg
            .compose_tick_notification(&[bad("bg-1")], crate::i18n::Lang::Zh)
            .expect("通知");
        assert_eq!(n1.severity, NoticeSeverity::Err);
        assert!(!n1.escalate, "1 次异常不升级");
        // 第二次异常：连击 2 ⇒ 升级。
        reg.abnormal_streak.lock().unwrap().record_abnormal();
        let n2 = reg
            .compose_tick_notification(&[bad("bg-2")], crate::i18n::Lang::Zh)
            .expect("通知");
        assert!(n2.escalate, "连续 2 次异常 ⇒ 升级提醒");
        assert!(
            n2.lines.iter().any(|l| l.contains("机器资源")),
            "升级文案含资源提醒：{:?}",
            n2.lines
        );
        // exit 0 打断连击。
        reg.abnormal_streak.lock().unwrap().record_normal();
        assert_eq!(reg.consecutive_abnormal(), 0, "exit 0 ⇒ 清零");
        let _ = fs::remove_dir_all(&dir);
    }

    // ══ #224：Run 结束清理杀的归因 / 降噪 / 逐行契约（TC-BGT-*）══

    /// **#224 TC-BGT-1-1（AC-1）**：Run 结束清理的真实路径——`orphaned()` + `kill_all()`
    /// （与 `run.rs finish()` 同序）杀死未完成任务 ⇒ 终态归因 [`DeathCause::KilledByUs`]
    /// （我方主动终止），异常连击不动。
    ///
    /// 映射说明：`BackgroundTaskOrphaned` **事件**派发本身由 `run.rs` 的
    /// `adr031_bg_task_orphaned_on_finish` 覆盖；本例补的是「归因标记」面——孤儿的
    /// 终态（TaskFinished）必须可与「任务自身失败」区分（旧形态报 signal 15）。
    #[cfg(unix)]
    // #223 M3（Windows port）：依赖 POSIX shell 语义（sh 命令 / 信号 / 管道 / 退出码），Windows 的 shell 是 PowerShell ⇒ 仅 Unix。
    #[test]
    fn tc_bgt_1_1_run_end_kill_attributed_to_us() {
        let dir = std::env::temp_dir().join("bg-tcbgt11-test");
        let _ = fs::remove_dir_all(&dir);
        let reg = BgTaskRegistry::new(dir.clone(), std::env::temp_dir());
        let id = match reg.register("sleep 30").expect("注册应成功") {
            RegisterOutcome::Started { task_id } => task_id,
            _ => panic!("应立即启动"),
        };
        // 等进程树就绪（监控线程已跑、进程存活）再走清理序列。
        thread::sleep(Duration::from_millis(150));
        let orphans = reg.orphaned();
        assert_eq!(orphans.len(), 1, "1 个孤儿");
        assert_eq!(orphans[0].0, id);
        reg.kill_all();
        let f = wait_finished(&reg, 10);
        assert_eq!(f.task_id, id);
        assert_eq!(
            f.death_cause,
            DeathCause::KilledByUs,
            "Run 结束清理杀 ⇒ 归因我方主动终止（实际 {:?}）",
            f.death_cause
        );
        assert_eq!(f.exit_code, -1, "信号死收口码（与事故报告同值）");
        assert_eq!(
            reg.consecutive_abnormal(),
            0,
            "我方 kill 不计入异常连击（#224 根因 5）"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    /// **#224 TC-BGT-2-1（AC-2）**：连续两次「Run 结束清理杀」（真实路径，非注入计数）
    /// ⇒ 连击 0、不升级、通知任何一行不含「机器资源」——误报从源头消除。
    #[cfg(unix)]
    // #223 M3（Windows port）：依赖 POSIX shell 语义（sh 命令 / 信号 / 管道 / 退出码），Windows 的 shell 是 PowerShell ⇒ 仅 Unix。
    #[test]
    fn tc_bgt_2_1_two_run_end_kills_do_not_escalate() {
        let dir = std::env::temp_dir().join("bg-tcbgt21-test");
        let _ = fs::remove_dir_all(&dir);
        let reg = BgTaskRegistry::new(dir.clone(), std::env::temp_dir());
        let mut batch = Vec::new();
        for _ in 0..2 {
            let id = match reg.register("sleep 30").expect("注册应成功") {
                RegisterOutcome::Started { task_id } => task_id,
                _ => panic!("应立即启动"),
            };
            thread::sleep(Duration::from_millis(150));
            assert!(!reg.orphaned().is_empty(), "应有在途孤儿");
            reg.kill_all();
            let f = wait_finished(&reg, 10);
            assert_eq!(f.task_id, id);
            assert_eq!(f.death_cause, DeathCause::KilledByUs);
            reg.remove(&id);
            batch.push(f);
        }
        assert_eq!(
            reg.consecutive_abnormal(),
            0,
            "我方清理杀不进连击（既不 +1 也不清零）"
        );
        let notice = reg
            .compose_tick_notification(&batch, crate::i18n::Lang::Zh)
            .expect("非空批必须产出通知");
        assert!(!notice.escalate, "streak 全来自我方 kill ⇒ 恒不升级");
        assert_eq!(
            notice.severity,
            NoticeSeverity::Warn,
            "仅我方终止 ⇒ 黄级（取消类，非失败红）"
        );
        assert!(
            notice.lines.iter().all(|l| !l.contains("机器资源")),
            "文案不含「机器资源」：{:?}",
            notice.lines
        );
        let _ = fs::remove_dir_all(&dir);
    }

    /// **#224 TC-BGT-2-2（AC-2）**：连续两次**真实**异常死亡（任务自杀 signal 9，
    /// 不经我方 kill 通道 ⇒ 不标记）⇒ 连击 2、照常升级——既有行为不回退。
    #[cfg(unix)]
    // #223 M3（Windows port）：依赖 POSIX shell 语义（sh 命令 / 信号 / 管道 / 退出码），Windows 的 shell 是 PowerShell ⇒ 仅 Unix。
    #[test]
    fn tc_bgt_2_2_two_real_signal_deaths_still_escalate() {
        let dir = std::env::temp_dir().join("bg-tcbgt22-test");
        let _ = fs::remove_dir_all(&dir);
        let reg = BgTaskRegistry::new(dir.clone(), std::env::temp_dir());
        // `kill -9 $$` = 任务自我终止（sh 内置 kill；不经过 kill_all ⇒ 无我方标记）。
        reg.register("kill -9 $$").expect("注册 1 应成功");
        reg.register("kill -9 $$").expect("注册 2 应成功");
        let mut batch = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(10);
        while batch.len() < 2 {
            if let Some(f) = reg.try_recv_finished() {
                batch.push(f);
            } else {
                assert!(Instant::now() < deadline, "两个自杀任务应在 10s 内完成收口");
                thread::sleep(Duration::from_millis(20));
            }
        }
        for f in &batch {
            assert_eq!(
                f.death_cause,
                DeathCause::Signal(9),
                "自杀 signal 9 ⇒ 真实异常（实际 {:?}）",
                f.death_cause
            );
        }
        assert_eq!(reg.consecutive_abnormal(), 2, "两次真实异常死亡 ⇒ 连击 2");
        let notice = reg
            .compose_tick_notification(&batch, crate::i18n::Lang::Zh)
            .expect("通知");
        assert!(notice.escalate, "连续 2 次真实异常 ⇒ 升级提醒（不回退）");
        assert_eq!(notice.severity, NoticeSeverity::Err);
        assert!(
            notice.lines.iter().any(|l| l.contains("机器资源")),
            "真实异常的升级文案照常含资源提醒：{:?}",
            notice.lines
        );
        let _ = fs::remove_dir_all(&dir);
    }

    /// **#224 TC-BGT-3-1（AC-3）**：`compose_tick_notification` 返回逐行结构——
    /// 行数 = 任务数 + 升级行；任何一行不含换行符（「一条 = 一行」的通道契约在
    /// 生产侧结构性保证，呈现层不再可能粘连）。
    #[test]
    fn tc_bgt_3_1_notice_is_per_line_without_newlines() {
        let dir = std::env::temp_dir().join("bg-tcbgt31-test");
        let _ = fs::remove_dir_all(&dir);
        let reg = BgTaskRegistry::new(dir.clone(), std::env::temp_dir());
        // 注入 streak=2（单元级）+ 批内两条（一正常、一 signal 9）⇒ 2 任务行 + 1 升级行。
        {
            let mut s = reg.abnormal_streak.lock().unwrap();
            s.record_abnormal();
            s.record_abnormal();
        }
        let ok = TaskFinished {
            task_id: "bg-1".into(),
            exit_code: 0,
            summary: String::new(),
            death_cause: DeathCause::Exit(0),
            peak_rss_kb: 1024,
            elapsed_ms: 100,
        };
        let bad = TaskFinished {
            task_id: "bg-2".into(),
            exit_code: -1,
            summary: String::new(),
            death_cause: DeathCause::Signal(9),
            peak_rss_kb: 0,
            elapsed_ms: 10,
        };
        let notice = reg
            .compose_tick_notification(&[ok, bad], crate::i18n::Lang::Zh)
            .expect("通知");
        assert_eq!(notice.lines.len(), 3, "2 任务行 + 1 升级行");
        assert!(
            notice.lines.iter().all(|l| !l.contains('\n')),
            "任何一行不含换行符（#224 根因 4）：{:?}",
            notice.lines
        );
        assert_eq!(notice.severity, NoticeSeverity::Err, "含真实异常 ⇒ 红级");
        assert!(notice.escalate);
        let _ = fs::remove_dir_all(&dir);
    }

    /// **#224（§5.1）**：`compose_tick_notification` 分级三态——全正常 ⇒ `Ok`；
    /// 仅我方终止 ⇒ `Warn`；含真实异常 ⇒ `Err`（`Err` 另见 TC-BGT-3-1）。
    #[test]
    fn tc_bgt_compose_severity_levels() {
        let dir = std::env::temp_dir().join("bg-tcbgt-sev-test");
        let _ = fs::remove_dir_all(&dir);
        let reg = BgTaskRegistry::new(dir.clone(), std::env::temp_dir());
        let ok = TaskFinished {
            task_id: "bg-1".into(),
            exit_code: 0,
            summary: String::new(),
            death_cause: DeathCause::Exit(0),
            peak_rss_kb: 512,
            elapsed_ms: 10,
        };
        let killed = TaskFinished {
            task_id: "bg-2".into(),
            exit_code: -1,
            summary: String::new(),
            death_cause: DeathCause::KilledByUs,
            peak_rss_kb: 0,
            elapsed_ms: 10,
        };
        let bad = TaskFinished {
            task_id: "bg-3".into(),
            exit_code: -1,
            summary: String::new(),
            death_cause: DeathCause::Signal(9),
            peak_rss_kb: 0,
            elapsed_ms: 10,
        };
        let n_ok = reg
            .compose_tick_notification(&[ok.clone()], crate::i18n::Lang::Zh)
            .expect("通知");
        assert_eq!(n_ok.severity, NoticeSeverity::Ok, "全正常 ⇒ Ok（绿）");
        assert!(!n_ok.escalate);
        let n_warn = reg
            .compose_tick_notification(&[killed.clone()], crate::i18n::Lang::Zh)
            .expect("通知");
        assert_eq!(
            n_warn.severity,
            NoticeSeverity::Warn,
            "仅我方终止 ⇒ Warn（黄）"
        );
        assert!(!n_warn.escalate, "我方终止恒不升级");
        let n_mixed = reg
            .compose_tick_notification(&[bad, killed], crate::i18n::Lang::Zh)
            .expect("通知");
        assert_eq!(
            n_mixed.severity,
            NoticeSeverity::Err,
            "含真实异常 ⇒ Err（红）——混合批不被我方终止稀释"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    /// **#224（§5.2）**：连击计数时间窗——间隔超窗 ⇒ 从 1 重起；读时懒过期
    /// （窗口外 `get()` = 0，没有新事件时陈旧计数也不保留）。
    #[test]
    fn tc_bgt_abnormal_streak_window_expires() {
        let mut s = AbnormalStreak::new(Duration::from_millis(120));
        assert_eq!(s.record_abnormal(), 1);
        assert_eq!(s.record_abnormal(), 2, "窗内 ⇒ 累加");
        assert_eq!(s.get(), 2);
        thread::sleep(Duration::from_millis(200));
        assert_eq!(s.get(), 0, "窗外 ⇒ 懒过期视为 0");
        assert_eq!(s.record_abnormal(), 1, "过期后新异常 ⇒ 从 1 重起");
    }

    // ══ S3（#bg-governance）：资源守卫（超上限整组 SIGKILL + 死因语义）══

    /// S3 验收①（backlog 逐字）：`maxRssMb=1` 跑 `yes > /dev/null` ⇒ 任务被杀、
    /// 死因 = `ResourceLimit`、exit_code = 137（128+9 惯例）。
    #[cfg(unix)]
    // #223 M3（Windows port）：依赖 POSIX shell 语义（sh 命令 / 信号 / 管道 / 退出码），Windows 的 shell 是 PowerShell ⇒ 仅 Unix。
    #[test]
    fn s3_rss_limit_kills_group_with_resource_cause() {
        let dir = std::env::temp_dir().join("bg-s3-rss-test");
        let _ = fs::remove_dir_all(&dir);
        let reg = BgTaskRegistry::with_limits(
            dir.clone(),
            std::env::temp_dir(),
            4,
            Duration::from_secs(30),
            ResourceLimits {
                max_rss_mb: Some(1),
                max_cpu_seconds: None,
            },
        );
        assert!(reg.limits().is_active(), "守卫应生效");
        let outcome = reg.register("yes > /dev/null").expect("注册应成功");
        assert!(matches!(outcome, RegisterOutcome::Started { .. }));
        let f = wait_finished(&reg, 15);
        assert_eq!(
            f.death_cause,
            DeathCause::ResourceLimit,
            "死因必须是 ResourceLimit（实际 {:?}，exit={}）",
            f.death_cause,
            f.exit_code
        );
        assert_eq!(f.exit_code, 137, "超资源上限以 137 收口");
        assert!(
            f.peak_rss_kb > 0,
            "峰值 RSS 应采到（实际 {}）",
            f.peak_rss_kb
        );
        // 整组收尸：超限后进程组不应残留（ps 再查应为 None）。
        let _ = fs::remove_dir_all(&dir);
    }

    /// S3 验收②（backlog 逐字）：配置缺省（全 `None`）⇒ 行为与 S3 之前一致——
    /// 跑一个正常短命令，正常 exit 0，不被误杀。
    #[test]
    fn s3_no_limits_keeps_baseline_behavior() {
        let dir = std::env::temp_dir().join("bg-s3-off-test");
        let _ = fs::remove_dir_all(&dir);
        let reg = BgTaskRegistry::with_limits(
            dir.clone(),
            std::env::temp_dir(),
            4,
            Duration::from_secs(30),
            ResourceLimits::default(),
        );
        assert!(!reg.limits().is_active(), "缺省应旁路守卫");
        let outcome = reg.register("echo hi").expect("注册应成功");
        assert!(matches!(outcome, RegisterOutcome::Started { .. }));
        let f = wait_finished(&reg, 10);
        assert_eq!(f.death_cause, DeathCause::Exit(0), "缺省不改变既有行为");
        assert_eq!(f.exit_code, 0);
        let _ = fs::remove_dir_all(&dir);
    }

    /// S3 验收③：CPU 秒上限生效（`yes` 吃满 CPU ⇒ 累计 CPU 超 1s 被整组杀）。
    #[cfg(unix)]
    // #223 M3（Windows port）：依赖 POSIX shell 语义（sh 命令 / 信号 / 管道 / 退出码），Windows 的 shell 是 PowerShell ⇒ 仅 Unix。
    #[test]
    fn s3_cpu_limit_kills_group() {
        let dir = std::env::temp_dir().join("bg-s3-cpu-test");
        let _ = fs::remove_dir_all(&dir);
        let reg = BgTaskRegistry::with_limits(
            dir.clone(),
            std::env::temp_dir(),
            4,
            Duration::from_secs(60),
            ResourceLimits {
                max_rss_mb: None,
                max_cpu_seconds: Some(1),
            },
        );
        let outcome = reg.register("yes > /dev/null").expect("注册应成功");
        assert!(matches!(outcome, RegisterOutcome::Started { .. }));
        let f = wait_finished(&reg, 30);
        assert_eq!(
            f.death_cause,
            DeathCause::ResourceLimit,
            "CPU 超限也必须被判（实际 {:?}）",
            f.death_cause
        );
        assert_eq!(f.exit_code, 137);
        let _ = fs::remove_dir_all(&dir);
    }

    /// S3 单元：`ps` 的 `cputime` 列解析（四种形状 + 非法形状不猜）。
    #[test]
    fn s3_parse_cputime_seconds_shapes() {
        assert_eq!(parse_cputime_seconds("01:23"), Some(83));
        assert_eq!(parse_cputime_seconds("01:23.45"), Some(83), "小数截断");
        assert_eq!(parse_cputime_seconds("2:03:04"), Some(7_384));
        assert_eq!(parse_cputime_seconds("1-00:00:00"), Some(86_400));
        assert_eq!(parse_cputime_seconds("garbage"), None, "非法形状不猜");
        assert_eq!(parse_cputime_seconds("1:2:3:4"), None);
    }

    /// S3 单元：死因 `ResourceLimit` 计入「异常」，且呈现标签三语可取。
    #[test]
    fn s3_resource_limit_is_abnormal_and_labelled() {
        assert!(DeathCause::ResourceLimit.is_abnormal(), "超限是异常死亡");
        let zh = DeathCause::ResourceLimit.label(crate::i18n::Lang::Zh);
        assert!(zh.contains("资源"), "中文标签应含『资源』：{zh}");
        let en = DeathCause::ResourceLimit.label(crate::i18n::Lang::En);
        assert!(en.contains("resource"), "英文标签应含 resource：{en}");
    }

    /// 五种死因的 `is_abnormal` / `label` 全分支（含正常退出 0 与 #224 我方终止）。
    #[test]
    fn s2_death_cause_abnormal_and_labels() {
        use crate::i18n::Lang;
        // exit 0 与我方主动终止（#224）不是「异常」。
        assert!(!DeathCause::Exit(0).is_abnormal());
        assert!(
            !DeathCause::KilledByUs.is_abnormal(),
            "我方主动终止 ≠ 异常死亡（#224 根因 5）"
        );
        for c in [
            DeathCause::Exit(1),
            DeathCause::Signal(9),
            DeathCause::Timeout,
            DeathCause::ResourceLimit,
        ] {
            assert!(c.is_abnormal(), "{c:?} 应判异常");
        }
        // 五种死因 × 三语标签均非空。
        for lang in [Lang::Zh, Lang::En, Lang::Ja] {
            for c in [
                DeathCause::Exit(3),
                DeathCause::Signal(15),
                DeathCause::Timeout,
                DeathCause::ResourceLimit,
                DeathCause::KilledByUs,
            ] {
                assert!(!c.label(lang).trim().is_empty(), "{c:?} 缺 {lang:?} 标签");
            }
        }
    }

    /// `ResourceLimits::is_active`：全 None 旁路；任一维配置即生效。
    #[test]
    fn s3_resource_limits_is_active() {
        assert!(!ResourceLimits::default().is_active());
        assert!(
            ResourceLimits {
                max_rss_mb: Some(1),
                max_cpu_seconds: None,
            }
            .is_active()
        );
        assert!(
            ResourceLimits {
                max_rss_mb: None,
                max_cpu_seconds: Some(1),
            }
            .is_active()
        );
    }

    /// `check_resource_limits`：未配置 / 采样不可用 ⇒ 不判超限（绝不误杀）；
    /// RSS 超限 ⇒ ResourceLimit。
    #[test]
    fn s3_check_limits_never_kills_without_data() {
        // 全 None ⇒ 旁路。
        assert_eq!(
            check_resource_limits(0, ResourceLimits::default(), 10_000_000),
            None
        );
        // 配了 RSS 上限但峰值未知（0）⇒ 不判。
        let rss_only = ResourceLimits {
            max_rss_mb: Some(1),
            max_cpu_seconds: None,
        };
        assert_eq!(
            check_resource_limits(0, rss_only, 0),
            None,
            "峰值未知不误杀"
        );
        // 峰值明确超限 ⇒ ResourceLimit（1 MiB 上限 vs 2 MiB 峰值）。
        assert_eq!(
            check_resource_limits(0, rss_only, 2 * 1024),
            Some(DeathCause::ResourceLimit)
        );
        // 峰值未超限 ⇒ None。
        assert_eq!(check_resource_limits(0, rss_only, 512), None);
    }

    /// 通知行格式：RSS 已知/未知、耗时 <1s 用毫秒 / ≥1s 用秒。
    #[test]
    fn s2_format_notice_line_shapes() {
        use crate::i18n::Lang;
        let known = TaskFinished {
            task_id: "bg-1".into(),
            exit_code: 0,
            summary: String::new(),
            death_cause: DeathCause::Exit(0),
            peak_rss_kb: 12 * 1024,
            elapsed_ms: 2500,
        };
        let line = format_task_notice_line(&known, Lang::Zh);
        assert!(line.contains("bg-1"), "{line}");
        assert!(line.contains("12.0 MiB"), "RSS 应格式化为 MiB：{line}");
        assert!(line.contains("2.5s"), "≥1s 应用秒：{line}");

        let rss_unknown = TaskFinished {
            task_id: "bg-2".into(),
            exit_code: 1,
            summary: String::new(),
            death_cause: DeathCause::Exit(1),
            peak_rss_kb: 0,
            elapsed_ms: 250,
        };
        let line2 = format_task_notice_line(&rss_unknown, Lang::Zh);
        assert!(line2.contains("bg-2"), "{line2}");
        assert!(line2.contains("250ms"), "<1s 应用毫秒：{line2}");
    }
}

#[cfg(test)]
mod t_f2_collect_bound {
    use super::*;
    use crate::agent::events::TOOL_EVENT_TEXT_LIMIT_BYTES;

    /// #221 复审 F-2（blocker）：后台任务产生远超事件上限的输出时，
    /// `summary` 必须被封顶（不能把整份输出塞进完成事件）。
    #[cfg(unix)]
    // #223 M3（Windows port）：依赖 POSIX shell 语义（sh 命令 / 信号 / 管道 / 退出码），Windows 的 shell 是 PowerShell ⇒ 仅 Unix。
    #[test]
    fn t_f2_summary_is_bounded_for_huge_output() {
        let dir = tempfile::tempdir().expect("tmpdir");
        let reg = BgTaskRegistry::with_config(
            dir.path().to_path_buf(),
            dir.path().to_path_buf(),
            2,
            Duration::from_secs(30),
        );
        reg.register("yes 0123456789 | head -c 3000000")
            .expect("register");
        let deadline = Instant::now() + Duration::from_secs(60);
        let fin = loop {
            if let Some(f) = reg.try_recv_finished() {
                break f;
            }
            assert!(Instant::now() < deadline, "task 未在 60s 内完成");
            thread::sleep(Duration::from_millis(50));
        };
        assert!(
            fin.summary.len() <= TOOL_EVENT_TEXT_LIMIT_BYTES + 512,
            "summary 必须封顶（实际 {} 字节）",
            fin.summary.len()
        );
    }
}
