//! Start-up: decides whether this process gets to be the running copy, and
//! moves in from Frame Fang (the app's name until 1.7.1). Everything after
//! that (the tray icon, the hotkeys, the capture window and the dialogs) is
//! driven by `snapflare_app::run`.
//!
//! Start-up makes the loop's waker and sets the panic hook first, then runs
//! these duties in this order (a test checks the order):
//!
//! 1. the updater's relaunch flag, read and cleared, and what this launch
//!    asks for;
//! 2. the state folder and Snapflare's single-instance lock in it, or this
//!    launch's request handed to the copy that holds it;
//! 3. which identity toasts go out under, before anything can notify;
//! 4. Frame Fang's lock, so the two never run together;
//! 5. which settings, state and recent captures this session uses;
//! 6. the settings, with old values moved to their new form;
//! 7. sign-in entries: Frame Fang's moved over, ours repaired;
//! 8. leftovers of earlier runs;
//! 9. the look, the tray loop and its timers.
//!
//! Every way out of the loop (Quit, the session's end, a panic) then runs the
//! after-loop flush and waits a moment for the log before the process ends.

#[cfg(windows)]
mod audio_pump;
mod child_modes;
mod install_source;
#[cfg(target_os = "windows")]
mod mark;
mod migrate;
mod settings;
#[cfg(all(target_os = "windows", feature = "soak"))]
mod soak;
#[cfg(target_os = "windows")]
mod toast_identity;

use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::Result;
use snapflare_workers::update as self_updater;
use snapflare_workers::{autostart, leftovers, settings_file};
use snapflare_core::brand;
use snapflare_core::log;
use snapflare_core::run::RequestKind;
use snapflare_platform::wake::{Entry, Waker};
use snapflare_workers::instance::frame_fang::{self as old_lock, OldLock};

use self::settings::{load_settings, sign_in_entries};

/// The longest a copy started by the self-updater waits for the copy it
/// replaces to give up its single-instance lock (and Frame Fang's, which the
/// old copy holds too when Frame Fang's folder is there) before it asks the
/// holder.
/// The old copy quits right after starting us, so the wait is normally a few
/// milliseconds; the limit only stops a hung old copy from keeping us waiting
/// for ever.
const UPDATE_HANDOFF_WAIT: Duration = Duration::from_secs(10);

/// Windows may end the process once `WM_ENDSESSION` returns; the signals
/// thread holds it this long at most for the loop's flush.
#[cfg(target_os = "windows")]
const SESSION_END_BOUND: Duration = Duration::from_secs(3);

/// How long the after-loop flush waits for a recording still finishing its
/// file, after a panic or any end that skipped Quit's own wait.
const AFTER_LOOP_SESSION_WAIT: Duration = Duration::from_secs(3);

/// The panic hook's file in the state folder.
#[cfg(target_os = "windows")]
const CRASH_FILE: &str = "crash.log";

/// Waits up to `bound` for every line logged so far to be written.
fn drain_log(bound: Duration) {
    log::kick();
    let end = Instant::now() + bound;
    while !log::is_drained() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Ends the process with `code` once the log is written (up to a second).
fn end(code: u32) -> ! {
    drain_log(Duration::from_secs(1));
    snapflare_platform::panic::end_process(code)
}

/// Opens `crash.log` in the state folder for the panic hook, emptied first
/// when it has grown past 1 MB. A file that can't be opened leaves the hook
/// writing to the log alone.
#[cfg(target_os = "windows")]
fn open_crash_file(dir: &Path) {
    use std::os::windows::fs::OpenOptionsExt as _;
    let path = dir.join(CRASH_FILE);
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > snapflare_platform::panic::CRASH_FILE_LIMIT) {
        let _ = std::fs::OpenOptions::new().write(true).truncate(true).open(&path);
    }
    // Shared for reading, writing and deleting, so a look at it never fails.
    match std::fs::OpenOptions::new().append(true).create(true).share_mode(7).open(&path) {
        Ok(file) => snapflare_platform::panic::set_crash_file(file),
        Err(e) => log!("snapflare: no crash file at {} ({e})", path.display()),
    }
}

/// Started at sign-in (our sign-in entry carries `--login`).
fn at_login() -> bool { std::env::args().skip(1).any(|a| a == autostart::LOGIN_ARG) }

/// What this launch asks for, read once: an update's relaunch opens nothing,
/// `--settings` shows Settings, a sign-in start opens nothing, and any other
/// launch captures.
fn launch_kind(relaunched: bool, login: bool) -> RequestKind {
    if relaunched {
        RequestKind::Relaunched
    } else if std::env::args().skip(1).any(|arg| arg == "--settings") {
        RequestKind::Settings
    } else if login {
        RequestKind::SignIn
    } else {
        RequestKind::Capture
    }
}

