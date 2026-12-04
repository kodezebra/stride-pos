//! A quiet check for a newer Zedko POS release.
//!
//! The app only reads a small manifest published with the website. It never
//! downloads, installs, or restarts anything: the banner offers a button that
//! opens the release page in the browser, and the shop owner installs the file
//! for their computer as they do today. That keeps the till fully usable with
//! no internet; a failed check is logged and otherwise invisible.
//!
//! HTTP runs on a worker thread, like license activation: the frame loop must
//! never wait on a socket that may time out.

use std::io::Read;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;

use serde::Deserialize;

/// The manifest is published by the same Pages deployment as the website.
pub const MANIFEST_URL: &str = "https://kodezebra.github.io/zedko-pos/latest.json";
pub const PRODUCT: &str = "pos";

/// Once a day is enough for a till left open across a long shift. There is no
/// poll while a check is in flight, and the result is never persisted.
pub const CHECK_EVERY: Duration = Duration::from_secs(24 * 60 * 60);

const TIMEOUT: Duration = Duration::from_secs(4);
const MAX_BYTES: u64 = 16 * 1024;
const RELEASE_PREFIX: &str = "https://github.com/kodezebra/zedko-pos/releases/";

/// What the site publishes. `product` keeps one manifest shape for the other
/// Zedko apps without letting a School notice appear on a POS till.
#[derive(Clone, Debug, Deserialize)]
pub struct Manifest {
    pub product: String,
    pub version: String,
    pub url: String,
    #[serde(default)]
    pub notes: String,
}

/// A newer release the banner may offer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub version: String,
    pub url: String,
    pub notes: String,
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new().timeout(TIMEOUT).build()
}

/// Numeric release components. A suffix such as `-beta` is not a newer
/// release, and a malformed version never produces a notice.
fn components(version: &str) -> Option<Vec<u64>> {
    let core = version.split(['-', '+']).next().unwrap_or(version);
    let core = core.strip_prefix('v').unwrap_or(core);
    if core.is_empty() {
        return None;
    }
    core.split('.')
        .map(|part| part.parse::<u64>().ok())
        .collect()
}

/// Dot-separated comparison with zero padding: `1.2` and `1.2.0` are equal.
pub fn is_newer(current: &str, available: &str) -> bool {
    let (Some(current), Some(available)) = (components(current), components(available)) else {
        return false;
    };
    for index in 0..current.len().max(available.len()) {
        let left = current.get(index).copied().unwrap_or(0);
        let right = available.get(index).copied().unwrap_or(0);
        if left != right {
            return right > left;
        }
    }
    false
}

/// Only the project's own release page is safe to open from a remote manifest.
fn is_release_url(url: &str) -> bool {
    url.starts_with(RELEASE_PREFIX)
}

/// Read the manifest and decide whether it names a release worth mentioning.
pub fn check() -> Result<Option<Notice>, String> {
    let response = agent()
        .get(MANIFEST_URL)
        .call()
        .map_err(|error| match error {
            ureq::Error::Status(status, _) => format!("Update manifest answered {status}."),
            other => format!("Could not read the update manifest: {other}"),
        })?;
    let mut body = Vec::new();
    response
        .into_reader()
        .take(MAX_BYTES)
        .read_to_end(&mut body)
        .map_err(|error| format!("Could not read the update manifest: {error}"))?;
    let manifest: Manifest = serde_json::from_slice(&body)
        .map_err(|error| format!("The update manifest is unreadable: {error}"))?;

    if manifest.product != PRODUCT {
        return Err(format!(
            "The update manifest is for '{}', not '{}'.",
            manifest.product, PRODUCT
        ));
    }
    if !is_release_url(&manifest.url) {
        return Err("The update manifest points outside this project's releases.".to_owned());
    }

    Ok(
        is_newer(env!("CARGO_PKG_VERSION"), &manifest.version).then_some(Notice {
            version: manifest.version,
            url: manifest.url,
            notes: manifest.notes,
        }),
    )
}

/// The result a worker sends back to the frame.
pub enum Done {
    Available(Notice),
    Current,
    /// Offline, a bad manifest, or a slow server. Never shown to the operator.
    Unavailable(String),
}

/// One in-flight check at a time, with the result kept until the shell polls.
pub struct Service {
    tx: Sender<Done>,
    rx: Receiver<Done>,
}

impl Default for Service {
    fn default() -> Self {
        Self::new()
    }
}

impl Service {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        Self { tx, rx }
    }

    pub fn check(&mut self) {
        let tx = self.tx.clone();
        thread::spawn(move || {
            let done = match check() {
                Ok(Some(notice)) => Done::Available(notice),
                Ok(None) => Done::Current,
                Err(message) => Done::Unavailable(message),
            };
            let _ = tx.send(done);
        });
    }

    pub fn poll(&mut self) -> Vec<Done> {
        self.rx.try_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_higher_version_is_newer() {
        assert!(is_newer("0.1.0", "0.1.1"));
        assert!(is_newer("0.1.9", "0.2.0"));
        assert!(is_newer("1.9.0", "2.0.0"));
        assert!(is_newer("1.2", "1.2.1"));
    }

    #[test]
    fn the_same_or_an_older_version_is_not_newer() {
        assert!(!is_newer("1.2.3", "1.2.3"));
        assert!(!is_newer("1.2.3", "1.2.2"));
        assert!(!is_newer("1.2", "1.2.0"));
        assert!(!is_newer("2.0.0", "1.99.99"));
    }

    #[test]
    fn bad_and_pre_release_versions_are_ignored() {
        assert!(!is_newer("1.2.3", "not-a-version"));
        assert!(!is_newer("not-a-version", "9.0.0"));
        assert!(!is_newer("1.2.3", "1.2.3-beta"));
        assert!(!is_newer("1.2.3", "1.2."));
        assert!(is_newer("v1.2.3", "v1.2.4"));
    }

    #[test]
    fn only_this_projects_release_page_is_accepted() {
        assert!(is_release_url(
            "https://github.com/kodezebra/zedko-pos/releases/latest"
        ));
        assert!(is_release_url(
            "https://github.com/kodezebra/zedko-pos/releases/tag/pos-v1.2.3"
        ));
        assert!(!is_release_url("https://example.com/download"));
        assert!(!is_release_url(
            "https://github.com/kodezebra/zedko-school/releases/latest"
        ));
    }

    #[test]
    fn a_manifest_without_notes_still_loads() {
        let manifest: Manifest = serde_json::from_str(
            r#"{"product":"pos","version":"1.2.3","url":"https://github.com/kodezebra/zedko-pos/releases/latest"}"#,
        )
        .expect("load");
        assert_eq!(manifest.version, "1.2.3");
        assert!(manifest.notes.is_empty());
    }
}
