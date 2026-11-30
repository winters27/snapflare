//! The drawing underneath the look: CSS boxes (fill, border with its own top
//! color, inset and outer shadows) built as small premultiplied sprites and
//! composited into a window's `0x00RRGGBB` frame.
//!
//! Gradients interpolate premultiplied, so a stop going to transparent never
//! darkens on the way (what CSS does too). Shadows blur with three box passes
//! at sigma = CSS blur / 2.

use std::collections::HashMap;
use std::sync::Arc;

use snapflare_core::pixels::PixelWriter;

/// A straight (not premultiplied) color with alpha 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rgba(pub f32, pub f32, pub f32, pub f32);

impl Rgba {
    pub fn hex(c: u32) -> Rgba { Rgba(((c >> 16) & 0xFF) as f32 / 255.0, ((c >> 8) & 0xFF) as f32 / 255.0, (c & 0xFF) as f32 / 255.0, 1.0) }
    pub fn hexa(c: u32, a: f32) -> Rgba { Rgba { 3: a, ..Rgba::hex(c) } }
    pub const fn white(a: f32) -> Rgba { Rgba(1.0, 1.0, 1.0, a) }
    pub const fn black(a: f32) -> Rgba { Rgba(0.0, 0.0, 0.0, a) }
    pub const CLEAR: Rgba = Rgba(0.0, 0.0, 0.0, 0.0);
    fn pre(self) -> [f32; 4] { [self.0 * self.3, self.1 * self.3, self.2 * self.3, self.3] }
}

/// Coverage, 0 to 1 per pixel.
#[derive(Clone)]
pub struct Mask {
    pub w: usize,
    pub h: usize,
    pub a: Vec<f32>,
    /// Device pixels per logical pixel: the icon drawers ([`super::strip::stroke`],
    /// [`super::icon::ring`] and the rest) take logical coordinates and draw
    /// them this much bigger. 1 for a mask made in device pixels.
    pub k: f32,
}

/// A hairline's width in device pixels at `k`: whole pixels, at least one (a
/// 1.5 px line would be a soft 2 px one), as a browser draws a 1 px border
/// at a fractional zoom.
pub fn hair(k: f32) -> f32 { k.floor().max(1.0) }

impl Mask {
    pub fn new(w: usize, h: usize) -> Mask { Mask { w, h, a: vec![0.0; w * h], k: 1.0 } }

    /// A mask for something `lw` by `lh` logical pixels, made at `k`.
    pub fn new_at(lw: usize, lh: usize, k: f32) -> Mask {
        let mut m = Mask::new((lw as f32 * k).ceil() as usize, (lh as f32 * k).ceil() as usize);
        m.k = k;
        m
    }

    /// [`Mask::rrect`] in logical pixels, made at `k`.
    pub fn rrect_at(k: f32, lw: usize, lh: usize, rect: (f32, f32, f32, f32), r: f32) -> Mask {
        if k == 1.0 { return Mask::rrect(lw, lh, rect, r); }
        let mut m = Mask::rrect((lw as f32 * k).ceil() as usize, (lh as f32 * k).ceil() as usize,
                                (rect.0 * k, rect.1 * k, rect.2 * k, rect.3 * k), r * k);
        m.k = k;
        m
    }
    pub fn at(&self, x: i32, y: i32) -> f32 {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 { 0.0 } else { self.a[y as usize * self.w + x as usize] }
    }

    /// A rounded rectangle `(x, y, w, h)` with corner radius `r`, anti-aliased
    /// by 4 x 4 samples.
    pub fn rrect(w: usize, h: usize, rect: (f32, f32, f32, f32), r: f32) -> Mask {
        let mut m = Mask::new(w, h);
        let (rx, ry, rw, rh) = rect;
        let r = r.min(rw / 2.0).min(rh / 2.0).max(0.0);
        let inside = |px: f32, py: f32| {
            if px < rx || py < ry || px > rx + rw || py > ry + rh { return false; }
            let cx = px.clamp(rx + r, rx + rw - r);
            let cy = py.clamp(ry + r, ry + rh - r);
            (px - cx).powi(2) + (py - cy).powi(2) <= r * r
        };
        let (x0, y0) = (rx.floor().max(0.0) as usize, ry.floor().max(0.0) as usize);
        let (x1, y1) = (((rx + rw).ceil() as usize).min(w), ((ry + rh).ceil() as usize).min(h));
        for y in y0..y1 {
            for x in x0..x1 {
                // Whole pixels well inside need no sampling.
                let (fx, fy) = (x as f32, y as f32);
                let solid = fx >= rx + r.max(1.0) && fx + 1.0 <= rx + rw - r.max(1.0) && fy >= ry && fy + 1.0 <= ry + rh
                    || fy >= ry + r.max(1.0) && fy + 1.0 <= ry + rh - r.max(1.0) && fx >= rx && fx + 1.0 <= rx + rw;
                m.a[y * w + x] = if solid {
                    1.0
                } else {
                    let mut n = 0;
                    for sy in 0..4 { for sx in 0..4 {
                        if inside(fx + (sx as f32 + 0.5) / 4.0, fy + (sy as f32 + 0.5) / 4.0) { n += 1; }
                    } }
                    n as f32 / 16.0
                };
            }
        }
        m
    }

