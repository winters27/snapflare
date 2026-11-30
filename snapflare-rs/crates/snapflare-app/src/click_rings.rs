//! A recording's click rings (Windows): each click while the recording
//! runs shows a ring under the pointer that fades over 300 ms, so a viewer
//! sees where the clicks went. The rings are recorded on purpose (they are
//! not kept out of screen reads, as the REC panel is).
//!
//! The clicks come from raw mouse input on the signals thread
//! (`SignalsCmd::Clicks`), placed at the pointer when Windows reported
//! them. A pool of three layered windows, each 60 x 60 at the clicked
//! monitor's scale, draws an antialiased ring (white 4 px with a 1 px dark
//! edge, 28 px across) from a premultiplied per-pixel-alpha bitmap with
//! `UpdateLayeredWindow`, and fades it by its constant alpha on the
//! `WindowFrame(ClickRings)` deadline. They are click-through, never take
//! focus and stay off the taskbar, so a click lands on the window under
//! the ring. Their window procedure only passes messages to Windows.

use std::time::{Duration, Instant};

use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HGDIOBJ,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassW, ShowWindow, UpdateLayeredWindow, SW_HIDE,
    SW_SHOWNOACTIVATE, ULW_ALPHA, WINDOW_EX_STYLE, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

/// How long a ring takes to fade out.
pub const FADE: Duration = Duration::from_millis(300);
/// The rings that can show at once; a fourth click takes the oldest.
const POOL: usize = 3;
/// The window's side, the ring's outer radius, its white band and its dark
/// edge, at 100 % scale.
const SIDE: f32 = 60.0;
const OUTER: f32 = 14.0;
const BAND: f32 = 4.0;
const EDGE: f32 = 1.0;
/// The dark edge's opacity: enough to show the ring on white.
const EDGE_ALPHA: f32 = 0.7;

/// What a ring window is: layered, click-through, never focused, topmost,
/// off the taskbar.
pub const RING_STYLE: WINDOW_EX_STYLE = WINDOW_EX_STYLE(
    WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0 | WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0 | WS_EX_TOPMOST.0);

/// How much of the pixel centred `d` from the ring's centre lies inside the
/// circle of radius `r` (a one pixel box filter across its edge).
fn inside(d: f32, r: f32) -> f32 { (r - d + 0.5).clamp(0.0, 1.0) }

/// The ring's window side at `scale` and its pixels, premultiplied
/// 0xAARRGGBB rows from the top: the white band, a dark edge either side,
/// clear elsewhere.
pub fn ring_pixels(scale: f32) -> (u32, Vec<u32>) {
    let side = (SIDE * scale).round().max(1.0) as u32;
    let c = side as f32 / 2.0;
    let (outer, edge, band) = (OUTER * scale, EDGE * scale, BAND * scale);
    let (white_out, white_in, dark_in) = (outer - edge, outer - edge - band, outer - 2.0 * edge - band);
    let mut px = Vec::with_capacity((side * side) as usize);
    for y in 0..side {
        for x in 0..side {
            let d = ((x as f32 + 0.5 - c).powi(2) + (y as f32 + 0.5 - c).powi(2)).sqrt();
            let white = inside(d, white_out) - inside(d, white_in);
            let dark = inside(d, outer) - inside(d, dark_in) - white;
            let a = (white + dark.max(0.0) * EDGE_ALPHA).clamp(0.0, 1.0);
            let (a, v) = ((a * 255.0).round() as u32, (white * 255.0).round() as u32);
            px.push((a << 24) | (v << 16) | (v << 8) | v);
        }
    }
    (side, px)
}

/// The ring's constant alpha `t` into its fade; `None` once it is over.
pub fn fade_alpha(t: Duration) -> Option<u8> {
    (t < FADE).then(|| (255.0 * (1.0 - t.as_secs_f32() / FADE.as_secs_f32())).round() as u8)
}

/// Passes every message to Windows. A panic stops here: an unwind through
/// `extern "system"` would abort the process.
extern "system" fn ring_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    std::panic::catch_unwind(|| unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }).unwrap_or(LRESULT(0))
}

struct Ring {
    hwnd: HWND,
    /// When it was clicked, while it shows.
    at: Option<Instant>,
    alpha: u8,
}

pub struct ClickRings {
    rings: Vec<Ring>,
}

