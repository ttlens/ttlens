//! A trace running in the background, and the options that configure it.
//!
//! Nothing here touches the UI toolkit, so the logic is testable on its own.

use std::net::IpAddr;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use tokio::runtime::Handle;
use tokio::sync::Notify;
use ttlens_core::{resolve_host, AnyProber, Backend, IpFamily, Session, SessionConfig, Snapshot};

/// The options as edited in the window.
#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    pub host: String,
    pub max_hops: u8,
    pub interval_secs: f64,
    pub packet_size: u16,
    pub resolve_dns: bool,
    pub ipv6_only: bool,
    pub backend: Backend,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            host: String::new(),
            max_hops: 30,
            interval_secs: 1.0,
            packet_size: 64,
            resolve_dns: true,
            ipv6_only: false,
            backend: Backend::Auto,
        }
    }
}

impl Options {
    /// The host with surrounding whitespace removed.
    pub fn target_host(&self) -> &str {
        self.host.trim()
    }

    /// Check the options before starting a trace.
    pub fn validate(&self) -> Result<(), String> {
        if self.target_host().is_empty() {
            return Err("Enter a host name or IP address.".into());
        }
        if !(self.interval_secs.is_finite() && self.interval_secs > 0.0) {
            return Err("The interval must be greater than zero.".into());
        }
        if self.max_hops == 0 {
            return Err("Max hops must be at least 1.".into());
        }
        Ok(())
    }

    pub fn family(&self) -> IpFamily {
        if self.ipv6_only {
            IpFamily::V6
        } else {
            IpFamily::Any
        }
    }

    /// Session settings for `target`. The GUI traces until stopped, so there is no cycle limit.
    pub fn session_config(&self, target: IpAddr) -> SessionConfig {
        SessionConfig {
            target,
            max_hops: self.max_hops,
            payload_len: usize::from(self.packet_size),
            interval: Duration::from_secs_f64(self.interval_secs),
            timeout: Duration::from_secs(2),
            cycles: None,
        }
    }
}

/// Where a trace is in its life.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Phase {
    Resolving,
    Running,
    Stopped,
    Failed(String),
}

struct Shared {
    phase: Phase,
    target: Option<IpAddr>,
    session: Option<Arc<Session<AnyProber>>>,
}

/// A trace started from the window. Dropping it does not stop the background task; call
/// [`Trace::stop`].
pub struct Trace {
    host: String,
    started: Instant,
    shared: Arc<Mutex<Shared>>,
    stop: Arc<Notify>,
}

impl Trace {
    /// Resolve the host and run a session on `runtime` until [`stop`](Self::stop) is called.
    pub fn start(runtime: &Handle, options: &Options) -> Self {
        let shared = Arc::new(Mutex::new(Shared {
            phase: Phase::Resolving,
            target: None,
            session: None,
        }));
        let stop = Arc::new(Notify::new());
        let trace = Self {
            host: options.target_host().to_owned(),
            started: Instant::now(),
            shared: Arc::clone(&shared),
            stop: Arc::clone(&stop),
        };

        let options = options.clone();
        runtime.spawn(async move {
            let finish = |phase: Phase| lock(&shared).phase = phase;
            let target = match resolve_host(options.target_host(), options.family()).await {
                Ok(address) => address,
                Err(message) => return finish(Phase::Failed(message)),
            };
            let prober = match AnyProber::new(options.backend) {
                Ok(prober) => prober,
                Err(message) => return finish(Phase::Failed(message)),
            };
            let session = Arc::new(Session::new(options.session_config(target), prober));
            {
                let mut state = lock(&shared);
                state.target = Some(target);
                state.session = Some(Arc::clone(&session));
                state.phase = Phase::Running;
            }
            // A stop requested while resolving is remembered by `Notify` and ends the run at once.
            match session.run(stop.notified()).await {
                Ok(()) => finish(Phase::Stopped),
                Err(error) => finish(Phase::Failed(error.to_string())),
            }
        });
        trace
    }

    /// Ask the background task to finish; the results stay available.
    pub fn stop(&self) {
        self.stop.notify_one();
    }

    pub fn host(&self) -> &str {
        &self.host
    }

    pub fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    pub fn phase(&self) -> Phase {
        lock(&self.shared).phase.clone()
    }

    /// True while resolving or probing.
    pub fn is_active(&self) -> bool {
        matches!(self.phase(), Phase::Resolving | Phase::Running)
    }

    pub fn target(&self) -> Option<IpAddr> {
        lock(&self.shared).target
    }

    /// The current results, once probing has started.
    pub fn snapshot(&self) -> Option<Snapshot> {
        let session = lock(&self.shared).session.clone();
        session.map(|s| s.snapshot())
    }
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    // A poisoned lock only means a task panicked; the data is still usable.
    shared.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    fn options(host: &str) -> Options {
        Options {
            host: host.into(),
            ..Options::default()
        }
    }

    #[test]
    fn empty_host_is_rejected() {
        assert!(options("").validate().is_err());
        assert!(options("   ").validate().is_err());
        assert!(options(" example.com ").validate().is_ok());
        assert_eq!(options(" example.com ").target_host(), "example.com");
    }

    #[test]
    fn bad_numbers_are_rejected() {
        let mut o = options("example.com");
        o.interval_secs = 0.0;
        assert!(o.validate().is_err());
        o.interval_secs = f64::NAN;
        assert!(o.validate().is_err());
        o.interval_secs = 1.0;
        o.max_hops = 0;
        assert!(o.validate().is_err());
    }

    #[test]
    fn options_map_to_a_session_config() {
        let o = Options {
            host: "example.com".into(),
            max_hops: 12,
            interval_secs: 0.5,
            packet_size: 128,
            resolve_dns: false,
            ipv6_only: true,
            backend: Backend::Auto,
        };
        let target = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1));
        let cfg = o.session_config(target);
        assert_eq!(cfg.target, target);
        assert_eq!(cfg.max_hops, 12);
        assert_eq!(cfg.payload_len, 128);
        assert_eq!(cfg.interval, Duration::from_millis(500));
        assert_eq!(cfg.cycles, None, "the GUI runs until stopped");
        assert_eq!(o.family(), IpFamily::V6);
        assert_eq!(Options::default().family(), IpFamily::Any);
    }

    #[tokio::test]
    async fn unresolvable_host_fails_cleanly() {
        let trace = Trace::start(&Handle::current(), &options("192.0.2.1 not a host"));
        for _ in 0..100 {
            if !trace.is_active() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(
            matches!(trace.phase(), Phase::Failed(_)),
            "{:?}",
            trace.phase()
        );
        assert!(trace.snapshot().is_none());
    }

    #[tokio::test]
    async fn stop_before_probing_ends_the_trace() {
        let trace = Trace::start(&Handle::current(), &options("127.0.0.1"));
        trace.stop();
        for _ in 0..100 {
            if !trace.is_active() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(trace.phase(), Phase::Stopped);
        assert_eq!(trace.target(), Some(IpAddr::V4(Ipv4Addr::LOCALHOST)));
    }
}
