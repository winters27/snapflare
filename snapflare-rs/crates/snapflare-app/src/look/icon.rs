//! The boards' line icons (1.4 px strokes on a 16 px grid, drawn at 15 or
//! 16 px), built from the SVG paths as anti-aliased masks.

use snapflare_core::pixels::PixelWriter;

use super::paint::{self, Mask, Rgba, Sprite};
use super::strip::stroke;

// The drawers below take logical coordinates and draw them at the mask's
// scale (`m.k` device pixels each).

/// A ring of radius `r` and stroke `w` centered at `(cx, cy)`.
pub fn ring(m: &mut Mask, cx: f32, cy: f32, r: f32, w: f32) {
    cover(m, |px, py| (((px - cx).powi(2) + (py - cy).powi(2)).sqrt() - r).abs() <= w / 2.0);
}

/// A filled disc.
pub fn disc(m: &mut Mask, cx: f32, cy: f32, r: f32) {
    cover(m, |px, py| (px - cx).powi(2) + (py - cy).powi(2) <= r * r);
}

/// A rounded rectangle's outline, stroke 1.4.
pub fn rect_outline(m: &mut Mask, x: f32, y: f32, w: f32, h: f32, r: f32) {
    let k = m.k;
    let outer = Mask::rrect(m.w, m.h, ((x - 0.7) * k, (y - 0.7) * k, (w + 1.4) * k, (h + 1.4) * k), (r + 0.7) * k);
    let inner = Mask::rrect(m.w, m.h, ((x + 0.7) * k, (y + 0.7) * k, (w - 1.4) * k, (h - 1.4) * k), (r - 0.7).max(0.0) * k);
    let ring = outer.minus(&inner);
    for (a, b) in m.a.iter_mut().zip(&ring.a) { *a = a.max(*b); }
}

/// Every pixel of `m` covered as much as its 4 x 4 samples lie `inside`
/// (a test in logical coordinates).
fn cover(m: &mut Mask, inside: impl Fn(f32, f32) -> bool) {
    let k = m.k;
    for y in 0..m.h {
        for x in 0..m.w {
            let mut n = 0;
            for sy in 0..4 { for sx in 0..4 {
                if inside((x as f32 + (sx as f32 + 0.5) / 4.0) / k, (y as f32 + (sy as f32 + 0.5) / 4.0) / k) { n += 1; }
            } }
            let i = y * m.w + x;
            m.a[i] = m.a[i].max(n as f32 / 16.0);
        }
    }
}

/// `m` in `color` with its top-left at `(x, y)`.
pub fn blit_mask(out: &mut dyn PixelWriter, m: &Mask, x: i32, y: i32, color: u32) {
    let mut sp = Sprite::new_like(m, 0, 0);
    sp.paint(m, &move |_, _| Rgba::hex(color));
    paint::blit(out, &sp, x, y, 1.0);
}

/// The icons the tray menu and Settings use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Icon {
    Capture,
    FullScreen,
    Record,
    Stop,
    Cancel,
    Annotate,
    Settings,
    Update,
    Quit,
    /// An info disc: a ring with an "i" (news, not an action).
    Info,
}

/// `icon` on a 16 px grid, drawn into a `size` px mask (15 or 16) at `k`:
/// at 1 the grid is drawn and averaged down to `size`; at another scale it
/// is drawn straight at the device size, `size * k` pixels.
pub fn mask(icon: Icon, size: usize) -> Mask { mask_at(icon, size, 1.0) }

/// [`mask`] for a frame at `k`.
pub fn mask_at(icon: Icon, size: usize, k: f32) -> Mask {
    if k != 1.0 {
        let mut m = Mask::new_at(16, 16, size as f32 * k / 16.0);
        draw(icon, &mut m);
        m.k = k;
        return m;
    }
    let mut m = Mask::new(16, 16);
    draw(icon, &mut m);
    if size == 16 { return m; }
    // Down to `size` px: area average.
    let k = 16.0 / size as f32;
    let mut out = Mask::new(size, size);
    for y in 0..size {
        for x in 0..size {
            let (x0, y0) = (x as f32 * k, y as f32 * k);
            let mut sum = 0.0;
            for sy in 0..4 { for sx in 0..4 {
                sum += m.at((x0 + (sx as f32 + 0.5) * k / 4.0) as i32, (y0 + (sy as f32 + 0.5) * k / 4.0) as i32);
            } }
            out.a[y * size + x] = sum / 16.0;
        }
    }
    out
}