impl ClickRings {
    /// The pool, its windows made hidden; `None` when Windows refused them
    /// (the recording goes on with no rings).
    pub fn new() -> Option<ClickRings> {
        let instance = unsafe { GetModuleHandleW(None) }.ok()?;
        let class = w!("SnapflareClickRing");
        let wc = WNDCLASSW { lpfnWndProc: Some(ring_proc), hInstance: instance.into(), lpszClassName: class,
                             ..Default::default() };
        // Registered once per process; a second register fails harmlessly.
        unsafe { RegisterClassW(&wc) };
        let mut rings = Vec::with_capacity(POOL);
        for _ in 0..POOL {
            let made = unsafe {
                CreateWindowExW(RING_STYLE, class, w!(""), WS_POPUP, 0, 0, 1, 1, None, None, Some(instance.into()), None)
            };
            match made {
                Ok(hwnd) => rings.push(Ring { hwnd, at: None, alpha: 0 }),
                Err(e) => snapflare_core::log!("click rings: a ring window was refused ({e})"),
            }
        }
        (!rings.is_empty()).then_some(ClickRings { rings })
    }

    /// A ring at `(x, y)` (desktop pixels) on a monitor at `scale`: a free
    /// one, else the oldest.
    pub fn show(&mut self, x: i32, y: i32, scale: f32, now: Instant) {
        let Some(i) = self.rings.iter().position(|r| r.at.is_none())
            .or_else(|| self.rings.iter().enumerate().min_by_key(|(_, r)| r.at).map(|(i, _)| i)) else { return };
        let ring = &mut self.rings[i];
        let (side, px) = ring_pixels(scale);
        let half = (side / 2) as i32;
        if draw(ring.hwnd, (x - half, y - half), side, &px) {
            ring.at = Some(now);
            ring.alpha = 255;
            unsafe { let _ = ShowWindow(ring.hwnd, SW_SHOWNOACTIVATE); }
        }
    }

    /// Each showing ring's fade stepped to `now`; one whose fade is over hides.
    pub fn tick(&mut self, now: Instant) {
        for ring in &mut self.rings {
            let Some(at) = ring.at else { continue };
            match fade_alpha(now.saturating_duration_since(at)) {
                Some(a) if a != ring.alpha => {
                    ring.alpha = a;
                    let blend = blend(a);
                    unsafe {
                        let _ = UpdateLayeredWindow(ring.hwnd, None, None, None, None, None, COLORREF(0),
                                                    Some(std::ptr::from_ref(&blend)), ULW_ALPHA);
                    }
                }
                Some(_) => {}
                None => {
                    ring.at = None;
                    unsafe { let _ = ShowWindow(ring.hwnd, SW_HIDE); }
                }
            }
        }
    }

    /// When a ring next steps its fade, while one shows.
    pub fn next_frame_change(&self, now: Instant) -> Option<Instant> {
        self.rings.iter().filter_map(|r| r.at).map(|at| (now + crate::schedule::FRAME_STEP).min(at + FADE)).min()
    }
}

impl Drop for ClickRings {
    fn drop(&mut self) {
        for ring in &self.rings { unsafe { let _ = DestroyWindow(ring.hwnd); } }
    }
}

fn blend(alpha: u8) -> BLENDFUNCTION {
    BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: alpha, AlphaFormat: AC_SRC_ALPHA as u8 }
}

