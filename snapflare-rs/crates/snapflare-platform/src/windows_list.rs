//! The windows on screen when a capture froze it, for the capture screen's
//! hover highlight: point at a window and it lights up, click and it is the
//! picture. A `Grab` job lists them (`snapflare_workers::windows_list`).

/// One window, as it was on screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OnScreenWindow {
    /// Its visible frame in virtual-screen device pixels, `(x, y, w, h)`:
    /// what the eye sees as the window, without the invisible resize
    /// border Windows 10 and 11 put around it.
    pub rect: (i32, i32, i32, i32),
    /// Its title, empty when it has none.
    pub title: String,
    /// The process it belongs to (0 where unknown).
    pub pid: u32,
    /// Its app's name as a file name would want it ("Chrome", "Code"),
    /// empty where it can't be read.
    pub app: String,
    /// Its handle (0 where there is none), to ask which part of it scrolls
    /// (`snapflare_workers::scroll_parts`).
    pub hwnd: isize,
}