    /// This mask moved by `(dx, dy)` whole (device) pixels.
    pub fn shifted(&self, dx: i32, dy: i32) -> Mask {
        let mut m = Mask::new(self.w, self.h);
        m.k = self.k;
        for y in 0..self.h as i32 { for x in 0..self.w as i32 { m.a[y as usize * self.w + x as usize] = self.at(x - dx, y - dy); } }
        m
    }

    /// `self * (1 - other)`, pixel by pixel.
    pub fn minus(&self, other: &Mask) -> Mask {
        Mask { w: self.w, h: self.h, a: self.a.iter().zip(&other.a).map(|(a, b)| a * (1.0 - b)).collect(), k: self.k }
    }

    pub fn times(&self, other: &Mask) -> Mask {
        Mask { w: self.w, h: self.h, a: self.a.iter().zip(&other.a).map(|(a, b)| a * b).collect(), k: self.k }
    }

    pub fn inverted(&self) -> Mask { Mask { w: self.w, h: self.h, a: self.a.iter().map(|a| 1.0 - a).collect(), k: self.k } }

    /// Gaussian blur of `sigma`: a true kernel for small ones (a 1 px CSS
    /// blur stays 1 px), three box passes for larger.
    pub fn blurred(&self, sigma: f32) -> Mask {
        let mut m = self.blurred_px(sigma);
        m.k = self.k;
        m
    }

    /// [`Mask::blurred`], `sigma` in device pixels.
    fn blurred_px(&self, sigma: f32) -> Mask {
        if sigma <= 0.0 { return self.clone(); }
        if sigma < 2.0 {
            let r = (3.0 * sigma).ceil() as i32;
            let k: Vec<f32> = (-r..=r).map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp()).collect();
            let sum: f32 = k.iter().sum();
            let pass = |m: &Mask, horizontal: bool| {
                let mut out = Mask::new(m.w, m.h);
                for y in 0..m.h as i32 {
                    for x in 0..m.w as i32 {
                        let mut s = 0.0;
                        for (j, w) in k.iter().enumerate() {
                            let d = j as i32 - r;
                            s += w * if horizontal { m.at(x + d, y) } else { m.at(x, y + d) };
                        }
                        out.a[y as usize * m.w + x as usize] = s / sum;
                    }
                }
                out
            };
            return pass(&pass(self, true), false);
        }
        let mut m = self.clone();
        let r = ((sigma * sigma * 4.0 + 1.0).sqrt() * 0.5).round().max(1.0) as i32; // box half-width per pass
        for _ in 0..3 { m = m.box_pass(r, true).box_pass(r, false); }
        m
    }

    /// One box pass of half-width `r`, clear past the edges: a running sum,
    /// so a pixel costs the same at any `r`. Summing each pixel's whole
    /// window made the overlay's shadow cost 0.5 s at 200 % (the mask and
    /// `r` both grow with the scale), on every capture opened cold.
    fn box_pass(&self, r: i32, horizontal: bool) -> Mask {
        let mut out = Mask::new(self.w, self.h);
        let n = f64::from(2 * r + 1);
        let r = r as usize;
        let (w, h) = (self.w, self.h);
        if horizontal {
            for (row, to) in self.a.chunks_exact(w.max(1)).zip(out.a.chunks_exact_mut(w.max(1))) {
                let mut sum: f64 = row.iter().take(r).map(|v| f64::from(*v)).sum();
                for x in 0..w {
                    if x + r < w { sum += f64::from(row[x + r]); }
                    if x > r { sum -= f64::from(row[x - r - 1]); }
                    to[x] = (sum / n) as f32;
                }
            }
        } else {
            // Every column's sum at once, a row at a time.
            let mut sums = vec![0f64; w];
            let row = |y: usize| &self.a[y * w..(y + 1) * w];
            for y in 0..r.min(h) { for (s, v) in sums.iter_mut().zip(row(y)) { *s += f64::from(*v); } }
            for y in 0..h {
                if y + r < h { for (s, v) in sums.iter_mut().zip(row(y + r)) { *s += f64::from(*v); } }
                if y > r { for (s, v) in sums.iter_mut().zip(row(y - r - 1)) { *s -= f64::from(*v); } }
                for (to, s) in out.a[y * w..(y + 1) * w].iter_mut().zip(&sums) { *to = (*s / n) as f32; }
            }
        }
        out
    }
}

/// A premultiplied RGBA picture of one element, with the element's box at
/// `(ox, oy)` inside it (room around for shadows).
#[derive(Clone)]
pub struct Sprite {
    pub w: usize,
    pub h: usize,
    pub ox: i32,
    pub oy: i32,
    /// While being built: premultiplied floats.
    pub px: Vec<[f32; 4]>,
    /// Once kept in a cache: the same as premultiplied bytes (a quarter of
    /// the memory); `px` is then empty.
    pub q: Vec<[u8; 4]>,
    /// A picture built into the binary: straight RGBA bytes, premultiplied
    /// as they are read; `px` and `q` are then empty.
    pub raw: &'static [u8],
    /// Device pixels per logical pixel it was made at: `w`, `h`, `ox` and
    /// `oy` are its own (device) pixels, and [`blit`] lays it on a frame of
    /// this scale. 1 for everything made in device pixels.
    pub k: f32,
}

impl Sprite {
    pub fn new(w: usize, h: usize, ox: i32, oy: i32) -> Sprite {
        Sprite { w, h, ox, oy, px: vec![[0.0; 4]; w * h], q: Vec::new(), raw: &[], k: 1.0 }
    }

