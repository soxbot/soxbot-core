//! 退出信号的旗标通道（SIGTERM / SIGHUP → TUI 主循环**正常收尾**）。
//!
//! # 为什么需要
//!
//! TUI 的 socket 清理与注册条目注销都挂在 `Drop`（[`crate::intercom::IntercomRuntime`]
//! 的 `Drop` → `stop()`）与 `cmd_tui` 返回后的 `ic.stop()` 上——它们只在**正常返回**时
//! 执行。进程被 SIGTERM / SIGHUP（关终端标签页、`kill`）直接终止时 `Drop` 不运行
//! ⇒ `~/.soxbot/runtime/tui-<pid>.sock` 与 `~/.soxbot/sessions/active/<id>.json`
//! 永久残留（实测：某台机器 35 个 socket 里 23 个是孤儿）。
//!
//! # 做法（不引入新依赖、不需要 `unsafe`）
//!
//! 信号线程只做一件事：**置一个旗标**。TUI 主循环每帧（`poll_key` 16ms 超时）查一次
//! [`shutdown_requested`]，为真就 `break` 出主循环 ⇒ 走与 `/quit` 完全相同的收尾路径
//! （`leave` 退屏 + `intercom.stop()` 删 socket + 注销注册条目）。
//!
//! 为何不直接在信号处理器里清理：主线程此刻可能正在写终端（渲染线程 / 主线程交替写
//! stdout），跨线程抢终端会把屏幕写乱；而**在信号线程里直接 `exit`** 同样跳过 `Drop`。
//! 用旗标把控制权交回主循环，收尾只剩一条路径可走——「有两条退出路径就会漏一条」。
//!
//! # 为什么旗标是「可实例化」的（[`ShutdownFlag`] 而不是裸静态）
//!
//! 裸静态的旗标会被**并发运行的其它测试**读走：本仓库里 93 个 `run_tui` 调用点全部
//! 在主循环顶部查这个旗标，若某个测试置位全局后没来得及复位，同进程的其它测试就会
//! 提前 `break`（实测：`slash_new_clears_content_area` 因此红过）。把「旗标」做成
//! 可独立实例化的类型 ⇒ 单测在本实例上验语义（零全局污染），生产只用一个静态实例
//! （[`GLOBAL`]）—— 语义一处、实例两处。
//!
//! # 依赖说明
//!
//! `tokio::signal` 由 workspace 的 feature 统一提供（`soxbot-runtime` 已启用
//! `signal` / `rt-multi-thread` / `net` / `time`；Cargo feature unification ⇒ cli 侧
//! 可用）。这与 [`crate::intercom`] 里 `tokio::runtime::Builder::new_current_thread()`
//! 的既有用法同源（cli 的 `Cargo.toml` 只声明 `sync`，靠统一 feature 拿到 `rt`）。
//!
//! # 边界（诚实留痕）
//!
//! - 只处理 UNIX 信号；Windows 无 SIGHUP 语义（本仓当前只发布 macOS / Linux 目标）。
//! - 旗标只在主循环顶部检查 ⇒ 若主循环被长期阻塞（例如某个同步 `recv()`），退出会延迟
//!   到下一次回到循环顶部。主循环的 `poll_key` 超时 16ms、事件源全走 `try_recv`，
//!   正常路径下延迟 < 20ms。
//! - 不走这条路径的退出仍有：`std::process::exit`（`TuiExit::Error` 分支）、SIGKILL
//!   （不可捕获）——后者只能靠启动清扫（`cleanup_stale_peer_sockets`，见 ADR-089）兜底。

use std::sync::atomic::{AtomicBool, Ordering};

/// 一个退出旗标（`request` 置位 / `requested` 查询）。生产用 [`GLOBAL`]，测试用本地实例。
#[derive(Debug, Default)]
pub struct ShutdownFlag(AtomicBool);

impl ShutdownFlag {
    /// 新建一个未置位的旗标。
    #[must_use]
    pub const fn new() -> Self {
        Self(AtomicBool::new(false))
    }

