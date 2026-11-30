//! The toast: a short note that something happened where nothing else on
//! screen says so (board: Editor). A copy ("Copied to clipboard", the
//! picture's size), a read ("Copied 3 lines of text", "Opened github.com")
//! or a read that found nothing (the warn variant).
//!
//! A small glass window with a check or warning tile, a title, a detail
//! and a faint rainbow hairline along its foot. It never takes focus or
//! clicks, stays out of screenshots and recordings (Windows), fades in and
//! out (Windows) and closes itself.

use std::num::NonZeroU32;
use std::rc::Rc;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use snapflare_core::pixels::{mix, PixelWriter, Pixels};
use snapflare_core::text::ui::{self, Curve, Style, Weight};
use softbuffer::{Context, Surface};
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event_loop::ActiveEventLoop;
use winit::window::{Window, WindowAttributes, WindowId, WindowLevel};

use crate::look::paint::{self as lp, BoxSpec, Mask, Rgba};

const FADE_IN: Duration = Duration::from_millis(120);
const HOLD: Duration = Duration::from_millis(1400);
const FADE_OUT: Duration = Duration::from_millis(300);

/// The board's toast: 14 px top and bottom, 16 px at the sides, a 34 px
/// tile, 12 px to the words.
const PAD_X: i32 = 16;
const TILE: i32 = 34;
const TEXT_X: i32 = PAD_X + TILE + 12;
const HEIGHT: i32 = 14 + TILE + 14;
const MIN_W: i32 = 240;
const MAX_W: i32 = 380;
const RADIUS: i32 = 10;

/// The corners drawn: rounded where the window can be cut to them, square
/// where it can't (macOS, Wayland), so no dark corner shows outside a
/// rounded border.
fn corners() -> i32 { corners_for(crate::window_shape::supported()) }

fn corners_for(shapes: bool) -> i32 { if shapes { RADIUS } else { 0 } }

fn title_style() -> Style { Style::new(13.5, Weight::SemiBold) }
fn detail_style() -> Style { Style::new(12.0, Weight::Regular) }

/// What a toast says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub title: String,
    pub detail: Option<String>,
    /// Nothing was done (no text found, the read failed): a warning tile.
    pub warn: bool,
}

impl Notice {
    /// A picture on the clipboard, `size` as it was copied (frame included).
    pub fn copied(size: (u32, u32)) -> Notice {
        Notice { title: "Copied to clipboard".to_owned(), detail: Some(format!("{} \u{00D7} {} PNG", size.0, size.1)), warn: false }
    }

    /// A sentence alone: done, or `warn` when there was nothing to do.
    pub fn said(title: &str, warn: bool) -> Notice { Notice { title: title.to_owned(), detail: None, warn } }
}

/// A toast's size in logical pixels.
fn logical_size(n: &Notice) -> (u32, u32) {
    let words = ui::width(&n.title, title_style()).max(n.detail.as_deref().map_or(0.0, |d| ui::width(d, detail_style())));
    let w = (TEXT_X + words.ceil() as i32 + 18).clamp(MIN_W, MAX_W);
    (w as u32, HEIGHT as u32)
}

/// A toast's size in device pixels on a screen of `scale` ([`scale_for`]):
/// what its spot is worked out for, and what its window is.
pub fn size_for(n: &Notice, scale: f32) -> (u32, u32) {
    let (w, h) = logical_size(n);
    let d = |v: u32| snapflare_core::dpi::to_device(v as f32, scale) as u32;
    (d(w), d(h))
}

/// The scale a toast takes on the screen under `anchor` (a device point:
/// the picture's middle, the tray click).
pub fn scale_for(anchor: (i32, i32)) -> f32 { snapflare_core::dpi::sanitize_scale(crate::chrome::scale_at(anchor) as f32) }

/// Where `n` goes, by `spot_for` (a spot for a device size): worked out once
/// at 100 % to find its screen, then at that screen's scale, the size the
/// toast will have there ([`Toast::show`] takes the scale of where it lands).
pub fn placed(n: &Notice, spot_for: impl Fn((u32, u32)) -> Option<(i32, i32)>) -> Option<(i32, i32)> {
    let first = spot_for(size_for(n, 1.0))?;
    let s = scale_for(first);
    if s == 1.0 { return Some(first); }
    spot_for(size_for(n, s))
}

