//! The Settings window (`pillbox.exe --settings`, its own process): a sidebar of pages, each a
//! column of cards with one setting per row. Changes apply at once: the window writes
//! `settings.json` a moment after the last change (text when its box is left or Enter is
//! pressed), and the running Pillbox notices the file and applies it.

mod kit;
mod online;
mod pages;
mod preview;

use std::{
    sync::mpsc,
    time::{Duration, Instant, SystemTime},
};

use anyhow::{Result, anyhow};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, Margin, Pos2, Rect, RichText, Sense, Stroke, StrokeKind,
    vec2,
};
use kit::*;
use pillbox_core::{face::Place, settings::Settings};

use crate::{
    platform::{
        foreground, media, settings_window,
        system::{self, Monitor},
    },
    store,
};

/// The window title; also how the frame helper finds the window.
pub const TITLE: &str = "Pillbox Settings";
/// A change is written this long after the last edit (a slider being dragged writes once).
const SAVE_AFTER: Duration = Duration::from_millis(300);
/// How often the window looks for changes Pillbox made to the file.
const DISK_CHECK: Duration = Duration::from_secs(1);
/// The content column: its left edge in the content panel, and its widest.
const CONTENT_X: f32 = 48.0;
const CONTENT_MAX: f32 = 720.0;
/// How long a page takes to fade in, seconds.
const PAGE_IN: f32 = 0.22;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    General,
    ClosedPill,
    Appearance,
    Music,
    Widgets,
    Clipboard,
    Notifications,
    Games,
    Agents,
    Shortcuts,
    About,
}

/// The sidebar's groups: a quiet label over each run of pages.
const GROUPS: [(&str, &[Page]); 3] = [
    (
        "Pillbox",
        &[Page::General, Page::ClosedPill, Page::Appearance],
    ),
    (
        "Tabs",
        &[
            Page::Music,
            Page::Widgets,
            Page::Clipboard,
            Page::Notifications,
        ],
    ),
    (
        "More",
        &[Page::Games, Page::Agents, Page::Shortcuts, Page::About],
    ),
];

impl Page {
    const ALL: [Page; 11] = [
        Page::General,
        Page::ClosedPill,
        Page::Appearance,
        Page::Music,
        Page::Widgets,
        Page::Clipboard,
        Page::Notifications,
        Page::Games,
        Page::Agents,
        Page::Shortcuts,
        Page::About,
    ];

    fn title(self) -> &'static str {
        match self {
            Page::General => "General",
            Page::ClosedPill => "Closed pill",
            Page::Appearance => "Appearance",
            Page::Music => "Music",
            Page::Widgets => "Home & widgets",
            Page::Clipboard => "Clipboard & Shelf",
            Page::Notifications => "Notifications & calls",
            Page::Games => "Games & Apps",
            Page::Agents => "Agents",
            Page::Shortcuts => "Shortcuts",
            Page::About => "About",
        }
    }

    /// One line under the page heading: what the page is for.
    fn blurb(self) -> &'static str {
        match self {
            Page::General => "Starting, where Pillbox sits, how big it is, hiding and opening",
            Page::ClosedPill => {
                "What the small pill shows: the clock, a song, a call and other notes"
            }
            Page::Appearance => "Colours, themes, fades and glass",
            Page::Music => "The song on the pill and the Music tab",
            Page::Widgets => "The Home tab's widgets, weather and the System window",
            Page::Clipboard => "Clipboard history, snippets, the file shelf and your phone",
            Page::Notifications => "Windows notifications, calls and the microphone, reminders",
            Page::Games => "What Pillbox does while you play, and rules for single apps",
            Page::Agents => "Claude Code, Codex and the Activity tab",
            Page::Shortcuts => "Keyboard shortcuts and the launcher",
            Page::About => "Version, your data, and resetting",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Page::General => icon::SETTINGS,
            Page::ClosedPill => icon::HOME,
            Page::Appearance => icon::PALETTE,
            Page::Music => icon::MUSIC,
            Page::Widgets => icon::TILES,
            Page::Clipboard => icon::PASTE,
            Page::Notifications => icon::BELL,
            Page::Games => icon::GAME,
            Page::Agents => icon::ROBOT,
            Page::Shortcuts => icon::KEYBOARD,
            Page::About => icon::INFO,
        }
    }
}

/// Text typed into the "add" boxes of the lists, kept between frames.
#[derive(Default)]
struct NewEntries {
    source: String,
    calls_ignore: String,
    clip_ignore: String,
    games_ignore: String,
    zone: String,
    site: String,
    currency: String,
    note_app: String,
    rule_exe: String,
}

