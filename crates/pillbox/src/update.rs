//! Looking for a newer Pillbox on GitHub and installing it. Blocking calls: run them on a
//! worker thread. The check sends one request to api.github.com (no data about the user, only
//! a generic client name); an installer is downloaded only when the user clicks "Update now",
//! only from Pillbox's own GitHub releases, and started only if it carries a true signature of
//! Pillbox's release key for that version (`update::PUBLIC_KEY`).

use std::{io::Read, os::windows::process::CommandExt, process::Command, time::Duration};

use pillbox_core::update::{self, Release};
use ring::signature::{ED25519, UnparsedPublicKey};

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

/// Was this installer signed, as this version, with the release key?
fn signature_ok(public_key: &str, version: &str, installer: &[u8], signature: &str) -> bool {
    let (Some(key), Some(signature)) = (
        update::unhex::<32>(public_key),
        update::unhex::<64>(signature),
    ) else {
        return false;
    };
    let message = update::signed_message(version, &update::sha256_hex(installer));
    UnparsedPublicKey::new(&ED25519, key)
        .verify(message.as_bytes(), &signature)
        .is_ok()
}

/// The installer's signature file (128 hex digits).
fn signature_of(release: &Release) -> Result<String, String> {
    let url = release
        .signature_url
        .as_deref()
        .filter(|u| u.starts_with(update::DOWNLOAD_PREFIX))
        .ok_or("This update is not signed, so it was not installed")?;
    let mut text = String::new();
    agent(Duration::from_secs(20))
        .get(url)
        .call()
        .map_err(|_| "Could not download the update's signature".to_string())?
        .into_reader()
        .take(1024)
        .read_to_string(&mut text)
        .map_err(|_| "Could not read the update's signature".to_string())?;
    Ok(text)
}

/// Download the release's installer into `%TEMP%\Pillbox\update`, check it, and start it. The
/// installer closes Pillbox, replaces it and starts it again (`/RELAUNCH=1`); the user's
/// settings and data stay. `Err` is a short reason in plain words.
pub fn install(release: &Release) -> Result<(), String> {
    if !release.installer_url.starts_with(update::DOWNLOAD_PREFIX) {
        return Err("The download is not from Pillbox's GitHub page".into());
    }
    let signature = signature_of(release)?;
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
    if !signature_ok(update::PUBLIC_KEY, &release.version, &bytes, &signature) {
        tracing::warn!("update installer {}: bad signature", release.version);
        return Err("The update's signature is wrong, so it was not installed".into());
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

#[cfg(test)]
mod tests {
    use super::signature_ok;
    use pillbox_core::{phone::hex, update};
    use ring::signature::{Ed25519KeyPair, KeyPair};

    #[test]
    fn only_a_true_signature_for_that_version_and_file_counts() {
        let pair = Ed25519KeyPair::from_seed_unchecked(&[7; 32]).expect("a key");
        let key = hex(pair.public_key().as_ref());
        let file = b"MZ an installer";
        let message = update::signed_message("0.2.0", &update::sha256_hex(file));
        let signature = hex(pair.sign(message.as_bytes()).as_ref());
        assert!(signature_ok(
            &key,
            "0.2.0",
            file,
            &format!("{signature}\r\n")
        ));
        // Another file, the same file under another version, another key, no signature.
        assert!(!signature_ok(&key, "0.2.0", b"MZ another", &signature));
        assert!(!signature_ok(&key, "0.3.0", file, &signature));
        assert!(!signature_ok(update::PUBLIC_KEY, "0.2.0", file, &signature));
        for bad in ["", "00", &"0".repeat(128)] {
            assert!(!signature_ok(&key, "0.2.0", file, bad));
        }
    }
}
