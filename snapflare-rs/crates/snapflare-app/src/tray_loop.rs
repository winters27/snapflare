//! Snapflare's life in the system tray.
//!
//! `run` gets everything ready that does not need the event loop (the
//! settings, the global shortcuts), then hands control to winit. From then
//! on `app::TrayApp` owns the tray icon, the windows and the recorder. The
//! tray and hotkey libraries deliver their events on channels that need the
//! main thread's event loop to keep turning, so the app polls them on a
//! steady tick rather than blocking on them.
//!
//! The helpers that do not need the app's state live beside it:
//! `desktop` (notifications, opening links, Windows shell popups), `files`
//! (where captures and recordings go), `gif_jobs`, `media` (ffmpeg) and
//! `menu` (tray wording, hotkey registration, sound names).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use chrono::Local;
use snapflare_core::hotkeys::HotkeyAction;
use snapflare_core::log;
use snapflare_core::region::{
    indicator_placement, record_rect_from_selection, CaptureRect, DesktopBounds,
};
use snapflare_core::AppSettings;
use snapflare_platform::jobs::{FolderSettings, Folders, Launch, OnFail};
#[cfg(not(target_os = "windows"))]
use snapflare_platform::hotkey::HotkeyManager;
#[cfg(target_os = "windows")]
use snapflare_platform::signals_api::{Signals, SignalsCmd, SignalsEvent};

use crate::tray::{Tray, TrayEvent};

use crate::convert_image_form::{ConvertImageOutcome, ConvertImageView};
use crate::convert_video_form::{ConvertVideoOutcome, ConvertVideoView};
use crate::editor::{ChosenRegion, Overlay, OverlayOutcome, VideoCommit};
use crate::firstrun_form::FirstRunView;
use crate::pin::PinView;
use crate::recording_indicator::RecordingIndicator;
use crate::settings_form::{SettingsOutcome, SettingsView};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::window::WindowId;

mod desktop;
mod files;
mod gif_jobs;
mod menu;

use self::desktop::*;
use self::files::*;
use self::gif_jobs::{BurnRunning, GifPlan, GifRunning, RemuxRunning};
use self::menu::*;

mod app;

use self::app::{Startup, TrayApp};

pub(crate) use self::desktop::notify;

/// What `main` settled before the tray starts.
pub struct Boot {
    pub settings: AppSettings,
    /// The settings file could not be read; said once.
    pub settings_error: Option<String>,
    /// Where this session's files are (`migrate::resolve`).
    pub paths: snapflare_core::brand::Paths,
    /// Frame Fang's config folder while we hold its lock.
    pub old_config: Option<PathBuf>,
    /// Wakes the loop; made first thing at start-up, so anything started
    /// before the loop can already wake it.
    pub waker: snapflare_platform::wake::Waker,
    /// The worker functions behind the loop's jobs.
    pub workers: crate::wake::Workers,
    /// Where screenshots and recordings go, resolved at start-up for these
    /// settings; `Probe` jobs keep it current from then on.
    pub folders: Folders,
    /// How this copy was installed and what the updater may do about it,
    /// read once at start-up.
    pub install: (snapflare_core::install_channel::InstallChannel, snapflare_core::install_channel::UpdateAction),
    /// The identity Windows toasts go out under, chosen and registered at
    /// start-up.
    pub toast_id: &'static str,
    /// What `state.json` held at start-up.
    pub app_state: snapflare_core::app_state::AppState,
    /// The settings file's stamp as start-up read it, so the first look at
    /// it knows the version the settings came from.
    pub settings_stamp: Option<snapflare_core::settings_store::Stamp>,
    /// What start-up read about Windows' own Print Screen shortcut.
    pub system_shortcuts: snapflare_platform::jobs::SystemShortcutFacts,
    /// The `recent` thread's command sender and replies. The thread ends
    /// once the app, holding the sender, is gone.
    pub recent: (std::sync::mpsc::Sender<snapflare_platform::jobs::RecentCmd>,
                 snapflare_platform::wake::WakingReceiver<snapflare_platform::jobs::RecentReply>),
    /// What this launch opens once the loop runs: Settings for
    /// `--settings`, a capture asked of a running copy that ended first.
    pub request: Option<snapflare_core::run::RequestKind>,
    /// The `probe-write` thread's sender while the resource probe is on.
    pub probe: Option<std::sync::mpsc::Sender<snapflare_platform::probe_api::ProbeMsg>>,
    /// The soak build's drive: what the run does.
    #[cfg(feature = "soak")]
    pub soak: Option<SoakPlan>,
    /// The signals thread's handle and its events, or `None` when it didn't
    /// start. The thread ends once the app, holding the handle, is gone.
    #[cfg(target_os = "windows")]
    pub signals: Option<(Signals, snapflare_platform::wake::WakingReceiver<SignalsEvent>)>,
}

