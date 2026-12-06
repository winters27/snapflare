//! Reading the screen: every monitor through `xcap` (Windows Graphics
//! Capture, XCB or a Wayland protocol, CoreGraphics), laid side by side by
//! `snapflare_platform::capture::stitch`.

use snapflare_core::dpi::{effective_scale, MonitorGeometry, PhysicalRect};
use snapflare_platform::capture::{stitch, Captured, MonitorFrame};
use snapflare_platform::{Error, Result};
use image::RgbaImage;

/// Capture every monitor into one bitmap.
///
/// Bitmap pixel `(px, py)` is the screen point `map.physical_to_logical((px,
/// py))`, and `map.logical_to_physical` goes the other way; at 1x that is
/// just `virtual_origin` plus the pixel.
///
/// Under Wayland `xcap` still reads the pixels (GNOME Shell's screenshot
/// call, the screenshot portal or wlroots screencopy, whichever answers),
/// but it can only list monitors over XCB/RandR. When that listing fails,
/// [`fallback_capture`] gets a second try.
pub fn capture_all_screens() -> Result<Captured> {
    read_screens(false).map(|(shot, _)| shot)
}

/// [`capture_all_screens`], and with `dim` the picture dimmed too, one word a
/// pixel (the overlay's backdrop), made in the same pass on Windows; `None`
/// where it was not (the overlay then dims it itself).
pub fn read_screens(dim: bool) -> Result<(Captured, Option<Vec<u32>>)> {
    #[cfg(windows)]
    match direct::read_screens(dim) {
        Ok(read) => return Ok(read),
        Err(e) => snapflare_core::log!("screen capture: {e}; reading it the other way"),
    }
    #[cfg(not(windows))]
    let _ = dim;
    capture_with_xcap().or_else(fallback_capture).map(|shot| (shot, None))
}

/// The dimmed words of `rect` (bitmap pixels, inside it) made again from
/// `bitmap`: the pointer was drawn there.
pub fn dim_again(dimmed: &mut [u32], bitmap: &RgbaImage, (x, y, w, h): (u32, u32, u32, u32)) {
    let bw = bitmap.width() as usize;
    let (x, w) = (x as usize, w as usize);
    for y in y as usize..(y + h) as usize {
        let at = y * bw + x;
        snapflare_core::dim::dim_row(&mut dimmed[at..at + w], &bitmap.as_raw()[at * 4..(at + w) * 4]);
    }
}

/// The pixels of one rectangle `(x, y, w, h)` in desktop pixels, from the
/// monitor under its centre and cut to that monitor's edges. Fast enough on
/// Windows (a few milliseconds) to take one between every scroll step.
pub fn capture_area(x: i32, y: i32, w: u32, h: u32) -> Result<image::RgbaImage> {
    let failed = |e: xcap::XCapError| Error::Capture(format!("reading part of the screen: {e}"));
    let screen = xcap::Monitor::from_point(x + w as i32 / 2, y + h as i32 / 2).map_err(failed)?;
    let left = screen.x().map_err(failed)?;
    let top = screen.y().map_err(failed)?;
    let screen_w = screen.width().map_err(failed)?;
    let screen_h = screen.height().map_err(failed)?;
    // Relative to the monitor, never left of or above it, never past it.
    let dx = (x - left).max(0) as u32;
    let dy = (y - top).max(0) as u32;
    let cut_w = w.min(screen_w.saturating_sub(dx));
    let cut_h = h.min(screen_h.saturating_sub(dy));
    screen.capture_region(dx, dy, cut_w, cut_h).map_err(failed)
}

/// A reusable grabber for one fixed desktop rectangle, used by scrolling
/// capture. On Windows it keeps a direct GDI DC + DIB section open instead of
/// going through `xcap` on every poll, cutting 4K area grabs from ~60 ms to a
/// few milliseconds.
pub struct AreaGrabber {
    #[cfg(windows)]
    gdi: Option<crate::screen_gdi::AreaReader>,
    area: (i32, i32, u32, u32),
}

