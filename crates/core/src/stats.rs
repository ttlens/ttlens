use std::time::Duration;

/// Running statistics for one hop. Jitter uses Welford's online algorithm.
#[derive(Debug, Clone, Default)]
pub struct HopStats {
    sent: u64,
    received: u64,
    last: Option<Duration>,
    best: Option<Duration>,
    worst: Option<Duration>,
    mean_ns: f64,
    m2_ns: f64,
}

impl HopStats {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record_reply(&mut self, rtt: Duration) {
        self.sent += 1;
        self.received += 1;
        self.last = Some(rtt);
        self.best = Some(self.best.map_or(rtt, |b| b.min(rtt)));
        self.worst = Some(self.worst.map_or(rtt, |w| w.max(rtt)));

        let x = rtt.as_nanos() as f64;
        let delta = x - self.mean_ns;
        self.mean_ns += delta / self.received as f64;
        self.m2_ns += delta * (x - self.mean_ns);
    }

    pub fn record_timeout(&mut self) {
        self.sent += 1;
    }

    pub fn sent(&self) -> u64 {
        self.sent
    }

    pub fn received(&self) -> u64 {
        self.received
    }

    pub fn last(&self) -> Option<Duration> {
        self.last
    }

    pub fn best(&self) -> Option<Duration> {
        self.best
    }

    pub fn worst(&self) -> Option<Duration> {
        self.worst
    }

    pub fn loss_percent(&self) -> f64 {
        if self.sent == 0 {
            0.0
        } else {
            100.0 * (self.sent - self.received) as f64 / self.sent as f64
        }
    }

    pub fn avg(&self) -> Option<Duration> {
        (self.received > 0).then(|| Duration::from_nanos(self.mean_ns.round() as u64))
    }

    /// Sample standard deviation of RTT; needs at least two replies.
    pub fn stddev(&self) -> Option<Duration> {
        (self.received > 1).then(|| {
            let var = self.m2_ns / (self.received - 1) as f64;
            Duration::from_nanos(var.sqrt().round() as u64)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn empty_stats() {
        let s = HopStats::new();
        assert_eq!(s.loss_percent(), 0.0);
        assert_eq!(s.avg(), None);
        assert_eq!(s.stddev(), None);
    }

    #[test]
    fn loss_and_extremes() {
        let mut s = HopStats::new();
        s.record_reply(ms(10));
        s.record_timeout();
        s.record_reply(ms(30));
        s.record_timeout();
        assert_eq!(s.sent(), 4);
        assert_eq!(s.received(), 2);
        assert_eq!(s.loss_percent(), 50.0);
        assert_eq!(s.best(), Some(ms(10)));
        assert_eq!(s.worst(), Some(ms(30)));
        assert_eq!(s.last(), Some(ms(30)));
        assert_eq!(s.avg(), Some(ms(20)));
    }

    #[test]
    fn stddev_matches_sample_formula() {
        let mut s = HopStats::new();
        for v in [10, 20, 30] {
            s.record_reply(ms(v));
        }
        // sample stddev of 10,20,30 ms = 10 ms
        assert_eq!(s.stddev(), Some(ms(10)));
    }
}