/// What a soak build's run does (`snapflare cycles`, `snapflare soak <n>`).
#[cfg(feature = "soak")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SoakPlan {
    /// 20 open and close cycles of Settings, Welcome, the tray menu and
    /// the editor.
    Cycles,
    /// This many last-region captures, each with the editor's copy and
    /// close.
    Soak(u32),
}

/// What the binary still does once the loop has ended.
pub struct Ended {
    /// The settings changes not yet confirmed on disk, to write before the
    /// process ends.
    pub unsaved: Option<snapflare_core::settings_store::Patch>,
    /// A prepared update Quit did not use.
    pub update: Option<EndedUpdate>,
    /// A recording still going when the loop ended.
    pub session: Option<EndedSession>,
    /// How the loop ended, which bounds what the binary still waits for.
    pub route: EndRoute,
}

/// How the loop came to its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndRoute {
    /// Quit, after everything it waits for (or any other ordinary end).
    Quit,
    /// "Quit now": a recording still going is not waited for.
    QuitNow,
    /// Windows is ending the session: what is left is done by `by`.
    SessionEnd { by: Instant },
    /// A panic unwound out of the loop: the process ends with 101 once the
    /// flush has run.
    Panicked,
}

/// A recording session still going when the loop ended: its updates, its
/// link once its first update brought it, and the commands asked before
/// that, to send then. Its last update says the file is finished.
pub struct EndedSession {
    pub rx: snapflare_platform::wake::WakingReceiver<snapflare_platform::record_link::RecUpdate>,
    pub link: Option<snapflare_platform::record_link::SessionLink>,
    pub pending: Vec<snapflare_core::record::contract::SessionCmd>,
}

/// A prepared update at Quit: taken away, or, when the running build is
/// stranded aside (`stranded`), put in, or the running build put back, with
/// `state` written to `state_path` recording the attempt for `tag` so the
/// next start says the update didn't install.
pub struct EndedUpdate {
    pub handoff: snapflare_platform::jobs::Handoff,
    pub stranded: bool,
    pub tag: String,
    pub state: snapflare_core::app_state::AppState,
    pub state_path: PathBuf,
}

/// Runs the tray app until it quits, and gives back what the binary still
/// does before the process ends. A panic that unwinds out of the loop is
/// caught here and said in `Ended::route`; only an event loop that never
/// started is an error.
pub fn run(boot: Boot) -> Result<Ended> {
    let Boot {
        settings, settings_error, paths, old_config, waker, workers, folders, install, app_state, settings_stamp,
        system_shortcuts, recent, toast_id, request, probe,
        #[cfg(feature = "soak")]
        soak,
        #[cfg(target_os = "windows")]
        signals,
    } = boot;
    #[cfg(feature = "soak")]
    if let Some(tx) = &probe { crate::probe::set_lines(tx.clone()); }
    crate::system_shortcuts::set_facts(system_shortcuts);
    #[cfg(target_os = "windows")]
    crate::toast_identity::set(toast_id);
    #[cfg(not(target_os = "windows"))]
    let _ = toast_id;
    // Decided by `migrate::resolve` before anything could save: neither
    // Snapflare's settings nor Frame Fang's were there.
    let first_run = paths.first_run;

    // The loop's jobs can start from here on; their wakes wait for the
    // loop's first drain.
    crate::wake::install_pool(&waker);
    crate::wake::install_loop_jobs(workers, &waker);
    let (launch_failed_tx, launch_failed) = snapflare_platform::wake::waking_channel(&waker);
    install_launcher(workers.launch, launch_failed_tx);

    crate::look::apply(&settings);
    if let Some(e) = &settings_error {
        log!("{e}");
        notify("Snapflare: settings file had a mistake", e, true);
    }

    // A Wayland session stays one until the person logs out, so this is
    // asked once and passed along; both the start-up notice and the tray's
    // Capture row depend on it.
    let wayland = snapflare_platform::session::is_wayland();

    #[cfg(not(target_os = "windows"))]
    let (hotkeys, hotkey_error) = start_hotkeys(&settings);
    // Another screenshot tool on Print Screen: said once at start-up, unless
    // the shortcut already failed for a reason of its own.
    #[cfg(not(target_os = "windows"))]
    let rival_notice = hotkey_error.is_none()
        .then(|| crate::system_shortcuts::print_screen_rival_advice(&settings.hotkey(), folders.rival))
        .flatten();
    // Presses come either from a key grab or from the desktop's
    // global-shortcuts portal. Only through the portal can the desktop pick
    // a different key than the one asked for, which the wording must allow.
    #[cfg(not(target_os = "windows"))]
    let portal_hotkey = hotkeys.as_ref().is_some_and(|hk| hk.backend().is_portal());
    #[cfg(not(target_os = "windows"))]
    log_how_to_capture(&settings, hotkey_error.is_some(), portal_hotkey);
    // On Windows the signals thread answers the first bindings once the
    // loop runs (`hotkeys_answered`), which fills these then.
    #[cfg(target_os = "windows")]
    let (hotkey_error, rival_notice, portal_hotkey) = match &signals {
        Some(_) => (None, None, false),
        None => {
            log_how_to_capture(&settings, true, false);
            (Some("Snapflare's hotkey thread didn't start; capture from the tray menu.".to_owned()), None, false)
        }
    };
    #[cfg(target_os = "windows")]
    let (signals, signal_events) = signals.unzip();

    let event_loop = EventLoop::new().map_err(|e| anyhow!("event loop: {e}"))?;
    // winit has just claimed the keyboard's raw input, which the signals
    // thread claimed as it started: it takes it back, or no shortcut could
    // be changed (Brandon 2026-11-29).
    #[cfg(target_os = "windows")]
    if let Some(s) = &signals { s.send(snapflare_platform::signals_api::SignalsCmd::ClaimRawKeys); }
    // From here a wake reaches the loop as an empty user event. The loop
    // starts waiting for events (winit's default); from then on each wake's
    // last word on its wait is `about_to_wait`'s.
    let proxy = event_loop.create_proxy();
    waker.set_proxy(Box::new(move || proxy.send_event(()).is_ok()));

    let listed_deaths = crate::wake::listed_deaths(&waker);
    let mut app = TrayApp::new(Startup {
        settings,
        #[cfg(not(target_os = "windows"))]
        hotkeys,
        #[cfg(target_os = "windows")]
        signals,
        #[cfg(target_os = "windows")]
        signal_events,
        hotkey_error, rival_notice, portal_hotkey, wayland, first_run, paths, old_config,
        waker, listed_deaths, workers, launch_failed, folders, install, app_state, settings_stamp,
        recent: crate::recent::Recent::new(recent.0, recent.1),
        request,
        probe,
        #[cfg(feature = "soak")]
        soak,
    });
    // The bindings and the daily check's timer go to the signals thread.
    #[cfg(target_os = "windows")]
    {
        app.register_hotkeys();
        app.arm_update_timer();
    }
    // The recordings a dead run left are finished first thing, and the
    // encoder probe reads its cache (and proves what changed).
    app.start_remux();
    app.push_rec_probe();
    Ok(app.run_guarded(|app| event_loop.run_app(app).map_err(|e| e.to_string())))
}