    /// A sprite the size and scale of `m`, its box `(lox, loy)` logical
    /// pixels in.
    pub fn new_like(m: &Mask, lox: i32, loy: i32) -> Sprite {
        let (ox, oy) = (snapflare_core::dpi::to_device(lox as f32, m.k), snapflare_core::dpi::to_device(loy as f32, m.k));
        Sprite { k: m.k, ..Sprite::new(m.w, m.h, ox, oy) }
    }

    /// A sprite over a picture built into the binary, its box at its top
    /// left.
    pub const fn borrowed(pic: &crate::baked::Rgba8) -> Sprite { Sprite::borrowed_at(pic, 1.0) }

    /// [`Sprite::borrowed`] for a picture made for a frame at `k`.
    pub const fn borrowed_at(pic: &crate::baked::Rgba8, k: f32) -> Sprite {
        Sprite { w: pic.w as usize, h: pic.h as usize, ox: 0, oy: 0, px: Vec::new(), q: Vec::new(), raw: pic.px, k }
    }

    /// Every premultiplied pixel, row by row, whatever form it is kept in.
    pub fn pixels(&self) -> impl Iterator<Item = [f32; 4]> + '_ { (0..self.w * self.h).map(|i| self.at(i)) }

    /// Quantize to bytes, done with building.
    pub fn freeze(mut self) -> Sprite {
        self.q = self.px.iter().map(|p| p.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)).collect();
        self.px = Vec::new();
        self
    }

    /// The premultiplied pixel `i`, built or frozen.
    #[inline]
    pub fn at(&self, i: usize) -> [f32; 4] {
        if !self.raw.is_empty() {
            let p = &self.raw[i * 4..i * 4 + 4];
            let a = p[3] as f32 / 255.0;
            return [p[0] as f32 / 255.0 * a, p[1] as f32 / 255.0 * a, p[2] as f32 / 255.0 * a, a];
        }
        if self.q.is_empty() { self.px[i] } else { self.q[i].map(|v| v as f32 / 255.0) }
    }

    /// Paint `color(x, y)` (straight) through `mask`, over what is there.
    pub fn paint(&mut self, mask: &Mask, color: &dyn Fn(usize, usize) -> Rgba) {
        for y in 0..self.h {
            for x in 0..self.w {
                let cov = mask.a[y * mask.w + x];
                if cov <= 0.0 { continue; }
                let [r, g, b, a] = color(x, y).pre();
                let s = [r * cov, g * cov, b * cov, a * cov];
                let d = &mut self.px[y * self.w + x];
                for i in 0..4 { d[i] = s[i] + d[i] * (1.0 - s[3]); }
            }
        }
    }

    /// Paint under what is there (a drop shadow).
    pub fn paint_under(&mut self, mask: &Mask, color: Rgba) {
        let [r, g, b, a] = color.pre();
        for (i, d) in self.px.iter_mut().enumerate() {
            let cov = mask.a[i];
            if cov <= 0.0 { continue; }
            let s = [r * cov, g * cov, b * cov, a * cov];
            for k in 0..4 { d[k] += s[k] * (1.0 - d[3]); }
        }
    }

    pub fn bytes(&self) -> usize { self.px.len() * 16 + self.q.len() * 4 + 64 }
}

/// A vertical gradient from `top` to `bottom` over rows `y0..y1`,
/// interpolated premultiplied.
pub fn vertical(top: Rgba, bottom: Rgba, y0: f32, y1: f32) -> impl Fn(usize, usize) -> Rgba {
    move |_, y| lerp(top, bottom, ((y as f32 + 0.5 - y0) / (y1 - y0).max(1.0)).clamp(0.0, 1.0))
}

/// Premultiplied interpolation, returned straight.
pub fn lerp(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let (p, q) = (a.pre(), b.pre());
    let m: Vec<f32> = (0..4).map(|i| p[i] + (q[i] - p[i]) * t).collect();
    if m[3] <= 1e-6 { return Rgba::CLEAR; }
    Rgba(m[0] / m[3], m[1] / m[3], m[2] / m[3], m[3])
}

/// Several stops at positions 0 to 1.
pub fn stops(list: &[(f32, Rgba)], t: f32) -> Rgba {
    let t = t.clamp(0.0, 1.0);
    let mut prev = list[0];
    for &next in &list[1..] {
        if t <= next.0 {
            let span = (next.0 - prev.0).max(1e-6);
            return lerp(prev.1, next.1, (t - prev.0) / span);
        }
        prev = next;
    }
    prev.1
}

/// A CSS-like box: what the boards write as `background`, `border`,
/// `border-top-color` and `box-shadow`.
#[derive(Clone, Copy)]
pub struct BoxSpec {
    pub w: f32,
    pub h: f32,
    pub r: f32,
    /// Top and bottom of the fill.
    pub fill: (Rgba, Rgba),
    /// The border's sides and bottom, and its top.
    pub border: Option<(Rgba, Rgba)>,
    /// `inset 0 1px 0 <white>`: a lit line inside the top edge.
    pub inset_top: Option<Rgba>,
    /// `inset 0 -1px 0 <black>`: a dark line inside the bottom edge.
    pub inset_bottom: Option<Rgba>,
    /// `inset 0 dy blur <color>`.
    pub inset_shadow: Option<(i32, f32, Rgba)>,
    /// `0 dy blur <color>` outside.
    pub drop: Option<(i32, f32, Rgba)>,
    /// A second outer shadow (`0 1px 0 rgba(255,255,255,.06)` under wells).
    pub drop2: Option<(i32, f32, Rgba)>,
    /// Device pixels per logical pixel the sprite is made at ([`BoxSpec::at`]).
    pub k: f32,
}

