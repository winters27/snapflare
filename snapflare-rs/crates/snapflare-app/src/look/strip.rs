//! The title strip of a converted window: the 22 px mark, the title in
//! 13.5 px SemiBold and quiet Minimize and Close buttons, drawn straight on
//! the window's glass (its light comes from the window's material).

use snapflare_core::pixels::{mix, PixelWriter};
use snapflare_core::text::ui::{self, Curve, Style, Weight};

use super::paint::{self, Mask, Rgba, Sprite};
use super::widgets::{self, Key, Sprites};
use super::Look;

/// Strip heights: Settings, and the smaller dialogs.
pub const SETTINGS_H: i32 = 52;
pub const DIALOG_H: i32 = 44;

/// A strip button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Minimize,
    Close,
}

const BUTTON: (i32, i32) = (34, 30);

/// Where the buttons sit in a strip `width` by `height`.
pub fn buttons(width: i32, height: i32) -> [(Button, (i32, i32, i32, i32)); 2] {
    let y = (height - BUTTON.1) / 2;
    let close_x = width - 10 - BUTTON.0;
    [(Button::Minimize, (close_x - 2 - BUTTON.0, y, BUTTON.0, BUTTON.1)), (Button::Close, (close_x, y, BUTTON.0, BUTTON.1))]
}

/// The button under `p`, if any.
pub fn hit(width: i32, height: i32, p: (i32, i32)) -> Option<Button> {
    buttons(width, height).into_iter().find(|(_, r)| p.0 >= r.0 && p.0 < r.0 + r.2 && p.1 >= r.1 && p.1 < r.1 + r.3).map(|(b, _)| b)
}

/// The app's mark at `size` logical pixels (22, 64 or 84; any other size is
/// the 22) for a 1x frame. [`logo_at`]: for a frame at `k`; at 1 the bake for that size, built into the
/// binary; at another scale a sprite `round(size * k)` pixels across, made
/// once from the 3x bake by averaging (a mark is drawn sharp from a larger
/// picture, never stretched up from a smaller one).
pub fn logo(size: u32) -> &'static Sprite { logo_at(size, 1.0) }

