//! Drawing Settings from its [`State`]: the body, strip, sidebar, the page,
//! the footer, then anything floating (an open list, a tip, the focus ring).

use snapflare_core::pixels::PixelWriter;
use snapflare_core::text::ui::{self, Curve, Style, Weight};

use super::layout::{self, Ctl, Drop, Group, Hold, Page, Rect, Sub, UpdateBtn};
use super::updates::{self, Tone};
use super::view::{chord_words, State};
use crate::look::icon;
use crate::look::paint::{self as lp, Mask, Rgba, Sprite};
use crate::look::widgets::{self, Key, Sprites, State as WState};
use crate::look::{self, strip, text, Look, Scheme};
use crate::rebind::Target;

const DROP_ROW_H: i32 = 32;

/// How far a scrolled page fades out under the strip and above the footer.
pub(crate) const FADE: i32 = 12;

/// The whole window, on its glass and light (`field`).
pub(crate) fn frame(out: &mut dyn PixelWriter, st: &State, cache: &mut Sprites, field: &look::base::LightField) {
    let look = st.look();
    let tint = look.glass().tint;
    field.draw(out, tint);
    let view = st.layout.viewport;
    let scrolls = st.layout.max_scroll(st.height) > 0;
    // A page that scrolls fades out at the viewport's edges into the glass
    // under it, kept from before the page is drawn.
    let bands = scrolls.then(|| fade_bands(out, view));
    {
        // The page only shows inside its viewport.
        let mut clip = Clip { inner: &mut *out, rect: view };
        // The groups lie on the glass smooth: the light passes under them, its
        // grain does not (Brandon's brief, section 5: groups smooth and grain-free).
        for g in &st.layout.groups {
            if let Some(r) = meet(g.tile, view) { field.draw_smooth(&mut clip, tint, r); }
        }
        if let Some(r) = st.layout.system.and_then(|r| meet(r, view)) { field.draw_smooth(&mut clip, tint, r); }
        if let Some(r) = st.layout.updates.as_ref().and_then(|u| meet(u.card, view)) { field.draw_smooth(&mut clip, tint, r); }
        page(&mut clip, st, cache, look);
    }
    if let Some(bands) = bands {
        fade_out(out, view, &bands);
        scrollbar(out, st);
    }
    let strip_hover = match st.hover {
        Some(Ctl::StripClose) => Some(strip::Button::Close),
        Some(Ctl::StripMinimize) => Some(strip::Button::Minimize),
        _ => None,
    };
    strip::draw(out, cache, layout::WIN_W, strip::SETTINGS_H, "Settings", look, strip_hover);
    sidebar(out, st, cache, look);
    footer(out, st);
    if let Some((d, i)) = st.open_drop { drop_list(out, st, cache, look, d, i); }
    tip(out, st, cache, look);
    focus_ring(out, st, cache, look);
}

/// Where two rects meet, if they do.
pub(crate) fn meet(a: Rect, b: Rect) -> Option<Rect> {
    let (x0, y0) = (a.0.max(b.0), a.1.max(b.1));
    let (x1, y1) = ((a.0 + a.2).min(b.0 + b.2), (a.1 + a.3).min(b.1 + b.3));
    (x1 > x0 && y1 > y0).then_some((x0, y0, x1 - x0, y1 - y0))
}

/// The viewport and its fade's depth in `out`'s own pixels: the device frame's
/// on a scaled frame (the fade lies over text, so it runs per device pixel).
fn fade_frame(out: &mut dyn PixelWriter, view: Rect) -> (Rect, i32) {
    let s = out.scale();
    if s == 1.0 { return (view, FADE); }
    let (o, r) = (out.device_origin(), snapflare_core::dpi::to_device_rect(view, s));
    ((r.0 + o.0, r.1 + o.1, r.2, r.3), snapflare_core::dpi::to_device(FADE as f32, s))
}

/// The glass at the viewport's top and bottom fade rows, before the page.
fn fade_bands(out: &mut dyn PixelWriter, view: Rect) -> Vec<u32> {
    let (view, fade) = fade_frame(out, view);
    let dev: &mut dyn PixelWriter = if out.scale() == 1.0 { out } else { out.device().expect("a scaled frame has a device frame") };
    let mut v = Vec::with_capacity((2 * fade * view.2).max(0) as usize);
    for y in (view.1..view.1 + fade).chain(view.1 + view.3 - fade..view.1 + view.3) {
        for x in view.0..view.0 + view.2 { v.push(dev.read(x, y)); }
    }
    v
}

/// The page eased into the glass kept by `fade_bands` over its edge rows.
fn fade_out(out: &mut dyn PixelWriter, view: Rect, bands: &[u32]) {
    let (view, fade) = fade_frame(out, view);
    let dev: &mut dyn PixelWriter = if out.scale() == 1.0 { out } else { out.device().expect("a scaled frame has a device frame") };
    let rows: Vec<(i32, f32)> = (0..fade).map(|i| (view.1 + i, (i as f32 + 0.5) / fade as f32))
        .chain((0..fade).map(|i| (view.1 + view.3 - fade + i, 1.0 - (i as f32 + 0.5) / fade as f32)))
        .collect();
    for (n, (y, t)) in rows.into_iter().enumerate() {
        let a = (t.clamp(0.0, 1.0) * 255.0).round() as u32;
        for (i, x) in (view.0..view.0 + view.2).enumerate() {
            let under = bands[n * view.2 as usize + i];
            let now = dev.read(x, y);
            dev.put(x, y, snapflare_core::pixels::mix(under, now, a));
        }
    }
}

/// The scrollbar's track: the main pane's right edge, inside the viewport.
fn scroll_track(st: &State) -> Rect {
    let v = st.layout.viewport;
    (layout::WIN_W - 10, v.1 + 6, 6, v.3 - 12)
}

/// Whether `p` is over a scrolling page's scrollbar (it widens there).
pub(crate) fn over_scrollbar(st: &State, p: (i32, i32)) -> bool {
    let t = scroll_track(st);
    st.layout.max_scroll(st.height) > 0 && layout::inside((t.0 - 6, t.1, t.2 + 12, t.3), p)
}

/// A 2 px thumb of white 18 %, 4 px while pointed at.
fn scrollbar(out: &mut dyn PixelWriter, st: &State) {
    let t = scroll_track(st);
    let max = st.layout.max_scroll(st.height).max(1);
    let thumb_h = ((t.3 as f32 * st.height as f32 / st.layout.natural_h.max(1) as f32) as i32).clamp(24, t.3);
    let y = t.1 + ((t.3 - thumb_h) as f32 * st.page_scroll as f32 / max as f32).round() as i32;
    let w = if st.bar_hover { 4 } else { 2 };
    let spec = lp::BoxSpec::new(w as f32, thumb_h as f32, w as f32 / 2.0, Rgba::white(0.18), Rgba::white(0.18)).at(out.scale());
    lp::blit(out, &spec.render(), t.0 + t.2 - w - 1, y, 1.0);
}

fn state_of(st: &State, c: Ctl) -> WState {
    if !st.enabled(c) { WState::Disabled }
    else if st.pressed == Some(c) { WState::Pressed }
    else if st.hover == Some(c) { WState::Hover }
    else { WState::Rest }
}

fn rect_of(st: &State, c: Ctl) -> Option<Rect> {
    st.layout.ctls.iter().find(|(k, _)| *k == c).map(|(_, r)| *r)
}

fn blit_key(out: &mut dyn PixelWriter, cache: &mut Sprites, look: Look, key: Key, x: i32, y: i32, fade: f32) {
    let s = widgets::sprite(cache, key, look);
    lp::blit(out, &s, x, y, fade);
}

/// Text centered in `r`.
fn centered(out: &mut dyn PixelWriter, r: Rect, s: &str, style: Style, color: u32, curve: Curve) {
    let w = ui::width(s, style);
    let top = r.1 + ((r.3 as f32 - ui::line_height(style)) / 2.0).round() as i32;
    ui::draw_top(out, r.0 as f32 + ((r.2 as f32 - w) / 2.0).round(), top, s, style, color, curve);
}

