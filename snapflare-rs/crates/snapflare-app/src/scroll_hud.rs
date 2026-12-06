//! What shows while a scrolling capture runs: the area in the reading look
//! of TEXT and QR (a dashed 1 px frame with solid corner brackets), a tag
//! over it saying "Scrolling capture" after its glyph, the words busy (white
//! with the spectrum passing through them, the live state of the capture),
//! and the height so far counting up, and under it how to finish (or, after
//! a scroll too fast to follow, to scroll back a little).
//!
//! One window around the area, cut to the frame and the two tags so the page
//! itself shows through and gets the wheel; clicks go through it, it never
//! takes focus, and it is kept out of captures (on Windows), so the frames
//! being stitched never show it. The tags are the overlay's tags drawn
//! solid (Secondary graphite with the quiet ring, no light): a cut window
//! has nothing behind it to blur.

use std::num::NonZeroU32;
use std::rc::Rc;
use std::time::Instant;

use anyhow::{anyhow, Result};
use snapflare_core::pixels::Pixels;
use snapflare_core::text::ui::{self, Curve, Style, Weight};
use softbuffer::{Context, Surface};
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event_loop::ActiveEventLoop;
use winit::window::{Window, WindowAttributes, WindowId, WindowLevel};

use crate::look::busy::{self, Glyph};
use crate::look::paint::{self as lp, BoxSpec, Rgba};
use crate::look::spectral as sp;
use crate::look::text;
use crate::window_shape::inside_rounded;

/// A tag's height and corner, as the reading look's, and the room between
/// it and the frame.
const TAG_H: i32 = 26;
const TAG_RADIUS: i32 = 6;
const TAG_PAD_X: i32 = 10;
const GAP: i32 = 10;
/// How far the frame reaches outside the area: its line one pixel out, the
/// corner brackets one more.
const OUT: i32 = 2;
/// The brackets' arms along the frame.
const ARM: i32 = 12;
/// The top tag's busy words, and the count after them a step quieter.
const BUSY: &str = "Scrolling capture";
const DOT: &str = " \u{00B7} ";
const HINT: &str = "Scroll the page // [Enter] or click to finish // [Esc] to cancel";
const LOST_HINT: &str = "Too fast to follow: scroll back a little";
/// The count's widest, so the tag holds still as it counts up.
const WIDEST_COUNT: &str = "999,999 px";

/// The frame's dashes and the gaps between them: light and dark, so the
/// line reads on a light page and a dark one alike.
const DASH: u32 = 0xE6E6E6;
const DASH_GAP: u32 = sp::CANVAS;
const BRACKET: u32 = 0xFFFFFF;

fn busy_style() -> Style { Style::new(12.5, Weight::SemiBold) }
fn count_style() -> Style { Style::new(12.5, Weight::Medium).tabular() }
fn width(s: &str, style: Style) -> i32 { ui::width(s, style).ceil() as i32 }

/// Between the glyph and the words.
const GLYPH_GAP: i32 = 8;
/// The lost hint's warning mark and the room after it.
const MARK: i32 = 14;
const MARK_ROOM: i32 = MARK + 6;

/// How wide the lower tag is for its line (`lost`: the scroll-back one).
fn hint_w(lost: bool) -> i32 {
    let words = if lost { MARK_ROOM + width(LOST_HINT, crate::editor::glass::tip_style()) } else { crate::editor::glass::label_width(HINT) };
    words + 2 * TAG_PAD_X
}

/// How wide the upper tag is: the glyph, the words and the widest count.
fn top_w() -> i32 {
    2 * TAG_PAD_X + busy::GLYPH + GLYPH_GAP + width(BUSY, busy_style()) + width(&format!("{DOT}{WIDEST_COUNT}"), count_style())
}

/// A tag length at the tags' scale `s`, in device pixels. The window and
/// the frame around the area are device pixels (they frame captured ones);
/// only the tags are drawn at the area's screen's scale.
fn d(v: i32, s: f32) -> i32 { snapflare_core::dpi::to_device(v as f32, s) }