/// How opaque the toast is `t` after it opened, 0 to 1: up quickly, held,
/// then down slowly. `None` once it is over.
fn opacity(t: Duration) -> Option<f32> {
    if t < FADE_IN { return Some(t.as_secs_f32() / FADE_IN.as_secs_f32()); }
    if t < FADE_IN + HOLD { return Some(1.0); }
    let out = t.checked_sub(FADE_IN + HOLD).filter(|o| *o < FADE_OUT)?;
    Some(1.0 - out.as_secs_f32() / FADE_OUT.as_secs_f32())
}

/// The toast's pixels for `n`, filling `out`.
pub(crate) fn paint(out: &mut dyn PixelWriter, n: &Notice) {
    use crate::look::spectral as sp;
    let (w, h) = out.size();
    let k = out.scale();
    let tint = sp::snap::SECONDARY.tint;
    for y in 0..h { out.fill_run(0, w, y, tint); }
    // Secondary glass, solid here (a layered window fades whole, so it has
    // no acrylic behind it): graphite in a quiet ring lit a little along its
    // top; no inner shadow.
    let face = Rgba::hex(tint);
    let mut g = BoxSpec::new(w as f32, h as f32, corners() as f32, face, face).at(k);
    g.border = Some((Rgba::hex(sp::BORDER), Rgba::hex(sp::EDGE_LIT)));
    lp::blit(out, &g.render(), 0, 0, 1.0);

    // The tile, a check or a warning mark in it: the raised step, flat.
    let (tx, ty) = (PAD_X, (h - TILE) / 2);
    let mut t = BoxSpec::new(TILE as f32, TILE as f32, 6.0, Rgba::hex(sp::SELECTED), Rgba::hex(sp::SELECTED)).at(k);
    t.border = Some((Rgba::hex(sp::BORDER), Rgba::hex(sp::EDGE_LIT)));
    lp::blit(out, &t.render(), tx, ty, 1.0);
    if n.warn {
        crate::settings_form::paint::mark(out, tx + 10, ty + 10, 14, true, crate::look::Scheme::Mono.warn());
    } else {
        let mut m = Mask::new_at(16, 16, k);
        crate::look::strip::stroke(&mut m, (3.5, 8.5), (6.5, 11.5), 1.6);
        crate::look::strip::stroke(&mut m, (6.5, 11.5), (12.5, 4.5), 1.6);
        crate::look::icon::blit_mask(out, &m, tx + 9, ty + 9, sp::TEXT);
    }

    // The words: the title, the detail a line under it, as a block centered
    // on the tile.
    let room = (w - TEXT_X - 18) as f32;
    let (ts, ds) = (title_style(), detail_style());
    let block = ui::line_height(ts) + n.detail.as_ref().map_or(0.0, |_| 2.0 + ui::line_height(ds));
    let top = ((h as f32 - block) / 2.0).round() as i32;
    ui::draw_top(out, TEXT_X as f32, top, &ui::fit_end(&n.title, ts, room), ts, crate::look::text::PRIMARY, Curve::Light);
    if let Some(d) = &n.detail {
        let dy = top + (ui::line_height(ts) + 2.0).round() as i32;
        ui::draw_top(out, TEXT_X as f32, dy, &ui::fit_end(d, ds, room), ds, crate::look::text::SUBLINE, Curve::Light);
    }
}

pub struct Toast {
    window: Rc<Window>,
    _ctx: Context<Rc<Window>>,
    surface: Surface<Rc<Window>, Rc<Window>>,
    opened: Instant,
    /// The opacity last applied, so a tick that would not change it is free.
    alpha: u8,
    notice: Notice,
    /// Its scale: the one its spot was worked out at.
    scale: f32,
}