impl AreaGrabber {
    pub fn new(x: i32, y: i32, w: u32, h: u32) -> AreaGrabber {
        #[cfg(windows)]
        let gdi = {
            let clipped = xcap::Monitor::from_point(x + w as i32 / 2, y + h as i32 / 2).ok().and_then(|s| {
                let left = s.x().ok()?;
                let top = s.y().ok()?;
                let sw = s.width().ok()?;
                let sh = s.height().ok()?;
                let dx = (x - left).max(0) as u32;
                let dy = (y - top).max(0) as u32;
                let cw = w.min(sw.saturating_sub(dx));
                let ch = h.min(sh.saturating_sub(dy));
                (cw > 0 && ch > 0).then_some((left + dx as i32, top + dy as i32, cw, ch))
            });
            clipped.and_then(|r| crate::screen_gdi::AreaReader::open(r).ok())
        };
        AreaGrabber {
            #[cfg(windows)]
            gdi,
            area: (x, y, w, h),
        }
    }

    pub fn grab(&self) -> Result<RgbaImage> {
        #[cfg(windows)]
        if let Some(ref gdi) = self.gdi {
            let (w, h) = gdi.dimensions();
            let mut raw = Vec::new();
            if gdi.grab_into(&mut raw).is_ok() {
                if let Some(img) = RgbaImage::from_raw(w, h, raw) { return Ok(img); }
            }
        }
        let (x, y, w, h) = self.area;
        capture_area(x, y, w, h)
    }
}

/// The screen under the middle of `area` (desktop pixels) as a trail
/// names it: its place and size, or why it couldn't be found.
pub fn monitor_named_at((x, y, w, h): (i32, i32, i32, i32)) -> String {
    let named = |m: xcap::Monitor| -> std::result::Result<String, xcap::XCapError> {
        Ok(format!("the screen at ({}, {}) of {} x {} at {} %", m.x()?, m.y()?, m.width()?, m.height()?, (m.scale_factor()? * 100.0).round()))
    };
    xcap::Monitor::from_point(x + w / 2, y + h / 2).and_then(named).unwrap_or_else(|e| format!("no screen ({e})"))
}

/// What to do when `xcap` can't produce a capture.
///
/// Only a Wayland session has a second way in: with no XWayland the monitor
/// listing fails outright, but the screenshot portal can still hand over the
/// screen. On X11 the first error stands, since nothing else would do better.
#[cfg(target_os = "linux")]
fn fallback_capture(first: Error) -> Result<Captured> {
    match snapflare_platform::session::is_wayland() {
        true => snapflare_platform::capture_portal::capture_via_portal().map_err(|second| Error::Capture(format!(
            "this Wayland session wouldn't give up the screen. Reading it directly failed \
             ({first}), and so did the desktop's screenshot portal ({second})"
        ))),
        false => Err(first),
    }
}

/// Elsewhere there is no other way in, so the first error is the answer.
#[cfg(not(target_os = "linux"))]
fn fallback_capture(first: Error) -> Result<Captured> {
    Err(first)
}

/// One monitor as `xcap` gave it to us: its frame (slot not placed yet), its
/// layout entry and its pixels.
struct Shot {
    frame: MonitorFrame,
    layout: MonitorGeometry,
    pixels: RgbaImage,
}

fn shoot(monitor: &xcap::Monitor) -> Result<Shot> {
    // Only with the pixels in hand can the real scale be known.
    let (mut frame, _) = described(monitor, None)?;
    let pixels = monitor.capture_image()
        .map_err(|e| Error::Capture(format!("reading the pixels of {}: {e}", frame.name)))?;
    let measured = effective_scale((frame.width, frame.height), pixels.dimensions(), frame.scale_factor);
    frame.effective_scale = measured;
    Ok(Shot { layout: MonitorGeometry::new(frame.x, frame.y, frame.width, frame.height, measured), frame, pixels })
}

/// `monitor` as the OS describes it, and its layout entry at `scale` (the
/// OS's own with `None`).
fn described(monitor: &xcap::Monitor, scale: Option<f32>) -> Result<(MonitorFrame, MonitorGeometry)> {
    let fail = |what: &str, e: xcap::XCapError| Error::Capture(format!("reading the monitor's {what}: {e}"));
    let x = monitor.x().map_err(|e| fail("position", e))?;
    let y = monitor.y().map_err(|e| fail("position", e))?;
    let width = monitor.width().map_err(|e| fail("size", e))?;
    let height = monitor.height().map_err(|e| fail("size", e))?;
    let name = monitor.name().map_err(|e| fail("name", e))?;
    let scale_factor = monitor.scale_factor().map_err(|e| fail("scale", e))?;
    let effective_scale = scale.unwrap_or(scale_factor);
    let frame = MonitorFrame { x, y, width, height, name, scale_factor, effective_scale, physical: PhysicalRect::ZERO };
    Ok((frame, MonitorGeometry::new(x, y, width, height, effective_scale)))
}

