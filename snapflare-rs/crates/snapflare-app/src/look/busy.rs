//! Busy words and the reading tags' glyphs (Brandon 2026-11-29, picking tag
//! "1 glyph" and the sweep "as shown" from the look options).
//!
//! Busy words ("white text that has rainbow that flows through it") stay
//! white while a soft, narrow spectral band passes through them from left
//! to right: one pass in [`PASS`], then [`REST`] of plain white before the
//! next. The band takes the white at most 60 % of the way to the spectrum,
//! so the words read at its peak. While Windows animations are off they are
//! plain white.
//!
//! The glyphs replace the old command-line prompt ("> QR --open") on the
//! reading modes' tags: what the tag is about, drawn before plain words.

use std::time::{Duration, Instant};

use snapflare_core::pixels::{mix, on_device, PixelWriter, Pixels, Scaled};
use snapflare_core::text::ui::{self, Curve, Style};

use super::paint::Mask;
use super::widgets::spectrum_loop;

/// One pass of the band through the words, and the plain white after it.
pub const PASS: Duration = Duration::from_millis(2000);
pub const REST: Duration = Duration::from_millis(1200);
/// The sweep's frame pace while the band passes.
pub const FRAME: Duration = Duration::from_millis(33);

/// Past the words' end: the band is far enough right that none of it shows.
const PAST: f32 = 1.25;
/// The band's half width, as a share of the words' width.
const HALF: f32 = 0.16;
/// The most the band takes the white toward the spectrum.
const PEAK: f32 = 0.6;

/// How far through its pass the band is `t` after the words went busy: 0
/// to 1 across the words over [`PASS`], then past their end for [`REST`].
pub fn phase(t: Duration) -> f32 {
    let cycle = (PASS + REST).as_secs_f32();
    (t.as_secs_f32() % cycle / PASS.as_secs_f32()).min(PAST)
}

/// The band's phase `t` after the words went busy, or `None` (plain white)
/// while Windows animations are off.
pub fn sweep(t: Duration) -> Option<f32> { animations_on().then(|| phase(t)) }

/// The sweep's frame `t` after the words went busy: a new one each
/// [`FRAME`] while the band passes, held through the rest; one value
/// always while animations are off. A window redraws when it changes.
pub fn frame_key(t: Duration) -> u32 { frame_key_at(t, animations_on()) }

/// [`frame_key`] with animations `on` or off.
fn frame_key_at(t: Duration, on: bool) -> u32 {
    if !on { return 0; }
    let cycle = (PASS + REST).as_millis();
    let (n, at) = ((t.as_millis() / cycle) as u32, t.as_millis() % cycle);
    let step = if at < PASS.as_millis() { (at / FRAME.as_millis()) as u32 + 1 } else { 0 };
    n.wrapping_mul(1000).wrapping_add(step)
}

/// When [`frame_key`] next changes after `now` for words busy since
/// `since`; `None` while animations are off.
pub fn next_change(since: Instant, now: Instant) -> Option<Instant> { next_change_at(since, now, animations_on()) }

/// [`next_change`] with animations `on` or off.
fn next_change_at(since: Instant, now: Instant, on: bool) -> Option<Instant> {
    if !on { return None; }
    let cycle = (PASS + REST).as_nanos();
    let at = now.saturating_duration_since(since).as_nanos() % cycle;
    let frame = FRAME.as_nanos();
    let wait = if at < PASS.as_nanos() { frame - at % frame } else { cycle - at };
    Some(now + Duration::from_nanos(wait as u64))
}

/// Windows' "Animation effects" (`SPI_GETCLIENTAREAANIMATION`): on unless
/// it says off.
pub fn animations_on() -> bool {
    #[cfg(windows)]
    {
        use windows::core::BOOL;
        use windows::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS};
        let mut on = BOOL(1);
        // SAFETY: `on` outlives the call and is the BOOL this action fills.
        let read = unsafe {
            SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some((&mut on as *mut BOOL).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0))
        };
        read.is_err() || on.as_bool()
    }
    #[cfg(not(windows))]
    { true }
}

/// The band's colour and strength at `u` along the words (0 at their left
/// edge, 1 at their right) at `phase`: cyan at its leading edge into amber
/// at its tail, strongest at its middle.
fn band(u: f32, phase: f32) -> (u32, f32) {
    // From just before the words to just past them, so a pass starts and
    // ends on plain white with no jump.
    let centre = -0.35 + 1.7 * phase;
    let d = (u - centre) / HALF;
    let tint = spectrum_loop(0.05 + 0.7 * ((1.0 - d) / 2.0).clamp(0.0, 1.0));
    (tint, PEAK * (-d * d).exp())
}