/// What the window's layout is worked out from: the area being captured
/// (desktop pixels), its screen's work area (left, top, right, bottom), and
/// the tags' scale.
#[derive(Debug, Clone, Copy)]
struct Place {
    area: (i32, i32, i32, i32),
    work: (i32, i32, i32, i32),
    s: f32,
}

/// The window's place on the desktop, the area's place inside it, and the
/// upper and lower tags' corners inside it.
type Layout = ((i32, i32, i32, i32), (i32, i32), (i32, i32), (i32, i32));

/// The window's place on the desktop, the area's place inside it, and the
/// two tags' corners inside it. The tags sit above and below the area, on
/// the frame's line, when its screen has room there; with none (a capture
/// as tall as its screen) just inside the area's top and bottom (the HUD is
/// kept out of every capture and lets the pointer through, so a tag there
/// hides nothing from the stitch); and slid in from the screen's sides. So
/// every tag is always on the area's own screen (Brandon 2026-11-29: tags
/// that "clip off of the screen area"; the lower one fell below a portrait
/// screen's foot).
fn geometry(p: Place) -> Layout {
    let Place { area: (x, y, w, h), work: (left, top, right, bottom), s } = p;
    let (th, gap) = (d(TAG_H, s), d(GAP, s));
    // The lower tag is laid out for the wider of its two lines, so it never
    // moves when the line changes.
    let (upper_w, lower_w) = (d(top_w(), s), d(hint_w(false).max(hint_w(true)), s));
    let along = |tw: i32| (x - 1).clamp(left, (right - tw).max(left));
    // Inside, against the part of the area its screen shows (an area can
    // reach past the work area, under the taskbar or onto a taller screen).
    let upper_y = if y - OUT - gap - th >= top { y - OUT - gap - th } else { y.max(top) + gap };
    let lower_y = if y + h + OUT + gap + th <= bottom { y + h + OUT + gap } else { (y + h).min(bottom) - gap - th };
    let (upper_x, lower_x) = (along(upper_w), along(lower_w));
    let (wx, wy) = ((x - OUT).min(upper_x).min(lower_x), (y - OUT).min(upper_y));
    let wr = (x + w + OUT).max(upper_x + upper_w).max(lower_x + lower_w);
    let wb = (y + h + OUT).max(upper_y + th).max(lower_y + th);
    ((wx, wy, wr - wx, wb - wy), (x - wx, y - wy), (upper_x - wx, upper_y - wy), (lower_x - wx, lower_y - wy))
}

pub struct ScrollHud {
    window: Rc<Window>,
    _ctx: Context<Rc<Window>>,
    surface: Surface<Rc<Window>, Rc<Window>>,
    /// The area, its screen's work area, and the tags' scale (the screen
    /// under the area's middle).
    place: Place,
    height: u32,
    /// The last scroll was too fast to follow.
    lost: bool,
    /// The line the window's shape is cut for.
    cut_lost: bool,
    opened: Instant,
    /// The busy words' sweep frame last drawn (`busy::frame_key`).
    drawn_sweep: u32,
    /// The window's whole look changed since it was last drawn (its height,
    /// its lost line, its size): the next frame draws it all, not only the
    /// sweep's tag.
    whole: bool,
}

