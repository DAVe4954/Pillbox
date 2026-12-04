//! Connecting Claude Code to Pillbox from the app itself (the Activity tab's guide and the
//! Settings window), so nobody has to type `pillboxctl hooks claude --apply` in a terminal. Both
//! call `pillboxctl.exe`, which sits next to `pillbox.exe`: it adds Pillbox's hooks to
//! `~\.claude\settings.json` after making a backup, and leaves everything else in it alone.

use std::{os::windows::process::CommandExt, path::PathBuf, process::Command};

/// Keeps a console window from flashing up.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Claude Code's settings file, `~\.claude\settings.json`.
fn claude_settings() -> Option<PathBuf> {
    let home = std::env::var_os("USERPROFILE")?;
    Some(PathBuf::from(home).join(".claude").join("settings.json"))
}

/// Claude Code's settings already run Pillbox's hooks.
pub fn claude_connected() -> bool {
    claude_settings()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .is_some_and(|text| pillbox_core::script::has_pillbox_hooks(&text))
}

/// Add Pillbox's hooks to Claude Code's settings. Blocking (a fraction of a second); run it off
/// the UI thread. `Err` is a short reason in plain words.
pub fn connect_claude() -> Result<(), String> {
    let ctl = std::env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.parent()?.join("pillboxctl.exe")))
        .filter(|p| p.is_file())
        .ok_or("pillboxctl.exe is missing next to Pillbox; reinstall Pillbox")?;
    let out = Command::new(&ctl)
        .args(["hooks", "claude", "--apply"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("could not run pillboxctl: {e}"))?;
    if out.status.success() {
        tracing::info!(
            "Claude Code connected: {}",
            String::from_utf8_lossy(&out.stdout).trim()
        );
        Ok(())
    } else {
        let why = String::from_utf8_lossy(&out.stderr).trim().to_string();
        tracing::warn!("connecting Claude Code failed: {why}");
        Err(if why.is_empty() {
            "pillboxctl could not change Claude Code's settings".into()
        } else {
            why
        })
    }
}