/// `icon`'s strokes on its 16 px grid, at `m`'s scale.
fn draw(icon: Icon, m: &mut Mask) {
    let s =|m: &mut Mask, a: (f32, f32), b: (f32, f32)| stroke(m, a, b, 1.4);
    match icon {
        Icon::Capture => for (a, b) in [((2.0, 5.0), (2.0, 2.5)), ((2.0, 2.5), (4.5, 2.5)), ((11.5, 2.5), (14.0, 2.5)), ((14.0, 2.5), (14.0, 5.0)),
                                        ((14.0, 11.0), (14.0, 13.5)), ((14.0, 13.5), (11.5, 13.5)), ((4.5, 13.5), (2.0, 13.5)), ((2.0, 13.5), (2.0, 11.0))] {
            s(m,a, b);
        },
        Icon::FullScreen => { rect_outline(m,1.5, 2.5, 13.0, 9.0, 1.5); s(m,(5.5, 14.0), (10.5, 14.0)); }
        Icon::Record => { ring(m,8.0, 8.0, 5.5, 1.4); disc(m,8.0, 8.0, 2.0); }
        Icon::Stop => {
            ring(m, 8.0, 8.0, 5.5, 1.4);
            let k = m.k;
            let sq = Mask::rrect(m.w, m.h, (5.8 * k, 5.8 * k, 4.4 * k, 4.4 * k), 0.8 * k);
            for (a, b) in m.a.iter_mut().zip(&sq.a) { *a = a.max(*b); }
        }
        Icon::Cancel => { ring(m,8.0, 8.0, 5.5, 1.4); s(m,(6.0, 6.0), (10.0, 10.0)); s(m,(10.0, 6.0), (6.0, 10.0)); }
        Icon::Annotate => {
            for (a, b) in [((3.0, 13.0), (4.0, 9.5)), ((4.0, 9.5), (10.5, 3.0)), ((10.5, 3.0), (12.5, 5.0)), ((12.5, 5.0), (6.0, 11.5)), ((6.0, 11.5), (3.0, 13.0))] {
                s(m,a, b);
            }
        }
        Icon::Settings => {
            ring(m,8.0, 8.0, 2.2, 1.4);
            for (a, b) in [((8.0, 1.8), (8.0, 3.8)), ((8.0, 12.2), (8.0, 14.2)), ((1.8, 8.0), (3.8, 8.0)), ((12.2, 8.0), (14.2, 8.0)),
                           ((3.6, 3.6), (5.0, 5.0)), ((11.0, 11.0), (12.4, 12.4)), ((3.6, 12.4), (5.0, 11.0)), ((11.0, 5.0), (12.4, 3.6))] {
                s(m,a, b);
            }
        }
        Icon::Update => for (a, b) in [((8.0, 2.0), (8.0, 10.0)), ((5.0, 7.0), (8.0, 10.0)), ((8.0, 10.0), (11.0, 7.0)), ((3.0, 13.0), (13.0, 13.0))] {
            s(m,a, b);
        },
        Icon::Info => {
            ring(m,8.0, 8.0, 6.0, 1.4);
            disc(m,8.0, 5.2, 1.0);
            s(m,(8.0, 7.6), (8.0, 11.2));
        }
        Icon::Quit => {
            s(m,(8.0, 2.0), (8.0, 7.0));
            // An arc of radius 5 around (8, 9), open at the top.
            cover(m,|px, py| {
                let (dx, dy) = (px - 8.0, py - 9.0);
                let d = (dx * dx + dy * dy).sqrt();
                (d - 5.0).abs() <= 0.7 && !(dy < -2.0 && dx.abs() < 3.6)
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_has_ink_inside_its_grid() {
        for icon in [Icon::Capture, Icon::FullScreen, Icon::Record, Icon::Stop, Icon::Cancel,
                     Icon::Annotate, Icon::Settings, Icon::Update, Icon::Quit] {
            for size in [15, 16] {
                let m = mask(icon, size);
                let ink: f32 = m.a.iter().sum();
                assert!(ink > 8.0, "{icon:?} at {size} px has too little ink ({ink})");
                assert!(ink < (size * size) as f32 * 0.6, "{icon:?} at {size} px is a blob");
                // At 2x: drawn at the device size with about four times the ink.
                let big = mask_at(icon, size, 2.0);
                let big_ink: f32 = big.a.iter().sum();
                assert_eq!((big.w, big.h, big.k), (2 * size, 2 * size, 2.0));
                assert!((big_ink / ink - 4.0).abs() < 0.8, "{icon:?} at {size} px, 2x: {big_ink} vs {ink}");
            }
        }
    }
}
