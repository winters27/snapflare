//! The countdown overlay: the seconds left before a recording's go or a
//! delayed capture, large on a small glass window centred on the monitor
//! the count is about, with the sound the recording takes on a line under
//! the number, and "Waiting for the screen" while a part that ended before
//! go waits for the next.
//!
//! It never takes focus or clicks, and Windows keeps it out of screen
//! reads (`WDA_EXCLUDEFROMCAPTURE`), so it is in neither the recording nor
//! the delayed capture; a recording's count is cut from the clip in any
//! case. It is drawn only when what it shows changes, at the countdown's
//! steps, so it costs the loop no wakes of its own.

use std::num::NonZeroU32;
use std::rc::Rc;

use anyhow::{anyhow, Result};
use snapflare_core::pixels::{PixelWriter, Pixels};
use snapflare_core::text::ui::{self, Curve, Style, Weight};
use softbuffer::{Context, Surface};
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event_loop::ActiveEventLoop;
use winit::window::{Window, WindowAttributes, WindowId, WindowLevel};

use crate::look::paint::{self as lp, BoxSpec, Rgba};

/// The overlay's size and corner at 100 % scale: room for the number and
/// two lines under it.
const W: f32 = 232.0;
const H: f32 = 184.0;
const RADIUS: f32 = 16.0;
/// From the number's baseline to the first line, and between the lines, at
/// 100 %; the lines' margin at the sides.
const UNDER_NUMBER: f32 = 16.0;
const BETWEEN_LINES: f32 = 3.0;
const SIDE: f32 = 20.0;
/// A digit's height in Geist, of its size: the number is centred by its
/// ink, not its line box (whose leading above and descender below are
/// empty for digits).
const DIGIT_HEIGHT: f32 = 0.71;

/// The words shown while a part that ended before go waits.
pub const WAITING: &str = "Waiting for the screen";

fn number_style(scale: f32) -> Style { Style::new(96.0 * scale, Weight::Bold).tabular() }
fn line_style(scale: f32) -> Style { Style::new(13.0 * scale, Weight::Medium) }

/// What the overlay shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    /// The seconds left, at least 1.
    pub number: u32,
    /// The sound the recording takes ("Mic and PC sound"), none for a
    /// delayed capture.
    pub line: Option<String>,
    /// A part ended before go and the next waits for the screen.
    pub waiting: bool,
}

/// The overlay's size in device pixels at `scale`.
pub fn size_at(scale: f32) -> (u32, u32) { ((W * scale).round() as u32, (H * scale).round() as u32) }

/// The overlay's pixels for `shown` at `scale`, filling `out`.
pub(crate) fn paint(out: &mut dyn PixelWriter, shown: &Shown, scale: f32) {
    use crate::look::spectral as sp;
    let (w, h) = out.size();
    let tint = sp::snap::SECONDARY.tint;
    for y in 0..h { out.fill_run(0, w, y, tint); }
    // Secondary glass, solid (as the toast's: a layered window has no
    // acrylic behind it), in its quiet ring lit along the top.
    let face = Rgba::hex(tint);
    let mut g = BoxSpec::new(w as f32, h as f32, corners(scale) as f32, face, face);
    g.border = Some((Rgba::hex(sp::BORDER), Rgba::hex(sp::EDGE_LIT)));
    lp::blit(out, &g.render(), 0, 0, 1.0);

    let (ns, ls) = (number_style(scale), line_style(scale));
    let lines: Vec<(&str, u32)> = [shown.line.as_deref().map(|l| (l, sp::TEXT)), shown.waiting.then_some((WAITING, sp::TEXT_2))]
        .into_iter().flatten().collect();
    // A recording's count keeps room for the wait's line, so its number
    // never moves when the wait comes or goes.
    let slots = if shown.line.is_some() { 2 } else { lines.len() };
    let (digit_top, line_tops) = layout(h as f32, scale, slots);
    let digits = shown.number.to_string();
    let nx = ((w as f32 - ui::width(&digits, ns)) / 2.0).round();
    // the line box starts this far above the digit's top
    let lead = 1.005 * ns.px - DIGIT_HEIGHT * ns.px;
    ui::draw_top(out, nx, (digit_top - lead).round() as i32, &digits, ns, sp::TEXT, Curve::Light);
    let room = w as f32 - 2.0 * SIDE * scale;
    for ((text, ink), top) in lines.into_iter().zip(line_tops) {
        let text = ui::fit_end(text, ls, room);
        let x = ((w as f32 - ui::width(&text, ls)) / 2.0).round();
        ui::draw_top(out, x, top.round() as i32, &text, ls, ink, Curve::Light);
    }
}

