//! The one way UI drawing writes pixels.
//!
//! Every window frame is `0x00RRGGBB` words. UI text and the look's surfaces
//! write through [`PixelWriter`], so a frame with rules of its own (the
//! editor's, which must never hold its cut-out color) can enforce them in one
//! place, its `put`.

/// A frame that can be read and written, `0x00RRGGBB`.
pub trait PixelWriter {
    /// Width and height in pixels.
    fn size(&self) -> (i32, i32);
    /// The pixel at `(x, y)`; callers stay inside [`Self::size`].
    fn read(&self, x: i32, y: i32) -> u32;
    /// Replace the pixel at `(x, y)`; callers stay inside [`Self::size`].
    fn put(&mut self, x: i32, y: i32, color: u32);
    /// The color this frame cuts away afterwards, if any (the editor
    /// window's). Compositors keep edges binary against it: a half-covered
    /// pixel blended into the cut-out color would show as a dark fringe on
    /// the desktop behind.
    fn cut_out(&self) -> Option<u32> { None }
    /// `color` from `x0` to `x1` (exclusive) on row `y`, clipped.
    fn fill_run(&mut self, x0: i32, x1: i32, y: i32, color: u32) {
        let (w, h) = self.size();
        if y < 0 || y >= h { return; }
        for x in x0.max(0)..x1.min(w) { self.put(x, y, color); }
    }
    // The four below have no defaults on purpose: a writer that wraps another
    // must pass them on, or everything drawn through it would quietly fall
    // back to stretched 1x drawing on a scaled frame.

    /// Device pixels per unit of this writer's coordinates: 1 for a device
    /// frame, the window's scale for a [`Scaled`] one.
    fn scale(&self) -> f32;
    /// The device frame under a scaled writer, so text, sprites and fields
    /// draw there at full resolution; `None` for a device frame.
    fn device(&mut self) -> Option<&mut dyn PixelWriter>;
    /// Where this writer's `(0, 0)` lies in [`Self::device`]'s frame.
    fn device_origin(&self) -> (i32, i32);
    /// What of [`Self::device`]'s frame this writer may touch (`x, y, w, h`).
    fn device_clip(&self) -> (i32, i32, i32, i32);
    /// Something was drawn on it that was made for another scale (tests
    /// count these on a [`Scaled`] frame).
    fn mismatch(&self);
}

/// `out`'s device frame, clipped to what `out` may touch, with its scale and
/// origin, for a primitive that draws at full resolution: `None` at 1x, when
/// the primitive draws on `out` itself.
pub fn on_device<R>(out: &mut dyn PixelWriter, f: impl FnOnce(&mut dyn PixelWriter, f32, (i32, i32)) -> R) -> Option<R> {
    let s = out.scale();
    if s == 1.0 { return None; }
    let (origin, clip) = (out.device_origin(), out.device_clip());
    let dev = out.device()?;
    let mut clipped = DeviceClip { inner: dev, rect: clip };
    Some(f(&mut clipped, s, origin))
}

/// A device frame with writes outside `rect` dropped.
struct DeviceClip<'a> {
    inner: &'a mut dyn PixelWriter,
    rect: (i32, i32, i32, i32),
}

impl DeviceClip<'_> {
    fn inside(&self, x: i32, y: i32) -> bool {
        x >= self.rect.0 && y >= self.rect.1 && x < self.rect.0 + self.rect.2 && y < self.rect.1 + self.rect.3
    }
}

impl PixelWriter for DeviceClip<'_> {
    fn size(&self) -> (i32, i32) { self.inner.size() }
    fn read(&self, x: i32, y: i32) -> u32 { self.inner.read(x, y) }
    fn put(&mut self, x: i32, y: i32, color: u32) { if self.inside(x, y) { self.inner.put(x, y, color); } }
    fn cut_out(&self) -> Option<u32> { self.inner.cut_out() }
    fn fill_run(&mut self, x0: i32, x1: i32, y: i32, color: u32) {
        if y < self.rect.1 || y >= self.rect.1 + self.rect.3 { return; }
        self.inner.fill_run(x0.max(self.rect.0), x1.min(self.rect.0 + self.rect.2), y, color);
    }
    fn scale(&self) -> f32 { 1.0 }
    fn device(&mut self) -> Option<&mut dyn PixelWriter> { None }
    fn device_origin(&self) -> (i32, i32) { (0, 0) }
    fn device_clip(&self) -> (i32, i32, i32, i32) { self.rect }
    fn mismatch(&self) { self.inner.mismatch(); }
}