impl ScrollHud {
    pub fn new(loop_target: &ActiveEventLoop, area: (i32, i32, i32, i32)) -> Result<Self> {
        let middle = (area.0 + area.2 / 2, area.1 + area.3 / 2);
        let place = Place { area, work: crate::tray_menu::work_area(loop_target, middle), s: crate::toast::scale_for(middle) };
        let ((wx, wy, ww, wh), _, _, _) = geometry(place);
        let attrs = WindowAttributes::default()
            .with_title("Snapflare")
            .with_decorations(false)
            .with_resizable(false)
            .with_active(false)
            .with_visible(false)
            .with_inner_size(PhysicalSize::new(ww as u32, wh as u32))
            .with_position(PhysicalPosition::new(wx, wy))
            .with_window_level(WindowLevel::AlwaysOnTop);
        #[cfg(windows)]
        let attrs = {
            use winit::platform::windows::WindowAttributesExtWindows;
            attrs.with_skip_taskbar(true)
        };
        let window = loop_target.create_window(attrs).map(Rc::new)
            .map_err(|e| anyhow!("create_window (scroll hud): {e}"))?;
        // Windows stretches a window that lands on a screen of another scale
        // than the main one's (probe 2026-11-29): it frames the captured area
        // to the pixel, so it is asked back to its size before its cut.
        let want = PhysicalSize::new(ww as u32, wh as u32);
        if window.inner_size() != want { let _ = window.request_inner_size(want); }
        let _ = window.set_cursor_hittest(false);
        // Click-through makes it a layered window, which shows nothing
        // until it is given an opacity.
        #[cfg(windows)]
        crate::toast::set_opacity(&window, 255);
        #[cfg(windows)]
        let _ = crate::recording_indicator::exclude_from_capture(&window);
        crate::window_shape::strip_frame(&window);
        crate::window_shape::apply(&window, &shape(place, false));
        crate::reveal::cloak(&window);
        window.set_visible(true);
        let ctx = Context::new(window.clone()).map_err(|e| anyhow!("softbuffer Context::new (scroll hud): {e}"))?;
        let surface = Surface::new(&ctx, window.clone()).map_err(|e| anyhow!("softbuffer Surface::new (scroll hud): {e}"))?;
        let mut me = ScrollHud { window, _ctx: ctx, surface, place, height: area.3 as u32, lost: false, cut_lost: false,
                                 opened: Instant::now(), drawn_sweep: 0, whole: true };
        me.redraw();
        crate::reveal::uncloak(&me.window);
        Ok(me)
    }

    pub fn window_id(&self) -> WindowId { self.window.id() }

    /// The stitched picture is this tall now.
    pub fn set_height(&mut self, h: u32) {
        if h != self.height { self.height = h; self.whole = true; self.window.request_redraw(); }
    }

    /// Too fast to follow (`true`), or following again.
    pub fn set_lost(&mut self, lost: bool) {
        if lost != self.lost { self.lost = lost; self.whole = true; self.window.request_redraw(); }
    }

    /// The busy words' band moves on.
    pub fn tick(&mut self) {
        if busy::frame_key(self.opened.elapsed()) != self.drawn_sweep { self.window.request_redraw(); }
    }

    /// The band's next frame (none while Windows animations are off).
    pub fn next_frame_change(&self, now: Instant) -> Option<Instant> {
        busy::next_change(self.opened, now)
    }

    pub fn redraw(&mut self) {
        let phys = self.window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(phys.width), NonZeroU32::new(phys.height)) else { return };
        if self.surface.resize(w, h).is_err() { return; }
        let t = self.opened.elapsed();
        self.drawn_sweep = busy::frame_key(t);
        let sweep = busy::sweep(t);
        let Ok(mut buf) = self.surface.buffer_mut() else { return };
        // Only the band moved, and the buffer still holds the last frame:
        // the top tag alone is drawn again and presented.
        if !self.whole && self.cut_lost == self.lost && buf.age() > 0 {
            let (uw, uh) = (w.get() as usize, h.get() as usize);
            let (t, _) = tags(self.place, self.lost);
            draw_top_tag(&mut buf, uw, uh, t, self.height, sweep, self.place.s);
            let (dw, dh, _) = tag_px(t.2, self.place.s);
            let damage = |v: i32, max: u32| (v.max(0) as u32).min(max);
            let (x0, y0) = (damage(t.0, w.get()), damage(t.1, h.get()));
            let (x1, y1) = (damage(t.0 + dw, w.get()), damage(t.1 + dh, h.get()));
            if let (Some(rw), Some(rh)) = (NonZeroU32::new(x1 - x0), NonZeroU32::new(y1 - y0)) {
                let _ = buf.present_with_damage(&[softbuffer::Rect { x: x0, y: y0, width: rw, height: rh }]);
            }
            return;
        }
        self.whole = false;
        draw(&mut buf, w.get() as usize, h.get() as usize, self.place, self.height, self.lost, sweep);
        // The lower tag is re-cut to its line's width when the line changes,
        // just before the frame that draws it.
        if self.cut_lost != self.lost {
            crate::window_shape::apply(&self.window, &shape(self.place, self.lost));
            self.cut_lost = self.lost;
        }
        let _ = buf.present();
    }
}

