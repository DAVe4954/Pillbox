//! The two things the Settings window does over the network or to another program: looking for
//! a newer Pillbox (and installing it on a click), and connecting Claude Code. Both run on a
//! worker thread; their results are picked up each frame.

use std::sync::mpsc::{self, Receiver};

use eframe::egui::{self, Align2, Color32, Pos2, RichText, Sense, Ui, vec2};
use pillbox_core::update::Release;

use super::{Page, SettingsApp, kit::*};
use crate::{agents, platform::system, tabs::CONNECT_STEPS, update};

/// Where the update stands.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) enum UpdateState {
    /// Not looked yet (or looking is off).
    #[default]
    Unknown,
    Checking,
    UpToDate,
    Available(Release),
    /// The check failed: why.
    CheckFailed(String),
    /// "Update now" was clicked: downloading this version.
    Downloading(String),
    /// The installer runs; Pillbox and this window close and Pillbox comes back updated.
    Started(String),
    InstallFailed(Release, String),
}

enum Msg {
    Checked(Result<Option<Release>, String>),
    Installed(Release, Result<(), String>),
    Connected(Result<(), String>),
}

#[derive(Default)]
pub(super) struct Online {
    pub update: UpdateState,
    /// The first look (when the window opens) was started.
    asked: bool,
    claude_hooked: Option<bool>,
    connecting: bool,
    connect_error: Option<String>,
    rx: Option<(mpsc::Sender<Msg>, Receiver<Msg>)>,
}

impl Online {
    fn sender(&mut self) -> mpsc::Sender<Msg> {
        self.rx.get_or_insert_with(mpsc::channel).0.clone()
    }
}

/// Run `work` on a worker thread and wake the window when it is done.
fn spawn(
    ctx: &egui::Context,
    tx: mpsc::Sender<Msg>,
    name: &str,
    work: impl FnOnce() -> Msg + Send + 'static,
) {
    let ctx = ctx.clone();
    let spawned = std::thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            let _ = tx.send(work());
            ctx.request_repaint();
        });
    if let Err(e) = spawned {
        tracing::warn!("could not start {name}: {e}");
    }
}

impl SettingsApp {
    /// Each frame: the first look for an update when the window opens, and finished work.
    pub(super) fn poll_online(&mut self, ctx: &egui::Context) {
        if self.persist && !self.online.asked && self.draft.updates.check {
            self.online.asked = true;
            self.check_update(ctx);
        }
        let Some((_, rx)) = &self.online.rx else {
            return;
        };
        let msgs: Vec<Msg> = rx.try_iter().collect();
        for msg in msgs {
            match msg {
                Msg::Checked(Ok(Some(r))) => self.online.update = UpdateState::Available(r),
                Msg::Checked(Ok(None)) => self.online.update = UpdateState::UpToDate,
                Msg::Checked(Err(why)) => self.online.update = UpdateState::CheckFailed(why),
                Msg::Installed(r, Ok(())) => self.online.update = UpdateState::Started(r.version),
                Msg::Installed(r, Err(why)) => {
                    self.online.update = UpdateState::InstallFailed(r, why);
                }
                Msg::Connected(result) => {
                    self.online.connecting = false;
                    match result {
                        Ok(()) => {
                            self.online.claude_hooked = Some(agents::claude_connected());
                            self.online.connect_error = None;
                            self.say("Claude Code connected", true);
                        }
                        Err(why) => self.online.connect_error = Some(why),
                    }
                }
            }
        }
    }

    fn check_update(&mut self, ctx: &egui::Context) {
        if matches!(
            self.online.update,
            UpdateState::Checking | UpdateState::Downloading(_) | UpdateState::Started(_)
        ) {
            return;
        }
        self.online.update = UpdateState::Checking;
        let tx = self.online.sender();
        spawn(ctx, tx, "update-check", || Msg::Checked(update::check()));
    }

    fn install_update(&mut self, ctx: &egui::Context, release: Release) {
        self.online.update = UpdateState::Downloading(release.version.clone());
        let tx = self.online.sender();
        spawn(ctx, tx, "update-install", move || {
            let result = update::install(&release);
            Msg::Installed(release, result)
        });
    }

    fn connect_claude(&mut self, ctx: &egui::Context) {
        if self.online.connecting {
            return;
        }
        self.online.connecting = true;
        self.online.connect_error = None;
        let tx = self.online.sender();
        spawn(ctx, tx, "connect-claude", || {
            Msg::Connected(agents::connect_claude())
        });
    }

    /// The update notice at the foot of the sidebar: a small accent pill that opens About.
    pub(super) fn sidebar_update(&mut self, ui: &mut Ui) {
        let UpdateState::Available(r) = &self.online.update else {
            return;
        };
        let text = format!("Update to {}", r.version);
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
        let accent = accent(ui);
        let fill = if resp.hovered() {
            accent.gamma_multiply(0.42)
        } else {
            accent.gamma_multiply(0.28)
        };
        ui.painter().rect_filled(rect, 9.0, fill);
        ui.painter()
            .circle_filled(Pos2::new(rect.left() + 16.0, rect.center().y), 4.0, accent);
        ui.painter().text(
            Pos2::new(rect.left() + 28.0, rect.center().y),
            Align2::LEFT_CENTER,
            text,
            semibold(13.0),
            TEXT,
        );
        if resp
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("A new version of Pillbox is out. Open About to install it")
            .clicked()
        {
            self.page = Page::About;
            self.query.clear();
        }
        ui.add_space(10.0);
    }