/// Sets up the global shortcuts, and says why the capture shortcut won't
/// work if it won't.
///
/// None of this stops the app: without shortcuts the tray menu still
/// captures, and the problem can be fixed and the shortcut set again from
/// Settings. The reason is kept rather than only logged, because on
/// Wayland a dead shortcut is the likeliest thing to go wrong and a tray
/// app's stderr is read by nobody; `ensure_tray` shows it once.
#[cfg(not(target_os = "windows"))]
fn start_hotkeys(settings: &AppSettings) -> (Option<HotkeyManager>, Option<String>) {
    let mut hk = match HotkeyManager::new() {
        Ok(hk) => hk,
        Err(e) => {
            log!("Global shortcuts unavailable ({e}); capture from the tray menu.");
            return (None, Some(e.to_string()));
        }
    };
    let refused = apply_hotkeys(&mut hk, settings);
    (Some(hk), start_problem(settings, refused))
}

/// Why the capture shortcut won't work, from the first registration's
/// refusals.
fn start_problem(settings: &AppSettings, refused: Vec<(HotkeyAction, snapflare_platform::Error)>) -> Option<String> {
    // Only the main capture shortcut is worth a notice. The optional ones
    // start unbound, and one the desktop already owns costs only that
    // shortcut (`apply_hotkeys` logs it).
    let mut problem = refused.into_iter()
        .filter(|(action, _)| *action == HotkeyAction::Capture)
        .map(|(_, e)| e.to_string())
        .last();
    // Registering succeeds even when the system grabs the key first, so
    // this check is the only way to learn its presses will never come.
    if problem.is_none() && crate::system_shortcuts::system_takes(&settings.hotkey()) {
        problem = Some(format!(
            "Windows is using Print Screen for its own capture. In Settings > {}, \
             turn off \u{201C}{}\u{201D}. Snapflare's Settings has a button that opens it.",
            crate::system_shortcuts::windows_page_path(),
            crate::system_shortcuts::switch_name()));
    }
    problem
}

/// One line in the log saying how to take a capture now that the app is up.
fn log_how_to_capture(settings: &AppSettings, shortcut_broken: bool, portal_hotkey: bool) {
    let key = settings.hotkey().describe();
    if shortcut_broken {
        log!("Snapflare is running. Its capture shortcut isn't available, so capture from the tray menu.");
    } else if portal_hotkey {
        log!("Snapflare is running. This is a Wayland session, so {key} was asked of the desktop's \
              global-shortcuts portal; the desktop has the final say on the key and lists it in its \
              keyboard settings.");
    } else {
        log!("Snapflare is running. Press {key} or use the tray menu to capture.");
    }
}
