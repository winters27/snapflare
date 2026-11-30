#![allow(clippy::disallowed_methods, clippy::disallowed_types, clippy::disallowed_macros,
         reason = "WORKERS: blocking drivers, run only through a WorkerToken or by the composition root")]
//! Every job that may block: each module's entry function takes a
//! `WorkerToken`, which exists only on a worker thread, and answers through
//! the `WakingSender` in its request. The app cannot depend on this crate;
//! the `snapflare` binary hands these entry functions to it as `Entry`s.

/// Replacing a file so nobody ever sees it half written.
pub mod atomic_file;
/// Starting Snapflare at sign-in.
pub mod autostart;
/// Keeping the recorder process from outliving Snapflare.
pub mod child_guard;
/// Our own child processes, in the app's kill-on-close job.
pub mod children;
/// The pipe owner of a request-reply child mode.
mod child_pipe;
/// Reading the screen.
pub mod capture;
/// The clipboard: pictures, text and the release of a replaced picture.
pub mod clipboard;
/// The picture and video converters.
pub mod convert;
/// Every clipboard write and release, in the order asked.
pub mod copy;
/// The mouse pointer drawn into a capture.
pub mod cursor;
/// File dialogs and message boxes, in the `--file-dialog` child on Windows.
pub mod dialog;
/// Settings, state and small file writes, in the order asked.
pub mod files;
/// The border or shadow Settings add to a saved or copied picture.
pub mod frame;
/// The bundled FFmpeg's check, and running it.
pub mod ffmpeg;
/// Video to GIF, and FFmpeg runs that can be stopped.
pub mod gif;
/// A GIF recording made into its GIF, or kept as an MP4.
pub mod gif_work;
/// The screen read for a capture, with the windows on it.
pub mod grab;
/// Held copies: their release, and the person's picks on them (Windows).
#[cfg(target_os = "windows")]
pub mod held;
/// How a job's body starts its helper threads.
pub mod helpers;
/// One running copy, and later launches' requests to it.
pub mod instance;
/// Notifications and shell opens.
pub mod launch;
/// What earlier runs left behind, tidied at start-up.
pub mod leftovers;
/// Writes the log ring's lines to stderr.
pub mod log_write;
/// Text recognition, through the OCR engine the OS already has.
pub mod ocr;
/// Where screenshots and recordings go.
pub mod probe;
/// The running programs, to spot another tool that wants Print Screen.
pub mod processes;
/// Text, QR codes and words read off a picture.
pub mod read;
/// The tray's recent captures, kept on disk by the `recent` thread.
pub mod recent;
/// The opt-in resource probe's `probe-write` thread (Windows).
#[cfg(target_os = "windows")]
pub mod resource_probe;
/// Screen recording, by driving FFmpeg (or `screencapture` on macOS).
pub mod recorder;
/// Recording's sound pump child and the session's side of it.
pub mod record;
/// One recording's session: its worker owns the recorder.
pub mod rec_session;
/// Scrolling capture: following a page as it is scrolled.
pub mod scroll;
/// Which part of a window scrolls, for SCROLL mode's highlight.
pub mod scroll_parts;
/// Finished pictures written to disk.
pub mod save;
/// `settings.json` and `state.json` on disk.
pub mod settings_file;
/// The soak build's clipboard save, fixed grab and wake hold (never
/// shipped).
#[cfg(all(target_os = "windows", feature = "soak"))]
pub mod soak;
/// The signals thread: hotkeys, raw keys, the update timer, the system's
/// broadcasts, the request channel and the settings.json watch (Windows).
#[cfg(target_os = "windows")]
pub mod signals;
/// The machine-local state folder (Windows).
#[cfg(target_os = "windows")]
pub mod state;
/// The stitcher joining a scrolling capture's frames.
#[cfg(windows)]
mod screen_gdi;

mod stitch;
/// Windows' own Print Screen shortcut, as Windows describes it.
pub mod system_shortcuts;
/// The scrolling editor's page drawn small for its map.
pub mod thumb;
/// A saved file's toast: its XML, its links and the `--toast-action` child
/// a click starts (Windows).
#[cfg(target_os = "windows")]
pub mod toast_action;
/// The once-per-user notice about a hidden tray icon.
mod tray_promotion;
/// Updating Snapflare: the release check, the download and the swap.
pub mod update;
/// A recording opened for annotating, and the frames under its playhead.
pub mod video;
/// A job's FFmpeg in its own kill slot, under the 30 s no-I/O watchdog.
pub mod watched;
/// The windows on screen, frontmost first.
pub mod windows_list;
