//! Renders of the look to judge by eye beside the boards:
//! `cargo test -p snapflare-app --bin snapflare -- --ignored look_gallery`
//! writes `target/renders/look-gallery-<scheme>.png`.

#![cfg(test)]

use snapflare_core::pixels::{PixelWriter, Pixels};
use snapflare_core::text::ui::{self, Curve, Style, Weight};

use super::paint;
use super::widgets::{self, Key, Sprites, State};
use super::{strip, text, Background, Look, Scheme};

fn save(buf: &[u32], w: usize, h: usize, name: &str) {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/renders");
    std::fs::create_dir_all(&dir).unwrap();
    let img = image::RgbImage::from_fn(w as u32, h as u32, |x, y| {
        let c = buf[y as usize * w + x as usize];
        image::Rgb([(c >> 16) as u8, (c >> 8) as u8, c as u8])
    });
    img.save(dir.join(name)).unwrap();
}

use super::window_body as body;

#[test]
#[ignore]
fn look_gallery() {
    for scheme in [Scheme::Mono, Scheme::Pink] {
        let look = Look { scheme, background: Background::Soft };
        let (w, h) = (760usize, 420usize);
        let mut buf = vec![0u32; w * h];
        let mut out = Pixels::new(&mut buf, w, h);
        let mut cache = Sprites::default();
        body(&mut out, look);
        strip::draw(&mut out, &mut cache, w as i32, 52, "Settings", look, Some(strip::Button::Close));
        // Sidebar slab and nav labels.
        let slab = widgets::sprite(&mut cache, Key::Slab { w: 184, h: 34 }, look);
        paint::blit(&mut out, &slab, 12, 66, 1.0);
        let nav = Style::new(13.0, Weight::Medium);
        ui::draw(&mut out, 48.0, 66 + 22, "General", nav, text::SELECTED, Curve::Light);
        ui::draw(&mut out, 48.0, 102 + 22, "Capture", nav, text::NAV_IDLE, Curve::Light);
        // Page title and a tile with rows.
        ui::draw(&mut out, 240.0, 100, "General", Style::new(22.0, Weight::SemiBold).tracked(-0.015), text::PRIMARY, Curve::Light);
        ui::draw(&mut out, 240.0, 122, "How Snapflare looks, starts and behaves after a capture.", Style::new(13.0, Weight::Regular), text::SUBLINE, Curve::Light);
        ui::draw(&mut out, 242.0, 158, "Appearance", Style::new(12.5, Weight::Medium), text::CAPTION, Curve::Light);
        let tile = widgets::sprite(&mut cache, Key::Tile { w: 488, h: 113, on: look.glass().tint }, look);
        paint::blit(&mut out, &tile, 240, 166, 1.0);
        ui::draw(&mut out, 258.0, 166 + 25, "Accent", Style::new(13.5, Weight::Medium), text::PRIMARY, Curve::Light);
        ui::draw(&mut out, 258.0, 166 + 42, "Selections, switches and the main button", Style::new(12.0, Weight::Regular), text::CAPTION, Curve::Light);
        for (i, s) in Scheme::ALL.iter().enumerate() {
            let sw = widgets::sprite(&mut cache, Key::Swatch { scheme: *s, picked: *s == scheme, hover: false }, look);
            paint::blit(&mut out, &sw, 520 + i as i32 * 32, 183, 1.0);
        }
        for x in 241..727 { let u = out.read(x, 222); out.put(x, 222, snapflare_core::pixels::mix(u, 0xFFFFFF, 14)); }
        ui::draw(&mut out, 258.0, 222 + 33, "Start with Windows", Style::new(13.5, Weight::Medium), text::PRIMARY, Curve::Light);
        let track = widgets::sprite(&mut cache, Key::SwitchTrack { on: true }, look);
        paint::blit(&mut out, &track, 610, 239, 1.0);
        let knob = widgets::sprite(&mut cache, Key::Knob { on: true }, look);
        paint::blit(&mut out, &knob, 628, 242, 1.0);
        let off = widgets::sprite(&mut cache, Key::SwitchTrack { on: false }, look);
        paint::blit(&mut out, &off, 660, 239, 1.0);
        let knob_off = widgets::sprite(&mut cache, Key::Knob { on: false }, look);
        paint::blit(&mut out, &knob_off, 662, 242, 1.0);
        // Keys, a ghost button, a segmented control, white buttons.
        let key = widgets::sprite(&mut cache, Key::Key { w: 48, h: 26, small: false }, look);
        paint::blit(&mut out, &key, 240, 300, 1.0);
        ui::draw(&mut out, 249.0, 317, "PrtSc", Style::new(12.0, Weight::Medium), text::KEY, Curve::Light);
        let ghost = widgets::sprite(&mut cache, Key::Ghost { w: 72, h: 30, state: State::Rest }, look);
        paint::blit(&mut out, &ghost, 298, 298, 1.0);
        ui::draw(&mut out, 310.0, 317, "Change", Style::new(12.5, Weight::Medium), text::GHOST, Curve::Light);
        let well = widgets::sprite(&mut cache, Key::Well { w: 128, h: 34 }, look);
        paint::blit(&mut out, &well, 390, 296, 1.0);
        let seg = widgets::sprite(&mut cache, Key::Segment { w: 60, h: 26 }, look);
        paint::blit(&mut out, &seg, 394, 300, 1.0);
        ui::draw(&mut out, 409.0, 317, "Soft", Style::new(12.5, Weight::Medium), text::PRIMARY, Curve::Light);
        ui::draw(&mut out, 469.0, 317, "Black", Style::new(12.5, Weight::Medium), text::NAV_IDLE, Curve::Light);
        for (i, st) in [State::Rest, State::Hover, State::Pressed].iter().enumerate() {
            let x = 540 + i as i32 * 72;
            let b = widgets::sprite(&mut cache, Key::White { w: 64, h: 32, state: *st }, look);
            paint::blit(&mut out, &b, x, 297, 1.0);
            ui::draw(&mut out, x as f32 + 14.0, 318, "Next", Style::new(13.0, Weight::SemiBold), look.scheme.on_white(), Curve::Linear);
        }
        ui::draw(&mut out, 240.0, 370, "Edit settings.json", Style::new(12.0, Weight::Regular), text::CAPTION, Curve::Light);
        ui::draw(&mut out, 600.0, 370, "Snapflare 1.8.0", Style::new(12.0, Weight::Regular).tabular(), text::CAPTION, Curve::Light);
        save(&buf, w, h, &format!("look-gallery-{}.png", scheme.name().to_lowercase()));
    }
}
