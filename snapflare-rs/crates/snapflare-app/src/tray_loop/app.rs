//! The running app: one `TrayApp` owns everything Snapflare has open (the
//! tray icon, the hotkeys, the recorder, every window) and winit hands it
//! each event.
//!
//! Its methods live in the child modules by topic. They are children so
//! that they can reach the private fields declared here:
//! - `driver`: the tray icon, the pass each wake makes, the deadlines it
//!   arms and runs, and what the tray's rows do;
//! - `capture`: taking pictures and what becomes of them;
//! - `recording`: screen recording, GIFs and annotating clips;
//! - `prefs`: the Settings window and settings.json;
//! - `dialogs`: the welcome window and the converters;
//! - `updating`: update checks, the update run, listening for a key;
//! - `events`: winit's `ApplicationHandler`, routing window events, and
//!   each wake's drain;
//! - `quitting`: Quit's loop states, "Quit now" and the session's end.

use super::*;
use snapflare_core::app_state::AppState;
use snapflare_core::settings_store::Stamp;
use snapflare_core::virtual_desktop::{DesktopGeometry, MonitorRect};
use snapflare_platform::recorder::RecordingOptions;

mod capture;
mod dialogs;
mod driver;
mod events;
mod attention;
mod held;
mod prefs;
mod quitting;
mod recording;
#[cfg(feature = "soak")]
mod soak;
pub(crate) mod updating;

/// How long after start-up a capture request from a second launch is
/// ignored. Long enough to cover a login that starts Snapflare twice (two
/// autostart entries, a launcher that retries); short enough that running
/// it again on purpose, soon after the tray icon appears, still captures.
#[cfg(target_os = "windows")]
const STARTUP_CAPTURE_GRACE: Duration = Duration::from_secs(10);

/// How long after Welcome closes a second launch is still taken as part of
/// it, not as a wish for a capture.
const WELCOME_CAPTURE_GRACE: Duration = Duration::from_secs(2);

/// Whether a second launch is Welcome's (it is up, or closed `since` ago)
/// and starts no capture.
fn welcome_takes_launch(up: bool, since_closed: Option<Duration>) -> bool {
    up || since_closed.is_some_and(|t| t < WELCOME_CAPTURE_GRACE)
}

/// Windows: how long a capture started from the tray menu waits before the
/// screen is frozen. The menu itself is our own window, gone as soon as it
/// is clicked and never in a capture, so this is only for the hidden-icons
/// flyout to finish closing. (The old native menu's fade took 700 ms.)
#[cfg(target_os = "windows")]
const TRAY_MENU_SETTLE: Duration = Duration::from_millis(200);

/// Elsewhere: how long the tray menu takes to fade out.
#[cfg(not(target_os = "windows"))]
const TRAY_MENU_SETTLE: Duration = Duration::from_millis(250);

/// Closes the hidden-icons flyout (Windows) and gives how long the grab
/// waits for the tray menu to leave the screen, so a capture started from
/// it does not catch it.
fn settle_tray_menu() -> Duration {
    #[cfg(target_os = "windows")]
    dismiss_tray_flyouts();
    TRAY_MENU_SETTLE
}