/// The weather page's city search: one request at a time, on its own thread.
#[derive(Default)]
struct CitySearch {
    query: String,
    results: Vec<Place>,
    busy: Option<mpsc::Receiver<Result<Vec<Place>, String>>>,
    /// The last search's outcome when it found nothing or failed.
    message: Option<String>,
}

pub struct SettingsApp {
    /// What the window shows and edits.
    draft: Settings,
    /// The draft as it was when last written; the draft differs from it while edits wait.
    written: Settings,
    /// The draft one frame ago, to see when the last edit happened.
    last_draft: Settings,
    last_edit: Instant,
    /// The file's modification time after our own last write or read.
    disk_mtime: Option<SystemTime>,
    disk_checked: Instant,
    page: Page,
    query: String,
    /// The page (and whether it is a search) last drawn, and when it first was: it fades in.
    shown_view: Option<(Page, bool)>,
    view_since: Instant,
    /// A start scroll position from the developer aid, used on the first frame.
    dev_scroll: Option<f32>,
    /// Where the developer aid saves a picture of the window, then closes it.
    dev_shot: Option<std::path::PathBuf>,
    frames: u32,
    shot_asked: bool,
    started: Instant,
    status: Option<(String, bool, Instant)>,
    monitors: Vec<Monitor>,
    open_apps: Vec<String>,
    media_apps: Vec<String>,
    autostart: bool,
    /// Apps using the microphone (General > On the closed pill), and when that was read.
    mic_apps: Vec<String>,
    mic_read: Option<Instant>,
    new: NewEntries,
    city: CitySearch,
    confirm_reset: bool,
    show_timing: bool,
    /// Updates and connecting Claude Code (worker threads).
    online: online::Online,
    /// Windows 11 rounded corners and dark frame requested (retried until the window exists).
    framed: bool,
    /// Write to `settings.json` (false only in tests).
    persist: bool,
    /// How many times the draft was written (for tests).
    saves: u32,
}

/// Developer aid for checking pages without clicking: `PILLBOX_SETTINGS_PAGE=music` opens that
/// page (its title or the first word of it, any case) and `PILLBOX_SETTINGS_QUERY=…` fills the
/// search box. With either set, the window opens without taking the focus.
#[derive(Default)]
struct DevStart {
    page: Option<Page>,
    query: Option<String>,
    /// `PILLBOX_SETTINGS_SCROLL=600`: start the page scrolled down this far.
    scroll: Option<f32>,
    /// `PILLBOX_SETTINGS_SHOT=C:\…\page.png`: save a picture of the window there, then close.
    shot: Option<std::path::PathBuf>,
}

impl DevStart {
    fn any(&self) -> bool {
        self.page.is_some() || self.query.is_some() || self.scroll.is_some() || self.shot.is_some()
    }
}

fn dev_start() -> DevStart {
    let page = std::env::var("PILLBOX_SETTINGS_PAGE")
        .ok()
        .and_then(|want| {
            let want = want.trim().to_lowercase();
            Page::ALL.into_iter().find(|p| {
                let title = p.title().to_lowercase();
                title == want || title.split_whitespace().next() == Some(want.as_str())
            })
        });
    let query = std::env::var("PILLBOX_SETTINGS_QUERY")
        .ok()
        .filter(|q| !q.trim().is_empty());
    let scroll = std::env::var("PILLBOX_SETTINGS_SCROLL")
        .ok()
        .and_then(|s| s.trim().parse::<f32>().ok())
        .filter(|s| s.is_finite() && *s > 0.0);
    let shot = std::env::var_os("PILLBOX_SETTINGS_SHOT")
        .filter(|s| !s.is_empty())
        .map(std::path::PathBuf::from);
    DevStart {
        page,
        query,
        scroll,
        shot,
    }
}

