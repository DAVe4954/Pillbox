//! The Notifications tab (M8): the toast notifications Windows holds, newest first. A child
//! module of `tabs`, so it shares its helpers. A click on a notification opens the app that
//! posted it; the bin on a hovered one deletes it, and "Delete all" (after a question) deletes
//! every one shown.

use pillbox_core::{
    cliphistory,
    notes::{self, Note},
    theme::Rgba,
};

use super::{Ctx, G_DELETE, Scroller, confirm_bar, icon_button, note, push_clipped, rounded};
use crate::{
    platform::gfx::{Align, Frame, ImageSlot},
    scene::{Action, Hit, Rect, label},
};

const ROW_H: f32 = 54.0;

/// An app's badge centred at `(x, y)`, `rad` pixels in radius: its icon on a light plate when
/// the icon has been loaded, else a coloured disc with the app's first letter.
pub fn badge(f: &mut Frame<'_>, (x, y): (f32, f32), rad: f32, app_id: &str, app: &str, alpha: f32) {
    let slot = ImageSlot::Thumb(notes::icon_key(app_id));
    if f.has_image(slot) {
        // The plate keeps dark or transparent logos readable on the dark Pillbox.
        f.fill_ellipse(x, y, rad, rad, Rgba::rgb(0xF2F2F2).fade(alpha));
        let r = rad * 0.78;
        f.fill_pill_image(slot, &rounded((x - r, y - r, x + r, y + r), r * 0.3), alpha);
        return;
    }
    f.fill_ellipse(
        x,
        y,
        rad,
        rad,
        Rgba::rgb(notes::badge_color(app_id)).fade(alpha),
    );
    f.text(
        &notes::badge_letter(app).to_string(),
        x - rad,
        y - rad,
        x + rad,
        y + rad,
        label(
            rad * 1.05,
            true,
            Rgba::rgb(0xFFFFFF).fade(alpha),
            Align::Center,
        ),
    );
}

pub fn notifications(
    f: &mut Frame<'_>,
    cx: &Ctx<'_>,
    (cl, ct, cr, cb): Rect,
    hits: &mut Vec<Hit>,
) -> f32 {
    let k = cx.k;
    let n = &cx.ui.notes;
    let list: Vec<&Note> = n.store.notes().collect();
    if list.is_empty() {
        let area = (cl - 6.0 * k, ct, cr + 6.0 * k, cb);
        note(f, cx, area, n.message.unwrap_or("No notifications."));
        return 0.0;
    }
    // The head: how many, and "Delete all" (which asks first).
    let head_h = 28.0 * k;
    if n.confirm_clear {
        confirm_bar(
            f,
            cx,
            (cl - 6.0 * k, ct, cr + 6.0 * k, ct + head_h),
            "Delete all? Also from Windows.",
            hits,
        );
    } else {
        let count = if list.len() == 1 {
            "1 notification".to_string()
        } else {
            format!("{} notifications", list.len())
        };
        f.text(
            &count,
            cl,
            ct,
            cr - 40.0 * k,
            ct + head_h,
            label(11.5 * k, true, cx.dim(), Align::Left),
        );
        icon_button(
            f,
            cx,
            (cr - 8.0 * k, ct + head_h / 2.0),
            28.0 * k,
            G_DELETE,
            cx.dim(),
            Action::NoteClear,
            hits,
        );
    }
    let area = (cl - 6.0 * k, ct + head_h + 6.0 * k, cr + 6.0 * k, cb);
    let (row_h, gap) = (ROW_H * k, 5.0 * k);
    let total = list.len() as f32 * (row_h + gap);
    let (sc, max) = Scroller::new(area.1, area.3, total, cx.ui.scroll);
    sc.clip(f, area.0, area.2, max, cx.k);
    for (i, item) in list.iter().enumerate() {
        let t = sc.y(i as f32 * (row_h + gap));
        if !sc.visible(t, t + row_h) {
            continue;
        }
        let rect = (area.0, t, area.2, t + row_h);
        push_clipped(&sc, hits, rect, Action::NoteOpen(item.id));
        let hovered = cx.hovered(rect) && sc.clip_hit(rect).is_some();
        row(f, cx, rect, item, n.now_ms, hovered);
        if hovered {
            // The same bin as on a clipboard copy, over the row (it wins the click).
            icon_button(
                f,
                cx,
                (rect.2 - 16.0 * k, (rect.1 + rect.3) / 2.0),
                26.0 * k,
                G_DELETE,
                cx.dim(),
                Action::NoteDelete(item.id),
                hits,
            );
        }
    }
    f.pop_fade_clip();
    max
}

fn row(f: &mut Frame<'_>, cx: &Ctx<'_>, rect: Rect, item: &Note, now_ms: i64, hovered: bool) {
    let k = cx.k;
    let (l, t, r, b) = rect;
    f.fill_pill(
        &rounded(rect, 10.0 * k),
        cx.wash(if hovered { 0.12 } else { 0.06 }),
    );
    let rad = 14.0 * k;
    let (bx, by) = (l + 10.0 * k + rad, (t + b) / 2.0);
    badge(f, (bx, by), rad, &item.app_id, &item.app, cx.alpha);
    let text_l = bx + rad + 10.0 * k;
    // While hovered the delete button takes the right end of the row.
    let text_r = if hovered { r - 36.0 * k } else { r - 10.0 * k };
    if !hovered {
        let when = cliphistory::ago((now_ms - item.created_ms) / 1000);
        let when = if when == "now" {
            when
        } else {
            format!("{when} ago")
        };
        f.text(
            &when,
            r - 90.0 * k,
            t + 5.0 * k,
            r - 10.0 * k,
            t + 21.0 * k,
            label(10.5 * k, false, cx.dim(), Align::Right),
        );
    }
    f.text(
        &item.app,
        text_l,
        t + 5.0 * k,
        if hovered { text_r } else { r - 96.0 * k },
        t + 21.0 * k,
        label(10.5 * k, false, cx.dim(), Align::Left),
    );
    let title = if item.title.is_empty() {
        &item.body
    } else {
        &item.title
    };
    f.text(
        title,
        text_l,
        t + 19.0 * k,
        text_r,
        t + 37.0 * k,
        label(12.5 * k, true, cx.text(), Align::Left),
    );
    if !item.title.is_empty() && !item.body.is_empty() {
        f.text(
            &item.body,
            text_l,
            t + 35.0 * k,
            text_r,
            b - 3.0 * k,
            label(11.0 * k, false, cx.dim(), Align::Left),
        );
    }
}