/// Draw `s` with its line's top at `top`; returns where it ends.
fn text_top(out: &mut dyn PixelWriter, x: i32, top: i32, s: &str, style: Style, color: u32) -> f32 {
    x as f32 + ui::draw_top(out, x as f32, top, s, style, color, Curve::Light)
}

// ── icons ───────────────────────────────────────────────────────────────────

// Rings and discs in logical pixels, drawn at the mask's scale.
use crate::look::icon::{disc, ring};

/// The sidebar icon for `p`, 16 px, from the board's SVG paths, made at `k`.
fn nav_icon(p: Page, k: f32) -> Mask {
    let mut m = Mask::new_at(16, 16, k);
    let s = |m: &mut Mask, a: (f32, f32), b: (f32, f32)| strip::stroke(m, a, b, 1.4);
    match p {
        Page::General => {
            ring(&mut m, 8.0, 8.0, 2.2, 1.4);
            for (a, b) in [((8.0, 1.8), (8.0, 3.8)), ((8.0, 12.2), (8.0, 14.2)), ((1.8, 8.0), (3.8, 8.0)), ((12.2, 8.0), (14.2, 8.0)),
                           ((3.6, 3.6), (5.0, 5.0)), ((11.0, 11.0), (12.4, 12.4)), ((3.6, 12.4), (5.0, 11.0)), ((11.0, 5.0), (12.4, 3.6))] {
                s(&mut m, a, b);
            }
        }
        Page::Capture => {
            for (a, b) in [((2.0, 5.0), (2.0, 2.5)), ((2.0, 2.5), (4.5, 2.5)), ((11.5, 2.5), (14.0, 2.5)), ((14.0, 2.5), (14.0, 5.0)),
                           ((14.0, 11.0), (14.0, 13.5)), ((14.0, 13.5), (11.5, 13.5)), ((4.5, 13.5), (2.0, 13.5)), ((2.0, 13.5), (2.0, 11.0))] {
                s(&mut m, a, b);
            }
        }
        Page::Recording => { ring(&mut m, 8.0, 8.0, 5.5, 1.4); disc(&mut m, 8.0, 8.0, 2.2); }
        Page::Files => {
            for (a, b) in [((2.0, 4.0), (6.0, 4.0)), ((6.0, 4.0), (7.5, 5.5)), ((7.5, 5.5), (14.0, 5.5)), ((14.0, 5.5), (14.0, 12.5)),
                           ((14.0, 12.5), (2.0, 12.5)), ((2.0, 12.5), (2.0, 4.0))] {
                s(&mut m, a, b);
            }
        }
        Page::Shortcuts => {
            for (a, b) in [((1.5, 4.0), (14.5, 4.0)), ((14.5, 4.0), (14.5, 12.5)), ((14.5, 12.5), (1.5, 12.5)), ((1.5, 12.5), (1.5, 4.0)),
                           ((4.0, 7.0), (5.0, 7.0)), ((7.0, 7.0), (8.0, 7.0)), ((10.0, 7.0), (12.0, 7.0)), ((5.0, 10.0), (11.0, 10.0))] {
                s(&mut m, a, b);
            }
        }
        Page::Updates => {
            for (a, b) in [((8.0, 2.0), (8.0, 10.0)), ((5.0, 7.0), (8.0, 10.0)), ((8.0, 10.0), (11.0, 7.0)), ((3.0, 13.0), (13.0, 13.0))] {
                s(&mut m, a, b);
            }
        }
        Page::About => { ring(&mut m, 8.0, 8.0, 6.0, 1.4); s(&mut m, (8.0, 7.2), (8.0, 11.0)); disc(&mut m, 8.0, 5.0, 0.8); }
    }
    m
}

fn paint_mask(out: &mut dyn PixelWriter, m: &Mask, x: i32, y: i32, color: u32) {
    let mut sp = Sprite::new_like(m, 0, 0);
    sp.paint(m, &move |_, _| Rgba::hex(color));
    lp::blit(out, &sp, x, y, 1.0);
}

/// A chevron pointing down, 10 px.
fn chevron(out: &mut dyn PixelWriter, x: i32, y: i32, color: u32) {
    let mut m = Mask::new_at(10, 10, out.scale());
    strip::stroke(&mut m, (2.0, 3.5), (5.0, 6.5), 1.4);
    strip::stroke(&mut m, (5.0, 6.5), (8.0, 3.5), 1.4);
    paint_mask(out, &m, x, y, color);
}

/// The same chevron turned to point right (also the tray's row that opens
/// Settings).
pub(crate) fn chevron_right(out: &mut dyn PixelWriter, x: i32, y: i32, color: u32) {
    let mut m = Mask::new_at(10, 10, out.scale());
    strip::stroke(&mut m, (3.5, 2.0), (6.5, 5.0), 1.4);
    strip::stroke(&mut m, (6.5, 5.0), (3.5, 8.0), 1.4);
    paint_mask(out, &m, x, y, color);
}

/// How strongly a control that does not apply now is drawn.
const DIM: f32 = widgets::DIM;

// ── sidebar ─────────────────────────────────────────────────────────────────

fn sidebar(out: &mut dyn PixelWriter, st: &State, _cache: &mut Sprites, look: Look) {
    // The divider stops 12 px above the window's foot, its last 24 px
    // fading out, so it never runs into the border with a hard end.
    const DIVIDER_A: f32 = 0.055;
    let (top, end) = (strip::SETTINGS_H, st.height - 12);
    let fade = 24.min(end - top).max(0);
    look::lighten(out, layout::SIDEBAR_W, top, 1, end - fade - top, DIVIDER_A);
    for i in 0..fade {
        let t = 1.0 - (i as f32 + 0.5) / fade as f32;
        look::lighten(out, layout::SIDEBAR_W, end - fade + i, 1, 1, DIVIDER_A * t);
    }
    for (p, r) in layout::nav(st.height) {
        let selected = p == st.page;
        let hovered = st.hover == Some(Ctl::Nav(p));
        if selected || hovered {
            // The picked page is a slightly raised piece of graphite glass (brief
            // 2026-11-28, section 6): a soft brightness lift, a restrained top-to-foot
            // fall and a delicate edge; no grain, never a pill. A hovered one is a
            // flat, quieter lift.
            use look::spectral::{snap, MATERIAL};
            let (w, h) = (r.2 as f32, r.3 as f32);
            let spec = if selected {
                let (top, foot) = snap::NAV_PICKED;
                let mut s = lp::BoxSpec::new(w, h, look::radius::ROW, Rgba::white(top), Rgba::white(foot));
                s.border = Some((Rgba::white(MATERIAL.selected_edge), Rgba::white(snap::NAV_PICKED_TOP)));
                s
            } else {
                lp::BoxSpec::new(w, h, look::radius::ROW, Rgba::white(snap::NAV_HOVER), Rgba::white(snap::NAV_HOVER))
            };
            let spec = spec.at(out.scale());
            lp::blit(out, &spec.render(), r.0, r.1, 1.0);
        }
        // Hover lifts the fill only; the picked page alone takes the primary ink.
        let color = if selected { text::SELECTED } else { text::NAV_IDLE };
        let icon = nav_icon(p, out.scale());
        paint_mask(out, &icon, r.0 + 10, r.1 + (r.3 - 16) / 2, color);
        let style = layout::nav_style();
        let top = r.1 + ((r.3 as f32 - ui::line_height(style)) / 2.0).round() as i32;
        ui::draw_top(out, (r.0 + 36) as f32, top, p.name(), style, color, Curve::Light);
        if p == Page::Updates && (st.updates_dot || st.updates.tray_row().is_some_and(|t| t.starts_with("Update to"))) {
            let mut m = Mask::new_at(6, 6, out.scale());
            disc(&mut m, 3.0, 3.0, 3.0);
            paint_mask(out, &m, r.0 + r.2 - 16, r.1 + r.3 / 2 - 3, if st.updates_dot { look.scheme.warn() } else { text::PRIMARY });
        }
    }
}

// ── page ────────────────────────────────────────────────────────────────────