/// The digit's top and each line's top in a window `h` high at `scale`
/// with `n` lines: the digit and the lines as one block, centred.
fn layout(h: f32, scale: f32, n: usize) -> (f32, Vec<f32>) {
    let (ns, ls) = (number_style(scale), line_style(scale));
    let digit = DIGIT_HEIGHT * ns.px;
    let lh = ui::line_height(ls);
    let lines = if n == 0 { 0.0 } else { UNDER_NUMBER * scale + n as f32 * lh + (n - 1) as f32 * BETWEEN_LINES * scale };
    let top = (h - digit - lines) / 2.0;
    let first = top + digit + UNDER_NUMBER * scale;
    (top, (0..n).map(|i| first + i as f32 * (lh + BETWEEN_LINES * scale)).collect())
}

/// The corners drawn: rounded where the window can be cut to them.
fn corners(scale: f32) -> i32 {
    if crate::window_shape::supported() { (RADIUS * scale).round() as i32 } else { 0 }
}

/// The overlay's top left for one of `size` centred on the monitor
/// `monitor` (its top left and size, in desktop pixels).
pub fn centred(monitor: ((i32, i32), (u32, u32)), size: (u32, u32)) -> (i32, i32) {
    let ((x, y), (mw, mh)) = monitor;
    let half = |m: u32, s: u32| (i64::from(m) - i64::from(s)) / 2;
    (x + half(mw, size.0) as i32, y + half(mh, size.1) as i32)
}

pub struct CountdownOverlay {
    window: Rc<Window>,
    _ctx: Context<Rc<Window>>,
    surface: Surface<Rc<Window>, Rc<Window>>,
    scale: f32,
    shown: Shown,
}

impl CountdownOverlay {
    /// The overlay showing `shown`, centred on the monitor holding `at` (a
    /// desktop point), or on the primary monitor when none does.
    pub fn open(loop_target: &ActiveEventLoop, at: Option<(i32, i32)>, shown: Shown) -> Result<CountdownOverlay> {
        let holds = |m: &winit::monitor::MonitorHandle, (x, y): (i32, i32)| {
            let (p, s) = (m.position(), m.size());
            (p.x..p.x + s.width as i32).contains(&x) && (p.y..p.y + s.height as i32).contains(&y)
        };
        let monitor = at.and_then(|at| loop_target.available_monitors().find(|m| holds(m, at)))
            .or_else(|| loop_target.primary_monitor())
            .or_else(|| loop_target.available_monitors().next())
            .ok_or_else(|| anyhow!("no monitor to show the countdown on"))?;
        let scale = monitor.scale_factor() as f32;
        let (w, h) = size_at(scale);
        let (p, s) = (monitor.position(), monitor.size());
        let pos = centred(((p.x, p.y), (s.width, s.height)), (w, h));
        let attrs = WindowAttributes::default()
            .with_title("Snapflare: countdown")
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
            .map_err(|e| anyhow!("create_window (countdown): {e}"))?;
        // Windows stretches a window that lands on a screen of another scale
        // than the main one's (probe 2026-11-29): asked back to its size
        // before its cut and its first frame.
        if window.inner_size() != PhysicalSize::new(w, h) { let _ = window.request_inner_size(PhysicalSize::new(w, h)); }
        // Clicks go through to whatever is under it, and it never takes focus.
        let _ = window.set_cursor_hittest(false);
        #[cfg(windows)]
        {
            // Where Windows can't keep it out of screen reads it still
            // shows: the count before go is cut from the clip anyway.
            if let Err(e) = crate::recording_indicator::exclude_from_capture(&window) {
                snapflare_core::log!("countdown: {e}");
            }
            crate::toast::set_opacity(&window, 255);
        }
        if crate::window_shape::supported() {
            crate::window_shape::apply(&window, &crate::window_shape::rounded(w as i32, h as i32, corners(scale)));
        }
        crate::reveal::cloak(&window);
        window.set_visible(true);
        let ctx = Context::new(window.clone()).map_err(|e| anyhow!("softbuffer Context::new (countdown): {e}"))?;
        let surface = Surface::new(&ctx, window.clone()).map_err(|e| anyhow!("softbuffer Surface::new (countdown): {e}"))?;
        let mut me = CountdownOverlay { window, _ctx: ctx, surface, scale, shown };
        me.redraw();
        crate::reveal::uncloak(&me.window);
        Ok(me)
    }

