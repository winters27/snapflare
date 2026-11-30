#![cfg_attr(test, allow(clippy::disallowed_methods, clippy::disallowed_types, clippy::disallowed_macros,
                        reason = "TESTS: the test build only; the library build is linted in full"))]
//! The parts of Snapflare that have to talk to the operating system.
//!
//! Grabbing the screen, owning a global hotkey, sitting in the tray, putting
//! things on the clipboard and driving a screen recorder all work differently
//! on Windows, macOS, X11 and Wayland. Each module here gives the app one
//! small, OS-neutral API for one of those jobs and keeps the per-OS crates and
//! system calls out of sight.

// Screens, windows and the pointer.
pub mod capture;
/// Wayland only: asks the desktop's screenshot portal for the screen when
/// `xcap` can't list the monitors itself.
#[cfg(target_os = "linux")]
pub mod capture_portal;
/// Whether the mouse pointer can be drawn into a capture here.
pub mod cursor;
/// The windows on screen when a capture starts, for the hover highlight.
pub mod windows_list;
/// Which monitor a one-monitor recording reads.
pub mod window_walk;

// Keys and clipboard.
pub mod hotkey;
/// Wayland only: the GlobalShortcuts portal, which `hotkey::HotkeyManager`
/// switches to because a Wayland client can't grab keys.
#[cfg(target_os = "linux")]
pub mod hotkey_portal;
/// Windows only: the loop's handle on the signals thread, which holds the
/// hotkeys, raw keyboard input, the daily update timer and the system's
/// broadcasts.
#[cfg(target_os = "windows")]
pub mod signals_api;
/// Whether a picture of ours on the clipboard is owed a release.
pub mod clipboard;

// What a recording is asked for, and the process around it.
pub mod recorder;
/// The recording session's link to the loop.
pub mod record_link;
pub mod session;

/// Waking the event loop, and the one place a thread starts.
pub mod wake;
/// The monotonic clock a recording's processes share.
pub mod time;
/// The panic hook, the crash file and the process's bounded end.
pub mod panic;
/// Stopping a job the loop started.
pub mod child_api;
/// What each of the loop's jobs is asked, and where it answers.
pub mod jobs;
/// What the loop sends the opt-in resource probe.
pub mod probe_api;

pub use capture::{Captured, MonitorFrame};
pub use hotkey::HotkeyBackend;
#[cfg(not(target_os = "windows"))]
pub use hotkey::HotkeyManager;
pub use session::is_wayland;

/// Every failure this crate reports. The text inside each variant is written
/// for the person using the app, so callers can show it as it is.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Reading the screen didn't work.
    #[error("couldn't capture the screen: {0}")]
    Capture(String),

    /// A global shortcut couldn't be set up, or the system refused it.
    #[error("shortcut problem: {0}")]
    Hotkey(String),

    /// The clipboard wouldn't take or give data.
    #[error("clipboard problem: {0}")]
    Clipboard(String),

    /// The tray icon or its menu couldn't be built or changed.
    #[error("tray icon problem: {0}")]
    Tray(String),

    /// Starting, watching or stopping a screen recording went wrong.
    #[error("recording problem: {0}")]
    Recording(String),

    /// A file or pipe operation failed.
    #[error("file or pipe failure: {0}")]
    Io(#[from] std::io::Error),
}

/// This crate's result type.
pub type Result<T> = std::result::Result<T, Error>;