impl BoxSpec {
    pub const fn new(w: f32, h: f32, r: f32, top: Rgba, bottom: Rgba) -> BoxSpec {
        BoxSpec { w, h, r, fill: (top, bottom), border: None, inset_top: None, inset_bottom: None, inset_shadow: None, drop: None, drop2: None, k: 1.0 }
    }

    /// The same box made at `k` device pixels per logical pixel: its size,
    /// corners, shadows and blurs times `k`, its border and inset lines
    /// [`hair`] wide.
    pub const fn at(self, k: f32) -> BoxSpec { BoxSpec { k, ..self } }

    /// The sprite, with room for its shadows, in device pixels at `k`.
    pub fn render(&self) -> Sprite {
        let k = self.k;
        // Whole device pixels at a scale, so every edge is as crisp as the
        // left one (a 112.5 px box would end on two half-lit columns).
        let (w, h) = if k == 1.0 { (self.w, self.h) } else { ((self.w * k).round(), (self.h * k).round()) };
        let radius = self.r * k;
        let dev = |d: Option<(i32, f32, Rgba)>| d.map(|(dy, blur, c)| (snapflare_core::dpi::to_device(dy as f32, k), blur * k, c));
        let (drop, drop2, inset_shadow) = (dev(self.drop), dev(self.drop2), dev(self.inset_shadow));
        let reach = |d: Option<(i32, f32, Rgba)>| d.map_or(0, |(dy, blur, _)| dy.unsigned_abs() as i32 + (blur * 1.5).ceil() as i32 + 1);
        let pad = reach(drop).max(reach(drop2));
        let (bw, bh) = (w.ceil() as usize, h.ceil() as usize);
        let (sw, sh) = (bw + 2 * pad as usize, bh + 2 * pad as usize);
        let mut s = Sprite::new(sw, sh, pad, pad);
        s.k = k;
        let p = pad as f32;
        let outer = Mask::rrect(sw, sh, (p, p, w, h), radius);
        // Fill (under the border too: CSS backgrounds reach the border box).
        s.paint(&outer, &vertical(self.fill.0, self.fill.1, p, p + h));
        let line = hair(k);
        let bw_px = if self.border.is_some() { line } else { 0.0 };
        let inner = Mask::rrect(sw, sh, (p + bw_px, p + bw_px, w - 2.0 * bw_px, h - 2.0 * bw_px), (radius - bw_px).max(0.0));
        let lines = line as i32;
        if let Some(c) = self.inset_top { s.paint(&inner.minus(&inner.shifted(0, lines)), &move |_, _| c); }
        if let Some(c) = self.inset_bottom { s.paint(&inner.minus(&inner.shifted(0, -lines)), &move |_, _| c); }
        if let Some((dy, blur, c)) = inset_shadow {
            let cast = inner.shifted(0, dy).inverted().blurred(blur / 2.0);
            s.paint(&inner.times(&cast), &move |_, _| c);
        }
        if let Some((side, top)) = self.border {
            let ring = outer.minus(&inner);
            s.paint(&ring, &move |x, y| {
                let (fx, fy) = (x as f32 + 0.5 - p, y as f32 + 0.5 - p);
                // The top edge, and the top halves of the corners split on
                // their diagonals, take the top color (as CSS draws it).
                let near_top = fy < line || (fy < radius && (fy < fx.min(w - fx)));
                if near_top && fy < h / 2.0 { top } else { side }
            });
        }
        for d in [drop, drop2].into_iter().flatten() {
            let (dy, blur, c) = d;
            let cast = outer.shifted(0, dy).blurred(blur / 2.0).minus(&outer);
            s.paint_under(&cast, c);
        }
        s
    }
}

/// Composite `s` with its box's top-left at `(x, y)` in `out`, at opacity
/// `fade`. On a scaled frame `(x, y)` is logical and the sprite, made at the
/// frame's scale, is laid on the device frame at its own pixels.
pub fn blit(out: &mut dyn PixelWriter, s: &Sprite, x: i32, y: i32, fade: f32) {
    if s.k != out.scale() { out.mismatch(); }
    let drawn = snapflare_core::pixels::on_device(out, |dev, scale, origin| {
        let (dx, dy) = (origin.0 + snapflare_core::dpi::to_device(x as f32, scale), origin.1 + snapflare_core::dpi::to_device(y as f32, scale));
        blit_px(dev, s, dx, dy, fade);
    });
    if drawn.is_none() { blit_px(out, s, x, y, fade); }
}

/// [`blit`] of a part laid inside a parent whose top left is the logical
/// `(x, y)`: `offset` device pixels in from the parent's device corner, so a
/// knob in a track or a face in a frame keeps equal insets on every side at
/// any scale (two logical places rounded apart can land a pixel off).
pub fn blit_inside(out: &mut dyn PixelWriter, s: &Sprite, x: i32, y: i32, offset: (i32, i32), fade: f32) {
    if s.k != out.scale() { out.mismatch(); }
    let drawn = snapflare_core::pixels::on_device(out, |dev, scale, origin| {
        let (dx, dy) = (origin.0 + snapflare_core::dpi::to_device(x as f32, scale), origin.1 + snapflare_core::dpi::to_device(y as f32, scale));
        blit_px(dev, s, dx + offset.0, dy + offset.1, fade);
    });
    if drawn.is_none() { blit_px(out, s, x + offset.0, y + offset.1, fade); }
}

