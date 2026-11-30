//! Which monitor a one-monitor recording reads (the recording slice's 4.8).
//! At the hotkey it is the pointer's. A tray click makes the taskbar the
//! foreground and puts the pointer on it, so a tray start walks the
//! top-level windows in Z-order and takes the monitor of the first real app
//! window, else the pointer's. Run on the loop's thread at the start:
//! `EnumWindows` reads the window list without sending a message.

/// A top-level window as the walk judges it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WalkWindow {
    pub visible: bool,
    /// Hidden by DWM (another virtual desktop, a suspended store app).
    pub cloaked: bool,
    pub minimized: bool,
    pub topmost: bool,
    pub owned: bool,
    /// `WS_EX_NOACTIVATE` or `WS_EX_TOOLWINDOW`.
    pub tool: bool,
    pub ours: bool,
    pub size: (i32, i32),
    pub class: String,
}

/// The shell's own windows: the taskbars, the tray's overflow and the
/// desktop.
const SHELL: [&str; 6] = ["Shell_TrayWnd", "Shell_SecondaryTrayWnd", "NotifyIconOverflowWindow",
                          "TopLevelWindowForOverflowXamlIsland", "Progman", "WorkerW"];

impl WalkWindow {
    /// A window the person works in.
    pub fn is_real(&self) -> bool {
        self.visible && !self.cloaked && !self.minimized && !self.topmost && !self.owned && !self.tool && !self.ours
            && self.size.0 > 0 && self.size.1 > 0 && !SHELL.contains(&self.class.as_str())
    }
}

/// The first real window of a Z-ordered list, frontmost first.
pub fn first_real(windows: &[WalkWindow]) -> Option<usize> { windows.iter().position(WalkWindow::is_real) }

/// A point on the monitor a recording reads: for a tray start the first
/// real window's monitor, else (and for the hotkey) the pointer's.
#[cfg(windows)]
pub fn monitor_point(tray: bool) -> Option<(i32, i32)> {
    let window = if tray { imp::first_real_window() } else { None };
    window.and_then(imp::monitor_middle).or_else(imp::pointer)
}

#[cfg(not(windows))]
pub fn monitor_point(_tray: bool) -> Option<(i32, i32)> { None }

#[cfg(windows)]
mod imp {
    use windows::core::BOOL;
    use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
    use windows::Win32::System::Threading::GetCurrentProcessId;
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetClassNameW, GetCursorPos, GetWindow, GetWindowLongW, GetWindowRect, GetWindowThreadProcessId,
        IsIconic, IsWindowVisible, GWL_EXSTYLE, GW_OWNER, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    };

    use super::WalkWindow;

    struct Walk {
        own_pid: u32,
        found: Option<HWND>,
    }

    pub(super) fn first_real_window() -> Option<HWND> {
        // SAFETY: GetCurrentProcessId has no preconditions.
        let mut walk = Walk { own_pid: unsafe { GetCurrentProcessId() }, found: None };
        // SAFETY: `walk` outlives the call, and the callback only reads the
        // windows it is handed. It stops the walk at the first real one, so
        // EnumWindows answers an error then, which is expected.
        unsafe {
            let _ = EnumWindows(Some(visit), LPARAM(std::ptr::from_mut(&mut walk) as isize));
        }
        walk.found
    }

    /// A panic stops here, the walk ended: an unwind through `extern
    /// "system"` would abort the process.
    unsafe extern "system" fn visit(hwnd: HWND, lp: LPARAM) -> BOOL {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            // SAFETY: `lp` is the `Walk` first_real_window passed.
            let walk = unsafe { &mut *(lp.0 as *mut Walk) };
            // SAFETY: `hwnd` is the live window EnumWindows handed us.
            if unsafe { judge(hwnd, walk.own_pid) }.is_real() {
                walk.found = Some(hwnd);
                return BOOL::from(false);
            }
            BOOL::from(true)
        })).unwrap_or(BOOL::from(false))
    }

    /// # Safety
    /// `hwnd` is a window handle EnumWindows handed us.
    unsafe fn judge(hwnd: HWND, own_pid: u32) -> WalkWindow {
        // SAFETY: plain reads of the window's state.
        unsafe {
            let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            let mut cloaked = 0u32;
            let got = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, std::ptr::from_mut(&mut cloaked).cast(),
                                            std::mem::size_of::<u32>() as u32);
            let mut r = RECT::default();
            let _ = GetWindowRect(hwnd, &mut r);
            let mut class = [0u16; 64];
            let n = GetClassNameW(hwnd, &mut class).max(0) as usize;
            WalkWindow {
                visible: IsWindowVisible(hwnd).as_bool(),
                cloaked: got.is_ok() && cloaked != 0,
                minimized: IsIconic(hwnd).as_bool(),
                topmost: ex & WS_EX_TOPMOST.0 != 0,
                owned: GetWindow(hwnd, GW_OWNER).is_ok_and(|o| !o.is_invalid()),
                tool: ex & (WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0) != 0,
                ours: pid == own_pid,
                size: (r.right - r.left, r.bottom - r.top),
                class: String::from_utf16_lossy(&class[..n]),
            }
        }
    }

    /// The middle of the monitor holding most of `hwnd`.
    pub(super) fn monitor_middle(hwnd: HWND) -> Option<(i32, i32)> {
        // SAFETY: plain reads; the info struct is sized as the call needs.
        unsafe {
            let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            if !GetMonitorInfoW(monitor, &mut info).as_bool() { return None; }
            let r = info.rcMonitor;
            Some((r.left + (r.right - r.left) / 2, r.top + (r.bottom - r.top) / 2))
        }
    }

    pub(super) fn pointer() -> Option<(i32, i32)> {
        let mut p = POINT::default();
        // SAFETY: `p` is a valid out pointer.
        unsafe { GetCursorPos(&mut p) }.ok()?;
        Some((p.x, p.y))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn real(class: &str) -> WalkWindow {
        WalkWindow { visible: true, size: (800, 600), class: class.into(), ..WalkWindow::default() }
    }

    #[test]
    fn the_walk_passes_the_shell_ours_and_the_hidden_to_the_first_real_window() {
        let windows = [
            real("Shell_TrayWnd"),
            WalkWindow { cloaked: true, ..real("ApplicationFrameWindow") },
            WalkWindow { tool: true, ..real("ToolTips") },
            WalkWindow { ours: true, ..real("Window Class") },
            WalkWindow { minimized: true, ..real("Notepad") },
            // a topmost picture-in-picture on the other monitor
            WalkWindow { topmost: true, ..real("Chrome_WidgetWin_1") },
            real("TopLevelWindowForOverflowXamlIsland"),
            WalkWindow { owned: true, ..real("#32770") },
            WalkWindow { size: (0, 0), ..real("Hidden") },
            WalkWindow { visible: false, ..real("Hidden") },
            real("Progman"),
            real("CabinetWClass"),
        ];
        assert_eq!(first_real(&windows), Some(windows.len() - 1));
        assert_eq!(first_real(&windows[..windows.len() - 1]), None, "none: the pointer's monitor");
    }
}
