//! Look for a newer release on GitHub. Nothing is downloaded or installed: the window only
//! shows the result and a link to the release page.
//!
//! The request sends the user's IP address and the `User-Agent` `ttlens/<version>` to
//! `api.github.com`, nothing else, so the check is off unless the user asks for it.

use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use serde::Deserialize;
use tokio::runtime::Handle;

const LATEST_URL: &str = "https://api.github.com/repos/ttlens/ttlens/releases/latest";
/// Release pages we are willing to open from a response.
const RELEASE_PAGE_PREFIX: &str = "https://github.com/ttlens/ttlens/";
const TIMEOUT: Duration = Duration::from_secs(5);
/// A release description is a few kilobytes; refuse anything much larger.
const MAX_BODY: u64 = 512 * 1024;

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

#[derive(Deserialize)]
struct RawRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
}

/// Read the `releases/latest` response.
pub fn parse_release(json: &str) -> Result<Release, String> {
    let raw: RawRelease = serde_json::from_str(json)
        .map_err(|_| "GitHub sent an unexpected response.".to_string())?;
    if raw.draft || raw.prerelease {
        return Err("No stable release has been published yet.".into());
    }
    let version = Version::parse(&raw.tag_name)
        .ok_or_else(|| format!("The latest tag, {}, is not a version number.", raw.tag_name))?;
    // The link is opened in the browser, so only accept a page of this project.
    if !raw.html_url.starts_with(RELEASE_PAGE_PREFIX) {
        return Err("GitHub sent an unexpected release link.".into());
    }
    Ok(Release {
        version,
        url: raw.html_url,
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
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .user_agent(format!("ttlens/{}", env!("CARGO_PKG_VERSION")))
        .build()
        .into();
    let response = agent
        .get(LATEST_URL)
        .header("Accept", "application/vnd.github+json")
        .call();
    match response {
        Ok(mut response) => {
            let body = response
                .body_mut()
                .with_config()
                .limit(MAX_BODY)
                .read_to_string()
                .map_err(|e| format!("Could not read the answer from GitHub: {e}"))?;
            parse_release(&body)
        }
        Err(ureq::Error::StatusCode(404)) => Err("No release has been published yet.".into()),
        Err(ureq::Error::StatusCode(403 | 429)) => {
            Err("GitHub is limiting requests from this address. Try again later.".into())
        }
        Err(error) => Err(format!("Could not reach GitHub: {error}")),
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

    fn release_json(tag: &str, url: &str, draft: bool, prerelease: bool) -> String {
        format!(
            r#"{{"tag_name":"{tag}","html_url":"{url}","draft":{draft},"prerelease":{prerelease},"name":"x"}}"#
        )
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
    fn a_stable_release_is_read() {
        let release = parse_release(&release_json("v1.2.3", PAGE, false, false)).unwrap();
        assert_eq!(release.version, v("1.2.3"));
        assert_eq!(release.url, PAGE);
    }

    #[test]
    fn drafts_and_prereleases_are_not_offered() {
        assert!(parse_release(&release_json("v1.2.3", PAGE, true, false)).is_err());
        assert!(parse_release(&release_json("v1.2.3", PAGE, false, true)).is_err());
    }

    #[test]
    fn odd_responses_are_errors_not_panics() {
        assert!(parse_release("").is_err());
        assert!(parse_release("{}").is_err());
        assert!(parse_release(r#"{"message":"Not Found"}"#).is_err());
        assert!(parse_release(&release_json("nightly", PAGE, false, false)).is_err());
    }

    #[test]
    fn only_links_to_this_project_are_accepted() {
        let elsewhere = release_json("v1.2.3", "https://example.com/download", false, false);
        assert!(parse_release(&elsewhere).is_err());
        let other_repo = release_json("v1.2.3", "https://github.com/someone/else", false, false);
        assert!(parse_release(&other_repo).is_err());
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

    #[test]
    fn a_new_checker_is_idle() {
        assert_eq!(Checker::default().status(), Status::Idle);
    }
}
