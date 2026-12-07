//! Look for a newer release on GitHub. Nothing is downloaded or installed: the window only
//! shows the result and a link to the release page.
//!
//! The request sends the user's IP address and the `User-Agent` `ttlens/<version>` to
//! `github.com`, nothing else, so the check is off unless the user asks for it.
//!
//! It reads the redirect of `https://github.com/ttlens/ttlens/releases/latest` instead of calling
//! the REST API: the API allows only 60 anonymous requests an hour per address, a limit that
//! users behind one office address share and can exhaust.

use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use tokio::runtime::Handle;

const LATEST_URL: &str = "https://github.com/ttlens/ttlens/releases/latest";
/// Where `LATEST_URL` redirects to: this prefix followed by the tag of the newest release.
const TAG_PAGE_PREFIX: &str = "https://github.com/ttlens/ttlens/releases/tag/";
const TIMEOUT: Duration = Duration::from_secs(5);

/// A `major.minor.patch` version. Tags with a pre-release or build suffix are not compared.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(u64, u64, u64);

impl Version {
    /// Parse `1.2.3` or `v1.2.3`.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim().trim_start_matches('v');
        let mut parts = text.split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next()?.parse().ok()?;
        let patch = parts.next()?.parse().ok()?;
        parts.next().is_none().then_some(Self(major, minor, patch))
    }

    /// The version this program was built as.
    pub fn current() -> Option<Self> {
        Self::parse(env!("CARGO_PKG_VERSION"))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

/// The newest published release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    /// Page to open in the browser.
    pub url: String,
}

