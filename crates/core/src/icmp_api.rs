//! Windows backend built on the Win32 ICMP helper API (`iphlpapi`).
//!
//! No administrator rights are needed. Limitations of this API: IPv4 only here (IPv6 is a
//! later milestone), round-trip times have millisecond resolution, and Windows may drop some
//! TTL-expired replies (see the roadmap, which plans a raw-socket backend for that).

use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

use windows::Win32::Foundation::{GetLastError, HANDLE};
use windows::Win32::NetworkManagement::IpHelper::{
    IcmpCloseHandle, IcmpCreateFile, IcmpSendEcho, ICMP_ECHO_REPLY, IP_DEST_HOST_UNREACHABLE,
    IP_DEST_NET_UNREACHABLE, IP_DEST_PORT_UNREACHABLE, IP_DEST_PROT_UNREACHABLE,
    IP_OPTION_INFORMATION, IP_REQ_TIMED_OUT, IP_SUCCESS, IP_TTL_EXPIRED_TRANSIT,
};

use crate::prober::{ProbeResult, Prober, ReplyKind, UnreachableCode};

/// Largest echo payload the API accepts in a `u16` size field, minus header headroom.
const MAX_PAYLOAD: usize = 65_000;
/// Slack added to the reply buffer on top of what the API documents as the minimum.
const REPLY_SLACK: usize = 64;

/// Probes with `IcmpSendEcho`. Each probe opens its own handle, so the prober holds no state
/// and probes can run concurrently.
#[derive(Debug, Clone, Copy, Default)]
pub struct IcmpApiProber;

impl IcmpApiProber {
    pub fn new() -> Self {
        Self
    }
}

impl Prober for IcmpApiProber {
    async fn probe(
        &self,
        target: IpAddr,
        ttl: u8,
        payload_len: usize,
        timeout: Duration,
    ) -> ProbeResult {
        let IpAddr::V4(target) = target else {
            return ProbeResult::Error("IcmpApiProber supports IPv4 only for now".into());
        };
        tokio::task::spawn_blocking(move || send_echo(target, ttl, payload_len, timeout))
            .await
            .unwrap_or_else(|e| ProbeResult::Error(format!("probe task failed: {e}")))
    }
}

/// Closes the ICMP handle when dropped.
struct IcmpHandle(HANDLE);

impl Drop for IcmpHandle {
    fn drop(&mut self) {
        // SAFETY: the handle came from a successful IcmpCreateFile and is closed exactly once.
        let _ = unsafe { IcmpCloseHandle(self.0) };
    }
}

fn send_echo(target: Ipv4Addr, ttl: u8, payload_len: usize, timeout: Duration) -> ProbeResult {
    // SAFETY: no preconditions; returns a handle or an error.
    let handle = match unsafe { IcmpCreateFile() } {
        Ok(h) => IcmpHandle(h),
        Err(e) => return ProbeResult::Error(format!("IcmpCreateFile failed: {e}")),
    };

    let payload = vec![b' '; payload_len.min(MAX_PAYLOAD)];
    let options = IP_OPTION_INFORMATION {
        Ttl: ttl,
        Tos: 0,
        Flags: 0,
        OptionsSize: 0,
        OptionsData: std::ptr::null_mut(),
    };
    // Documented minimum: one ICMP_ECHO_REPLY, the echoed data, and 8 bytes for an ICMP error.
    let mut reply =
        vec![0u8; std::mem::size_of::<ICMP_ECHO_REPLY>() + payload.len() + 8 + REPLY_SLACK];
    let timeout_ms = u32::try_from(timeout.as_millis())
        .unwrap_or(u32::MAX)
        .max(1);

    // SAFETY: `payload`, `options` and `reply` outlive the call; the sizes passed match the
    // buffers; the call blocks until it returns, so nothing is used after it completes.
    let replies = unsafe {
        IcmpSendEcho(
            handle.0,
            u32::from_ne_bytes(target.octets()),
            payload.as_ptr().cast(),
            payload.len() as u16,
            Some(&options),
            reply.as_mut_ptr().cast(),
            reply.len() as u32,
            timeout_ms,
        )
    };

    if replies == 0 {
        // SAFETY: no preconditions; reads the calling thread's last error.
        let code = unsafe { GetLastError() }.0;
        return if code == IP_REQ_TIMED_OUT {
            ProbeResult::Timeout
        } else {
            ProbeResult::Error(format!("IcmpSendEcho failed: Win32 error {code}"))
        };
    }

    // SAFETY: at least one reply was returned, so the buffer starts with an ICMP_ECHO_REPLY,
    // and the buffer is larger than that struct. The read is unaligned because a Vec<u8> gives
    // no alignment guarantee. The `Data` pointer in the copy is never dereferenced.
    let echo = unsafe { std::ptr::read_unaligned(reply.as_ptr().cast::<ICMP_ECHO_REPLY>()) };
    map_reply(
        echo.Status,
        Ipv4Addr::from(echo.Address.to_ne_bytes()),
        Duration::from_millis(u64::from(echo.RoundTripTime)),
    )
}

