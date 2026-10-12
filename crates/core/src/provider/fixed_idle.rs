//! 固定空闲超时的 Transport 包装层（Issue #152 T2 · **ADR-029 S1 生产落地**）。
//!
//! 机制与 `spikes/idle-read-interrupt/src/s1.rs` 同形（ADR-029 §3，`accepted`）：
//! 在 [`ureq::unversioned::transport::DefaultConnector`] **之后**追加一层
//! [`Transport`](ureq::unversioned::transport::Transport) 包装，把体读阶段每次读的
//! `NextTimeout.after` **覆写为固定值**（`min(T_idle, T_total 剩余预算)`，§6.2.1）；
//! SO_RCVTIMEO 由 ureq 既有通路落到 socket，固定值 ⇒ 设一次即生效 ⇒
//! 每次 `read(2)` 重新计时 = **真正的 idle 语义**。
//!
//! 硬约束（ADR-029 §7 副产品，T2 必须遵守）：
//! 1. 超时类别**由流层自计时判定**，**不得依赖** `io::ErrorKind`——实测经 rustls
//!    包裹后返回 `Other` 而非 `TimedOut`（见 `client.rs` 的 `ChatStream` 看门狗）；
//! 2. 超时后连接**被丢弃**（不复用）⇒ 重试必然走新连接（满足 §6.5 前提）。
//!
//! `ureq =3.4.2` 精确锁定（`unversioned::transport` 不跟随 semver，ADR-029 §6）；
//! 升级 ureq 时须以 spike 夹具（`spikes/idle-read-interrupt/`）作回归。

use ureq::unversioned::resolver::DefaultResolver;
use ureq::unversioned::transport::time;
use ureq::unversioned::transport::{
    Buffers, ConnectionDetails, Connector, DefaultConnector, Either, NextTimeout, Transport,
};
use ureq::{Agent, Error};

/// 读超时按「首字节前/后」分档（F1：T_first_byte 精度）。
///
/// - 首字节前（`!got_first_byte`）：`after = first_byte`（`min(T_first_byte, T_total)`）；
/// - 首字节后（`got_first_byte`）：`after = idle`（`min(T_idle, T_total)`）；
/// - `first_byte` 与 `idle` 相等时（如 `TINY_BUDGET`）⇒ 退化为固定值（同 ADR-029 §3 原形态）。
#[derive(Debug)]
struct FixedIdle<In> {
    inner: In,
    first_byte: time::Duration,
    idle: time::Duration,
    got_first_byte: bool,
}

impl<In: Transport> Transport for FixedIdle<In> {
    fn buffers(&mut self) -> &mut dyn Buffers {
        self.inner.buffers()
    }

    fn transmit_output(&mut self, amount: usize, timeout: NextTimeout) -> Result<(), Error> {
        self.inner.transmit_output(amount, timeout)
    }

    fn await_input(&mut self, timeout: NextTimeout) -> Result<bool, Error> {
        // F1：首字节前用 `first_byte`、后用 `idle`（保留原 reason 便于诊断）。
        let after = if !self.got_first_byte {
            self.first_byte
        } else {
            self.idle
        };
        let r = self.inner.await_input(NextTimeout {
            after,
            reason: timeout.reason,
        });
        // 首个字节到达（socket 可读）⇒ 切换到 idle 档。
        if matches!(r, Ok(true)) {
            self.got_first_byte = true;
        }
        r
    }

    fn is_open(&mut self) -> bool {
        self.inner.is_open()
    }

    fn is_tls(&self) -> bool {
        self.inner.is_tls()
    }
}

/// 追加在默认链**末尾**的连接器（ADR-029 §3：自动继承 socks/CONNECT/TCP/rustls 整条链）。
#[derive(Debug)]
struct FixedIdleConnector {
    first_byte: time::Duration,
    idle: time::Duration,
}

impl<In: Transport> Connector<In> for FixedIdleConnector {
    type Out = Either<In, FixedIdle<In>>;

