//! hoptrace-core: probing abstraction and per-hop statistics.

pub mod prober;
pub mod stats;

pub use prober::{ProbeResult, Prober, ReplyKind, UnreachableCode};
pub use stats::HopStats;