/// Read the `Location` that `releases/latest` redirects to.
///
/// GitHub sends the browser to the newest stable release's page; when there is none it sends it
/// to the list of releases. Drafts and prereleases are skipped by GitHub itself.
pub fn parse_location(location: &str) -> Result<Release, String> {
    let Some(tag) = location.strip_prefix(TAG_PAGE_PREFIX) else {
        // The release list (or anything else): there is no stable release to compare with.
        return Err("No release has been published yet.".into());
    };
    let tag = tag.trim_end_matches('/');
    let version = Version::parse(tag)
        .ok_or_else(|| format!("The latest tag, {tag}, is not a version number."))?;
    // The tag becomes part of a link opened in the browser, so it must not carry anything but
    // the characters of a version.
    Ok(Release {
        version,
        url: format!("{TAG_PAGE_PREFIX}{tag}"),
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    UpToDate(Version),
    Available(Release),
}

pub fn compare(current: &Version, latest: Release) -> Outcome {
    if latest.version > *current {
        Outcome::Available(latest)
    } else {
        Outcome::UpToDate(current.clone())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Status {
    #[default]
    Idle,
    Checking,
    Done(Outcome),
    Failed(String),
}

fn fetch() -> Result<Release, String> {
    // ureq is built without a TLS crypto provider (the default one, aws-lc, does not build for
    // 32-bit Windows), so install `ring` as the process-wide default. An error only means a
    // provider is already installed. rustls marks this constructor deprecated because it has no
    // post-quantum key exchange; that does not matter for reading a public release page.
    #[allow(deprecated)]
    let provider = rustls::crypto::ring::default_provider();
    let _ = provider.install_default();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .user_agent(format!("ttlens/{}", env!("CARGO_PKG_VERSION")))
        // The redirect is the answer, so do not follow it.
        .max_redirects(0)
        .http_status_as_error(false)
        .build()
        .into();
    let response = agent
        .get(LATEST_URL)
        .call()
        .map_err(|error| format!("Could not reach GitHub: {error}"))?;
    match response.status().as_u16() {
        301 | 302 | 303 | 307 | 308 => {
            let location = response
                .headers()
                .get("location")
                .and_then(|value| value.to_str().ok())
                .ok_or("GitHub sent an unexpected response.")?;
            parse_location(location)
        }
        429 => Err("GitHub is limiting requests from this address. Try again later.".into()),
        status => Err(format!("GitHub answered with status {status}.")),
    }
}

/// Runs the check in the background and keeps the latest result for the window to read.
#[derive(Clone, Default)]
pub struct Checker {
    status: Arc<Mutex<Status>>,
}

impl Checker {
    pub fn status(&self) -> Status {
        lock(&self.status).clone()
    }

    /// Start a check unless one is already running.
    pub fn start(&self, runtime: &Handle) {
        {
            let mut status = lock(&self.status);
            if *status == Status::Checking {
                return;
            }
            *status = Status::Checking;
        }
        let shared = Arc::clone(&self.status);
        runtime.spawn_blocking(move || {
            let result = match (fetch(), Version::current()) {
                (Ok(latest), Some(current)) => Status::Done(compare(&current, latest)),
                (Ok(_), None) => Status::Failed("This build has no version number.".into()),
                (Err(message), _) => Status::Failed(message),
            };
            *lock(&shared) = result;
        });
    }
}

fn lock(status: &Mutex<Status>) -> MutexGuard<'_, Status> {
    // A poisoned lock only means a task panicked; the status is still usable.
    status.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    const PAGE: &str = "https://github.com/ttlens/ttlens/releases/tag/v1.2.3";

    #[test]
    fn versions_parse_with_or_without_v() {
        assert_eq!(v("1.2.3"), Version(1, 2, 3));
        assert_eq!(v("v10.0.1"), Version(10, 0, 1));
        assert_eq!(v(" v0.1.0 "), Version(0, 1, 0));
        assert_eq!(v("1.2.3").to_string(), "1.2.3");
    }

    #[test]
    fn malformed_versions_are_rejected() {
        for text in [
            "",
            "1",
            "1.2",
            "1.2.3.4",
            "1.2.x",
            "v",
            "1.2.3-rc.1",
            "1.2.3+build",
        ] {
            assert_eq!(Version::parse(text), None, "{text:?}");
        }
    }

    #[test]
    fn versions_compare_numerically() {
        assert!(v("0.10.0") > v("0.9.0"));
        assert!(v("1.0.0") > v("0.99.99"));
        assert!(v("0.1.1") > v("0.1.0"));
    }

    #[test]
    fn the_build_has_a_version() {
        assert!(Version::current().is_some());
    }

    #[test]
    fn a_tag_page_gives_the_release() {
        let release = parse_location(PAGE).unwrap();
        assert_eq!(release.version, v("1.2.3"));
        assert_eq!(release.url, PAGE);
        assert_eq!(parse_location(&format!("{PAGE}/")).unwrap().url, PAGE);
    }

    #[test]
    fn the_release_list_means_no_release_yet() {
        let error = parse_location("https://github.com/ttlens/ttlens/releases").unwrap_err();
        assert_eq!(error, "No release has been published yet.");
    }

    #[test]
    fn odd_locations_are_errors_not_panics() {
        for location in [
            "",
            "https://example.com/ttlens/ttlens/releases/tag/v1.2.3",
            "https://github.com/someone/else/releases/tag/v1.2.3",
            "https://github.com/ttlens/ttlens/releases/tag/nightly",
            "https://github.com/ttlens/ttlens/releases/tag/",
        ] {
            assert!(parse_location(location).is_err(), "{location:?}");
        }
    }

    #[test]
    fn the_tag_cannot_smuggle_extra_path_or_query() {
        for tag in ["v1.2.3?x=1", "v1.2.3/../x", "v1.2.3#frag", "v1.2.3 extra"] {
            let location = format!("{TAG_PAGE_PREFIX}{tag}");
            assert!(parse_location(&location).is_err(), "{tag:?}");
        }
    }

    #[test]
    fn newer_equal_and_older_releases() {
        let release = |tag| Release {
            version: v(tag),
            url: PAGE.into(),
        };
        assert_eq!(
            compare(&v("0.1.0"), release("0.2.0")),
            Outcome::Available(release("0.2.0"))
        );
        assert_eq!(
            compare(&v("0.2.0"), release("0.2.0")),
            Outcome::UpToDate(v("0.2.0"))
        );
        assert_eq!(
            compare(&v("0.3.0"), release("0.2.0")),
            Outcome::UpToDate(v("0.3.0"))
        );
    }

    /// Real network: run with `cargo test -p ttlens-gui -- --ignored`. Until a release is
    /// published GitHub redirects to the release list, which proves the TLS handshake and the
    /// request worked.
    #[test]
    #[ignore = "needs internet access"]
    fn live_request_reaches_github() {
        match fetch() {
            Ok(release) => assert!(release.url.starts_with(TAG_PAGE_PREFIX)),
            Err(message) => assert_eq!(message, "No release has been published yet."),
        }
    }

    #[test]
    fn a_new_checker_is_idle() {
        assert_eq!(Checker::default().status(), Status::Idle);
    }
}
