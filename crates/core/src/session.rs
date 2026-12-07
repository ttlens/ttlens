//! Session engine: runs probe cycles against one target and aggregates per-hop statistics.

use std::fmt;
use std::future::Future;
use std::net::IpAddr;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use tokio::task::JoinSet;
use tokio::time::{interval, MissedTickBehavior};

use crate::prober::{ProbeResult, Prober, ReplyKind};
use crate::stats::HopStats;

/// Settings for one trace session.
#[derive(Debug, Clone)]
pub struct SessionConfig {
    pub target: IpAddr,
    /// Highest TTL to probe (1..=255).
    pub max_hops: u8,
    pub payload_len: usize,
    /// Time between the start of two probe cycles.
    pub interval: Duration,
    /// Per-probe reply timeout.
    pub timeout: Duration,
    /// Stop after this many cycles; `None` runs until stopped.
    pub cycles: Option<u32>,
}

/// Statistics and addresses seen at one TTL.
#[derive(Debug, Clone, Default)]
pub struct Hop {
    pub stats: HopStats,
    /// Every distinct address that answered, in first-seen order (several means ECMP).
    pub addrs: Vec<IpAddr>,
}

impl Hop {
    fn note_addr(&mut self, addr: IpAddr) {
        if !self.addrs.contains(&addr) {
            self.addrs.push(addr);
        }
    }
}

/// A copy of the session state at one moment. Index `i` of `hops` is TTL `i + 1`.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub hops: Vec<Hop>,
    /// Lowest TTL at which the destination answered.
    pub reached_at: Option<u8>,
    pub cycles_done: u32,
}

impl Snapshot {
    /// How many hops are worth showing: up to the destination, or the last hop that answered.
    pub fn visible_len(&self) -> usize {
        if let Some(ttl) = self.reached_at {
            return usize::from(ttl);
        }
        let any_sent = self.hops.first().is_some_and(|h| h.stats.sent() > 0);
        self.hops
            .iter()
            .rposition(|h| h.stats.received() > 0 || !h.addrs.is_empty())
            .map_or(usize::from(any_sent), |i| i + 1)
    }
}

/// Why a session stopped early.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionError {
    /// The prober reported a local failure (permissions, socket error, ...).
    Probe(String),
    /// A probe task panicked or was cancelled.
    Task(String),
}

impl fmt::Display for SessionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Probe(m) => write!(f, "probe failed: {m}"),
            Self::Task(m) => write!(f, "probe task failed: {m}"),
        }
    }
}

impl std::error::Error for SessionError {}

/// Drives a [`Prober`] against one target.
pub struct Session<P> {
    cfg: SessionConfig,
    prober: Arc<P>,
    state: Arc<Mutex<Snapshot>>,
}