/// Becomes the running copy in the state folder, or hands this launch's
/// request to the copy that is (and then ends the process). The answer is
/// the state folder, the held lock, and what the loop's first callback
/// opens: Settings for `--settings`, a capture for a plain launch that met a
/// running copy which ended before it answered, else nothing.
#[cfg(target_os = "windows")]
fn take_instance(kind: RequestKind, relaunched: bool, login: bool)
    -> (snapflare_platform::child_api::StateDir, snapflare_platform::child_api::HeldInstance,
        snapflare_core::run::RunToken, Option<RequestKind>)
{
    use snapflare_core::run::{BuildStamp, LaunchRequest};
    use snapflare_workers::instance::{self, Launched};

    let dir = match snapflare_workers::state::resolve() {
        Ok(dir) => dir,
        Err(no) => refuse_start(&no.words(), login),
    };
    let token = snapflare_workers::state::draw_token();
    let request = LaunchRequest { kind: kind.clone(), build: BuildStamp::this(), from: token };
    let budget = if login { instance::LOGIN_BUDGET } else { instance::LAUNCH_BUDGET };
    let hold_off = if relaunched { UPDATE_HANDOFF_WAIT } else { Duration::ZERO };
    match instance::launch(&dir, &request, budget, hold_off) {
        Launched::Holder { held, met } => {
            let open = match kind {
                RequestKind::Settings => Some(RequestKind::Settings),
                RequestKind::Capture if met => Some(RequestKind::Capture),
                _ => None,
            };
            (dir, held, token, open)
        }
        Launched::Answered(reply) => {
            running_copy_answered(kind, &reply, login);
            end(0)
        }
        Launched::NotAnswering => refuse_start(
            "Snapflare is already running but isn't answering. If it stays stuck, end it in Task Manager.", login),
        Launched::Unreachable { why } => refuse_start(
            &format!("Snapflare can't start right now: it couldn't reach its running copy ({why}). Try again in a minute."),
            login),
    }
}

/// The running copy's answer to this launch's request, said; the process
/// then ends.
#[cfg(target_os = "windows")]
fn running_copy_answered(kind: RequestKind, reply: &snapflare_core::run::LaunchReply, login: bool) {
    use snapflare_core::run::Answer;
    match reply.answer {
        Answer::Done => match kind {
            RequestKind::Settings => log!("Snapflare is running already; its Settings window will open."),
            RequestKind::Capture => log!("Snapflare is running already; it will start a capture. Its tray icon has the full menu."),
            RequestKind::SignIn | RequestKind::Relaunched | RequestKind::Mark { .. } => log!("Snapflare is running already."),
        },
        Answer::OtherSession => notify("Snapflare is already running",
            "Snapflare is already running in your other session. Quit it there, or sign out of that session, to use it here.",
            false),
        Answer::RefusedBuild => {
            let words = format!("Snapflare {} is already running. Quit it to start {}.",
                reply.holder_build.version, env!("CARGO_PKG_VERSION"));
            if login { log!("{words}"); } else { notify("Snapflare is already running", &words, false); }
        }
        // The launcher keeps trying while the holder quits, so this is
        // never its last answer.
        Answer::Closing => log!("Snapflare is quitting."),
    }
}

/// Snapflare can't start: the person is told why (a message for a launch by
/// hand, a notification at sign-in) and the process ends with 1.
#[cfg(target_os = "windows")]
fn refuse_start(words: &str, login: bool) -> ! {
    log!("{words}");
    notify("Snapflare can't start", words, true);
    if !login { snapflare_workers::dialog::message_box("Snapflare can't start", words, false); }
    end(1)
}

/// Whether the self-updater started us. The flag is cleared, so nothing
/// this process starts inherits it.
fn take_relaunch_flag() -> bool {
    let set = std::env::var_os(brand::RELAUNCH_ENV).is_some();
    // Only this thread runs yet.
    std::env::remove_var(brand::RELAUNCH_ENV);
    set
}

