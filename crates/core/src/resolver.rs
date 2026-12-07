//! Cached, non-blocking reverse DNS.
//!
//! Lookups run on the blocking thread pool and never delay probing: callers ask for a name with
//! [`Resolver::name`] and get `None` until the lookup has finished.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use tokio::task::JoinHandle;

/// How long one reverse lookup may take before the address is shown without a name.
const DEFAULT_LOOKUP_TIMEOUT: Duration = Duration::from_secs(3);

/// Which IP versions a target may resolve to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IpFamily {
    #[default]
    Any,
    V4,
    V6,
}

impl IpFamily {
    pub fn allows(self, ip: &IpAddr) -> bool {
        match self {
            Self::Any => true,
            Self::V4 => ip.is_ipv4(),
            Self::V6 => ip.is_ipv6(),
        }
    }
}

/// Resolve `host` (a name or an address literal) to one address of the wanted family.
pub async fn resolve_host(host: &str, family: IpFamily) -> Result<IpAddr, String> {
    if let Ok(ip) = host.parse::<IpAddr>() {
        return if family.allows(&ip) {
            Ok(ip)
        } else {
            Err(format!("{ip} is not of the requested IP version"))
        };
    }
    let name = host.to_owned();
    let addrs = tokio::task::spawn_blocking(move || {
        std::net::ToSocketAddrs::to_socket_addrs(&(name.as_str(), 0))
            .map(|it| it.map(|sa| sa.ip()).collect::<Vec<_>>())
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| format!("cannot resolve {host}: {e}"))?;
    addrs
        .into_iter()
        .find(|ip| family.allows(ip))
        .ok_or_else(|| format!("{host} has no address of the requested IP version"))
}

type LookupFn = dyn Fn(IpAddr) -> Option<String> + Send + Sync;

#[derive(Debug, Clone)]
enum Entry {
    Pending,
    Done(Option<String>),
}

/// Reverse DNS with a per-address cache. Cloning shares the cache.
#[derive(Clone)]
pub struct Resolver {
    enabled: bool,
    lookup: Arc<LookupFn>,
    timeout: Duration,
    cache: Arc<Mutex<HashMap<IpAddr, Entry>>>,
}

impl Resolver {
    /// Resolves with the operating system resolver.
    pub fn system() -> Self {
        Self::with_lookup(|ip| {
            dns_lookup::lookup_addr(&ip)
                .ok()
                .filter(|name| *name != ip.to_string())
        })
    }

    /// Never resolves anything (for `--no-dns`).
    pub fn disabled() -> Self {
        Self {
            enabled: false,
            ..Self::with_lookup(|_| None)
        }
    }

    /// Resolves with a custom function; used by tests.
    pub fn with_lookup(f: impl Fn(IpAddr) -> Option<String> + Send + Sync + 'static) -> Self {
        Self {
            enabled: true,
            lookup: Arc::new(f),
            timeout: DEFAULT_LOOKUP_TIMEOUT,
            cache: Arc::default(),
        }
    }

    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// The cached name, if the lookup finished and found one.
    pub fn name(&self, ip: IpAddr) -> Option<String> {
        match self.lock().get(&ip) {
            Some(Entry::Done(name)) => name.clone(),
            _ => None,
        }
    }

    /// Start a lookup unless one was already started. Returns a handle that completes when the
    /// lookup has finished, or `None` if nothing was started.
    pub fn request(&self, ip: IpAddr) -> Option<JoinHandle<()>> {
        if !self.enabled {
            return None;
        }
        {
            let mut cache = self.lock();
            if cache.contains_key(&ip) {
                return None;
            }
            cache.insert(ip, Entry::Pending);
        }
        let (lookup, timeout, cache) = (
            Arc::clone(&self.lookup),
            self.timeout,
            Arc::clone(&self.cache),
        );
        Some(tokio::spawn(async move {
            let blocking = tokio::task::spawn_blocking(move || lookup(ip));
            let name = match tokio::time::timeout(timeout, blocking).await {
                Ok(Ok(name)) => name,
                _ => None,
            };
            cache
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(ip, Entry::Done(name));
        }))
    }

    /// Look up every address and wait until all lookups finish or `budget` runs out.
    pub async fn resolve_all(&self, ips: impl IntoIterator<Item = IpAddr>, budget: Duration) {
        let handles: Vec<_> = ips.into_iter().filter_map(|ip| self.request(ip)).collect();
        let _ = tokio::time::timeout(budget, async {
            for handle in handles {
                let _ = handle.await;
            }
        })
        .await;
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<IpAddr, Entry>> {
        self.cache.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const A: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1));
    const B: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 2));

    #[tokio::test]
    async fn resolves_and_caches_without_repeating_the_lookup() {
        let calls = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&calls);
        let r = Resolver::with_lookup(move |ip| {
            seen.fetch_add(1, Ordering::SeqCst);
            Some(format!("host-{ip}"))
        });

        assert_eq!(r.name(A), None, "nothing known before the lookup");
        r.request(A).unwrap().await.unwrap();
        assert_eq!(r.name(A).as_deref(), Some("host-192.0.2.1"));
        assert!(r.request(A).is_none(), "already cached");
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn failed_lookup_is_cached_as_no_name() {
        let calls = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&calls);
        let r = Resolver::with_lookup(move |_| {
            seen.fetch_add(1, Ordering::SeqCst);
            None
        });
        r.request(A).unwrap().await.unwrap();
        assert_eq!(r.name(A), None);
        assert!(r.request(A).is_none(), "failures are not retried");
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn disabled_resolver_does_nothing() {
        let r = Resolver::disabled();
        assert!(r.request(A).is_none());
        assert_eq!(r.name(A), None);
    }

    #[tokio::test]
    async fn slow_lookup_times_out_to_no_name() {
        let r = Resolver::with_lookup(|_| {
            std::thread::sleep(Duration::from_millis(300));
            Some("late".into())
        })
        .with_timeout(Duration::from_millis(30));
        r.request(A).unwrap().await.unwrap();
        assert_eq!(r.name(A), None);
    }

    #[tokio::test]
    async fn resolve_all_waits_for_every_address() {
        let r = Resolver::with_lookup(|ip| Some(format!("n-{ip}")));
        r.resolve_all([A, B, A], Duration::from_secs(2)).await;
        assert_eq!(r.name(A).as_deref(), Some("n-192.0.2.1"));
        assert_eq!(r.name(B).as_deref(), Some("n-192.0.2.2"));
    }

    #[tokio::test]
    async fn address_literals_resolve_without_dns() {
        let v4 = resolve_host("192.0.2.7", IpFamily::Any).await.unwrap();
        assert_eq!(v4, "192.0.2.7".parse::<IpAddr>().unwrap());
        let v6 = resolve_host("2001:db8::1", IpFamily::V6).await.unwrap();
        assert!(v6.is_ipv6());
    }

    #[tokio::test]
    async fn literal_of_the_wrong_family_is_rejected() {
        assert!(resolve_host("192.0.2.7", IpFamily::V6).await.is_err());
        assert!(resolve_host("2001:db8::1", IpFamily::V4).await.is_err());
    }
}
