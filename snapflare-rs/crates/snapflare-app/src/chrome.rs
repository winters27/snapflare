//! Window chrome for the app's own windows (Settings, Welcome, the tray
//! menu, the two converters, the recording panel).
//!
//! Each window draws its own title strip (`look::strip`) on its glass, so
//! the windows look like one app while still behaving like this platform's
//! windows:
//!
//! - **Windows:** frameless, with the system keeping the drop shadow and
//!   giving Windows 11's rounded corners and a hairline border (DWM).
//! - **macOS:** the native frame stays (rounded corners, shadow, the red /
//!   yellow / green buttons at the left), with its title bar made
//!   transparent so the window's own top shows through.
//! - **Linux:** frameless like Windows. On X11 the window is cut to rounded
//!   corners (Shape extension).

use winit::window::{Window, WindowAttributes};

/// `attrs` set up for a window's own chrome on this platform.
pub fn frameless(attrs: WindowAttributes) -> WindowAttributes {
    #[cfg(windows)]
    {
        use winit::platform::windows::WindowAttributesExtWindows;
        attrs.with_decorations(false).with_undecorated_shadow(true)
    }
    #[cfg(target_os = "macos")]
    {
        use winit::platform::macos::WindowAttributesExtMacOS;
        attrs
            .with_titlebar_transparent(true)
            .with_title_hidden(true)
            .with_fullsize_content_view(true)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        attrs.with_decorations(false)
    }
}

/// Round the window's corners and give its edge the look's quiet ring, the
/// way Windows 11 draws its own windows. A frameless window gets square
/// corners and a light system border unless it asks. No-op on Windows 10,
/// which has neither attribute.
#[cfg(windows)]
pub fn finish(window: &Window) {
    use windows::Win32::Foundation::{COLORREF, HWND};
    use windows::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    };
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let Ok(handle) = window.window_handle() else { return };
    let RawWindowHandle::Win32(h) = handle.as_raw() else { return };
    let hwnd = HWND(h.hwnd.get() as *mut core::ffi::c_void);
    let corners = DWMWCP_ROUND;
    // The look's border, flipped to Windows' 0x00BBGGRR.
    let rule = crate::look::current().border();
    let border = COLORREF(((rule & 0xFF) << 16) | (rule & 0xFF00) | ((rule >> 16) & 0xFF));
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            std::ptr::from_ref(&corners).cast(),
            std::mem::size_of_val(&corners) as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            std::ptr::from_ref(&border).cast(),
            std::mem::size_of_val(&border) as u32,
        );
    }
}

/// Linux: on X11, cut the window to rounded corners. The dialogs are a fixed
/// size, so once is enough.
#[cfg(target_os = "linux")]
pub fn finish(window: &Window) {
    let r = corner_radius();
    if r == 0 { return; }
    let size = window.inner_size();
    crate::window_shape::apply(window, &crate::window_shape::rounded(size.width as i32, size.height as i32, r));
}

/// macOS keeps its native frame; nothing to add.
#[cfg(not(any(windows, target_os = "linux")))]
pub fn finish(_window: &Window) {}

/// Corner radius this app cuts dialogs to itself: Linux on X11 only (Windows
/// and macOS round their own; Wayland can't be cut without alpha).
pub fn corner_radius() -> i32 {
    if cfg!(target_os = "linux") && crate::window_shape::supported() { 8 } else { 0 }
}

/// Room kept between a window and its screen's work-area edges when its
/// scale is lowered to fit, in device pixels a side.
const FIT_MARGIN: f32 = 16.0;

/// A window's scale: its layout is `logical` pixels, drawn `s` device pixels
/// each. `s` is its screen's scale, lowered in eighths (never below 1) as far
/// as the window needs to fit that screen's work area (Settings at 200 % is
/// 1920 px wide; Brandon's portrait screen is 1800). The window draws through
/// `Scaled::new(frame, s)`, takes pointer positions through [`Dpi::to_logical`]
/// and asks for its size only through this.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Dpi {
    pub s: f32,
    logical: (u32, u32),
}

impl Dpi {
    /// For a window `logical` big about to open on a screen of `monitor_scale`
    /// whose work area (`left, top, right, bottom`, device pixels) is `work`.
    pub fn plan(monitor_scale: f64, logical: (u32, u32), work: Option<(i32, i32, i32, i32)>) -> Dpi {
        Dpi { s: fit(monitor_scale as f32, logical, work), logical }
    }

    pub fn logical(&self) -> (u32, u32) { self.logical }

    /// Its size in device pixels.
    pub fn device(&self) -> winit::dpi::PhysicalSize<u32> {
        let d = |v: u32| snapflare_core::dpi::to_device(v as f32, self.s).max(1) as u32;
        winit::dpi::PhysicalSize::new(d(self.logical.0), d(self.logical.1))
    }

