//! Past traces, shown on the History page and saved between runs.

use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use ttlens_core::Snapshot;

use crate::trace::Trace;

/// Storage key for the list of runs.
pub const KEY: &str = "runs";
/// Runs kept; older ones are dropped.
const MAX_RUNS: usize = 50;

/// One finished (or stopped) trace.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Run {
    pub host: String,
    pub address: String,
    /// Seconds since the Unix epoch when the trace started.
    pub started: u64,
    pub elapsed_secs: u64,
    pub cycles: u32,
    pub hops: usize,
    /// Loss and average round-trip time of the last hop shown.
    pub loss_percent: Option<f64>,
    pub avg_ms: Option<f64>,
}

impl Run {
    /// Summarise a trace, or `None` when it never got as far as probing.
    pub fn from_trace(trace: &Trace, snapshot: &Snapshot, now: u64) -> Option<Self> {
        let hops = snapshot.visible_len();
        let last = snapshot.hops.get(hops.checked_sub(1)?)?;
        let elapsed_secs = trace.elapsed().as_secs();
        Some(Self {
            host: trace.host().to_owned(),
            address: trace.target().map(|a| a.to_string()).unwrap_or_default(),
            started: now.saturating_sub(elapsed_secs),
            elapsed_secs,
            cycles: snapshot.cycles_done,
            hops,
            loss_percent: Some(last.stats.loss_percent()),
            avg_ms: last.stats.avg().map(|d| d.as_secs_f64() * 1000.0),
        })
    }
}

/// Seconds since the Unix epoch.
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The runs, newest first.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunLog {
    runs: Vec<Run>,
}

impl RunLog {
    pub fn push(&mut self, run: Run) {
        self.runs.insert(0, run);
        self.runs.truncate(MAX_RUNS);
    }

    /// Add a run if there is one; see [`push`](Self::push).
    pub fn push_some(&mut self, run: Option<Run>) {
        if let Some(run) = run {
            self.push(run);
        }
    }

    pub fn clear(&mut self) {
        self.runs.clear();
    }

    pub fn runs(&self) -> &[Run] {
        &self.runs
    }

    pub fn is_empty(&self) -> bool {
        self.runs.is_empty()
    }
}

/// `just now`, `5 min ago`, `3 h ago`, `2 days ago`.
pub fn ago(seconds: u64) -> String {
    match seconds {
        0..=59 => "just now".to_string(),
        60..=3599 => format!("{} min ago", seconds / 60),
        3600..=86_399 => format!("{} h ago", seconds / 3600),
        _ => {
            let days = seconds / 86_400;
            format!("{days} day{} ago", if days == 1 { "" } else { "s" })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(host: &str) -> Run {
        Run {
            host: host.into(),
            address: "192.0.2.1".into(),
            started: 1_000,
            elapsed_secs: 30,
            cycles: 30,
            hops: 5,
            loss_percent: Some(0.0),
            avg_ms: Some(12.5),
        }
    }

    #[test]
    fn newest_run_comes_first() {
        let mut log = RunLog::default();
        log.push(run("a.example"));
        log.push(run("b.example"));
        assert_eq!(log.runs()[0].host, "b.example");
        assert_eq!(log.runs()[1].host, "a.example");
    }

    #[test]
    fn log_keeps_only_the_latest_runs() {
        let mut log = RunLog::default();
        for i in 0..(MAX_RUNS + 10) {
            log.push(run(&format!("host{i}")));
        }
        assert_eq!(log.runs().len(), MAX_RUNS);
        assert_eq!(log.runs()[0].host, format!("host{}", MAX_RUNS + 9));
    }

    #[test]
    fn clear_empties_the_log() {
        let mut log = RunLog::default();
        log.push(run("a.example"));
        log.clear();
        assert!(log.is_empty());
    }

    #[test]
    fn relative_times_read_naturally() {
        assert_eq!(ago(5), "just now");
        assert_eq!(ago(60), "1 min ago");
        assert_eq!(ago(59 * 60), "59 min ago");
        assert_eq!(ago(2 * 3600 + 5), "2 h ago");
        assert_eq!(ago(86_400), "1 day ago");
        assert_eq!(ago(3 * 86_400), "3 days ago");
    }
}