impl Toast {
    /// Show `notice` with its top left at `pos`, in virtual-screen pixels, at
    /// the scale of the screen there ([`placed`] works spots out at it).
    pub fn show(loop_target: &ActiveEventLoop, pos: (i32, i32), notice: Notice) -> Result<Self> {
        let scale = scale_for(pos);
        let (w, h) = size_for(&notice, scale);
        let attrs = WindowAttributes::default()
            .with_title("Snapflare")
            .with_decorations(false)
            .with_resizable(false)
            .with_active(false)
            .with_visible(false)
            .with_inner_size(PhysicalSize::new(w, h))
            .with_position(PhysicalPosition::new(pos.0, pos.1))
            .with_window_level(WindowLevel::AlwaysOnTop);
        #[cfg(windows)]
        let attrs = {
            use winit::platform::windows::WindowAttributesExtWindows;
            attrs.with_skip_taskbar(true)
        };
        let window = loop_target.create_window(attrs).map(Rc::new)
            .map_err(|e| anyhow!("create_window (toast): {e}"))?;
        // Windows stretches a window that lands on a screen of another scale
        // than the main one's: asked back to the size its spot was made for.
        if window.inner_size() != PhysicalSize::new(w, h) { let _ = window.request_inner_size(PhysicalSize::new(w, h)); }
        // Clicks go through to whatever is under it.
        let _ = window.set_cursor_hittest(false);
        #[cfg(windows)]
        {
            let _ = crate::recording_indicator::exclude_from_capture(&window);
            set_opacity(&window, 0);
        }
        if crate::window_shape::supported() {
            let r = snapflare_core::dpi::to_device(RADIUS as f32, scale);
            crate::window_shape::apply(&window, &crate::window_shape::rounded(w as i32, h as i32, r));
        }
        crate::reveal::cloak(&window);
        window.set_visible(true);
        let ctx = Context::new(window.clone()).map_err(|e| anyhow!("softbuffer Context::new (toast): {e}"))?;
        let surface = Surface::new(&ctx, window.clone()).map_err(|e| anyhow!("softbuffer Surface::new (toast): {e}"))?;
        let mut me = Toast { window, _ctx: ctx, surface, opened: Instant::now(), alpha: 0, notice, scale };
        me.redraw();
        crate::reveal::uncloak(&me.window);
        Ok(me)
    }

    pub fn window_id(&self) -> WindowId { self.window.id() }

    pub fn redraw(&mut self) {
        let phys = self.window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(phys.width), NonZeroU32::new(phys.height)) else { return; };
        if self.surface.resize(w, h).is_err() { return; }
        let Ok(mut buf) = self.surface.buffer_mut() else { return; };
        let mut dev = Pixels::new(&mut buf, w.get() as usize, h.get() as usize);
        let (lw, lh) = logical_size(&self.notice);
        paint(&mut snapflare_core::pixels::Scaled::at(&mut dev, self.scale, (0, 0), (lw as i32, lh as i32)), &self.notice);
        let _ = buf.present();
    }

    /// Step the fade. `false` once the toast has run its course and should
    /// be dropped.
    pub fn tick(&mut self) -> bool {
        let Some(o) = opacity(self.opened.elapsed()) else { return false; };
        // Without a fade the toast shows whole until it closes.
        let a = if cfg!(windows) { (o * 255.0).round() as u8 } else { 255 };
        if a != self.alpha {
            self.alpha = a;
            #[cfg(windows)]
            set_opacity(&self.window, a);
        }
        true
    }

    /// When the fade next steps, or the toast ends; `None` once it has.
    pub fn next_frame_change(&self, now: Instant) -> Option<Instant> {
        next_fade_step(self.opened, now)
    }
}

/// The fade's next step after `now` for a toast opened at `opened`: a frame
/// step while it fades in or out, the fade-out's start while it holds, and
/// its end last of all.
fn next_fade_step(opened: Instant, now: Instant) -> Option<Instant> {
    let (shown, fading_out, end) = (opened + FADE_IN, opened + FADE_IN + HOLD, opened + FADE_IN + HOLD + FADE_OUT);
    if now >= end { return None; }
    let step = (now + crate::schedule::FRAME_STEP).min(end);
    Some(if now < shown { step.min(shown) } else if now < fading_out { fading_out } else { step })
}

