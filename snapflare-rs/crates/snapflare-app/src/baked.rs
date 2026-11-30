//! Pictures built into the binary as the exact values the app draws with,
//! so no window decodes a PNG or computes noise on the loop thread. They are
//! clean, file-backed pages of the executable: shared, never private
//! memory, and nothing to trim or rebuild.
//!
//! The files in `assets/baked/` are written by the ignored test
//! `regenerate_baked_files` from their sources (the PNGs and the SVG
//! feTurbulence reference in `look::paint`), and
//! `the_baked_files_equal_their_sources` checks each one bit for bit.

/// A straight (not premultiplied) RGBA picture, row by row, as a PNG
/// decode gives it.
pub struct Rgba8 {
    pub w: u32,
    pub h: u32,
    pub px: &'static [u8],
}

macro_rules! baked {
    ($file:literal) => {
        include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/baked/", $file))
    };
}

/// The strip logos at their three sizes.
pub const LOGO_22: Rgba8 = Rgba8 { w: 22, h: 22, px: baked!("logo-22.rgba") };
pub const LOGO_64: Rgba8 = Rgba8 { w: 64, h: 64, px: baked!("logo-64.rgba") };
pub const LOGO_84: Rgba8 = Rgba8 { w: 84, h: 84, px: baked!("logo-84.rgba") };
/// The same marks for a 150 % and a 200 % display, made at those device
/// sizes by the icon script (each size gets its own treatment there), and at
/// 300 %, averaged down for any other scale.
pub const LOGO_33: Rgba8 = Rgba8 { w: 33, h: 33, px: baked!("logo-33.rgba") };
pub const LOGO_96: Rgba8 = Rgba8 { w: 96, h: 96, px: baked!("logo-96.rgba") };
pub const LOGO_126: Rgba8 = Rgba8 { w: 126, h: 126, px: baked!("logo-126.rgba") };
pub const LOGO_44: Rgba8 = Rgba8 { w: 44, h: 44, px: baked!("logo-44.rgba") };
pub const LOGO_128: Rgba8 = Rgba8 { w: 128, h: 128, px: baked!("logo-128.rgba") };
pub const LOGO_168: Rgba8 = Rgba8 { w: 168, h: 168, px: baked!("logo-168.rgba") };
pub const LOGO_66: Rgba8 = Rgba8 { w: 66, h: 66, px: baked!("logo-66.rgba") };
pub const LOGO_192: Rgba8 = Rgba8 { w: 192, h: 192, px: baked!("logo-192.rgba") };
pub const LOGO_252: Rgba8 = Rgba8 { w: 252, h: 252, px: baked!("logo-252.rgba") };
/// The icon every window sets on itself (taskbar, Alt-Tab).
pub const WINDOW_ICON: Rgba8 = Rgba8 { w: 64, h: 64, px: baked!("window-icon-64.rgba") };
/// The tray icon, the small-icon variant.
pub const TRAY_ICON: Rgba8 = Rgba8 { w: 32, h: 32, px: baked!("tray-icon-32.rgba") };
/// The same at the notification area's other sizes (100 %, 125 % and 150 %
/// displays), each the icon script's own mark at that size.
pub const TRAY_ICON_16: Rgba8 = Rgba8 { w: 16, h: 16, px: baked!("tray-icon-16.rgba") };
pub const TRAY_ICON_20: Rgba8 = Rgba8 { w: 20, h: 20, px: baked!("tray-icon-20.rgba") };
pub const TRAY_ICON_24: Rgba8 = Rgba8 { w: 24, h: 24, px: baked!("tray-icon-24.rgba") };

/// The grain tiles, `[grey, alpha]` as little-endian `f32` pairs.
pub const GRAIN_WELCOME: &[u8] = baked!("grain-welcome.f32");
pub const GRAIN_WIDGET: &[u8] = baked!("grain-widget.f32");

#[cfg(test)]
mod tests {
    use super::*;