/// What `run` learned before the event loop existed.
pub(super) struct Startup {
    pub(super) settings: AppSettings,
    #[cfg(not(target_os = "windows"))]
    pub(super) hotkeys: Option<HotkeyManager>,
    #[cfg(target_os = "windows")]
    pub(super) signals: Option<Signals>,
    #[cfg(target_os = "windows")]
    pub(super) signal_events: Option<snapflare_platform::wake::WakingReceiver<SignalsEvent>>,
    pub(super) hotkey_error: Option<String>,
    /// Another screenshot tool that wants Print Screen is running.
    pub(super) rival_notice: Option<String>,
    pub(super) portal_hotkey: bool,
    pub(super) wayland: bool,
    pub(super) first_run: bool,
    /// Where this session's settings, state and recent captures live.
    pub(super) paths: snapflare_core::brand::Paths,
    /// Frame Fang's config folder, while we hold its lock (its launches
    /// leave their requests there).
    pub(super) old_config: Option<PathBuf>,
    pub(super) waker: snapflare_platform::wake::Waker,
    /// Where a long-lived thread's death is reported.
    pub(super) listed_deaths: Option<snapflare_platform::wake::WakingReceiver<crate::wake::ListedDied>>,
    pub(super) workers: crate::wake::Workers,
    /// Where a failed launch answers.
    pub(super) launch_failed: snapflare_platform::wake::WakingReceiver<snapflare_platform::jobs::LaunchFailed>,
    pub(super) folders: Folders,
    pub(super) install: (snapflare_core::install_channel::InstallChannel, snapflare_core::install_channel::UpdateAction),
    /// What `state.json` held at start-up.
    pub(super) app_state: AppState,
    /// The settings file's stamp as start-up read it.
    pub(super) settings_stamp: Option<Stamp>,
    /// The loop's end of the `recent` thread.
    pub(super) recent: crate::recent::Recent,
    /// What this launch opens at the loop's first callback.
    pub(super) request: Option<snapflare_core::run::RequestKind>,
    /// The `probe-write` thread's sender while the resource probe is on.
    pub(super) probe: Option<std::sync::mpsc::Sender<snapflare_platform::probe_api::ProbeMsg>>,
    #[cfg(feature = "soak")]
    pub(super) soak: Option<super::SoakPlan>,
}

pub(super) struct TrayApp {
    // What the app runs with.
    settings: AppSettings,
    /// Where settings.json, state.json and recent captures are for this
    /// whole session; every write goes through these.
    paths: snapflare_core::brand::Paths,
    /// Frame Fang's config folder while we hold its lock.
    old_config: Option<PathBuf>,
    /// What this launch opens at the loop's first callback (`--settings`,
    /// or a capture asked of a running copy that ended before it answered).
    open_first: Option<snapflare_core::run::RequestKind>,
    /// What Snapflare remembers on its own in `state.json` (the last
    /// region picked).
    app_state: AppState,
    #[cfg(not(target_os = "windows"))]
    hotkeys: Option<HotkeyManager>,
    /// The signals thread: the hotkeys, raw keys, Esc while a capture
    /// window is behind another, the daily check's timer and the system's
    /// notices.
    #[cfg(target_os = "windows")]
    signals: Option<Signals>,
    #[cfg(target_os = "windows")]
    signal_events: Option<snapflare_platform::wake::WakingReceiver<SignalsEvent>>,
    /// The first bindings' answer came, so later ones are rebinds.
    #[cfg(target_os = "windows")]
    hotkeys_started: bool,
    /// Esc is held as a hotkey: for a capture window behind another, or a
    /// countdown.
    #[cfg(target_os = "windows")]
    esc_held: bool,
    /// Hears the foreground change while the tray menu or a full-screen
    /// capture window is open.
    #[cfg(target_os = "windows")]
    foreground_hook: Option<crate::foreground::ForegroundHook>,
    /// Why the capture shortcut can't work, if it can't; shown once by
    /// `ensure_tray` and then cleared, so a shortcut that never fires is
    /// not left unexplained.
    hotkey_error: Option<String>,
    /// Another screenshot tool wants Print Screen too; said once, with
    /// `hotkey_error`, and then cleared.
    rival_notice: Option<String>,
    /// Presses arrive from the desktop's global-shortcuts portal, not a
    /// key grab. The desktop then has the last word on the binding, which
    /// the tray's Capture row has to admit.
    portal_hotkey: bool,
    /// A Wayland session: captures and recordings go through
    /// xdg-desktop-portal instead of X11.
    wayland: bool,
    /// The recording session, from the press to its last word.
    rec: Option<recording::RecordingSession>,
    /// The last session's number.
    next_session: u64,
    started_at: Instant,
    /// Where the app is in quitting.
    closing: quitting::Closing,
    /// Quitting is over: the loop ends at the wake's end.
    exit_now: bool,
    /// How the loop ends, for what the binary still waits for.
    end_route: super::EndRoute,
    /// When the loop next wakes on its own, and why.
    schedule: crate::schedule::Schedule,
    /// The one countdown, a delayed capture's or a recording's, while one
    /// runs.
    countdown: Option<crate::schedule::Countdown>,
    /// Its overlay, and whether this countdown already tried to open it (a
    /// refused window is not asked for again every wake).
    count_overlay: Option<crate::countdown_overlay::CountdownOverlay>,
    count_overlay_tried: bool,
    /// When the process caches are trimmed: Background's settle, and any
    /// trim a busy owner left pending.
    trims: crate::resources::Trims,
    /// Wakes the loop from other threads; each drain starts by clearing it.
    waker: snapflare_platform::wake::Waker,
    listed_deaths: Option<snapflare_platform::wake::WakingReceiver<crate::wake::ListedDied>>,
    /// The worker functions the loop's jobs run.
    workers: crate::wake::Workers,
    launch_failed: snapflare_platform::wake::WakingReceiver<snapflare_platform::jobs::LaunchFailed>,
    /// Where screenshots and recordings go, as the last `Probe` found; the
    /// loop reads this instead of the disk.
    folders: Folders,
    folders_tx: snapflare_platform::wake::WakingSender<snapflare_platform::jobs::FoldersAnswer>,
    folders_rx: snapflare_platform::wake::WakingReceiver<snapflare_platform::jobs::FoldersAnswer>,
    /// How this copy was installed and what the updater may do about it,
    /// read by start-up so the loop never reads the disk for it.
    install: (snapflare_core::install_channel::InstallChannel, snapflare_core::install_channel::UpdateAction),

