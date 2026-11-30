//! The app's own words (labels, buttons, menus, titles) in Geist.
//!
//! Annotation text keeps its own path in [`super`]; this one is for the UI:
//!
//! - **Faces.** Geist Regular, Medium, SemiBold and Bold; characters Geist
//!   lacks fall back to Noto Sans (SemiBold, from a subset, at weight 500 and
//!   up). Greek is always Noto, so a word never mixes faces.
//! - **Shaping.** Geist's standard ligatures (`fi`, `fl`, `tt`, arrows), its
//!   tabular digits when asked for, and its GPOS kerning, from
//!   [`crate::geist_tables`] (glyph ids, checked against the fonts' hashes).
//!   Advances are the font's own, unhinted, so widths match a browser's.
//! - **Rasterizing.** Outlines hinted by the font's own TrueType program
//!   (skrifa's interpreter, vertical only), at one of four subpixel x
//!   positions (whole pixels above 48 px), on a whole-pixel baseline. Light
//!   text on a dark surface goes through a coverage curve tuned against
//!   Chrome (spike S1b); dark text on light is linear.
//!
//! Glyph bitmaps are cached by face, glyph, size and subpixel position, with
//! a 16 MB budget; the least recently drawn go first.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, TryLockError};

use ab_glyph::{Font as _, FontRef, GlyphId};

use crate::geist_tables::{self as tables, FaceTables, Sub};
use crate::lru::Lru;
use crate::pixels::{mix, PixelWriter};

static GEIST_REGULAR: &[u8] = include_bytes!("../assets/fonts/Geist-Regular.ttf");
static GEIST_MEDIUM: &[u8] = include_bytes!("../assets/fonts/Geist-Medium.ttf");
static GEIST_SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/Geist-SemiBold.ttf");
static GEIST_BOLD: &[u8] = include_bytes!("../assets/fonts/Geist-Bold.ttf");
static NOTO_SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/NotoSans-SemiBold-subset.ttf");

/// How heavy the letters are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Weight {
    Regular,
    Medium,
    SemiBold,
    Bold,
}

/// How a piece of UI text is set: size in pixels per em, weight, extra
/// letter spacing in em (after every glyph, the last included), and digits
/// of equal width.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Style {
    pub px: f32,
    pub weight: Weight,
    pub tracking: f32,
    pub tabular: bool,
}

impl Style {
    pub const fn new(px: f32, weight: Weight) -> Style { Style { px, weight, tracking: 0.0, tabular: false } }
    pub const fn tracked(self, em: f32) -> Style { Style { tracking: em, ..self } }
    pub const fn tabular(self) -> Style { Style { tabular: true, ..self } }
}

/// How coverage becomes opacity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Curve {
    /// Light text on a dark surface: thickened as Chrome draws it.
    Light,
    /// Dark text on a light surface.
    Linear,
}

/// The faces, by index: 0 to 3 Geist by weight, 4 Noto Regular, 5 the Noto
/// SemiBold subset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Face {
    Geist(Weight),
    Noto,
    NotoSemi,
}

impl Face {
    fn index(self) -> usize {
        match self {
            Face::Geist(Weight::Regular) => 0,
            Face::Geist(Weight::Medium) => 1,
            Face::Geist(Weight::SemiBold) => 2,
            Face::Geist(Weight::Bold) => 3,
            Face::Noto => 4,
            Face::NotoSemi => 5,
        }
    }

    fn data(self) -> &'static [u8] {
        match self {
            Face::Geist(Weight::Regular) => GEIST_REGULAR,
            Face::Geist(Weight::Medium) => GEIST_MEDIUM,
            Face::Geist(Weight::SemiBold) => GEIST_SEMIBOLD,
            Face::Geist(Weight::Bold) => GEIST_BOLD,
            Face::Noto => super::FONT_DATA,
            Face::NotoSemi => NOTO_SEMIBOLD,
        }
    }

    fn tables(self) -> Option<&'static FaceTables> {
        match self {
            Face::Geist(Weight::Regular) => Some(&tables::REGULAR),
            Face::Geist(Weight::Medium) => Some(&tables::MEDIUM),
            Face::Geist(Weight::SemiBold) => Some(&tables::SEMIBOLD),
            Face::Geist(Weight::Bold) => Some(&tables::BOLD),
            _ => None,
        }
    }

    fn font(self) -> &'static FontRef<'static> {
        static FONTS: OnceLock<Vec<FontRef<'static>>> = OnceLock::new();
        let all = FONTS.get_or_init(|| {
            [Face::Geist(Weight::Regular), Face::Geist(Weight::Medium), Face::Geist(Weight::SemiBold),
             Face::Geist(Weight::Bold), Face::Noto, Face::NotoSemi]
                .iter()
                .map(|f| FontRef::try_from_slice(f.data()).expect("a built-in font is damaged"))
                .collect()
        });
        &all[self.index()]
    }

    fn units(self) -> f32 { self.font().units_per_em().unwrap_or(1000.0) }
}