/// `(x, y, w, h)` and `(x, y, w, h)` overlapped (empty when they do not).
pub fn intersect(a: (i32, i32, i32, i32), b: (i32, i32, i32, i32)) -> (i32, i32, i32, i32) {
    let (x0, y0) = (a.0.max(b.0), a.1.max(b.1));
    let (x1, y1) = ((a.0 + a.2).min(b.0 + b.2), (a.1 + a.3).min(b.1 + b.3));
    (x0, y0, (x1 - x0).max(0), (y1 - y0).max(0))
}

/// For a wrapper of `inner` that may touch only its logical `rect`: that
/// rect on the device frame, inside what `inner` may touch.
pub fn clip_through(inner: &dyn PixelWriter, rect: (i32, i32, i32, i32)) -> (i32, i32, i32, i32) {
    let (s, o) = (inner.scale(), inner.device_origin());
    let r = crate::dpi::to_device_rect(rect, s);
    intersect(inner.device_clip(), (r.0 + o.0, r.1 + o.1, r.2, r.3))
}

/// A logical frame over a device one, at `s` device pixels per logical
/// pixel: what every window draws its layout through, so a 960-wide Settings
/// is 1440 device pixels wide at 150 %. A logical pixel `(x, y)` is the device
/// block `[d(x), d(x + 1)) x [d(y), d(y + 1))` with `d(v) = round(v * s)`
/// (plus the origin): the blocks tile the frame with no gap or overlap, so
/// flat fills and fields written logically stay exact. Text, sprites and the
/// glass draw on [`PixelWriter::device`] instead, at full resolution. At
/// `s == 1` every map is the identity.
pub struct Scaled<'a> {
    inner: &'a mut dyn PixelWriter,
    s: f32,
    origin: (i32, i32),
    w: i32,
    h: i32,
    clip: (i32, i32, i32, i32),
    /// Sprites laid on it that were made for another scale, and pixels read
    /// back through its logical blocks (a blend on the logical path, which
    /// would flatten the text under it): both 0 in a frame drawn right.
    mismatched: std::cell::Cell<u64>,
    logical_reads: std::cell::Cell<u64>,
}