    /// About > Updates: the switch, where things stand, and the buttons.
    pub(super) fn updates_section(&mut self, ui: &mut Ui, q: &str) {
        let page = Page::About.title();
        let ctx = ui.ctx().clone();
        let state = self.online.update.clone();
        let check = &mut self.draft.updates.check;
        let mut want_check = false;
        let mut want_install = None;
        let mut open_page = None;
        let acc = accent(ui);
        let mut s = Section::new(ui, "Updates", page, q);
        let (sub, color) = match &state {
            UpdateState::Unknown => ("Not looked yet".to_string(), SUB),
            UpdateState::Checking => ("Looking on GitHub…".to_string(), SUB),
            UpdateState::UpToDate => (
                format!(
                    "You have the newest version ({})",
                    env!("CARGO_PKG_VERSION")
                ),
                GOOD,
            ),
            UpdateState::Available(r) => (
                format!(
                    "Version {} is out (you have {})",
                    r.version,
                    env!("CARGO_PKG_VERSION")
                ),
                acc,
            ),
            UpdateState::CheckFailed(why) => (format!("Could not look: {why}"), BAD),
            UpdateState::Downloading(v) => (format!("Downloading {v}…"), SUB),
            UpdateState::Started(v) => (
                format!("Installing {v}. Pillbox closes and comes back in a moment"),
                GOOD,
            ),
            UpdateState::InstallFailed(_, why) => (format!("The update failed: {why}"), BAD),
        };
        s.row(
            icon::REFRESH,
            "Pillbox updates",
            &sub,
            "update upgrade new version download install github",
            |ui| match &state {
                UpdateState::Available(r) | UpdateState::InstallFailed(r, _) => {
                    if accent_button(ui, "Update now").clicked() {
                        want_install = Some(r.clone());
                    }
                    if button(ui, "", "What's new").clicked() {
                        open_page = Some(r.page.clone());
                    }
                }
                UpdateState::Checking | UpdateState::Downloading(_) | UpdateState::Started(_) => {
                    ui.add(egui::Spinner::new().color(color));
                }
                _ => {
                    if button(ui, icon::REFRESH, "Check now").clicked() {
                        want_check = true;
                    }
                }
            },
        );
        s.row(
            icon::CLOUD,
            "Look for updates",
            "When Settings opens and once a day; asks GitHub for the newest version number only",
            "auto automatic check daily",
            |ui| {
                toggle(ui, check);
            },
        );
        s.end();
        if want_check {
            self.check_update(&ctx);
        }
        if let Some(r) = want_install {
            self.install_update(&ctx, r);
        }
        if let Some(url) = open_page
            && let Err(e) = system::open_path(&url, "")
        {
            self.say(format!("{e:#}"), false);
        }
    }

    /// Agents > Connect Claude Code: the steps, whether it is connected, and the button.
    pub(super) fn connect_section(&mut self, ui: &mut Ui, q: &str) {
        let page = Page::Agents.title();
        let ctx = ui.ctx().clone();
        let hooked = *self
            .online
            .claude_hooked
            .get_or_insert_with(agents::claude_connected);
        let connecting = self.online.connecting;
        let error = self.online.connect_error.clone();
        let mut want_connect = false;
        let mut s = Section::new(ui, "Connect Claude Code", page, q);
        s.block(
            icon::ROBOT,
            "See Claude Code on the Activity tab",
            if hooked {
                "Connected. New Claude Code chats show up on the Activity tab"
            } else {
                "Not connected yet. Three steps:"
            },
            "claude code connect hooks setup guide how activity",
            |ui| {
                if !hooked {
                    for (i, step) in CONNECT_STEPS.iter().enumerate() {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(format!("{}.", i + 1))
                                    .font(semibold(13.0))
                                    .color(accent(ui)),
                            );
                            ui.label(RichText::new(*step).font(regular(13.0)).color(TEXT));
                        });
                    }
                    ui.add_space(4.0);
                }
                ui.horizontal(|ui| {
                    let label = match (connecting, hooked) {
                        (true, _) => "Connecting…",
                        (false, true) => "Connect again",
                        (false, false) => "Connect Claude Code",
                    };
                    let clicked = if hooked {
                        button_enabled(ui, icon::REFRESH, label, !connecting).clicked()
                    } else {
                        accent_button(ui, label).clicked()
                    };
                    if clicked && !connecting {
                        want_connect = true;
                    }
                    if let Some(why) = &error {
                        ui.label(RichText::new(why).font(regular(12.5)).color(BAD));
                    }
                });
                note(
                    ui,
                    "This adds Pillbox to C:\\Users\\<you>\\.claude\\settings.json (a backup is made next to it). Chats that were already open need a restart.",
                );
            },
        );
        s.end();
        if want_connect {
            self.connect_claude(&ctx);
        }
    }
}

/// A filled button in the accent colour, for the one thing a section is for.
fn accent_button(ui: &mut Ui, label: &str) -> egui::Response {
    let font = semibold(13.0);
    let w = text_width(ui, label, &font) + 28.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 32.0), Sense::click());
    let base = accent(ui);
    let fill = if resp.hovered() {
        base.gamma_multiply(1.15)
    } else {
        base
    };
    ui.painter().rect_filled(rect, 8.0, fill);
    // Dark text on a light accent, white on the rest.
    let [r, g, b, _] = base.to_array();
    let light = 0.299 * f32::from(r) + 0.587 * f32::from(g) + 0.114 * f32::from(b) > 165.0;
    let ink = if light {
        Color32::from_rgb(0x14, 0x14, 0x18)
    } else {
        Color32::WHITE
    };
    ui.painter()
        .text(rect.center(), Align2::CENTER_CENTER, label, font, ink);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}