/// Greek is always drawn by Noto (Geist has only a few Greek letters).
fn greek(c: char) -> bool { matches!(c as u32, 0x0370..=0x03FF | 0x1F00..=0x1FFF) }

/// The face and glyph `c` is drawn with at `weight`.
fn pick(c: char, weight: Weight) -> (Face, u16) {
    let geist = Face::Geist(weight);
    if !greek(c) {
        let id = geist.font().glyph_id(c);
        if id.0 != 0 { return (geist, id.0); }
    }
    if weight != Weight::Regular {
        let id = Face::NotoSemi.font().glyph_id(c);
        if id.0 != 0 { return (Face::NotoSemi, id.0); }
    }
    (Face::Noto, Face::Noto.font().glyph_id(c).0)
}

/// One glyph placed on a line: its face, id, and pen position in pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placed {
    pub face: Face,
    pub glyph: u16,
    pub x: f32,
}

/// A shaped line and how far it advances.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub glyphs: Vec<Placed>,
    pub width: f32,
}

fn apply_liga(t: &FaceTables, ids: &mut Vec<u16>) {
    let mut out = Vec::with_capacity(ids.len());
    let mut i = 0;
    while i < ids.len() {
        let hit = t.liga.iter().find(|l| l.first == ids[i] && ids[i + 1..].starts_with(l.rest));
        match hit {
            Some(l) => { out.push(l.glyph); i += 1 + l.rest.len(); }
            None => { out.push(ids[i]); i += 1; }
        }
    }
    *ids = out;
}

fn tnum(t: &FaceTables, id: u16) -> u16 {
    t.tnum.binary_search_by_key(&id, |&(a, _)| a).map_or(id, |i| t.tnum[i].1)
}

fn class_of(list: &[(u16, u16)], g: u16) -> u16 {
    list.binary_search_by_key(&g, |&(a, _)| a).map_or(0, |i| list[i].1)
}

/// The kerning between `left` and `right` in font units: each lookup's first
/// matching subtable, summed over lookups.
fn kern(t: &FaceTables, left: u16, right: u16) -> i32 {
    let mut total = 0;
    for lookup in t.kern {
        for sub in lookup.iter() {
            match sub {
                Sub::Pairs(pairs) => {
                    if let Ok(i) = pairs.binary_search_by(|p| (p.0, p.1).cmp(&(left, right))) {
                        total += pairs[i].2 as i32;
                        break;
                    }
                }
                Sub::Classes(c) => {
                    if c.coverage.binary_search(&left).is_ok() {
                        let (c1, c2) = (class_of(c.class1, left), class_of(c.class2, right));
                        total += c.values[c1 as usize * c.class2_count as usize + c2 as usize] as i32;
                        break;
                    }
                }
            }
        }
    }
    total
}