fn disk_mtime() -> Option<SystemTime> {
    let path = store::path().ok()?;
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

impl SettingsApp {
    fn load() -> Self {
        let saved = store::load().unwrap_or_default();
        let dev = dev_start();
        let mut app = Self::with(saved, true);
        app.page = dev.page.unwrap_or(Page::General);
        app.query = dev.query.unwrap_or_default();
        app.dev_scroll = dev.scroll;
        app.dev_shot = dev.shot;
        app.monitors = system::monitors();
        app.open_apps = foreground::open_apps();
        app.media_apps = media::session_app_ids();
        app.autostart = system::autostart_enabled();
        app.disk_mtime = disk_mtime();
        app
    }

    /// The window state for `saved`, with nothing read from the PC. `persist` = false (tests)
    /// never touches `settings.json`: a save only marks the draft as written.
    fn with(saved: Settings, persist: bool) -> Self {
        Self {
            draft: saved.clone(),
            written: saved.clone(),
            last_draft: saved,
            last_edit: Instant::now(),
            disk_mtime: None,
            disk_checked: Instant::now(),
            page: Page::General,
            query: String::new(),
            shown_view: None,
            view_since: Instant::now(),
            dev_scroll: None,
            dev_shot: None,
            frames: 0,
            shot_asked: false,
            started: Instant::now(),
            status: None,
            monitors: Vec::new(),
            open_apps: Vec::new(),
            media_apps: Vec::new(),
            autostart: false,
            mic_apps: Vec::new(),
            mic_read: None,
            new: NewEntries::default(),
            city: CitySearch::default(),
            confirm_reset: false,
            show_timing: false,
            online: online::Online::default(),
            framed: false,
            persist,
            saves: 0,
        }
    }

    fn say(&mut self, text: impl Into<String>, ok: bool) {
        self.status = Some((text.into(), ok, Instant::now()));
    }

    /// Write the draft. The System window's on/off is the one setting Pillbox itself also
    /// writes (from its own ✕ and the tray): unless it was changed here, the file's current
    /// value is kept, so a stale draft never undoes it.
    fn save(&mut self) {
        self.saves += 1;
        if !self.persist {
            self.written = self.draft.clone();
            return;
        }
        let mut next = self.draft.clone();
        if self.draft.widgets.system_window == self.written.widgets.system_window
            && let Some(disk) = store::load()
        {
            next.widgets.system_window = disk.widgets.system_window;
            self.draft.widgets.system_window = disk.widgets.system_window;
        }
        let mut warnings = Vec::new();
        next.sanitize(&mut warnings);
        for w in &warnings {
            tracing::info!("settings: {w}");
        }
        match store::save(&next) {
            Ok(()) => {
                self.written = self.draft.clone();
                self.disk_mtime = disk_mtime();
                self.say("Saved", true);
            }
            Err(e) => {
                tracing::error!("saving settings: {e:#}");
                self.say(format!("Could not save: {e:#}"), false);
                // Try again after the next edit rather than every frame.
                self.written = self.draft.clone();
            }
        }
    }

    /// Pick up a change Pillbox (or a hand edit) made to the file. With no edits waiting,
    /// the draft becomes the file; with edits waiting, only the System window switch is taken
    /// (the edits are written over the rest a moment later).
    fn check_disk(&mut self) {
        if !self.persist || self.disk_checked.elapsed() < DISK_CHECK {
            return;
        }
        self.disk_checked = Instant::now();
        let mtime = disk_mtime();
        if mtime == self.disk_mtime {
            return;
        }
        self.disk_mtime = mtime;
        let Some(disk) = store::load() else { return };
        if self.draft == self.written {
            self.draft = disk.clone();
            self.written = disk.clone();
            self.last_draft = disk;
        } else if self.draft.widgets.system_window == self.written.widgets.system_window {
            self.draft.widgets.system_window = disk.widgets.system_window;
            self.written.widgets.system_window = disk.widgets.system_window;
        }
    }

    /// Write waiting edits once they have settled: no slider held, no text box being typed in.
    fn autosave(&mut self, ctx: &egui::Context) {
        if self.draft != self.last_draft {
            self.last_draft = self.draft.clone();
            self.last_edit = Instant::now();
        }
        if self.draft == self.written {
            return;
        }
        let typing = ctx.wants_keyboard_input();
        let holding = ctx.input(|i| i.pointer.any_down());
        if self.last_edit.elapsed() >= SAVE_AFTER && !typing && !holding {
            self.save();
        } else {
            ctx.request_repaint_after(SAVE_AFTER);
        }
    }

    /// The city search's answer, when it arrives.
    fn poll_city(&mut self) {
        let Some(rx) = &self.city.busy else { return };
        match rx.try_recv() {
            Ok(Ok(places)) => {
                self.city.message = places
                    .is_empty()
                    .then(|| "No place by that name".to_string());
                self.city.results = places;
                self.city.busy = None;
            }
            Ok(Err(e)) => {
                self.city.message = Some(e);
                self.city.results.clear();
                self.city.busy = None;
            }
            Err(mpsc::TryRecvError::Empty) => {}
            Err(mpsc::TryRecvError::Disconnected) => {
                self.city.message = Some("The search stopped".into());
                self.city.busy = None;
            }
        }
    }

    fn start_city_search(&mut self, ctx: &egui::Context) {
        let name = self.city.query.trim().to_string();
        if name.is_empty() || self.city.busy.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("city-search".into())
            .spawn(move || {
                let agent = ureq::AgentBuilder::new()
                    .timeout(Duration::from_secs(10))
                    .build();
                let result = agent
                    .get(&pillbox_core::face::geocode_url(&name))
                    .call()
                    .map_err(|e| format!("Search failed: {e}"))
                    .and_then(|r| r.into_string().map_err(|e| format!("Search failed: {e}")))
                    .map(|body| pillbox_core::face::parse_geocode(&body));
                let _ = tx.send(result);
                ctx.request_repaint();
            });
        match spawned {
            Ok(_) => {
                self.city.busy = Some(rx);
                self.city.message = None;
            }
            Err(e) => self.city.message = Some(format!("Search failed: {e}")),
        }
    }

    fn close(&mut self, ctx: &egui::Context) {
        if self.draft != self.written {
            self.save();
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    // ---- chrome -------------------------------------------------------------------------------

    fn sidebar(&mut self, ui: &mut egui::Ui) {
        // The top of the sidebar moves the window, like a title bar.
        let (head, drag) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::drag());
        if drag.drag_started() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        // The mark: a small black pill with an accent dot, like Pillbox resting on a screen.
        let pill = Rect::from_min_size(
            Pos2::new(head.left() + 8.0, head.center().y - 6.0),
            vec2(30.0, 12.0),
        );
        ui.painter().rect_filled(pill, 6.0, Color32::BLACK);
        ui.painter().rect_stroke(
            pill,
            6.0,
            Stroke::new(1.0_f32, Color32::from_rgb(0x4A, 0x4A, 0x45)),
            StrokeKind::Outside,
        );
        ui.painter().circle_filled(
            Pos2::new(pill.right() - 6.0, pill.center().y),
            2.2,
            accent(ui),
        );
        let name = ui.painter().text(
            Pos2::new(pill.right() + 12.0, head.center().y),
            Align2::LEFT_CENTER,
            "Pillbox",
            display(18.0),
            TEXT,
        );
        // The version, quietly beside the name (the foot of the sidebar is left to the pages).
        ui.painter().text(
            Pos2::new(name.right() + 8.0, name.bottom() - 2.0),
            Align2::LEFT_BOTTOM,
            env!("CARGO_PKG_VERSION"),
            display(12.5),
            FAINT,
        );
        ui.add_space(12.0);

        // Search: a sunk box holding the icon, a frameless text box and a clear button. It
        // takes a thin accent edge while typing.
        let search_id = egui::Id::new("settings-search");
        let typing = ui.ctx().memory(|m| m.has_focus(search_id));
        egui::Frame::new()
            .fill(FIELD)
            .stroke(Stroke::new(
                1.0_f32,
                if typing {
                    accent(ui).gamma_multiply(0.8)
                } else {
                    CARD_EDGE
                },
            ))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::symmetric(10, 3))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.label(RichText::new(icon::SEARCH).font(icon_font(13.0)).color(SUB));
                    // The clear button (28) and the gap before it (6), with a little room.
                    let clear_w = if self.query.is_empty() { 0.0 } else { 36.0 };
                    ui.add(
                        egui::TextEdit::singleline(&mut self.query)
                            .id(search_id)
                            .hint_text(RichText::new("Search settings").color(FAINT))
                            .font(regular(13.5))
                            .frame(false)
                            .margin(Margin::symmetric(0, 6))
                            .desired_width(ui.available_width() - clear_w),
                    );
                    if !self.query.is_empty()
                        && icon_button(ui, icon::CANCEL, "Clear the search").clicked()
                    {
                        self.query.clear();
                    }
                });
            });
        ui.add_space(10.0);
        // A newer version is out: the notice sits right under the search box.
        self.sidebar_update(ui);

        // The pages scroll on their own when the window is too short for all of them.
        egui::ScrollArea::vertical()
            .id_salt("nav")
            .auto_shrink([false, false])
            .show(ui, |ui| self.nav(ui));
    }

    /// The sidebar's pages, in their groups.
    fn nav(&mut self, ui: &mut egui::Ui) {
        let searching = !self.query.trim().is_empty();
        // The selection plate is drawn under the items once their places are known, and
        // glides from the old page to the new one (measured from the list's top, so scrolling
        // the list moves it at once).
        let origin = ui.min_rect().top();
        let plate = ui.painter().add(egui::Shape::Noop);
        let mut chosen: Option<Rect> = None;
        for (gi, (group, pages)) in GROUPS.iter().enumerate() {
            ui.add_space(if gi == 0 { 2.0 } else { 12.0 });
            let (label, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
            ui.painter().text(
                Pos2::new(label.left() + 12.0, label.center().y),
                Align2::LEFT_CENTER,
                *group,
                display(12.5),
                FAINT,
            );
            ui.add_space(2.0);
            for &page in *pages {
                let selected = page == self.page && !searching;
                let (rect, resp) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
                if selected {
                    chosen = Some(rect);
                }
                let hover = ease_bool(ui, resp.id.with("hover"), resp.hovered() && !selected);
                if hover > 0.0 {
                    ui.painter()
                        .rect_filled(rect, 10.0, HOVER.gamma_multiply(0.8 * hover));
                }
                let (glyph_color, text_color) = if selected {
                    (accent(ui), TEXT)
                } else {
                    (
                        lerp_color(FAINT, SUB, hover),
                        lerp_color(Color32::from_rgb(0xC2, 0xC0, 0xB9), TEXT, hover),
                    )
                };
                ui.painter().text(
                    Pos2::new(rect.left() + 21.0, rect.center().y),
                    Align2::CENTER_CENTER,
                    page.icon(),
                    icon_font(14.5),
                    glyph_color,
                );
                ui.painter().text(
                    Pos2::new(rect.left() + 42.0, rect.center().y),
                    Align2::LEFT_CENTER,
                    page.title(),
                    regular(14.0),
                    text_color,
                );
                if resp
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    self.page = page;
                    self.query.clear();
                }
                ui.add_space(1.0);
            }
        }
        if let Some(rect) = chosen {
            let id = egui::Id::new("nav-plate");
            let top = origin + glide(ui, id, rect.top() - origin);
            let r = Rect::from_min_size(Pos2::new(rect.left(), top), rect.size());
            ui.painter().set(
                plate,
                egui::Shape::rect_filled(r, 10.0, Color32::from_rgb(0x22, 0x22, 0x20)),
            );
        }
    }

    /// The page heading with the window buttons; the empty part moves the window.
    fn header(&mut self, ui: &mut egui::Ui, title: &str) {
        let (bar, drag) = ui.allocate_exact_size(vec2(ui.available_width(), 92.0), Sense::drag());
        if drag.drag_started() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        let title_y = bar.bottom() - 22.0;
        ui.painter().text(
            Pos2::new(bar.left() + CONTENT_X, title_y),
            Align2::LEFT_CENTER,
            title,
            display(30.0),
            TEXT,
        );
        // Saved / error note: a small quiet chip at the right, fading after a few seconds.
        if let Some((text, ok, at)) = &self.status {
            let age = at.elapsed().as_secs_f32();
            if age < 3.0 {
                let fade = (3.0 - age).min(1.0) * (age / 0.15).min(1.0);
                let color = if *ok { GOOD } else { BAD };
                let glyph = if *ok { icon::CHECK } else { icon::WARNING };
                let galley = ui.painter().layout_no_wrap(
                    text.clone(),
                    regular(12.5),
                    color.gamma_multiply(fade),
                );
                let right = (bar.left() + CONTENT_X + CONTENT_MAX).min(bar.right() - 36.0);
                let chip = Rect::from_min_max(
                    Pos2::new(right - galley.size().x - 34.0, title_y - 13.0),
                    Pos2::new(right, title_y + 13.0),
                );
                ui.painter()
                    .rect_filled(chip, 13.0, color.gamma_multiply(0.10 * fade));
                ui.painter().text(
                    Pos2::new(chip.left() + 15.0, chip.center().y),
                    Align2::CENTER_CENTER,
                    glyph,
                    icon_font(10.5),
                    color.gamma_multiply(fade),
                );
                ui.painter().galley(
                    Pos2::new(chip.left() + 26.0, chip.center().y - galley.size().y / 2.0),
                    galley,
                    color,
                );
                ui.ctx().request_repaint_after(Duration::from_millis(30));
            }
        }
        // Minimise and close: bare glyphs until the pointer comes near.
        let size = vec2(40.0, 30.0);
        let close_rect = Rect::from_min_size(Pos2::new(bar.right() - 50.0, bar.top() + 10.0), size);
        let min_rect = close_rect.translate(vec2(-42.0, 0.0));
        for (rect, glyph, is_close) in [
            (min_rect, icon::MINIMIZE, false),
            (close_rect, icon::CLOSE, true),
        ] {
            let resp = ui.interact(rect, egui::Id::new(("chrome", is_close)), Sense::click());
            let hover = ease_bool(ui, resp.id.with("hover"), resp.hovered());
            if hover > 0.0 {
                let fill = if is_close {
                    Color32::from_rgb(0xC4, 0x2B, 0x1C)
                } else {
                    HOVER
                };
                ui.painter()
                    .rect_filled(rect, 8.0, fill.gamma_multiply(hover));
            }
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                glyph,
                icon_font(10.5),
                lerp_color(FAINT, TEXT, hover),
            );
            if resp.clicked() {
                if is_close {
                    self.close(ui.ctx());
                } else {
                    ui.ctx()
                        .send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                }
            }
        }
    }

    fn content(&mut self, ui: &mut egui::Ui) {
        let query = self.query.trim().to_lowercase();
        let title = if query.is_empty() {
            self.page.title().to_string()
        } else {
            "Search".to_string()
        };
        // A new page (or a search) fades in and rises the last few pixels into place.
        let view = (self.page, query.is_empty());
        if self.shown_view != Some(view) {
            self.shown_view = Some(view);
            self.view_since = Instant::now();
        }
        let arrive = if self.persist {
            let t = (self.view_since.elapsed().as_secs_f32() / PAGE_IN).min(1.0);
            if t < 1.0 {
                ui.ctx().request_repaint();
            }
            1.0 - (1.0 - t).powi(3)
        } else {
            1.0
        };
        self.header(ui, &title);
        let mut scroll = egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .id_salt(("page", view.0 as usize, view.1));
        if let Some(y) = self.dev_scroll.take() {
            scroll = scroll.vertical_scroll_offset(y);
        }
        scroll.show(ui, |ui| {
            ui.set_opacity(arrive);
            egui::Frame::new()
                .inner_margin(Margin {
                    left: CONTENT_X as i8,
                    right: 36,
                    top: 0,
                    bottom: 48,
                })
                .show(ui, |ui| {
                    ui.add_space((1.0 - arrive) * 8.0);
                    // A reading column: at most `CONTENT_MAX` wide, narrower with the window.
                    ui.set_max_width(ui.available_width().min(CONTENT_MAX));
                    if query.is_empty() {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(self.page.blurb())
                                    .font(regular(14.0))
                                    .color(SUB),
                            )
                            .wrap(),
                        );
                        ui.add_space(4.0);
                        self.show_page(ui, self.page, "");
                    } else {
                        let before = ui.min_rect().height();
                        for page in Page::ALL {
                            self.show_page(ui, page, &query);
                        }
                        if (ui.min_rect().height() - before).abs() < 1.0 {
                            ui.add_space(40.0);
                            ui.vertical_centered(|ui| {
                                ui.label(
                                    RichText::new("No settings match your search")
                                        .font(regular(14.0))
                                        .color(SUB),
                                );
                            });
                        }
                    }
                });
        });
    }
}