impl<P: Prober + 'static> Session<P> {
    pub fn new(cfg: SessionConfig, prober: P) -> Self {
        let state = Snapshot {
            hops: vec![Hop::default(); usize::from(cfg.max_hops)],
            ..Snapshot::default()
        };
        Self {
            cfg,
            prober: Arc::new(prober),
            state: Arc::new(Mutex::new(state)),
        }
    }

    /// A copy of the current state; safe to call while [`run`](Self::run) is in progress.
    pub fn snapshot(&self) -> Snapshot {
        self.lock().clone()
    }

    /// Run cycles until `cfg.cycles` is reached, `stop` completes, or the prober fails.
    pub async fn run(&self, stop: impl Future<Output = ()>) -> Result<(), SessionError> {
        tokio::pin!(stop);
        let mut tick = interval(self.cfg.interval);
        tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut done = 0u32;
        loop {
            tokio::select! {
                biased;
                () = &mut stop => return Ok(()),
                _ = tick.tick() => {}
            }
            tokio::select! {
                biased;
                () = &mut stop => return Ok(()),
                result = self.run_cycle() => result?,
            }
            done += 1;
            if self.cfg.cycles.is_some_and(|limit| done >= limit) {
                return Ok(());
            }
        }
    }

    async fn run_cycle(&self) -> Result<(), SessionError> {
        // Once the destination has answered, hops beyond it carry no information.
        let limit = self.lock().reached_at.unwrap_or(self.cfg.max_hops);
        let mut probes = JoinSet::new();
        for ttl in 1..=limit {
            let prober = Arc::clone(&self.prober);
            let (target, payload, timeout) =
                (self.cfg.target, self.cfg.payload_len, self.cfg.timeout);
            probes.spawn(async move { (ttl, prober.probe(target, ttl, payload, timeout).await) });
        }
        while let Some(joined) = probes.join_next().await {
            let (ttl, result) = joined.map_err(|e| SessionError::Task(e.to_string()))?;
            self.apply(ttl, result)?;
        }
        self.lock().cycles_done += 1;
        Ok(())
    }

    fn apply(&self, ttl: u8, result: ProbeResult) -> Result<(), SessionError> {
        let target = self.cfg.target;
        let mut state = self.lock();
        let mut reached = false;
        let hop = &mut state.hops[usize::from(ttl) - 1];
        match result {
            ProbeResult::Reply { from, rtt, kind } => {
                hop.stats.record_reply(rtt);
                hop.note_addr(from);
                reached = kind == ReplyKind::EchoReply;
            }
            ProbeResult::Unreachable { from, .. } => {
                hop.stats.record_timeout();
                hop.note_addr(from);
                reached = from == target;
            }
            ProbeResult::Timeout => hop.stats.record_timeout(),
            ProbeResult::Error(message) => return Err(SessionError::Probe(message)),
        }
        if reached {
            state.reached_at = Some(state.reached_at.map_or(ttl, |t| t.min(ttl)));
        }
        Ok(())
    }

    fn lock(&self) -> MutexGuard<'_, Snapshot> {
        // A poisoned lock only means another thread panicked; the data is still consistent.
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::MockProber;
    use crate::prober::UnreachableCode;
    use std::net::Ipv4Addr;

    const TARGET: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1));
    const R1: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1));
    const R1_ALT: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 2));
    const R2: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 1, 1));

    fn cfg(cycles: u32, max_hops: u8) -> SessionConfig {
        SessionConfig {
            target: TARGET,
            max_hops,
            payload_len: 32,
            interval: Duration::from_millis(1),
            timeout: Duration::from_millis(50),
            cycles: Some(cycles),
        }
    }

    fn hop_reply(from: IpAddr, ms: u64) -> ProbeResult {
        ProbeResult::Reply {
            from,
            rtt: Duration::from_millis(ms),
            kind: ReplyKind::TtlExpired,
        }
    }

    fn echo(ms: u64) -> ProbeResult {
        ProbeResult::Reply {
            from: TARGET,
            rtt: Duration::from_millis(ms),
            kind: ReplyKind::EchoReply,
        }
    }

    #[tokio::test]
    async fn reaches_destination_and_stops_probing_beyond_it() {
        let mock = MockProber::new()
            .with(1, [hop_reply(R1, 1), hop_reply(R1, 2), hop_reply(R1, 3)])
            .with(2, [hop_reply(R2, 4), hop_reply(R2, 5), hop_reply(R2, 6)])
            .with(3, [echo(7), echo(8), echo(9)]);
        let session = Session::new(cfg(3, 10), mock);
        session.run(std::future::pending()).await.unwrap();

        let snap = session.snapshot();
        assert_eq!(snap.reached_at, Some(3));
        assert_eq!(snap.cycles_done, 3);
        assert_eq!(snap.visible_len(), 3);
        assert_eq!(snap.hops[2].stats.received(), 3);
        assert_eq!(snap.hops[2].addrs, vec![TARGET]);
        // Hop 4 was probed only in the first cycle, before the destination was known.
        assert_eq!(snap.hops[3].stats.sent(), 1);
    }

    #[tokio::test]
    async fn all_timeouts_never_reach_destination() {
        let session = Session::new(cfg(2, 5), MockProber::new());
        session.run(std::future::pending()).await.unwrap();

        let snap = session.snapshot();
        assert_eq!(snap.reached_at, None);
        assert_eq!(snap.hops[0].stats.sent(), 2);
        assert_eq!(snap.hops[0].stats.loss_percent(), 100.0);
        assert_eq!(
            snap.visible_len(),
            1,
            "show hop 1 so the user sees the loss"
        );
    }

    #[tokio::test]
    async fn visible_len_stops_at_last_responding_hop() {
        let mock = MockProber::new()
            .with(1, [hop_reply(R1, 1)])
            .with(2, [hop_reply(R2, 2)]);
        let session = Session::new(cfg(1, 8), mock);
        session.run(std::future::pending()).await.unwrap();
        assert_eq!(session.snapshot().visible_len(), 2);
    }

    #[tokio::test]
    async fn records_every_address_seen_at_a_hop() {
        let mock = MockProber::new().with(
            1,
            [hop_reply(R1, 1), hop_reply(R1_ALT, 2), hop_reply(R1, 3)],
        );
        let session = Session::new(cfg(3, 3), mock);
        session.run(std::future::pending()).await.unwrap();
        assert_eq!(session.snapshot().hops[0].addrs, vec![R1, R1_ALT]);
    }

    #[tokio::test]
    async fn unreachable_from_target_counts_as_reached() {
        let mock = MockProber::new().with(
            2,
            [ProbeResult::Unreachable {
                from: TARGET,
                code: UnreachableCode::Host,
            }],
        );
        let session = Session::new(cfg(1, 5), mock);
        session.run(std::future::pending()).await.unwrap();
        let snap = session.snapshot();
        assert_eq!(snap.reached_at, Some(2));
        assert_eq!(snap.hops[1].stats.loss_percent(), 100.0);
    }

    #[tokio::test]
    async fn prober_error_aborts_the_session() {
        let mock = MockProber::new().with(1, [ProbeResult::Error("no permission".into())]);
        let session = Session::new(cfg(3, 3), mock);
        let err = session.run(std::future::pending()).await.unwrap_err();
        assert_eq!(err, SessionError::Probe("no permission".into()));
    }

    #[tokio::test]
    async fn stop_signal_ends_the_run_before_any_cycle() {
        let session = Session::new(cfg(5, 3), MockProber::new());
        session.run(std::future::ready(())).await.unwrap();
        assert_eq!(session.snapshot().cycles_done, 0);
    }
}
