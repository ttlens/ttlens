//! Windows backend built on the Win32 ICMP helper API (`iphlpapi`).
//!
//! No administrator rights are needed. Limitations of this API: round-trip times have
//! millisecond resolution, and Windows may drop some TTL-expired replies (the roadmap plans a
//! raw-socket backend for that).

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::Duration;

use windows::Win32::Foundation::{GetLastError, HANDLE};
use windows::Win32::NetworkManagement::IpHelper::{
    Icmp6CreateFile, Icmp6SendEcho2, IcmpCloseHandle, IcmpCreateFile, IcmpSendEcho,
    ICMPV6_ECHO_REPLY_LH, ICMP_ECHO_REPLY, IP_DEST_HOST_UNREACHABLE, IP_DEST_NET_UNREACHABLE,
    IP_DEST_PORT_UNREACHABLE, IP_DEST_PROT_UNREACHABLE, IP_OPTION_INFORMATION, IP_REQ_TIMED_OUT,
    IP_SUCCESS, IP_TTL_EXPIRED_TRANSIT,
};
use windows::Win32::Networking::WinSock::{
    AF_INET6, IN6_ADDR, IN6_ADDR_0, SOCKADDR_IN6, SOCKADDR_IN6_0,
};

use crate::prober::{ProbeResult, Prober, ReplyKind, UnreachableCode};

/// Largest echo payload the API accepts in a `u16` size field, minus header headroom.
const MAX_PAYLOAD: usize = 65_000;
/// Slack added to the reply buffer on top of what the API documents as the minimum.
const REPLY_SLACK: usize = 64;

/// Probes with `IcmpSendEcho` (IPv4) and `Icmp6SendEcho2` (IPv6). Each probe opens its own
/// handle, so the prober holds no state and probes can run concurrently.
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
        tokio::task::spawn_blocking(move || match target {
            IpAddr::V4(t) => send_echo(t, ttl, payload_len, timeout),
            IpAddr::V6(t) => send_echo6(t, ttl, payload_len, timeout),
        })
        .await
        .unwrap_or_else(|e| ProbeResult::Error(format!("probe task failed: {e}")))
    }
}

/// Closes the ICMP handle when dropped.
struct IcmpHandle(HANDLE);

impl Drop for IcmpHandle {
    fn drop(&mut self) {
        // SAFETY: the handle came from a successful IcmpCreateFile/Icmp6CreateFile and is
        // closed exactly once.
        let _ = unsafe { IcmpCloseHandle(self.0) };
    }
}

fn request_payload(payload_len: usize) -> Vec<u8> {
    vec![b' '; payload_len.min(MAX_PAYLOAD)]
}

fn request_options(ttl: u8) -> IP_OPTION_INFORMATION {
    IP_OPTION_INFORMATION {
        Ttl: ttl,
        Tos: 0,
        Flags: 0,
        OptionsSize: 0,
        OptionsData: std::ptr::null_mut(),
    }
}

fn timeout_ms(timeout: Duration) -> u32 {
    u32::try_from(timeout.as_millis())
        .unwrap_or(u32::MAX)
        .max(1)
}

/// Result for a call that returned no replies: a plain timeout or a real failure.
fn no_reply(call: &str) -> ProbeResult {
    // SAFETY: no preconditions; reads the calling thread's last error.
    let code = unsafe { GetLastError() }.0;
    if code == IP_REQ_TIMED_OUT {
        ProbeResult::Timeout
    } else {
        ProbeResult::Error(format!("{call} failed: Win32 error {code}"))
    }
}

fn send_echo(target: Ipv4Addr, ttl: u8, payload_len: usize, timeout: Duration) -> ProbeResult {
    // SAFETY: no preconditions; returns a handle or an error.
    let handle = match unsafe { IcmpCreateFile() } {
        Ok(h) => IcmpHandle(h),
        Err(e) => return ProbeResult::Error(format!("IcmpCreateFile failed: {e}")),
    };

    let payload = request_payload(payload_len);
    let options = request_options(ttl);
    // Documented minimum: one ICMP_ECHO_REPLY, the echoed data, and 8 bytes for an ICMP error.
    let mut reply =
        vec![0u8; std::mem::size_of::<ICMP_ECHO_REPLY>() + payload.len() + 8 + REPLY_SLACK];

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
            timeout_ms(timeout),
        )
    };
    if replies == 0 {
        return no_reply("IcmpSendEcho");
    }

    // SAFETY: at least one reply was returned, so the buffer starts with an ICMP_ECHO_REPLY,
    // and the buffer is larger than that struct. The read is unaligned because a Vec<u8> gives
    // no alignment guarantee. The `Data` pointer in the copy is never dereferenced.
    let echo = unsafe { std::ptr::read_unaligned(reply.as_ptr().cast::<ICMP_ECHO_REPLY>()) };
    map_reply(
        echo.Status,
        IpAddr::V4(Ipv4Addr::from(echo.Address.to_ne_bytes())),
        Duration::from_millis(u64::from(echo.RoundTripTime)),
    )
}