/// How tall it is so far, thousands grouped: `4,210 px`.
pub fn count(height: u32) -> String {
    let n = height.to_string();
    let mut grouped = String::new();
    for (i, c) in n.chars().enumerate() {
        if i > 0 && (n.len() - i).is_multiple_of(3) { grouped.push(','); }
        grouped.push(c);
    }
    format!("{grouped} px")
}

/// Where the two tags go in the window: (x, y, w) each, their corners in
/// device pixels and their width logical (they are drawn at `s`); the lower
/// one as wide as its line (`lost` or not).
fn tags(p: Place, lost: bool) -> ((i32, i32, i32), (i32, i32, i32)) {
    let (_, _, (ux, uy), (lx, ly)) = geometry(p);
    ((ux, uy, top_w()), (lx, ly, hint_w(lost)))
}

/// The frame's corner brackets as `(x, y, w, h)` and colour: two arms at each
/// corner, 2 px thick, all outside the area: white on the line's row, dark on
/// the row outside it, so a corner reads on a light page and a dark one.
fn brackets(p: Place) -> Vec<((i32, i32, i32, i32), u32)> {
    let (_, (ax, ay), _, _) = geometry(p);
    let (aw, ah) = (p.area.2, p.area.3);
    let arm = ARM.min(aw / 2 + 2).min(ah / 2 + 2);
    // The line's own rows and columns, and the ones outside them.
    let (lo, li, to, ti) = (ax - 2, ax - 1, ay - 2, ay - 1);
    let (ri, ro, bi, bo) = (ax + aw, ax + aw + 1, ay + ah, ay + ah + 1);
    let mut out = Vec::new();
    for (row_in, row_out, col_in, col_out, down, right) in
        [(ti, to, li, lo, true, true), (ti, to, ri, ro, true, false), (bi, bo, li, lo, false, true), (bi, bo, ri, ro, false, false)]
    {
        // Along the frame from the corner's outer point, the outer row and
        // column dark, then the line's own row and column white over them.
        let x0 = if right { lo } else { ro + 1 - arm };
        let y0 = if down { to } else { bo + 1 - arm };
        out.push(((x0, row_out, arm, 1), DASH_GAP));
        out.push(((col_out, y0, 1, arm), DASH_GAP));
        let (xi, yi) = (if right { li } else { ro + 1 - arm }, if down { ti } else { bo + 1 - arm });
        let (wi, hi) = (arm - 1, arm - 1);
        out.push(((xi, row_in, wi, 1), BRACKET));
        out.push(((col_in, yi, 1, hi), BRACKET));
    }
    out
}

/// A tag's device size and corner radius at `s`.
fn tag_px(tw: i32, s: f32) -> (i32, i32, i32) { (d(tw, s), d(TAG_H, s), d(TAG_RADIUS, s)) }

/// A tag at `(x, y)`, `w` wide (logical), as window-shape corners: its
/// rounded box at `s`.
fn tag_shape((x, y, w): (i32, i32, i32), s: f32) -> Vec<crate::window_shape::Rect> {
    let (tw, th, r) = tag_px(w, s);
    crate::window_shape::rounded(tw, th, r).into_iter().map(|(x0, y0, x1, y1)| (x + x0, y + y0, x + x1, y + y1)).collect()
}