    /// Right after `create_window`: Windows makes a window at the main
    /// screen's scale and stretches it when it lands on another (probe
    /// 2026-11-29: 400 x 300 asked at 200 % came back 533 x 400), so the scale
    /// is read back from the window and its size asked for before the first
    /// frame. The late `ScaleFactorChanged` then asks for the same size.
    pub fn after_create(&mut self, window: &Window) {
        self.s = fit(window.scale_factor() as f32, self.logical, work_area_of(window));
        if window.inner_size() != self.device() { let _ = window.request_inner_size(self.device()); }
    }

    /// Feed every event first. On a scale change (the window dragged to
    /// another screen, or landing on one as it opens) the window takes the
    /// new screen's scale and asks for its size at it; `true` then, so the
    /// window drops what it made for the old scale and draws again.
    pub fn on_event(&mut self, window: &Window, event: &winit::event::WindowEvent) -> bool {
        let winit::event::WindowEvent::ScaleFactorChanged { scale_factor, inner_size_writer } = event else { return false };
        // Fitted only to a screen known to be the one of this scale: mid-drag
        // the window can still report the screen it is leaving.
        let screen = window.current_monitor().filter(|m| (m.scale_factor() - scale_factor).abs() < 1e-3);
        let size = self.rescale(*scale_factor, screen.and_then(|_| work_area_of(window)));
        let mut writer = inner_size_writer.clone();
        let _ = writer.request_inner_size(size);
        window.request_redraw();
        true
    }

    /// Take the scale `scale_factor` (fitted to `work` when known): the size to ask for.
    pub fn rescale(&mut self, scale_factor: f64, work: Option<(i32, i32, i32, i32)>) -> winit::dpi::PhysicalSize<u32> {
        self.s = fit(scale_factor as f32, self.logical, work);
        self.device()
    }

    /// The layout's size changed (Settings laid out again, a question in the
    /// tray menu): ask for it at the window's scale.
    pub fn set_logical(&mut self, window: &Window, logical: (u32, u32)) {
        if logical == self.logical { return; }
        self.logical = logical;
        let _ = window.request_inner_size(self.device());
    }

    /// A pointer position in the window's logical pixels: the logical pixel
    /// whose device block holds the device pixel under it (blocks start at
    /// `round(x * s)`, so this is `ceil((p + 0.5) / s) - 1`).
    pub fn to_logical(self, p: winit::dpi::PhysicalPosition<f64>) -> (i32, i32) {
        let one = |v: f64| ((v.floor() + 0.5) / self.s as f64).ceil() as i32 - 1;
        (one(p.x), one(p.y))
    }

    /// A wheel's pixel delta in logical pixels (a line delta needs nothing).
    pub fn wheel(&self, device_px: f64) -> f64 { device_px / self.s as f64 }

    /// A device length (a move on screen) for `logical` pixels.
    pub fn px(&self, logical: i32) -> i32 { snapflare_core::dpi::to_device(logical as f32, self.s) }
}

/// `scale` made safe, lowered in eighths (never below 1) until `logical` at
/// it fits `work` with [`FIT_MARGIN`] a side.
fn fit(scale: f32, logical: (u32, u32), work: Option<(i32, i32, i32, i32)>) -> f32 {
    let s = snapflare_core::dpi::sanitize_scale(scale);
    let Some((l, t, r, b)) = work else { return s };
    let room = |span: i32, len: u32| ((span as f32 - 2.0 * FIT_MARGIN) / len.max(1) as f32).max(0.0);
    let most = room(r - l, logical.0).min(room(b - t, logical.1));
    let eighths = (most * 8.0).floor() / 8.0;
    s.min(eighths.max(1.0))
}

/// The work area (`left, top, right, bottom`, device pixels) of the screen
/// nearest the device point `p`.
#[cfg(windows)]
pub fn work_area_at(p: (i32, i32)) -> Option<(i32, i32, i32, i32)> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTONEAREST};
    // SAFETY: a plain query.
    work_of(unsafe { MonitorFromPoint(POINT { x: p.0, y: p.1 }, MONITOR_DEFAULTTONEAREST) })
}

/// The work area of the screen `window` is on (most of it).
#[cfg(windows)]
pub fn work_area_of(window: &Window) -> Option<(i32, i32, i32, i32)> {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Gdi::{MonitorFromWindow, MONITOR_DEFAULTTONEAREST};
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let RawWindowHandle::Win32(h) = window.window_handle().ok()?.as_raw() else { return None };
    // SAFETY: a live window of this thread.
    work_of(unsafe { MonitorFromWindow(HWND(h.hwnd.get() as *mut core::ffi::c_void), MONITOR_DEFAULTTONEAREST) })
}

