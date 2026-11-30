//! The capture's cross cursor: Windows' own full cross, only thinner
//! (Brandon 2026-11-28: "i still wanted full cross, just less thick").
//! Continuous arms as long as the system cross at the same pointer size, 1 px
//! thick, no gap and no outline: a monochrome cursor whose lines invert the
//! screen under them, as the classic cross does, so it reads on white, black
//! and anything between. The hot spot is the middle pixel.
//!
//! winit can only make a colour cursor, which cannot invert, and answers
//! `WM_SETCURSOR` with its own; so the capture window is subclassed and,
//! while the cross is wanted, answers it with this cursor instead. Built once
//! per size and kept for the thread; destroyed with it.

#[cfg(windows)]
use std::cell::{Cell, RefCell};

use winit::window::{CursorIcon, Window};

/// At 1x, how far each arm runs from the middle pixel: the system cross at
/// the standard pointer size spans 24 px, so 11 either side of one pixel.
const ARM: u32 = 11;

/// How many device pixels one of the cross's pixels is: the display's scale
/// times the cursor size Windows is set to (Accessibility, Mouse pointer
/// size; 32 is the standard), at least 1.
fn unit(scale: f64) -> u32 {
    let size = cursor_base_size() as f64 / 32.0;
    (scale * size).round().max(1.0) as u32
}

/// `HKCU\Control Panel\Cursors\CursorBaseSize`, 32 when unset.
#[cfg(windows)]
fn cursor_base_size() -> u32 {
    use windows::core::w;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
    let mut value: u32 = 32;
    let mut size = std::mem::size_of::<u32>() as u32;
    // SAFETY: `value` and `size` outlive the call, and `size` is `value`'s.
    let read = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, w!(r"Control Panel\Cursors"), w!("CursorBaseSize"), RRF_RT_REG_DWORD, None,
                     Some((&mut value as *mut u32).cast()), Some(&mut size))
    };
    if read.is_err() || !(16..=256).contains(&value) { 32 } else { value }
}

#[cfg(not(windows))]
fn cursor_base_size() -> u32 { 32 }

/// The cross at `unit` device pixels a pixel, as which of its pixels invert
/// (rows of `side`), its side, and its hot spot (the middle pixel, on both
/// axes). The arms are an odd number of pixels thick (1 up to 2x, 3 from 3x),
/// so the middle stays one pixel.
pub(super) fn pixels(unit: u32) -> (Vec<bool>, u32, u32) {
    let unit = unit.max(1);
    let half = (unit - 1) / 2;
    let arm = ARM * unit;
    let side = 2 * arm + 1;
    let line = (0..side * side).map(|i| {
        let (dx, dy) = ((i % side).abs_diff(arm), (i / side).abs_diff(arm));
        dx <= half || dy <= half
    }).collect();
    (line, side, arm)
}

#[cfg(windows)]
mod win {
    use super::*;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
    use windows::Win32::UI::WindowsAndMessaging::{CreateCursor, DestroyCursor, SetCursor, HCURSOR, HTCLIENT, WM_NCDESTROY, WM_SETCURSOR};

    /// A cursor this thread made, destroyed with it.
    pub(super) struct Owned(pub HCURSOR);
    impl Drop for Owned {
        fn drop(&mut self) {
            // SAFETY: made by `CreateCursor` here and never shared; not shown once dropped.
            unsafe { let _ = DestroyCursor(self.0); }
        }
    }

    thread_local! {
        /// The cross for the size it was built at.
        pub(super) static CROSS: RefCell<Option<(u32, Owned)>> = const { RefCell::new(None) };
        /// Whether the capture window wants the cross now.
        pub(super) static WANTED: Cell<bool> = const { Cell::new(false) };
    }

    /// The monochrome cursor for `unit`: each row WORD-aligned, AND 1
    /// everywhere (the screen kept), XOR 1 on the lines (the screen inverted).
    pub(super) fn build(unit: u32) -> Option<HCURSOR> {
        let (line, side, mid) = pixels(unit);
        let stride = side.div_ceil(16) * 2;
        let and = vec![0xFFu8; (stride * side) as usize];
        let mut xor = vec![0u8; (stride * side) as usize];
        for y in 0..side {
            for x in 0..side {
                if line[(y * side + x) as usize] { xor[(y * stride + x / 8) as usize] |= 0x80 >> (x % 8); }
            }
        }
        // SAFETY: both planes are `stride * side` bytes, as wide as `stride * 8`
        // pixels and `side` tall, and outlive the call.
        unsafe { CreateCursor(None, mid as i32, mid as i32, (stride * 8) as i32, side as i32, and.as_ptr().cast(), xor.as_ptr().cast()) }.ok()
    }

    /// The cross, when it is built.
    pub(super) fn handle() -> Option<HCURSOR> { CROSS.with(|c| c.borrow().as_ref().map(|(_, h)| h.0)) }

    const ID: usize = 0x5346_4358;