/// The window's shape: the frame's line and brackets around the area (not
/// the area), and the tags (the lower one cut to its line).
fn shape(p: Place, lost: bool) -> Vec<crate::window_shape::Rect> {
    let (_, (ax, ay), _, _) = geometry(p);
    let (_, _, w, h) = p.area;
    let s = p.s;
    let (t, b) = tags(p, lost);
    let (fx, fy, fw, fh) = (ax - 1, ay - 1, w + 2, h + 2);
    // `window_shape` takes corners, `(x0, y0, x1, y1)`; these are laid out
    // as `(x, y, w, h)` (as `(x, y, w, h)` they cut the window to slivers
    // and nothing showed while scrolling, 2026-11-20).
    let corners = |(x, y, w, h): (i32, i32, i32, i32)| (x, y, x + w, y + h);
    let mut out: Vec<crate::window_shape::Rect> = [(fx, fy, fw, 1), (fx, fy + fh - 1, fw, 1), (fx, fy, 1, fh), (fx + fw - 1, fy, 1, fh)]
        .into_iter().chain(brackets(p).into_iter().map(|(r, _)| r)).map(corners).collect();
    out.extend(tag_shape(t, s));
    out.extend(tag_shape(b, s));
    out
}

fn fill(buf: &mut [u32], w: usize, h: usize, (x, y, rw, rh): (i32, i32, i32, i32), c: u32) {
    for yy in y.max(0)..(y + rh).min(h as i32) {
        for xx in x.max(0)..(x + rw).min(w as i32) { buf[yy as usize * w + xx as usize] = c; }
    }
}

/// A tag's face at `(x, y)` (device pixels), `w` wide (logical) at `s`:
/// Secondary graphite, solid, in the quiet ring lit a little along its top
/// (as the toast's), cut to its corners.
fn tag(buf: &mut [u32], w: usize, h: usize, (x, y, tw): (i32, i32, i32), s: f32) {
    // The overlay's glass, solid (one family with the capture overlay's panels).
    let tint = sp::snap::OVERLAY_TINT;
    let (dw, dh, r) = tag_px(tw, s);
    fill(buf, w, h, (x, y, dw, dh), tint);
    let mut face = BoxSpec::new(tw as f32, TAG_H as f32, TAG_RADIUS as f32, Rgba::hex(tint), Rgba::hex(tint)).at(s);
    face.border = Some((Rgba::hex(sp::BORDER), Rgba::hex(sp::EDGE_LIT)));
    // Made in the window's own (device) pixels.
    let mut face = face.render();
    face.k = 1.0;
    lp::blit(&mut Pixels::new(buf, w, h), &face, x, y, 1.0);
    // Nothing outside the rounded corners: the window is cut there.
    for yy in 0..dh {
        for xx in 0..dw {
            if !inside_rounded(xx, yy, dw, dh, r) { fill(buf, w, h, (x + xx, y + yy, 1, 1), 0); }
        }
    }
}

/// The top tag at `t`, face and all: the glyph, the busy words (the band
/// through them per `sweep`) and the height so far a step quieter, drawn at
/// `s` with its corner on the tag's device corner.
fn draw_top_tag(buf: &mut [u32], w: usize, h: usize, t: (i32, i32, i32), height: u32, sweep: Option<f32>, s: f32) {
    tag(buf, w, h, t, s);
    let mut out = Pixels::new(buf, w, h);
    crate::editor::glass::at_device(&mut out, s, (t.0, t.1), (t.2, TAG_H), |out, (tx, ty)| {
        let mid = ty + TAG_H / 2;
        let line_top = |style: Style| mid - (ui::line_height(style) / 2.0).round() as i32;
        let gx = tx + TAG_PAD_X;
        busy::glyph(out, Glyph::Scroll, (gx, mid - busy::GLYPH / 2), busy::GLYPH as usize, text::PRIMARY);
        let x = gx + busy::GLYPH + GLYPH_GAP;
        let pen = x as f32 + busy::draw_top(out, x as f32, line_top(busy_style()), BUSY, busy_style(), text::PRIMARY, sweep);
        let count = format!("{DOT}{}", count(height));
        ui::draw_top(out, pen.ceil(), line_top(count_style()), &count, count_style(), text::SUBLINE, Curve::Light);
    });
}