    // The tray icon and its menu.
    /// Made by `ensure_tray` on the loop's first pass rather than in `run`.
    /// When making it failed this stays `None`, the About window stands in
    /// for it, and closing that window quits.
    tray: Option<Tray>,
    /// `ensure_tray` has run, which tells "not made yet" from "failed".
    tray_built: bool,
    /// The app's own tray menu (Windows), while it is open.
    tray_menu: Option<crate::tray_menu::TrayMenu>,
    /// When that menu last closed: a click on the icon just after is the
    /// click that closed it, and must not open it again.
    tray_menu_closed: Option<Instant>,
    /// Where the tray icon was last clicked. A copy made from the RECENT
    /// list shows its pill there.
    tray_click_at: Option<(i32, i32)>,

    // settings.json, read and written by `Files` jobs. `settings` above is
    // the truth while the app runs; the file follows it.
    /// The file as it was last read or written; a hand edit is noticed by
    /// the signals thread's watch (elsewhere by a look every second).
    settings_stamp: Option<Stamp>,
    /// A write that failed on the disk, tried again: 1 s, doubling to 30 s.
    settings_retry: crate::schedule::Retry,
    /// A broken version of the file that has already been reported.
    settings_bad_reported: Option<Stamp>,
    /// Changes in use but not yet confirmed on disk.
    unsaved: prefs::Unsaved,
    /// The newest write found the file broken (a hand edit under way): the
    /// changes wait for a version that parses.
    settings_unparsable: bool,
    /// Writing the file keeps failing; said once until it works again, and
    /// tried again by `settings_retry`.
    settings_io_failing: bool,
    /// A look at the file is on its way.
    settings_looking: bool,
    /// The file changed again while that look was on its way: look once
    /// more when it answers.
    settings_look_again: bool,
    files_tx: snapflare_platform::wake::WakingSender<snapflare_platform::jobs::FilesAnswer>,
    files_rx: snapflare_platform::wake::WakingReceiver<snapflare_platform::jobs::FilesAnswer>,

