//! Runtime selection between probe backends.

use std::net::IpAddr;
use std::time::Duration;

use crate::prober::{ProbeResult, Prober};
use crate::raw_socket::RawSocketProber;

/// Which backend the user asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Backend {
    /// The best backend for this platform: the Win32 ICMP API on Windows, raw sockets elsewhere.
    #[default]
    Auto,
    /// The Win32 ICMP API (Windows only; needs no administrator rights).
    Icmp,
    /// Raw sockets (needs Administrator / `CAP_NET_RAW`).
    Raw,
}

/// A concrete backend chosen at run time. An enum (not a trait object) because the
/// [`Prober`] trait uses `async fn` and is not object safe.
pub enum AnyProber {
    #[cfg(windows)]
    IcmpApi(crate::icmp_api::IcmpApiProber),
    Raw(RawSocketProber),
}

impl AnyProber {
    /// Build the requested backend, or explain why it is unavailable here.
    pub fn new(backend: Backend) -> Result<Self, String> {
        match backend {
            Backend::Raw => Ok(Self::Raw(RawSocketProber::new())),
            Backend::Icmp => Self::icmp(),
            Backend::Auto => Self::icmp().or_else(|_| Ok(Self::Raw(RawSocketProber::new()))),
        }
    }

    #[cfg(windows)]
    fn icmp() -> Result<Self, String> {
        Ok(Self::IcmpApi(crate::icmp_api::IcmpApiProber::new()))
    }

    #[cfg(not(windows))]
    fn icmp() -> Result<Self, String> {
        Err("the icmp backend (Win32 ICMP API) is only available on Windows".into())
    }
}

impl Prober for AnyProber {
    async fn probe(
        &self,
        target: IpAddr,
        ttl: u8,
        payload_len: usize,
        timeout: Duration,
    ) -> ProbeResult {
        match self {
            #[cfg(windows)]
            Self::IcmpApi(p) => p.probe(target, ttl, payload_len, timeout).await,
            Self::Raw(p) => p.probe(target, ttl, payload_len, timeout).await,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_picks_a_backend_on_every_platform() {
        assert!(AnyProber::new(Backend::Auto).is_ok());
    }

    #[test]
    fn raw_is_always_constructible() {
        assert!(matches!(
            AnyProber::new(Backend::Raw),
            Ok(AnyProber::Raw(_))
        ));
    }

    #[cfg(not(windows))]
    #[test]
    fn icmp_backend_is_rejected_off_windows() {
        assert!(AnyProber::new(Backend::Icmp).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn auto_prefers_the_icmp_api_on_windows() {
        assert!(matches!(
            AnyProber::new(Backend::Auto),
            Ok(AnyProber::IcmpApi(_))
        ));
    }
}