pub fn run() -> Result<()> {
    // A child mode (this image started by one of our workers) runs before
    // anything else and ends the process.
    if let Some(code) = child_modes::dispatch() {
        std::process::exit(code);
    }
    // The loop's waker comes first, so any thread started from here on can
    // wake the loop once it exists.
    let waker = Waker::new();
    // Then the panic hook: a panic from here on is logged without a stderr
    // write that could block, and lands in crash.log once that is open.
    snapflare_platform::panic::install_hook();
    // Then the log writer, so a line logged from here on is written.
    snapflare_app::install_log_hook(Entry::new(snapflare_workers::log_write::run), &waker);
    // `--resource-mark <label>` hands its mark to the running copy and ends
    // here, before any start-up duty.
    #[cfg(target_os = "windows")]
    if let Some(label) = mark::asked() {
        end(mark::run(label));
    }
    // The running image, read once, which every child mode starts, and the
    // app's kill-on-close job, made before any child.
    let app_job = snapflare_platform::child_api::AppJob::new()
        .map_err(|e| log!("snapflare: no job to hold our children: {e}"))
        .ok();
    let image = std::env::current_exe().unwrap_or_else(|_| brand::BIN.into());
    snapflare_workers::ffmpeg::install(bundled_ffmpeg(&image));
    snapflare_workers::children::install(image, app_job);
    // The soak build's run skips every duty below: its folders, lock and
    // clipboard are its own. A soak build with no plan ends here with 1.
    #[cfg(all(target_os = "windows", feature = "soak"))]
    {
        let asked = soak::asked();
        if let Err(code) = asked { end(code) }
        if let Ok(plan) = asked { return soak::run(plan, waker); }
    }

    // A Windows self-update renames the old executable to `<exe>.old`, which
    // stays locked until the old process is gone. By now it is, so remove
    // it. Does nothing on macOS and Linux.
    self_updater::cleanup_stale_old_binary();

    let login = at_login();

    // 1. Started by an updater: its parent is still on the way out.
    let relaunched = take_relaunch_flag();
    let kind = launch_kind(relaunched, login);

    // 2. Only one copy runs per account and machine: two would mean two tray
    // icons, a hotkey the system refuses the second time, and two recorders
    // writing to the same file names. A later launch hands its request to
    // the running copy and ends here.
    #[cfg(target_os = "windows")]
    let (state_dir, mut held_instance, run_token, open_first) = take_instance(kind, relaunched, login);
    // Every recording job journals in this run's state folder under its
    // token, and keeps the encoder probe's answers in its one cache there.
    #[cfg(target_os = "windows")]
    let state_dir = std::sync::Arc::new(state_dir);
    #[cfg(target_os = "windows")]
    snapflare_workers::record::set_env(snapflare_workers::record::RecordEnv {
        state: state_dir.clone(), run: run_token,
        probe: snapflare_workers::record::probe::ProbeCache::create_new(&state_dir, run_token),
    });
    #[cfg(target_os = "windows")]
    open_crash_file(state_dir.path());
    #[cfg(not(target_os = "windows"))]
    let open_first = (kind == RequestKind::Settings).then_some(RequestKind::Settings);
    // Only now: a copy beside us from a run that never handed off. Before
    // the lock this could be a running copy's ready update.
    self_updater::remove_unused_prepared_build();

    // 3. Toasts: before anything below can send one.
    #[cfg(target_os = "windows")]
    toast_identity::register();

    // 4. Frame Fang's lock, held for the whole run, so a Frame Fang left on
    // the machine never runs beside us (it would hand us its request).
    let old_config = brand::old_config_dir();
    let old_lock = match old_config.as_deref() {
        Some(dir) if relaunched => old_lock::claim_old_lock_waiting(dir, UPDATE_HANDOFF_WAIT),
        Some(dir) => old_lock::claim_old_lock(dir),
        None => OldLock::Absent,
    };
    let (_old_guard, held_old) = match old_lock {
        OldLock::Held(guard) => (Some(guard), old_config.clone()),
        OldLock::Absent => (None, None),
        OldLock::Taken => {
            frame_fang_is_running(old_config.as_deref(), login);
            return Ok(());
        }
    };
    #[cfg(target_os = "windows")]
    toast_identity::forget_frame_fangs();

    // 5. Settings, state and recent captures: Snapflare's, copied from
    // Frame Fang's when there is nothing of Snapflare's yet.
    // On Windows state.json lives in the state folder, which only the
    // holder of its lock writes.
    let folders = snapflare_core::migrate::Folders::of_this_user();
    let paths = match &folders {
        Some(f) => {
            #[cfg(target_os = "windows")]
            let state = state_dir.path().join(brand::STATE_FILE);
            #[cfg(not(target_os = "windows"))]
            let state = f.new_config.join(brand::STATE_FILE);
            let (paths, report) = migrate::resolve(f, &state);
            if report != snapflare_core::migrate::Report::default() {
                log!("snapflare: moved in from Frame Fang: {report:?}");
            }
            paths
        }
        None => {
            let temp = std::env::temp_dir().join(brand::BIN);
            #[allow(unused_mut)]
            let mut paths = brand::Paths::fresh(&temp, &temp, false);
            #[cfg(target_os = "windows")]
            { paths.state = state_dir.path().join(brand::STATE_FILE); }
            paths
        }
    };
    // A recorder an earlier run left going is stopped (Frame Fang's too, now
    // that its lock is ours).
    if let Some(pid) = snapflare_workers::child_guard::reap_orphaned_recorder(held_old.as_deref()) {
        log!("An earlier run left a screen recording going (pid {pid}); it has been stopped.");
    }

    // 6. The settings. An upgrader's chosen FFmpeg is said once: the load's
    // migration save drops its key.
    let (mut settings, settings_error, known, ffmpeg_dropped) = load_settings(&paths);
    if let Some(path) = ffmpeg_dropped {
        notify("Snapflare", &snapflare_core::record::contract::words_v::V_FFMPEG_PATH_DROPPED.replace("<path>", &path), false);
    }

    // 7. Sign-in entries.
    sign_in_entries(&mut settings, known, held_old.as_deref(), &paths);

    // 8. Leftovers of earlier runs.
    leftovers::sweep();

    // 9. The look, the tray and everything after.
    let workers = workers();
    // The helpers a job's body starts (a reading's strips) go through the
    // app's pool.
    snapflare_workers::helpers::install(&snapflare_app::APP_SPAWN);
    let folders = snapflare_workers::probe::resolve(&snapflare_platform::jobs::FolderSettings::of(&settings));
    // Recordings an earlier run left in the GIF work folder go to the
    // recordings folder as MP4s, before anything can record.
    let pattern = &settings.file_name_pattern;
    if let Some((title, body)) = snapflare_workers::gif_work::sweep(&folders.recordings, pattern, held_old.is_some()) {
        notify(&title, &body, false);
    }
    let app_state = settings_file::load_state(&paths.state);
    let settings_stamp = settings_file::stamp_of(&paths.settings);
    let system_shortcuts = snapflare_workers::system_shortcuts::facts();
    let settings_path = paths.settings.clone();
    // The `recent` thread keeps the tray's recent captures. It ends once the
    // app's sender is gone and what was asked is done; `recent_ended` says
    // when.
    let (recent_cmds, recent_rx) = std::sync::mpsc::channel();
    let (recent_tx, recent_replies) = snapflare_platform::wake::waking_channel(&waker);
    let (ended, recent_ended) = std::sync::mpsc::channel::<()>();
    let (recent_dir, keep_recent) = (paths.recent.clone(), settings.keep_recent);
    let recent_body = snapflare_platform::wake::Body::new(move |_| {
        snapflare_workers::recent::run(recent_dir, keep_recent, recent_rx, recent_tx);
        let _ = ended.send(());
    });
    if let Err(e) = snapflare_app::start_listed(&snapflare_app::ThreadEntry::RECENT, recent_body, &waker) {
        log!("snapflare: the recent captures thread didn't start: {e}");
    }
    // The signals thread also serves the request channel and watches
    // settings.json for hand edits. At the session's end it holds Windows'
    // message until the after-loop flush says it is done (`flushed`), up to
    // its bound, and then ends the process.
    #[cfg(target_os = "windows")]
    let (flushed, flushed_rx) = std::sync::mpsc::channel::<()>();
    #[cfg(target_os = "windows")]
    let signals = start_signals(&waker, snapflare_workers::signals::Extras {
        channel: held_instance.take_listener().map(|l| snapflare_workers::instance::Channel::new(l, run_token)),
        settings: Some(paths.settings.clone()),
        on_session_end: Some(Box::new(move || {
            if flushed_rx.recv_timeout(SESSION_END_BOUND).is_err() {
                log!("snapflare: the session ended before the last writes were done");
            }
            drain_log(Duration::from_millis(100));
            snapflare_platform::panic::end_process(0)
        })),
    });
    // The opt-in resource probe's `probe-write` thread, only while
    // SNAPFLARE_RESOURCE_LOG=1.
    #[cfg(target_os = "windows")]
    let probe = probe_asked()
        .then(|| start_probe(&waker, state_dir.path(), snapflare_workers::resource_probe::SoakSide::default()))
        .flatten();
    #[cfg(not(target_os = "windows"))]
    let probe = None;
    // How this copy was installed: environment variables and a few files,
    // read here once so the loop never does.
    let install = install_source::detected().clone();
    #[cfg(target_os = "windows")]
    let toast_id = toast_identity::app_id();
    #[cfg(not(target_os = "windows"))]
    let toast_id = "";
    let ended = snapflare_app::run(snapflare_app::Boot {
        settings, settings_error, paths, old_config: held_old, waker, workers, folders, install, app_state,
        settings_stamp, system_shortcuts, recent: (recent_cmds, recent_replies), toast_id, request: open_first, probe,
        #[cfg(feature = "soak")]
        soak: None,
        #[cfg(target_os = "windows")]
        signals,
    })?;
    let code = after_loop(ended, &settings_path, &recent_ended);
    #[cfg(target_os = "windows")]
    let _ = flushed.send(());
    // The instance lock and the state folder are held to the very end; the
    // kernel lets them go with the process.
    #[cfg(target_os = "windows")]
    drop((held_instance, state_dir));
    drain_log(Duration::from_secs(1));
    if code != 0 { snapflare_platform::panic::end_process(code); }
    Ok(())
}