    // Taking pictures.
    /// What the `Grab` on its way is for. One at a time: a capture asked
    /// for while one is read does nothing.
    grab: Option<capture::GrabFor>,
    grab_tx: snapflare_platform::wake::WakingSender<snapflare_platform::jobs::GrabAnswer>,
    grab_rx: snapflare_platform::wake::WakingReceiver<snapflare_platform::jobs::GrabAnswer>,
    /// The `Save` jobs on their way, by tag, and what each answer leads to.
    saves: std::collections::HashMap<u64, capture::SaveThen>,
    save_tx: snapflare_platform::wake::WakingSender<snapflare_platform::jobs::SaveAnswer>,
    save_rx: snapflare_platform::wake::WakingReceiver<snapflare_platform::jobs::SaveAnswer>,
    /// The `Copy` jobs on their way, by tag, and what each answer leads to.
    /// An answer settles every earlier tag too: those were replaced.
    copies: std::collections::BTreeMap<u64, capture::CopyThen>,
    copy_tx: snapflare_platform::wake::WakingSender<snapflare_platform::jobs::CopyAnswer>,
    copy_rx: snapflare_platform::wake::WakingReceiver<snapflare_platform::jobs::CopyAnswer>,
    /// A clipboard release whose open failed (another app had the
    /// clipboard), tried again: 20 ms, doubling to 60 s.
    clip_retry: crate::schedule::Retry,
    /// The last tag given to a save or a copy.
    last_tag: u64,
    /// The capture window or editor, while one is open.
    overlay: Option<Overlay>,
    /// The desktop the open capture window froze, in virtual-desktop
    /// pixels. A region picked in it for recording is kept inside it, so
    /// the recorder is never asked for pixels that were not on screen, and
    /// the REC panel is placed against it.
    overlay_desktop: Option<DesktopBounds>,
    /// The eyedropper's full-screen session, while the editor has one
    /// open; the color it picks goes back to `overlay`.
    color_pick: Option<Overlay>,
    /// Pictures pinned on top of everything, each in its own window.
    pinned: Vec<PinView>,
    /// The "Copied" pill left after a copy closed the capture window,
    /// until its fade ends.
    toast: Option<crate::toast::Toast>,
    /// Each capture (a freeze, a full-screen shot, a recent picture edited)
    /// is one session, and everything it outputs is one recent item.
    session_id: u64,
    /// The windows on screen when this session's capture froze.
    session_windows: Vec<snapflare_platform::windows_list::OnScreenWindow>,
    /// The app and title of the window under the picked region, for the
    /// `{app}` and `{title}` parts of file names.
    session_facts: Option<(String, String)>,
    /// The last 10 captures: the `recent` thread that keeps them and the
    /// list as it last reported it.
    recent: crate::recent::Recent,
    recent_list: std::sync::Arc<Vec<crate::recent::Entry>>,
    /// Text or QR codes being read off a picture, whether a TEXT or QR
    /// picker waits on it (and closes with the answer) rather than the
    /// editor, and whether the switch key flipped what a QR link does.
    /// Only the newest request, `read_gen`, counts.
    read_job: Option<capture::ReadPending>,
    read_gen: u64,
    /// A scrolling capture under way, and the frame shown around it.
    scroll: Option<crate::scroll::Session>,
    scroll_hud: Option<crate::scroll_hud::ScrollHud>,
    /// That scrolling capture was picked with the switch key held.
    scroll_flip: bool,

