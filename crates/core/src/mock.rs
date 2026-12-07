//! A scripted [`Prober`] for tests: no network, fully deterministic.

use std::collections::{HashMap, VecDeque};
use std::net::IpAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use crate::prober::{ProbeResult, Prober};

/// Replays scripted results per TTL. A TTL with no (more) scripted results times out.
#[derive(Debug, Default)]
pub struct MockProber {
    script: Mutex<HashMap<u8, VecDeque<ProbeResult>>>,
    calls: AtomicUsize,
}

impl MockProber {
    pub fn new() -> Self {
        Self::default()
    }

    /// Queue `results` for `ttl`; they are returned in order, one per probe.
    pub fn with(self, ttl: u8, results: impl IntoIterator<Item = ProbeResult>) -> Self {
        self.lock().entry(ttl).or_default().extend(results);
        self
    }

    /// Total number of probes issued so far.
    pub fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<u8, VecDeque<ProbeResult>>> {
        // A poisoned lock only means another test thread panicked; the data is still usable.
        self.script.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Prober for MockProber {
    async fn probe(
        &self,
        _target: IpAddr,
        ttl: u8,
        _payload_len: usize,
        _timeout: Duration,
    ) -> ProbeResult {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.lock()
            .get_mut(&ttl)
            .and_then(VecDeque::pop_front)
            .unwrap_or(ProbeResult::Timeout)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prober::ReplyKind;
    use crate::stats::HopStats;
    use std::net::Ipv4Addr;

    const TARGET: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1));
    const HOP1: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 254));

    fn reply(from: IpAddr, ms: u64, kind: ReplyKind) -> ProbeResult {
        ProbeResult::Reply {
            from,
            rtt: Duration::from_millis(ms),
            kind,
        }
    }

    async fn probe(p: &MockProber, ttl: u8) -> ProbeResult {
        p.probe(TARGET, ttl, 64, Duration::from_secs(1)).await
    }

    #[tokio::test]
    async fn replays_results_in_order_then_times_out() {
        let p = MockProber::new().with(
            1,
            [
                reply(HOP1, 5, ReplyKind::TtlExpired),
                ProbeResult::Timeout,
                reply(HOP1, 7, ReplyKind::TtlExpired),
            ],
        );
        assert_eq!(probe(&p, 1).await, reply(HOP1, 5, ReplyKind::TtlExpired));
        assert_eq!(probe(&p, 1).await, ProbeResult::Timeout);
        assert_eq!(probe(&p, 1).await, reply(HOP1, 7, ReplyKind::TtlExpired));
        assert_eq!(probe(&p, 1).await, ProbeResult::Timeout, "script exhausted");
        assert_eq!(p.calls(), 4);
    }

    #[tokio::test]
    async fn ttls_are_independent() {
        let p = MockProber::new()
            .with(1, [reply(HOP1, 5, ReplyKind::TtlExpired)])
            .with(2, [reply(TARGET, 9, ReplyKind::EchoReply)]);
        assert_eq!(probe(&p, 2).await, reply(TARGET, 9, ReplyKind::EchoReply));
        assert_eq!(probe(&p, 3).await, ProbeResult::Timeout, "unscripted ttl");
        assert_eq!(probe(&p, 1).await, reply(HOP1, 5, ReplyKind::TtlExpired));
    }

    #[tokio::test]
    async fn drives_hop_stats_with_loss_and_jitter() {
        let p = MockProber::new().with(
            1,
            [
                reply(HOP1, 10, ReplyKind::TtlExpired),
                ProbeResult::Timeout,
                reply(HOP1, 30, ReplyKind::TtlExpired),
                ProbeResult::Timeout,
            ],
        );
        let mut stats = HopStats::new();
        for _ in 0..4 {
            match probe(&p, 1).await {
                ProbeResult::Reply { rtt, .. } => stats.record_reply(rtt),
                _ => stats.record_timeout(),
            }
        }
        assert_eq!(stats.loss_percent(), 50.0);
        assert_eq!(stats.avg(), Some(Duration::from_millis(20)));
        assert_eq!(stats.best(), Some(Duration::from_millis(10)));
        assert_eq!(stats.worst(), Some(Duration::from_millis(30)));
    }
}
