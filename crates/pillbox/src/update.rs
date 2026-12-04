//! Looking for a newer Pillbox on GitHub and installing it. Blocking calls: run them on a
//! worker thread. The check sends one request to api.github.com (no data about the user, only
//! a generic client name); an installer is downloaded only when the user clicks "Update now",
//! only from Pillbox's own GitHub releases, and checked against the SHA-256 GitHub lists for it
//! before it is started.

use std::{io::Read, os::windows::process::CommandExt, process::Command, time::Duration};

use pillbox_core::update::{self, Release};

/// Keeps a console window from flashing up.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// An installer is a few megabytes; anything past this is not one.
const MAX_INSTALLER: u64 = 64 << 20;

fn agent(timeout: Duration) -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout(timeout)
        .user_agent("Pillbox-updater")
        .build()
}

/// The newest release if it is newer than this Pillbox. `Err` is a short reason in plain words.
pub fn check() -> Result<Option<Release>, String> {
    let answer = agent(Duration::from_secs(10))
        .get(update::LATEST_URL)
        .set("Accept", "application/vnd.github+json")
        .call();
    let body = match answer {
        Ok(r) => r
            .into_string()
            .map_err(|_| "GitHub's answer was cut off".to_string())?,
        Err(ureq::Error::Status(404, _)) => return Ok(None),
        Err(ureq::Error::Status(code, _)) => return Err(format!("GitHub answered {code}")),
        Err(ureq::Error::Transport(e)) => {
            tracing::info!("update check: {}", e.kind());
            return Err("Could not reach GitHub".into());
        }
    };
    // Developer aid: `PILLBOX_FAKE_VERSION=0.1.3` pretends to be an older Pillbox, so the
    // update offer can be seen without publishing a release.
    let current = std::env::var("PILLBOX_FAKE_VERSION")
        .unwrap_or_else(|_| env!("CARGO_PKG_VERSION").to_string());
    let found = update::newer_release(&body, &current);
    match &found {
        Some(r) => tracing::info!("update available: {}", r.version),
        None => tracing::info!("no newer version on GitHub"),
    }
    Ok(found)
}

/// Download the release's installer into `%TEMP%\Pillbox\update`, check it, and start it. The
/// installer closes Pillbox, replaces it and starts it again (`/RELAUNCH=1`); the user's
/// settings and data stay. `Err` is a short reason in plain words.
pub fn install(release: &Release) -> Result<(), String> {
    if !release.installer_url.starts_with(update::DOWNLOAD_PREFIX) {
        return Err("The download is not from Pillbox's GitHub page".into());
    }
    let response = agent(Duration::from_secs(180))
        .get(&release.installer_url)
        .call()
        .map_err(|e| match e {
            ureq::Error::Status(code, _) => format!("GitHub answered {code}"),
            ureq::Error::Transport(_) => "Could not download the update".to_string(),
        })?;
    let mut bytes = Vec::new();
    response
        .into_reader()
        .take(MAX_INSTALLER + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "The download stopped halfway".to_string())?;
    if bytes.len() as u64 > MAX_INSTALLER || bytes.len() < 1024 {
        return Err("The download is not an installer".into());
    }
    // Windows programs start with "MZ".
    if !bytes.starts_with(b"MZ") {
        return Err("The download is not an installer".into());
    }
    if let Some(want) = &release.sha256 {
        let got = update::sha256_hex(&bytes);
        if &got != want {
            tracing::warn!("update installer hash mismatch: got {got}, want {want}");
            return Err("The download is damaged (its checksum is wrong)".into());
        }
    }
    let dir = std::env::temp_dir().join("Pillbox").join("update");
    std::fs::create_dir_all(&dir).map_err(|e| format!("Could not save the update: {e}"))?;
    let path = dir.join(&release.file_name);
    std::fs::write(&path, &bytes).map_err(|e| format!("Could not save the update: {e}"))?;
    // Developer aid: `PILLBOX_UPDATE_DRY=1` downloads and checks, but does not install.
    if std::env::var_os("PILLBOX_UPDATE_DRY").is_some() {
        tracing::info!(
            "dry run: {} downloaded and checked ({} bytes), not started",
            path.display(),
            bytes.len()
        );
        return Err("Dry run: downloaded and checked, not installed".into());
    }
    tracing::info!("starting the installer for {}", release.version);
    Command::new(&path)
        .args(["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/RELAUNCH=1"])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| format!("Could not start the installer: {e}"))?;
    Ok(())
}