    // Recording.
    /// The REC panel with its STOP button, while recording.
    recording_view: Option<RecordingIndicator>,
    /// The sound sources the record picker's press asked for (the tray's
    /// Record or the record shortcut) and where it came from, used once
    /// the pick is confirmed. `None` for the capture window's own Record
    /// button, which records the tray's Sound.
    pending_record: Option<(RecordingOptions, snapflare_core::record::contract::StartRoute)>,
    /// A finished recording being turned into a GIF.
    gif_job: Option<GifRunning>,
    /// Annotation burns on their `Burn` jobs, until each answers.
    burns: Vec<BurnRunning>,
    /// `Remux` jobs until each answers: the start's recovery of recordings
    /// a dead run left, and the finish queue's closes of this run's.
    remux: Vec<RemuxRunning>,
    /// The encoder probe's channel and the newest `Summary` of its cache.
    rec_probe: recording::ProbeView,
    /// The microphone list's channel and its newest answer.
    rec_mics: recording::MicsView,
    /// The held copies a start told of, each waiting for the person's pick
    /// in Settings, and the picks' jobs on their way.
    held: Vec<snapflare_core::run::HeldNotice>,
    held_jobs: Vec<held::HeldRunning>,
    /// The recordings parked on the person and the copies kept until a
    /// restart, for the tray's attention group and Settings' held rows.
    attn: attention::Attention,
    /// The newest recording saved in this run, for "Annotate last
    /// recording"; before there is one, the newest file in the recordings
    /// folder is used.
    last_recording: Option<PathBuf>,
    /// While the editor is annotating a clip, that clip. The editor's
    /// `AcceptedVideo` is then drawn over this file instead of saved as a
    /// screenshot.
    video_annotate: Option<PathBuf>,
    /// The `VideoOpen` on its way for Annotate last recording.
    video_opening: Option<snapflare_platform::wake::WakingReceiver<snapflare_platform::jobs::VideoOpenAnswer>>,

    // Dialogs.
    /// The editor's Save As picker while it is up, with the picture it saves.
    save_as: Option<(crate::file_dialog::Asked, image::RgbaImage)>,
    settings_view: Option<SettingsView>,
    /// The global shortcuts are released because a key is being listened
    /// for.
    hotkeys_held_off: bool,
    /// Shortcuts that are bare typing keys are off: the editor is open.
    typing_keys_off: bool,
    /// Settings did not exist at start-up, so this is a first run; cleared
    /// once the welcome window has had its one chance.
    first_run: bool,
    /// The welcome window. Closing it only closes it; it never quits, not
    /// even when the tray is missing.
    firstrun_view: Option<FirstRunView>,
    /// When the welcome window was closed.
    welcome_closed: Option<Instant>,
    convert_image_view: Option<ConvertImageView>,
    convert_video_view: Option<ConvertVideoView>,
    /// Update checks and the update run.
    upd: updating::Updates,
    /// The prepared update Quit left for the binary.
    left_update: Option<updating::LeftUpdate>,
    /// Listening for a new shortcut or hold key.
    listen: updating::Listening,
    /// Shortcuts the system refused at the last registration.
    refused: Vec<HotkeyAction>,
    /// The modifiers held in the Settings and welcome windows, for a
    /// listening session.
    settings_mods: winit::keyboard::ModifiersState,
    welcome_mods: winit::keyboard::ModifiersState,
    /// The resource probe's samples, while it is on.
    probe: Option<crate::probe::Probe>,
    /// The soak build's driver, while a run goes.
    #[cfg(feature = "soak")]
    soak: Option<soak::Driver>,
}