/// The whole window at `alpha` (0 to 255): a layered window, which DWM
/// blends over what is behind it. Any click-through window needs it: winit
/// makes one layered, and a layered window with no opacity set shows
/// nothing (the scrolling indicator never showed, 2026-11-20).
#[cfg(windows)]
pub(crate) fn set_opacity(window: &Window, alpha: u8) {
    use windows::Win32::Foundation::{COLORREF, HWND};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, SetLayeredWindowAttributes, SetWindowLongPtrW, GWL_EXSTYLE, LWA_ALPHA,
        WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TRANSPARENT,
    };
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let Ok(handle) = window.window_handle() else { return };
    let RawWindowHandle::Win32(h) = handle.as_raw() else { return };
    let hwnd = HWND(h.hwnd.get() as *mut core::ffi::c_void);
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let want = ex | (WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0 | WS_EX_NOACTIVATE.0) as isize;
        if want != ex { SetWindowLongPtrW(hwnd, GWL_EXSTYLE, want); }
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_ALPHA);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_toast_fades_in_quickly_holds_and_fades_out() {
        assert_eq!(opacity(Duration::ZERO), Some(0.0));
        assert_eq!(opacity(FADE_IN), Some(1.0));
        assert_eq!(opacity(FADE_IN + HOLD / 2), Some(1.0));
        let half_out = opacity(FADE_IN + HOLD + FADE_OUT / 2).unwrap();
        assert!((half_out - 0.5).abs() < 0.01);
        assert_eq!(opacity(FADE_IN + HOLD + FADE_OUT), None);
    }

    /// The loop wakes for the fade only while it moves: frame steps while
    /// fading, one wake for the whole hold, one at the end to close.
    #[test]
    fn the_fade_wakes_the_loop_only_while_it_moves() {
        let t0 = Instant::now();
        let mut wakes = Vec::new();
        let mut now = t0;
        while let Some(next) = next_fade_step(t0, now) {
            assert!(next > now);
            wakes.push(next - t0);
            now = next;
        }
        let total = FADE_IN + HOLD + FADE_OUT;
        assert_eq!(*wakes.last().unwrap(), total);
        assert!(wakes.contains(&FADE_IN) && wakes.contains(&(FADE_IN + HOLD)));
        let holding = wakes.iter().filter(|w| **w > FADE_IN && **w < FADE_IN + HOLD).count();
        assert_eq!(holding, 0, "no wake while it holds");
        assert!(wakes.len() < 20, "{wakes:?}");
    }

    /// Square where the window can't be cut to its corners, so no dark
    /// corner shows outside a rounded border (macOS, Wayland).
    #[test]
    fn the_toast_is_square_where_windows_cannot_be_shaped() {
        assert_eq!(corners_for(true), 10);
        assert_eq!(corners_for(false), 0);
    }

    #[test]
    fn a_copy_says_its_framed_size() {
        let n = Notice::copied((1280, 840));
        assert_eq!(n.title, "Copied to clipboard");
        assert_eq!(n.detail.as_deref(), Some("1280 \u{00D7} 840 PNG"));
        assert!(!n.warn);
        // 62 px tall (14 + the 34 px tile + 14), as wide as the words need
        // within 240 to 380.
        let (w, h) = size_for(&n, 1.0);
        assert_eq!(h, 62);
        assert!((240..=380).contains(&w), "{w}");
        let long = Notice::said(&"Copied a very long link to somewhere.example ".repeat(4), false);
        assert_eq!(size_for(&long, 1.0).0, 380, "capped, the words cut with an ellipsis");
        // On a 150 % screen, the same toast in device pixels.
        assert_eq!(size_for(&long, 1.5), (570, 93));
    }

    /// Each kind at 100 % pixel for pixel as before scaling came in, and at
    /// 125 to 200 % made at the frame's scale with nothing blended through
    /// logical blocks.
    #[test]
    fn each_toast_keeps_its_pixels_and_draws_at_every_scale() {
        let kinds = [Notice::copied((1280, 840)), Notice::said("Copied 3 lines of text", false), Notice::said("No text found there", true)];
        let at = |n: &Notice, s: f32| {
            let (w, h) = size_for(n, s);
            let (lw, lh) = logical_size(n);
            let mut buf = vec![0u32; (w * h) as usize];
            let mut dev = Pixels::new(&mut buf, w as usize, h as usize);
            let mut out = snapflare_core::pixels::Scaled::at(&mut dev, s, (0, 0), (lw as i32, lh as i32));
            paint(&mut out, n);
            let counts = out.counts();
            (crate::look::fingerprint(&buf), counts)
        };
        let golden: Vec<u64> = kinds.iter().map(|n| {
            let (w, h) = size_for(n, 1.0);
            let mut buf = vec![0u32; (w * h) as usize];
            paint(&mut Pixels::new(&mut buf, w as usize, h as usize), n);
            crate::look::fingerprint(&buf)
        }).collect();
        for (n, g) in kinds.iter().zip(&golden) { assert_eq!(at(n, 1.0).0, *g, "a 1x frame through the scaled writer is the frame itself"); }
        assert_eq!(golden, [TOAST_GOLDEN[0], TOAST_GOLDEN[1], TOAST_GOLDEN[2]], "the toasts' pixels changed");
        for n in &kinds { for s in [1.25f32, 1.5, 1.75, 2.0] { assert_eq!(at(n, s).1, (0, 0), "{n:?} at {s}"); } }
    }

    /// The toasts' fingerprints at 100 %, pinned when the scale came in (the 1x path draws as
    /// before: the five older goldens, which cover every primitive a toast uses, did not move).
    const TOAST_GOLDEN: [u64; 3] = [2546939011946616325, 18309369263964639, 2069610030271155400];

    /// The toasts at 2x for the polish pass: `target/renders/toast-*.png`.
    #[test]
    #[ignore]
    fn toast_renders() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/renders");
        std::fs::create_dir_all(&dir).unwrap();
        for (name, n) in [("copied", Notice::copied((1280, 840))), ("text", Notice::said("Copied 3 lines of text", false)),
                          ("warn", Notice::said("No text found there", true))] {
            // At 100 % (shown pixel-doubled), and drawn at 150 % and 200 %.
            for (s, suffix) in [(1.0f32, ""), (1.5, "@150"), (2.0, "@200")] {
                let (w, h) = size_for(&n, s);
                let (lw, lh) = logical_size(&n);
                let mut buf = vec![0u32; (w * h) as usize];
                let mut dev = Pixels::new(&mut buf, w as usize, h as usize);
                paint(&mut snapflare_core::pixels::Scaled::at(&mut dev, s, (0, 0), (lw as i32, lh as i32)), &n);
                let r = snapflare_core::dpi::to_device(RADIUS as f32, s);
                let img = image::RgbImage::from_fn(w, h, |x, y| {
                    let p = if crate::window_shape::inside_rounded(x as i32, y as i32, w as i32, h as i32, r) { buf[(y * w + x) as usize] } else { 0x2A2F3A };
                    image::Rgb([(p >> 16) as u8, (p >> 8) as u8, p as u8])
                });
                let img = if s == 1.0 { image::imageops::resize(&img, w * 2, h * 2, image::imageops::FilterType::Nearest) } else { img };
                img.save(dir.join(format!("toast-{name}{suffix}.png"))).unwrap();
            }
        }
    }

    #[test]
    fn a_warning_has_its_mark_and_a_copy_its_check() {
        let draw = |n: &Notice| {
            let (w, h) = size_for(n, 1.0);
            let mut buf = vec![0u32; (w * h) as usize];
            paint(&mut Pixels::new(&mut buf, w as usize, h as usize), n);
            // The tile's middle: the check is near white, the mark amber.
            let (cx, cy) = (PAD_X + TILE / 2, h as i32 / 2);
            (cx - 6..cx + 6).flat_map(|x| (cy - 6..cy + 6).map(move |y| (x, y)))
                .map(|(x, y)| buf[(y * w as i32 + x) as usize]).collect::<Vec<_>>()
        };
        let check = draw(&Notice::copied((10, 10)));
        assert!(check.iter().any(|&p| p >> 16 & 0xFF > 0xC0 && p & 0xFF > 0xC0), "a light check");
        let warn = draw(&Notice::said("No text found there", true));
        assert!(warn.iter().any(|&p| p >> 16 & 0xFF > 0xC0 && p & 0xFF < 0x60), "an amber mark");
    }
}
