//! The child modes: this same image started by one of our workers to do one
//! job out of our process (a file dialog, text reading, a window's scroll
//! parts, a shell open, a recording's sound), or by Windows for a toast's
//! click (`--toast-action`). `main` runs a child mode before any start-up duty
//! and exits with its code, so a child never takes a lock, reads settings
//! or shows a tray icon.

/// The child mode the command line names, run to its end: its exit code,
/// or `None` for a normal start.
pub fn dispatch() -> Option<i32> {
    let mut args = std::env::args_os().skip(1);
    let mode = args.next()?;
    run(mode.to_str()?, args.next())
}

/// Whether `mode` works in the screen's own pixels and so must be per-monitor
/// DPI aware. Without that the child is DPI-unaware (no manifest says
/// otherwise and no winit loop runs here), and on a scaled screen Windows
/// hands it scaled coordinates and stretches its windows:
/// - the file dialogs drew blurry on a 4K screen;
/// - `--scroll-parts` read the point it was asked about, and answered the
///   scrolling part's rectangle, in 150 % screens' logical pixels while the
///   app works in device pixels, so SCROLL lit (and followed) the wrong
///   part of the window and no scroll was ever seen (Brandon 2026-11-29:
///   "the scrolling capture and its detection of scrolling isnt working").
pub fn works_in_screen_pixels(mode: &str) -> bool {
    matches!(mode, "--file-dialog" | "--scroll-parts")
}

#[cfg(windows)]
fn run(mode: &str, arg: Option<std::ffi::OsString>) -> Option<i32> {
    if works_in_screen_pixels(mode) {
        // SAFETY: a plain process-wide setting, made before any window or
        // any screen coordinate is read.
        unsafe {
            use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
    }
    match mode {
        "--file-dialog" => Some(snapflare_workers::dialog::child_mode()),
        "--shell-open" => Some(snapflare_workers::launch::shell_open_mode(arg)),
        "--ocr" => Some(snapflare_workers::ocr::child_mode()),
        "--scroll-parts" => Some(snapflare_workers::scroll_parts::child_mode()),
        "--audio-pump" => Some(super::audio_pump::run(arg)),
        // Started by Windows, not by us: a click on a saved file's toast.
        snapflare_core::brand::TOAST_ACTION_MODE => Some(snapflare_workers::toast_action::child_mode(arg)),
        _ => None,
    }
}

#[cfg(not(windows))]
fn run(_mode: &str, _arg: Option<std::ffi::OsString>) -> Option<i32> { None }
