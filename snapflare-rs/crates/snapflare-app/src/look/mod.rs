//! Snapflare's look: monochrome surfaces with a Raycast-style bevel (a lit
//! top edge, soft sides, no dark outline), Geist type, white buttons with a
//! faint grain and sheen, and rainbow only as one-pixel hairlines. The board
//! Brandon approved on 2026-11-20 is the source of every value here.
//!
//! A [`Look`] (scheme and background) is passed to everything that draws, so
//! nothing reads a global by accident: dialogs take [`current`], the editor
//! always [`Look::EDITOR`].
//!
//! - `paint`: masks, gradients, bevels and shadows into small premultiplied
//!   sprites, composited into a window's `u32` frame;
//! - `widgets`: the surfaces the boards name (tile, slab, buttons, keys,
//!   switch, segmented control, swatch, hairline), each a cached sprite;
//! - `strip`: the title strip of a converted window.

#![allow(dead_code)]

use std::sync::atomic::{AtomicU8, Ordering};

pub mod base;
pub mod busy;
mod gallery;
pub mod glass;
pub mod grain;
pub mod icon;
pub mod material;
pub mod paint;
pub mod spectral;
pub mod strip;
pub mod widgets;

/// The accent scheme. Mono is the default; the neon schemes recolor every
/// "white" element (primary button, on switch, picked chip) with the
/// accent recipe ([`Scheme::white_stops`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Scheme {
    Mono,
    Pink,
    Green,
    Cyan,
    Yellow,
    Orange,
}

impl Scheme {
    pub const ALL: [Scheme; 6] = [Scheme::Mono, Scheme::Pink, Scheme::Green, Scheme::Cyan, Scheme::Yellow, Scheme::Orange];

    pub fn name(self) -> &'static str {
        match self {
            Scheme::Mono => "Mono",
            Scheme::Pink => "Pink",
            Scheme::Green => "Green",
            Scheme::Cyan => "Cyan",
            Scheme::Yellow => "Yellow",
            Scheme::Orange => "Orange",
        }
    }

    /// The scheme a stored value names; anything else is Mono.
    pub fn parse(s: &str) -> Scheme {
        Scheme::ALL.into_iter().find(|c| c.name().eq_ignore_ascii_case(s.trim())).unwrap_or(Scheme::Mono)
    }

    /// The accent: what an on-switch, the main button and the focus ring wear.
    /// Mono's is Spectral's primary ink; an accent never touches the light,
    /// the glass or the annotation colours.
    pub fn accent(self) -> u32 {
        match self {
            Scheme::Mono => spectral::TEXT,
            Scheme::Pink => 0xFC0C7A,
            Scheme::Green => 0x2BE38A,
            Scheme::Cyan => 0x2CC7EC,
            Scheme::Yellow => 0xF5CB3A,
            Scheme::Orange => 0xFF7A1F,
        }
    }

    /// Warnings, never read as the accent.
    pub fn warn(self) -> u32 {
        match self {
            Scheme::Yellow => 0xFF8A3D,
            Scheme::Orange => 0xFFE23D,
            _ => 0xFFB020,
        }
    }

    /// Errors.
    pub fn danger(self) -> u32 {
        match self {
            Scheme::Pink => 0xFF6A33,
            Scheme::Yellow => 0xFF4D6A,
            Scheme::Orange => 0xFF3B5C,
            _ => 0xFF5C3A,
        }
    }

    /// Success marks (the toast's check).
    pub fn ok(self) -> u32 {
        match self {
            Scheme::Green => 0x7FD7FF,
            _ => 0x3DF5C8,
        }
    }

    /// The face of a "white" element (the main button, an on-switch), flat:
    /// Spectral's primary ink for Mono, the accent lifted 20 % toward white
    /// for the others. Both ends are the same (no gradient, grain or sheen).
    pub fn white_stops(self) -> (u32, u32) {
        let face = match self {
            Scheme::Mono => spectral::TEXT,
            s => lift_white(s.accent(), 0.20),
        };
        (face, face)
    }

    /// Text on a "white" element: Spectral's surface.
    pub fn on_white(self) -> u32 { spectral::SURFACE }
}

