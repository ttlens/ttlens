//! hoptrace-core: probing abstraction, per-hop statistics and the session engine.

pub mod backend;
#[cfg(windows)]
pub mod icmp_api;
pub mod mock;
pub mod prober;
pub mod resolver;
pub mod session;
pub mod stats;

pub use backend::AnyProber;
#[cfg(windows)]
pub use icmp_api::IcmpApiProber;
pub use mock::MockProber;
pub use prober::{ProbeResult, Prober, ReplyKind, UnreachableCode};
pub use resolver::Resolver;
pub use session::{Hop, Session, SessionConfig, SessionError, Snapshot};
pub use stats::HopStats;