    /// Answers `WM_SETCURSOR` in the client area with the cross while it is
    /// wanted; lets the subclass go as the window goes.
    unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM, _id: usize, _data: usize) -> LRESULT {
        // Never unwinds into Windows: a panic answers as if the message were not ours.
        let answered = std::panic::catch_unwind(|| {
            if msg != WM_SETCURSOR || (lparam.0 as u32 & 0xFFFF) != HTCLIENT || !WANTED.with(Cell::get) { return false; }
            let Some(h) = handle() else { return false };
            // SAFETY: `h` is a live cursor this thread made.
            unsafe { SetCursor(Some(h)); }
            true
        }).unwrap_or(false);
        if answered { return LRESULT(1); }
        if msg == WM_NCDESTROY {
            // SAFETY: removing this subclass from the window it was set on.
            unsafe { let _ = RemoveWindowSubclass(hwnd, Some(proc), ID); }
        }
        // SAFETY: the next window procedure in the chain, with the message as it came.
        unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
    }

    /// Subclass `window` (once is enough: setting it again replaces it).
    pub(super) fn subclass(window: &Window) {
        use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let Ok(handle) = window.window_handle() else { return };
        let RawWindowHandle::Win32(h) = handle.as_raw() else { return };
        let hwnd = HWND(h.hwnd.get() as *mut core::ffi::c_void);
        // SAFETY: a live window of this thread; `proc` is a plain function.
        unsafe { let _ = SetWindowSubclass(hwnd, Some(proc), ID, 0); }
    }

    /// Show the cross now (as winit shows a named cursor at once).
    pub(super) fn show() {
        if let Some(h) = handle() {
            // SAFETY: `h` is a live cursor this thread made.
            unsafe { SetCursor(Some(h)); }
        }
    }
}

/// Make the cross for `window` (once per size) and let the window show it.
pub(super) fn prepare(window: &Window) {
    #[cfg(windows)]
    {
        let unit = unit(window.scale_factor());
        win::CROSS.with(|c| {
            if c.borrow().as_ref().is_some_and(|(u, _)| *u == unit) { return; }
            match win::build(unit) {
                Some(h) => *c.borrow_mut() = Some((unit, win::Owned(h))),
                None => snapflare_core::log!("capture: couldn't build the cross cursor"),
            }
        });
        win::subclass(window);
    }
    #[cfg(not(windows))]
    let _ = (window, unit);
}

/// Show `icon` on `window`: our cross for the crosshair once it is built,
/// the system's cursor otherwise.
pub(super) fn set(window: &Window, icon: CursorIcon) {
    window.set_cursor(icon);
    #[cfg(windows)]
    {
        let cross = icon == CursorIcon::Crosshair && win::handle().is_some();
        win::WANTED.with(|w| w.set(cross));
        if cross { win::show(); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// At 1x the cross is a full, continuous 1 px cross as long as the
    /// system's (23 px, 11 either side of the middle), no gap and nothing
    /// around it, its hot spot the middle pixel; at 3x its arms are 3 px.
    #[test]
    fn the_cross_is_full_thin_and_centred_on_its_hot_spot() {
        let (line, side, mid) = pixels(1);
        assert_eq!((side, mid), (2 * ARM + 1, ARM));
        let on = |x: u32, y: u32| line[(y * side + x) as usize];
        for d in 0..side { assert!(on(d, mid) && on(mid, d), "the arms at {d}"); }
        let lit = line.iter().filter(|&&p| p).count() as u32;
        assert_eq!(lit, 2 * side - 1, "only the two 1 px lines, no edge");
        let (big, side3, mid3) = pixels(3);
        let on3 = |x: u32, y: u32| big[(y * side3 + x) as usize];
        assert!(on3(0, mid3 - 1) && on3(0, mid3) && on3(0, mid3 + 1) && !on3(0, mid3 + 2), "3 px at 3x");
        assert_eq!(side3, 3 * 2 * ARM + 1);
    }

    /// The cross at 1x as it shows (each of its pixels inverting the one
    /// under it) over a white page, a dark capture and a mid-grey and
    /// colourful one, 4x bigger: `target/renders/cross-cursor-v2.png`.
    #[test]
    #[ignore]
    fn cross_cursor_render() {
        let (line, side, _) = pixels(1);
        let pad = 6;
        let cell = side + 2 * pad;
        let backs: [fn(u32, u32) -> [u8; 3]; 3] = [
            |x, y| if y % 12 < 2 && x % 30 < 22 { [0x40, 0x46, 0x50] } else { [0xF5, 0xF5, 0xF5] },
            |x, y| if (x / 9 + y / 7).is_multiple_of(2) { [0x1E, 0x24, 0x2E] } else { [0x2A, 0x2E, 0x36] },
            |x, _| [[0x80, 0x80, 0x80], [0xE6, 0x28, 0x28], [0x28, 0xC8, 0x50], [0x1E, 0xB4, 0xE6]][((x / 6) % 4) as usize],
        ];
        let img = image::RgbImage::from_fn(cell * 3 * 4, cell * 4, |px, py| {
            let (x, y) = (px / 4, py / 4);
            let under = backs[(x / cell) as usize](x, y);
            let (cx, cy) = (x % cell, y);
            let inside = cx >= pad && cy >= pad && cx < pad + side && cy < pad + side;
            if inside && line[((cy - pad) * side + (cx - pad)) as usize] { image::Rgb(under.map(|c| 255 - c)) } else { image::Rgb(under) }
        });
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/renders");
        std::fs::create_dir_all(&dir).unwrap();
        img.save(dir.join("cross-cursor-v2.png")).unwrap();
    }
}