/// The worker functions behind the loop's jobs.
fn workers() -> snapflare_app::Workers {
    snapflare_app::Workers {
        files: Entry::new(snapflare_workers::files::run),
        launch: Entry::new(snapflare_workers::launch::run),
        probe: Entry::new(snapflare_workers::probe::run),
        grab: Entry::new(snapflare_workers::grab::run),
        save: Entry::new(snapflare_workers::save::run),
        copy: Entry::new(snapflare_workers::copy::run),
        read: Entry::new(snapflare_workers::read::run),
        thumb: Entry::new(snapflare_workers::thumb::run),
        scroll: Entry::new(snapflare_workers::scroll::run),
        scroll_probe: Entry::new(snapflare_workers::scroll_parts::probe),
        video_open: Entry::new(snapflare_workers::video::open),
        seek: Entry::new(snapflare_workers::video::seek),
        convert_image: Entry::new(snapflare_workers::convert::image),
        convert: Entry::new(snapflare_workers::convert::video),
        gif: Entry::new(snapflare_workers::gif_work::run),
        update_check: Entry::new(snapflare_workers::update::check),
        update_download: Entry::new(snapflare_workers::update::download_job),
        update_swap: Entry::new(snapflare_workers::update::swap),
        rec_session: Entry::new(snapflare_workers::rec_session::run),
        dialog: Entry::new(snapflare_workers::dialog::run),
        // The app's painter draws the burn's overlays on the job's thread.
        burn: Entry::new(|t, job| snapflare_workers::record::burn::run_burn(t, job, snapflare_app::compose_overlay_groups)),
        remux: Entry::new(snapflare_workers::record::close::recover::remux_job),
        rec_probe: rec_probe(),
        rec_mics: rec_mics(),
        held_release: Entry::new(snapflare_workers::held::run),
    }
}