/// `c` mixed toward white by `t`.
pub fn lift_white(c: u32, t: f32) -> u32 {
    let ch = |s: u32| { let v = ((c >> s) & 0xFF) as f32; ((v + (255.0 - v) * t).round() as u32) << s };
    ch(16) | ch(8) | ch(0)
}

/// What the windows sit on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Background {
    Soft,
    Black,
}

/// The scheme and background everything is drawn in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Look {
    pub scheme: Scheme,
    pub background: Background,
}

impl Look {
    /// The editor and everything over a picture: always Mono on Soft, so a
    /// screenshot's chrome looks the same whatever the settings.
    pub const EDITOR: Look = Look { scheme: Scheme::Mono, background: Background::Soft };

    pub fn from_settings(s: &snapflare_core::settings::AppSettings) -> Look {
        Look {
            scheme: Scheme::parse(&s.theme),
            background: if s.black_background() { Background::Black } else { Background::Soft },
        }
    }

    pub fn black(self) -> bool { self.background == Background::Black }

    /// The window glass a larger window is drawn on (Settings, Welcome, the dialogs): the
    /// brief's base tint at the windows' own opacity (2026-11-28); Black's densest glass for OLED.
    pub fn glass(self) -> spectral::Glass { if self.black() { spectral::snap::BLACK } else { spectral::snap::WINDOW_GLASS } }
    /// The Secondary glass of the tray menu.
    pub fn menu_glass(self) -> spectral::Glass { if self.black() { spectral::snap::BLACK } else { spectral::snap::SECONDARY } }
    /// A raised step on the glass (a group, a keycap's face, an idle chip).
    pub fn elevated(self) -> u32 { if self.black() { spectral::snap::BLACK_ELEVATED } else { spectral::ELEVATED } }
    /// A selected or pressed step.
    pub fn selected(self) -> u32 { if self.black() { spectral::snap::BLACK_SELECTED } else { spectral::SELECTED } }
    /// The quiet ring around a surface.
    pub fn border(self) -> u32 { if self.black() { spectral::snap::BLACK_BORDER } else { spectral::BORDER } }

    /// The window body, top and bottom: the glass's tint (flat).
    pub fn window_body(self) -> (u32, u32) { let t = self.glass().tint; (t, t) }
    /// A menu or the tray, top and bottom: its glass's tint (flat).
    pub fn menu_body(self) -> (u32, u32) { let t = self.menu_glass().tint; (t, t) }
    /// A tile (a group's surface), top and bottom: the raised step (flat).
    pub fn tile(self) -> (u32, u32) { (self.elevated(), self.elevated()) }
    /// The plain page color under everything: the glass's tint.
    pub fn page(self) -> u32 { self.glass().tint }
}

/// Text colors, one meaning each, from Spectral's inks (PLAN F10).
pub mod text {
    use super::spectral::{self, snap};
    /// Titles, labels, values.
    pub const PRIMARY: u32 = spectral::TEXT;
    /// A menu row's words.
    pub const MENU: u32 = spectral::TEXT;
    /// A quiet action's words.
    pub const ACTION: u32 = spectral::TEXT_2;
    /// Secondary words: a tray section title, a helper line, a note.
    pub const SUBLINE: u32 = spectral::TEXT_2;
    /// A sidebar page at rest.
    pub const NAV_IDLE: u32 = spectral::TEXT_2;
    /// A caption over options, a Settings group label.
    pub const CAPTION: u32 = spectral::HEADING;
    /// An idle row's icon.
    pub const ICON: u32 = spectral::HEADING;
    pub const HINT: u32 = snap::HINT;
    pub const STEP_IDLE: u32 = snap::STEP_IDLE;
    pub const DISABLED: u32 = snap::DISABLED;
    /// The words on a quiet button or dropdown that cannot be used now.
    pub const DISABLED_CONTROL: u32 = snap::DISABLED_TEXT;
    /// What is picked: a page, a hovered icon.
    pub const SELECTED: u32 = spectral::TEXT;
    pub const GHOST: u32 = spectral::LEGEND;
    /// A keycap's legend.
    pub const KEY: u32 = spectral::LEGEND;
    pub const SMALL_KEY: u32 = spectral::LEGEND;
    /// An idle chip's words.
    pub const CHIP: u32 = spectral::TEXT_2;
}