    /// 置位（幂等）。信号线程收到 SIGTERM / SIGHUP / SIGINT 时调用。
    pub fn request(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    /// 是否已置位（主循环每帧查询）。
    #[must_use]
    pub fn requested(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }

    /// 复位（仅测试用——生产路径不调用：旗标一旦置位进程就该退出）。
    #[cfg(test)]
    pub fn reset(&self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// 生产旗标（单例）。
static GLOBAL: ShutdownFlag = ShutdownFlag::new();

/// 信号监听线程是否已安装（[`install`] 幂等）。
static INSTALLED: AtomicBool = AtomicBool::new(false);

/// 主循环查询：`true` ⇒ 走正常退出路径。
#[must_use]
pub fn shutdown_requested() -> bool {
    GLOBAL.requested()
}

/// 安装信号监听线程（幂等）。SIGTERM / SIGHUP / SIGINT ⇒ [`ShutdownFlag::request`]。
///
/// 返回是否安装成功；失败（线程起不来）**不阻塞 TUI**——退化为「进程被杀时 socket
/// 仍残留」，由下次启动清扫兜底。
#[cfg(unix)]
pub fn install() -> bool {
    // 已安装 ⇒ 幂等返回 true（不再起第二个线程）。
    if INSTALLED.load(Ordering::SeqCst) {
        return true;
    }
    // **先尝试、再置位**（评审 F4）：旧实现先 `swap(true)` 再 `spawn`，若首次 `spawn`
    // 失败，后续调用都会早退返回 `true` —— 报告「已安装」而实际没有信号线程。
    // 现在只有 spawn 成功才置位：失败时下次仍会重试，返回值也与事实一致。
    let ok = install_with(|| {
        std::thread::Builder::new()
            .name("tui-signal".into())
            .spawn(signal_thread)
            .map(|_| ())
    });
    if ok {
        INSTALLED.store(true, Ordering::SeqCst);
    }
    ok
}

/// 非 Unix（Windows）：只监听 **Ctrl-C**（`tokio::signal::ctrl_c` 跨平台）。
///
/// **为什么**（#223 M3 收尾，ADR-128）：原先是返回 `false` 的桩 ⇒ Windows 上 TUI 被
/// Ctrl-C / 关窗口时 `Drop` 不跑 ⇒ `tui-<pid>.sock` 与 `sessions/active/<id>.json`
/// 永久残留（与 Unix 上 SIGTERM 那条同一个问题）。Windows 没有 SIGHUP/SIGTERM 语义，
/// 但 Ctrl-C 有 ⇒ 至少这条路径能正常收尾（走与 `/quit` 相同的收尾路径）。
#[cfg(not(unix))]
pub fn install() -> bool {
    if INSTALLED.load(Ordering::SeqCst) {
        return true;
    }
    let ok = install_with(|| {
        std::thread::Builder::new()
            .name("tui-signal".into())
            .spawn(signal_thread_windows)
            .map(|_| ())
    });
    if ok {
        INSTALLED.store(true, Ordering::SeqCst);
    }
    ok
}

/// Windows 的信号线程：等 Ctrl-C ⇒ 给 [`GLOBAL`] 置位（与 Unix 同一旗标、同一条收尾路径）。
#[cfg(not(unix))]
fn signal_thread_windows() {
    let Ok(rt) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return;
    };
    rt.block_on(async {
        mark_on_signal(&GLOBAL, tokio::signal::ctrl_c()).await;
    });
}

/// [`install`] 的可注入内核（线程创建成功与否由 `spawn` 决定——单测可注入失败）。
///
/// 抽成独立函数的原因：`std::thread::Builder::spawn` 在正常机器上不会失败 ⇒
/// 「装了但没装上」那条分支在 `install` 里永远走不到（覆盖率看不见它）。
fn install_with(spawn: impl FnOnce() -> std::io::Result<()>) -> bool {
    spawn().is_ok()
}

/// 信号线程体：建一个 current-thread runtime，等三个信号中的任意一个。
///
/// 任一环节失败都静默返回（不 panic、不阻塞 TUI）——退化由启动清扫兜底。
///
/// 仅 Unix：`tokio::signal::unix` 只在 Unix 可用（评审 F5）。非 Unix 目标上
/// [`install`] 走下方 `#[cfg(not(unix))]` 的桩（返回 false，不阻塞 TUI）。
#[cfg(unix)]
fn signal_thread() {
    let Ok(rt) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return;
    };
    rt.block_on(async {
        let Some((mut term, mut hup)) = register_signals() else {
            return;
        };
        mark_on_signal(
            &GLOBAL,
            await_exit_signal(term.recv(), hup.recv(), tokio::signal::ctrl_c()),
        )
        .await;
    });
}

/// 注册 SIGTERM / SIGHUP 两个信号流（任一失败 ⇒ `None`：调用方静默返回）。
#[cfg(unix)]
fn register_signals() -> Option<(
    tokio::signal::unix::Signal,
    tokio::signal::unix::Signal,
)> {
    use tokio::signal::unix::{SignalKind, signal};
    let term = signal(SignalKind::terminate()).ok()?;
    let hup = signal(SignalKind::hangup()).ok()?;
    Some((term, hup))
}

/// 等「三个信号中的任意一个」（`select!` 三臂）。
///
/// 抽成泛型函数的原因：`tokio::signal::unix::Signal` 只能在真实进程里注册、真信号
/// 在单测里发不得（`kill -TERM` 会把测试进程本身带走）⇒ 三臂的 `select!` 在
/// `signal_thread` 里永远覆盖不到。这里只依赖 `Future`，单测用现成 future 即可覆盖。
///
/// 仅 Unix：Windows 只监听 Ctrl-C（`signal_thread_windows`），不用这个三臂函数。
#[cfg(unix)]
async fn await_exit_signal<A, B, C>(term: A, hup: B, ctrl_c: C)
where
    A: std::future::Future,
    B: std::future::Future,
    C: std::future::Future,
{
    tokio::select! {
        _ = term => {},
        _ = hup => {},
        _ = ctrl_c => {},
    }
}

/// 等 `wait` 完成 ⇒ 给 `flag` 置位。抽出来是为了可测（`signal_thread` 里是 `GLOBAL`，
/// 单测用本地旗标验语义，零全局污染）。
async fn mark_on_signal<F: std::future::Future>(flag: &ShutdownFlag, wait: F) {
    wait.await;
    flag.request();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 旗标语义（在**本地实例**上验——不碰 [`GLOBAL`]，因此与并发运行的 93 个
    /// `run_tui` 测试零干扰）。
    #[test]
    fn shutdown_flag_roundtrip_on_local_instance() {
        let flag = ShutdownFlag::new();
        assert!(!flag.requested(), "初始应为 false");
        flag.request();
        assert!(flag.requested(), "置位后应为 true");
        flag.request();
        assert!(flag.requested(), "重复置位幂等");
        flag.reset();
        assert!(!flag.requested(), "复位后应为 false");
        // 默认构造与 new() 等价。
        let d = ShutdownFlag::default();
        assert!(!d.requested(), "默认应为未置位");
    }

    /// `install_with` 的两条臂：spawn 成功 ⇒ true；spawn 失败 ⇒ false（不 panic）。
    #[test]
    fn install_with_reports_spawn_outcome() {
        assert!(install_with(|| Ok(())), "spawn 成功 ⇒ true");
        assert!(
            !install_with(|| Err(std::io::Error::other("boom"))),
            "spawn 失败 ⇒ false"
        );
    }

    /// `install()` 幂等：两次都 true（第二次走早退，不重复起线程）。
    ///
    /// **R2-F7**：非 Unix 目标上 `install()` 是恒 `false` 的桩（见 `#[cfg(not(unix))]`），
    /// 这条断言在那些目标会必红 ⇒ 加 `#[cfg(unix)]` 门。
    #[cfg(unix)]
    #[test]
    fn install_is_idempotent() {
        assert!(install(), "首次 install 应成功");
        assert!(install(), "二次 install 幂等成功");
    }

    /// `shutdown_requested()` 自由函数（主循环的真实调用面）：读的是 `GLOBAL`——
    /// 未收到信号时应为 `false`（本进程里没有任何测试会去置位 `GLOBAL`）。
    #[test]
    fn global_shutdown_requested_is_false_without_signal() {
        assert!(!shutdown_requested(), "未收到信号时全局旗标应为 false");
    }

    /// `await_exit_signal` 的三条臂：任意一个 future 完成即返回（其余永不完成也能返回）。
    ///
    /// 仅 Unix：该函数是 `#[cfg(unix)]`（Windows 只监听 Ctrl-C，不走三臂 select）。
    #[cfg(unix)]
    #[tokio::test]
    async fn await_exit_signal_returns_on_any_arm() {
        use std::future::pending;
        // ① term 先完成
        await_exit_signal(async {}, pending::<()>(), pending::<()>()).await;
        // ② hup 先完成
        await_exit_signal(pending::<()>(), async {}, pending::<()>()).await;
        // ③ ctrl_c 先完成
        await_exit_signal(pending::<()>(), pending::<()>(), async {}).await;
    }

    /// `mark_on_signal`：wait 完成 ⇒ 旗标置位（用本地实例，不碰 `GLOBAL`）。
    #[tokio::test]
    async fn mark_on_signal_sets_the_flag_after_wait() {
        let flag = ShutdownFlag::new();
        assert!(!flag.requested(), "调用前应为 false");
        mark_on_signal(&flag, async {}).await;
        assert!(flag.requested(), "wait 完成 ⇒ 旗标应置位");
    }
}

