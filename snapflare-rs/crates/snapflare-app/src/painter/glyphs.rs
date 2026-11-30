//! Text and the other small round things.
//!
//! There are two kinds of text in the ink. The Terminal step style draws its
//! number in 5x7 pixel digits, as hard squares on purpose. Text annotations,
//! which hold whatever the person typed in any script, use the bundled
//! typeface laid out by `snapflare_core::text` and drawn with smooth edges.

use snapflare_core::color::Rgba as SnapflareRgba;
use snapflare_core::text::{TextBlock, TextRect};

use super::{blend, rgba_arr, Surface};

/// A pixel digit's width at scale 1 (each is seven rows tall).
pub const DIGIT_W: i32 = 5;

/// The digits 0 to 9 as pictures, their seven rows top to bottom, five
/// pixels each, `#` for ink. They are the pixel font's digits the interface
/// once drew with, kept here unchanged so a saved picture's Terminal steps
/// keep their pixels.
const DIGIT_ART: [&str; 10] = [
    ".###. #...# #..## #.#.# ##..# #...# .###.",
    "..#.. .##.. ..#.. ..#.. ..#.. ..#.. .###.",
    ".###. #...# ....# ...#. ..#.. .#... #####",
    "####. ....# ....# .###. ....# ....# ####.",
    "...#. ..##. .#.#. #..#. ##### ...#. ...#.",
    "##### #.... ####. ....# ....# #...# .###.",
    "..##. .#... #.... ####. #...# #...# .###.",
    "##### ....# ...#. ..#.. .#... .#... .#...",
    ".###. #...# #...# .###. #...# #...# .###.",
    ".###. #...# #...# .#### ....# ...#. .##..",
];

/// One picture as seven rows of bits, bit 4 the leftmost pixel.
const fn decode(picture: &str) -> [u8; 7] {
    let bytes = picture.as_bytes();
    let mut rows = [0u8; 7];
    let mut row = 0;
    while row < 7 {
        let mut col = 0;
        while col < 5 {
            if bytes[row * 6 + col] == b'#' { rows[row] |= 0b1_0000 >> col; }
            col += 1;
        }
        row += 1;
    }
    rows
}

const fn decode_all() -> [[u8; 7]; 10] {
    let mut table = [[0u8; 7]; 10];
    let mut i = 0;
    while i < 10 {
        table[i] = decode(DIGIT_ART[i]);
        i += 1;
    }
    table
}

static DIGITS: [[u8; 7]; 10] = decode_all();

/// Draws `n` in the pixel digits, its top left at (x, y), every digit pixel
/// a `scale` by `scale` square, the digits `DIGIT_W + 1` digit pixels apart.
/// Numbers above 999 are drawn as 999, since nothing that shows one has room
/// for more.
pub fn draw_number<S: Surface>(s: &mut S, x: i32, y: i32, scale: i32, n: u32, color: SnapflareRgba) {
    let rgba = rgba_arr(color);
    let advance = (DIGIT_W + 1) * scale;
    for (i, d) in n.min(999).to_string().bytes().enumerate() {
        let left = x + i as i32 * advance;
        for (row, bits) in DIGITS[usize::from(d - b'0')].iter().enumerate() {
            let top = y + row as i32 * scale;
            // Bit 4 is the leftmost column.
            for col in (0..DIGIT_W).filter(|col| bits & (0b10000 >> col) != 0) {
                fill_square(s, left + col * scale, top, scale, rgba);
            }
        }
    }
}

/// A solid disc of radius `r` around (cx, cy): every pixel whose offset
/// from the centre is at most `r` away. Nothing for `r <= 0`.
pub fn fill_disc<S: Surface>(s: &mut S, cx: i32, cy: i32, r: i32, color: SnapflareRgba) {
    if r <= 0 { return; }
    let rgba = rgba_arr(color);
    for dy in -r..=r {
        let reach = int_sqrt(r * r - dy * dy);
        for dx in -reach..=reach {
            blend(s, cx + dx, cy + dy, rgba);
        }
    }
}

/// The largest `w` with `w * w <= v`, for `v >= 0`.
fn int_sqrt(v: i32) -> i32 {
    let mut w = (v as f64).sqrt() as i32;
    while w * w > v { w -= 1; }
    while (w + 1) * (w + 1) <= v { w += 1; }
    w
}

/// One pixel of a pixel digit, `size` real pixels on a side.
fn fill_square<S: Surface>(s: &mut S, x: i32, y: i32, size: i32, rgba: [u8; 4]) {
    for py in y..y + size {
        for px in x..x + size {
            blend(s, px, py, rgba);
        }
    }
}

/// Draws a Text annotation's `text` in the bundled typeface at `px` pixels
/// to the em, the block's top left at (x, y) rounded to whole pixels.
///
/// Each glyph pixel's coverage scales the color's own alpha and goes
/// through `blend` like every other shape, so the video burn-in's
/// recording surface sees exactly the pixels the editor showed.
pub fn draw_unicode_text<S: Surface>(s: &mut S, x: f32, y: f32, px: f32, text: &str, color: SnapflareRgba) {
    if text.is_empty() { return; }
    let block = snapflare_core::text::layout(text, px);
    blit_text_block(s, x.round() as i32, y.round() as i32, &block, color);
}