    pub fn window_id(&self) -> WindowId { self.window.id() }

    /// Shows `shown`, drawn only when it differs from what is on screen.
    pub fn show(&mut self, shown: Shown) {
        if shown == self.shown { return; }
        self.shown = shown;
        self.redraw();
    }

    pub fn redraw(&mut self) {
        let phys = self.window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(phys.width), NonZeroU32::new(phys.height)) else { return };
        if self.surface.resize(w, h).is_err() { return; }
        let Ok(mut buf) = self.surface.buffer_mut() else { return };
        paint(&mut Pixels::new(&mut buf, w.get() as usize, h.get() as usize), &self.shown, self.scale);
        let _ = buf.present();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_overlay_is_centred_on_its_monitor_at_its_scale() {
        assert_eq!(size_at(1.0), (232, 184));
        assert_eq!(size_at(1.5), (348, 276));
        assert_eq!(centred(((0, 0), (1920, 1080)), (232, 184)), (844, 448));
        // a monitor left of the primary, at 150 %
        assert_eq!(centred(((-2560, -200), (2560, 1440)), size_at(1.5)), (-2560 + 1106, -200 + 582));
    }

    #[test]
    fn the_number_and_both_lines_fit_inside_the_glass_at_every_scale() {
        use snapflare_core::text::ui;
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let (w, h) = size_at(scale);
            let (ns, ls) = (number_style(scale), line_style(scale));
            let (top, tops) = layout(h as f32, scale, 2);
            let bottom = tops[1] + ui::line_height(ls);
            // the block's margins match, and leave room above and below
            assert!((top - (h as f32 - bottom)).abs() < 1.0, "{scale}: {top} over, {} under", h as f32 - bottom);
            assert!(top >= 16.0 * scale, "{scale}: {top}");
            assert!(ui::width("5", ns) < w as f32 / 2.0);
            assert!(ui::width("Mic (PC sound unavailable)", ls) <= w as f32 - 2.0 * SIDE * scale, "{scale}");
            assert!(ui::width(WAITING, ls) <= w as f32 - 2.0 * SIDE * scale);
        }
    }

    /// `target/renders/countdown-overlay.png` for the polish pass: the
    /// count with its sound line, held on 1 waiting for the screen, and a
    /// delayed capture's, at 100 % and 150 %, on a mid grey.
    #[test]
    #[ignore]
    fn countdown_overlay_renders() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/renders");
        std::fs::create_dir_all(&dir).unwrap();
        let states = [
            Shown { number: 3, line: Some("Mic and PC sound".into()), waiting: false },
            Shown { number: 1, line: Some("PC sound (mic unavailable)".into()), waiting: true },
            Shown { number: 5, line: None, waiting: false },
        ];
        let (bw, bh) = size_at(1.5);
        let mut img = image::RgbImage::from_pixel(3 * (bw + 20) + 20, 2 * (bh + 20) + 20, image::Rgb([128, 128, 128]));
        for (row, scale) in [1.0f32, 1.5].into_iter().enumerate() {
            let (w, h) = size_at(scale);
            for (col, shown) in states.iter().enumerate() {
                let mut buf = vec![0u32; (w * h) as usize];
                paint(&mut Pixels::new(&mut buf, w as usize, h as usize), shown, scale);
                let (x0, y0) = (20 + col as u32 * (bw + 20), 20 + row as u32 * (bh + 20));
                for y in 0..h {
                    for x in 0..w {
                        let p = buf[(y * w + x) as usize];
                        img.put_pixel(x0 + x, y0 + y, image::Rgb([(p >> 16) as u8, (p >> 8) as u8, p as u8]));
                    }
                }
            }
        }
        img.save(dir.join("countdown-overlay.png")).unwrap();
    }

    #[test]
    fn the_overlay_paints_its_number_on_the_glass() {
        let (w, h) = size_at(1.0);
        let mut buf = vec![0u32; (w * h) as usize];
        let shown = Shown { number: 3, line: Some("Mic".into()), waiting: true };
        paint(&mut Pixels::new(&mut buf, w as usize, h as usize), &shown, 1.0);
        let tint = crate::look::spectral::snap::SECONDARY.tint;
        let lit = |y0: u32, y1: u32| (y0..y1).flat_map(|y| (0..w).map(move |x| (x, y)))
            .filter(|&(x, y)| buf[(y * w + x) as usize] & 0xFF_FFFF != tint).count();
        assert!(lit(20, 120) > 500, "the number is drawn");
        assert!(lit(120, h - 6) > 100, "the lines under it are drawn");
    }
}
