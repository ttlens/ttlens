//! Raw-socket backend: builds ICMP/ICMPv6 echo requests itself and parses the replies.
//!
//! This backend sees every ICMP message the host receives, so it gets TTL-expired and
//! unreachable replies exactly as routers send them. It needs elevated rights: Administrator on
//! Windows, `CAP_NET_RAW` (or root) on Linux.

use std::io;
use std::mem::MaybeUninit;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::atomic::{AtomicU16, Ordering};
use std::time::{Duration, Instant};

use socket2::{Domain, Protocol, SockAddr, Socket, Type};

use crate::prober::{ProbeResult, Prober, ReplyKind, UnreachableCode};

const MAX_PAYLOAD: usize = 1400;
const RECV_BUFFER: usize = 2048;

/// Sequence numbers are shared by all probes of the process so replies can be matched.
static NEXT_SEQ: AtomicU16 = AtomicU16::new(1);

/// Probes with raw ICMP sockets. Each probe opens its own socket, so the prober holds no state.
#[derive(Debug, Clone, Copy, Default)]
pub struct RawSocketProber;

impl RawSocketProber {
    pub fn new() -> Self {
        Self
    }
}

impl Prober for RawSocketProber {
    async fn probe(
        &self,
        target: IpAddr,
        ttl: u8,
        payload_len: usize,
        timeout: Duration,
    ) -> ProbeResult {
        tokio::task::spawn_blocking(move || probe_blocking(target, ttl, payload_len, timeout))
            .await
            .unwrap_or_else(|e| ProbeResult::Error(format!("probe task failed: {e}")))
    }
}

/// What a received ICMP message means for one of our probes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Parsed {
    EchoReply,
    TtlExpired,
    Unreachable(UnreachableCode),
}

/// The Internet checksum (RFC 1071) of `data`.
pub(crate) fn checksum(data: &[u8]) -> u16 {
    let mut sum: u32 = data
        .chunks(2)
        .map(|c| u32::from(u16::from_be_bytes([c[0], *c.get(1).unwrap_or(&0)])))
        .sum();
    while sum > 0xffff {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    !(sum as u16)
}

/// An echo request. For ICMPv6 the checksum is left zero: the operating system fills it in
/// because it covers a pseudo-header that includes the source address.
pub(crate) fn echo_request(v6: bool, id: u16, seq: u16, payload_len: usize) -> Vec<u8> {
    let mut packet = vec![b' '; 8 + payload_len];
    packet[..8].fill(0);
    packet[0] = if v6 { 128 } else { 8 };
    packet[4..6].copy_from_slice(&id.to_be_bytes());
    packet[6..8].copy_from_slice(&seq.to_be_bytes());
    if !v6 {
        let sum = checksum(&packet);
        packet[2..4].copy_from_slice(&sum.to_be_bytes());
    }
    packet
}

/// Identifier and sequence number of the echo message at the start of `msg`.
fn id_and_seq(msg: &[u8]) -> Option<(u16, u16)> {
    let b = msg.get(4..8)?;
    Some((
        u16::from_be_bytes([b[0], b[1]]),
        u16::from_be_bytes([b[2], b[3]]),
    ))
}

fn v4_unreachable(code: u8) -> UnreachableCode {
    match code {
        0 => UnreachableCode::Network,
        1 => UnreachableCode::Host,
        2 => UnreachableCode::Protocol,
        3 => UnreachableCode::Port,
        9 | 10 | 13 => UnreachableCode::AdminProhibited,
        other => UnreachableCode::Other(u32::from(other)),
    }
}

fn v6_unreachable(code: u8) -> UnreachableCode {
    match code {
        0 => UnreachableCode::Network,
        1 => UnreachableCode::AdminProhibited,
        3 => UnreachableCode::Host,
        4 => UnreachableCode::Port,
        other => UnreachableCode::Other(u32::from(other)),
    }
}

/// Interpret a received IPv4 packet (raw IPv4 sockets deliver the IP header too).
/// Returns `None` for anything that is not a reply to the probe `id`/`seq`.
pub(crate) fn parse_v4(packet: &[u8], id: u16, seq: u16) -> Option<Parsed> {
    let ip_header = usize::from(*packet.first()? & 0x0f) * 4;
    if ip_header < 20 {
        return None;
    }
    let icmp = packet.get(ip_header..)?;
    let (kind, code) = (*icmp.first()?, *icmp.get(1)?);
    match kind {
        0 => (id_and_seq(icmp)? == (id, seq)).then_some(Parsed::EchoReply),
        3 | 11 => {
            // The error carries the start of our original packet: IP header + 8 bytes of ICMP.
            let inner = icmp.get(8..)?;
            let inner_header = usize::from(*inner.first()? & 0x0f) * 4;
            if inner_header < 20 {
                return None;
            }
            let original = inner.get(inner_header..)?;
            if *original.first()? != 8 || id_and_seq(original)? != (id, seq) {
                return None;
            }
            Some(if kind == 11 {
                Parsed::TtlExpired
            } else {
                Parsed::Unreachable(v4_unreachable(code))
            })
        }
        _ => None,
    }
}

/// Interpret a received ICMPv6 message (raw IPv6 sockets deliver no IP header).
pub(crate) fn parse_v6(message: &[u8], id: u16, seq: u16) -> Option<Parsed> {
    let (kind, code) = (*message.first()?, *message.get(1)?);
    match kind {
        129 => (id_and_seq(message)? == (id, seq)).then_some(Parsed::EchoReply),
        1 | 3 => {
            // The error carries our original packet: a 40-byte IPv6 header, then the echo.
            let original = message.get(8 + 40..)?;
            if *original.first()? != 128 || id_and_seq(original)? != (id, seq) {
                return None;
            }
            Some(if kind == 3 {
                Parsed::TtlExpired
            } else {
                Parsed::Unreachable(v6_unreachable(code))
            })
        }
        _ => None,
    }
}

fn is_timeout(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
    )
}

