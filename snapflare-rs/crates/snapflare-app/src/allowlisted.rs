//! The loop thread's allowed waits: one small function per row, each the
//! only place its call may be made, each with an `expect` whose reason says
//! why the wait is bounded. An `expect` whose call is gone fails the build,
//! so this list stays exactly what the loop does.

use tray_icon::TrayIconBuilder;

/// The tray icon, held only here: its `Drop` calls
/// `Shell_NotifyIconW(NIM_DELETE)`, which may wait on a hung Explorer.
#[expect(clippy::disallowed_types,
         reason = "its Drop runs once, after run_app returns; a hung Explorer can then hold only the last step of an exit")]
pub(crate) struct TrayIconHolder(tray_icon::TrayIcon);

/// Puts the icon in the tray (`Shell_NotifyIconW(NIM_ADD)`), once at start
/// inside the loop's first callback.
#[expect(clippy::disallowed_methods,
         reason = "once at start, inside the loop's first callback: the icon is created on the thread whose loop serves it")]
pub(crate) fn build_tray_icon(builder: TrayIconBuilder) -> tray_icon::Result<TrayIconHolder> {
    builder.build().map(TrayIconHolder)
}

/// Opens the native tray menu (`TrackPopupMenu`'s modal loop), only when our
/// own menu window could not be opened.
#[expect(clippy::disallowed_methods,
         reason = "the person's menu, only when our own menu window fails to open; the drain still runs from user_event meanwhile")]
pub(crate) fn show_native_fallback_menu(icon: &TrayIconHolder) {
    icon.0.show_menu();
}

/// Applies the tray model in one call: the hover text, the one setter that
/// changes after start.
#[expect(clippy::disallowed_methods,
         reason = "each changed setter at most once, under 4 ms: the tray model is applied in one call")]
pub(crate) fn apply_tray_model(icon: &TrayIconHolder, tooltip: &str) -> tray_icon::Result<()> {
    icon.0.set_tooltip(Some(tooltip))
}

/// Whether a Frame Fang holds its lock in `old_dir`: one open of its
/// `instance.lock` sharing nothing, closed at once, which a running Frame
/// Fang's own open of it refuses. Asked only after a shortcut was refused,
/// and never while we hold that lock ourselves.
#[cfg(windows)]
#[expect(clippy::disallowed_methods, clippy::disallowed_types,
         reason = "only after Windows refused a shortcut: one open of a small file in the user's own local profile")]
pub(crate) fn frame_fang_lock_taken(old_dir: &std::path::Path) -> bool {
    use std::os::windows::fs::OpenOptionsExt as _;
    /// Another handle's share mode shuts us out.
    const ERROR_SHARING_VIOLATION: i32 = 32;
    let opened = std::fs::OpenOptions::new().read(true).share_mode(0).open(old_dir.join("instance.lock"));
    matches!(opened, Err(e) if e.raw_os_error() == Some(ERROR_SHARING_VIOLATION))
}

/// Elsewhere Frame Fang's lock is a `flock`, which this never asks.
#[cfg(not(windows))]
pub(crate) fn frame_fang_lock_taken(_old_dir: &std::path::Path) -> bool { false }

/// Gives `hwnd` the keyboard. Windows lets the owner of the foreground
/// window hand focus over, so for the call this thread shares that window's
/// input state (`AttachThreadInput`); a background app's plain
/// `SetForegroundWindow` is often refused without it. A hung foreground app
/// would hang the attach too, so then the plain calls are all that is tried.
#[cfg(windows)]
#[expect(clippy::disallowed_methods,
         reason = "only when IsHungAppWindow(front) is false: the foreground right needs the attach on the window's own thread")]
pub(crate) fn force_foreground(hwnd: windows::Win32::Foundation::HWND) {
    use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
    use windows::Win32::UI::WindowsAndMessaging::{
        BringWindowToTop, GetForegroundWindow, GetWindowThreadProcessId, IsHungAppWindow, SetForegroundWindow,
    };
    unsafe {
        let front = GetForegroundWindow();
        let owner = if front.is_invalid() { 0 } else { GetWindowThreadProcessId(front, None) };
        let me = GetCurrentThreadId();
        let joined = owner != 0 && owner != me && !IsHungAppWindow(front).as_bool()
            && AttachThreadInput(me, owner, true).as_bool();
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(hwnd));
        if joined { let _ = AttachThreadInput(me, owner, false); }
    }
}