impl eframe::App for SettingsApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.07, 0.07, 0.067, 1.0]
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if !self.framed {
            self.framed = settings_window::style(TITLE);
            if !self.framed {
                ctx.request_repaint_after(Duration::from_millis(50));
            }
        }
        self.frame(ctx);
    }
}

impl SettingsApp {
    /// One frame of the window: everything but the native frame styling, so a test can drive it
    /// headless.
    fn frame(&mut self, ctx: &egui::Context) {
        // Pillbox's accent colours the window too.
        let accent = pillbox_core::theme::parse_hex(&self.draft.appearance.accent)
            .map(|c| {
                Color32::from_rgb(
                    (c.r * 255.0).round() as u8,
                    (c.g * 255.0).round() as u8,
                    (c.b * 255.0).round() as u8,
                )
            })
            .unwrap_or(Color32::from_rgb(0x7C, 0x5C, 0xFF));
        ctx.style_mut(|s| s.visuals.selection.bg_fill = accent);

        self.check_disk();
        self.poll_city();
        self.poll_online(ctx);
        if ctx.input(|i| i.viewport().close_requested()) && self.draft != self.written {
            self.save();
        }

        egui::SidePanel::left("nav")
            .exact_width(228.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(SIDEBAR).inner_margin(Margin {
                left: 14,
                right: 14,
                top: 14,
                bottom: 14,
            }))
            .show(ctx, |ui| self.sidebar(ui));
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(CONTENT)
                    .inner_margin(Margin::same(0)),
            )
            .show(ctx, |ui| self.content(ui));

