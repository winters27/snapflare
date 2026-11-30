//! How Welcome comes in: the empty glass first, then the light over it, then
//! the mark and its words, the shortcut under them and the footer, each a
//! little after the last; and how one step gives way to the next. Pure over
//! whole presented frames (premultiplied `0xAARRGGBB`), so the window draws
//! each picture once and only blends while it moves.

use std::time::Duration;

/// Between two frames while Welcome moves.
pub(crate) const FRAME: Duration = Duration::from_millis(16);
/// One step giving way to the next.
pub(crate) const STEP: Duration = Duration::from_millis(220);
/// The whole way in.
pub(crate) const INTRO: Duration = Duration::from_millis(1350);
/// How far below its place a part starts (logical px).
const RISE: f32 = 10.0;

/// When each part of the way in starts and ends, in ms.
const GLASS: (f32, f32) = (0.0, 260.0);
const LIGHT: (f32, f32) = (120.0, 800.0);
const HERO: (f32, f32) = (380.0, 940.0);
const LOWER: (f32, f32) = (620.0, 1160.0);
const FOOTER: (f32, f32) = (840.0, 1350.0);

/// How far each part has come, 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Stage { pub glass: f32, pub light: f32, pub hero: f32, pub lower: f32, pub footer: f32 }

/// Fast at first, settling at its end.
fn settle(x: f32) -> f32 { 1.0 - (1.0 - x.clamp(0.0, 1.0)).powi(3) }

/// The way in at `t` since the first frame.
pub(crate) fn intro_at(t: Duration) -> Stage {
    let ms = t.as_secs_f32() * 1000.0;
    let part = |(from, to): (f32, f32)| settle((ms - from) / (to - from));
    Stage { glass: part(GLASS), light: part(LIGHT), hero: part(HERO), lower: part(LOWER), footer: part(FOOTER) }
}

/// How far one step has given way to the next.
pub(crate) fn step_at(t: Duration) -> f32 { settle(t.as_secs_f32() / STEP.as_secs_f32()) }

/// Where the parts lie, in device rows: above `hero` the window's own top
/// (Close), then the mark and its words, then from `lower` the step's part,
/// then from `footer` the footer.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Rows { pub hero: usize, pub lower: usize, pub footer: usize }

/// Every second channel of a pixel, the two taken at once.
const PAIR: u32 = 0x00FF_00FF;

/// Each channel of `c` at `k` 256ths.
fn at(c: u32, k: i32) -> u32 {
    if k >= 256 { return c; }
    let k = k as u32;
    (((((c >> 8) & PAIR) * k) >> 8) & PAIR) << 8 | ((((c & PAIR) * k) >> 8) & PAIR)
}

/// `a` to `b`, `k` 256ths of the way, every channel.
fn lerp(a: u32, b: u32, k: i32) -> u32 {
    if k >= 256 { return b; }
    let (l, k) = ((256 - k) as u32, k as u32);
    let two = |a: u32, b: u32| ((a * l + b * k + 0x0080_0080) >> 8) & PAIR;
    two((a >> 8) & PAIR, (b >> 8) & PAIR) << 8 | two(a & PAIR, b & PAIR)
}

/// `p` with `k` 256ths of what `to` adds to (or takes from) `from`, no
/// channel above its alpha (the two can come from another row than `p`).
fn add(p: u32, from: u32, to: u32, k: i32) -> u32 {
    if from == to { return p; }
    let ch = |s: u32, most: i32| {
        let (x, f, t) = (((p >> s) & 0xFF) as i32, ((from >> s) & 0xFF) as i32, ((to >> s) & 0xFF) as i32);
        (x + (((t - f) * k + 128) >> 8)).clamp(0, most) as u32
    };
    let a = ch(24, 255);
    let most = a as i32;
    (a << 24) | (ch(16, most) << 16) | (ch(8, most) << 8) | ch(0, most)
}

fn in_256ths(k: f32) -> i32 { (k.clamp(0.0, 1.0) * 256.0).round() as i32 }