fn all_monitors() -> Result<Vec<xcap::Monitor>> {
    let screens = xcap::Monitor::all().map_err(|e| Error::Capture(format!("listing the monitors: {e}")))?;
    if screens.is_empty() {
        return Err(Error::Capture("the system reports no monitors".into()));
    }
    Ok(screens)
}

/// Windows: every screen read straight into the one picture, with no copy of
/// its own on the way. Windows reports its screens in device pixels, so every
/// slot is its screen's own size.
#[cfg(windows)]
mod direct {
    use super::*;
    use snapflare_core::dpi::DisplayMap;

    pub fn read_screens(dim: bool) -> Result<(Captured, Option<Vec<u32>>)> {
        let mut frames = Vec::new();
        let mut layout = Vec::new();
        for monitor in &all_monitors()? {
            let (frame, place) = described(monitor, Some(1.0))?;
            frames.push(frame);
            layout.push(place);
        }
        let map = DisplayMap::from_monitors(&layout);
        let (w, h) = map.physical_size();
        for (frame, placed) in frames.iter_mut().zip(map.monitors()) {
            let slot = placed.physical;
            if (slot.w, slot.h) != (frame.width, frame.height) || slot.x < 0 || slot.y < 0
                || slot.right() > w as i32 || slot.bottom() > h as i32 {
                return Err(Error::Capture(format!("{} has no slot of its own size", frame.name)));
            }
            frame.physical = slot;
        }
        let (bw, bh) = (w as usize, h as usize);
        // Zeroed, so only what is written costs memory until then.
        let mut bitmap = vec![0u8; bw * bh * 4];
        let mut dimmed = dim.then(|| vec![0u32; bw * bh]);
        let failed = |name: &str, e: windows::core::Error| Error::Capture(format!("reading the pixels of {name}: {e}"));
        let screen = crate::screen_gdi::Screen::open().map_err(|e| failed("the screen", e))?;
        for f in &frames {
            let slot = f.physical;
            screen.read((f.x, f.y, f.width, f.height), |row, px| {
                let at = (slot.y as usize + row) * bw + slot.x as usize;
                let out = &mut bitmap[at * 4..(at + px.len()) * 4];
                place_row(px, out, dimmed.as_mut().map(|d| &mut d[at..at + px.len()]));
            }).map_err(|e| failed(&f.name, e))?;
        }
        let slots: Vec<PhysicalRect> = frames.iter().map(|f| f.physical).collect();
        opaque_gaps(&mut bitmap, bw, bh, &slots);
        let bitmap = RgbaImage::from_raw(w, h, bitmap)
            .ok_or_else(|| Error::Capture("the picture is not its own size".into()))?;
        Ok((Captured { bitmap, virtual_origin: map.origin(), map, monitors: frames }, dimmed))
    }

    /// A row of `0x__RRGGBB` words as opaque RGBA8, and dimmed where asked.
    pub(super) fn place_row(px: &[u32], out: &mut [u8], dimmed: Option<&mut [u32]>) {
        for (o, c) in out.chunks_exact_mut(4).zip(px) {
            o.copy_from_slice(&(c >> 16 & 0xFF | c & 0xFF00 | (c & 0xFF) << 16 | 0xFF00_0000).to_le_bytes());
        }
        if let Some(d) = dimmed {
            for (d, c) in d.iter_mut().zip(px) { *d = snapflare_core::dim::dim_word(c >> 16 & 0xFF, c >> 8 & 0xFF, c & 0xFF); }
        }
    }

    /// Opaque black wherever no screen reaches (beside a shorter one), as
    /// `stitch` leaves it: the picture starts as clear black.
    pub(super) fn opaque_gaps(bitmap: &mut [u8], w: usize, h: usize, slots: &[PhysicalRect]) {
        let mut spans: Vec<(usize, usize)> = Vec::new();
        for y in 0..h {
            spans.clear();
            spans.extend(slots.iter().filter(|s| !s.is_empty() && (s.y..s.bottom()).contains(&(y as i32)))
                .map(|s| (s.x.max(0) as usize, (s.right().max(0) as usize).min(w))));
            spans.sort_unstable();
            let mut black = |a: usize, b: usize| {
                for p in bitmap[(y * w + a) * 4..(y * w + b) * 4].chunks_exact_mut(4) { p[3] = 0xFF; }
            };
            let mut at = 0;
            for &(a, b) in &spans {
                if a > at { black(at, a); }
                at = at.max(b);
            }
            if at < w { black(at, w); }
        }
    }
}

