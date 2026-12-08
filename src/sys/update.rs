// SPDX-License-Identifier: MIT
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! The network side of updates, through Windows' own curl.exe (no HTTP code in Rustle):
//! ask GitHub for the latest release, and when the user clicks Update, download it, check
//! its SHA-256 against GitHub's digest, wait for game mode to end, close the window and
//! start the new exe, which installs itself and restarts the watcher.
use super::ffi::*;
use crate::engine::status::write_atomic;
use crate::engine::update::{self, Progress, Release, UpdateState};
use std::path::{Path, PathBuf};
use std::time::Duration;

const LOCK: &str = r"Local\Rustle.Update";

fn curl() -> String {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    format!(r"{root}\System32\curl.exe")
}

fn user_agent() -> String {
    format!("User-Agent: Rustle/{}", env!("CARGO_PKG_VERSION"))
}

fn state_path() -> PathBuf {
    crate::config::data_dir().join("update.json")
}

fn progress_path() -> PathBuf {
    crate::config::data_dir().join("update-progress.json")
}

fn load<T: serde::de::DeserializeOwned + Default>(path: &Path) -> T {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

pub fn load_state() -> UpdateState {
    load(&state_path())
}

pub fn save_state(s: &UpdateState) {
    write_atomic(&state_path(), &serde_json::to_string(s).unwrap_or_default());
}

pub fn load_progress() -> Progress {
    load(&progress_path())
}

fn set_progress(version: &str, step: &str, error: &str) {
    let p = Progress {
        version: version.into(),
        step: step.into(),
        error: error.into(),
        at: crate::engine::status::unix_now(),
    };
    write_atomic(
        &progress_path(),
        &serde_json::to_string(&p).unwrap_or_default(),
    );
}

/// Ask GitHub for the latest release. Blocks for up to 20 s; run it off the watcher loop.
pub fn fetch_latest() -> Option<Release> {
    let out = super::system::run(
        &curl(),
        &[
            "-sSfL",
            "--max-time",
            "20",
            "-H",
            "Accept: application/vnd.github+json",
            "-H",
            &user_agent(),
            update::LATEST_URL,
        ],
    )?;
    if !out.status.success() {
        return None;
    }
    update::parse_release(&String::from_utf8_lossy(&out.stdout))
}

/// Lowercase hex SHA-256 of `data`, by Windows' CNG.
pub fn sha256_hex(data: &[u8]) -> Option<String> {
    let mut out = [0u8; 32];
    let status = unsafe {
        BCryptHash(
            BCRYPT_SHA256_ALG_HANDLE,
            std::ptr::null(),
            0,
            data.as_ptr(),
            data.len() as u32,
            out.as_mut_ptr(),
            32,
        )
    };
    (status == 0).then(|| out.iter().map(|b| format!("{b:02x}")).collect())
}

/// Start the update in its own process, so neither the watcher nor the window waits on it.
pub fn start() -> bool {
    std::process::Command::new(super::system::exe_path())
        .arg(crate::engine::install::UPDATE_ARG)
        .spawn()
        .is_ok()
}

/// `Rustle.exe --update`: download, check, wait for the game to end, hand over.
pub fn run() {
    let _lock = unsafe {
        let h = CreateMutexW(std::ptr::null(), 1, wide(LOCK).as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return; // one update at a time: a second click joins the first
        }
        h
    };
    let ours = env!("CARGO_PKG_VERSION");
    let Some(r) = load_state().available(ours).cloned() else {
        set_progress(ours, "", "Rustle is up to date.");
        return;
    };
    let v = r.version.as_str();
    // update.json is the user's to write, and this process is elevated: whatever it says,
    // only this repository's releases are ever downloaded (and their digest checked)
    if !update::trusted_url(&r.url) {
        set_progress(
            v,
            "",
            "The update address is not Rustle's GitHub page, so it was not used.",
        );
        return;
    }

    set_progress(v, "Downloading", "");
    let dir = std::env::temp_dir().join("Rustle-update");
    let file = match download_checked(&r, &dir, &mut |step| set_progress(v, step, "")) {
        Ok(f) => f,
        Err(why) => {
            set_progress(v, "", why);
            return;
        }
    };

    // never in the middle of a game: switching watchers would end game mode
    while crate::engine::status::Status::load()
        .is_some_and(|s| s.running && s.mode == crate::engine::games::Mode::Game)
    {
        set_progress(v, "Waiting for your game to end", "");
        std::thread::sleep(Duration::from_secs(10));
    }

    set_progress(v, "Installing", "");
    close_window();
    // The new exe copies itself over this one (renamed aside while it runs), then opens the
    // window, which restarts the watcher because its version differs.
    if std::process::Command::new(&file).spawn().is_err() {
        set_progress(v, "", "Windows did not let the new version start.");
        return;
    }
    set_progress(v, "", "");
}

/// Download the release's exe into `dir` (emptied first) and check it against GitHub's
/// SHA-256. A file that does not match is deleted. `step` hears when checking starts.
fn download_checked(
    r: &Release,
    dir: &Path,
    step: &mut dyn FnMut(&str),
) -> Result<PathBuf, &'static str> {
    let _ = std::fs::remove_dir_all(dir);
    let file = dir.join(update::ASSET);
    let got = std::fs::create_dir_all(dir).is_ok()
        && super::system::run(
            &curl(),
            &[
                "-sSfL",
                "--max-time",
                "600",
                "-H",
                &user_agent(),
                "-o",
                &file.display().to_string(),
                &r.url,
            ],
        )
        .is_some_and(|o| o.status.success());
    if !got {
        return Err("The download failed. Check your connection and try again.");
    }
    step("Checking the download");
    let bytes = std::fs::read(&file).unwrap_or_default();
    if sha256_hex(&bytes).as_deref() != Some(r.sha256.as_str()) {
        let _ = std::fs::remove_dir_all(dir);
        return Err("The download did not match GitHub's checksum, so it was not installed.");
    }
    Ok(file)
}