/// Translate a reply status into a [`ProbeResult`].
fn map_reply(status: u32, from: Ipv4Addr, rtt: Duration) -> ProbeResult {
    let from = IpAddr::V4(from);
    match status {
        IP_SUCCESS => ProbeResult::Reply {
            from,
            rtt,
            kind: ReplyKind::EchoReply,
        },
        IP_TTL_EXPIRED_TRANSIT => ProbeResult::Reply {
            from,
            rtt,
            kind: ReplyKind::TtlExpired,
        },
        IP_REQ_TIMED_OUT => ProbeResult::Timeout,
        IP_DEST_NET_UNREACHABLE => unreachable_from(from, UnreachableCode::Network),
        IP_DEST_HOST_UNREACHABLE => unreachable_from(from, UnreachableCode::Host),
        IP_DEST_PROT_UNREACHABLE => unreachable_from(from, UnreachableCode::Protocol),
        IP_DEST_PORT_UNREACHABLE => unreachable_from(from, UnreachableCode::Port),
        other => unreachable_from(from, UnreachableCode::Other(other)),
    }
}

fn unreachable_from(from: IpAddr, code: UnreachableCode) -> ProbeResult {
    ProbeResult::Unreachable { from, code }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOP: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 254);
    const RTT: Duration = Duration::from_millis(12);

    #[test]
    fn maps_success_and_ttl_expired_to_replies() {
        assert_eq!(
            map_reply(IP_SUCCESS, HOP, RTT),
            ProbeResult::Reply {
                from: IpAddr::V4(HOP),
                rtt: RTT,
                kind: ReplyKind::EchoReply
            }
        );
        assert_eq!(
            map_reply(IP_TTL_EXPIRED_TRANSIT, HOP, RTT),
            ProbeResult::Reply {
                from: IpAddr::V4(HOP),
                rtt: RTT,
                kind: ReplyKind::TtlExpired
            }
        );
    }

    #[test]
    fn maps_unreachable_and_unknown_statuses() {
        assert_eq!(
            map_reply(IP_DEST_HOST_UNREACHABLE, HOP, RTT),
            ProbeResult::Unreachable {
                from: IpAddr::V4(HOP),
                code: UnreachableCode::Host
            }
        );
        assert_eq!(
            map_reply(IP_DEST_NET_UNREACHABLE, HOP, RTT),
            ProbeResult::Unreachable {
                from: IpAddr::V4(HOP),
                code: UnreachableCode::Network
            }
        );
        assert_eq!(
            map_reply(99_999, HOP, RTT),
            ProbeResult::Unreachable {
                from: IpAddr::V4(HOP),
                code: UnreachableCode::Other(99_999)
            }
        );
    }

    #[test]
    fn maps_timeout_status() {
        assert_eq!(map_reply(IP_REQ_TIMED_OUT, HOP, RTT), ProbeResult::Timeout);
    }

    #[tokio::test]
    async fn ipv6_is_rejected_for_now() {
        let result = IcmpApiProber::new()
            .probe(
                IpAddr::V6("::1".parse().unwrap()),
                64,
                32,
                Duration::from_secs(1),
            )
            .await;
        assert!(matches!(result, ProbeResult::Error(_)));
    }

    /// Talks to the real Windows ICMP stack over loopback. Run with `cargo test -- --ignored`.
    #[tokio::test]
    #[ignore = "uses the real ICMP stack"]
    async fn loopback_echo_replies() {
        let result = IcmpApiProber::new()
            .probe(
                IpAddr::V4(Ipv4Addr::LOCALHOST),
                64,
                32,
                Duration::from_secs(2),
            )
            .await;
        match result {
            ProbeResult::Reply { from, kind, .. } => {
                assert_eq!(from, IpAddr::V4(Ipv4Addr::LOCALHOST));
                assert_eq!(kind, ReplyKind::EchoReply);
            }
            other => panic!("expected an echo reply, got {other:?}"),
        }
    }
}