#[cfg(windows)]
fn work_of(mon: windows::Win32::Graphics::Gdi::HMONITOR) -> Option<(i32, i32, i32, i32)> {
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITORINFO};
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY: `mi` is sized for the call.
    unsafe { GetMonitorInfoW(mon, &mut mi) }.as_bool().then_some((mi.rcWork.left, mi.rcWork.top, mi.rcWork.right, mi.rcWork.bottom))
}

#[cfg(not(windows))]
pub fn work_area_at(_p: (i32, i32)) -> Option<(i32, i32, i32, i32)> { None }

#[cfg(not(windows))]
pub fn work_area_of(window: &Window) -> Option<(i32, i32, i32, i32)> {
    window.current_monitor().map(|m| (m.position().x, m.position().y, m.position().x + m.size().width as i32, m.position().y + m.size().height as i32))
}

/// The scale of the screen nearest the device point `p` (1 when it cannot be
/// read), for a window about to open there.
#[cfg(windows)]
pub fn scale_at(p: (i32, i32)) -> f64 {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTONEAREST};
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    let (mut x, mut y) = (0u32, 0u32);
    // SAFETY: plain queries into locals.
    let ok = unsafe {
        let mon = MonitorFromPoint(POINT { x: p.0, y: p.1 }, MONITOR_DEFAULTTONEAREST);
        GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut x, &mut y).is_ok()
    };
    if ok && x > 0 { f64::from(x) / 96.0 } else { 1.0 }
}

#[cfg(not(windows))]
pub fn scale_at(_p: (i32, i32)) -> f64 { 1.0 }

/// `frameless` for a window that draws its own close button (Welcome): on
/// macOS its traffic lights are hidden too, or they sit over the window's
/// own picture beside its close.
pub fn frameless_bare(attrs: WindowAttributes) -> WindowAttributes {
    let attrs = frameless(attrs);
    #[cfg(target_os = "macos")]
    let attrs = {
        use winit::platform::macos::WindowAttributesExtMacOS;
        attrs.with_titlebar_buttons_hidden(true)
    };
    attrs
}

/// `finish` for a window with corners of its own radius `r` (Welcome's 12):
/// where the app cuts corners itself (Linux on X11) it cuts these.
pub fn finish_rounded(window: &Window, r: i32) {
    if corner_radius() == 0 { finish(window); return; }
    let size = window.inner_size();
    crate::window_shape::apply(window, &crate::window_shape::rounded(size.width as i32, size.height as i32, r));
}

#[cfg(test)]
mod size_tests {
    use winit::dpi::PhysicalSize;

    /// A window takes its screen's scale, lowered in eighths only as far as
    /// it must to fit the work area, never below 1; its device size rounds.
    #[test]
    fn a_window_takes_its_screens_scale_lowered_to_fit() {
        use super::Dpi;
        // Settings on the 4K screen at 150 %: room to spare.
        let d = Dpi::plan(1.5, (960, 672), Some((0, 0, 3840, 2100)));
        assert_eq!((d.s, d.device()), (1.5, PhysicalSize::new(1440, 1008)));
        // On the portrait 1800 px screen at 200 %: 1920 would not fit; 1.75 does.
        let p = Dpi::plan(2.0, (960, 672), Some((-1800, 0, 0, 2832)));
        assert_eq!(p.s, 1.75);
        assert!(p.device().width as i32 + 32 <= 1800);
        // A small screen never goes below 1x, and no work area means no fit.
        assert_eq!(Dpi::plan(1.25, (960, 672), Some((0, 0, 1366, 728))).s, 1.0);
        assert_eq!(Dpi::plan(2.0, (960, 672), None).s, 2.0);
        assert_eq!(Dpi::plan(f64::NAN, (100, 100), None).s, 1.0);
        // Pointer positions land in the logical pixel whose block holds them.
        assert_eq!(d.to_logical(winit::dpi::PhysicalPosition::new(1439.9, 2.9)), (959, 1));
        assert_eq!(Dpi::plan(1.5, (665, 10), None).device().width, 998);
        for s in [1.25f64, 1.5, 1.75, 2.0] {
            let dpi = Dpi::plan(s, (10, 10), None);
            for x in 0..40i32 {
                let block = snapflare_core::dpi::to_device(x as f32, s as f32)..snapflare_core::dpi::to_device((x + 1) as f32, s as f32);
                for p in block { assert_eq!(dpi.to_logical(winit::dpi::PhysicalPosition::new(p as f64 + 0.3, 0.0)).0, x, "{s}: {p}"); }
            }
        }
        // A scale change takes the new scale, fitted to the new screen.
        let mut moved = d;
        assert_eq!(moved.rescale(2.0, Some((-1800, 0, 0, 2832))), PhysicalSize::new(1680, 1176));
        assert_eq!(moved.s, 1.75);
    }
}