impl<'a> Scaled<'a> {
    /// The whole of `inner` at `s`: enough logical pixels to cover it (its
    /// last block may run past the frame, which clips it).
    pub fn new(inner: &'a mut dyn PixelWriter, s: f32) -> Scaled<'a> {
        let s = crate::dpi::sanitize_scale(s);
        let (dw, dh) = inner.size();
        let (w, h) = ((dw as f32 / s).ceil() as i32, (dh as f32 / s).ceil() as i32);
        let clip = inner.device_clip();
        Scaled { inner, s, origin: (0, 0), w, h, clip, mismatched: Default::default(), logical_reads: Default::default() }
    }

    /// A `size` logical frame at `s` whose `(0, 0)` is the device pixel
    /// `origin` of `inner` (a tag over a captured area, an editor panel).
    pub fn at(inner: &'a mut dyn PixelWriter, s: f32, origin: (i32, i32), size: (i32, i32)) -> Scaled<'a> {
        let s = crate::dpi::sanitize_scale(s);
        let (w, h) = (size.0.max(0), size.1.max(0));
        let span = (crate::dpi::to_device(w as f32, s), crate::dpi::to_device(h as f32, s));
        let clip = intersect(inner.device_clip(), (origin.0, origin.1, span.0, span.1));
        Scaled { inner, s, origin, w, h, clip, mismatched: Default::default(), logical_reads: Default::default() }
    }

    /// `(sprites made for another scale, pixels read through logical blocks)`.
    pub fn counts(&self) -> (u64, u64) { (self.mismatched.get(), self.logical_reads.get()) }

    #[inline]
    fn dx(&self, v: i32) -> i32 { self.origin.0 + crate::dpi::to_device(v as f32, self.s) }
    #[inline]
    fn dy(&self, v: i32) -> i32 { self.origin.1 + crate::dpi::to_device(v as f32, self.s) }
}

impl PixelWriter for Scaled<'_> {
    fn size(&self) -> (i32, i32) { (self.w, self.h) }

    fn read(&self, x: i32, y: i32) -> u32 {
        if self.s != 1.0 { self.logical_reads.set(self.logical_reads.get() + 1); }
        let (dw, dh) = self.inner.size();
        self.inner.read(self.dx(x).clamp(0, (dw - 1).max(0)), self.dy(y).clamp(0, (dh - 1).max(0)))
    }

    fn put(&mut self, x: i32, y: i32, color: u32) {
        if x < 0 || y < 0 || x >= self.w || y >= self.h { return; }
        self.fill_run(x, x + 1, y, color);
    }

    fn cut_out(&self) -> Option<u32> { self.inner.cut_out() }

    fn fill_run(&mut self, x0: i32, x1: i32, y: i32, color: u32) {
        if y < 0 || y >= self.h { return; }
        let c = self.clip;
        let (a, b) = (self.dx(x0.max(0)).max(c.0), self.dx(x1.min(self.w)).min(c.0 + c.2));
        if a >= b { return; }
        for row in self.dy(y).max(c.1)..self.dy(y + 1).min(c.1 + c.3) { self.inner.fill_run(a, b, row, color); }
    }

    fn scale(&self) -> f32 { self.s }

    fn device(&mut self) -> Option<&mut dyn PixelWriter> { Some(&mut *self.inner) }

    fn device_origin(&self) -> (i32, i32) { self.origin }

    fn device_clip(&self) -> (i32, i32, i32, i32) { self.clip }

    fn mismatch(&self) { self.mismatched.set(self.mismatched.get() + 1); }
}

/// A plain frame of `w` by `h` words.
pub struct Pixels<'a> {
    buf: &'a mut [u32],
    w: i32,
    h: i32,
}

impl<'a> Pixels<'a> {
    /// `buf` must hold `w * h` words.
    pub fn new(buf: &'a mut [u32], w: usize, h: usize) -> Pixels<'a> {
        assert!(buf.len() >= w * h, "a {w}x{h} frame needs {} words, got {}", w * h, buf.len());
        Pixels { buf, w: w as i32, h: h as i32 }
    }
}

impl PixelWriter for Pixels<'_> {
    fn size(&self) -> (i32, i32) { (self.w, self.h) }
    fn read(&self, x: i32, y: i32) -> u32 { self.buf[(y * self.w + x) as usize] }
    fn put(&mut self, x: i32, y: i32, color: u32) { self.buf[(y * self.w + x) as usize] = color & 0x00FF_FFFF; }
    fn fill_run(&mut self, x0: i32, x1: i32, y: i32, color: u32) {
        if y < 0 || y >= self.h { return; }
        let (a, b) = (x0.max(0), x1.min(self.w));
        if a >= b { return; }
        let row = (y * self.w) as usize;
        self.buf[row + a as usize..row + b as usize].fill(color & 0x00FF_FFFF);
    }
    fn scale(&self) -> f32 { 1.0 }
    fn device(&mut self) -> Option<&mut dyn PixelWriter> { None }
    fn device_origin(&self) -> (i32, i32) { (0, 0) }
    fn device_clip(&self) -> (i32, i32, i32, i32) { (0, 0, self.w, self.h) }
    fn mismatch(&self) {}
}

