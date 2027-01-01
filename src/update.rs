//! Updating from this project's GitHub releases.
//!
//! Windows lets a running program be renamed but not overwritten, so the new
//! version takes the old one's place and the old one is deleted at next start.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;
use sha2::{Digest, Sha256};
use ureq::tls::{RootCerts, TlsConfig};

const LATEST: &str = "https://api.github.com/repos/Rolbubx/Advanced-game-launcher/releases/latest";
const DOWNLOADS: &str = "https://github.com/Rolbubx/Advanced-game-launcher/releases/download/";
const ASSET: &str = "advanced-game-launcher.exe";
const MAX_BYTES: u64 = 200 * 1024 * 1024;
/// Tells the new version to wait until this one has closed.
pub const RESTARTED: &str = "--updated";
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    url: String,
    /// SHA-256 of the file, as GitHub computed it on upload.
    sha256: String,
}

/// `1.2.3` or `v1.2.3`. Pre-releases and anything else are ignored.
fn parse_version(text: &str) -> Option<[u64; 3]> {
    let mut parts = text.strip_prefix('v').unwrap_or(text).split('.');
    let version = [
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
    ];
    parts.next().is_none().then_some(version)
}

/// The release in GitHub's answer, if it is newer than `current` and usable.
fn parse(body: &Value, current: &str) -> Option<Release> {
    let tag = body["tag_name"].as_str()?;
    if parse_version(tag)? <= parse_version(current)? {
        return None;
    }
    let asset = body["assets"]
        .as_array()?
        .iter()
        .find(|a| a["name"] == ASSET)?;
    let url = asset["browser_download_url"].as_str()?;
    let sha256 = asset["digest"].as_str()?.strip_prefix("sha256:")?;
    url.starts_with(DOWNLOADS).then(|| Release {
        version: tag.trim_start_matches('v').to_owned(),
        url: url.to_owned(),
        sha256: sha256.to_ascii_lowercase(),
    })
}

fn get(url: &str, limit: u64) -> Result<Vec<u8>, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(300)))
        .tls_config(
            TlsConfig::builder()
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .build()
        .into();
    agent
        .get(url)
        .header("User-Agent", "advanced-game-launcher")
        .call()
        .and_then(|mut r| r.body_mut().with_config().limit(limit).read_to_vec())
        .map_err(|e| e.to_string())
}

/// Whether this build can replace itself. Development builds must not.
pub fn supported() -> bool {
    cfg!(windows) && !cfg!(debug_assertions)
}

/// A newer release, if there is one. Blocks on the network.
pub fn check() -> Result<Option<Release>, String> {
    let body = get(LATEST, 1024 * 1024)?;
    let body = serde_json::from_slice(&body).map_err(|e| e.to_string())?;
    Ok(parse(&body, CURRENT))
}

fn verify(bytes: &[u8], sha256: &str) -> Result<(), String> {
    let actual: String = Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if actual != sha256 {
        return Err("the download is damaged (checksum mismatch)".into());
    }
    if !bytes.starts_with(b"MZ") {
        return Err("the download is not a Windows program".into());
    }
    Ok(())
}

fn beside(exe: &Path, extension: &str) -> PathBuf {
    exe.with_extension(extension)
}

/// Puts `bytes` where `exe` is. On failure the old program stays in place.
fn replace(exe: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let (new, old) = (beside(exe, "new"), beside(exe, "old"));
    std::fs::write(&new, bytes)?;
    let _ = std::fs::remove_file(&old);
    std::fs::rename(exe, &old)?;
    if let Err(e) = std::fs::rename(&new, exe) {
        std::fs::rename(&old, exe)?;
        return Err(e);
    }
    Ok(())
}

/// Downloads `release`, installs it over this program and starts it.
/// The caller should close the app afterwards. Blocks on the network.
pub fn install(release: &Release) -> Result<(), String> {
    let bytes = get(&release.url, MAX_BYTES)?;
    verify(&bytes, &release.sha256)?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    replace(&exe, &bytes).map_err(|e| format!("could not replace {} ({e})", exe.display()))?;
    std::process::Command::new(&exe)
        .arg(RESTARTED)
        .spawn()
        .map_err(|e| format!("installed, but could not restart: {e}"))?;
    Ok(())
}

/// Removes what an earlier update left behind.
pub fn clean_up() {
    if let Ok(exe) = std::env::current_exe() {
        // The old program may still be closing; then it goes next time.
        let _ = std::fs::remove_file(beside(&exe, "old"));
        let _ = std::fs::remove_file(beside(&exe, "new"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(tag: &str, url: &str) -> Value {
        serde_json::json!({ "tag_name": tag, "assets": [
            { "name": ASSET, "browser_download_url": url, "digest": "sha256:AB12" },
        ]})
    }

    #[test]
    fn only_newer_releases_from_this_project_count() {
        let url = format!("{DOWNLOADS}v0.10.0/{ASSET}");
        let release = parse(&answer("v0.10.0", &url), "0.9.1").unwrap();
        assert_eq!(
            (release.version.as_str(), release.sha256.as_str()),
            ("0.10.0", "ab12")
        );
        assert!(parse(&answer("v0.9.1", &url), "0.9.1").is_none());
        assert!(parse(&answer("v0.9.0", &url), "0.9.1").is_none());
        assert!(parse(&answer("v1.0.0-beta", &url), "0.9.1").is_none());
        assert!(parse(&answer("v1.0.0", "https://example.com/x.exe"), "0.9.1").is_none());
        assert!(parse(&serde_json::json!({ "message": "Not Found" }), "0.1.0").is_none());
    }

    #[test]
    fn checks_the_download_then_swaps_files() {
        assert!(verify(b"MZ new", "0000").is_err());
        let actual: String = Sha256::digest(b"MZ new")
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        verify(b"MZ new", &actual).unwrap();

        let dir = std::env::temp_dir().join(format!("agl-update-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("app.exe");
        std::fs::write(&exe, b"old").unwrap();
        replace(&exe, b"new").unwrap();
        replace(&exe, b"newer").unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"newer");
        assert_eq!(std::fs::read(beside(&exe, "old")).unwrap(), b"new");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