/// Shape `text` (one line) in `style`.
pub fn shape(text: &str, style: Style) -> Line {
    // Runs of one face.
    let mut runs: Vec<(Face, Vec<u16>)> = Vec::new();
    for c in text.chars().filter(|c| !c.is_control()) {
        // A combining mark stays in its letter's face when that face has it,
        // so an accented word never mixes faces.
        let mark = matches!(c as u32, 0x0300..=0x036F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0xFE20..=0xFE2F);
        let in_letter_face = runs.last().filter(|_| mark)
            .map(|(f, _)| (*f, f.font().glyph_id(c).0)).filter(|(_, g)| *g != 0);
        let (face, id) = in_letter_face.unwrap_or_else(|| pick(c, style.weight));
        match runs.last_mut() {
            Some((f, ids)) if *f == face => ids.push(id),
            _ => runs.push((face, vec![id])),
        }
    }
    let mut glyphs = Vec::with_capacity(text.len());
    let mut pen = 0.0f32;
    let track = style.tracking * style.px;
    for (face, mut ids) in runs {
        let font = face.font();
        let scale = style.px / face.units();
        if let Some(t) = face.tables() {
            apply_liga(t, &mut ids);
            if style.tabular { for id in ids.iter_mut() { *id = tnum(t, *id); } }
        }
        let mut before: Option<u16> = None;
        for id in ids {
            if let (Some(t), Some(left)) = (face.tables(), before) {
                pen += kern(t, left, id) as f32 * scale;
            }
            glyphs.push(Placed { face, glyph: id, x: pen });
            pen += font.h_advance_unscaled(GlyphId(id)) * scale + track;
            before = Some(id);
        }
    }
    Line { glyphs, width: pen.max(0.0) }
}

/// How far `text` advances in `style`.
pub fn width(text: &str, style: Style) -> f32 { shape(text, style).width }

/// From the top of a line box down to its baseline (Geist's ascender).
pub fn ascent(style: Style) -> f32 { 1.005 * style.px }

/// The height of one line as Chrome lays out `line-height: normal`: Geist's
/// ascent and descent (1.005 and 0.295 em) each rounded, then added.
pub fn line_height(style: Style) -> f32 { (1.005 * style.px).round() + (0.295 * style.px).round() }

#[cfg(test)]
#[test]
fn line_heights_match_chrome() {
    let h = |px: f32| line_height(Style::new(px, Weight::Regular));
    assert_eq!((h(12.0), h(12.5), h(13.0), h(13.5), h(22.0)), (16.0, 17.0, 17.0, 18.0, 28.0));
}

/// `text` cut short with an ellipsis to fit `max` pixels.
pub fn fit_end(text: &str, style: Style, max: f32) -> String {
    if width(text, style) <= max { return text.to_owned(); }
    let chars: Vec<char> = text.chars().collect();
    let mut keep = chars.len();
    while keep > 0 {
        keep -= 1;
        let candidate: String = chars[..keep].iter().collect::<String>().trim_end().to_owned() + "\u{2026}";
        if width(&candidate, style) <= max { return candidate; }
    }
    if width("\u{2026}", style) <= max { "\u{2026}".to_owned() } else { String::new() }
}

/// `text` with its middle replaced by an ellipsis to fit `max` pixels, two
/// thirds of what is kept from the end (these are mostly paths, and the file
/// name matters most).
pub fn fit_middle(text: &str, style: Style, max: f32) -> String {
    if width(text, style) <= max { return text.to_owned(); }
    let chars: Vec<char> = text.chars().collect();
    let mut kept = chars.len().saturating_sub(1);
    while kept > 0 {
        let from_end = (kept * 2 / 3).max(1).min(kept);
        let from_start = kept - from_end;
        let candidate: String = chars[..from_start].iter().chain(std::iter::once(&'\u{2026}'))
            .chain(chars[chars.len() - from_end..].iter()).collect();
        if width(&candidate, style) <= max { return candidate; }
        kept -= 1;
    }
    if width("\u{2026}", style) <= max { "\u{2026}".to_owned() } else { String::new() }
}

// ---- rasterizing ----

/// One glyph's coverage, with its top-left relative to the pen on the
/// baseline (y down).
struct Bitmap {
    left: i32,
    top: i32,
    w: usize,
    h: usize,
    cov: Vec<u8>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Key {
    face: Face,
    glyph: u16,
    px: u32,
    sub: u8,
}

/// Bytes of glyph bitmaps kept.
const CACHE_BUDGET: usize = 16 << 20;

/// Hinting instances kept (a face at a size each; the UI uses about 25,
/// and each scale a window is on adds its own set).
const HINTING_KEPT: usize = 96;

/// What one hinting instance is counted as: a plain estimate of the font
/// program's state it keeps (its storage, CVT and twilight points), not a
/// measured reading.
const HINTING_BYTES: usize = 32 << 10;

/// The shared cache's bytes, written on every insert, eviction and trim,
/// so reading it never takes the lock.
static BYTES: AtomicUsize = AtomicUsize::new(0);
/// Glyphs put in the shared cache since start.
static INSERTS: AtomicU64 = AtomicU64::new(0);

type Hinting = HashMap<(Face, u32), Option<Arc<skrifa::outline::HintingInstance>>>;

/// The UI's glyph bitmaps and hinting instances. Drawing rasterizes under
/// its lock; the loop only ever tries that lock ([`draw_line`]).
pub struct GlyphCache {
    glyphs: Lru<Key, Arc<Bitmap>>,
    hinting: Hinting,
    /// The shared one: its size and inserts are counted.
    shared: bool,
}

impl GlyphCache {
    fn new(shared: bool) -> GlyphCache { GlyphCache { glyphs: Lru::new(CACHE_BUDGET), hinting: HashMap::new(), shared } }