/// `s` in `style` from `x`, its line's top at `top`, in `color`; with
/// `sweep` (from [`sweep`]) the band passing through it. Returns its advance,
/// as `ui::draw_top` does.
#[allow(clippy::too_many_arguments)]
pub fn draw_top(out: &mut dyn PixelWriter, x: f32, top: i32, s: &str, style: Style, color: u32, sweep: Option<f32>) -> f32 {
    let Some(phase) = sweep.filter(|p| *p < PAST) else { return ui::draw_top(out, x, top, s, style, color, Curve::Light) };
    let advance = ui::width(s, style);
    let paint = |dev: &mut dyn PixelWriter, k: f32, o: (i32, i32)| {
        // The words white on black: their coverage, rasterized through the
        // frame's own logical-to-device mapping (the cover's device pixel
        // `(cx, cy)` is the frame's `(bx + cx, by + cy)`), so they land on
        // exactly the pixels the plain path draws and never jump as the
        // band comes and goes at a fractional scale.
        const MARGIN: i32 = 3;
        let (left, right) = (o.0 as f32 + x * k, o.0 as f32 + (x + advance) * k);
        let lh = ui::line_height(style);
        let (bx, by) = (left.floor() as i32 - MARGIN, o.1 + (top as f32 * k).floor() as i32 - MARGIN);
        let dw = ((right.ceil() as i32 + MARGIN) - bx).max(1) as usize;
        let dh = (((lh * k).ceil() as i32) + 2 * MARGIN + 1).max(1) as usize;
        let mut cover = vec![0u32; dw * dh];
        {
            let mut px = Pixels::new(&mut cover, dw, dh);
            let size = ((x + advance).ceil() as i32 + MARGIN, top + lh.ceil() as i32 + MARGIN);
            let mut at = Scaled::at(&mut px, k, (o.0 - bx, o.1 - by), size);
            ui::draw_top(&mut at, x, top, s, style, 0xFF_FF_FF, Curve::Light);
        }
        let span = (right - left).max(1.0);
        let (fw, fh) = dev.size();
        for cy in 0..dh {
            for cx in 0..dw {
                let a = cover[cy * dw + cx] & 0xFF;
                if a == 0 { continue; }
                let (px, py) = (bx + cx as i32, by + cy as i32);
                if px < 0 || py < 0 || px >= fw || py >= fh { continue; }
                let (tint, strength) = band((px as f32 + 0.5 - left) / span, phase);
                let c = mix(color, tint, (strength * 255.0).round() as u32);
                let under = dev.read(px, py);
                dev.put(px, py, mix(under, c, a));
            }
        }
    };
    if on_device(out, |dev, k, o| paint(dev, k, o)).is_none() { paint(out, 1.0, (0, 0)); }
    advance
}

/// What a reading tag is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Glyph {
    /// Reading text: three lines of it.
    Text,
    /// A QR code: three finder squares and a dot.
    Qr,
    /// A scrolling capture: an arrow down.
    Scroll,
}

/// The glyph's side on a tag.
pub const GLYPH: i32 = 14;