/// [`logo`] for a frame at `k`.
pub fn logo_at(size: u32, k: f32) -> &'static Sprite {
    static MARK_22: Sprite = Sprite::borrowed(&crate::baked::LOGO_22);
    static MARK_64: Sprite = Sprite::borrowed(&crate::baked::LOGO_64);
    static MARK_84: Sprite = Sprite::borrowed(&crate::baked::LOGO_84);
    static MARK_66: Sprite = Sprite::borrowed(&crate::baked::LOGO_66);
    static MARK_192: Sprite = Sprite::borrowed(&crate::baked::LOGO_192);
    static MARK_252: Sprite = Sprite::borrowed(&crate::baked::LOGO_252);
    // The 150 % and 200 % bakes, each the icon script's own mark at that size.
    static MARK_33: Sprite = Sprite::borrowed_at(&crate::baked::LOGO_33, 1.5);
    static MARK_96: Sprite = Sprite::borrowed_at(&crate::baked::LOGO_96, 1.5);
    static MARK_126: Sprite = Sprite::borrowed_at(&crate::baked::LOGO_126, 1.5);
    static MARK_44: Sprite = Sprite::borrowed_at(&crate::baked::LOGO_44, 2.0);
    static MARK_128: Sprite = Sprite::borrowed_at(&crate::baked::LOGO_128, 2.0);
    static MARK_168: Sprite = Sprite::borrowed_at(&crate::baked::LOGO_168, 2.0);
    let (one, half, two, three, size) = match size {
        64 => (&MARK_64, &MARK_96, &MARK_128, &MARK_192, 64),
        84 => (&MARK_84, &MARK_126, &MARK_168, &MARK_252, 84),
        _ => (&MARK_22, &MARK_33, &MARK_44, &MARK_66, 22),
    };
    if k == 1.0 { return one; }
    if k == 1.5 { return half; }
    if k == 2.0 { return two; }
    // A few sizes at a few scales for the whole run: each made once, kept.
    // Windows draw on the loop thread only, so the list is that thread's (no
    // lock the loop could wait on).
    thread_local! {
        static MADE: std::cell::RefCell<Vec<((u32, u32), &'static Sprite)>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    let key = (size, k.to_bits());
    MADE.with(|made| {
        if let Some((_, s)) = made.borrow().iter().find(|(at, _)| *at == key) { return *s; }
        let side = (size as f32 * k).round().max(1.0) as usize;
        let sprite: &'static Sprite = Box::leak(Box::new(Sprite { k, ..averaged(three, side) }));
        made.borrow_mut().push((key, sprite));
        sprite
    })
}

/// `src` (square, premultiplied as read) averaged down to `side` pixels
/// across: each pixel the mean of the source area it covers, partial
/// source pixels weighted by how much of them it covers.
fn averaged(src: &Sprite, side: usize) -> Sprite {
    let n = src.w as f32 / side as f32;
    let mut out = Sprite::new(side, side, 0, 0);
    let span = |i: usize| (i as f32 * n, (i + 1) as f32 * n);
    for y in 0..side {
        let (y0, y1) = span(y);
        for x in 0..side {
            let (x0, x1) = span(x);
            let mut sum = [0.0f32; 4];
            let mut weight = 0.0;
            for sy in y0.floor() as usize..(y1.ceil() as usize).min(src.h) {
                let wy = (y1.min(sy as f32 + 1.0) - y0.max(sy as f32)).max(0.0);
                for sx in x0.floor() as usize..(x1.ceil() as usize).min(src.w) {
                    let wx = (x1.min(sx as f32 + 1.0) - x0.max(sx as f32)).max(0.0);
                    let p = src.at(sy * src.w + sx);
                    for c in 0..4 { sum[c] += p[c] * wx * wy; }
                    weight += wx * wy;
                }
            }
            if weight > 0.0 { out.px[y * side + x] = sum.map(|v| v / weight); }
        }
    }
    out.freeze()
}

/// The strip's light: `radial-gradient(ellipse 55% 150% at 10% 0%, white
/// 5.5 %, transparent 70 %)` over `width` by `height` from `(x0, y0)`.
pub fn light(out: &mut dyn PixelWriter, x0: i32, y0: i32, width: i32, height: i32, strength: f32) {
    let (rx, ry) = (0.55 * width as f32, 1.5 * height as f32);
    let (cx, cy) = (0.10 * width as f32, 0.0);
    // On a scaled frame, per device pixel at its logical middle, so it lies
    // over the text and marks already drawn without flattening them.
    let drawn = snapflare_core::pixels::on_device(out, |dev, s, origin| {
        let (dx0, dy0) = (origin.0 + snapflare_core::dpi::to_device(x0 as f32, s), origin.1 + snapflare_core::dpi::to_device(y0 as f32, s));
        let (dw, dh) = (snapflare_core::dpi::to_device(width as f32, s), snapflare_core::dpi::to_device(height as f32, s));
        {
            let (fw, fh) = dev.size();
            for y in 0..dh {
                for x in 0..dw {
                    let (px, py) = (dx0 + x, dy0 + y);
                    if px < 0 || py < 0 || px >= fw || py >= fh { continue; }
                    let (lx, ly) = ((x as f32 + 0.5) / s, (y as f32 + 0.5) / s);
                    let d = (((lx - cx) / rx).powi(2) + ((ly - cy) / ry).powi(2)).sqrt();
                    let a = strength * (1.0 - d / 0.7).max(0.0);
                    if a <= 0.0005 { continue; }
                    let under = dev.read(px, py);
                    dev.put(px, py, mix(under, 0xFFFFFF, (a * 255.0).round() as u32));
                }
            }
        }
    });
    if drawn.is_some() { return; }
    let (fw, fh) = out.size();
    for y in 0..height {
        for x in 0..width {
            let (px, py) = (x0 + x, y0 + y);
            if px < 0 || py < 0 || px >= fw || py >= fh { continue; }
            let d = (((x as f32 + 0.5 - cx) / rx).powi(2) + ((y as f32 + 0.5 - cy) / ry).powi(2)).sqrt();
            let a = strength * (1.0 - d / 0.7).max(0.0);
            if a <= 0.0005 { continue; }
            let under = out.read(px, py);
            out.put(px, py, mix(under, 0xFFFFFF, (a * 255.0).round() as u32));
        }
    }
}

/// A one-stroke icon line from `a` to `b`, `width` thick, anti-aliased: in
/// logical pixels, drawn at the mask's scale.
pub fn stroke(m: &mut Mask, a: (f32, f32), b: (f32, f32), width: f32) {
    let k = m.k;
    let (a, b, width) = ((a.0 * k, a.1 * k), (b.0 * k, b.1 * k), width * k);
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = (dx * dx + dy * dy).max(1e-6);
    for y in 0..m.h {
        for x in 0..m.w {
            let mut n = 0;
            for sy in 0..4 { for sx in 0..4 {
                let (px, py) = (x as f32 + (sx as f32 + 0.5) / 4.0, y as f32 + (sy as f32 + 0.5) / 4.0);
                let t = (((px - a.0) * dx + (py - a.1) * dy) / len2).clamp(0.0, 1.0);
                let (qx, qy) = (a.0 + t * dx - px, a.1 + t * dy - py);
                if qx * qx + qy * qy <= (width / 2.0).powi(2) { n += 1; }
            } }
            let i = y * m.w + x;
            m.a[i] = m.a[i].max(n as f32 / 16.0);
        }
    }
}

/// Draw the strip into `out` (whose top `height` rows it fills, `width`
/// wide), with `title` and `hovered` button lit by the slab.
pub fn draw(out: &mut dyn PixelWriter, cache: &mut Sprites, width: i32, height: i32, title: &str, look: Look, hovered: Option<Button>) {
    // On the glass itself: no band, light or divider of its own (the
    // window's material lights the top; Spectral has no rainbow dividers).
    let k = out.scale();
    let mark = logo_at(22, k);
    let my = (height - 22) / 2;
    paint::blit(out, mark, 18, my, 1.0);
    let style = Style::new(13.5, Weight::SemiBold);
    let base = height / 2 + (ui::ascent(style) * 0.36).round() as i32;
    ui::draw(out, 18.0 + 22.0 + 10.0, base, title, style, super::text::PRIMARY, Curve::Light);
    for (b, r) in buttons(width, height) {
        if hovered == Some(b) {
            let slab = widgets::sprite(cache, Key::Slab { w: r.2, h: r.3 }, look);
            paint::blit(out, &slab, r.0, r.1, 1.0);
        }
        let mut m = Mask::new_at(12, 12, k);
        match b {
            Button::Minimize => stroke(&mut m, (2.0, 6.0), (10.0, 6.0), 1.4),
            Button::Close => { stroke(&mut m, (2.5, 2.5), (9.5, 9.5), 1.4); stroke(&mut m, (9.5, 2.5), (2.5, 9.5), 1.4); }
        }
        let mut icon = Sprite::new_like(&m, 0, 0);
        let color = if hovered == Some(b) { super::text::PRIMARY } else { super::text::CAPTION };
        icon.paint(&m, &move |_, _| Rgba::hex(color));
        paint::blit(out, &icon, r.0 + (r.2 - 12) / 2, r.1 + (r.3 - 12) / 2, 1.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_buttons_sit_at_the_right_and_are_hit_where_drawn() {
        let [(_, min), (_, close)] = buttons(960, 52);
        assert_eq!(close, (960 - 10 - 34, 11, 34, 30));
        assert_eq!(min.0 + min.2 + 2, close.0);
        assert_eq!(hit(960, 52, (close.0 + 5, 20)), Some(Button::Close));
        assert_eq!(hit(960, 52, (min.0 + 1, 12)), Some(Button::Minimize));
        assert_eq!(hit(960, 52, (100, 20)), None);
    }

    #[test]
    fn the_logos_are_built_in_at_their_sizes() {
        for s in [22, 64, 84] {
            let l = logo(s);
            assert_eq!((l.w, l.h), (s as usize, s as usize));
            assert!(l.pixels().any(|p| p[3] > 0.9), "{s} px mark has ink");
            // At other scales: the device size, made once, with ink. (Not the
            // same ink share: the icon script draws a mark under 33 px as a
            // traced shape with a heavier edge, on purpose.)
            for k in [1.25f32, 1.5, 2.0, 2.5] {
                let big = logo_at(s, k);
                let side = (s as f32 * k).round() as usize;
                assert_eq!((big.w, big.h, big.k), (side, side, k));
                assert!(std::ptr::eq(big, logo_at(s, k)), "made once");
                assert!(big.pixels().any(|p| p[3] > 0.9), "{s} px at {k} has ink");
            }
        }
    }
}
