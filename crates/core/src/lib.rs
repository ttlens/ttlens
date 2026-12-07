//! hoptrace-core: probing abstraction and per-hop statistics.

#[cfg(windows)]
pub mod icmp_api;
pub mod mock;
pub mod prober;
pub mod stats;

#[cfg(windows)]
pub use icmp_api::IcmpApiProber;
pub use mock::MockProber;
pub use prober::{ProbeResult, Prober, ReplyKind, UnreachableCode};
pub use stats::HopStats;