impl TrayApp {
    pub(super) fn new(start: Startup) -> TrayApp {
        let now = Instant::now();
        let (folders_tx, folders_rx) = snapflare_platform::wake::waking_channel(&start.waker);
        let (files_tx, files_rx) = snapflare_platform::wake::waking_channel(&start.waker);
        let (grab_tx, grab_rx) = snapflare_platform::wake::waking_channel(&start.waker);
        let (save_tx, save_rx) = snapflare_platform::wake::waking_channel(&start.waker);
        let (copy_tx, copy_rx) = snapflare_platform::wake::waking_channel(&start.waker);
        let rec_probe = recording::ProbeView::new(&start.waker);
        let rec_mics = recording::MicsView::new(&start.waker);
        TrayApp {
            settings: start.settings,
            paths: start.paths,
            old_config: start.old_config,
            open_first: start.request,
            app_state: start.app_state,
            #[cfg(not(target_os = "windows"))]
            hotkeys: start.hotkeys,
            #[cfg(target_os = "windows")]
            signals: start.signals,
            #[cfg(target_os = "windows")]
            signal_events: start.signal_events,
            #[cfg(target_os = "windows")]
            hotkeys_started: false,
            #[cfg(target_os = "windows")]
            esc_held: false,
            #[cfg(target_os = "windows")]
            foreground_hook: None,
            hotkey_error: start.hotkey_error,
            rival_notice: start.rival_notice,
            portal_hotkey: start.portal_hotkey,
            wayland: start.wayland,
            rec: None,
            next_session: 0,
            started_at: now,
            closing: quitting::Closing::Running,
            exit_now: false,
            end_route: super::EndRoute::Quit,
            schedule: crate::schedule::Schedule::new(),
            countdown: None,
            count_overlay: None,
            count_overlay_tried: false,
            trims: crate::resources::Trims::new(),
            waker: start.waker,
            listed_deaths: start.listed_deaths,
            workers: start.workers,
            launch_failed: start.launch_failed,
            folders: start.folders,
            folders_tx,
            folders_rx,
            install: start.install,
            tray: None,
            tray_built: false,
            tray_menu: None,
            tray_menu_closed: None,
            tray_click_at: None,
            settings_stamp: start.settings_stamp,
            settings_retry: crate::schedule::Retry::new(Duration::from_secs(1), Duration::from_secs(30)),
            settings_bad_reported: None,
            unsaved: Default::default(),
            settings_unparsable: false,
            settings_io_failing: false,
            settings_looking: false,
            settings_look_again: false,
            files_tx,
            files_rx,
            grab: None,
            grab_tx,
            grab_rx,
            saves: Default::default(),
            save_tx,
            save_rx,
            copies: Default::default(),
            copy_tx,
            copy_rx,
            clip_retry: crate::schedule::Retry::new(Duration::from_millis(20), Duration::from_secs(60)),
            last_tag: 0,
            overlay: None,
            overlay_desktop: None,
            color_pick: None,
            pinned: Vec::new(),
            toast: None,
            session_id: 0,
            session_windows: Vec::new(),
            session_facts: None,
            recent: start.recent,
            recent_list: Default::default(),
            read_job: None,
            read_gen: 0,
            scroll: None,
            scroll_hud: None,
            scroll_flip: false,
            recording_view: None,
            pending_record: None,
            gif_job: None,
            burns: Vec::new(),
            remux: Vec::new(),
            rec_probe,
            rec_mics,
            held: Vec::new(),
            held_jobs: Vec::new(),
            attn: Default::default(),
            last_recording: None,
            video_annotate: None,
            video_opening: None,
            save_as: None,
            settings_view: None,
            hotkeys_held_off: false,
            typing_keys_off: false,
            first_run: start.first_run,
            firstrun_view: None,
            welcome_closed: None,
            convert_image_view: None,
            convert_video_view: None,
            upd: updating::Updates::new(now),
            left_update: None,
            listen: Default::default(),
            refused: Vec::new(),
            settings_mods: winit::keyboard::ModifiersState::empty(),
            welcome_mods: winit::keyboard::ModifiersState::empty(),
            probe: start.probe.map(|tx| crate::probe::Probe::new(tx, now)),
            #[cfg(feature = "soak")]
            soak: start.soak.map(|plan| soak::Driver::new(plan, now)),
        }
    }

    /// Tests: an app at rest, with no tray icon, signals thread or window,
    /// in a pool of this thread's that refuses every job (so each answers
    /// its own failure at once) and with nothing to launch notices.
    #[cfg(test)]
    pub(super) fn resting() -> TrayApp { TrayApp::resting_in(true) }

    /// Tests: `resting`, in a pool that starts every job, each of whose
    /// bodies panics.
    #[cfg(test)]
    pub(super) fn panicking_jobs() -> TrayApp { TrayApp::resting_in(false) }

