//! ttlens-core: probing abstraction, per-hop statistics and the session engine.

pub mod backend;
#[cfg(windows)]
pub mod icmp_api;
pub mod mock;
pub mod prober;
pub mod raw_socket;
pub mod report;
pub mod resolver;
pub mod session;
pub mod stats;

pub use backend::{AnyProber, Backend};
#[cfg(windows)]
pub use icmp_api::IcmpApiProber;
pub use mock::MockProber;
pub use prober::{ProbeResult, Prober, ReplyKind, UnreachableCode};
pub use raw_socket::RawSocketProber;
pub use resolver::{resolve_host, IpFamily, Resolver};
pub use session::{Hop, Session, SessionConfig, SessionError, Snapshot};
pub use stats::HopStats;