    fn connect(
        &self,
        _details: &ConnectionDetails,
        chained: Option<In>,
    ) -> Result<Option<Self::Out>, Error> {
        match chained {
            Some(t) => Ok(Some(Either::B(FixedIdle {
                inner: t,
                first_byte: self.first_byte,
                idle: self.idle,
                got_first_byte: false,
            }))),
            // 无上游即无可包装（默认链里不会发生）。
            None => Ok(None),
        }
    }
}

/// 以 **S1 形态**建 Agent（ADR-029 §3）。
///
/// - `idle > 0` ⇒ 默认链 + 末尾分档超时层（首字节前 `first_byte`、后 `idle`；F1）；
/// - `idle = 0` ⇒ 看门狗关闭，产品原样（`DefaultConnector`，无包装层）；
/// - `first_byte = 0`（T_first_byte 关闭）⇒ 首字节前用 `idle`（不区分，同原形态）。
///
/// 与产品 `Config` 的差异只在连接器面；`http_status_as_error(false)` 与
/// `timeout_connect(10s)` 与既有 `new()` 保持一致。
pub fn make_agent(
    config: ureq::config::Config,
    first_byte: std::time::Duration,
    idle: std::time::Duration,
) -> Agent {
    if idle.is_zero() {
        // 看门狗关闭（§6.2：预算置 0 = 关闭）——回归产品原样，不装包装层。
        return Agent::with_parts(
            config,
            DefaultConnector::default(),
            DefaultResolver::default(),
        );
    }
    // T_first_byte 关闭 ⇒ 首字节前用 idle（不区分，同原形态）。
    let fb = if first_byte.is_zero() {
        idle
    } else {
        first_byte
    };
    let connector = DefaultConnector::default().chain(FixedIdleConnector {
        first_byte: time::Duration::from_millis(fb.as_millis() as u64),
        idle: time::Duration::from_millis(idle.as_millis() as u64),
    });
    Agent::with_parts(config, connector, DefaultResolver::default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ureq::unversioned::transport::LazyBuffers;

    /// 假 Transport：记录收到的 NextTimeout，返回预设结果（验证覆写行为的对照组）。
    /// `await_ok = None` ⇒ 返回固定 Err（ConnectionFailed；ureq::Error 不可 Clone 故用标志重建）。
    #[derive(Debug)]
    struct ProbeTransport {
        buffers: LazyBuffers,
        seen: Vec<NextTimeout>,
        await_ok: Option<bool>,
    }

    impl Transport for ProbeTransport {
        fn buffers(&mut self) -> &mut dyn Buffers {
            &mut self.buffers
        }

        fn transmit_output(&mut self, _amount: usize, timeout: NextTimeout) -> Result<(), Error> {
            self.seen.push(timeout);
            Ok(())
        }

        fn await_input(&mut self, timeout: NextTimeout) -> Result<bool, Error> {
            self.seen.push(timeout);
            self.await_ok.ok_or(Error::ConnectionFailed)
        }

        fn is_open(&mut self) -> bool {
            true
        }

        fn is_tls(&self) -> bool {
            false
        }
    }

    fn probe(await_ok: Option<bool>) -> ProbeTransport {
        ProbeTransport {
            buffers: LazyBuffers::new(1024, 1024),
            seen: Vec::new(),
            await_ok,
        }
    }

    fn timeout(after_ms: u64) -> NextTimeout {
        NextTimeout {
            after: time::Duration::from_millis(after_ms),
            reason: ureq::Timeout::RecvBody,
        }
    }

    /// ★ 核心行为：await_input 的 `after` 被覆写为固定 idle（ADR-029 §3 唯一改动点），
    /// `reason` 保留（便于诊断）。
    #[test]
    fn await_input_overrides_after_keeps_reason() {
        let idle = time::Duration::from_millis(1234);
        let mut fixed = FixedIdle {
            inner: probe(Some(true)),
            first_byte: idle,
            idle,
            got_first_byte: false,
        };
        let out = fixed.await_input(timeout(999)).expect("应透传结果");
        assert!(out);
        assert_eq!(fixed.inner.seen.len(), 1);
        assert_eq!(
            fixed.inner.seen[0].after, idle,
            "after 必须被覆写为固定 idle"
        );
        assert_eq!(
            fixed.inner.seen[0].reason,
            ureq::Timeout::RecvBody,
            "reason 必须保留"
        );
    }

    /// transmit_output 委派不动（写路径超时不受 S1 层影响）。
    #[test]
    fn transmit_output_delegates_untouched() {
        let mut fixed = FixedIdle {
            inner: probe(Some(true)),
            first_byte: time::Duration::from_millis(10),
            idle: time::Duration::from_millis(10),
            got_first_byte: false,
        };
        fixed.transmit_output(0, timeout(555)).expect("应透传");
        assert_eq!(fixed.inner.seen.len(), 1);
        assert_eq!(
            fixed.inner.seen[0].after,
            time::Duration::from_millis(555),
            "写路径不覆写"
        );
    }

    /// is_open / is_tls 委派。
    #[test]
    fn probes_delegate() {
        let mut fixed = FixedIdle {
            inner: probe(Some(true)),
            first_byte: time::Duration::from_millis(10),
            idle: time::Duration::from_millis(10),
            got_first_byte: false,
        };
        assert!(fixed.is_open());
        assert!(!fixed.is_tls());
    }

    /// await_result 错误透传（错误分类由上层自计时判定，本层不改写错误）。
    #[test]
    fn await_input_error_passes_through() {
        let mut fixed = FixedIdle {
            inner: probe(None),
            first_byte: time::Duration::from_millis(10),
            idle: time::Duration::from_millis(10),
            got_first_byte: false,
        };
        assert!(fixed.await_input(timeout(1)).is_err());
    }

    /// F1：首字节前用 `first_byte`、首字节后用 `idle`（T_first_byte 精度）。
    #[test]
    fn await_input_first_byte_then_idle_switches_after() {
        let first_byte = time::Duration::from_millis(100);
        let idle = time::Duration::from_millis(200);
        let mut fixed = FixedIdle {
            inner: probe(Some(true)),
            first_byte,
            idle,
            got_first_byte: false,
        };
        // 首字节前：after = first_byte
        fixed.await_input(timeout(999)).expect("应透传");
        assert_eq!(
            fixed.inner.seen[0].after, first_byte,
            "首字节前用 first_byte"
        );
        // 首字节后：after = idle
        fixed.await_input(timeout(999)).expect("应透传");
        assert_eq!(fixed.inner.seen[1].after, idle, "首字节后用 idle");
    }

    /// idle=0 ⇒ 不装包装层（看门狗关闭路径可构造）。
    #[test]
    fn zero_idle_builds_plain_agent() {
        let config = ureq::config::Config::builder().build();
        let _agent = make_agent(config, std::time::Duration::ZERO, std::time::Duration::ZERO);
    }

    /// idle>0 ⇒ S1 形态 Agent 可构造（连接器链在首次连接时才实例化，无法直接断言
    /// 内部包装；行为面由 `client.rs` 的 mock 集成测试覆盖）。
    #[test]
    fn nonzero_idle_builds_wrapped_agent() {
        let config = ureq::config::Config::builder().build();
        let _agent = make_agent(
            config,
            std::time::Duration::from_millis(50),
            std::time::Duration::from_millis(50),
        );
    }

    /// F1：`first_byte=0`（T_first_byte 关闭）⇒ 首字节前用 idle（不区分，同原形态）。
    #[test]
    fn zero_first_byte_uses_idle() {
        let config = ureq::config::Config::builder().build();
        let _agent = make_agent(
            config,
            std::time::Duration::ZERO,
            std::time::Duration::from_millis(50),
        );
    }
}