fn capture_with_xcap() -> Result<Captured> {
    let screens = all_monitors()?;

    let mut frames = Vec::with_capacity(screens.len());
    let mut panels = Vec::with_capacity(screens.len());
    for monitor in &screens {
        let shot = shoot(monitor)?;
        frames.push(shot.frame);
        panels.push((shot.layout, shot.pixels));
    }

    let (bitmap, map) = stitch(&panels)?;
    for (frame, placed) in frames.iter_mut().zip(map.monitors()) {
        frame.physical = placed.physical;
    }
    Ok(Captured { bitmap, virtual_origin: map.origin(), map, monitors: frames })
}

#[cfg(all(test, windows))]
mod tests {
    use super::direct::{opaque_gaps, place_row};
    use super::*;

    #[test]
    fn a_row_is_opaque_rgba_and_its_dimmed_words() {
        let px = [0xAB_10_20_30u32, 0x00_FF_00_01];
        let (mut out, mut dim) = ([0u8; 8], [0u32; 2]);
        place_row(&px, &mut out, Some(&mut dim));
        assert_eq!(out, [0x10, 0x20, 0x30, 255, 0xFF, 0, 1, 255]);
        let mut again = [0u32; 2];
        snapflare_core::dim::dim_row(&mut again, &out);
        assert_eq!(dim, again, "as dimming the finished picture gives");
    }

    /// A portrait beside a shorter screen: what neither covers is opaque
    /// black, and no screen's pixel is touched.
    #[test]
    fn what_no_screen_covers_is_opaque_black() {
        let (w, h) = (10usize, 6usize);
        let slots = [PhysicalRect::new(4, 1, 6, 3), PhysicalRect::new(0, 0, 3, 6)];
        let mut px = vec![0u8; w * h * 4];
        opaque_gaps(&mut px, w, h, &slots);
        for y in 0..h as i32 {
            for x in 0..w as i32 {
                let i = (y as usize * w + x as usize) * 4;
                let covered = slots.iter().any(|s| s.contains((x, y)));
                assert_eq!(px[i..i + 4], [0, 0, 0, if covered { 0 } else { 255 }], "({x}, {y})");
            }
        }
    }

    #[test]
    fn the_part_the_pointer_was_drawn_on_is_dimmed_again() {
        let bitmap = RgbaImage::from_fn(5, 4, |x, y| image::Rgba([(x * 50) as u8, (y * 60) as u8, 200, 255]));
        let mut dim = vec![7u32; 20];
        dim_again(&mut dim, &bitmap, (1, 2, 3, 1));
        for y in 0..4u32 {
            for x in 0..5u32 {
                let p = bitmap.get_pixel(x, y).0.map(u32::from);
                let want = if y == 2 && (1..4).contains(&x) { snapflare_core::dim::dim_word(p[0], p[1], p[2]) } else { 7 };
                assert_eq!(dim[(y * 5 + x) as usize], want, "({x}, {y})");
            }
        }
    }

    /// The whole read against `xcap`'s: the same picture size, places and
    /// screens, every pixel opaque, and the dimmed words those of the picture.
    #[test]
    #[ignore = "reads this PC's screens"]
    fn the_direct_read_lays_the_screens_out_as_xcap_does() {
        let t = std::time::Instant::now();
        let (shot, dim) = direct::read_screens(true).unwrap();
        let direct = t.elapsed();
        let t = std::time::Instant::now();
        let other = capture_with_xcap().unwrap();
        println!("TIMED direct and dimmed {direct:?}, xcap {:?}", t.elapsed());
        assert_eq!(shot.bitmap.dimensions(), other.bitmap.dimensions());
        assert_eq!(shot.virtual_origin, other.virtual_origin);
        assert_eq!(shot.monitors.iter().map(|m| m.physical).collect::<Vec<_>>(), other.monitors.iter().map(|m| m.physical).collect::<Vec<_>>());
        assert!(shot.bitmap.pixels().all(|p| p.0[3] == 255));
        let mut want = vec![0u32; dim.as_ref().unwrap().len()];
        snapflare_core::dim::dim_row(&mut want, shot.bitmap.as_raw());
        assert!(dim.unwrap() == want);
        let same = shot.bitmap.pixels().zip(other.bitmap.pixels()).filter(|(a, b)| a == b).count();
        println!("TIMED {:.2} % of the pixels alike (the screen may have moved between)", 100.0 * same as f64 / f64::from(shot.bitmap.width() * shot.bitmap.height()));
    }
}
