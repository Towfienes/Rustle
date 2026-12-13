// SPDX-License-Identifier: LicenseRef-Rustle
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! New versions: what GitHub Releases says, whether it is newer, what to tell the user and
//! when. Rustle's only network use is asking GitHub once a day and, when the user clicks
//! Update, downloading the exe it named (checked against GitHub's SHA-256 digest). Nothing
//! about the PC is sent.
use serde::{Deserialize, Serialize};

pub const LATEST_URL: &str = "https://api.github.com/repos/Towfienes/Rustle/releases/latest";
/// Downloads are only ever taken from this repository's releases.
pub const DOWNLOAD_PREFIX: &str = "https://github.com/Towfienes/Rustle/releases/download/";
pub const ASSET: &str = "Rustle.exe";
pub const CHECK_EVERY_SECS: u64 = 24 * 3600;
/// After a failed check (offline, GitHub busy), try again sooner than a day.
pub const RETRY_SECS: u64 = 3600;

/// A published version, as much of it as Rustle needs.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Release {
    /// "0.8.0", without the tag's "v".
    pub version: String,
    /// Up to three short lines of what changed.
    pub notes: Vec<String>,
    pub url: String,
    /// Lowercase hex.
    pub sha256: String,
    pub size: u64,
}

/// What the watcher knows about updates, kept in update.json.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdateState {
    /// Unix seconds of the last attempt, and whether it worked.
    pub last_check: u64,
    pub last_ok: bool,
    pub latest: Option<Release>,
    /// The version the toast already announced: one toast per version.
    pub told: String,
}

/// Where an update the user started has got to, kept in update-progress.json.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Progress {
    pub version: String,
    /// "Downloading", "Checking the download", "Waiting for your game to end", "Installing";
    /// empty once done.
    pub step: String,
    /// Why it stopped, in plain words; empty while it goes on.
    pub error: String,
    pub at: u64,
}

impl UpdateState {
    pub fn check_due(&self, now: u64) -> bool {
        let wait = if self.last_ok {
            CHECK_EVERY_SECS
        } else {
            RETRY_SECS
        };
        self.last_check == 0 || now < self.last_check || now - self.last_check >= wait
    }

    /// The release to offer, when it is newer than `current`.
    pub fn available(&self, current: &str) -> Option<&Release> {
        self.latest
            .as_ref()
            .filter(|r| is_newer(&r.version, current))
    }

    /// The toast to show now, once per version and never in game.
    pub fn toast(&mut self, current: &str, gaming: bool) -> Option<(String, String)> {
        if gaming {
            return None;
        }
        let r = self.available(current)?.clone();
        if self.told == r.version {
            return None;
        }
        self.told = r.version.clone();
        let text = match r.notes.first() {
            Some(n) => format!("{n}. Click to see what's new and update."),
            None => "Click to see what's new and update.".to_string(),
        };
        Some((format!("Rustle {} is ready", r.version), text))
    }
}

/// A download address from this repository's releases, and nothing that could step out of
/// it ("..", a query, another scheme).
pub fn trusted_url(url: &str) -> bool {
    url.strip_prefix(DOWNLOAD_PREFIX).is_some_and(|rest| {
        !rest.contains("..")
            && rest
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"/._-".contains(&b))
    })
}

/// Is `latest` a higher version than `current`? Numbers compare part by part ("0.10.0" is
/// above "0.9.3"); anything after a '-' is ignored.
pub fn is_newer(latest: &str, current: &str) -> bool {
    fn parts(v: &str) -> Vec<u64> {
        let v = v.trim().trim_start_matches('v');
        let v = v.split('-').next().unwrap_or("");
        v.split('.').map(|p| p.parse().unwrap_or(0)).collect()
    }
    let (a, b) = (parts(latest), parts(current));
    if latest.trim().is_empty() {
        return false;
    }
    for i in 0..a.len().max(b.len()) {
        let (x, y) = (
            a.get(i).copied().unwrap_or(0),
            b.get(i).copied().unwrap_or(0),
        );
        if x != y {
            return x > y;
        }
    }
    false
}