    fn bytes(&self) -> usize {
        self.glyphs.bytes() + self.hinting.values().flatten().count() * HINTING_BYTES
            + crate::lru::table_bytes(self.hinting.capacity(), std::mem::size_of::<((Face, u32), Option<Arc<()>>)>())
    }
}

fn cache() -> &'static Mutex<GlyphCache> {
    static C: OnceLock<Mutex<GlyphCache>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(GlyphCache::new(true)))
}

/// Runs `f` on the shared cache when its lock is free (or was left poisoned:
/// its maps are only ever left whole), and else on a fresh one, which draws
/// the same pixels uncached.
fn with_cache<R>(f: impl FnOnce(&mut GlyphCache) -> R) -> R {
    match cache().try_lock() {
        Ok(mut c) => f(&mut c),
        Err(TryLockError::Poisoned(p)) => f(&mut p.into_inner()),
        Err(TryLockError::WouldBlock) => f(&mut GlyphCache::new(false)),
    }
}

/// Glyphs rasterized into the shared cache since start (for tests: a
/// repeated frame adds none).
pub fn raster_count() -> u64 { INSERTS.load(Ordering::Relaxed) }

/// The shared cache's bytes, read without its lock.
pub fn cache_bytes() -> usize { BYTES.load(Ordering::Relaxed) }

/// Empties the shared cache with its storage and drops the hinting
/// instances. `None` while its lock is held (the caller tries again later);
/// else the bytes really released.
pub fn trim() -> Option<usize> {
    let mut c = match cache().try_lock() {
        Ok(c) => c,
        Err(TryLockError::Poisoned(p)) => p.into_inner(),
        Err(TryLockError::WouldBlock) => return None,
    };
    let freed = c.empty();
    BYTES.store(c.bytes(), Ordering::Relaxed);
    Some(freed)
}

impl GlyphCache {
    /// Lets every bitmap, hinting instance and table go; the bytes really
    /// released.
    fn empty(&mut self) -> usize {
        let hinting = self.bytes() - self.glyphs.bytes();
        let freed = self.glyphs.empty(|b| Arc::strong_count(b) == 1) + hinting;
        self.hinting = HashMap::new();
        freed
    }
}

struct Pen {
    curves: Vec<(u8, [(f32, f32); 4])>,
    at: (f32, f32),
    start: (f32, f32),
    dx: f32,
}

impl skrifa::outline::OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) { self.at = (x + self.dx, -y); self.start = self.at; }
    fn line_to(&mut self, x: f32, y: f32) {
        let p = (x + self.dx, -y);
        self.curves.push((2, [self.at, p, p, p]));
        self.at = p;
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        let p = (x + self.dx, -y);
        self.curves.push((3, [self.at, (cx + self.dx, -cy), p, p]));
        self.at = p;
    }
    fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        let p = (x + self.dx, -y);
        self.curves.push((4, [self.at, (ax + self.dx, -ay), (bx + self.dx, -by), p]));
        self.at = p;
    }
    fn close(&mut self) {
        if self.at != self.start { self.curves.push((2, [self.at, self.start, self.start, self.start])); }
        self.at = self.start;
    }
}