fn page(out: &mut dyn PixelWriter, st: &State, cache: &mut Sprites, look: Look) {
    let l = &st.layout;
    if st.page == Page::About {
        about(out, st, cache, look);
    } else {
        text_top(out, layout::MAIN_X, l.title_y, st.page.name(), layout::title_style(), text::PRIMARY);
        let sub_top = l.title_y + layout::TITLE_LINE + 4;
        text_top(out, layout::MAIN_X, sub_top, st.page.subline(), layout::subline_style(), text::SUBLINE);
        // While one records, the Recording page says its changes wait, on a
        // line of its own with the info mark.
        if st.page == Page::Recording && st.facts.recording {
            let top = sub_top + layout::REC_NOTE_H;
            mark(out, layout::MAIN_X, top + 2, 12, false, look::spectral::INFO_TEXT);
            text_top(out, layout::MAIN_X + 18, top, "Changes apply to the next recording", layout::subline_style(), look::spectral::INFO_TEXT);
        }
    }
    for g in &l.groups { group(out, st, cache, look, g); }
    if st.page == Page::About { about_values(out, st); }
    if let Some(r) = l.system { system_card(out, st, cache, look, r); }
    if let Some(u) = &l.updates { updates_page(out, st, cache, look, u); }
}

fn group(out: &mut dyn PixelWriter, st: &State, cache: &mut Sprites, look: Look, g: &Group) {
    if !g.label.is_empty() {
        // A group's title heads it: in the primary ink, never quieter than the
        // labels under it (Brandon 2026-11-21).
        // On the card's content edge, where its rows' labels start.
        text_top(out, g.tile.0 + layout::ROW_PAD_X, g.label_at.1, g.label, layout::group_style(), text::PRIMARY);
    }
    blit_key(out, cache, look, Key::Tile { w: g.tile.2, h: g.tile.3, on: look.glass().tint }, g.tile.0, g.tile.1, 1.0);
    for (i, row) in g.rows.iter().enumerate() {
        if i > 0 { look::lighten(out, row.rect.0 + 1, row.rect.1 - 1, row.rect.2 - 2, 1, 0.055); }
        // The disclosure row lights as one control.
        let whole = st.layout.ctls.iter().any(|(c, r)| *c == Ctl::More && *r == row.rect);
        if whole && st.hover == Some(Ctl::More) {
            let inset = (row.rect.0 + 3, row.rect.1 + 3, row.rect.2 - 6, row.rect.3 - 6);
            blit_key(out, cache, look, Key::Slab { w: inset.2, h: inset.3 }, inset.0, inset.1, 1.0);
        }
        // A row whose control does not apply now is dimmed, its line saying
        // why a step quieter with it.
        let dimmed = row_dimmed(st, row);
        let sub = match sub_line(st, row.sub) {
            Some(SubText::Plain(t, c)) if dimmed && c == text::SUBLINE => Some(SubText::Plain(t, text::HINT)),
            other => other,
        };
        let (mut lx, mid) = (row.rect.0 + layout::ROW_PAD_X, row.rect.1 + row.rect.3 / 2);
        let ls = layout::label_style();
        let lh = ui::line_height(ls).round() as i32;
        let label_color = if dimmed { text::HINT } else { text::PRIMARY };
        // A kept-copies row is labelled by its drive; a held copy's row by
        // its file, or by its drive when the drive is what went missing.
        let label = match row.sub {
            Sub::Kept(n) => st.kept.get(n as usize).map_or("", |k| k.drive.as_str()),
            Sub::Held(n) => st.held.get(n as usize).map_or("", held_title),
            _ => row.label,
        };
        let top = match &sub {
            None => mid - lh / 2,
            Some(_) => {
                let sub_h = if matches!(row.sub, Sub::HoldLine(_)) { HOLD_H } else { 16 };
                mid - (lh + 2 + sub_h) / 2
            }
        };
        // A held copy waits on the person: the Updates cards' warning mark
        // before its title, the name kept whole at both ends up to its buttons.
        if let Sub::Held(n) = row.sub {
            mark(out, lx, top + 2, 14, true, look.scheme.warn());
            lx += 20;
            let room = held_room(st, n) - 20.0;
            text_top(out, lx, top, &ui::fit_middle(label, ls, room), ls, label_color);
        } else {
            text_top(out, lx, top, label, ls, label_color);
        }
        if let Some(sub) = &sub { draw_sub(out, st, cache, look, row, top + lh + 2, sub); }
    }
    // The controls of this group's rows.
    for (c, r) in st.layout.ctls.iter().copied().filter(|(_, r)| r.1 >= g.tile.1 && r.1 + r.3 <= g.tile.1 + g.tile.3) {
        control(out, st, cache, look, c, r);
    }
}

/// Whether a row's control is off now (or stands for a value elsewhere).
fn row_dimmed(st: &State, row: &layout::Row) -> bool {
    let in_row = |r: &Rect| r.1 >= row.rect.1 && r.1 + r.3 <= row.rect.1 + row.rect.3;
    st.layout.ctls.iter().filter(|(_, r)| in_row(r)).any(|(c, _)| match c {
        Ctl::Switch(_) | Ctl::Seg(_, _) | Ctl::Drop(_) => !st.enabled(*c),
        _ => false,
    })
}

/// A hairline ring of white at `a` around the face `face`, `grow` out from
/// it, corners `radius` (from the face's device box, so the gap is even).
fn ring_rect(out: &mut dyn PixelWriter, face: Rect, grow: i32, radius: i32, a: f32) {
    lp::ring_around(out, face, grow, radius as f32, Rgba::white(a));
}

/// What a row's second line is.
enum SubText {
    Plain(String, u32),
    Hold(Hold),
}

fn sub_line(st: &State, sub: Sub) -> Option<SubText> {
    let warn = st.look().scheme.warn();
    Some(match sub {
        Sub::None => return None,
        Sub::Text(t) => SubText::Plain(t.to_owned(), text::SUBLINE),
        Sub::HoldLine(h) => {
            if st.listening == Some(Target::Hold(h)) {
                if let Some(m) = &st.listen_message { return Some(SubText::Plain(m.clone(), warn)); }
            }
            SubText::Hold(h)
        }
        Sub::Path(f) => {
            let p = match f {
                layout::Folder::Screenshots => &st.folders.screenshots,
                layout::Folder::Recordings => &st.folders.recordings,
            };
            SubText::Plain(ui::fit_middle(&p.to_string_lossy(), layout::sub_style(), 360.0), text::SUBLINE)
        }
        Sub::NextName => {
            let next = snapflare_core::file_name::render(&st.draft.file_name_pattern, &snapflare_core::file_name::NameFacts {
                now: chrono::Local::now(), app: "Chrome".into(), title: "Notes".into(), w: 1280, h: 720,
            });
            SubText::Plain(ui::fit_middle(&format!("Next: {next}.png"), layout::sub_style(), 300.0), text::SUBLINE)
        }
        Sub::Shortcut(a) => {
            // Less the warning mark before the words.
            let room = shortcut_message_room(st, a) - 18.0;
            if st.listening == Some(Target::Shortcut(a)) {
                return Some(match &st.listen_message {
                    Some(m) => SubText::Plain(ui::fit_end(m, layout::sub_style(), room), warn),
                    None => SubText::Plain("Press the keys. Esc cancels.".to_owned(), text::SUBLINE),
                });
            }
            if let Some((Target::Shortcut(b), m)) = &st.left {
                if *b == a { return Some(SubText::Plain(ui::fit_end(m, layout::sub_style(), room), warn)); }
            }
            if st.refused.contains(&a) {
                return Some(SubText::Plain("Another app or Windows has this shortcut".to_owned(), warn));
            }
            if st.portal { return Some(SubText::Plain("Your desktop decides the final key".to_owned(), text::SUBLINE)); }
            // An upgrader's record shortcut records no sound until a Sound
            // is picked, while the tray's rows record the tray's Sound.
            if a == snapflare_core::hotkeys::HotkeyAction::ToggleRecording && !st.draft.hotkey_follows_sound() {
                return Some(SubText::Plain("Shortcut records without sound".to_owned(), text::SUBLINE));
            }
            return None;
        }
        Sub::Rec(r) => return rec_line(st, r).map(|(t, c)| SubText::Plain(t, c)),
        Sub::Held(n) => {
            let room = held_room(st, n);
            SubText::Plain(ui::fit_end(&held_line(st.held.get(n as usize)?), layout::sub_style(), room), text::SUBLINE)
        }
        Sub::Kept(n) => {
            let room = ctl_room(st, Ctl::Kept(n));
            SubText::Plain(ui::fit_end(&st.kept.get(n as usize)?.words(st.fast_startup), layout::sub_style(), room), text::SUBLINE)
        }
    })
}