fn open_error(e: &io::Error) -> String {
    if e.kind() == io::ErrorKind::PermissionDenied {
        let how = if cfg!(windows) {
            "run from an elevated (Administrator) prompt, or use --backend icmp"
        } else {
            "run as root or grant CAP_NET_RAW (setcap cap_net_raw+ep)"
        };
        format!("cannot open a raw ICMP socket: permission denied; {how}")
    } else {
        format!("cannot open a raw ICMP socket: {e}")
    }
}

fn probe_blocking(target: IpAddr, ttl: u8, payload_len: usize, timeout: Duration) -> ProbeResult {
    let v6 = target.is_ipv6();
    let (domain, protocol, any) = if v6 {
        (
            Domain::IPV6,
            Protocol::ICMPV6,
            IpAddr::V6(Ipv6Addr::UNSPECIFIED),
        )
    } else {
        (
            Domain::IPV4,
            Protocol::ICMPV4,
            IpAddr::V4(Ipv4Addr::UNSPECIFIED),
        )
    };
    let socket = match Socket::new(domain, Type::RAW, Some(protocol)) {
        Ok(s) => s,
        Err(e) => return ProbeResult::Error(open_error(&e)),
    };
    let set_ttl = if v6 {
        socket.set_unicast_hops_v6(u32::from(ttl))
    } else {
        socket.set_ttl_v4(u32::from(ttl))
    };
    // Windows only delivers raw ICMP to sockets bound to a local address.
    let bound = socket.bind(&SockAddr::from(SocketAddr::new(any, 0)));
    if let Err(e) = set_ttl.and(bound) {
        return ProbeResult::Error(format!("cannot configure the raw socket: {e}"));
    }

    // The low 16 bits of the process id identify our probes among other ICMP traffic.
    let id = std::process::id() as u16;
    let seq = NEXT_SEQ.fetch_add(1, Ordering::Relaxed);
    let packet = echo_request(v6, id, seq, payload_len.min(MAX_PAYLOAD));
    let destination = SockAddr::from(SocketAddr::new(target, 0));

    let started = Instant::now();
    if let Err(e) = socket.send_to(&packet, &destination) {
        return ProbeResult::Error(format!("cannot send the echo request: {e}"));
    }

    let mut buffer = [MaybeUninit::<u8>::uninit(); RECV_BUFFER];
    loop {
        let Some(remaining) = timeout.checked_sub(started.elapsed()) else {
            return ProbeResult::Timeout;
        };
        if let Err(e) = socket.set_read_timeout(Some(remaining.max(Duration::from_millis(1)))) {
            return ProbeResult::Error(format!("cannot set the receive timeout: {e}"));
        }
        let (len, sender) = match socket.recv_from(&mut buffer) {
            Ok(received) => received,
            Err(e) if is_timeout(&e) => return ProbeResult::Timeout,
            Err(e) => return ProbeResult::Error(format!("receive failed: {e}")),
        };
        let rtt = started.elapsed();
        // SAFETY: recv_from initialised the first `len` bytes of `buffer`.
        let received = unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>(), len) };
        let parsed = if v6 {
            parse_v6(received, id, seq)
        } else {
            parse_v4(received, id, seq)
        };
        let (Some(parsed), Some(from)) = (parsed, sender.as_socket().map(|s| s.ip())) else {
            continue; // someone else's ICMP traffic
        };
        return match parsed {
            Parsed::EchoReply => ProbeResult::Reply {
                from,
                rtt,
                kind: ReplyKind::EchoReply,
            },
            Parsed::TtlExpired => ProbeResult::Reply {
                from,
                rtt,
                kind: ReplyKind::TtlExpired,
            },
            Parsed::Unreachable(code) => ProbeResult::Unreachable { from, code },
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: u16 = 0x1234;
    const SEQ: u16 = 7;

    /// A 20-byte IPv4 header followed by `icmp`.
    fn ipv4(icmp: &[u8]) -> Vec<u8> {
        let mut p = vec![0u8; 20];
        p[0] = 0x45;
        p.extend_from_slice(icmp);
        p
    }

    /// An ICMP error of `kind`/`code` quoting our echo request (`orig_id`/`orig_seq`).
    fn v4_error(kind: u8, code: u8, orig_id: u16, orig_seq: u16) -> Vec<u8> {
        let mut icmp = vec![kind, code, 0, 0, 0, 0, 0, 0];
        icmp.extend(ipv4(&echo_request(false, orig_id, orig_seq, 0)[..8]));
        ipv4(&icmp)
    }

    fn v6_error(kind: u8, code: u8, orig_id: u16, orig_seq: u16) -> Vec<u8> {
        let mut msg = vec![kind, code, 0, 0, 0, 0, 0, 0];
        msg.extend(vec![0u8; 40]);
        msg.extend_from_slice(&echo_request(true, orig_id, orig_seq, 0)[..8]);
        msg
    }

    #[test]
    fn checksum_matches_the_rfc_example() {
        // RFC 1071 section 3: the words 0x0001 0xf203 0xf4f5 0xf6f7 sum to 0xddf2.
        let data = [0x00, 0x01, 0xf2, 0x03, 0xf4, 0xf5, 0xf6, 0xf7];
        assert_eq!(checksum(&data), !0xddf2u16);
        assert_eq!(checksum(&[0xff]), !0xff00u16, "odd length is zero padded");
    }

    #[test]
    fn echo_request_has_a_valid_header_and_checksum() {
        let p = echo_request(false, ID, SEQ, 16);
        assert_eq!(p.len(), 24);
        assert_eq!(p[0], 8);
        assert_eq!(id_and_seq(&p), Some((ID, SEQ)));
        assert_eq!(
            checksum(&p),
            0,
            "a correct checksum makes the total verify to zero"
        );

        let p6 = echo_request(true, ID, SEQ, 0);
        assert_eq!(p6[0], 128);
        assert_eq!(&p6[2..4], &[0, 0], "the OS fills in the ICMPv6 checksum");
    }

    #[test]
    fn v4_echo_reply_matches_only_our_probe() {
        let mut reply = echo_request(false, ID, SEQ, 0);
        reply[0] = 0;
        assert_eq!(parse_v4(&ipv4(&reply), ID, SEQ), Some(Parsed::EchoReply));
        assert_eq!(parse_v4(&ipv4(&reply), ID, SEQ + 1), None, "other sequence");
        assert_eq!(parse_v4(&ipv4(&reply), ID + 1, SEQ), None, "other process");
    }

    #[test]
    fn v4_time_exceeded_and_unreachable_are_recognised() {
        assert_eq!(
            parse_v4(&v4_error(11, 0, ID, SEQ), ID, SEQ),
            Some(Parsed::TtlExpired)
        );
        assert_eq!(
            parse_v4(&v4_error(3, 1, ID, SEQ), ID, SEQ),
            Some(Parsed::Unreachable(UnreachableCode::Host))
        );
        assert_eq!(
            parse_v4(&v4_error(3, 13, ID, SEQ), ID, SEQ),
            Some(Parsed::Unreachable(UnreachableCode::AdminProhibited))
        );
        assert_eq!(parse_v4(&v4_error(11, 0, ID, SEQ + 1), ID, SEQ), None);
    }

    #[test]
    fn v6_messages_are_recognised() {
        let mut reply = echo_request(true, ID, SEQ, 0);
        reply[0] = 129;
        assert_eq!(parse_v6(&reply, ID, SEQ), Some(Parsed::EchoReply));
        assert_eq!(
            parse_v6(&v6_error(3, 0, ID, SEQ), ID, SEQ),
            Some(Parsed::TtlExpired)
        );
        assert_eq!(
            parse_v6(&v6_error(1, 4, ID, SEQ), ID, SEQ),
            Some(Parsed::Unreachable(UnreachableCode::Port))
        );
        assert_eq!(parse_v6(&v6_error(3, 0, ID, SEQ + 1), ID, SEQ), None);
    }

    #[test]
    fn ignores_unrelated_icmp_types() {
        let router_advert = [134u8, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(parse_v6(&router_advert, ID, SEQ), None);
        let redirect = ipv4(&[5, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(parse_v4(&redirect, ID, SEQ), None);
    }

    #[test]
    fn truncated_or_garbage_packets_never_panic() {
        let valid = [
            v4_error(11, 0, ID, SEQ),
            v4_error(3, 3, ID, SEQ),
            ipv4(&echo_request(false, ID, SEQ, 8)),
        ];
        for packet in &valid {
            for len in 0..=packet.len() {
                let _ = parse_v4(&packet[..len], ID, SEQ);
            }
        }
        let valid6 = [v6_error(3, 0, ID, SEQ), v6_error(1, 0, ID, SEQ)];
        for packet in &valid6 {
            for len in 0..=packet.len() {
                let _ = parse_v6(&packet[..len], ID, SEQ);
            }
        }
        // A header length field that points past the end of the packet.
        assert_eq!(parse_v4(&[0x4f, 0, 0, 0], ID, SEQ), None);
        assert_eq!(
            parse_v4(&[0x40; 30], ID, SEQ),
            None,
            "header length below 20"
        );
    }

    /// Needs Administrator / CAP_NET_RAW. Run with `cargo test -- --ignored` from an elevated shell.
    #[tokio::test]
    #[ignore = "needs elevated privileges"]
    async fn loopback_echo_replies_over_raw_sockets() {
        let result = RawSocketProber::new()
            .probe(
                IpAddr::V4(Ipv4Addr::LOCALHOST),
                64,
                32,
                Duration::from_secs(2),
            )
            .await;
        assert!(
            matches!(
                result,
                ProbeResult::Reply {
                    kind: ReplyKind::EchoReply,
                    ..
                }
            ),
            "got {result:?}"
        );
    }
}