    /// Each baked file, its bytes now and what its source makes.
    fn sources() -> Vec<(&'static str, &'static [u8], Vec<u8>)> {
        let png = |bytes: &[u8]| image::load_from_memory(bytes).expect("a source PNG decodes").into_rgba8().into_raw();
        let grain = |f: crate::look::paint::GrainFreq| {
            crate::look::paint::grain_tile(f.freq()).iter().flat_map(|p| p.iter().flat_map(|v| v.to_le_bytes())).collect()
        };
        use crate::look::paint::GrainFreq;
        vec![
            ("logo-22.rgba", LOGO_22.px, png(include_bytes!("../assets/logo-22.png"))),
            ("logo-64.rgba", LOGO_64.px, png(include_bytes!("../assets/logo-64.png"))),
            ("logo-84.rgba", LOGO_84.px, png(include_bytes!("../assets/logo-84.png"))),
            ("logo-33.rgba", LOGO_33.px, png(include_bytes!("../assets/logo-33.png"))),
            ("logo-96.rgba", LOGO_96.px, png(include_bytes!("../assets/logo-96.png"))),
            ("logo-126.rgba", LOGO_126.px, png(include_bytes!("../assets/logo-126.png"))),
            ("logo-44.rgba", LOGO_44.px, png(include_bytes!("../assets/logo-44.png"))),
            ("logo-128.rgba", LOGO_128.px, png(include_bytes!("../assets/logo-128.png"))),
            ("logo-168.rgba", LOGO_168.px, png(include_bytes!("../assets/logo-168.png"))),
            ("logo-66.rgba", LOGO_66.px, png(include_bytes!("../assets/logo-66.png"))),
            ("logo-192.rgba", LOGO_192.px, png(include_bytes!("../assets/logo-192.png"))),
            ("logo-252.rgba", LOGO_252.px, png(include_bytes!("../assets/logo-252.png"))),
            ("window-icon-64.rgba", WINDOW_ICON.px, png(include_bytes!("../../../../icons/linux_hicolor/64x64/apps/snapflare.png"))),
            ("tray-icon-32.rgba", TRAY_ICON.px, png(include_bytes!("../../../../icons/linux_hicolor/32x32/apps/snapflare.png"))),
            ("tray-icon-16.rgba", TRAY_ICON_16.px, png(include_bytes!("../../../../icons/windows_png/snapflare-16x16.png"))),
            ("tray-icon-20.rgba", TRAY_ICON_20.px, png(include_bytes!("../../../../icons/windows_png/snapflare-20x20.png"))),
            ("tray-icon-24.rgba", TRAY_ICON_24.px, png(include_bytes!("../../../../icons/windows_png/snapflare-24x24.png"))),
            ("grain-welcome.f32", GRAIN_WELCOME, grain(GrainFreq::Welcome)),
            ("grain-widget.f32", GRAIN_WIDGET, grain(GrainFreq::Widget)),
        ]
    }

    #[test]
    fn the_baked_files_equal_their_sources() {
        for (name, baked, made) in sources() {
            assert!(baked == made.as_slice(), "assets/baked/{name} is stale: run regenerate_baked_files");
        }
        for p in [&LOGO_22, &LOGO_64, &LOGO_84, &LOGO_33, &LOGO_96, &LOGO_126, &LOGO_44, &LOGO_128, &LOGO_168, &LOGO_66, &LOGO_192,
                  &LOGO_252, &WINDOW_ICON, &TRAY_ICON, &TRAY_ICON_16, &TRAY_ICON_20, &TRAY_ICON_24] {
            assert_eq!(p.px.len(), (p.w * p.h * 4) as usize);
        }
        let tile = crate::look::paint::GRAIN_TILE;
        assert_eq!((GRAIN_WELCOME.len(), GRAIN_WIDGET.len()), (tile * tile * 8, tile * tile * 8));
    }

    /// Writes `assets/baked/` from the sources.
    #[test]
    #[ignore]
    fn regenerate_baked_files() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/baked");
        std::fs::create_dir_all(&dir).unwrap();
        for (name, _, made) in sources() { std::fs::write(dir.join(name), made).unwrap(); }
    }
}