/// The release GitHub's "latest release" answer describes, or None when it lacks a
/// Rustle.exe from this repository with a SHA-256 digest.
pub fn parse_release(json: &str) -> Option<Release> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let version = v["tag_name"].as_str()?.trim_start_matches('v').to_string();
    let asset = v["assets"]
        .as_array()?
        .iter()
        .find(|a| a["name"].as_str() == Some(ASSET))?;
    let url = asset["browser_download_url"].as_str()?;
    let sha256 = asset["digest"]
        .as_str()?
        .strip_prefix("sha256:")?
        .to_ascii_lowercase();
    if !trusted_url(url) || sha256.len() != 64 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some(Release {
        version,
        notes: whats_new(v["body"].as_str().unwrap_or("")),
        url: url.to_string(),
        sha256,
        size: asset["size"].as_u64().unwrap_or(0),
    })
}

/// Up to three short lines from release notes: the bold lead of each bullet ("**Honest
/// memory numbers.** The rest..." gives "Honest memory numbers"), else the bullet cut short.
pub fn whats_new(body: &str) -> Vec<String> {
    const MAX: usize = 70;
    body.lines()
        .filter_map(|l| {
            let l = l.trim();
            let item = l.strip_prefix("- ").or_else(|| l.strip_prefix("* "))?;
            let line = match item.strip_prefix("**").and_then(|r| r.split_once("**")) {
                Some((lead, _)) => lead.trim().trim_end_matches('.').to_string(),
                None => {
                    let plain = strip_links(item);
                    match plain.find([',', '.', ';']) {
                        Some(i) => format!("{}…", plain[..i].trim_end()),
                        None => plain,
                    }
                }
            };
            Some(shorten(&line, MAX))
        })
        .filter(|l| !l.is_empty())
        .take(3)
        .collect()
}

/// "[text](url)" becomes "text".
fn strip_links(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(open) = rest.find('[') {
        let Some(mid) = rest[open..].find("](") else {
            break;
        };
        let Some(close) = rest[open + mid..].find(')') else {
            break;
        };
        out.push_str(&rest[..open]);
        out.push_str(&rest[open + 1..open + mid]);
        rest = &rest[open + mid + close + 1..];
    }
    out.push_str(rest);
    out
}

