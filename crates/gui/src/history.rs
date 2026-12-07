//! Round-trip times sampled once per probe cycle, for the latency chart.

use std::collections::VecDeque;

use ttlens_core::Snapshot;

/// Samples kept; at the default one-second interval this is five minutes.
const MAX_SAMPLES: usize = 300;

/// One cycle: when it was recorded and the last round-trip time of every visible hop, in ms.
#[derive(Debug, Clone, PartialEq)]
pub struct Sample {
    pub seconds: f64,
    pub rtt_ms: Vec<Option<f32>>,
}

#[derive(Debug, Default)]
pub struct History {
    samples: VecDeque<Sample>,
    last_cycle: u32,
}

impl History {
    /// Add a sample when a new cycle has finished since the last call.
    pub fn record(&mut self, snapshot: &Snapshot, seconds: f64) {
        if snapshot.cycles_done == self.last_cycle {
            return;
        }
        self.last_cycle = snapshot.cycles_done;
        let rtt_ms = snapshot
            .hops
            .iter()
            .take(snapshot.visible_len())
            .map(|hop| hop.stats.last().map(|d| d.as_secs_f32() * 1000.0))
            .collect();
        if self.samples.len() == MAX_SAMPLES {
            self.samples.pop_front();
        }
        self.samples.push_back(Sample { seconds, rtt_ms });
    }

    pub fn clear(&mut self) {
        self.samples.clear();
        self.last_cycle = 0;
    }

    pub fn samples(&self) -> &VecDeque<Sample> {
        &self.samples
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use ttlens_core::{Hop, HopStats};

    fn snapshot(cycles_done: u32, rtt_ms: u64) -> Snapshot {
        let mut stats = HopStats::new();
        stats.record_reply(Duration::from_millis(rtt_ms));
        Snapshot {
            hops: vec![Hop {
                stats,
                addrs: vec!["192.0.2.1".parse().unwrap()],
            }],
            reached_at: Some(1),
            cycles_done,
        }
    }

    #[test]
    fn one_sample_per_finished_cycle() {
        let mut history = History::default();
        history.record(&snapshot(1, 10), 1.0);
        history.record(&snapshot(1, 10), 1.5);
        history.record(&snapshot(2, 20), 2.0);
        assert_eq!(history.samples().len(), 2);
        assert_eq!(history.samples()[1].rtt_ms, vec![Some(20.0)]);
    }

    #[test]
    fn oldest_samples_are_dropped() {
        let mut history = History::default();
        for cycle in 1..=(MAX_SAMPLES as u32 + 5) {
            history.record(&snapshot(cycle, 1), f64::from(cycle));
        }
        assert_eq!(history.samples().len(), MAX_SAMPLES);
        assert_eq!(history.samples()[0].seconds, 6.0);
    }

    #[test]
    fn clear_starts_over() {
        let mut history = History::default();
        history.record(&snapshot(3, 5), 3.0);
        history.clear();
        assert!(history.samples().is_empty());
        history.record(&snapshot(1, 5), 1.0);
        assert_eq!(history.samples().len(), 1);
    }
}