/// The ring's pixels put on `hwnd` with its top left at `at`, whole.
fn draw(hwnd: HWND, at: (i32, i32), side: u32, px: &[u32]) -> bool {
    let header = BITMAPINFOHEADER {
        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: side as i32,
        // negative: rows from the top
        biHeight: -(side as i32), biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default()
    };
    let info = BITMAPINFO { bmiHeader: header, ..Default::default() };
    unsafe {
        let dc = CreateCompatibleDC(None);
        if dc.is_invalid() { return false; }
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let Ok(bitmap) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) else {
            let _ = DeleteDC(dc);
            return false;
        };
        // SAFETY: the section holds side x side 32-bit pixels.
        std::ptr::copy_nonoverlapping(px.as_ptr(), bits.cast::<u32>(), px.len().min((side * side) as usize));
        let old = SelectObject(dc, HGDIOBJ(bitmap.0));
        let (dst, size, src) = (POINT { x: at.0, y: at.1 }, SIZE { cx: side as i32, cy: side as i32 }, POINT::default());
        let blend = blend(255);
        let done = UpdateLayeredWindow(hwnd, None, Some(std::ptr::from_ref(&dst)), Some(std::ptr::from_ref(&size)), Some(dc),
                                       Some(std::ptr::from_ref(&src)), COLORREF(0), Some(std::ptr::from_ref(&blend)),
                                       ULW_ALPHA).is_ok();
        SelectObject(dc, old);
        let _ = DeleteObject(HGDIOBJ(bitmap.0));
        let _ = DeleteDC(dc);
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alpha(p: u32) -> u32 { p >> 24 }

    #[test]
    fn a_ring_is_antialiased_white_with_a_dark_edge_and_clear_inside() {
        for scale in [1.0, 1.5, 2.0] {
            let (side, px) = ring_pixels(scale);
            assert_eq!(side, (60.0 * scale) as u32);
            let at = |x: u32, y: u32| px[(y * side + x) as usize];
            let c = side / 2;
            assert_eq!(alpha(at(c, c)), 0, "clear in the middle");
            assert_eq!(alpha(at(0, 0)), 0, "clear in the corners");
            // the band's middle, 11 px out at 100 %: white and opaque
            let band = at(c + (11.0 * scale) as u32, c);
            assert_eq!(band, 0xFFFF_FFFF, "{scale}: {band:#x}");
            // somewhere on each edge the alpha is partial
            assert!(px.iter().any(|&p| (1..255).contains(&alpha(p))), "antialiased");
            // the dark edge: seen, and darker than the band
            let edge = at(c + (13.5 * scale) as u32, c);
            assert!(alpha(edge) > 0 && (edge & 0xFF) < 0xFF, "{scale}: {edge:#x}");
            // premultiplied: no channel above its alpha
            assert!(px.iter().all(|&p| (p >> 16 & 0xFF) <= alpha(p) && (p & 0xFF) <= alpha(p)));
        }
    }

    /// `target/renders/click-rings.png` for the polish pass: the ring at
    /// 100 % and 200 % over white, a mid grey and black, each at 4x.
    #[test]
    #[ignore]
    fn click_rings_render() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/renders");
        std::fs::create_dir_all(&dir).unwrap();
        let mut img = image::RgbImage::from_pixel(3 * 500, 2 * 500, image::Rgb([60, 60, 60]));
        for (row, scale) in [1.0f32, 2.0].into_iter().enumerate() {
            let (side, px) = ring_pixels(scale);
            let zoom = if scale > 1.0 { 4 } else { 8 };
            for (col, under) in [255u32, 128, 0].into_iter().enumerate() {
                let (x0, y0) = (col as u32 * 500 + 10, row as u32 * 500 + 10);
                for y in 0..side {
                    for x in 0..side {
                        let p = px[(y * side + x) as usize];
                        let a = p >> 24;
                        // premultiplied over the ground
                        let c = ((p & 0xFF) + under * (255 - a) / 255).min(255) as u8;
                        for (sx, sy) in (0..zoom).flat_map(|i| (0..zoom).map(move |j| (i, j))) {
                            img.put_pixel(x0 + x * zoom + sx, y0 + y * zoom + sy, image::Rgb([c, c, c]));
                        }
                    }
                }
            }
        }
        img.save(dir.join("click-rings.png")).unwrap();
    }

    #[test]
    fn a_ring_shows_at_once_and_fades_out_in_300_ms() {
        assert_eq!(fade_alpha(Duration::ZERO), Some(255));
        assert!(fade_alpha(Duration::from_millis(150)).is_some_and(|a| (120..=135).contains(&a)));
        assert!(fade_alpha(Duration::from_millis(299)).is_some_and(|a| a > 0));
        assert_eq!(fade_alpha(FADE), None);
    }

    #[test]
    fn a_ring_takes_no_click_and_no_focus() {
        assert_eq!(RING_STYLE.0 & WS_EX_TRANSPARENT.0, WS_EX_TRANSPARENT.0, "clicks go through to the window below");
        assert_eq!(RING_STYLE.0 & WS_EX_LAYERED.0, WS_EX_LAYERED.0);
        assert_eq!(RING_STYLE.0 & WS_EX_NOACTIVATE.0, WS_EX_NOACTIVATE.0);
    }

    #[test]
    fn the_rings_show_and_hide_and_the_pool_takes_the_oldest() {
        let Some(mut rings) = ClickRings::new() else { return };
        let t0 = Instant::now();
        rings.show(100, 100, 1.0, t0);
        assert_eq!(rings.next_frame_change(t0), Some(t0 + crate::schedule::FRAME_STEP));
        for n in 1..=4 { rings.show(100 + n * 10, 100, 1.0, t0 + Duration::from_millis(n as u64)); }
        assert_eq!(rings.rings.iter().filter(|r| r.at.is_some()).count(), rings.rings.len());
        rings.tick(t0 + FADE + Duration::from_millis(10));
        assert!(rings.rings.iter().all(|r| r.at.is_none()), "all faded");
        assert_eq!(rings.next_frame_change(t0), None);
    }
}