        self.autosave(ctx);
        self.dev_screenshot(ctx);
        ctx.request_repaint_after(DISK_CHECK);
    }
    /// The `PILLBOX_SETTINGS_SHOT` developer aid: once the window has settled (fonts loaded,
    /// layout done), ask egui for a picture of it, save it as PNG and close.
    fn dev_screenshot(&mut self, ctx: &egui::Context) {
        let Some(path) = self.dev_shot.clone() else {
            return;
        };
        self.frames += 1;
        // `PILLBOX_SETTINGS_SHOT_DELAY` (ms) waits longer, e.g. for posted test clicks.
        let delay = std::env::var("PILLBOX_SETTINGS_SHOT_DELAY")
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .unwrap_or(0);
        if self.frames >= 15
            && !self.shot_asked
            && self.started.elapsed() >= Duration::from_millis(delay)
        {
            self.shot_asked = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::new(())));
        }
        let image = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(image) = image {
            let [w, h] = image.size;
            let mut pixels = Vec::with_capacity(w * h * 4);
            for c in &image.pixels {
                pixels.extend_from_slice(&[c.b(), c.g(), c.r(), 255]);
            }
            let bgra = pillbox_core::image::Bgra {
                width: w as u32,
                height: h as u32,
                pixels,
            };
            match bgra.to_png() {
                Ok(png) => {
                    if let Err(e) = std::fs::write(&path, png) {
                        tracing::warn!("settings screenshot: {e}");
                    }
                }
                Err(e) => tracing::warn!("settings screenshot: {e}"),
            }
            self.dev_shot = None;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        ctx.request_repaint();
    }
}

