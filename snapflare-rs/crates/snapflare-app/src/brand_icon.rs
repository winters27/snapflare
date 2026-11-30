/*!
The window icon every Snapflare window sets on itself (editor overlay, pins,
the settings, about, updates and convert dialogs, the recording indicator).

It is the 64 px brand picture the tray icon, the Linux launcher entry, the
Windows `.ico` and the macOS `.icns` are made from, so the taskbar, Dock and
Alt-Tab pictures match the tray and the installer. Its pixels are built into
the binary (`crate::baked`).
*/

use {std::sync::OnceLock, winit::window::Icon};

/// The 256 px brand PNG, compiled in for the logo file start-up leaves for
/// the system's notifications. 256 pixels downsamples cleanly to any size
/// they ask for while staying only a few kilobytes.
pub const BRAND_PNG: &[u8] =
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../icons/linux_hicolor/256x256/apps/snapflare.png"));

/// Decoded once, since a normal session opens several windows and each
/// would otherwise decode the PNG again.
static DECODED: OnceLock<Option<Icon>> = OnceLock::new();

/// The brand icon, or `None` if it could not be built. That should not
/// happen with a compiled-in PNG, and it is not an error worth surfacing: a
/// window without an icon works fine and the OS shows its generic one.
pub fn shared() -> Option<Icon> {
    DECODED.get_or_init(decode).clone()
}

/// The 64 px icon's pixels are built into the binary, so this is one copy
/// and no decode.
fn decode() -> Option<Icon> {
    let icon = &crate::baked::WINDOW_ICON;
    Icon::from_rgba(icon.px.to_vec(), icon.w, icon.h).ok()
}