    #[cfg(test)]
    fn resting_in(refuse: bool) -> TrayApp {
        use snapflare_platform::wake::{waking_channel, Entry, WorkerToken};
        fn never<R>(_t: &WorkerToken, _job: R) { panic!("a job body panics"); }
        let waker = snapflare_platform::wake::Waker::new();
        crate::wake::install_pool(&waker);
        if refuse { crate::wake::refuse_every_start(); }
        let workers = crate::wake::Workers {
            files: Entry::new(never), launch: Entry::new(never), probe: Entry::new(never), grab: Entry::new(never),
            save: Entry::new(never), copy: Entry::new(never), read: Entry::new(never), thumb: Entry::new(never),
            scroll: Entry::new(never), scroll_probe: Entry::new(never), video_open: Entry::new(never),
            seek: Entry::new(never), convert_image: Entry::new(never), convert: Entry::new(never),
            gif: Entry::new(never), update_check: Entry::new(never), update_download: Entry::new(never),
            update_swap: Entry::new(never), rec_session: Entry::new(never), dialog: Entry::new(never),
            burn: Entry::new(never), remux: Entry::new(never), rec_probe: Entry::new(never), rec_mics: Entry::new(never),
            held_release: Entry::new(never),
        };
        let (_launch_tx, launch_failed) = waking_channel(&waker);
        let (_recent_tx, recent_rx) = waking_channel(&waker);
        let (recent_cmds, _recent_cmds_rx) = std::sync::mpsc::channel();
        let dir = std::env::temp_dir().join("snapflare-resting-app");
        TrayApp::new(Startup {
            settings: AppSettings::default(),
            #[cfg(not(target_os = "windows"))]
            hotkeys: None,
            #[cfg(target_os = "windows")]
            signals: None,
            #[cfg(target_os = "windows")]
            signal_events: None,
            hotkey_error: None, rival_notice: None, portal_hotkey: false, wayland: false, first_run: false,
            paths: snapflare_core::brand::Paths::fresh(&dir, &dir, false),
            old_config: None,
            waker,
            listed_deaths: None,
            workers,
            launch_failed,
            folders: Folders::default(),
            install: (snapflare_core::install_channel::InstallChannel::WindowsPortable,
                      snapflare_core::install_channel::UpdateAction::SelfInstall),
            app_state: AppState::default(),
            settings_stamp: None,
            recent: crate::recent::Recent::new(recent_cmds, recent_rx),
            request: None,
            probe: None,
            #[cfg(feature = "soak")]
            soak: None,
        })
    }

    /// Called once the event loop has returned, or unwound. Gives back what
    /// the binary still does: the settings changes not yet confirmed on disk
    /// (one held back by a settings.json that did not parse, or one whose
    /// write had not answered yet), the prepared update Quit left, and a
    /// recording still going, with how the loop ended.
    pub(super) fn finish(&mut self) -> Ended {
        let unsaved = std::mem::take(&mut self.unsaved).into_patch();
        // A GIF still being made is cancelled, which keeps its MP4 in the
        // recordings folder if it gets there before the process ends; if
        // not, the next start sweeps it there.
        if let Some(job) = self.gif_job.take() { job.stop.cancel(); }
        // A burn still going is stopped, its half-made copy removed.
        self.cancel_burns();
        self.leave_update();
        let update = self.left_update.take().map(|u| EndedUpdate {
            handoff: u.handoff, stranded: u.stranded, tag: u.tag, state: u.state, state_path: u.state_path,
        });
        // A recording still going (the loop ended without Quit's wait: a
        // panic, the session's end, Quit now) is asked to end, and the binary
        // waits for its last word within the route's bound.
        let session = self.rec.take().map(|mut s| {
            s.send(snapflare_core::record::contract::SessionCmd::Quit);
            s.into_ended()
        });
        Ended { unsaved, update, session, route: self.end_route }
    }
}