/// How wide a row's line may run: up to `ctl`, its button.
fn ctl_room(st: &State, ctl: Ctl) -> f32 {
    let first = st.layout.ctls.iter().find(|(c, _)| *c == ctl).map(|(_, r)| r.0);
    (first.unwrap_or(layout::MAIN_X + layout::MAIN_W - 200) - 12 - (layout::MAIN_X + layout::ROW_PAD_X)) as f32
}

/// A held copy's row title: the file, or for a drive not seen for a while
/// the drive.
fn held_title(n: &snapflare_core::run::HeldNotice) -> &str {
    use snapflare_core::run::HeldNotice;
    match n {
        HeldNotice::Gone { name, .. } | HeldNotice::NotWhole { name, .. } => name.as_str(),
        HeldNotice::Unseen { drive, .. } => drive.as_str(),
    }
}

/// A held copy's row line under its title: what happened, in short (the
/// start's notice said it in full).
fn held_line(n: &snapflare_core::run::HeldNotice) -> String {
    use snapflare_core::run::HeldNotice;
    match n {
        HeldNotice::Gone { drive, .. } => format!("Not found on {drive} after the restart"),
        HeldNotice::NotWhole { drive, .. } => format!("Changed on {drive}: not the file Snapflare saved"),
        HeldNotice::Unseen { bytes, .. } => {
            let mb = (*bytes as f64 / (1024.0 * 1024.0)).max(1.0);
            let size = if mb >= 1024.0 { format!("{:.1} GB", mb / 1024.0) } else { format!("{mb:.0} MB") };
            format!("Not seen for a while: {size} kept on this computer")
        }
    }
}

/// How wide held row `n`'s line may run: up to its first button.
fn held_room(st: &State, n: u8) -> f32 {
    let first = st.layout.ctls.iter().filter(|(c, _)| matches!(c, Ctl::Held(m, _) if *m == n)).map(|(_, r)| r.0).min();
    (first.unwrap_or(layout::MAIN_X + layout::MAIN_W - 200) - 12 - (layout::MAIN_X + layout::ROW_PAD_X)) as f32
}

/// A Recording page row's line and its ink: why a row is dimmed, a
/// warning, or what the row does.
fn rec_line(st: &State, r: layout::RecSub) -> Option<(String, u32)> {
    use layout::RecSub;
    use snapflare_core::record::contract::{words_v, ProbeResult, Proven};
    use snapflare_core::record::probe;
    use snapflare_core::settings::{RecordArea, RecordEncoder};
    let warn = st.look().scheme.warn();
    let plain = |t: &str| Some((t.to_owned(), text::SUBLINE));
    const NO_SOUND: &str = "GIF has no sound";
    match r {
        RecSub::Mic if st.gif() => plain(NO_SOUND),
        // The dropdown names the device; the warning says only what happens.
        RecSub::Mic if st.mic_missing() => Some(("Not connected, so Windows default is used".to_owned(), warn)),
        RecSub::Mic => plain("Used when Sound is Mic or Both"),
        RecSub::Tracks if st.gif() => plain(NO_SOUND),
        RecSub::Tracks if !st.sound_both() => plain("Needs Sound set to Both in the tray menu"),
        RecSub::Tracks => plain("Saves the mix, the mic and PC sound as separate tracks"),
        RecSub::Resolution => match probe::resolution_note(st.rec.summary.as_ref()) {
            Some(note) => Some((note, text::SUBLINE)),
            None => plain("Larger screens are scaled down, never up"),
        },
        RecSub::Countdown => plain("Esc cancels it, and the count stays out of the clip"),
        RecSub::Clicks => plain("A ring shows where you click"),
        RecSub::Area => {
            let hdr = matches!(st.rec.summary, Some(ProbeResult::Summary { hdr_seen: Some(true), .. }));
            let twins = matches!(st.rec.summary, Some(ProbeResult::Summary { identical_cards: Some(true), .. }));
            if hdr { return Some((words_v::V_HDR_WASHED.to_owned(), warn)); }
            match st.draft.record_area() {
                RecordArea::All if twins => plain(words_v::V_IDENTICAL_CARDS),
                // The record picker opens on Region; Enter before anything is
                // picked records this area.
                RecordArea::All => plain("Enter in the record picker records every monitor"),
                RecordArea::Monitor => plain("Enter in the record picker records the pointer's monitor"),
            }
        }
        RecSub::Encoder => {
            if st.draft.record_encoder() == RecordEncoder::Cpu { return plain(words_v::V_WITH_CPU); }
            if !st.rec.probing && st.draft.record_countdown > 0 {
                // A counted recording takes only an encoder whose forced key frames were proven.
                if let Some(ProbeResult::Summary { best: Some(kind), per_kind, .. }) = &st.rec.summary {
                    if per_kind.iter().any(|f| f.kind == *kind && f.forced_keys != Proven::Yes) {
                        return plain(words_v::V_COUNTED_CPU);
                    }
                }
            }
            Some((probe::encoder_line(st.rec.summary.as_ref(), st.rec.probing), text::SUBLINE))
        }
        RecSub::SoundQuality if st.gif() => plain(NO_SOUND),
        RecSub::SoundQuality => None,
    }
}

/// A `size` px "!" mark: a triangle (`warn`) or a disc, in `color`.
pub(crate) fn mark(out: &mut dyn PixelWriter, x: i32, y: i32, size: usize, warn: bool, color: u32) {
    let (s, k) = (size as f32, out.scale());
    let mut m = Mask::new_at(size, size, k);
    if warn {
        // A rounded triangle, point up (sampled in logical pixels).
        let (mw, mh) = (m.w, m.h);
        for py in 0..mh { for px in 0..mw {
            let mut n = 0;
            for sy in 0..4 { for sx in 0..4 {
                let (fx, fy) = ((px as f32 + (sx as f32 + 0.5) / 4.0) / k, (py as f32 + (sy as f32 + 0.5) / 4.0) / k);
                let half = (fy - 0.5) / (s - 1.0) * (s / 2.0);
                if fy >= 0.5 && fy <= s - 0.5 && (fx - s / 2.0).abs() <= half { n += 1; }
            } }
            m.a[py * mw + px] = n as f32 / 16.0;
        } }
    } else {
        icon::disc(&mut m, s / 2.0, s / 2.0, s / 2.0);
    }
    paint_mask(out, &m, x, y, color);
    let mut bang = Mask::new_at(size, size, k);
    let top = if warn { s * 0.36 } else { s * 0.25 };
    strip::stroke(&mut bang, (s / 2.0, top), (s / 2.0, s * 0.6), 1.5);
    icon::disc(&mut bang, s / 2.0, s * 0.77, 0.95);
    paint_mask(out, &bang, x, y, 0x101012);
}

/// How wide a shortcut row's message may run: from the label column to
/// just before the row's keycaps.
pub(crate) fn shortcut_message_room(st: &State, a: snapflare_core::hotkeys::HotkeyAction) -> f32 {
    let caps = rect_of(st, Ctl::Keycaps(a)).map_or(layout::MAIN_X + layout::MAIN_W - 300, |r| r.0);
    (caps - 12 - (layout::MAIN_X + layout::ROW_PAD_X)) as f32
}

fn draw_sub(out: &mut dyn PixelWriter, st: &State, cache: &mut Sprites, look: Look, row: &layout::Row, top: i32, sub: &SubText) {
    let x = row.rect.0 + layout::ROW_PAD_X;
    let ss = layout::sub_style();
    match sub {
        // A warning line in a row carries the same mark as the cards.
        SubText::Plain(t, c) if *c == st.look().scheme.warn() => {
            mark(out, x, top + 2, 12, true, *c);
            text_top(out, x + 18, top, t, ss, *c);
        }
        SubText::Plain(t, c) => { text_top(out, x, top, t, ss, *c); }
        SubText::Hold(h) => hold_line(out, st, cache, look, *h, x, top),
    }
}

