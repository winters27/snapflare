#![cfg_attr(test, allow(clippy::disallowed_methods, clippy::disallowed_types, clippy::disallowed_macros,
                        reason = "TESTS: the test build only; the library build is linted in full"))]
//! Snapflare's tray app: the tray icon, the hotkeys, the capture window and
//! the dialogs, all driven by `run`.
//!
//! The `snapflare` binary decides whether its process gets to be the running
//! copy and settles the settings before it calls `run`. The modules it calls
//! during start-up are public; everything else stays inside this crate.

mod backdrop;
mod baked;
mod brand_icon;
mod brand_scan;
mod chrome;
#[cfg(target_os = "windows")]
mod click_rings;
mod convert_image_form;
mod countdown_overlay;
mod convert_video_form;
mod dialog;
mod editor;
mod file_dialog;
mod firstrun_form;
mod firstrun_motion;
#[cfg(target_os = "windows")]
mod foreground;
mod icons;
mod look;
mod page_map;
mod painter;
mod pick;
mod pin;
mod probe;
mod recent;
mod rebind;
mod recording_indicator;
mod resources;
mod reveal;
mod schedule;
mod scroll;
mod scroll_hud;
mod scroll_probe;
mod settings_form;
mod system_shortcuts;
mod toast;
#[cfg(target_os = "windows")]
mod toast_identity;
mod allowlisted;
mod tray;
mod tray_loop;
mod tray_menu;
mod update_check;
mod wake;
mod window_shape;

/// The version the windows draw. The test build draws a fixed one, so a new
/// release number never changes the golden pictures.
pub(crate) const SHOWN_VERSION: &str = if cfg!(test) { "1.7.1" } else { env!("CARGO_PKG_VERSION") };

pub use brand_icon::BRAND_PNG;
pub use editor::compose_overlay_groups;
pub use tray_loop::{run, Boot, EndRoute, Ended, EndedSession, EndedUpdate};
#[cfg(feature = "soak")]
pub use tray_loop::SoakPlan;
pub use wake::{install_log_hook, start_listed, AppSpawn, ThreadEntry, Workers, APP_SPAWN, NOT_BLOCKING};