/// The microphone list's job: Windows only (frozen elsewhere, where it
/// answers that it has none to list).
#[cfg(target_os = "windows")]
fn rec_mics() -> Entry<snapflare_platform::jobs::MicsJob> { Entry::new(snapflare_workers::record::mics::list_mics) }

#[cfg(not(target_os = "windows"))]
fn rec_mics() -> Entry<snapflare_platform::jobs::MicsJob> {
    Entry::new(|_, job| {
        let _ = job.answer.send(snapflare_core::record::contract::MicList::Failed { why: "not on this system".into() });
    })
}

/// The encoder probe's job: Windows only (frozen elsewhere, where it
/// answers that it has nothing to prove).
#[cfg(target_os = "windows")]
fn rec_probe() -> Entry<snapflare_platform::jobs::ProbeJob> { Entry::new(snapflare_workers::record::probe::run) }

#[cfg(not(target_os = "windows"))]
fn rec_probe() -> Entry<snapflare_platform::jobs::ProbeJob> {
    Entry::new(|_, job| {
        let _ = job.answer.send(snapflare_core::record::contract::ProbeResult::Done { best: None, reason: None });
    })
}

/// The size and SHA-256 of the FFmpeg this build put beside its binary
/// (`build.rs`), or `None` for a build made with none.
const FFMPEG_STAMP: Option<snapflare_platform::child_api::FfmpegStamp> =
    include!(concat!(env!("OUT_DIR"), "/ffmpeg_stamp.rs"));

/// The portable exe's FFmpeg, deflated by `build.rs` (`embed-ffmpeg`).
#[cfg(all(windows, feature = "embed-ffmpeg"))]
static EMBEDDED_FFMPEG: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/ffmpeg.deflate"));

/// The one FFmpeg this build runs, never a search: the file beside the
/// running image, or the portable exe's own copy, unpacked on first need
/// into the state folder.
fn bundled_ffmpeg(image: &Path) -> snapflare_platform::child_api::BundledFfmpeg {
    use snapflare_platform::child_api::BundledFfmpeg;
    #[cfg(all(windows, feature = "embed-ffmpeg"))]
    if let Some(path) = FFMPEG_STAMP.as_ref().and_then(snapflare_workers::ffmpeg::embedded_path) {
        let embedded = Some(snapflare_platform::child_api::Embedded(EMBEDDED_FFMPEG));
        return BundledFfmpeg { path, stamp: FFMPEG_STAMP, embedded };
    }
    let name = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
    BundledFfmpeg { path: image.with_file_name(name), stamp: FFMPEG_STAMP, embedded: None }
}

/// The after-loop flush, on every way out of the loop: the settings changes
/// the loop had not seen written, the last capture's picture, a recording
/// still finishing its file, then a prepared update Quit left. At the
/// session's end all of it is bounded by the route's time, and no box is
/// shown. Gives the exit code: 101 after a panic, else 0.
fn after_loop(ended: snapflare_app::Ended, settings_path: &Path, recent_ended: &std::sync::mpsc::Receiver<()>) -> u32 {
    use snapflare_app::EndRoute;
    let by = match ended.route {
        EndRoute::SessionEnd { by } => by,
        _ => Instant::now() + AFTER_LOOP_SESSION_WAIT,
    };
    // First: they are small and must land. The next copy cannot start
    // before this process has ended, so it reads them.
    if let Some(patch) = ended.unsaved {
        if let Err(e) = settings_file::update_at(settings_path, &patch) {
            log!("snapflare: settings.json not written at the end: {e}");
        }
    }
    // The last capture's picture finishes writing, for up to a second.
    let _ = recent_ended.recv_timeout(Duration::from_secs(1).min(by.saturating_duration_since(Instant::now())));
    // A recording the loop did not see through finishes its file; after
    // Quit now nothing waits for it.
    if let Some(session) = ended.session.filter(|_| ended.route != EndRoute::QuitNow) { finish_session(session, by); }
    let session_end = matches!(ended.route, EndRoute::SessionEnd { .. });
    if let Some(update) = ended.update { finish_left_update(update, !session_end); }
    if ended.route == EndRoute::Panicked { 101 } else { 0 }
}