/// "Hold [Shift] to copy only" with its keycap and Change.
fn hold_line(out: &mut dyn PixelWriter, st: &State, cache: &mut Sprites, look: Look, h: Hold, x: i32, top: i32) {
    let ss = layout::sub_style();
    let listening = st.listening == Some(Target::Hold(h));
    let (key_r, _) = hold_hits(st, h, x, top);
    text_top(out, x, top + 1, "Hold", ss, text::SUBLINE);
    let key = if listening { "Press keys".to_owned() } else { hold_key(st, h).label() };
    let ks = layout::small_key_style();
    blit_key(out, cache, look, Key::Key { w: key_r.2, h: key_r.3, small: true }, key_r.0, key_r.1, 1.0);
    if listening { ring_rect(out, (key_r.0, top, key_r.2, key_r.3), 1, 5, 0.9); }
    centered(out, (key_r.0, top, key_r.2, key_r.3 - 1), &key, ks, text::SMALL_KEY, Curve::Light);
    text_top(out, key_r.0 + key_r.2 + 6, top + 1, hold_tail(st, h), ss, text::SUBLINE);
    let (_, change) = hold_hits(st, h, row_x(), top);
    let ws = state_of(st, Ctl::HoldChange(h));
    let word = if listening { "Cancel" } else { "Change" };
    blit_key(out, cache, look, Key::Ghost { w: change.2, h: change.3, state: ws }, change.0, change.1, 1.0);
    centered(out, change, word, Style::new(11.5, Weight::Medium), text::GHOST, Curve::Light);
}

fn row_x() -> i32 { layout::MAIN_X + layout::ROW_PAD_X }

/// The top of a hold line in a row starting at `row_y`.
pub(crate) fn hold_top(row_y: i32) -> i32 {
    let lh = ui::line_height(layout::label_style()).round() as i32;
    let mid = row_y + layout::ROW_H / 2;
    mid - (lh + 2 + HOLD_H) / 2 + lh + 2
}

/// A hold line's keycap and Change: one height, the keycap never narrower
/// than its widest state, so nothing moves when it starts listening.
const HOLD_H: i32 = 18;
const HOLD_KEY_MIN: i32 = 76;

pub(crate) fn hold_key(st: &State, h: Hold) -> snapflare_core::settings::SwitchKey {
    match h {
        Hold::Capture => st.draft.switch_key(),
        Hold::Qr => st.draft.qr_switch_key(),
        Hold::Scroll => st.draft.scroll_switch_key(),
    }
}

/// What holding the key does: the other of the row's choices.
pub(crate) fn hold_tail(st: &State, h: Hold) -> &'static str {
    use snapflare_core::settings::AfterCapture;
    match h {
        Hold::Capture if st.draft.open_editor => "to copy only",
        Hold::Capture => "to open the editor",
        Hold::Qr if st.draft.open_qr_links => "to copy links instead",
        Hold::Qr => "to open links instead",
        Hold::Scroll if st.draft.scroll_after() == AfterCapture::CopyOnly => "to open the editor",
        Hold::Scroll => "to copy only",
    }
}

/// The hold line's key and Change, as `(key rect, change rect)` for a row
/// whose sub line starts at `top`: hit areas the view adds.
pub(crate) fn hold_hits(st: &State, h: Hold, x: i32, top: i32) -> (Rect, Rect) {
    let ss = layout::sub_style();
    let x0 = x + ui::width("Hold", ss).ceil() as i32 + 6;
    let key = if st.listening == Some(Target::Hold(h)) { "Press keys".to_owned() } else { hold_key(st, h).label() };
    let kw = (ui::width(&key, layout::small_key_style()).ceil() as i32 + 14).max(HOLD_KEY_MIN);
    let x1 = x0 + kw + 6 + ui::width(hold_tail(st, h), ss).ceil() as i32 + 10;
    ((x0, top, kw, HOLD_H), (x1, top, layout::ghost_w("Change") - 6, HOLD_H))
}

fn progress_bar(out: &mut dyn PixelWriter, look: Look, r: Rect, done: Option<f32>) {
    let k = out.scale();
    let well = Mask::rrect_at(k, r.2 as usize, r.3 as usize, (0.0, 0.0, r.2 as f32, r.3 as f32), r.3 as f32 / 2.0);
    let mut sp = Sprite::new_like(&well, 0, 0);
    sp.paint(&well, &|_, _| Rgba::black(0.45));
    let f = done.unwrap_or(0.3).clamp(0.0, 1.0);
    let fill = Mask::rrect_at(k, r.2 as usize, r.3 as usize, (0.0, 0.0, (r.2 as f32 * f).max(r.3 as f32), r.3 as f32), r.3 as f32 / 2.0);
    let (t, _) = look.scheme.white_stops();
    sp.paint(&fill, &move |_, _| Rgba::hex(t));
    lp::blit(out, &sp, r.0, r.1, 1.0);
}

fn control(out: &mut dyn PixelWriter, st: &State, cache: &mut Sprites, look: Look, c: Ctl, r: Rect) {
    let ws = state_of(st, c);
    match c {
        Ctl::Swatch(s) => {
            let picked = Scheme::parse(&st.draft.theme) == s;
            blit_key(out, cache, look, Key::Swatch { scheme: s, picked, hover: st.hover == Some(c) && !picked }, r.0, r.1, 1.0);
        }
        // The whole control draws with its first segment: the well's right
        // edge sits 4 px past the last one, its middle 13 px under their top.
        Ctl::Seg(seg, 0) => {
            let last = st.layout.ctls.iter().rev().find(|(c, _)| matches!(c, Ctl::Seg(s, _) if *s == seg)).map(|(_, r)| *r).unwrap_or(r);
            let hover = match st.hover { Some(Ctl::Seg(s, j)) if s == seg => Some(j as usize), _ => None };
            widgets::segmented(out, cache, look, last.0 + last.2 + 4, r.1 + 13, &seg.choices(), st.seg_value(seg), hover, !st.enabled(c));
        }
        Ctl::Drop(d) => {
            blit_key(out, cache, look, Key::Ghost { w: r.2, h: r.3, state: ws }, r.0, r.1, 1.0);
            let style = layout::ghost_style();
            let word = ui::fit_end(&st.drop_words(d), style, (r.2 - 12 - 30) as f32);
            let top = r.1 + ((r.3 as f32 - ui::line_height(style)) / 2.0).round() as i32;
            let ink = if ws == WState::Disabled { text::DISABLED_CONTROL } else { text::GHOST };
            ui::draw_top(out, (r.0 + 12) as f32, top, &word, style, ink, Curve::Light);
            chevron(out, r.0 + r.2 - 22, r.1 + 10, if ws == WState::Disabled { text::DISABLED_CONTROL } else { text::CAPTION });
        }
        Ctl::Switch(t) => {
            let on = st.switch_value(t);
            let fade = if st.enabled(c) { 1.0 } else { DIM };
            blit_key(out, cache, look, Key::SwitchTrack { on }, r.0, r.1, fade);
            // Placed from the track's own corner in device pixels, so its
            // insets match on every side at any scale.
            let knob = widgets::sprite(cache, Key::Knob { on }, look);
            let place = widgets::knob_place(on, out.scale());
            lp::blit_inside(out, &knob, r.0, r.1, place, fade);
        }
        // The Microphone dropdown's own box, dimmed, saying it is looking,
        // with no chevron (nothing opens yet).
        Ctl::Value(layout::Shown::LookingForMics) => {
            blit_key(out, cache, look, Key::Ghost { w: r.2, h: r.3, state: WState::Disabled }, r.0, r.1, 1.0);
            let style = layout::ghost_style();
            let top = r.1 + ((r.3 as f32 - ui::line_height(style)) / 2.0).round() as i32;
            let words = ui::fit_end("Looking for microphones...", style, (r.2 - 24) as f32);
            ui::draw_top(out, (r.0 + 12) as f32, top, &words, style, text::HINT, Curve::Light);
        }
        Ctl::More => {
            // The chevron at the row's control edge: right when closed, down when open.
            let x = r.0 + r.2 - layout::ROW_PAD_X - 10;
            let y = r.1 + r.3 / 2 - 5;
            let ink = if st.hover == Some(c) { text::PRIMARY } else { text::CAPTION };
            if st.more_open { chevron(out, x, y, ink) } else { chevron_right(out, x, y, ink) }
        }
        Ctl::ProbeRetry => ghost(out, cache, look, r, "Try again", ws),
        Ctl::Held(_, pick) => ghost(out, cache, look, r, pick.label(), ws),
        Ctl::Kept(_) => ghost(out, cache, look, r, "Delete", ws),
        Ctl::Browse(_) | Ctl::Change(_) | Ctl::Clear(_) => {
            let word = match c {
                Ctl::Change(a) if st.listening == Some(Target::Shortcut(a)) => "Cancel",
                Ctl::Change(_) => "Change",
                Ctl::Clear(_) => "Clear",
                _ => "Browse...",
            };
            ghost(out, cache, look, r, word, ws);
        }
        Ctl::Keycaps(a) => {
            let right = r.0 + r.2;
            if st.listening == Some(Target::Shortcut(a)) {
                // One cap asking for the keys, ringed in white.
                let w = ui::width("Press keys", layout::key_style()).ceil() as i32 + 18;
                let k = (right - w, r.1, w, 26);
                blit_key(out, cache, look, Key::Key { w: k.2, h: k.3, small: false }, k.0, k.1, 1.0);
                centered(out, (k.0, k.1, k.2, k.3 - 1), "Press keys", layout::key_style(), text::KEY, Curve::Light);
                ring_rect(out, k, 2, 6, 0.9);
            } else if st.draft.hotkey_for(a).is_none() {
                // Nothing bound: words, never a key named "Not set".
                let s = Style::new(12.5, Weight::Regular);
                let w = ui::width("Not set", s);
                ui::draw_top(out, right as f32 - w, r.1 + ((26.0 - ui::line_height(s)) / 2.0).round() as i32, "Not set", s, text::CAPTION, Curve::Light);
            } else {
                let words = chord_words(&st.draft, a);
                let caps = layout::keycap_rects(&words, right, r.1 + 13);
                for (w, k) in words.iter().zip(caps) {
                    blit_key(out, cache, look, Key::Key { w: k.2, h: k.3, small: false }, k.0, k.1, 1.0);
                    centered(out, (k.0, k.1, k.2, k.3 - 1), w, layout::key_style(), text::KEY, Curve::Light);
                }
            }
        }
        Ctl::Link(l) => {
            let word = if l == layout::Link::MadeBy { "winters27" } else { "github.com/winters27/snapflare" };
            let color = if st.hover == Some(c) { text::PRIMARY } else { text::SUBLINE };
            text_top(out, r.0, r.1 + 1, word, layout::sub_style(), color);
        }
        _ => {}
    }
}