/// `src` over `dst` at coverage `a` (0 to 255), per channel, rounded.
#[inline]
pub fn mix(dst: u32, src: u32, a: u32) -> u32 {
    if a == 0 { return dst; }
    if a >= 255 { return src & 0x00FF_FFFF; }
    let inv = 255 - a;
    let ch = |s: u32| ((((src >> s) & 0xFF) * a + ((dst >> s) & 0xFF) * inv + 127) / 255) << s;
    ch(16) | ch(8) | ch(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixing_rounds_and_keeps_the_ends_exact() {
        assert_eq!(mix(0x000000, 0xFFFFFF, 128), 0x808080);
        assert_eq!(mix(0x123456, 0xABCDEF, 0), 0x123456);
        assert_eq!(mix(0x123456, 0xABCDEF, 255), 0xABCDEF);
    }

    #[test]
    fn runs_are_clipped_to_the_frame() {
        let mut buf = vec![0u32; 12];
        let mut p = Pixels::new(&mut buf, 4, 3);
        p.fill_run(-5, 2, 1, 0xFF);
        p.fill_run(3, 99, 1, 0xEE);
        p.fill_run(0, 4, 7, 0xDD);
        assert_eq!(buf, [0, 0, 0, 0, 0xFF, 0xFF, 0, 0xEE, 0, 0, 0, 0]);
    }

    /// At 150 % each logical pixel is a block of 1 or 2 device pixels, the
    /// blocks tile the frame with no gap or overlap, and a logical fill of the
    /// whole frame covers every device pixel exactly.
    #[test]
    fn scaled_blocks_tile_the_device_frame() {
        let (dw, dh) = (1500usize, 9usize);
        let mut buf = vec![0u32; dw * dh];
        let mut dev = Pixels::new(&mut buf, dw, dh);
        let mut out = Scaled::new(&mut dev, 1.5);
        assert_eq!(out.size(), (1000, 6));
        for y in 1..6 { out.fill_run(0, 1000, y, 7); }
        for x in 0..1000 { out.put(x, 0, x as u32 + 1); }
        let row: Vec<u32> = buf[..dw].to_vec();
        // Every device column belongs to exactly one logical pixel, in order.
        assert!(row.windows(2).all(|p| p[1] == p[0] || p[1] == p[0] + 1), "a gap or overlap");
        assert_eq!((row[0], row[dw - 1]), (1, 1000));
        assert_eq!(&buf[dw..2 * dw], &row[..], "row 0 is device rows 0 and 1");
        assert!(buf[2 * dw..].iter().all(|&p| p == 7), "rows 1 to 5 cover device rows 2 to 8");
    }

    /// At 1x a scaled writer is the frame itself.
    #[test]
    fn scaled_at_one_is_the_identity() {
        let mut a = vec![0u32; 12];
        let mut b = vec![0u32; 12];
        let mut plain = Pixels::new(&mut a, 4, 3);
        plain.fill_run(1, 3, 1, 0x55);
        plain.put(3, 2, 0x66);
        let mut dev = Pixels::new(&mut b, 4, 3);
        let mut out = Scaled::new(&mut dev, 1.0);
        out.fill_run(1, 3, 1, 0x55);
        out.put(3, 2, 0x66);
        assert_eq!((out.read(3, 2), out.scale()), (0x66, 1.0));
        assert_eq!(a, b);
    }

    /// A sub-frame at a device origin writes only its own blocks there.
    #[test]
    fn a_scaled_sub_frame_sits_at_its_origin() {
        let mut buf = vec![0u32; 10 * 10];
        let mut dev = Pixels::new(&mut buf, 10, 10);
        let mut out = Scaled::at(&mut dev, 2.0, (3, 4), (2, 2));
        out.put(1, 1, 9);
        out.put(2, 0, 8);
        assert_eq!(out.device_origin(), (3, 4));
        let lit: Vec<usize> = buf.iter().enumerate().filter(|(_, &p)| p != 0).map(|(i, _)| i).collect();
        assert_eq!(lit, vec![6 * 10 + 5, 6 * 10 + 6, 7 * 10 + 5, 7 * 10 + 6], "one 2x2 block at (5, 6)");
    }
}