fn shorten(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let cut: String = s.chars().take(max).collect();
    let cut = cut.rsplit_once(' ').map_or(cut.as_str(), |(a, _)| a);
    format!("{}…", cut.trim_end_matches(['…', ',', '.']))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA: &str = "540fd97e5645e0c9b25ae5ff5ca4fe3f5a5f957afc880974406db5ba6e192463";

    fn api(tag: &str, url: &str, digest: &str, body: &str) -> String {
        serde_json::json!({
            "tag_name": tag,
            "body": body,
            "assets": [
                {"name": "notes.txt", "size": 3, "digest": "sha256:00",
                 "browser_download_url": "https://github.com/Towfienes/Rustle/releases/download/x/notes.txt"},
                {"name": "Rustle.exe", "size": 8704512, "digest": digest,
                 "browser_download_url": url}
            ]
        })
        .to_string()
    }

    const URL: &str = "https://github.com/Towfienes/Rustle/releases/download/v0.8.0/Rustle.exe";

    #[test]
    fn reads_githubs_latest_release() {
        let r = parse_release(&api(
            "v0.8.0",
            URL,
            &format!("sha256:{SHA}"),
            "- **Updates.** x",
        ))
        .unwrap();
        assert_eq!(r.version, "0.8.0");
        assert_eq!(r.url, URL);
        assert_eq!(r.sha256, SHA);
        assert_eq!(r.size, 8704512);
        assert_eq!(r.notes, vec!["Updates"]);
    }

    #[test]
    fn refuses_a_release_it_cannot_check_or_from_elsewhere() {
        let digest = format!("sha256:{SHA}");
        assert_eq!(
            parse_release(&api("v0.8.0", URL, "", "")),
            None,
            "no digest"
        );
        assert_eq!(
            parse_release(&api("v0.8.0", URL, "sha256:abc", "")),
            None,
            "not a SHA-256"
        );
        let other = "https://evil.example/Rustle.exe";
        assert_eq!(parse_release(&api("v0.8.0", other, &digest, "")), None);
        let fork = "https://github.com/someone/Rustle/releases/download/v0.8.0/Rustle.exe";
        assert_eq!(parse_release(&api("v0.8.0", fork, &digest, "")), None);
        assert_eq!(parse_release("not json"), None);
    }

    #[test]
    fn only_this_repositorys_downloads_are_trusted() {
        assert!(trusted_url(URL));
        for bad in [
            "https://github.com/Towfienes/Rustle/releases/download/../../evil/x.exe",
            "https://github.com/Towfienes/Rustle/releases/download/v1/Rustle.exe?x=https://evil",
            "https://github.com/Towfienes/Rustle/releases/download/v1/Rustle.exe@evil.example",
            "file:///C:/Users/x/Rustle.exe",
            "https://github.com/Towfienes/RustleX/releases/download/v1/Rustle.exe",
        ] {
            assert!(!trusted_url(bad), "{bad}");
        }
    }

    #[test]
    fn versions_compare_by_number() {
        assert!(is_newer("0.8.0", "0.7.2"));
        assert!(is_newer("0.10.0", "0.9.3"));
        assert!(is_newer("1.0", "0.99.9"));
        assert!(!is_newer("0.7.2", "0.7.2"));
        assert!(!is_newer("0.7.1", "0.7.2"));
        assert!(!is_newer("0.8.0-beta", "0.8.0"));
        assert!(!is_newer("", "0.7.2"));
    }

    #[test]
    fn whats_new_takes_the_bold_leads() {
        let body = "## 0.8.0\n\nIntro line.\n\n\
            - **Updates in one click.** Rustle checks GitHub once a day.\n\
            - **A tray that tells you more.** Hover it.\n\
            - Game mode starts again the services that a [stop](https://x) took down with it, and more words here\n\
            - **Fourth.** Not shown.\n";
        assert_eq!(
            whats_new(body),
            vec![
                "Updates in one click",
                "A tray that tells you more",
                "Game mode starts again the services that a stop took down with it…",
            ]
        );
        assert!(whats_new("**Full Changelog**: https://x").is_empty());
    }

    fn rel(v: &str) -> Release {
        Release {
            version: v.into(),
            ..Default::default()
        }
    }

    #[test]
    fn checks_once_a_day_and_sooner_after_a_failure() {
        let mut s = UpdateState::default();
        assert!(s.check_due(1_000_000), "never checked");
        s.last_check = 1_000_000;
        s.last_ok = true;
        assert!(!s.check_due(1_000_000 + 23 * 3600));
        assert!(s.check_due(1_000_000 + CHECK_EVERY_SECS));
        s.last_ok = false;
        assert!(s.check_due(1_000_000 + RETRY_SECS));
        assert!(s.check_due(500), "a clock set back does not stop checks");
    }

    #[test]
    fn offers_only_a_newer_version_and_toasts_it_once_outside_games() {
        let mut s = UpdateState {
            latest: Some(rel("0.8.0")),
            ..Default::default()
        };
        assert_eq!(s.available("0.8.0"), None, "already on it");
        assert_eq!(
            s.available("0.7.2").map(|r| r.version.as_str()),
            Some("0.8.0")
        );
        assert_eq!(s.toast("0.7.2", true), None, "never in game");
        let (title, _) = s.toast("0.7.2", false).expect("told once");
        assert_eq!(title, "Rustle 0.8.0 is ready");
        assert_eq!(s.toast("0.7.2", false), None, "only once");
        s.latest = Some(rel("0.8.1"));
        assert!(
            s.toast("0.7.2", false).is_some(),
            "a newer one is told again"
        );
    }
}
