//! 掩码输入（onboard 向导用）：临时清掉终端回显位 `ECHO`，读一行后按原样恢复。
//!
//! 平台分工（#223 M3）：
//! * **Unix**：`rustix::termios`（工作区 `unsafe_code = "forbid"` 下唯一安全的 termios 通道）。
//! * **Windows**：`crossterm_winapi::ConsoleMode`（安全封装 `GetConsoleMode` / `SetConsoleMode`），
//!   清的是 `ENABLE_ECHO_INPUT` 位。不直调 WinAPI（`unsafe_code = "forbid"`）。
//!
//! 只做一件事：关回显 + RAII 恢复。读取与提示由调用方负责（`std::io::stdin().read_line`），
//! 因此本模块可被 cli 的向导逻辑在任意时刻包住一次 `read_line` 调用。

#[cfg(unix)]
use rustix::termios::{LocalModes, OptionalActions};

/// 纯函数（Unix）：从一组 local modes 里清掉 `ECHO`，其它位原样保留。
///
/// 抽成不依赖 tty 的纯函数的原因：非 tty 的测试进程里 `tcgetattr` 必然失败 ⇒
/// 「清 ECHO 位」这一步否则永远无法被单测执行（覆盖率也看不见）。
#[cfg(unix)]
#[must_use]
pub fn mute_echo_modes(modes: LocalModes) -> LocalModes {
    modes & !LocalModes::ECHO
}

/// Windows 控制台模式里的 `ENABLE_ECHO_INPUT` 位（`wincon.h`：`0x0004`）。
#[cfg(windows)]
const ENABLE_ECHO_INPUT: u32 = 0x0004;

/// 纯函数（Windows）：从控制台输入模式里清掉 `ENABLE_ECHO_INPUT`，其它位原样保留。
///
/// 与 Unix 的 [`mute_echo_modes`] 同形：抽成纯函数才能在非 Windows 主机上被单测覆盖。
#[cfg(windows)]
#[must_use]
pub fn mute_echo_bits(mode: u32) -> u32 {
    mode & !ENABLE_ECHO_INPUT
}

/// 关闭 stdin 回显的守卫：Drop 时按保存的终端模式恢复。
#[cfg(unix)]
pub struct EchoGuard {
    saved: rustix::termios::Termios,
}

#[cfg(unix)]
impl EchoGuard {
    /// 关掉 stdin 的 `ECHO` 位。
    ///
    /// stdin 不是 tty（`tcgetattr` 失败）⇒ 返回 `Err`：调用方据此退回「不掩码直读」，
    /// 不把非终端环境变成硬错。
    ///
    /// # Errors
    /// `tcgetattr` / `tcsetattr` 失败（ENOTTY / 权限）。
    pub fn new() -> std::io::Result<Self> {
        let saved = rustix::termios::tcgetattr(std::io::stdin())?;
        let mut muted = saved.clone();
        muted.local_modes = mute_echo_modes(saved.local_modes);
        rustix::termios::tcsetattr(std::io::stdin(), OptionalActions::Now, &muted)?;
        Ok(Self { saved })
    }
}

#[cfg(unix)]
impl Drop for EchoGuard {
    fn drop(&mut self) {
        // 恢复失败无从补救（终端已关/进程退出中）——尽力而为，不 panic。
        let _ = rustix::termios::tcsetattr(std::io::stdin(), OptionalActions::Now, &self.saved);
    }
}

/// Windows 版守卫：保存控制台输入模式（`u32`），Drop 时写回。
#[cfg(windows)]
pub struct EchoGuard {
    saved: u32,
}

#[cfg(windows)]
impl EchoGuard {
    /// 关掉控制台输入的 `ENABLE_ECHO_INPUT` 位。
    ///
    /// 非控制台（重定向 / 无 CONIN$）⇒ `Handle::current_in_handle` 失败 ⇒ 返回 `Err`，
    /// 与 Unix 的「非 tty 退回不掩码直读」同一契约。
    ///
    /// # Errors
    /// 拿不到控制台输入句柄 / `GetConsoleMode` / `SetConsoleMode` 失败。
    pub fn new() -> std::io::Result<Self> {
        use crossterm_winapi::{ConsoleMode, Handle};
        let handle = Handle::current_in_handle()?;
        let mode = ConsoleMode::from(handle);
        let saved = mode.mode()?;
        mode.set_mode(mute_echo_bits(saved))?;
        Ok(Self { saved })
    }
}

#[cfg(windows)]
impl Drop for EchoGuard {
    fn drop(&mut self) {
        // 恢复失败无从补救（终端已关/进程退出中）——尽力而为，不 panic。
        if let Ok(handle) = crossterm_winapi::Handle::current_in_handle() {
            let _ = crossterm_winapi::ConsoleMode::from(handle).set_mode(self.saved);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 纯函数（Unix）：只清 `ECHO`，`ICANON` / `ISIG` / `ECHOE` 等其它位一个都不丢。
    #[cfg(unix)]
    #[test]
    fn mute_echo_modes_clears_only_echo() {
        let src = LocalModes::ECHO
            | LocalModes::ICANON
            | LocalModes::ISIG
            | LocalModes::IEXTEN
            | LocalModes::ECHOE;
        let out = mute_echo_modes(src);
        assert!(!out.contains(LocalModes::ECHO), "ECHO 必须被清掉");
        assert!(out.contains(LocalModes::ICANON), "ICANON 不得被误清");
        assert!(out.contains(LocalModes::ISIG), "ISIG 不得被误清");
        assert!(out.contains(LocalModes::IEXTEN), "IEXTEN 不得被误清");
        assert!(out.contains(LocalModes::ECHOE), "ECHOE 不得被误清");
        // 幂等：再清一次结果不变。
        assert_eq!(mute_echo_modes(out), out);
        // 原本就没有 ECHO ⇒ 原样返回。
        let no_echo = LocalModes::ICANON;
        assert_eq!(mute_echo_modes(no_echo), no_echo);
    }

    /// 纯函数（Windows）：只清 `ENABLE_ECHO_INPUT` 位，其它位一个都不丢。
    #[cfg(windows)]
    #[test]
    fn mute_echo_bits_clears_only_echo_input() {
        let src = ENABLE_ECHO_INPUT | 0x0002 | 0x0001 | 0x0080;
        let out = mute_echo_bits(src);
        assert_eq!(out & ENABLE_ECHO_INPUT, 0, "ENABLE_ECHO_INPUT 必须被清掉");
        assert_eq!(out & 0x0002, 0x0002, "LINE_INPUT 不得被误清");
        assert_eq!(out & 0x0001, 0x0001, "PROCESSED_INPUT 不得被误清");
        assert_eq!(out & 0x0080, 0x0080, "其它位不得被误清");
        // 幂等。
        assert_eq!(mute_echo_bits(out), out);
        // 原本就没有该位 ⇒ 原样返回。
        assert_eq!(mute_echo_bits(0x0001), 0x0001);
    }

    /// 非 tty 环境下 `EchoGuard::new` 必须正常返回（Err，不 panic、不挂死）。
    #[test]
    fn echo_guard_does_not_panic_without_tty() {
        let _ = EchoGuard::new(); // Ok（有 tty）/ Err（无 tty）都必须正常返回
    }
}