/// Close an open Rustle window and wait for it to go, so the new one can open.
fn close_window() {
    let title = wide(crate::ui::WINDOW_TITLE);
    unsafe {
        let hwnd = FindWindowW(std::ptr::null(), title.as_ptr());
        if hwnd == 0 {
            return;
        }
        PostMessageW(hwnd, WM_CLOSE, 0, 0);
    }
    let start = std::time::Instant::now();
    while start.elapsed() < Duration::from_secs(10)
        && unsafe { FindWindowW(std::ptr::null(), title.as_ptr()) } != 0
    {
        std::thread::sleep(Duration::from_millis(200));
    }
    // the one-window lock goes with the process, a moment after the window
    std::thread::sleep(Duration::from_millis(500));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_matches_the_standard_vectors() {
        assert_eq!(
            sha256_hex(b"abc").unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b"").unwrap(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    /// Manual, needs the network: downloads the latest release (8 MB) into temp, checks it,
    /// and refuses the same file against a wrong digest. Installs nothing.
    /// `cargo test downloads_and_checks -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn downloads_and_checks_the_latest_release() {
        let r = fetch_latest().expect("latest release");
        let dir = std::env::temp_dir().join(format!("rustle-dl-test-{}", std::process::id()));
        let mut steps = Vec::new();
        let file = download_checked(&r, &dir, &mut |s| steps.push(s.to_string())).unwrap();
        assert_eq!(std::fs::metadata(&file).unwrap().len(), r.size);
        assert_eq!(steps, vec!["Checking the download"]);
        let wrong = Release {
            sha256: "0".repeat(64),
            ..r
        };
        assert!(download_checked(&wrong, &dir, &mut |_| {}).is_err());
        assert!(!dir.exists(), "a file that does not match is deleted");
    }

    /// Manual, needs the network: `cargo test github_answers -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn github_answers_with_a_release_rustle_can_check() {
        let r = fetch_latest().expect("a release with Rustle.exe and a digest");
        println!("{r:?}");
        assert!(!r.version.is_empty() && r.sha256.len() == 64);
    }
}