/// Radii: window, menu or panel, tile, row or button, key or chip. Desktop
/// windows take DWM's own corner (8 px); these are the overlay's panels and
/// the surfaces inside a window.
pub mod radius {
    pub const WINDOW: f32 = 12.0;
    pub const MENU: f32 = super::spectral::radius::POPOVER;
    pub const TILE: f32 = 8.0;
    pub const ROW: f32 = super::spectral::radius::ROW;
    pub const KEY: f32 = super::spectral::radius::KEY;
}

/// A window's body filling `out` with its glass, flat: for a window with no
/// light of its own. Lit windows lay their [`base::LightField`] instead.
pub fn window_body(out: &mut dyn snapflare_core::pixels::PixelWriter, look: Look) {
    let (w, h) = out.size();
    let tint = look.glass().tint;
    for y in 0..h { out.fill_run(0, w, y, tint); }
}

/// White at `a` over the box `(x, y, w, h)` of `out`, clipped.
pub fn lighten(out: &mut dyn snapflare_core::pixels::PixelWriter, x: i32, y: i32, w: i32, h: i32, a: f32) {
    // Through a scaled frame, per device pixel, so text under it keeps its pixels.
    // A one-pixel line is a hairline: whole device pixels, the same width
    // wherever it lies (logical blocks alternate 1 and 2 pixels at 150 %).
    let drawn = snapflare_core::pixels::on_device(out, |dev, s, o| {
        let mut r = snapflare_core::dpi::to_device_rect((x, y, w, h), s);
        let line = crate::look::paint::hair(s) as i32;
        // (One logical pixel each way is a dot of a vertical line drawn row by
        // row: its width is the hairline, its rows stay blocks so they meet.)
        if h == 1 && w > 1 { r.3 = line; }
        if w == 1 { r.2 = line; }
        lighten(dev, r.0 + o.0, r.1 + o.1, r.2, r.3, a);
    });
    if drawn.is_some() { return; }
    let (fw, fh) = out.size();
    let k = (a * 255.0).round() as u32;
    for py in y.max(0)..(y + h).min(fh) {
        for px in x.max(0)..(x + w).min(fw) {
            let under = out.read(px, py);
            out.put(px, py, snapflare_core::pixels::mix(under, 0xFFFFFF, k));
        }
    }
}

static CURRENT: AtomicU8 = AtomicU8::new(0);

/// The look the dialogs draw with (Settings' accent and background).
pub fn current() -> Look {
    let v = CURRENT.load(Ordering::Relaxed);
    Look {
        scheme: Scheme::ALL.get((v & 0x7F) as usize).copied().unwrap_or(Scheme::Mono),
        background: if v & 0x80 != 0 { Background::Black } else { Background::Soft },
    }
}

/// Take the look `settings` names, from every dialog's next frame.
pub fn apply(settings: &snapflare_core::settings::AppSettings) {
    let l = Look::from_settings(settings);
    let i = Scheme::ALL.iter().position(|s| *s == l.scheme).unwrap_or(0) as u8;
    CURRENT.store(i | if l.black() { 0x80 } else { 0 }, Ordering::Relaxed);
}