fn ghost(out: &mut dyn PixelWriter, cache: &mut Sprites, look: Look, r: Rect, word: &str, ws: WState) {
    blit_key(out, cache, look, Key::Ghost { w: r.2, h: r.3, state: ws }, r.0, r.1, 1.0);
    let color = if ws == WState::Disabled { text::DISABLED_CONTROL } else { text::GHOST };
    centered(out, r, word, layout::ghost_style(), color, Curve::Light);
}

fn white(out: &mut dyn PixelWriter, cache: &mut Sprites, look: Look, r: Rect, word: &str, ws: WState) {
    blit_key(out, cache, look, Key::White { w: r.2, h: r.3, state: ws }, r.0, r.1, 1.0);
    centered(out, r, word, layout::button_style(), look.scheme.on_white(), Curve::Linear);
}

// ── shortcuts: the system card ──────────────────────────────────────────────

fn system_card(out: &mut dyn PixelWriter, st: &State, cache: &mut Sprites, look: Look, r: Rect) {
    blit_key(out, cache, look, Key::Tile { w: r.2, h: r.3, on: look.glass().tint }, r.0, r.1, 1.0);
    let Some(page) = st.system.page else { return };
    let x = r.0 + layout::ROW_PAD_X;
    let ls = layout::label_style();
    let ss = layout::sub_style();
    let warn = look.scheme.warn();
    let (title, detail, color) = if page.is_windows() {
        let title = "Print Screen and the Snipping Tool".to_owned();
        let detail = match (&st.system.error, st.system.takes, st.system.rival) {
            (Some(e), _, _) => (e.clone(), look.scheme.danger()),
            (None, true, Some(r)) => (format!("Windows and {r} both want Print Screen. Turn off \"{}\".", st.system.switch_name), warn),
            (None, true, None) => (format!("Windows opens the Snipping Tool. Turn off \"{}\".", st.system.switch_name), warn),
            (None, false, Some(r)) => (format!("{r} is running and wants Print Screen too. Quit it to use Snapflare's."), warn),
            (None, false, None) => (format!("Snapflare has Print Screen. \"{}\" is off.", st.system.switch_name), text::SUBLINE),
        };
        (title, detail.0, detail.1)
    } else {
        ("Your desktop's screenshot keys".to_owned(), st.system.error.clone().unwrap_or_else(|| page.line.to_owned()), text::SUBLINE)
    };
    let top = r.1 + 14;
    text_top(out, x, top, &title, ls, text::PRIMARY);
    let room = (r.2 - 2 * layout::ROW_PAD_X - layout::ghost_w(page.button) - 16) as f32;
    text_top(out, x, top + 21, &ui::fit_end(&detail, ss, room), ss, color);
    if page.is_windows() {
        text_top(out, x, top + 39, &ui::fit_end(st.system.switch_page, ss, room), ss, text::HINT);
    }
    let w = layout::ghost_w(page.button);
    let br = (r.0 + r.2 - layout::ROW_PAD_X - w, r.1 + (r.3 - 30) / 2, w, 30);
    ghost(out, cache, look, br, page.button, state_of(st, Ctl::SystemPage));
}

/// Where the system card's button is, for the view to add as a control.
pub(crate) fn system_button(st: &State) -> Option<Rect> {
    let r = st.layout.system?;
    let page = st.system.page?;
    let w = layout::ghost_w(page.button);
    Some((r.0 + r.2 - layout::ROW_PAD_X - w, r.1 + (r.3 - 30) / 2, w, 30))
}

// ── updates ─────────────────────────────────────────────────────────────────

fn notes_style() -> Style { Style::new(12.5, Weight::Regular) }
fn notes_heading() -> Style { Style::new(12.5, Weight::SemiBold) }
const NOTES_LINE: i32 = 19;

fn notes_lines(st: &State) -> Vec<String> {
    let Some(u) = &st.layout.updates else { return Vec::new() };
    let Some(r) = &st.updates.latest else { return Vec::new() };
    let width = |s: &str| ui::width(s, notes_style());
    crate::update_check::wrap_notes(&r.notes, (u.notes.2 - 44) as f32, &width)
}

/// How far the notes can scroll.
pub(crate) fn notes_overflow(st: &State) -> i32 {
    let Some(u) = &st.layout.updates else { return 0 };
    (notes_lines(st).len() as i32 * NOTES_LINE - (u.notes.3 - 28)).max(0)
}

/// The status card's buttons, right to left from the card's right edge.
pub(crate) fn card_buttons(st: &State) -> Vec<(UpdateBtn, Rect, bool)> {
    let Some(u) = &st.layout.updates else { return Vec::new() };
    let c = updates::card(&st.updates);
    // The card's right padding matches the rows': controls end 18 px in.
    let mut x = u.card.0 + u.card.2 - layout::ROW_PAD_X;
    let mid = u.card.1 + u.card.3 / 2;
    let mut out = Vec::new();
    for (i, b) in c.buttons.iter().enumerate().rev() {
        let primary = i == 0 && !matches!(b, UpdateBtn::CheckNow);
        let w = if primary { layout::white_w(b.label()) } else { layout::ghost_w(b.label()) };
        let h = if primary { 32 } else { 30 };
        let r = (x - w, mid - h / 2, w, h);
        out.push((*b, r, primary));
        x -= w + 8;
    }
    out
}

