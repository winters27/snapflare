//! The Settings window (board: Main, 2026-11-20): a 960 px window with a
//! sidebar of pages (General, Capture, Recording, Files, Shortcuts, Updates,
//! About) drawn in the look.
//!
//! - `layout`: where everything goes, pure and measured;
//! - `view`: the window, its state, input and what it tells the tray;
//! - `paint`: drawing a frame from the state;
//! - `updates`: what the Updates page says in each state;
//! - `keys`: winit keys to the Win32 numbers `settings.json` stores.

pub(crate) mod keys;
pub(crate) mod layout;
pub(crate) mod paint;
pub(crate) mod updates;
mod view;

pub(crate) use self::layout::{HeldPick, Page};
pub(crate) use self::view::{files_words, short_key};
// The capture window's held keys off Windows.
#[cfg_attr(windows, allow(unused_imports))]
pub(crate) use self::keys::vk_of;
pub use self::view::{KeptRow, RecordingShown, SettingsOutcome, SettingsView};

#[cfg(test)]
mod renders;
