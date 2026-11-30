#![cfg_attr(test, allow(clippy::disallowed_methods, clippy::disallowed_types, clippy::disallowed_macros,
                        reason = "TESTS: the test build only; the library build is linted in full"))]
//! The part of Snapflare that needs no window system.
//!
//! Everything here is plain data and logic: the drawing tools and the marks
//! they make, editing and undo, settings and where they live on disk,
//! geometry for monitors and capture regions, colours and themes, and the
//! wording of user-facing messages. Keeping it free of any OS or GUI crate
//! means it builds and tests the same way on every platform.

// Marks on a picture, and editing them.
pub mod annotation;
pub mod edit;
pub mod freehand;
pub mod history;
pub mod mark;
pub mod step;
pub mod text;
/// The glyph caches' least-recently-used map.
pub mod lru;
pub mod tool;

// Names, folders, and moving in from Frame Fang.
pub mod brand;
pub mod migrate;

// Settings, saved state and files on disk.
pub mod app_state;
pub mod file_name;
pub mod frame;
pub mod settings;
pub mod settings_store;

// Keyboard shortcuts, and other tools that want the same key.
pub mod hotkeys;
pub mod rivals;
pub mod shortcut;

// What reading a picture's text or QR codes found.
pub mod read;

// Screens, regions and the capture state machine.
pub mod dpi;
pub mod region;
pub mod state;
pub mod virtual_desktop;

// Look, install channel and messages.
pub mod color;
pub mod geist_tables;
pub mod pixels;
pub mod failure;
pub mod install_channel;
pub mod theme;

// What worker bodies and the pool that starts them share.
pub mod record;

// The log ring every thread pushes into, written out by one worker.
pub mod log;

// A run's name, and what a later launch and the running copy say.
pub mod run;

// The one lock the event loop may wait on.
pub mod sync;

// The frozen screen's dimming, the overlay's and the screen read's.
pub mod dim;

// A capture's opening, step by step, for the frame log.
pub mod stages;

// Monotonic time in nanoseconds, shared by a recording's processes.
pub mod time;

pub use crate::{
    annotation::{Annotation, AnnotationKind, ColorPalette, Palettes},
    color::Rgba,
    dpi::{DisplayMap, GrabRegion, LogicalRect, MonitorGeometry, MonitorPlacement, PhysicalRect},
    history::{EditOp, History},
    hotkeys::HotkeyAction,
    install_channel::{detect_action, HostOs, InstallChannel, InstallProbe, UpdateAction},
    region::{CaptureRect, DesktopBounds},
    settings::{AppSettings, Hotkey, Modifiers},
    shortcut::portal_trigger,
    state::{Edge, State},
    text::{PlacedGlyph, TextBlock, TextRect},
    theme::{ThemeColors, ThemeName},
    tool::Tool,
    virtual_desktop::{DesktopGeometry, MonitorRect},
};