fn updates_page(out: &mut dyn PixelWriter, st: &State, cache: &mut Sprites, look: Look, u: &layout::UpdatesBox) {
    let info = &st.updates;
    text_top(out, layout::MAIN_X + 2, u.facts_y, &updates::facts(info), Style::new(12.5, Weight::Regular).tabular(), text::SUBLINE);
    blit_key(out, cache, look, Key::Tile { w: u.card.2, h: u.card.3, on: look.glass().tint }, u.card.0, u.card.1, 1.0);
    let c = updates::card(info);
    let buttons = card_buttons(st);
    let left_room = buttons.last().map_or(u.card.2 - 32, |(_, r, _)| r.0 - u.card.0 - 32) as f32;
    let x = u.card.0 + layout::ROW_PAD_X;
    let title_color = match c.tone {
        Tone::Plain => text::PRIMARY,
        Tone::Good => text::PRIMARY,
        Tone::Warn => look.scheme.warn(),
        Tone::Danger => look.scheme.danger(),
    };
    let top = u.card.1 + 13;
    // A warning or failure carries a mark, not only a color: a triangle for
    // a warning, a disc for a failure.
    let tx = match c.tone {
        Tone::Warn | Tone::Danger => { mark(out, x, top + 2, 14, c.tone == Tone::Warn, title_color); x + 20 }
        _ => x,
    };
    text_top(out, tx, top, &ui::fit_end(&c.title, layout::label_style(), left_room - (tx - x) as f32), layout::label_style(), title_color);
    match c.progress {
        Some(done) => {
            // One rule for every bar: from the words' end to the control edge.
            let end = text_top(out, x, top + 21, &c.detail, layout::sub_style().tabular(), text::SUBLINE).ceil() as i32;
            let edge = u.card.0 + u.card.2 - layout::ROW_PAD_X;
            progress_bar(out, look, (end + 12, top + 27, (edge - end - 12).max(40), 4), done);
        }
        None => { text_top(out, x, top + 21, &ui::fit_end(&c.detail, layout::sub_style(), left_room), layout::sub_style(), text::SUBLINE); }
    }
    for (b, r, primary) in buttons {
        let ws = state_of(st, Ctl::Update(b));
        if primary { white(out, cache, look, r, b.label(), ws) } else { ghost(out, cache, look, r, b.label(), ws) }
    }
    // The notes pane: a well, the release's notes scrolled, a thin bar.
    blit_key(out, cache, look, Key::Well { w: u.notes.2, h: u.notes.3 }, u.notes.0, u.notes.1, 1.0);
    let lines = notes_lines(st);
    let inner = (u.notes.0 + layout::ROW_PAD_X, u.notes.1 + 14, u.notes.2 - 44, u.notes.3 - 28);
    if lines.is_empty() {
        let msg = if info.latest.is_none() { "Release notes show here after a check." } else { "This release has no notes." };
        text_top(out, inner.0, inner.1, msg, notes_style(), text::HINT);
    }
    let mut clip = Clip { inner: out, rect: (inner.0, inner.1 - 2, inner.2 + 10, inner.3 + 4) };
    for (i, line) in lines.iter().enumerate() {
        let y = inner.1 + i as i32 * NOTES_LINE - st.notes_scroll;
        if y + NOTES_LINE < inner.1 || y > inner.1 + inner.3 { continue; }
        match line.strip_prefix("# ") {
            Some(h) => { ui::draw_top(&mut clip, inner.0 as f32, y, h, notes_heading(), text::PRIMARY, Curve::Light); }
            None => { ui::draw_top(&mut clip, inner.0 as f32, y, line, notes_style(), text::SUBLINE, Curve::Light); }
        }
    }
    let overflow = notes_overflow(st);
    if overflow > 0 {
        let track = (u.notes.0 + u.notes.2 - 10, u.notes.1 + 8, 3, u.notes.3 - 16);
        let all = (lines.len() as i32 * NOTES_LINE).max(1);
        let thumb_h = ((track.3 as f32 * inner.3 as f32 / all as f32) as i32).clamp(24, track.3);
        let thumb_y = track.1 + ((track.3 - thumb_h) as f32 * st.notes_scroll as f32 / overflow as f32) as i32;
        look::lighten(out, track.0, thumb_y, track.2, thumb_h, 0.22);
    }
}

/// A writer that only lets through what falls in `rect`.
struct Clip<'a> { inner: &'a mut dyn PixelWriter, rect: Rect }

impl PixelWriter for Clip<'_> {
    fn size(&self) -> (i32, i32) { self.inner.size() }
    fn read(&self, x: i32, y: i32) -> u32 { self.inner.read(x, y) }
    fn put(&mut self, x: i32, y: i32, c: u32) {
        if layout::inside(self.rect, (x, y)) { self.inner.put(x, y, c); }
    }
    fn cut_out(&self) -> Option<u32> { self.inner.cut_out() }
    fn scale(&self) -> f32 { self.inner.scale() }
    fn device(&mut self) -> Option<&mut dyn PixelWriter> { self.inner.device() }
    fn device_origin(&self) -> (i32, i32) { self.inner.device_origin() }
    fn device_clip(&self) -> (i32, i32, i32, i32) { snapflare_core::pixels::clip_through(&*self.inner, self.rect) }
    fn mismatch(&self) { self.inner.mismatch(); }
}

// ── about ───────────────────────────────────────────────────────────────────

fn about(out: &mut dyn PixelWriter, st: &State, _cache: &mut Sprites, _look: Look) {
    let Some((x, y)) = st.layout.about_logo else { return };
    // The mark's art starts 3 px into its square: shifted so its ink lines
    // up with the words under it.
    let k = out.scale();
    lp::blit(out, strip::logo_at(64, k), x - 3, y, 1.0);
    let mut top = y + 64 + 18;
    text_top(out, x, top, "Snapflare", layout::title_style(), text::PRIMARY);
    top += layout::TITLE_LINE + 4;
    text_top(out, x, top, &format!("Version {}", crate::SHOWN_VERSION), layout::subline_style().tabular(), text::SUBLINE);
    top += 17 + 12;
    text_top(out, x, top, "A snappy screenshot and annotation tool, built in pure Rust.", layout::subline_style(), text::SUBLINE);
}

/// About's plain values, over their tile (the links draw as controls).
fn about_values(out: &mut dyn PixelWriter, st: &State) {
    if let Some(g) = st.layout.groups.last() {
        let right = layout::MAIN_X + layout::MAIN_W - layout::ROW_PAD_X;
        for (i, row) in g.rows.iter().enumerate() {
            let v = match i { 2 => "Apache-2.0", 3 => "FFmpeg, for recording and video", _ => continue };
            let w = ui::width(v, layout::sub_style()).ceil() as i32;
            text_top(out, right - w, row.rect.1 + row.rect.3 / 2 - 8, v, layout::sub_style(), text::SUBLINE);
        }
    }
}

// ── footer, floating things ─────────────────────────────────────────────────

fn footer(out: &mut dyn PixelWriter, st: &State) {
    let y = st.layout.footer_y;
    let fs = layout::footer_style();
    match &st.footer_status {
        Some((msg, failed)) => {
            let color = if *failed { st.look().scheme.danger() } else { text::CAPTION };
            text_top(out, layout::MAIN_X, y, &ui::fit_end(msg, fs, (layout::MAIN_W - 140) as f32), fs, color);
        }
        None => {
            for (c, word, r) in layout::footer_links(y) {
                let color = if st.hover == Some(c) { text::PRIMARY } else { text::SUBLINE };
                text_top(out, r.0, r.1, word, fs, color);
            }
        }
    }
    let v = format!("Snapflare {}", crate::SHOWN_VERSION);
    let w = ui::width(&v, fs.tabular());
    ui::draw_top(out, (layout::MAIN_X + layout::MAIN_W) as f32 - w, y, &v, fs.tabular(), text::CAPTION, Curve::Light);
}