/// The dark style every control starts from (the custom controls in `kit` draw themselves).
fn style(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = CONTENT;
    // Menus and pop-ups float one step above the surfaces, with a soft hairline and shadow.
    visuals.window_fill = Color32::from_rgb(0x24, 0x24, 0x21);
    visuals.window_stroke = Stroke::new(1.0_f32, Color32::from_rgb(0x36, 0x36, 0x32));
    visuals.window_corner_radius = CornerRadius::same(12);
    visuals.menu_corner_radius = CornerRadius::same(12);
    visuals.window_shadow = egui::Shadow {
        offset: [0, 8],
        blur: 24,
        spread: 0,
        color: Color32::from_black_alpha(90),
    };
    visuals.popup_shadow = visuals.window_shadow;
    visuals.extreme_bg_color = FIELD;
    visuals.faint_bg_color = CARD;
    visuals.override_text_color = Some(TEXT);
    visuals.selection.bg_fill = Color32::from_rgb(0x7C, 0x5C, 0xFF);
    visuals.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.hyperlink_color = Color32::from_rgb(0xC9, 0xB8, 0x8E);
    visuals.text_cursor.stroke = Stroke::new(1.5_f32, TEXT);
    let radius = CornerRadius::same(9);
    for (w, fill, edge) in [
        (&mut visuals.widgets.noninteractive, CARD, CARD_EDGE),
        (
            &mut visuals.widgets.inactive,
            TILE,
            Color32::from_rgb(0x38, 0x38, 0x34),
        ),
        (
            &mut visuals.widgets.hovered,
            Color32::from_rgb(0x34, 0x34, 0x30),
            Color32::from_rgb(0x48, 0x48, 0x43),
        ),
        (
            &mut visuals.widgets.active,
            Color32::from_rgb(0x3A, 0x3A, 0x36),
            Color32::from_rgb(0x52, 0x52, 0x4C),
        ),
        (
            &mut visuals.widgets.open,
            Color32::from_rgb(0x30, 0x30, 0x2C),
            Color32::from_rgb(0x48, 0x48, 0x43),
        ),
    ] {
        w.corner_radius = radius;
        w.bg_fill = fill;
        w.weak_bg_fill = fill;
        w.bg_stroke = Stroke::new(1.0_f32, edge);
        w.expansion = 0.0;
    }
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, TEXT);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, TEXT);
    ctx.set_visuals(visuals);
    ctx.style_mut(|s| {
        s.spacing.item_spacing = vec2(8.0, 6.0);
        s.spacing.button_padding = vec2(12.0, 6.0);
        s.spacing.interact_size.y = 32.0;
        s.spacing.combo_height = 320.0;
        s.spacing.menu_margin = Margin::same(6);
        s.spacing.scroll = egui::style::ScrollStyle::thin();
        s.interaction.selectable_labels = false;
        // Names of icon buttons show after the pointer rests half a second, as on the card.
        s.interaction.tooltip_delay = 0.5;
        // egui's own transitions (menus opening, collapsing) at the same calm pace as ours.
        s.animation_time = EASE_TIME;
    });
}