/// `g` in `color`, `side` square, its top left at `(x, y)`; drawn on a
/// 14-unit grid at the frame's scale.
pub fn glyph(out: &mut dyn PixelWriter, g: Glyph, (x, y): (i32, i32), side: usize, color: u32) {
    use super::{icon, strip};
    let mut m = Mask::new_at(side, side, out.scale());
    let u = side as f32 / 14.0;
    match g {
        Glyph::Text => {
            for (y0, len) in [(3.0, 12.0), (7.0, 12.0), (11.0, 7.5)] {
                strip::stroke(&mut m, (u, y0 * u), ((1.0 + len) * u, y0 * u), 1.6 * u);
            }
        }
        Glyph::Qr => {
            for (cx, cy) in [(1.0, 1.0), (8.5, 1.0), (1.0, 8.5)] { icon::rect_outline(&mut m, cx * u, cy * u, 4.5 * u, 4.5 * u, 0.8 * u); }
            for (cx, cy) in [(3.25, 3.25), (10.75, 3.25), (3.25, 10.75)] { icon::disc(&mut m, cx * u, cy * u, 0.9 * u); }
            icon::disc(&mut m, 11.0 * u, 11.0 * u, 1.5 * u);
        }
        Glyph::Scroll => {
            strip::stroke(&mut m, (7.0 * u, 1.5 * u), (7.0 * u, 12.0 * u), 1.6 * u);
            strip::stroke(&mut m, (3.0 * u, 8.0 * u), (7.0 * u, 12.0 * u), 1.6 * u);
            strip::stroke(&mut m, (11.0 * u, 8.0 * u), (7.0 * u, 12.0 * u), 1.6 * u);
        }
    }
    icon::blit_mask(out, &m, x, y, color);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pass_crosses_the_words_then_rests_plain() {
        assert_eq!(phase(Duration::ZERO), 0.0);
        assert!((phase(PASS / 2) - 0.5).abs() < 1e-3);
        // Resting: the band is past the words, so none of it shows.
        assert_eq!(phase(PASS + REST / 2), PAST);
        let (_, end) = band(1.0, PAST);
        assert!(end < 0.01, "{end}");
        // The next pass starts over.
        assert!(phase(PASS + REST + Duration::from_millis(1)) < 0.01);
    }

    #[test]
    fn the_band_peaks_at_sixty_percent_inside_the_words() {
        let peak = (0..=100).map(|i| band(i as f32 / 100.0, 0.5).1).fold(0.0f32, f32::max);
        assert!((peak - PEAK).abs() < 0.01, "{peak}");
        // A pass starts before the words and ends past them, so neither end
        // of it shows a jump from plain white.
        assert!(band(0.0, 0.0).1 < 0.01);
        assert!(band(1.0, 1.0).1 < 0.01);
    }

    #[test]
    fn frames_step_through_the_pass_and_hold_through_the_rest() {
        let at = |ms: u64| frame_key_at(Duration::from_millis(ms), true);
        assert_ne!(at(0), at(40));
        assert_eq!(at(2100), at(3100), "held while resting");
        assert_ne!(at(3100), at(3250), "the next pass moves again");
        let since = Instant::now();
        let next = next_change_at(since, since + Duration::from_millis(10), true).unwrap();
        assert_eq!(next.duration_since(since), Duration::from_millis(33));
        let next = next_change_at(since, since + Duration::from_millis(2500), true).unwrap();
        assert_eq!(next.duration_since(since), PASS + REST);
        // Animations off: one frame, and no wake at all.
        assert_eq!(frame_key_at(Duration::from_millis(40), false), frame_key_at(Duration::from_millis(900), false));
        assert!(next_change_at(since, since + Duration::from_millis(10), false).is_none());
    }

    /// The band's path lays the words on exactly the plain path's pixels at
    /// fractional scales too (odd places, where a pen half a device pixel
    /// off would move them), so nothing jumps as a pass starts or rests.
    #[test]
    fn the_band_path_lands_on_the_plain_paths_pixels_at_every_scale() {
        let style = Style::new(12.5, snapflare_core::text::ui::Weight::SemiBold);
        for k in [1.0f32, 1.25, 1.5, 1.75] {
            for (x, top) in [(7.0f32, 9), (8.0, 8), (11.5, 13)] {
                let (w, h) = (300usize, 70usize);
                let draw = |sweep| {
                    let mut px = vec![0x00_1E_1E_22u32; w * h];
                    {
                        let mut dev = Pixels::new(&mut px, w, h);
                        let mut out = Scaled::new(&mut dev, k);
                        draw_top(&mut out, x, top, "Reading the text...", style, 0xF2_F2_F4, sweep);
                    }
                    px
                };
                // Phase 1.2: the band path, its band too far right to tint.
                let (plain, band) = (draw(None), draw(Some(1.2)));
                let off = plain.iter().zip(&band).map(|(a, b)| {
                    (0..3).map(|i| ((a >> (8 * i) & 0xFF) as i32 - (b >> (8 * i) & 0xFF) as i32).abs()).max().unwrap()
                }).max().unwrap();
                assert!(off <= 2, "at {k}, ({x}, {top}): the words moved ({off} levels apart)");
            }
        }
    }

    #[test]
    fn busy_words_are_white_at_rest_and_tinted_mid_pass() {
        let (w, h) = (160usize, 30usize);
        let style = Style::new(12.5, snapflare_core::text::ui::Weight::SemiBold);
        let draw = |sweep| {
            let mut px = vec![0x00_1E_1E_22u32; w * h];
            draw_top(&mut Pixels::new(&mut px, w, h), 4.0, 6, "Reading text", style, 0xF2_F2_F4, sweep);
            px
        };
        let plain = draw(None);
        assert_eq!(draw(Some(PAST)), plain, "resting looks plain");
        let mid = draw(Some(0.5));
        assert_ne!(mid, plain);
        // Only the words' own pixels change, and none goes dark.
        for (a, b) in plain.iter().zip(&mid) {
            if a == &0x00_1E_1E_22 { assert_eq!(b, a); }
        }
    }
}