/// Draws a block that has already been laid out, its top left at
/// (ox, oy). The editor lays out the text it is editing once to size the
/// typing frame and hands the same block here rather than laying it out
/// again.
pub fn blit_text_block<S: Surface>(s: &mut S, ox: i32, oy: i32, block: &TextBlock, color: SnapflareRgba) {
    let [r, g, b, alpha] = rgba_arr(color);
    if alpha == 0 { return; }
    // The surface, in the block's own coordinates. Glyphs wholly outside it
    // are skipped as a whole; `blend` still clips the ones that straddle.
    let on_surface = TextRect::new(-ox as f32, -oy as f32, s.width() as f32, s.height() as f32);
    for glyph in block.visible_glyphs(on_surface) {
        if glyph.w == 0 { continue; }
        let rows = glyph.coverage.chunks_exact(glyph.w).take(glyph.h);
        for (row, line) in rows.enumerate() {
            let y = oy + glyph.y + row as i32;
            for (col, &cover) in line.iter().enumerate().filter(|(_, c)| **c != 0) {
                let a = ((alpha as u32 * cover as u32 + 127) / 255) as u8;
                blend(s, ox + glyph.x + col as i32, y, [r, g, b, a]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::painter::U32Surface;
    use snapflare_core::color::Rgba as K;

    fn frame(w: i32, h: i32) -> Vec<u32> { vec![0; (w * h) as usize] }

    /// The digits are the pixel font's as it shipped: every row of every
    /// digit, by FNV-1a over the bit rows (taken from the old `bitmap_font`
    /// table's digits before it was deleted), and the zero spelled out.
    #[test]
    fn the_digits_keep_their_shipped_rows() {
        let hash = DIGITS.iter().flatten().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
        assert_eq!(DIGITS[0], [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110]);
        assert_eq!(hash, 0xcb99_f42c_490c_5f2a, "a digit's pixels moved");
    }

    #[test]
    fn numbers_place_each_digit_one_cell_apart_and_stop_at_999() {
        // "1" at scale 1: its stem is column 2 of the cell, so in "11" the
        // second stem sits DIGIT_W + 1 pixels later.
        let mut px = frame(20, 8);
        draw_number(&mut U32Surface::new(&mut px, 20, 8), 0, 0, 1, 11, K::WHITE);
        let row3: Vec<usize> = (0..20).filter(|&x| px[3 * 20 + x] != 0).collect();
        assert_eq!(row3, vec![2, 2 + (DIGIT_W as usize + 1)]);
        let (mut a, mut b) = (frame(80, 20), frame(80, 20));
        draw_number(&mut U32Surface::new(&mut a, 80, 20), 1, 2, 2, 12_345, K::WHITE);
        draw_number(&mut U32Surface::new(&mut b, 80, 20), 1, 2, 2, 999, K::WHITE);
        assert_eq!(a, b);
        assert!(a.iter().any(|&p| p != 0));
    }

    #[test]
    fn a_disc_covers_exactly_the_pixels_within_its_radius() {
        let mut px = frame(21, 21);
        fill_disc(&mut U32Surface::new(&mut px, 21, 21), 10, 10, 6, K::WHITE);
        for y in 0..21i32 {
            for x in 0..21i32 {
                let inside = (x - 10).pow(2) + (y - 10).pow(2) <= 36;
                assert_eq!(px[(y * 21 + x) as usize] != 0, inside, "({x}, {y})");
            }
        }
        // Radius 0 draws nothing at all.
        let mut none = frame(3, 3);
        fill_disc(&mut U32Surface::new(&mut none, 3, 3), 1, 1, 0, K::WHITE);
        assert!(none.iter().all(|&p| p == 0));
    }

    #[test]
    fn typed_text_draws_scripts_beyond_ascii() {
        // The pixel font would have turned each of these into `?` boxes.
        for sample in ["Grüße", "Привет", "50 % ± ½"] {
            let mut px = frame(400, 120);
            draw_unicode_text(&mut U32Surface::new(&mut px, 400, 120), 10.0, 10.0, 32.0, sample, K::WHITE);
            assert!(px.iter().any(|&p| p != 0), "nothing drawn for {sample}");
        }
    }

    #[test]
    fn typed_text_has_soft_edges() {
        let mut px = frame(300, 100);
        draw_unicode_text(&mut U32Surface::new(&mut px, 300, 100), 10.0, 10.0, 48.0, "Sé", K::WHITE);
        let in_between = px.iter().filter(|&&p| p != 0 && p != 0x00FF_FFFF).count();
        assert!(in_between > 0, "every pixel was either fully on or off");
    }

    #[test]
    fn typed_text_off_the_surface_is_skipped_and_text_across_its_edge_is_cut() {
        let mut px = frame(64, 64);
        for at in [-500.0, 500.0] {
            draw_unicode_text(&mut U32Surface::new(&mut px, 64, 64), at, at, 32.0, "clipped", K::WHITE);
        }
        assert!(px.iter().all(|&p| p == 0), "text far outside left a mark");
        draw_unicode_text(&mut U32Surface::new(&mut px, 64, 64), -10.0, 20.0, 32.0, "clipped", K::WHITE);
        assert!(px.iter().any(|&p| p != 0), "the part inside was not drawn");
    }
}
