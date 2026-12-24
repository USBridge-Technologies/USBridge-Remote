//! Whether a newer client was published.

use std::time::Duration;

use semver::Version;
use serde::Deserialize;

use crate::settings::UpdateChannel;

const RELEASES: &str = "https://api.github.com/repos/USBridge-Technologies/USBridge-Remote/releases?per_page=15";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Update {
    pub version: String,
    /// What is new in it, and its files.
    pub page: String,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
}

/// The version in a tag such as `release-v3.2.21` or `test-3.2.76-win5`.
/// None for the old ones named after a date.
fn version(tag: &str) -> Option<Version> {
    let start = tag.find(|c: char| c.is_ascii_digit())?;
    Version::parse(&tag[start..]).ok().filter(|v| v.major < 2000)
}

/// The highest one above `current`. GitHub does not list them in order.
fn newest(releases: Vec<Release>, channel: UpdateChannel, current: &Version) -> Option<Update> {
    let offered = releases.into_iter().filter(|r| !r.draft && (channel == UpdateChannel::Test || !r.prerelease));
    let (version, release) = offered.filter_map(|r| Some((version(&r.tag_name)?, r))).max_by(|a, b| a.0.cmp(&b.0))?;
    (version > *current).then(|| Update { version: version.to_string(), page: release.html_url })
}

/// `None` if `current` is the newest one of the channel.
pub async fn check(channel: UpdateChannel, current: &str) -> Result<Option<Update>, String> {
    look(RELEASES, channel, current).await
}

async fn look(list: &str, channel: UpdateChannel, current: &str) -> Result<Option<Update>, String> {
    let current = Version::parse(current).map_err(|e| e.to_string())?;
    let http = reqwest::Client::builder().timeout(Duration::from_secs(10)).user_agent("usbridge-client").build().map_err(|e| e.to_string())?;
    let releases = async { http.get(list).send().await?.error_for_status()?.json().await }.await;
    let releases = releases.map_err(|e: reqwest::Error| match e.status() {
        Some(status) => format!("GitHub answered {status}"),
        None => crate::root_cause(&e),
    })?;
    Ok(newest(releases, channel, &current))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, draft: bool, prerelease: bool) -> Release {
        Release { tag_name: tag.into(), html_url: format!("https://example.com/{tag}"), draft, prerelease }
    }

    fn found(channel: UpdateChannel, current: &str) -> Option<String> {
        let releases = vec![
            release("release-v3.2.99", false, false), release("release-v3.2.109", false, false), release("release-v4.0.0-alpha.2", false, true),
            release("test-2026.12.06", false, true), release("test-3.2.76-static-win5", false, true), release("release-v9.0.0", true, false), release("nightly", false, false),
        ];
        newest(releases, channel, &Version::parse(current).unwrap()).map(|u| u.version)
    }

    #[test]
    fn the_highest_version_of_the_channel_is_offered() {
        assert_eq!(found(UpdateChannel::Release, "3.2.100").as_deref(), Some("3.2.109"));
        assert_eq!(found(UpdateChannel::Release, "3.2.109"), None);
        assert_eq!(found(UpdateChannel::Release, "4.0.0-alpha.1"), None, "never an older one");
        assert_eq!(found(UpdateChannel::Test, "4.0.0-alpha.1").as_deref(), Some("4.0.0-alpha.2"));
        assert_eq!(found(UpdateChannel::Test, "4.0.0"), None, "the final one comes after its previews");
    }

    #[tokio::test]
    async fn no_answer_is_an_error_not_up_to_date() {
        crate::init_tls();
        assert!(look("http://127.0.0.1:1/", UpdateChannel::Release, "4.0.0").await.is_err());
    }
}