/// A hairline ring in `color` around the face `face` (logical), its outer
/// edge `grow` logical pixels out and its corners `radius`: worked from the
/// face's own device box (as a sprite for `face` lands), so the gap to the
/// face is the same on every side at any scale.
pub fn ring_around(out: &mut dyn PixelWriter, face: (i32, i32, i32, i32), grow: i32, radius: f32, color: Rgba) {
    let ring = |dev: &mut dyn PixelWriter, s: f32, o: (i32, i32)| {
        let fb = snapflare_core::dpi::to_device_box(face, s);
        let g = snapflare_core::dpi::to_device(grow as f32, s);
        let (x, y, w, h) = (fb.0 - g + o.0, fb.1 - g + o.1, fb.2 + 2 * g, fb.3 + 2 * g);
        let (line, r) = (hair(s), radius * s);
        const PAD: usize = 4;
        let (sw, sh) = (w.max(0) as usize + 2 * PAD, h.max(0) as usize + 2 * PAD);
        let p = PAD as f32;
        let outer = Mask::rrect(sw, sh, (p, p, w as f32, h as f32), r);
        let inner = Mask::rrect(sw, sh, (p + line, p + line, w as f32 - 2.0 * line, h as f32 - 2.0 * line), r - line);
        let mut sp = Sprite::new(sw, sh, PAD as i32, PAD as i32);
        sp.paint(&outer.minus(&inner), &move |_, _| color);
        blit_px(dev, &sp, x, y, 1.0);
    };
    if snapflare_core::pixels::on_device(out, |dev, s, o| ring(dev, s, o)).is_none() { ring(out, 1.0, (0, 0)); }
}

/// [`blit`] in the frame's own pixels.
fn blit_px(out: &mut dyn PixelWriter, s: &Sprite, x: i32, y: i32, fade: f32) {
    let (fw, fh) = out.size();
    let cut = out.cut_out();
    for sy in 0..s.h as i32 {
        let ty = y - s.oy + sy;
        if ty < 0 || ty >= fh { continue; }
        for sx in 0..s.w as i32 {
            let tx = x - s.ox + sx;
            if tx < 0 || tx >= fw { continue; }
            let [r, g, b, a] = s.at(sy as usize * s.w + sx as usize);
            let a = a * fade;
            if a <= 0.0005 { continue; }
            let d = out.read(tx, ty);
            // Over a pixel the frame cuts away, binary: half covered or more
            // takes the sprite's own color whole, less leaves it to be cut.
            // A blend there would be a dark fringe on the desktop behind.
            if cut == Some(d) {
                if a < 0.5 { continue; }
                let un = |v: f32| ((v / a).clamp(0.0, 1.0) * 255.0).round() as u32;
                out.put(tx, ty, un(r * fade) << 16 | un(g * fade) << 8 | un(b * fade));
                continue;
            }
            let ch = |v: f32, sh: u32| {
                let under = ((d >> sh) & 0xFF) as f32 / 255.0;
                (((v * fade + under * (1.0 - a)) * 255.0).round().clamp(0.0, 255.0) as u32) << sh
            };
            out.put(tx, ty, ch(r, 16) | ch(g, 8) | ch(b, 0));
        }
    }
}

/// `a` eased toward `b` by `t`, pixel by pixel, for a hover that fades:
/// one composite of the mix, never two.
pub fn mix(a: &Sprite, b: &Sprite, t: f32) -> Sprite {
    assert!(a.w == b.w && a.h == b.h, "eased sprites must match");
    let mut s = a.clone();
    for (d, q) in s.px.iter_mut().zip(&b.px) { for i in 0..4 { d[i] += (q[i] - d[i]) * t; } }
    s
}

/// The side of a grain tile.
pub const GRAIN_TILE: usize = 256;

/// The two grain frequencies the boards use: 0.95 behind Welcome, 1.15 in
/// the widgets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GrainFreq {
    Welcome,
    Widget,
}

impl GrainFreq {
    pub fn freq(self) -> f32 {
        match self {
            GrainFreq::Welcome => 0.95,
            GrainFreq::Widget => 1.15,
        }
    }
}

