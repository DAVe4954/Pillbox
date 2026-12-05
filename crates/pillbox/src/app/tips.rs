//! The names of the buttons that are only an icon (the tab icons, the bins, pins, the player's
//! buttons...): when the pointer rests on one for half a second, a small label with its name
//! fades in under it. A child module of `app`. Nothing runs while the pointer rests: one
//! one-shot timer per new button, then the label's short fade.

use super::{App, TIP_SPRING};
use crate::scene::Tip;

/// The label appears after the pointer has rested this long on a button.
pub(super) const TIMER_TIP: usize = 26;
const TIP_DELAY_MS: u32 = 500;

impl App {
    /// The named button under the pointer: the topmost hit there, if a name was drawn for it.
    fn tip_under_pointer(&self) -> Option<Tip> {
        if !self.open || self.scrub.is_some() || self.t.slider.is_some() {
            return None;
        }
        let (x, y) = self.t.pointer?;
        let top = self.hits.iter().rev().find(|h| h.contains(x, y))?;
        self.t
            .tips
            .iter()
            .rev()
            .find(|t| t.rect == top.rect)
            .copied()
    }

    /// After the pointer moved or a frame was drawn: start waiting for a new button, or let the
    /// label go when the pointer left its button.
    pub(super) fn update_tip(&mut self) {
        let under = self.tip_under_pointer();
        match (under, self.t.tip) {
            // Still the same button (its name may have changed: Play became Pause).
            (Some(now), Some(was)) if now.rect == was.rect => {
                if now.text != was.text {
                    self.t.tip = Some(now);
                    if self.t.tip_shown {
                        self.dirty = true;
                    }
                }
            }
            (None, None) => {}
            (under, _) => {
                if self.t.tip_shown {
                    self.dirty = true;
                }
                self.t.tip = under;
                self.t.tip_shown = false;
                self.springs[TIP_SPRING].target = 0.0;
                self.springs[TIP_SPRING].snap();
                if under.is_some() {
                    self.window.set_timer(TIMER_TIP, TIP_DELAY_MS);
                } else {
                    self.window.kill_timer(TIMER_TIP);
                }
            }
        }
    }

    /// The pointer rested long enough: fade the label in.
    pub(super) fn show_tip(&mut self) {
        self.window.kill_timer(TIMER_TIP);
        if self.t.tip.is_none()
            || self.tip_under_pointer().map(|t| t.rect) != self.t.tip.map(|t| t.rect)
        {
            return;
        }
        self.t.tip_shown = true;
        self.springs[TIP_SPRING].value = 0.0;
        self.springs[TIP_SPRING].velocity = 0.0;
        self.springs[TIP_SPRING].target = 1.0;
        self.start_animating();
        self.dirty = true;
    }

    /// A click: the label goes, and stays away until the pointer comes to another button.
    pub(super) fn hide_tip(&mut self) {
        self.window.kill_timer(TIMER_TIP);
        if self.t.tip_shown {
            self.t.tip_shown = false;
            self.springs[TIP_SPRING].target = 0.0;
            self.springs[TIP_SPRING].snap();
            self.dirty = true;
        }
    }

    /// Developer aids for checking hover looks without moving the real mouse:
    /// `PILLBOX_FAKE_POINTER=x,y` puts a pretend pointer at those window pixels when the card
    /// opens (rows light up, a resting pointer gets its button's name), and
    /// `PILLBOX_FAKE_CLEAR=clipboard|notifications` opens the "Delete all?" question, and
    /// `PILLBOX_FAKE_BT=list|rename` opens the Bluetooth list (see `fake_bt_list`).
    pub(super) fn fake_pointer(&mut self) {
        if let Ok(v) = std::env::var("PILLBOX_FAKE_POINTER")
            && let Some((x, y)) = v.split_once(',')
            && let (Ok(x), Ok(y)) = (x.trim().parse::<f32>(), y.trim().parse::<f32>())
        {
            self.t.pointer = Some((x, y));
            self.dirty = true;
        }
        self.fake_bt_list();
        self.t.confirm_clear = match std::env::var("PILLBOX_FAKE_CLEAR").as_deref() {
            Ok("clipboard") => Some(crate::scene::Tab::Clipboard),
            Ok("notifications") => Some(crate::scene::Tab::Notifications),
            _ => self.t.confirm_clear,
        };
    }

    /// The pointer left the card, the card closed or the list scrolled: forget the button.
    pub(super) fn clear_tip(&mut self) {
        self.hide_tip();
        self.t.tip = None;
    }
}