/// The way in at `stage` into `out`, `w` px a row: the flat glass `pane`
/// (one colour), the lit empty window `under` and the whole step `to`.
pub(crate) fn intro_frame(out: &mut [u32], w: usize, stage: Stage, pane: u32, under: &[u32], to: &[u32], rows: Rows, scale: f32) {
    if w == 0 || under.len() != out.len() || to.len() != out.len() { return; }
    let h = out.len() / w;
    let (glass, light) = (in_256ths(stage.glass), in_256ths(stage.light));
    let rise = |k: f32| ((1.0 - k) * RISE * scale).round() as usize;
    for (y, row) in out.chunks_exact_mut(w).enumerate() {
        // The part this row is in: its first row, how far in, how far below its place.
        let (top, k, down) = if y < rows.hero { (0, stage.footer, 0) }
            else if y < rows.lower { (rows.hero, stage.hero, rise(stage.hero)) }
            else if y < rows.footer { (rows.lower, stage.lower, rise(stage.lower)) }
            else { (rows.footer, stage.footer, 0) };
        let k = in_256ths(k);
        // What lands here comes from `down` rows up, within its own part.
        let from = (k > 0 && y >= top + down && y - down < h).then(|| (y - down) * w);
        let here = y * w;
        for (x, o) in row.iter_mut().enumerate() {
            let mut p = lerp(pane, under[here + x], light);
            if let Some(f) = from { p = add(p, under[f + x], to[f + x], k); }
            *o = at(p, glass);
        }
    }
}

/// One step, `k` of the way to the next.
pub(crate) fn step_frame(out: &mut [u32], k: f32, from: &[u32], to: &[u32]) {
    if from.len() != out.len() || to.len() != out.len() { return; }
    let k = in_256ths(k);
    for ((o, a), b) in out.iter_mut().zip(from).zip(to) { *o = lerp(*a, *b, k); }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROWS: Rows = Rows { hero: 2, lower: 20, footer: 40 };

    fn pictures() -> (Vec<u32>, Vec<u32>) {
        let under: Vec<u32> = (0..4 * 50).map(|i| 0xC000_0000 | (i % 40) as u32).collect();
        let to: Vec<u32> = under.iter().enumerate().map(|(i, c)| if i % 3 == 0 { 0xFFE0_E0E0 } else { *c }).collect();
        (under, to)
    }

    #[test]
    fn welcome_starts_clear_and_ends_on_the_step_itself() {
        let (under, to) = pictures();
        let mut out = vec![1u32; under.len()];
        intro_frame(&mut out, 4, intro_at(Duration::ZERO), 0xB010_1010, &under, &to, ROWS, 1.5);
        assert!(out.iter().all(|p| *p == 0), "nothing at all on the first frame");
        intro_frame(&mut out, 4, intro_at(INTRO), 0xB010_1010, &under, &to, ROWS, 1.5);
        assert_eq!(out, to, "the last frame is the step, pixel for pixel");
    }

    /// The order it comes in, and nothing ever going back.
    #[test]
    fn the_parts_come_in_one_after_the_other() {
        let mut last = intro_at(Duration::ZERO);
        for ms in (0..=1400).step_by(10) {
            let s = intro_at(Duration::from_millis(ms));
            assert!(s.glass >= s.light && s.light >= s.hero && s.hero >= s.lower && s.lower >= s.footer, "{ms} ms: {s:?}");
            assert!(s.glass >= last.glass && s.light >= last.light && s.footer >= last.footer, "{ms} ms");
            last = s;
        }
        assert_eq!(intro_at(INTRO), Stage { glass: 1.0, light: 1.0, hero: 1.0, lower: 1.0, footer: 1.0 });
    }

    /// Premultiplied all the way: no channel ever above its pixel's alpha
    /// (Windows would show it as a bright fringe).
    #[test]
    fn no_frame_on_the_way_is_brighter_than_its_alpha() {
        let w = 4;
        let under = vec![0xC010_1010u32; w * 50];
        let to: Vec<u32> = (0..w * 50).map(|i| if i % 2 == 0 { 0xFFF0_F0F0 } else { 0xC010_1010 }).collect();
        let mut out = vec![0u32; w * 50];
        for ms in (0..=1400).step_by(20) {
            intro_frame(&mut out, w, intro_at(Duration::from_millis(ms)), 0xB00C_0C0C, &under, &to, ROWS, 2.0);
            for p in &out {
                let a = p >> 24;
                assert!((p >> 16 & 0xFF) <= a && (p >> 8 & 0xFF) <= a && (p & 0xFF) <= a, "{ms} ms: {p:08X}");
            }
        }
    }

    #[test]
    fn a_step_gives_way_to_the_next_whole() {
        let (under, to) = pictures();
        let mut out = vec![0u32; under.len()];
        step_frame(&mut out, step_at(Duration::ZERO), &under, &to);
        assert_eq!(out, under);
        step_frame(&mut out, step_at(STEP), &under, &to);
        assert_eq!(out, to);
    }
}