/// The app icon for the window's taskbar button and Alt+Tab entry. Set on the window itself,
/// so it shows even when Windows has not read the exe's icon resource.
fn window_icon() -> egui::IconData {
    const SIZE: u32 = 64;
    egui::IconData {
        rgba: pillbox_core::appicon::render(SIZE),
        width: SIZE,
        height: SIZE,
    }
}

pub fn run() -> Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(TITLE)
            .with_inner_size([940.0, 680.0])
            .with_min_inner_size([760.0, 480.0])
            .with_icon(window_icon())
            .with_decorations(false)
            .with_resizable(true)
            .with_active(!dev_start().any()),
        ..Default::default()
    };
    eframe::run_native(
        TITLE,
        options,
        Box::new(|cc| {
            install_fonts(&cc.egui_ctx);
            style(&cc.egui_ctx);
            Ok(Box::new(SettingsApp::load()))
        }),
    )
    .map_err(|e| anyhow!("{e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Event, Modifiers, PointerButton, RawInput, Shape};

    /// Where `text` was drawn and every filled rectangle, from one frame's shapes.
    fn find(shapes: &[egui::epaint::ClippedShape], text: &str) -> (Option<Pos2>, Vec<Rect>) {
        fn walk(shape: &Shape, text: &str, at: &mut Option<Pos2>, rects: &mut Vec<Rect>) {
            match shape {
                Shape::Vec(list) => list.iter().for_each(|s| walk(s, text, at, rects)),
                Shape::Text(t) if t.galley.text() == text => *at = Some(t.pos),
                Shape::Rect(r) => rects.push(r.rect),
                _ => {}
            }
        }
        let (mut at, mut rects) = (None, Vec::new());
        for c in shapes {
            walk(&c.shape, text, &mut at, &mut rects);
        }
        (at, rects)
    }

    fn input(events: Vec<Event>) -> RawInput {
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(940.0, 680.0))),
            events,
            ..Default::default()
        }
    }

    fn button(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::default(),
        }
    }

    #[test]
    fn a_click_flips_a_toggle_and_the_change_is_written_once_settled() {
        let ctx = egui::Context::default();
        install_fonts(&ctx);
        style(&ctx);
        let mut app = SettingsApp::with(Settings::default(), false);
        app.page = Page::Music;
        assert!(app.draft.music.pill_colors);
        // Lay the page out (twice: the first pass of a new window only measures).
        let _ = ctx.run(input(vec![]), |ctx| app.frame(ctx));
        let out = ctx.run(input(vec![]), |ctx| app.frame(ctx));
        let (title, rects) = find(&out.shapes, "Album colours on the pill");
        let title = match title {
            Some(t) => t,
            None => panic!("the row is drawn"),
        };
        // The row's switch: its track on the same row, right of the title.
        let switch = rects
            .iter()
            .filter(|r| (r.width() - TOGGLE_W).abs() < 0.5 && (r.height() - TOGGLE_H).abs() < 0.5)
            .min_by(|a, b| {
                (a.center().y - title.y - 10.0)
                    .abs()
                    .total_cmp(&(b.center().y - title.y - 10.0).abs())
            })
            .copied();
        let switch = match switch {
            Some(s) => s,
            None => panic!("the switch is drawn"),
        };
        assert!(
            switch.center().x > title.x + 200.0,
            "on the right: {switch:?}"
        );
        // Press and release on it.
        let at = switch.center();
        let _ = ctx.run(
            input(vec![Event::PointerMoved(at), button(at, true)]),
            |ctx| app.frame(ctx),
        );
        let _ = ctx.run(input(vec![button(at, false)]), |ctx| app.frame(ctx));
        assert!(!app.draft.music.pill_colors, "the click turned it off");
        // Not written at once (a slider being dragged must not write on every frame)...
        assert_eq!(app.saves, 0);
        // ...but once the edit has settled.
        std::thread::sleep(SAVE_AFTER + Duration::from_millis(50));
        let _ = ctx.run(
            input(vec![Event::PointerMoved(Pos2::new(600.0, 30.0))]),
            |ctx| app.frame(ctx),
        );
        assert_eq!(app.saves, 1);
        assert_eq!(app.written, app.draft);
        // Nothing more to write: no second save.
        let _ = ctx.run(input(vec![]), |ctx| app.frame(ctx));
        assert_eq!(app.saves, 1);
    }

    #[test]
    fn the_sidebar_groups_list_every_page_once_in_order() {
        let listed: Vec<Page> = GROUPS
            .iter()
            .flat_map(|(_, pages)| pages.iter().copied())
            .collect();
        assert_eq!(listed, Page::ALL.to_vec());
    }

    #[test]
    fn every_page_and_a_search_draw_without_trouble() {
        let ctx = egui::Context::default();
        install_fonts(&ctx);
        style(&ctx);
        let mut app = SettingsApp::with(Settings::default(), false);
        for page in Page::ALL {
            app.page = page;
            let _ = ctx.run(input(vec![]), |ctx| app.frame(ctx));
            let out = ctx.run(input(vec![]), |ctx| app.frame(ctx));
            let (heading, _) = find(&out.shapes, page.title());
            assert!(heading.is_some(), "{} has its heading", page.title());
        }
        app.query = "clock".into();
        let out = ctx.run(input(vec![]), |ctx| app.frame(ctx));
        assert!(find(&out.shapes, "Clock format").0.is_some());
        assert!(find(&out.shapes, "Clock colour").0.is_some());
        assert!(
            find(&out.shapes, "Synced lyrics").0.is_none(),
            "unrelated rows hidden"
        );
        // Drawing changes nothing by itself.
        assert_eq!(app.draft, Settings::default());
        assert_eq!(app.saves, 0);
    }
}
