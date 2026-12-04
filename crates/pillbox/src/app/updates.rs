//! The daily look for a newer Pillbox (`updates.check`, on by default): a minute after the
//! start and then once a day, one request to GitHub on a worker thread. When there is a newer
//! version, the card's Settings button gets a dot; the Settings window says which version it is
//! and installs it on a click. Nothing is downloaded here.

use super::{App, Job};
use crate::update;

pub(super) const TIMER_UPDATE: usize = 27;
/// The first look waits a minute, so it never slows the start.
const FIRST_CHECK_MS: u32 = 60_000;
const DAY_MS: u32 = 24 * 60 * 60 * 1000;

impl App {
    /// Start or stop the daily look to match the settings (at start and on every reload).
    pub(super) fn sync_update_check(&mut self) {
        let wanted = self.settings.updates.check && std::env::var_os("PILLBOX_DATA_DIR").is_none();
        if wanted && !self.update_timer {
            self.window.set_timer(TIMER_UPDATE, FIRST_CHECK_MS);
            self.update_timer = true;
        } else if !wanted && self.update_timer {
            self.window.kill_timer(TIMER_UPDATE);
            self.update_timer = false;
            if self.update_available.take().is_some() {
                self.dirty = true;
            }
        }
    }

    pub(super) fn check_for_update(&mut self) {
        // From now on once a day.
        self.window.set_timer(TIMER_UPDATE, DAY_MS);
        let tx = self.jobs_tx.clone();
        let waker = self.window.waker();
        let spawned = std::thread::Builder::new()
            .name("update-check".into())
            .spawn(move || {
                let found = update::check().ok().flatten().map(|r| r.version);
                let _ = tx.send(Job::UpdateChecked(found));
                waker.wake();
            });
        if let Err(e) = spawned {
            tracing::warn!("could not start the update check: {e}");
        }
    }

    pub(super) fn on_update_checked(&mut self, version: Option<String>) {
        if !self.settings.updates.check {
            return;
        }
        if version != self.update_available {
            self.update_available = version;
            self.dirty = true;
        }
    }
}
