use std::net::IpAddr;
use std::time::Duration;

/// What kind of ICMP message answered a probe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyKind {
    /// Intermediate router reported TTL expired in transit.
    TtlExpired,
    /// The destination answered the echo request.
    EchoReply,
}

/// Why a hop reported the destination as unreachable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnreachableCode {
    Network,
    Host,
    Protocol,
    Port,
    AdminProhibited,
    /// A platform status code with no dedicated variant.
    Other(u32),
}

/// Outcome of a single probe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeResult {
    Reply {
        from: IpAddr,
        rtt: Duration,
        kind: ReplyKind,
    },
    Unreachable {
        from: IpAddr,
        code: UnreachableCode,
    },
    Timeout,
    /// Local failure (permissions, socket error, ...), not a network result.
    Error(String),
}

/// A source of probes. Backends: Win32 ICMP API, raw sockets, and a mock for tests.
pub trait Prober: Send + Sync {
    fn probe(
        &self,
        target: IpAddr,
        ttl: u8,
        payload_len: usize,
        timeout: Duration,
    ) -> impl std::future::Future<Output = ProbeResult> + Send;
}
