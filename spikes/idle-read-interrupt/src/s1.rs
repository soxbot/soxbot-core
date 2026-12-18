//! **S1**：自定义 `Connector` 把「deadline 派生的剩余预算」**覆写**为固定 `T_idle`。
//!
//! ## 为什么是「附加一层 Transport 包装」而不是「自己 set_read_timeout」
//!
//! 侦察结论（`ureq-3.4.2` 源码，全部已核）：
//!
//! - 产品派生的读超时链路是
//!   `run.rs:678` `timings.next_timeout(Timeout::RecvBody)`
//!   → `connection.maybe_await_input(timeout)`
//!   → `RustlsTransport::await_input`（`tls/rustls.rs:261`，内部
//!     `self.stream.get_mut().set_timeout(timeout)`）
//!   → `TcpTransport::await_input`（`transport/tcp.rs:250`，内部
//!     `maybe_update_timeout(.., TcpStream::set_read_timeout)`）。
//! - 即 **SO_RCVTIMEO 通路本就存在**，只是 `NextTimeout.after` 由
//!   `CallTimings::next_timeout`（`timings.rs:151`）按 **deadline − now** 算出，
//!   每次读**递减**（总预算语义）。`Timeout::RecvBody` 的起算点是上一阶段
//!   完成时刻，读循环内**不重置** ⇒ ureq 原生**无法**表达 idle 语义。
//! - `NextTimeout { after, reason }` 与 `Connector`/`Transport`/`DefaultConnector`
//!   均为**公开 API**，故只需在**默认链末尾**追加一个包装层，把 `after` 换成
//!   固定 `T_idle`：`maybe_update_timeout` 只在值变化时才调 `set_read_timeout`，
//!   固定值 ⇒ 设一次即生效 ⇒ **每次 `read(2)` 重新计时 = SO_RCVTIMEO 原生空闲语义**。
//!
//! 这条路径对 `http://`（底层 `TcpTransport`）与 `https://`（底层 `RustlsTransport`
//! → `TransportAdapter` → `TcpTransport`）**同形**，故 MR-1.7 双态只需建两个 Agent。
//!
//! ## 与原登记（#153 §0）的差异声明
//!
//! 登记文本写的是「自定义 `Connector`（`Agent::with_parts`）+ `TcpStream::set_read_timeout`，
//! 经 `Connector::chain` 穿过 TLS 链」。实现形态细化为「在 `DefaultConnector` **之后**追加
//! 包装层、覆写 `NextTimeout.after`」——**机制同类**（自定义 Connector + SO_RCVTIMEO），
//! 但**不再手写 TCP/TLS 连接**，且自动继承代理/SOCKS 连接器。依据 = 上述源码事实。
//! 该细化须在 ADR 中如实登记（不得静默变更）。

use std::time::Duration;

use ureq::unversioned::resolver::DefaultResolver;
use ureq::unversioned::transport::time;
use ureq::unversioned::transport::{
    Buffers, ConnectionDetails, Connector, DefaultConnector, Either, NextTimeout, Transport,
};
use ureq::{Agent, Error};

/// 把下游给的一切读超时统一替换为固定 `idle`。
#[derive(Debug)]
struct FixedIdle<In> {
    inner: In,
    idle: time::Duration,
}

impl<In: Transport> Transport for FixedIdle<In> {
    fn buffers(&mut self) -> &mut dyn Buffers {
        self.inner.buffers()
    }

    fn transmit_output(&mut self, amount: usize, timeout: NextTimeout) -> Result<(), Error> {
        self.inner.transmit_output(amount, timeout)
    }

    fn await_input(&mut self, timeout: NextTimeout) -> Result<bool, Error> {
        // ★ 唯一改动点：`after` 换成固定值（保留原 reason，便于诊断）。
        self.inner.await_input(NextTimeout {
            after: self.idle,
            reason: timeout.reason,
        })
    }

    fn is_open(&mut self) -> bool {
        self.inner.is_open()
    }

    fn is_tls(&self) -> bool {
        self.inner.is_tls()
    }
}

#[derive(Debug)]
struct FixedIdleConnector {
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
                idle: self.idle,
            }))),
            // 无上游即无可包装（默认链里不会发生）。
            None => Ok(None),
        }
    }
}

/// 建 Agent。
///
/// - `idle = Some(d)` ⇒ **S1 形态**：默认链 + 末尾固定空闲超时层。
/// - `idle = None` ⇒ **产品原样**（仅 `DefaultConnector`，无固定空闲超时层）——S2 的**对照组**，
///   否则 S2 会把 S1 再测一遍（首版就犯了这个错，见 ADR「方法论事故」）。
/// - `ca_der = Some(..)` ⇒ https 腿（用夹具自签 CA 作信任根）；`None` ⇒ http 腿。
pub fn make_agent(idle: Option<Duration>, ca_der: Option<Vec<u8>>) -> Agent {
    let mut b = ureq::config::Config::builder()
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(10)));
    if let Some(ca) = ca_der {
        // `RootCerts` 要求 `Certificate<'static>`（DER 借用），故泄漏一次（spike 进程短命）。
        let leaked: &'static [u8] = Box::leak(ca.into_boxed_slice());
        let roots =
            ureq::tls::RootCerts::new_with_certs(&[ureq::tls::Certificate::from_der(leaked)]);
        b = b.tls_config(ureq::tls::TlsConfig::builder().root_certs(roots).build());
    }
    let config = b.build();

    match idle {
        Some(d) => {
            let connector = DefaultConnector::default().chain(FixedIdleConnector {
                idle: time::Duration::from_millis(d.as_millis() as u64),
            });
            Agent::with_parts(config, connector, DefaultResolver::default())
        }
        None => config.new_agent(),
    }
}