fn draw(buf: &mut [u32], w: usize, h: usize, p: Place, height: u32, lost: bool, sweep: Option<f32>) {
    buf.fill(0);
    let (_, (ax, ay), _, _) = geometry(p);
    let (_, _, aw, ah) = p.area;
    let s = p.s;
    // The frame just outside the area: three pixels on and three off,
    // counted along it from its top left, light dashes and dark gaps.
    let (fx, fy, fw, fh) = (ax - 1, ay - 1, aw + 2, ah + 2);
    let dash = |i: i32| if (i / 3) % 2 == 0 { DASH } else { DASH_GAP };
    for i in 0..fw {
        fill(buf, w, h, (fx + i, fy, 1, 1), dash(i));
        fill(buf, w, h, (fx + i, fy + fh - 1, 1, 1), dash(i));
    }
    for i in 0..fh {
        fill(buf, w, h, (fx, fy + i, 1, 1), dash(i));
        fill(buf, w, h, (fx + fw - 1, fy + i, 1, 1), dash(i));
    }
    for (r, c) in brackets(p) { fill(buf, w, h, r, c); }

    let (t, b) = tags(p, lost);
    draw_top_tag(buf, w, h, t, height, sweep, s);
    tag(buf, w, h, b, s);
    let mut out = Pixels::new(buf, w, h);
    // The bottom tag: how to finish, its keys as the editor's keycaps; or,
    // lost, what to do in the warning colour after its mark.
    crate::editor::glass::at_device(&mut out, s, (b.0, b.1), (b.2, TAG_H), |out, (bx, by)| {
        let mid = by + TAG_H / 2;
        if lost {
            let warn = crate::look::Scheme::Mono.warn();
            crate::settings_form::paint::mark(out, bx + TAG_PAD_X, mid - MARK / 2, MARK as usize, true, warn);
            let ts = crate::editor::glass::tip_style();
            let top = mid - (ui::line_height(ts) / 2.0).round() as i32;
            ui::draw_top(out, (bx + TAG_PAD_X + MARK_ROOM) as f32, top, LOST_HINT, ts, warn, Curve::Light);
        } else {
            crate::editor::glass::draw_label(out, bx + TAG_PAD_X, mid, HINT, text::SUBLINE);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_count_groups_thousands() {
        assert_eq!(count(480), "480 px");
        assert_eq!(count(10_791), "10,791 px");
        assert_eq!(count(1_234_567), "1,234,567 px");
    }

    /// A work area with room for the tags on every side.
    const ROOMY: (i32, i32, i32, i32) = (-100_000, -100_000, 100_000, 100_000);

    fn at(area: (i32, i32, i32, i32), s: f32) -> Place { Place { area, work: ROOMY, s } }

    /// Brandon's screens (2026-11-29): the 200 % portrait one left of the
    /// main one, both with a taskbar along the bottom. A capture as tall as
    /// the portrait screen, one against the main screen's top, its bottom,
    /// its right edge or a corner: every tag lands on the area's own work
    /// area, and the window still holds both tags.
    #[test]
    fn every_tag_lands_on_the_areas_own_screen() {
        let portrait = (-1800, 0, 0, 2784);
        let main = (0, 0, 3840, 2088);
        for (work, s, area) in [
            (portrait, 2.0, (-1800, 0, 1800, 2784)), (portrait, 2.0, (-1800, 2400, 900, 384)), (portrait, 2.0, (-260, 40, 260, 900)),
            (main, 1.5, (0, 0, 3840, 2088)), (main, 1.5, (100, 3, 900, 700)), (main, 1.5, (3500, 1500, 340, 588)), (main, 1.5, (3780, 600, 60, 300)),
        ] {
            let p = Place { area, work, s };
            let ((wx, wy, ww, wh), _, _, _) = geometry(p);
            for lost in [false, true] {
                let (t, b) = tags(p, lost);
                for (x, y, w) in [t, b] {
                    let (dx, dy) = (wx + x, wy + y);
                    let on = dx >= work.0 && dy >= work.1 && dx + d(w, s) <= work.2 && dy + d(TAG_H, s) <= work.3;
                    assert!(on, "{area:?} at {s}: a tag at ({dx}, {dy}) leaves {work:?}");
                    assert!(x >= 0 && y >= 0 && x + d(w, s) <= ww && y + d(TAG_H, s) <= wh, "{area:?}: a tag leaves the window");
                }
            }
        }
    }

    #[test]
    fn the_window_is_wide_enough_for_the_hint_over_a_narrow_area() {
        let area = (300, 300, 60, 200);
        for s in [1.0, 1.5, 2.0] {
            let ((_, _, ww, _), _, _, _) = geometry(at(area, s));
            for lost in [false, true] {
                let (t, b) = tags(at(area, s), lost);
                for (x, _, w) in [t, b] {
                    assert!(x + d(w, s) <= ww, "a tag ends inside the window at {s}: {} > {ww}", x + d(w, s));
                }
            }
        }
    }

    #[test]
    fn the_window_leaves_the_area_itself_uncovered() {
        for area in [(500, 300, 800, 600), (100, 5, 400, 300), (40, 60, 8, 8)] {
            let ((wx, wy, _, _), _, _, _) = geometry(at(area, 1.0));
            for (x0, y0, x1, y1) in shape(at(area, 1.0), false).into_iter().chain(shape(at(area, 1.0), true)) {
                assert!(x1 > x0 && y1 > y0, "a shape rectangle is corners, not a size: {:?}", (x0, y0, x1, y1));
                // In desktop pixels, no shape rectangle reaches into the area.
                let (dx0, dy0, dx1, dy1) = (wx + x0, wy + y0, wx + x1, wy + y1);
                let inside_x = dx0 < area.0 + area.2 && dx1 > area.0;
                let inside_y = dy0 < area.1 + area.3 && dy1 > area.1;
                assert!(!(inside_x && inside_y), "{:?} covers part of {area:?}", (dx0, dy0, dx1, dy1));
            }
            assert!(shape(at(area, 1.0), false).len() <= crate::window_shape::MAX_RECTS, "the shape stays exact");
        }
    }

    #[test]
    fn everything_drawn_is_inside_the_window_shape() {
        // Nothing showed while scrolling when the shape was cut wrong
        // (2026-11-20): every lit pixel must be one the shape keeps, and the
        // shape keeps nothing left undrawn. At 100 % and at the 4K's and the
        // portrait screen's scales.
        for (area, s) in [((500, 300, 800, 600), 1.0f32), ((100, 5, 400, 300), 1.0), ((500, 300, 800, 600), 1.5), ((100, 5, 400, 300), 2.0)] {
            for lost in [false, true] {
                let ((_, _, ww, wh), _, _, _) = geometry(at(area, s));
                let (w, h) = (ww as usize, wh as usize);
                let mut buf = vec![0u32; w * h];
                draw(&mut buf, w, h, at(area, s), 12_345, lost, Some(0.5));
                let shaped = shape(at(area, s), lost);
                assert!(shaped.len() <= crate::window_shape::MAX_RECTS, "the shape stays exact at {s}");
                let kept = |x: i32, y: i32| shaped.iter().any(|(x0, y0, x1, y1)| x >= *x0 && x < *x1 && y >= *y0 && y < *y1);
                let mut lit = 0;
                for y in 0..h { for x in 0..w {
                    let (xi, yi) = (x as i32, y as i32);
                    if buf[y * w + x] == 0 {
                        assert!(!kept(xi, yi), "{area:?}: kept pixel ({x}, {y}) is undrawn");
                        continue;
                    }
                    lit += 1;
                    assert!(kept(xi, yi), "{area:?}: drawn pixel ({x}, {y}) is cut away");
                } }
                assert!(lit > 1000, "the frame and both tags are drawn");
            }
        }
    }

    /// The sweep changes nothing but the busy words, and the tag-only
    /// redraw paints the same pixels a whole redraw does: the top tag's box
    /// drawn again over the last frame matches the whole frame drawn new.
    #[test]
    fn the_sweep_moves_nothing_but_the_busy_words() {
        for s in [1.0f32, 1.5] {
            let area = at((200, 200, 520, 300), s);
            let ((_, _, ww, wh), _, _, _) = geometry(area);
            let (w, h) = (ww as usize, wh as usize);
            let (mut rest, mut mid) = (vec![0u32; w * h], vec![0u32; w * h]);
            draw(&mut rest, w, h, area, 4_210, false, None);
            draw(&mut mid, w, h, area, 4_210, false, Some(0.5));
            let (t, _) = tags(area, false);
            let x0 = t.0 + d(TAG_PAD_X + busy::GLYPH + GLYPH_GAP, s);
            let x1 = x0 + d(width(BUSY, busy_style()) + 2, s);
            for y in 0..h { for x in 0..w {
                if rest[y * w + x] != mid[y * w + x] {
                    assert!((x0..x1).contains(&(x as i32)), "({x}, {y}) changed with the sweep at {s}");
                }
            } }
            assert_ne!(rest, mid, "the band shows mid-pass");
            // Only the tag again, over the resting frame.
            draw_top_tag(&mut rest, w, h, t, 4_210, Some(0.5), s);
            assert_eq!(rest, mid, "the tag alone redraws to the whole frame's pixels at {s}");
        }
    }

    #[test]
    fn the_tag_says_scrolling_capture_in_plain_words() {
        assert!(!BUSY.contains('>'));
        assert_eq!(format!("{BUSY}{DOT}{}", count(4_210)), "Scrolling capture \u{00B7} 4,210 px");
    }

    /// The HUD over a striped page, each state, for the polish pass:
    /// `target/renders/scroll-hud-*.png`.
    #[test]
    #[ignore]
    fn scroll_hud_renders() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/renders");
        std::fs::create_dir_all(&dir).unwrap();
        type Case = (&'static str, (i32, i32, i32, i32), bool, Option<f32>, u32, u32);
        let cases: [Case; 5] = [
            ("light", (200, 200, 520, 300), false, Some(0.45), 0xF4F4F6, 0xFFFFFF),
            ("light-resting", (200, 200, 520, 300), false, None, 0xF4F4F6, 0xFFFFFF),
            ("dark", (200, 200, 520, 300), false, Some(0.45), 0x1E1F22, 0x2B2D31),
            ("lost", (200, 200, 520, 300), true, Some(0.7), 0xF4F4F6, 0xFFFFFF),
            ("top-of-screen", (200, 4, 520, 300), false, Some(0.3), 0x1E1F22, 0x2B2D31),
        ];
        for ((name, at, lost, sweep, stripe_a, stripe_b), s) in cases.into_iter().flat_map(|c| [(c, 1.0f32), (c, 1.5), (c, 2.0)]) {
            let name = if s == 1.0 { name.to_owned() } else { format!("{name}@{}", (s * 100.0).round()) };
            // The top of the screen at y 0, as on Brandon's screens.
            let place = Place { area: at, work: (-100_000, 0, 100_000, 100_000), s };
            let ((_, _, ww, wh), (ax, ay), _, _) = geometry(place);
            let (w, h) = (ww as usize, wh as usize);
            let mut buf = vec![0u32; w * h];
            draw(&mut buf, w, h, place, 4210, lost, sweep);
            let shaped = shape(place, lost);
            // The window with 30 px of the page around it.
            const M: i32 = 30;
            let img = image::RgbImage::from_fn(w as u32 + 2 * M as u32, h as u32 + 2 * M as u32, |x, y| {
                let (xi, yi) = (x as i32 - M, y as i32 - M);
                let inside = shaped.iter().any(|(x0, y0, x1, y1)| xi >= *x0 && xi < *x1 && yi >= *y0 && yi < *y1);
                // The page around and through the hole: stripes of text-like rows.
                let page = if ((yi - ay).div_euclid(22)) % 2 == 0 { stripe_a } else { stripe_b };
                let page = if (xi - ax).rem_euclid(90) < 60 && (yi - ay).rem_euclid(22) == 11 { snapflare_core::pixels::mix(page, 0x808080, 160) } else { page };
                let p = if inside { buf[yi as usize * w + xi as usize] } else { page };
                image::Rgb([(p >> 16) as u8, (p >> 8) as u8, p as u8])
            });
            img.save(dir.join(format!("scroll-hud-{name}.png"))).unwrap();
        }
    }
}