/// A 256 x 256 tile of the boards' grain, built into the binary.
#[derive(Clone, Copy)]
pub struct Grain(&'static [u8]);

impl Grain {
    /// Pixel `i`, row by row: `[grey, alpha]`, 0 to 1.
    #[inline]
    pub fn at(&self, i: usize) -> [f32; 2] {
        let b = &self.0[i * 8..i * 8 + 8];
        [f32::from_le_bytes([b[0], b[1], b[2], b[3]]), f32::from_le_bytes([b[4], b[5], b[6], b[7]])]
    }
}

/// The grain tile at `freq`, as [`grain_tile`] makes it.
pub fn grain(freq: GrainFreq) -> Grain {
    Grain(match freq {
        GrainFreq::Welcome => crate::baked::GRAIN_WELCOME,
        GrainFreq::Widget => crate::baked::GRAIN_WIDGET,
    })
}

/// A 256 x 256 tile of the boards' grain: SVG `feTurbulence
/// type="fractalNoise" baseFrequency=freq numOctaves="2" seed="0"
/// stitchTiles="stitch"` (the spec's reference code), then `feColorMatrix
/// type="saturate" values="0"`. Each pixel is `[grey, alpha]`, 0 to 1. The
/// frequency snaps to the tile as stitching asks, so tiles join without a
/// seam. The baked tiles are made by this.
#[cfg(test)]
pub(crate) fn grain_tile(freq: f32) -> Vec<[f32; 2]> {
    let noise = Turbulence::new(0);
    let n = GRAIN_TILE;
    let mut out = vec![[0f32; 2]; n * n];
    for y in 0..n {
        for x in 0..n {
            let ch = |c: usize| {
                let v = noise.turbulence(c, (x as f64, y as f64), freq as f64, 2, n as f64);
                ((v * 255.0 + 255.0) / 2.0).clamp(0.0, 255.0) / 255.0
            };
            let (r, g, b, a) = (ch(0), ch(1), ch(2), ch(3));
            out[y * n + x] = [(0.213 * r + 0.715 * g + 0.072 * b) as f32, a as f32];
        }
    }
    out
}

/// The SVG 1.1 reference turbulence (filters chapter, `feTurbulence`).
#[cfg(test)]
struct Turbulence {
    lattice: Vec<usize>,
    gradient: Vec<Vec<[f64; 2]>>,
}

#[cfg(test)]
const B_SIZE: usize = 0x100;
#[cfg(test)]
const BM: i64 = 0xff;
#[cfg(test)]
const PERLIN_N: f64 = 4096.0;

#[cfg(test)]
impl Turbulence {
    fn new(seed: i64) -> Turbulence {
        const M: i64 = 2_147_483_647;
        let random = |s: i64| { let r = 16807 * (s % 127_773) - 2836 * (s / 127_773); if r <= 0 { r + M } else { r } };
        let mut s = if seed <= 0 { -(seed % (M - 1)) + 1 } else { seed };
        if s > M - 1 { s = M - 1; }
        let mut lattice = vec![0usize; B_SIZE + B_SIZE + 2];
        let mut gradient = vec![vec![[0f64; 2]; B_SIZE + B_SIZE + 2]; 4];
        for g in gradient.iter_mut() {
            for (i, cell) in g.iter_mut().take(B_SIZE).enumerate() {
                lattice[i] = i;
                for c in cell.iter_mut() {
                    s = random(s);
                    *c = ((s % (2 * B_SIZE as i64)) - B_SIZE as i64) as f64 / B_SIZE as f64;
                }
                let len = (cell[0] * cell[0] + cell[1] * cell[1]).sqrt();
                if len > 0.0 { cell[0] /= len; cell[1] /= len; }
            }
        }
        let mut i = B_SIZE - 1;
        while i > 0 {
            let k = lattice[i];
            s = random(s);
            let j = (s % B_SIZE as i64) as usize;
            lattice[i] = lattice[j];
            lattice[j] = k;
            i -= 1;
        }
        for i in 0..B_SIZE + 2 {
            lattice[B_SIZE + i] = lattice[i];
            for g in gradient.iter_mut() { g[B_SIZE + i] = g[i]; }
        }
        Turbulence { lattice, gradient }
    }

    fn noise2(&self, ch: usize, v: (f64, f64), stitch: (i64, i64, i64, i64)) -> f64 {
        let (w, h, wrap_x, wrap_y) = stitch;
        let t = v.0 + PERLIN_N;
        let (mut bx0, rx0) = ((t as i64) & BM, t - (t as i64) as f64);
        let mut bx1 = (bx0 + 1) & BM;
        let t = v.1 + PERLIN_N;
        let (mut by0, ry0) = ((t as i64) & BM, t - (t as i64) as f64);
        let mut by1 = (by0 + 1) & BM;
        if bx0 >= wrap_x { bx0 -= w; }
        if bx1 >= wrap_x { bx1 -= w; }
        if by0 >= wrap_y { by0 -= h; }
        if by1 >= wrap_y { by1 -= h; }
        let (bx0, bx1, by0, by1) = ((bx0 & BM) as usize, (bx1 & BM) as usize, (by0 & BM) as usize, (by1 & BM) as usize);
        let (rx1, ry1) = (rx0 - 1.0, ry0 - 1.0);
        let (i, j) = (self.lattice[bx0], self.lattice[bx1]);
        let (b00, b10, b01, b11) = (self.lattice[i + by0], self.lattice[j + by0], self.lattice[i + by1], self.lattice[j + by1]);
        let s = |t: f64| t * t * (3.0 - 2.0 * t);
        let (sx, sy) = (s(rx0), s(ry0));
        let g = &self.gradient[ch];
        let lerp = |t: f64, a: f64, b: f64| a + t * (b - a);
        let a = lerp(sx, rx0 * g[b00][0] + ry0 * g[b00][1], rx1 * g[b10][0] + ry0 * g[b10][1]);
        let b = lerp(sx, rx0 * g[b01][0] + ry1 * g[b01][1], rx1 * g[b11][0] + ry1 * g[b11][1]);
        lerp(sy, a, b)
    }

    /// Fractal sum at `point`, stitched to a square tile of `tile` pixels
    /// at the origin.
    fn turbulence(&self, ch: usize, point: (f64, f64), base: f64, octaves: u32, tile: f64) -> f64 {
        // Snap the frequency so a whole number of cells fits the tile.
        let (lo, hi) = ((tile * base).floor() / tile, (tile * base).ceil() / tile);
        let f = if lo > 0.0 && base / lo < hi / base { lo } else { hi };
        let mut w = (tile * f + 0.5) as i64;
        let mut wrap = (PERLIN_N + w as f64) as i64;
        let (mut v, mut ratio, mut sum) = ((point.0 * f, point.1 * f), 1.0, 0.0);
        for _ in 0..octaves {
            sum += self.noise2(ch, v, (w, w, wrap, wrap)) / ratio;
            v = (v.0 * 2.0, v.1 * 2.0);
            ratio *= 2.0;
            w *= 2;
            wrap = 2 * wrap - PERLIN_N as i64;
        }
        sum
    }
}

/// Bytes of sprites a window keeps.
pub const CACHE_BUDGET: usize = 8 << 20;

/// A window's sprites by key, made at its scale `k`, least recently used out
/// first past [`CACHE_BUDGET`] times `k * k` (the same sprites are that many
/// more bytes at a higher scale).
pub struct Cache<K: std::hash::Hash + Eq + Clone> {
    map: HashMap<K, (Arc<Sprite>, u64)>,
    bytes: usize,
    clock: u64,
    pub inserts: u64,
    pub misses: u64,
    k: f32,
}

impl<K: std::hash::Hash + Eq + Clone> Default for Cache<K> {
    fn default() -> Self { Cache { map: HashMap::new(), bytes: 0, clock: 0, inserts: 0, misses: 0, k: 1.0 } }
}

impl<K: std::hash::Hash + Eq + Clone> Cache<K> {
    /// The scale its sprites are made at.
    pub fn k(&self) -> f32 { self.k }

    /// Make sprites at `k` from now: the window's scale, set before each
    /// frame. A new scale lets every kept sprite go.
    pub fn set_scale(&mut self, k: f32) {
        if k == self.k { return; }
        self.k = k;
        self.map = HashMap::new();
        self.bytes = 0;
    }

    fn budget(&self) -> usize { (CACHE_BUDGET as f32 * (self.k * self.k).max(1.0)) as usize }

    pub fn get(&mut self, key: &K, make: impl FnOnce() -> Sprite) -> Arc<Sprite> {
        self.clock += 1;
        let now = self.clock;
        if let Some((s, used)) = self.map.get_mut(key) {
            *used = now;
            return s.clone();
        }
        self.misses += 1;
        self.inserts += 1;
        let s = Arc::new(make().freeze());
        self.bytes += s.bytes();
        self.map.insert(key.clone(), (s.clone(), now));
        while self.bytes > self.budget() && self.map.len() > 1 {
            let Some(oldest) = self.map.iter().min_by_key(|(_, (_, u))| *u).map(|(k, _)| k.clone()) else { break };
            if let Some((gone, _)) = self.map.remove(&oldest) { self.bytes -= gone.bytes(); }
        }
        s
    }

    pub fn bytes(&self) -> usize { self.bytes }
}

#[cfg(test)]
mod tests {
    use super::*;
    use snapflare_core::pixels::Pixels;

    #[test]
    fn a_transparent_stop_never_darkens_the_way() {
        // White at 5 % to fully clear: halfway is white at 2.5 %, not grey.
        let m = lerp(Rgba::white(0.05), Rgba::CLEAR, 0.5);
        assert!((m.0 - 1.0).abs() < 1e-5 && (m.3 - 0.025).abs() < 1e-5, "{m:?}");
    }

    /// The running sums give what summing every pixel's window gives, at
    /// half-widths inside the mask and past its edges.
    #[test]
    fn a_box_pass_is_the_mean_of_each_pixels_window() {
        for (w, h) in [(40usize, 23usize), (7, 30), (1, 1)] {
            let mut m = Mask::new(w, h);
            for (i, v) in m.a.iter_mut().enumerate() { *v = (i * 37 % 101) as f32 / 100.0; }
            for r in [1i32, 4, 19, 60] {
                for horizontal in [true, false] {
                    let got = m.box_pass(r, horizontal);
                    for y in 0..h as i32 {
                        for x in 0..w as i32 {
                            let sum: f32 = (-r..=r).map(|k| if horizontal { m.at(x + k, y) } else { m.at(x, y + k) }).sum();
                            let want = sum / (2 * r + 1) as f32;
                            assert!((got.at(x, y) - want).abs() < 1e-4, "({x}, {y}) r={r} horizontal={horizontal}: {} {want}", got.at(x, y));
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn an_eased_sprite_is_one_composite_of_the_mix() {
        let a = BoxSpec::new(20.0, 10.0, 4.0, Rgba::hex(0x202024), Rgba::hex(0x202024)).render();
        let b = BoxSpec::new(20.0, 10.0, 4.0, Rgba::hex(0x606064), Rgba::hex(0x606064)).render();
        let mut buf = vec![0x101012u32; 20 * 10];
        blit(&mut Pixels::new(&mut buf, 20, 10), &mix(&a, &b, 0.5), 0, 0, 1.0);
        // The middle is exactly halfway (within a level).
        let c = buf[5 * 20 + 10];
        assert!(((c >> 16) & 0xFF).abs_diff(0x40) <= 1, "{c:06X}");
    }

    #[test]
    fn the_cache_makes_each_sprite_once() {
        let mut cache: Cache<u32> = Cache::default();
        for _ in 0..3 { cache.get(&7, || BoxSpec::new(10.0, 10.0, 2.0, Rgba::white(1.0), Rgba::white(1.0)).render()); }
        assert_eq!((cache.inserts, cache.misses), (1, 1));
    }

    #[test]
    fn the_budget_drops_the_least_recently_used() {
        let mut cache: Cache<u32> = Cache::default();
        // 800 x 800 kept as bytes is 2.5 MB: six of them pass the budget.
        let big = || BoxSpec::new(800.0, 800.0, 0.0, Rgba::white(1.0), Rgba::white(1.0)).render();
        for k in 0..6 { cache.get(&k, big); }
        assert!(cache.bytes() <= CACHE_BUDGET);
        assert!(cache.map.contains_key(&5) && !cache.map.contains_key(&0));
    }

    #[test]
    fn a_kept_sprite_is_bytes_and_draws_as_built() {
        let built = BoxSpec::new(30.0, 20.0, 6.0, Rgba::hex(0x2C2C31), Rgba::hex(0x222226)).render();
        let mut a = vec![0x101012u32; 30 * 20];
        let mut b = a.clone();
        blit(&mut Pixels::new(&mut a, 30, 20), &built, 0, 0, 1.0);
        let kept = built.clone().freeze();
        assert!(kept.px.is_empty() && kept.q.len() == built.px.len());
        assert_eq!(kept.bytes() * 4 - 3 * 64, built.bytes() + 0, "a quarter of the memory");
        blit(&mut Pixels::new(&mut b, 30, 20), &kept, 0, 0, 1.0);
        for (x, y) in a.iter().zip(&b) {
            for s in [16, 8, 0] { assert!(((x >> s) & 0xFF).abs_diff((y >> s) & 0xFF) <= 1); }
        }
    }

    #[test]
    fn the_grain_tile_joins_without_a_seam() {
        let tile = grain(GrainFreq::Widget);
        let n = GRAIN_TILE;
        let t: Vec<[f32; 2]> = (0..n * n).map(|i| tile.at(i)).collect();
        // Across the wrap, neighbors differ no more than inside the tile.
        let step = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs();
        let inside: f32 = (0..n).map(|y| step(t[y * n + 100], t[y * n + 101])).sum::<f32>() / n as f32;
        let across: f32 = (0..n).map(|y| step(t[y * n + n - 1], t[y * n])).sum::<f32>() / n as f32;
        assert!(across < inside * 2.0, "seam {across} vs {inside}");
        let mean: f32 = t.iter().map(|p| p[0]).sum::<f32>() / (n * n) as f32;
        assert!((mean - 0.5).abs() < 0.08, "fractal noise centres on grey: {mean}");
    }

    #[test]
    fn the_border_top_is_lit_and_the_sides_are_soft() {
        let mut spec = BoxSpec::new(40.0, 20.0, 6.0, Rgba::hex(0x1C1C20), Rgba::hex(0x18181B));
        spec.border = Some((Rgba::white(0.06), Rgba::white(0.13)));
        let s = spec.render();
        let lum = |x: usize, y: usize| s.px[y * s.w + x][0];
        assert!(lum(20, 0) > lum(0, 10), "top edge brighter than the side");
        assert!(lum(0, 10) > lum(20, 10), "the side edge shows over the fill");
    }

    /// At 2x a box is made twice the size with a 2 px ring (a whole-pixel
    /// hairline), and laid on a 2x frame at twice its logical place; at 1.5x
    /// the ring stays 1 px.
    #[test]
    fn a_box_at_a_scale_is_made_at_the_device_size_with_whole_pixel_lines() {
        let mut spec = BoxSpec::new(40.0, 20.0, 6.0, Rgba::hex(0x1C1C20), Rgba::hex(0x1C1C20));
        spec.border = Some((Rgba::white(0.5), Rgba::white(0.5)));
        let s = spec.at(2.0).render();
        assert_eq!((s.w, s.h, s.k), (80, 40, 2.0));
        let lum = |s: &Sprite, x: usize, y: usize| s.px[y * s.w + x][0];
        let ring = lum(&s, 0, 20);
        assert!((lum(&s, 1, 20) - ring).abs() < 1e-6 && lum(&s, 2, 20) < ring, "a 2 px ring");
        let t = spec.at(1.5).render();
        assert!(lum(&t, 1, 15) < lum(&t, 0, 15), "a 1 px ring at 1.5x");
        let mut buf = vec![0u32; 100 * 60];
        let mut dev = Pixels::new(&mut buf, 100, 60);
        let mut out = snapflare_core::pixels::Scaled::new(&mut dev, 2.0);
        blit(&mut out, &s.clone().freeze(), 5, 5, 1.0);
        assert_eq!(out.counts(), (0, 0), "made at the frame's scale, drawn on the device frame");
        blit(&mut out, &spec.render(), 5, 5, 0.0);
        assert_eq!(out.counts().0, 1, "a 1x sprite on a 2x frame is counted");
        // Logical (5, 5) is device (10, 10): the left edge's middle is device
        // row 30, its ring columns 10 and 11, the fill from 12.
        let px = |x: usize| buf[30 * 100 + x] & 0xFF;
        // (The blue channel: the fill's is 0x20.)
        assert!(px(9) == 0 && px(10) > 0x60 && px(11) == px(10) && px(12) == 0x20, "{:X} {:X} {:X} {:X}", px(9), px(10), px(11), px(12));
    }
}