fn sockaddr6(addr: Ipv6Addr) -> SOCKADDR_IN6 {
    SOCKADDR_IN6 {
        sin6_family: AF_INET6,
        sin6_port: 0,
        sin6_flowinfo: 0,
        sin6_addr: IN6_ADDR {
            u: IN6_ADDR_0 {
                Byte: addr.octets(),
            },
        },
        Anonymous: SOCKADDR_IN6_0 { sin6_scope_id: 0 },
    }
}

fn send_echo6(target: Ipv6Addr, ttl: u8, payload_len: usize, timeout: Duration) -> ProbeResult {
    // SAFETY: no preconditions; returns a handle or an error.
    let handle = match unsafe { Icmp6CreateFile() } {
        Ok(h) => IcmpHandle(h),
        Err(e) => return ProbeResult::Error(format!("Icmp6CreateFile failed: {e}")),
    };

    let payload = request_payload(payload_len);
    let options = request_options(ttl);
    let source = sockaddr6(Ipv6Addr::UNSPECIFIED);
    let dest = sockaddr6(target);
    // Documented minimum: one ICMPV6_ECHO_REPLY, the echoed data, 8 bytes for an ICMP error and
    // an IO_STATUS_BLOCK; the slack covers the latter.
    let mut reply =
        vec![0u8; std::mem::size_of::<ICMPV6_ECHO_REPLY_LH>() + payload.len() + 8 + REPLY_SLACK];

    // SAFETY: as for IcmpSendEcho. With no event and no APC routine the call is synchronous;
    // `source` and `dest` are valid SOCKADDR_IN6 values that outlive the call.
    let replies = unsafe {
        Icmp6SendEcho2(
            handle.0,
            None,
            None,
            None,
            &source,
            &dest,
            payload.as_ptr().cast(),
            payload.len() as u16,
            Some(&options),
            reply.as_mut_ptr().cast(),
            reply.len() as u32,
            timeout_ms(timeout),
        )
    };
    if replies == 0 {
        return no_reply("Icmp6SendEcho2");
    }

    // SAFETY: at least one reply was returned, so the buffer starts with an
    // ICMPV6_ECHO_REPLY_LH and is larger than that struct; the read is unaligned for the same
    // reason as in `send_echo`.
    let echo = unsafe { std::ptr::read_unaligned(reply.as_ptr().cast::<ICMPV6_ECHO_REPLY_LH>()) };
    // Copy out of the (packed) struct before using the field.
    let words = echo.Address.sin6_addr;
    let mut octets = [0u8; 16];
    for (chunk, word) in octets.chunks_exact_mut(2).zip(words) {
        // The words hold the address bytes in network order, as laid out in memory.
        chunk.copy_from_slice(&word.to_ne_bytes());
    }
    map_reply(
        echo.Status,
        IpAddr::V6(Ipv6Addr::from(octets)),
        Duration::from_millis(u64::from(echo.RoundTripTime)),
    )
}

/// Translate a reply status into a [`ProbeResult`].
fn map_reply(status: u32, from: IpAddr, rtt: Duration) -> ProbeResult {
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

    const HOP: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 254));
    const RTT: Duration = Duration::from_millis(12);

    #[test]
    fn maps_success_and_ttl_expired_to_replies() {
        assert_eq!(
            map_reply(IP_SUCCESS, HOP, RTT),
            ProbeResult::Reply {
                from: HOP,
                rtt: RTT,
                kind: ReplyKind::EchoReply
            }
        );
        assert_eq!(
            map_reply(IP_TTL_EXPIRED_TRANSIT, HOP, RTT),
            ProbeResult::Reply {
                from: HOP,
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
                from: HOP,
                code: UnreachableCode::Host
            }
        );
        assert_eq!(
            map_reply(IP_DEST_NET_UNREACHABLE, HOP, RTT),
            ProbeResult::Unreachable {
                from: HOP,
                code: UnreachableCode::Network
            }
        );
        assert_eq!(
            map_reply(99_999, HOP, RTT),
            ProbeResult::Unreachable {
                from: HOP,
                code: UnreachableCode::Other(99_999)
            }
        );
    }

    #[test]
    fn maps_timeout_status() {
        assert_eq!(map_reply(IP_REQ_TIMED_OUT, HOP, RTT), ProbeResult::Timeout);
    }

    #[test]
    fn sockaddr6_carries_the_address() {
        let addr: Ipv6Addr = "2001:db8::1".parse().unwrap();
        let sa = sockaddr6(addr);
        assert_eq!(sa.sin6_family, AF_INET6);
        // SAFETY: both union fields are plain byte/word arrays, so reading Byte is always valid.
        assert_eq!(unsafe { sa.sin6_addr.u.Byte }, addr.octets());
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

    /// Same over IPv6 loopback; needs the IPv6 stack enabled.
    #[tokio::test]
    #[ignore = "uses the real ICMP stack"]
    async fn loopback_echo_replies_ipv6() {
        let result = IcmpApiProber::new()
            .probe(
                IpAddr::V6(Ipv6Addr::LOCALHOST),
                64,
                32,
                Duration::from_secs(2),
            )
            .await;
        match result {
            ProbeResult::Reply { from, kind, .. } => {
                assert_eq!(from, IpAddr::V6(Ipv6Addr::LOCALHOST));
                assert_eq!(kind, ReplyKind::EchoReply);
            }
            other => panic!("expected an echo reply, got {other:?}"),
        }
    }
}