/// Held by every test that flips the global look ([`apply`]), so tests on
/// other threads never see it change mid-check.
#[cfg(test)]
pub(crate) fn test_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// Tests: a picture's fingerprint (64-bit FNV-1a over its pixels), so a
/// golden render is kept as one number.
#[cfg(test)]
pub(crate) fn fingerprint(px: &[u32]) -> u64 {
    px.iter().flat_map(|p| p.to_le_bytes()).fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The strip over a window body, as Settings draws it, with Close lit: the same pixels in
    /// every accent (an accent never colours the strip or a divider).
    #[test]
    fn the_strip_keeps_its_golden_pixels() {
        let mut got = Vec::new();
        for scheme in [Scheme::Mono, Scheme::Pink] {
            let look = Look { scheme, background: Background::Soft };
            let (w, h) = (760usize, 120usize);
            let mut buf = vec![0u32; w * h];
            let mut out = snapflare_core::pixels::Pixels::new(&mut buf, w, h);
            window_body(&mut out, look);
            strip::draw(&mut out, &mut widgets::Sprites::default(), w as i32, strip::SETTINGS_H, "Settings", look,
                        Some(strip::Button::Close));
            got.push(fingerprint(&buf));
        }
        assert_eq!(got, [4930607614493056834u64, 4930607614493056834], "the strip's pixels changed");
    }

    fn lin(c: u32) -> [f32; 3] {
        let f = |v: u32| { let v = v as f32 / 255.0; if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) } };
        [f((c >> 16) & 0xFF), f((c >> 8) & 0xFF), f(c & 0xFF)]
    }

    pub(crate) fn luminance(c: u32) -> f32 { let [r, g, b] = lin(c); 0.2126 * r + 0.7152 * g + 0.0722 * b }

    pub(crate) fn contrast(a: u32, b: u32) -> f32 {
        let (x, y) = (luminance(a), luminance(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    fn oklab(c: u32) -> [f32; 3] {
        let [r, g, b] = lin(c);
        let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
        let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
        let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
        [0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
         1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
         0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s]
    }

    #[test]
    fn status_colors_never_read_as_the_accent_and_stay_legible() {
        for s in Scheme::ALL {
            let set = [("accent", s.accent()), ("warn", s.warn()), ("danger", s.danger()), ("ok", s.ok())];
            for (i, (an, a)) in set.iter().enumerate() {
                for (bn, b) in &set[i + 1..] {
                    let (p, q) = (oklab(*a), oklab(*b));
                    let de = ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2)).sqrt();
                    assert!(de >= 0.12, "{s:?}: {an} and {bn} only {de:.3} apart");
                    let (ca, cb) = (p[1].hypot(p[2]), q[1].hypot(q[2]));
                    if ca > 0.05 && cb > 0.05 {
                        let (ha, hb) = (p[2].atan2(p[1]).to_degrees(), q[2].atan2(q[1]).to_degrees());
                        let dh = (ha - hb).abs().min(360.0 - (ha - hb).abs());
                        assert!(dh >= 30.0, "{s:?}: {an} and {bn} hues only {dh:.1} degrees apart");
                    }
                }
            }
            for status in [s.warn(), s.danger(), s.ok()] {
                for bg in [Look { scheme: s, background: Background::Soft }, Look { scheme: s, background: Background::Black }] {
                    for surface in [bg.window_body().0, bg.tile().0] {
                        assert!(contrast(status, surface) >= 4.5, "{s:?} {status:06X} on {surface:06X}");
                    }
                }
            }
        }
    }

    #[test]
    fn stored_names_round_trip_and_anything_else_is_mono() {
        for s in Scheme::ALL { assert_eq!(Scheme::parse(s.name()), s); }
        for other in ["", "Light", "Dark", "Purple"] { assert_eq!(Scheme::parse(other), Scheme::Mono); }
    }

    #[test]
    fn the_accent_recipe_lifts_toward_white() {
        // Flat: one face, the accent lifted 20 % toward white; Mono's is the primary ink.
        let (top, bottom) = Scheme::Pink.white_stops();
        assert_eq!((top, bottom), (lift_white(0xFC0C7A, 0.20), lift_white(0xFC0C7A, 0.20)));
        assert!(luminance(top) > luminance(0xFC0C7A));
        assert_eq!(Scheme::Mono.white_stops(), (spectral::TEXT, spectral::TEXT));
    }
}