/// Starts the `signals` thread (the hotkeys, raw keys, Esc, the update timer,
/// the system's broadcasts, the request channel and the settings.json watch)
/// and gives the loop its handle and events, or `None` when it can't start:
/// the tray menu still captures then.
#[cfg(target_os = "windows")]
fn start_signals(waker: &Waker, extras: snapflare_workers::signals::Extras)
    -> Option<(snapflare_platform::signals_api::Signals,
               snapflare_platform::wake::WakingReceiver<snapflare_platform::signals_api::SignalsEvent>)>
{
    let (cmds, cmd_rx) = std::sync::mpsc::channel();
    let signals = match snapflare_platform::signals_api::Signals::new(cmds) {
        Ok(s) => s,
        Err(e) => { log!("snapflare: the signals thread has no command event ({e})"); return None; }
    };
    let (events, event_rx) = snapflare_platform::wake::waking_channel(waker);
    let shared = signals.thread_side();
    let body = snapflare_platform::wake::Body::new(move |_| snapflare_workers::signals::run(cmd_rx, shared, events, extras));
    match snapflare_app::start_listed(&snapflare_app::ThreadEntry::SIGNALS, body, waker) {
        Ok(()) => Some((signals, event_rx)),
        Err(e) => { log!("snapflare: the signals thread didn't start: {e}"); None }
    }
}

/// Whether this run's environment turns the resource probe on.
#[cfg(target_os = "windows")]
fn probe_asked() -> bool {
    std::env::var_os(snapflare_platform::probe_api::PROBE_ENV).is_some_and(|v| v == "1")
}

/// Starts `probe-write`, which writes `resource.log` in `dir`, and gives
/// the loop its sender, or `None` when it can't start (the probe is then
/// off).
#[cfg(target_os = "windows")]
fn start_probe(waker: &Waker, dir: &Path, side: snapflare_workers::resource_probe::SoakSide)
    -> Option<std::sync::mpsc::Sender<snapflare_platform::probe_api::ProbeMsg>>
{
    let (tx, rx) = std::sync::mpsc::channel();
    let at = dir.to_owned();
    let body = snapflare_platform::wake::Body::new(move |_| snapflare_workers::resource_probe::run(rx, at, side));
    match snapflare_app::start_listed(&snapflare_app::ThreadEntry::PROBE_WRITE, body, waker) {
        Ok(()) => {
            log!("snapflare: the resource probe writes {}",
                dir.join(snapflare_platform::probe_api::PROBE_FILE).display());
            Some(tx)
        }
        Err(e) => { log!("snapflare: the probe-write thread didn't start ({e}); the probe is off"); None }
    }
}