fn hinting(c: &mut GlyphCache, face: Face, px: f32) -> Option<Arc<skrifa::outline::HintingInstance>> {
    use skrifa::instance::{LocationRef, Size};
    use skrifa::outline::{Engine, HintingInstance, HintingOptions, SmoothMode, Target};
    use skrifa::MetadataProvider;
    if let Some(h) = c.hinting.get(&(face, px.to_bits())) { return h.clone(); }
    // Sizes come from a short list; anything past it starts the list over.
    if c.hinting.len() >= HINTING_KEPT { c.hinting.clear(); }
    let made = skrifa::FontRef::new(face.data()).ok().and_then(|f| {
        let options = HintingOptions {
            engine: Engine::Interpreter,
            target: Target::Smooth { mode: SmoothMode::Normal, symmetric_rendering: true, preserve_linear_metrics: true },
        };
        HintingInstance::new(&f.outline_glyphs(), Size::new(px), LocationRef::default(), options).ok().map(Arc::new)
    });
    c.hinting.insert((face, px.to_bits()), made.clone());
    made
}

fn rasterize(c: &mut GlyphCache, key: Key) -> Bitmap {
    use skrifa::instance::{LocationRef, Size};
    use skrifa::outline::DrawSettings;
    use skrifa::MetadataProvider;
    let empty = Bitmap { left: 0, top: 0, w: 0, h: 0, cov: Vec::new() };
    let px = f32::from_bits(key.px);
    let Ok(font) = skrifa::FontRef::new(key.face.data()) else { return empty };
    let outlines = font.outline_glyphs();
    let Some(glyph) = outlines.get(skrifa::GlyphId::new(key.glyph as u32)) else { return empty };
    let mut pen = Pen { curves: Vec::new(), at: (0.0, 0.0), start: (0.0, 0.0), dx: key.sub as f32 / 4.0 };
    let drawn = match hinting(c, key.face, px) {
        Some(h) => glyph.draw(DrawSettings::hinted(&h, false), &mut pen),
        None => glyph.draw(DrawSettings::unhinted(Size::new(px), LocationRef::default()), &mut pen),
    };
    if drawn.is_err() || pen.curves.is_empty() { return empty; }
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for (n, pts) in &pen.curves {
        for p in &pts[..*n as usize] { x0 = x0.min(p.0); y0 = y0.min(p.1); x1 = x1.max(p.0); y1 = y1.max(p.1); }
    }
    let (bx, by) = (x0.floor(), y0.floor());
    let (w, h) = ((x1.ceil() - bx) as usize + 1, (y1.ceil() - by) as usize + 1);
    if w * h > 4 << 20 { return empty; }
    let mut r = ab_glyph_rasterizer::Rasterizer::new(w, h);
    let o = |p: (f32, f32)| ab_glyph_rasterizer::point(p.0 - bx, p.1 - by);
    for (n, p) in &pen.curves {
        match n {
            2 => r.draw_line(o(p[0]), o(p[1])),
            3 => r.draw_quad(o(p[0]), o(p[1]), o(p[2])),
            _ => r.draw_cubic(o(p[0]), o(p[1]), o(p[2]), o(p[3])),
        }
    }
    let mut cov = vec![0u8; w * h];
    r.for_each_pixel(|i, v| cov[i] = (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
    Bitmap { left: bx as i32, top: by as i32, w, h, cov }
}

fn bitmap(c: &mut GlyphCache, key: Key) -> Arc<Bitmap> {
    if let Some(b) = c.glyphs.get(&key) { return b.clone(); }
    let fresh = Arc::new(rasterize(c, key));
    // The `Arc`'s counts and the bitmap's fields, then its coverage.
    let bytes = 16 + std::mem::size_of::<Bitmap>() + fresh.cov.capacity();
    c.glyphs.insert(key, fresh.clone(), bytes);
    if c.shared {
        INSERTS.fetch_add(1, Ordering::Relaxed);
        BYTES.store(c.bytes(), Ordering::Relaxed);
    }
    fresh
}

/// The light-on-dark coverage curve: `255 * (c / 255)^(1 / 2.5)`.
fn light_curve() -> &'static [u8; 256] {
    static T: OnceLock<[u8; 256]> = OnceLock::new();
    T.get_or_init(|| {
        let mut t = [0u8; 256];
        for (i, v) in t.iter_mut().enumerate() { *v = (255.0 * (i as f32 / 255.0).powf(1.0 / 2.5) + 0.5) as u8; }
        t
    })
}

/// Draw `text` with its pen starting at `x` on baseline `baseline`, in
/// `color` (`0x00RRGGBB`). Returns how far it advanced.
pub fn draw(out: &mut dyn PixelWriter, x: f32, baseline: i32, text: &str, style: Style, color: u32, curve: Curve) -> f32 {
    let line = shape(text, style);
    draw_line(out, x, baseline, &line, style, color, curve);
    line.width
}

/// Draw `text` with the top of its line box at `top`.
pub fn draw_top(out: &mut dyn PixelWriter, x: f32, top: i32, text: &str, style: Style, color: u32, curve: Curve) -> f32 {
    draw(out, x, top + ascent(style).round() as i32, text, style, color, curve)
}

/// Draw an already shaped line: the loop's form. It only tries the glyph
/// cache's lock, and while another thread holds it draws uncached, to the
/// same pixels.
pub fn draw_line(out: &mut dyn PixelWriter, x: f32, baseline: i32, line: &Line, style: Style, color: u32, curve: Curve) {
    with_cache(|c| draw_line_locked(c, out, x, baseline, line, style, color, curve));
}

/// [`draw_line`] with the glyph cache already locked, for a worker that
/// takes the lock itself.
#[allow(clippy::too_many_arguments)] // draw_line's own, and the cache
pub fn draw_line_locked(c: &mut GlyphCache, out: &mut dyn PixelWriter, x: f32, baseline: i32, line: &Line, style: Style,
                        color: u32, curve: Curve) {
    // Through a scaled frame the glyphs are hinted and rasterized at the
    // device size on the device frame: the line keeps its logical shape
    // (advances are linear), only its pixels are the screen's own.
    let drawn = crate::pixels::on_device(out, |dev, s, origin| {
        let device_style = Style { px: style.px * s, ..style };
        let at_x = origin.0 as f32 + x * s;
        let base = origin.1 + crate::dpi::to_device(baseline as f32, s);
        draw_glyphs(c, dev, line, s, at_x, base, device_style, color, curve);
    });
    if drawn.is_none() { draw_glyphs(c, out, line, 1.0, x, baseline, style, color, curve); }
}

/// `line`'s glyphs (placed at `scale` times their logical pen positions) with
/// the pen starting at `x` on `baseline`, rasterized at `style`.
#[allow(clippy::too_many_arguments)]
fn draw_glyphs(c: &mut GlyphCache, out: &mut dyn PixelWriter, line: &Line, scale: f32, x: f32, baseline: i32, style: Style,
               color: u32, curve: Curve) {
    let (fw, fh) = out.size();
    let table = light_curve();
    let whole = style.px > 48.0;
    for g in &line.glyphs {
        let at = x + g.x * scale;
        let (ix, sub) = if whole {
            (at.round() as i32, 0)
        } else {
            let floor = at.floor();
            let s = ((at - floor) * 4.0).round() as i32;
            if s == 4 { (floor as i32 + 1, 0) } else { (floor as i32, s as u8) }
        };
        let b = bitmap(c, Key { face: g.face, glyph: g.glyph, px: style.px.to_bits(), sub });
        for row in 0..b.h as i32 {
            let y = baseline + b.top + row;
            if y < 0 || y >= fh { continue; }
            for col in 0..b.w as i32 {
                let px = ix + b.left + col;
                if px < 0 || px >= fw { continue; }
                let c = b.cov[(row as usize) * b.w + col as usize];
                if c == 0 { continue; }
                let a = if curve == Curve::Light { table[c as usize] } else { c } as u32;
                let under = out.read(px, y);
                out.put(px, y, mix(under, color, a));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pixels::Pixels;

    const BODY: Style = Style::new(13.0, Weight::Regular);

    #[test]
    fn the_tables_match_the_fonts_they_came_from() {
        use sha2::Digest as _;
        for (face, t) in [(GEIST_REGULAR, &tables::REGULAR), (GEIST_MEDIUM, &tables::MEDIUM),
                          (GEIST_SEMIBOLD, &tables::SEMIBOLD), (GEIST_BOLD, &tables::BOLD)] {
            let hex: String = sha2::Sha256::digest(face).iter().map(|b| format!("{b:02x}")).collect();
            assert_eq!(hex, t.sha256, "regenerate geist_tables.rs with tools/geist_tables.py");
        }
    }

    #[test]
    fn tabular_digits_are_all_one_width() {
        let tab = BODY.tabular();
        assert!((width("11:11", tab) - width("00:00", tab)).abs() < 0.001);
        assert!((width("1", tab) - width("8", tab)).abs() < 0.001);
        // Without tnum Geist's digits are proportional.
        assert!((width("1111", BODY) - width("0000", BODY)).abs() > 0.5);
    }

    #[test]
    fn kerning_closes_the_classic_pairs() {
        // Widths measured against Chrome in spike S1b match these rules to
        // 0.0003 px; here, each pair is tighter kerned than apart.
        for pair in ["AV", "To", "Ty", "eT"] {
            let (a, b): (String, String) = (pair[..1].into(), pair[1..].into());
            let apart = width(&a, BODY) + width(&b, BODY);
            assert!(width(pair, BODY) < apart - 0.2, "{pair}: {} vs {apart}", width(pair, BODY));
        }
    }

    #[test]
    fn widths_match_what_chrome_measured() {
        // Chrome's measureText for these lines (spike S1b, proof/kern.py).
        let cases = [("Settings", Style::new(13.5, Weight::SemiBold), 54.324),
                     ("Start with Windows", Style::new(13.5, Weight::Medium), 123.525),
                     ("Snapflare", Style::new(14.0, Weight::SemiBold), 65.408),
                     ("eT AV To Ty 0123456789", BODY, 144.040)];
        for (text, style, chrome) in cases {
            let w = width(text, style);
            assert!((w - chrome).abs() < 0.01, "{text}: {w} vs Chrome {chrome}");
        }
    }

    #[test]
    fn ligatures_join_and_greek_is_always_noto() {
        let fl = shape("fl", BODY);
        assert_eq!(fl.glyphs.len(), 1, "fl is one ligature glyph");
        let greek = shape("Ωμέγα", Style::new(13.0, Weight::SemiBold));
        assert!(greek.glyphs.iter().all(|g| g.face == Face::NotoSemi), "{greek:?}");
        let plain = shape("Ωμέγα", BODY);
        assert!(plain.glyphs.iter().all(|g| g.face == Face::Noto));
        assert!(shape("Snap", BODY).glyphs.iter().all(|g| g.face == Face::Geist(Weight::Regular)));
    }

    #[test]
    fn tracking_follows_every_glyph() {
        let tracked = BODY.tracked(0.1);
        assert!((width("abc", tracked) - width("abc", BODY) - 3.0 * 1.3).abs() < 0.001);
    }

    #[test]
    fn text_is_fitted_with_an_ellipsis() {
        let s = Style::new(12.0, Weight::Regular);
        let long = "C:\\Users\\someone\\Pictures\\Screenshots\\shot.png";
        let end = fit_end(long, s, 80.0);
        assert!(end.ends_with('\u{2026}') && width(&end, s) <= 80.0, "{end}");
        let mid = fit_middle(long, s, 120.0);
        assert!(mid.contains('\u{2026}') && mid.ends_with("shot.png") && width(&mid, s) <= 120.0, "{mid}");
        assert_eq!(fit_end("short", s, 200.0), "short");
    }

    #[test]
    fn drawing_inks_the_box_and_a_second_frame_rasterizes_nothing() {
        // A cache of the test's own, so no other test's draws or holds of
        // the shared one change what it counts.
        let style = Style::new(13.5, Weight::SemiBold);
        let line = shape("Settings", style);
        assert!(line.width > 50.0);
        let baseline = 4 + ascent(style).round() as i32;
        let mut cache = GlyphCache::new(false);
        let frame = |cache: &mut GlyphCache| {
            let mut buf = vec![0x141417u32; 120 * 30];
            draw_line_locked(cache, &mut Pixels::new(&mut buf, 120, 30), 4.0, baseline, &line, style, 0xEDEDEF,
                Curve::Light);
            buf
        };
        let buf = frame(&mut cache);
        let inked = buf.iter().filter(|&&c| c != 0x141417).count();
        assert!(inked > 100, "only {inked} pixels inked");
        let before = cache.glyphs.len();
        assert!(before > 0);
        let again = frame(&mut cache);
        assert_eq!(cache.glyphs.len(), before, "the second frame came from the cache");
        assert_eq!(buf, again);
    }

    #[test]
    fn a_draw_while_the_cache_is_held_returns_at_once_with_the_same_pixels() {
        let style = Style::new(14.5, Weight::Medium);
        let frame = |f: &dyn Fn(&mut Pixels)| {
            let mut buf = vec![0x141417u32; 160 * 30];
            f(&mut Pixels::new(&mut buf, 160, 30));
            buf
        };
        let line = shape("Held glyphs 0123", style);
        let cached = { frame(&|p| draw_line(p, 3.25, 20, &line, style, 0xEDEDEF, Curve::Light));
                       frame(&|p| draw_line(p, 3.25, 20, &line, style, 0xEDEDEF, Curve::Light)) };
        let uncached = frame(&|p| draw_line_locked(&mut GlyphCache::new(false), p, 3.25, 20, &line, style, 0xEDEDEF, Curve::Light));
        let (held_tx, held_rx) = std::sync::mpsc::channel();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let worker = std::thread::spawn(move || {
            let _held = cache().lock().unwrap();
            held_tx.send(()).unwrap();
            let _ = done_rx.recv_timeout(std::time::Duration::from_secs(10));
        });
        held_rx.recv().unwrap();
        let start = std::time::Instant::now();
        let meanwhile = frame(&|p| draw_line(p, 3.25, 20, &line, style, 0xEDEDEF, Curve::Light));
        assert!(start.elapsed() < std::time::Duration::from_secs(2), "the draw waited for the lock");
        assert_eq!(trim(), None, "a trim while the cache is held is busy");
        done_tx.send(()).unwrap();
        worker.join().unwrap();
        assert!(meanwhile == cached && meanwhile == uncached);
    }

    #[test]
    fn a_trim_empties_the_cache_and_the_next_draw_is_the_same() {
        let style = Style::new(17.0, Weight::Bold);
        let line = shape("Trimmed", style);
        let mut c = GlyphCache::new(false);
        let draw_once = |c: &mut GlyphCache| {
            let mut buf = vec![0u32; 120 * 30];
            draw_line_locked(c, &mut Pixels::new(&mut buf, 120, 30), 2.0, 20, &line, style, 0xFFFFFF, Curve::Linear);
            buf
        };
        let before = draw_once(&mut c);
        let held = c.bytes();
        assert!(held > 6 * 16 && !c.hinting.is_empty());
        assert_eq!(c.empty(), held, "nothing else holds a bitmap, so all of it goes");
        assert_eq!((c.bytes(), c.glyphs.len(), c.hinting.len()), (0, 0, 0));
        assert_eq!(draw_once(&mut c), before);
    }

    /// Through a 2x frame a line is the same line set at twice the size at
    /// twice the place: hinted and rasterized for the screen, not a stretch
    /// of the 1x pixels.
    #[test]
    fn a_scaled_frame_draws_text_at_its_device_size() {
        let style = Style::new(13.0, Weight::Medium);
        let line = shape("Settings 0123", style);
        let mut c = GlyphCache::new(false);
        let mut scaled = vec![0x101012u32; 240 * 60];
        {
            let mut dev = Pixels::new(&mut scaled, 240, 60);
            let mut out = crate::pixels::Scaled::new(&mut dev, 2.0);
            draw_line_locked(&mut c, &mut out, 3.25, 20, &line, style, 0xFFFFFF, Curve::Light);
        }
        let mut direct = vec![0x101012u32; 240 * 60];
        let big = Style { px: 26.0, ..style };
        draw_line_locked(&mut c, &mut Pixels::new(&mut direct, 240, 60), 6.5, 40, &shape("Settings 0123", big), big, 0xFFFFFF, Curve::Light);
        assert!(scaled == direct, "the 2x line is the line set at 26 px");
        let mut small = vec![0x101012u32; 120 * 30];
        draw_line_locked(&mut c, &mut Pixels::new(&mut small, 120, 30), 3.25, 20, &line, style, 0xFFFFFF, Curve::Light);
        let stretched: Vec<u32> = (0..240 * 60).map(|i| small[(i / 240 / 2) * 120 + (i % 240) / 2]).collect();
        assert!(stretched != scaled, "not the 1x pixels stretched");
    }

    #[test]
    fn the_light_curve_thickens_partial_coverage() {
        let t = light_curve();
        assert_eq!((t[0], t[255]), (0, 255));
        assert_eq!(t[128], 194);
        assert!(t.windows(2).all(|w| w[0] <= w[1]));
    }
}