/// The open list's rect for dropdown `d`: under its button, or above it
/// when the window's foot is near.
pub(crate) fn drop_rect(st: &State, d: Drop) -> Option<Rect> {
    let b = rect_of(st, Ctl::Drop(d))?;
    let rows = st.drop_choices(d).len().clamp(1, layout::DROP_MAX_ROWS) as i32;
    let h = rows * DROP_ROW_H + 12;
    let below = b.1 + b.3 + 4;
    // It flips above its button against the page's viewport, and stays in
    // the window either way.
    let foot = st.layout.viewport.1 + st.layout.viewport.3;
    let y = if below + h > foot { (b.1 - 4 - h).max(look::strip::SETTINGS_H + 4) } else { below };
    // Exactly the button's width: its words and check line up with the
    // button's value and chevron.
    Some((b.0, y, b.2, h))
}

/// The list row under `p`, if any (counted from the list's first row, the
/// scrolled-off ones included).
pub(crate) fn drop_item_at(st: &State, d: Drop, p: (i32, i32)) -> Option<usize> {
    let r = drop_rect(st, d)?;
    if !layout::inside(r, p) { return None; }
    let i = (p.1 - r.1 - 6) / DROP_ROW_H;
    let n = st.drop_choices(d).len();
    let rows = n.min(layout::DROP_MAX_ROWS) as i32;
    (0..rows).contains(&i).then(|| st.drop_top + i as usize).filter(|i| *i < n)
}

fn drop_list(out: &mut dyn PixelWriter, st: &State, cache: &mut Sprites, look: Look, d: Drop, hi: usize) {
    let Some(r) = drop_rect(st, d) else { return };
    // Secondary smoked glass (brief, section 9): its shadow, the page under it blurred and
    // smoked with the secondary tint, then its quiet ring lit along the top.
    use look::spectral::snap;
    let (w, h, radius, k) = (r.2 as f32, r.3 as f32, look::radius::MENU, out.scale());
    let (down, blur, shade) = snap::POPOVER_SHADOW;
    let mut shadow = lp::BoxSpec::new(w, h, radius, Rgba::CLEAR, Rgba::CLEAR).at(k);
    shadow.drop = Some((down, blur, Rgba::black(shade)));
    lp::blit(out, &shadow.render(), r.0, r.1, 1.0);
    // The face at the device size of the list's own blocks, so the glass
    // lies exactly where the list's ring and rows are drawn.
    let fd = snapflare_core::dpi::to_device_box(r, k);
    let mut face = Sprite { k, ..Sprite::new(fd.2.max(1) as usize, fd.3.max(1) as usize, 0, 0) };
    face.paint(&Mask::rrect(face.w, face.h, (0.0, 0.0, fd.2 as f32, fd.3 as f32), radius * k), &|_, _| Rgba::white(1.0));
    let tint = if look.black() { look.menu_glass().tint } else { snap::SECONDARY_TINT };
    look::glass::smoke(out, r, &face, tint, snap::POPOVER_TINT, snap::POPOVER_BLUR, true, 1.0);
    let mut ring = lp::BoxSpec::new(w, h, radius, Rgba::CLEAR, Rgba::CLEAR).at(k);
    ring.border = Some((Rgba::white(snap::POPOVER_RING.0), Rgba::white(snap::POPOVER_RING.1)));
    lp::blit(out, &ring.render(), r.0, r.1, 1.0);
    let current = st.drop_index(d);
    let choices = st.drop_choices(d);
    let shown = choices.len().min(layout::DROP_MAX_ROWS);
    for (n, (i, word)) in choices.iter().enumerate().skip(st.drop_top).take(shown).enumerate() {
        let row = (r.0 + 6, r.1 + 6 + n as i32 * DROP_ROW_H, r.2 - 12, DROP_ROW_H);
        if i == hi { blit_key(out, cache, look, Key::Slab { w: row.2, h: row.3 }, row.0, row.1, 1.0); }
        let style = layout::ghost_style();
        let top = row.1 + ((row.3 as f32 - ui::line_height(style)) / 2.0).round() as i32;
        let picked = current == Some(i);
        let color = if picked { text::SELECTED } else { text::MENU };
        // 12 px in from the list's edge, as the button's value is; a long
        // name keeps its end, clear of the check.
        let word = ui::fit_middle(word, style, (r.2 - 12 - 30) as f32);
        ui::draw_top(out, (r.0 + 12) as f32, top, &word, style, color, Curve::Light);
        if picked {
            let mut m = Mask::new_at(12, 12, out.scale());
            strip::stroke(&mut m, (2.5, 6.5), (5.0, 9.0), 1.4);
            strip::stroke(&mut m, (5.0, 9.0), (9.5, 3.5), 1.4);
            // Centered where the button's chevron is (17 px from its right).
            paint_mask(out, &m, r.0 + r.2 - 17 - 6, row.1 + 10, text::SELECTED);
        }
    }
    // A list longer than it shows has a thin thumb at its right edge.
    if choices.len() > shown {
        let track = (r.0 + r.2 - 5, r.1 + 8, 2, r.3 - 16);
        let thumb_h = (track.3 * shown as i32 / choices.len() as i32).max(16);
        let y = track.1 + (track.3 - thumb_h) * st.drop_top as i32 / (choices.len() - shown) as i32;
        look::lighten(out, track.0, y, track.2, thumb_h, 0.18);
    }
}

fn tip(out: &mut dyn PixelWriter, st: &State, _cache: &mut Sprites, look: Look) {
    let Some(Ctl::Swatch(s)) = st.hover else { return };
    if st.hover_since.elapsed() < super::view::TIP_DELAY { return; }
    let Some(r) = rect_of(st, Ctl::Swatch(s)) else { return };
    let style = Style::new(12.5, Weight::Medium);
    let w = ui::width(s.name(), style).ceil() as i32 + 20;
    let tr = (r.0 + r.2 / 2 - w / 2, r.1 - 36, w, 28);
    let (t, b) = look.menu_body();
    let mut spec = lp::BoxSpec::new(tr.2 as f32, tr.3 as f32, look::radius::ROW, Rgba::hex(t), Rgba::hex(b)).at(out.scale());
    spec.border = Some((Rgba::white(0.08), Rgba::white(0.16)));
    spec.drop = Some((6, 12.0, Rgba::black(0.5)));
    lp::blit(out, &spec.render(), tr.0, tr.1, 1.0);
    centered(out, tr, s.name(), style, text::PRIMARY, Curve::Light);
}

fn focus_ring(out: &mut dyn PixelWriter, st: &State, cache: &mut Sprites, look: Look) {
    if !st.focus_visible { return; }
    let Some(f) = st.focus else { return };
    let r = match f {
        Ctl::Seg(seg, _) => {
            let segs: Vec<Rect> = st.layout.ctls.iter().filter(|(c, _)| matches!(c, Ctl::Seg(s, _) if *s == seg)).map(|(_, r)| *r).collect();
            match (segs.first(), segs.last()) { (Some(a), Some(b)) => (a.0 - 4, a.1 - 4, b.0 + b.2 - a.0 + 8, 34), _ => return }
        }
        Ctl::Update(b) => match card_buttons(st).into_iter().find(|(k, _, _)| *k == b) { Some((_, r, _)) => r, None => return },
        Ctl::SystemPage => match system_button(st) { Some(r) => r, None => return },
        c => match rect_of(st, c) { Some(r) => r, None => return },
    };
    let radius = match f { Ctl::Swatch(_) => 11, Ctl::Switch(_) => 11, Ctl::Nav(_) => 6, _ => look::spectral::snap::radius::CONTROL as i32 };
    // A page's control shows its ring only inside the viewport.
    let r = if f == Ctl::More { (r.0 + 3, r.1 + 3, r.2 - 6, r.3 - 6) } else { r };
    if f.on_page() {
        let mut clip = Clip { inner: out, rect: st.layout.viewport };
        blit_key(&mut clip, cache, look, Key::FocusRing { w: r.2, h: r.3, r: radius }, r.0, r.1, 1.0);
    } else {
        blit_key(out, cache, look, Key::FocusRing { w: r.2, h: r.3, r: radius }, r.0, r.1, 1.0);
    }
}