/// Sees a recording session through after the loop: its link once it
/// comes, the commands asked before it, then its updates until its last
/// word, its thread's end or `by`.
fn finish_session(session: snapflare_app::EndedSession, by: Instant) {
    let snapflare_app::EndedSession { rx, mut link, mut pending } = session;
    loop {
        match rx.try_recv() {
            Ok(update) => {
                if let Some(l) = update.link { link = Some(l); }
                if update.event.is_terminal() { return; }
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => return,
            Err(std::sync::mpsc::TryRecvError::Empty) if Instant::now() >= by => {
                log!("snapflare: the process ends before the recording answered");
                return;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => std::thread::sleep(Duration::from_millis(50)),
        }
        if let Some(l) = &link {
            for cmd in pending.drain(..) { l.send(cmd); }
        }
    }
}

/// Quit left a prepared update: one that won't be used leaves nothing
/// behind, and one whose running build is stranded aside goes in, so a
/// Snapflare is there for the next start. When it can't, the running build
/// goes back (recorded, so the next start says the update didn't install);
/// failing that too, the person is told where a Snapflare is (`tell`; at the
/// session's end it is logged, as nobody would see a box).
fn finish_left_update(update: snapflare_app::EndedUpdate, tell: bool) {
    let snapflare_app::EndedUpdate { handoff, stranded, tag, mut state, state_path } = update;
    if !stranded {
        self_updater::discard(&handoff);
        return;
    }
    let Err(why) = self_updater::put_in(&handoff) else { return };
    log!("update: the stranded build couldn't go in at Quit ({why})");
    match self_updater::put_back(&handoff) {
        Ok(()) => {
            state.update_attempt = Some(snapflare_core::app_state::UpdateAttempt {
                tag, kind: handoff.kind().to_owned(), at: snapflare_core::app_state::unix_now(),
            });
            if let Err(e) = settings_file::save_state(&state, &state_path) { log!("snapflare: state.json: {e}"); }
        }
        Err(where_) => {
            // The loop is gone: the box is shown here, and the process
            // ends once it is closed.
            #[cfg(target_os = "windows")]
            {
                if tell { snapflare_workers::dialog::message_box("Snapflare couldn't finish its update", &where_, true); }
            }
            #[cfg(not(target_os = "windows"))]
            let _ = tell;
            log!("Snapflare couldn't finish its update. {where_}");
        }
    }
}

/// A notice from start-up, before the loop exists; `urgent` keeps it up
/// longer.
fn notify(title: &str, body: &str, urgent: bool) {
    #[cfg(target_os = "windows")]
    let app_id = toast_identity::app_id();
    #[cfg(not(target_os = "windows"))]
    let app_id = "";
    if let Err(e) = snapflare_workers::launch::toast(title, body, urgent, app_id, None) {
        log!("snapflare: {e}");
    }
}

/// A Frame Fang is running and holds its shortcut: its sign-in entry is moved
/// over (so the next sign-in starts Snapflare, which then wins), and the
/// person is told once. At sign-in that is one quiet notification; a launch
/// by hand gets a message.
fn frame_fang_is_running(old_config: Option<&Path>, login: bool) {
    // Snapflare's own settings when it has them, else Frame Fang's, read
    // only: missing or unreadable means its entry is moved, never deleted.
    let read = |dir: Option<std::path::PathBuf>| dir
        .and_then(|d| std::fs::read_to_string(d.join(brand::SETTINGS_FILE)).ok())
        .and_then(|t| snapflare_core::AppSettings::parse(&t).ok())
        .map(|s| s.start_with_windows);
    let start = read(brand::new_config_dir()).or_else(|| read(old_config.map(Path::to_path_buf)));
    let _ = autostart::move_frame_fangs(start);
    let title = "Snapflare: Frame Fang is still running";
    let body = "Quit Frame Fang from its tray icon, then start Snapflare again. Snapflare starts \
                instead of it from your next sign-in.";
    if login {
        if let Some(stamp) = brand::new_config_dir().map(|d| d.join("frame-fang-running.notified")) {
            if stamp.exists() { return; }
            let _ = stamp.parent().map(std::fs::create_dir_all);
            let _ = std::fs::write(&stamp, b"told\n");
        }
        notify(title, body, true);
        return;
    }
    notify(title, body, true);
    // No loop exists yet, and the process exits once the box is closed.
    #[cfg(target_os = "windows")]
    snapflare_workers::dialog::message_box(title, body, false);
    #[cfg(not(target_os = "windows"))]
    log!("{title}. {body}");
}

#[cfg(test)]
mod tests {
    /// The duties run in the documented order, each once, in `run` itself.
    #[test]
    fn start_up_duties_run_in_order() {
        // A checkout may turn the file's line ends into CRLF.
        let src = include_str!("mod.rs").replace("\r\n", "\n");
        let start = src.find("pub fn run() -> Result<()> {").unwrap();
        let body = &src[start..start + src[start..].find("\n}\n").unwrap()];
        let order = ["child_modes::dispatch()", "Waker::new()", "panic::install_hook()", "install_log_hook(", "children::install(", "take_relaunch_flag()", "take_instance(", "toast_identity::register()",
                     "let old_lock = match", "migrate::resolve", "load_settings(", "sign_in_entries(", "leftovers::sweep()",
                     "snapflare_app::run("];
        let at: Vec<usize> = order.iter().map(|s| {
            assert_eq!(body.matches(s).count(), 1, "{s} must appear once in run");
            body.find(s).unwrap()
        }).collect();
        assert!(at.windows(2).all(|w| w[0] < w[1]), "start-up order changed: {at:?}");
    }

    /// What the loop hands over with a settings change it had not seen
    /// written, by `route`.
    fn ended_with_a_change(route: snapflare_app::EndRoute) -> snapflare_app::Ended {
        let base = snapflare_core::AppSettings::default();
        let mut changed = base.clone();
        changed.keep_recent = !changed.keep_recent;
        snapflare_app::Ended {
            unsaved: Some(snapflare_core::settings_store::diff(&base, &changed)), update: None, session: None, route,
        }
    }

    fn scratch(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("snapflare-after-loop-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn written_keep_recent(path: &std::path::Path) -> bool {
        snapflare_core::AppSettings::parse(&std::fs::read_to_string(path).unwrap()).unwrap().keep_recent
    }

    /// The session's end: the flush writes the settings within its bound and
    /// the process ends with 0.
    #[test]
    fn the_session_ends_route_writes_the_settings() {
        let dir = scratch("session");
        let path = dir.join("settings.json");
        let (_tx, recent) = std::sync::mpsc::channel();
        let by = super::Instant::now() + std::time::Duration::from_millis(200);
        let code = super::after_loop(ended_with_a_change(snapflare_app::EndRoute::SessionEnd { by }), &path, &recent);
        assert_eq!(code, 0);
        assert!(super::Instant::now() < by + std::time::Duration::from_millis(500), "bounded by the session's time");
        assert_eq!(written_keep_recent(&path), !snapflare_core::AppSettings::default().keep_recent);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// In a child process of this test binary: a loop that panicked still
    /// gets its flush, and the process ends with 101.
    #[test]
    fn a_panic_out_of_the_loop_flushes_and_ends_with_101() {
        const CHILD: &str = "SNAPFLARE_AFTER_LOOP_CHILD";
        if let Some(path) = std::env::var_os(CHILD) {
            let (_tx, recent) = std::sync::mpsc::channel();
            let code = super::after_loop(ended_with_a_change(snapflare_app::EndRoute::Panicked), std::path::Path::new(&path), &recent);
            super::end(code);
        }
        let dir = scratch("panic");
        let path = dir.join("settings.json");
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "startup::tests::a_panic_out_of_the_loop_flushes_and_ends_with_101", "--nocapture",
                   "--test-threads=1"])
            .env(CHILD, &path)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(101), "{out:?}");
        assert_eq!(written_keep_recent(&path), !snapflare_core::AppSettings::default().keep_recent);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The installer keeps the UpgradeCode every Frame Fang and Snapflare MSI
    /// shares, and removes the sign-in entry only on a real uninstall, as the
    /// installing person.
    #[test]
    fn the_installer_keeps_its_product_and_cleans_up_only_on_uninstall() {
        let wxs = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../wix/main.wxs"));
        assert!(wxs.contains(r#"UpgradeCode="EF6E048C-A0C6-4413-ADE6-679F0E461580""#));
        for ca in ["CleanRunValue", "CleanStartupApproved", "CleanToastLinks", "CleanToastIdentity"] {
            let row = format!(r#"<CustomAction Id="{ca}" BinaryKey="WixCA" DllEntry="WixQuietExec64" Execute="deferred" Impersonate="yes" Return="ignore" />"#);
            assert!(wxs.contains(&row), "main.wxs lacks: {row}");
            assert!(wxs.contains(&format!(r#"<SetProperty Id="{ca}" Action="Set{ca}" Sequence="execute" Before="{ca}""#)),
                    "{ca}'s command line reaches it");
        }
        // Each a set and a run, each only on a real uninstall.
        assert_eq!(wxs.matches(r#">REMOVE~="ALL" AND NOT UPGRADINGPRODUCTCODE<"#).count(), 8, "cleanup only on a real uninstall");
        assert!(!wxs.contains("<RemoveRegistry"), "nothing removed at install time");
        // The keys the app writes: the sign-in entry, and at every start the
        // toasts' link scheme and name (toast_identity::register).
        use snapflare_core::brand;
        for key in [format!(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run&quot; /v {}", brand::RUN_VALUE),
                    format!(r"HKCU\Software\Classes\{}&quot; /f", brand::URI_SCHEME),
                    format!(r"HKCU\Software\Classes\AppUserModelId\{}&quot; /f", brand::AUMID)] {
            assert!(wxs.contains(&format!("delete &quot;{key}")), "the uninstall removes {key}");
        }
    }

    /// The installer refuses a Windows below the floor, read from the
    /// registry's build number, and the release's floor.json names the same
    /// build, so the updater and the installer agree.
    #[test]
    fn the_installer_and_the_release_carry_one_windows_floor() {
        use snapflare_core::brand;
        let floor = brand::WINDOWS_FLOOR;
        assert_eq!(floor, 17763, "Windows 10 version 1809");
        let wxs = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../wix/main.wxs"));
        assert!(wxs.contains(&format!("<![CDATA[Installed OR WINDOWSBUILD >= {floor}]]>")), "the LaunchCondition");
        assert!(wxs.contains(r#"<Condition Message="Snapflare needs 64-bit Windows.">Installed OR VersionNT64</Condition>"#));
        assert!(wxs.contains(r#"Key="SOFTWARE\Microsoft\Windows NT\CurrentVersion""#)
                && wxs.contains(r#"Name="CurrentBuildNumber" Type="raw""#), "the build read from the registry");
        let release = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../.github/workflows/release.yml"))
            .replace("\r\n", "\n");
        assert!(release.contains(&format!("WINDOWS_FLOOR: {floor}\n")), "release.yml's floor");
        assert!(release.contains(r#"printf '{"windows_build": %s}\n' "$WINDOWS_FLOOR" > floor.json"#));
        assert_eq!(brand::FLOOR_ASSET, "floor.json");
    }
}
