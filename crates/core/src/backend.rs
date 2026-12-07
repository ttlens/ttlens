//! Runtime selection between probe backends.

use std::net::IpAddr;
use std::time::Duration;

use crate::prober::{ProbeResult, Prober};

/// A concrete backend chosen at run time. An enum (not a trait object) because the
/// [`Prober`] trait uses `async fn` and is not object safe.
pub enum AnyProber {
    #[cfg(windows)]
    IcmpApi(crate::icmp_api::IcmpApiProber),
}

impl AnyProber {
    /// The best backend available on this platform.
    pub fn auto() -> Result<Self, String> {
        #[cfg(windows)]
        {
            Ok(Self::IcmpApi(crate::icmp_api::IcmpApiProber::new()))
        }
        #[cfg(not(windows))]
        {
            Err("no probe backend is available on this platform yet".into())
        }
    }
}

impl Prober for AnyProber {
    #[cfg(windows)]
    async fn probe(
        &self,
        target: IpAddr,
        ttl: u8,
        payload_len: usize,
        timeout: Duration,
    ) -> ProbeResult {
        match self {
            Self::IcmpApi(p) => p.probe(target, ttl, payload_len, timeout).await,
        }
    }

    #[cfg(not(windows))]
    async fn probe(
        &self,
        _target: IpAddr,
        _ttl: u8,
        _payload_len: usize,
        _timeout: Duration,
    ) -> ProbeResult {
        match *self {}
    }
}
