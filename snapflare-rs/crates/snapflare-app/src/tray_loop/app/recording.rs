//! Screen recording: starting and stopping the recorder, the floating REC
//! panel, turning a finished recording into a GIF, and drawing annotations
//! into a copy of a clip.

use super::*;
use snapflare_core::log;
use snapflare_core::record::contract::{
    start_sound, FailWhy, FinishJob, GifEvent, GifFailWhy, GifReq, SessionCmd, SessionEvent, Sound, Source, StartPhase,
    StartRoute,
};
use snapflare_core::record::seam::SessionId;
use snapflare_platform::jobs::{SessionJob, VideoOpenAnswer, VideoOpenJob, VideoOpened};
use snapflare_platform::record_link::{RecUpdate, SessionLink};
use snapflare_platform::wake::WakingReceiver;

/// The body of a "saved" notice for a clip: its folder in plain words and
/// its name, with a pointer to where it can be drawn on.
fn saved_clip_notice(path: &std::path::Path) -> String {
    format!("{}.\n\nTo draw on it, pick \"Annotate last recording\" in the tray menu.", saved_to_words(path))
}

/// Tells the person a recording went wrong without holding up the event
/// loop. On Windows that is a message box, a `Dialog` job in the message
/// boxes' queue. Elsewhere the system's dialogs only run on the main
/// thread, so it is a notification instead.
fn report_recording_problem(title: &'static str, msg: String) {
    // The soak build's notices go to its run log; a box would wait there.
    #[cfg(all(target_os = "windows", not(feature = "soak")))]
    crate::file_dialog::show_box(title, &msg, true);
    #[cfg(any(not(target_os = "windows"), feature = "soak"))]
    notify(title, &msg, true);
}

/// Starts a `Gif` job; a start that fails answers on the job's own channel
/// as a GIF that failed, its MP4 left in the work folder for the next
/// start's sweep.
fn start_gif(entry: snapflare_platform::wake::Entry<snapflare_platform::jobs::GifJob>,
             job: snapflare_platform::jobs::GifJob) {
    let failed = job.answer.clone();
    let _ = crate::wake::start_job(crate::wake::WorkerKind::Gif, entry, job, move |why| {
        let _ = failed.send(GifEvent::Failed { entry: None, why: GifFailWhy::Error { text: why, kept: None } });
    });
}

/// Starts a `VideoOpen` job; a start that fails answers on the job's own
/// channel as an open that failed.
fn start_video_open(entry: snapflare_platform::wake::Entry<VideoOpenJob>, job: VideoOpenJob) {
    let failed = job.answer.clone();
    let _ = crate::wake::start_job(crate::wake::WorkerKind::VideoOpen, entry, job, move |why| {
        let _ = failed.send(VideoOpenAnswer::Failed(why));
    });
}

/// What a recording covers once it is picked: a region (kept inside the
/// desktop and evened), or one whole monitor (the one holding the point)
/// or all of them, each read as the capture plan reads that area.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Covers {
    Region(CaptureRect),
    Monitor((i32, i32)),
    All,
}

impl Covers {
    /// The picked region, if it is one.
    fn region(self) -> Option<CaptureRect> { if let Covers::Region(r) = self { Some(r) } else { None } }

    /// The area the session's profile asks for: a monitor or all of them
    /// as picked; a region keeps the Capture area setting's (`setting`),
    /// which the region overrides.
    fn area(self, setting: snapflare_core::settings::RecordArea) -> snapflare_core::settings::RecordArea {
        use snapflare_core::settings::RecordArea;
        match self {
            Covers::Region(_) => setting,
            Covers::Monitor(_) => RecordArea::Monitor,
            Covers::All => RecordArea::All,
        }
    }

    /// The monitor's point, for a monitor.
    fn at(self) -> Option<(i32, i32)> { if let Covers::Monitor(p) = self { Some(p) } else { None } }
}

/// What the record picker picked, as a recording covers it. A region is
/// kept inside `desktop`, the desktop it was picked on, and evened for
/// H.264; `None` when it is too small to record (or no desktop is known).
pub(super) fn covers_of(pick: crate::editor::RecordPick, desktop: Option<DesktopBounds>) -> Option<Covers> {
    use crate::editor::RecordPick;
    match pick {
        RecordPick::Region(selection) => record_rect_from_selection(selection, desktop?).map(Covers::Region),
        RecordPick::Screen(at) => Some(Covers::Monitor(at)),
        RecordPick::AllScreens => Some(Covers::All),
    }
}

/// What a recording covers, as the start notice and the log put it: on
/// Windows one monitor or all of them, as picked.
fn scope_words(region: Option<CaptureRect>, area: snapflare_core::settings::RecordArea) -> String {
    use snapflare_core::settings::RecordArea;
    match (region, area) {
        (Some(r), _) => format!("Region {}x{}", r.width, r.height),
        (None, RecordArea::Monitor) if cfg!(windows) => "This monitor".to_owned(),
        (None, RecordArea::All) if cfg!(windows) => "All monitors".to_owned(),
        (None, _) => "Whole screen".to_owned(),
    }
}

/// How long a recording started from a picker waits, so what was under the
/// picker is repainted before the first frame and the dimmed frame stays
/// out of the clip.
const PICKER_SETTLE: Duration = Duration::from_millis(300);

/// What the person hears of a session's news while it records: a fallback,
/// a sound source gone or silenced, frames it can't keep up with, a disk
/// filling. The rest is the log's.
fn recording_notice(event: &SessionEvent) {
    use snapflare_core::record::contract::words_v;
    use snapflare_core::record::session::{drop_words, fallback_words, source_words};
    match event {
        SessionEvent::Fallback { why, encoder, .. } => {
            if let Some(words) = fallback_words(*why, *encoder) { notify("Snapflare: recording", words, false); }
        }
        SessionEvent::SourceDropped { source, why } => notify("Snapflare: recording", &drop_words(*source, *why), true),
        SessionEvent::SoundChanged { recorded, silenced } => {
            log!("snapflare: the recording's sound is now {recorded:?}");
            if let Some((source, d)) = silenced {
                let secs = d.as_secs_f32().ceil().max(1.0) as u32;
                let words = words_v::V_SILENCE.replacen('N', &secs.to_string(), 1).replace("<source>", source_words(*source));
                notify("Snapflare: recording", &words, false);
            }
        }
        SessionEvent::Overloaded { .. } => notify("Snapflare: recording", words_v::V_OVERLOADED, true),
        SessionEvent::DiskLow { free, needed, .. } => {
            log!("snapflare: the disk is filling: {free} bytes free, {needed} wanted");
            notify("Snapflare: the disk is filling", words_v::V_DISK_LOW, true);
        }
        _ => {}
    }
}

/// The start notice's line for a clip that began over a second after it
/// was planned to.
fn late_words(late: Duration) -> String { format!("Started {} s late", late.as_secs_f32().round().max(1.0) as u64) }

/// The sound a press asked for, as the session takes it.
fn sound_of(opts: RecordingOptions) -> Sound {
    match (opts.mic, opts.system_audio) {
        (false, false) => Sound::None,
        (true, false) => Sound::Mic,
        (false, true) => Sound::Pc,
        (true, true) => Sound::Both,
    }
}

/// A start's sound as the recorder's options.
fn options_of(sound: Sound) -> RecordingOptions {
    match sound {
        Sound::None => RecordingOptions::NONE,
        Sound::Mic => RecordingOptions::MIC_ONLY,
        Sound::Pc => RecordingOptions::SYSTEM_ONLY,
        Sound::Both => RecordingOptions::MIC_AND_SYS,
    }
}

/// The sound sources a session says it records, as options.
fn options_from(sources: &[Source]) -> RecordingOptions {
    RecordingOptions { mic: sources.contains(&Source::Mic), system_audio: sources.contains(&Source::PcSound) }
}

/// Starts a `RecSession` job; a start that fails answers on the job's own
/// channel as a recording that failed.
fn start_session(entry: snapflare_platform::wake::Entry<SessionJob>, job: SessionJob) {
    let failed = job.updates.clone();
    let _ = crate::wake::start_job(crate::wake::WorkerKind::RecSession, entry, job, move |why| {
        let _ = failed.send(RecUpdate { link: None, event: SessionEvent::Failed { why: FailWhy::Unknown, last_words: vec![why] } });
    });
}

/// The encoder probe as the loop sees it: the one channel every `RecProbe`
/// job and every session sends its cache's news on, the newest `Summary`
/// (what the probe cache file says now), and whether a probe is proving.
pub(super) struct ProbeView {
    tx: snapflare_platform::wake::WakingSender<snapflare_core::record::contract::ProbeResult>,
    rx: WakingReceiver<snapflare_core::record::contract::ProbeResult>,
    pub(super) summary: Option<snapflare_core::record::contract::ProbeResult>,
    pub(super) running: bool,
}

impl ProbeView {
    pub(super) fn new(waker: &snapflare_platform::wake::Waker) -> ProbeView {
        let (tx, rx) = snapflare_platform::wake::waking_channel(waker);
        ProbeView { tx, rx, summary: None, running: false }
    }

    /// Whether a monitor of the last recording that read the monitors had
    /// HDR on.
    pub(super) fn hdr_seen(&self) -> bool {
        matches!(self.summary, Some(snapflare_core::record::contract::ProbeResult::Summary { hdr_seen: Some(true), .. }))
    }
}

/// Where a recording is, as the loop sees it. A session is counted busy in
/// every one, so an update waits while FFmpeg still writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RecState {
    Starting,
    Recording,
    Stopping,
}

/// A recording session the loop started: its link once the first update
/// brings it, the commands asked before that (sent in order as it comes),
/// and what the notices and the REC panel need.
pub(super) struct RecordingSession {
    link: Option<SessionLink>,
    pending: Vec<SessionCmd>,
    rx: WakingReceiver<RecUpdate>,
    pub(super) state: RecState,
    region: Option<CaptureRect>,
    asked: RecordingOptions,
    /// Where the REC panel goes, decided at the press.
    panel_bounds: DesktopBounds,
    /// A GIF recording's naming. On Windows `Ended` brings the GIF the
    /// session made (or the MP4 it kept); elsewhere the MP4 a `Gif` job
    /// makes into the GIF.
    gif: Option<(PathBuf, String, snapflare_core::file_name::NameFacts)>,
    /// While it starts: when its current phase has run too long
    /// (`start_bound`), re-armed at each `Phase`.
    start_check: Option<Instant>,
    /// The pause words already shown: one toast per reason per recording.
    paused_told: Vec<&'static str>,
    /// The countdown's length (zero: none): the clip starts at its go.
    pub(super) countdown: Duration,
    /// A part ended before go and the next waits: the overlay says so.
    pub(super) waiting: bool,
    /// A point on the monitor the countdown's overlay goes on.
    pub(super) count_at: Option<(i32, i32)>,
    /// The click rings, from the go to the end, when Settings shows clicks.
    #[cfg(target_os = "windows")]
    rings: Option<crate::click_rings::ClickRings>,
    /// The sound sources the press asked for, and those the session says
    /// it records (`None` until `Started`).
    asked_sources: Vec<Source>,
    recorded: Option<Vec<Source>>,
    /// The chosen microphone (its id and its name), when the press asked
    /// for the microphone and Settings names one.
    mic: Option<(String, String)>,
    /// Without a region: one monitor or all of them, as picked.
    area: snapflare_core::settings::RecordArea,
}

/// The microphone list as the loop sees it: the `RecMics` jobs' one
/// channel, the newest list, and whether this run already said the chosen
/// microphone is not connected.
pub(super) struct MicsView {
    tx: snapflare_platform::wake::WakingSender<snapflare_core::record::contract::MicList>,
    rx: WakingReceiver<snapflare_core::record::contract::MicList>,
    /// The newest answer, for Settings' Microphone row.
    pub(super) list: Option<snapflare_core::record::contract::MicList>,
    /// A `RecMics` job is listing them now.
    pub(super) listing: bool,
    missing_told: bool,
}

impl MicsView {
    pub(super) fn new(waker: &snapflare_platform::wake::Waker) -> MicsView {
        let (tx, rx) = snapflare_platform::wake::waking_channel(waker);
        MicsView { tx, rx, list: None, listing: false, missing_told: false }
    }
}

/// Whether `list` was read and lacks the microphone `id`.
fn mic_missing(list: &snapflare_core::record::contract::MicList, id: &str) -> bool {
    matches!(list, snapflare_core::record::contract::MicList::Mics { devices, .. } if !devices.iter().any(|m| m.id == id))
}

/// The notice for a chosen microphone that is not connected.
fn mic_missing_words(name: &str) -> String {
    let name = if name.trim().is_empty() { "The chosen microphone" } else { name.trim() };
    format!("{name} (not connected), using the default")
}

/// The first hotkey start's notice for an upgrader whose hotkey records no
/// sound.
const HOTKEY_SILENT: &str = "Shortcut records with no sound. Pick Sound in the tray menu to change it.";

/// An upgrader's first one-monitor recording on a PC with more than one.
const AREA_UPGRADE: &str = "Recording just this monitor. To record all monitors, pick All screens at the bottom of the picker.";

/// How long a recording's start may stay in `phase` before it counts as
/// hung and is cancelled: each bound is the session's own watch in that
/// phase plus 2 s. `countdown` is the length of a recording's countdown.
pub(super) fn start_bound(phase: StartPhase, countdown: Duration) -> Duration {
    match phase {
        StartPhase::Launching => Duration::from_secs(17),
        StartPhase::Spawned { .. } => Duration::from_secs(22),
        StartPhase::WaitingForShare => Duration::from_secs(92) + snapflare_core::record::contract::WAYLAND_FIRST_FRAME,
        StartPhase::Counting => countdown + Duration::from_secs(2),
    }
}

impl RecordingSession {
    /// Sends `cmd` to the session, or keeps it until the link comes.
    pub(super) fn send(&mut self, cmd: SessionCmd) {
        match &self.link {
            Some(link) => { link.send(cmd); }
            None => self.pending.push(cmd),
        }
    }

    /// The session's link: every command asked before it goes, in order.
    fn take_link(&mut self, link: SessionLink) {
        for cmd in self.pending.drain(..) { link.send(cmd); }
        self.link = Some(link);
    }

    /// What the binary needs to see the session through after the loop.
    pub(super) fn into_ended(self) -> crate::tray_loop::EndedSession {
        crate::tray_loop::EndedSession { rx: self.rx, link: self.link, pending: self.pending }
    }

    /// Tests: a whole-screen MP4 session recording through `link`.
    #[cfg(test)]
    pub(super) fn fake(link: SessionLink, rx: WakingReceiver<RecUpdate>) -> RecordingSession {
        RecordingSession::new(Some(link), rx, RecState::Recording, None, RecordingOptions::NONE,
                              DesktopBounds::new(0, 0, 1920, 1080), None)
    }

    fn new(link: Option<SessionLink>, rx: WakingReceiver<RecUpdate>, state: RecState, region: Option<CaptureRect>,
           asked: RecordingOptions, panel_bounds: DesktopBounds,
           gif: Option<(PathBuf, String, snapflare_core::file_name::NameFacts)>) -> RecordingSession {
        RecordingSession {
            link, pending: Vec::new(), rx, state, region, asked, panel_bounds, gif, start_check: None,
            paused_told: Vec::new(), countdown: Duration::ZERO, waiting: false, count_at: None,
            #[cfg(target_os = "windows")]
            rings: None,
            asked_sources: sound_of(asked).sources(), recorded: None, mic: None,
            area: snapflare_core::settings::RecordArea::Monitor,
        }
    }

    /// The sound the recording takes, in words: what the session says it
    /// records once it went, before that what the press asked for.
    pub(super) fn sound_line(&self) -> String {
        snapflare_core::record::contract::sound_words(&self.asked_sources,
                                                      self.recorded.as_deref().unwrap_or(&self.asked_sources))
    }

    /// The line under the countdown's number: the sound.
    pub(super) fn count_line(&self) -> Option<String> { Some(self.sound_line()) }

    /// A pause's toast, the first time its reason pauses this recording (a
    /// Linux lock latch's new sequence, sharing the lock's words, is none).
    fn pause_toast(&mut self, reason: snapflare_core::record::contract::PauseReason) -> Option<&'static str> {
        let words = snapflare_core::record::session::pause_words(reason);
        if self.paused_told.contains(&words) { return None; }
        self.paused_told.push(words);
        Some(words)
    }
}

impl TrayApp {
    /// Record as `want`, from the tray.
    pub(super) fn set_record_format(&mut self, want: snapflare_core::settings::RecordFormat) {
        if self.settings.record_format() == want { return; }
        let p = patch_of(&self.settings, |s| s.set_record_format(want));
        self.store_patch(p);
    }

    /// Every recording starts here, from the tray's Record (`settle`: the
    /// menu must be gone first, or the area gets picked over a picture of
    /// it) or the record shortcut: freeze the desktop and open the record
    /// picker, where a region is dragged (or a window clicked), or Screen
    /// or All screens picked. The sound asked at the press waits in
    /// `pending_record` until the pick is confirmed, and `start_from_pick`
    /// starts the recording then.
    pub(super) fn open_record_picker(&mut self, opts: RecordingOptions, route: StartRoute, settle: bool) {
        if self.refuse_if_recording_busy() { return; }
        if self.capturing() || self.overlay.is_some() { return; }
        let _ = self.start_grab(super::capture::GrabFor::RecordPicker(opts, route), settle);
    }

    /// The record picker over the screens a grab read.
    pub(super) fn record_picker_grabbed(&mut self, loop_target: &ActiveEventLoop, asked: (RecordingOptions, StartRoute),
                                        found: std::result::Result<snapflare_platform::jobs::Grabbed, String>) {
        match found {
            Ok(snapflare_platform::jobs::Grabbed { shot, windows, dimmed }) => {
                #[cfg(target_os = "windows")]
                dismiss_shell_popups();
                self.overlay_desktop = Some(shot.desktop_bounds());
                self.pending_record = Some(asked);
                let geom = shot.geometry();
                match Overlay::new_for_region_record(loop_target, geom, shot.bitmap, dimmed, self.settings.clone()) {
                    Ok(mut ov) => {
                        ov.set_display_map(shot.map);
                        ov.set_windows(windows);
                        self.overlay = Some(ov);
                    }
                    Err(e) => {
                        self.pending_record = None;
                        log!("record picker: {e}");
                        notify("Snapflare: recording failed", &format!("Couldn't open the record picker: {e}"), true);
                    }
                }
            }
            Err(e) => {
                // No frozen desktop means nothing to pick on. Falling back to
                // recording the whole screen would record something nobody
                // picked, so this stops here.
                log!("record picker, screen capture: {e}");
                notify("Snapflare: recording failed",
                    &format!("The screen couldn't be read, so there was nothing to pick an area on: {e}"), true);
            }
        }
    }

    /// Starts the recording for a confirmed pick: a region (virtual-screen
    /// device pixels, kept inside the desktop it was picked on and evened
    /// for H.264), a monitor or all of them.
    pub(super) fn start_from_pick(&mut self, pick: crate::editor::RecordPick, loop_target: &ActiveEventLoop) {
        // The record picker kept the sound of its press; the capture
        // window's Record records the tray's Sound.
        let (opts, route) = self.pending_record.take()
            .unwrap_or_else(|| (options_of(start_sound(StartRoute::CaptureWindow, &self.settings)), StartRoute::CaptureWindow));
        let region = matches!(pick, crate::editor::RecordPick::Region(_));
        if region && self.overlay_desktop.is_none() {
            notify("Snapflare: recording failed", "The screen the region was picked on is no longer known.", true);
            return;
        }
        let Some(covers) = covers_of(pick, self.overlay_desktop) else {
            notify("Snapflare: region too small",
                "Pick a larger area. A recording needs at least 16x16 pixels.", true);
            return;
        };
        self.start_recording(opts, loop_target, covers, route);
    }

    /// Recording, or still making the last recording's GIF.
    pub(super) fn recording_busy(&self) -> bool {
        self.rec.is_some() || self.gif_job.is_some() || self.session_making_gif()
    }

    /// A stopped GIF recording whose finish is making its GIF from the work
    /// file (Windows; elsewhere a `Gif` job makes it).
    pub(super) fn session_making_gif(&self) -> bool {
        self.remux.iter().any(|r| r.finish.is_some_and(|f| f.gif))
    }

    /// Say why a recording can't start now, if it can't. `true` refused.
    /// A recording still being finished (not a GIF) never holds the next
    /// one up.
    pub(super) fn refuse_if_recording_busy(&self) -> bool {
        if self.rec.as_ref().is_some_and(|s| s.state == RecState::Stopping) {
            // The words of M's `RecSession` row's refusal.
            notify("Snapflare: recording", "Finishing the last recording...", false);
            true
        } else if self.rec.is_some() {
            notify("Snapflare: already recording",
                "Stop the current recording before starting another one.", true);
            true
        } else if self.gif_job.is_some() || self.session_making_gif() {
            notify("Snapflare: making a GIF",
                "The last recording is still becoming a GIF. It takes a moment.", false);
            true
        } else { false }
    }

    /// Make a finished GIF recording's MP4 into the GIF, on a `Gif` job.
    /// The tray shows it is busy until it answers.
    pub(super) fn start_gif_job(&mut self, plan: GifPlan) {
        let (answer, rx) = snapflare_platform::wake::waking_channel(&self.waker);
        let stop = snapflare_platform::child_api::CancelFlag::new();
        let job = snapflare_platform::jobs::GifJob {
            what: GifReq::FromMp4 { mp4: plan.work }, folder: plan.dir, pattern: plan.pattern, facts: plan.facts,
            stop: stop.clone(), answer,
        };
        start_gif(self.workers.gif, job);
        self.gif_job = Some(GifRunning { rx, stop });
        self.show_converting(true);
        notify("Snapflare: making the GIF", "The recording stopped; the GIF follows in a moment.", false);
    }

    /// The tray's look while a GIF is being made.
    fn show_converting(&mut self, on: bool) {
        let Some(t) = &self.tray else { return };
        let _ = t.set_tooltip(&self.tooltip_now());
        t.set_converting(on);
    }

    /// The tray icon's hover text now: what is being finished, else the
    /// capture key.
    pub(super) fn tooltip_now(&self) -> String {
        if let (true, Some(label)) = (self.closing(), self.recording_work()) {
            format!("Snapflare is quitting. {label}")
        } else if self.gif_job.is_some() || self.session_making_gif() {
            "Snapflare: making a GIF...".to_owned()
        } else if self.finishing_recording() {
            format!("Snapflare: {}", crate::tray_menu::FINISHING)
        } else {
            tray_tooltip(&self.settings)
        }
    }

    fn refresh_tooltip(&self) {
        if let Some(t) = &self.tray { let _ = t.set_tooltip(&self.tooltip_now()); }
    }

    /// A stopped recording (not a GIF) is being finished on the queue.
    pub(super) fn finishing_recording(&self) -> bool {
        self.remux.iter().any(|r| r.finish.is_some_and(|f| !f.gif))
    }

    /// The tray menu's Record row: where the recording is.
    pub(super) fn record_row(&self) -> crate::tray_menu::RecordRow {
        use crate::tray_menu::RecordRow;
        let counting = self.countdown.is_some_and(|c| c.kind == crate::schedule::CountdownKind::Recording);
        match self.rec.as_ref().map(|s| s.state) {
            Some(RecState::Starting) if counting => RecordRow::Counting,
            Some(RecState::Starting) => RecordRow::Starting,
            Some(RecState::Recording) => RecordRow::Recording,
            Some(RecState::Stopping) => RecordRow::Stopping,
            None if self.gif_job.is_some() || self.session_making_gif() => RecordRow::MakingGif,
            None => RecordRow::Idle,
        }
    }

    /// Cancel the GIF being made; its MP4 is kept.
    pub(super) fn cancel_gif(&mut self) {
        if let Some(job) = &self.gif_job { job.stop.cancel(); }
        for r in self.remux.iter().filter(|r| r.finish.is_some_and(|f| f.gif)) { r.cancel.cancel(); }
    }

    /// The GIF job's answer, once it has one.
    pub(super) fn poll_gif_job(&mut self) {
        use std::sync::mpsc::TryRecvError;
        let Some(job) = &self.gif_job else { return };
        let failed = |error: &str| GifFailWhy::Error { text: error.into(), kept: None };
        let result = match job.rx.try_recv() {
            Ok(r) => r,
            Err(TryRecvError::Empty) => return,
            // The worker died without an answer: its MP4 is in the work
            // folder, swept to recordings on the next start.
            Err(TryRecvError::Disconnected) => GifEvent::Failed { entry: None, why: failed("the GIF worker stopped") },
        };
        self.gif_job = None;
        self.show_converting(false);
        match result {
            GifEvent::Saved { path, .. } => {
                notify_saved("Snapflare: GIF saved", &saved_clip_notice(&path), false, &path);
                self.last_recording = Some(path);
            }
            // Only the quit-now answer, which this build never asks for, and
            // a park, which this build's GIF job never sends.
            GifEvent::Stopped { .. } | GifEvent::Waiting { .. } => {}
            GifEvent::Failed { why: GifFailWhy::Error { text: error, kept }, .. } => {
                let cancelled = error == "cancelled";
                let body = match &kept {
                    Some(p) if cancelled => format!("Cancelled. The recording is kept as {}.", p.display()),
                    Some(p) => format!("{error}\n\nThe recording is kept as {}.", p.display()),
                    None => format!("{error}\n\nThe recording is kept and moves to your recordings folder on the next start."),
                };
                notify("Snapflare: GIF not made", &body, !cancelled);
                if let Some(p) = kept { self.last_recording = Some(p); }
            }
        }
    }

    /// The recording hotkey: open the record picker, or stop the recording
    /// running (before go, cancel it).
    ///
    /// It records the tray's Sound, which the REC panel and the countdown
    /// name, so the key gives the file the menu would. An upgrader whose
    /// saved Sound was on keeps it silent until they pick a Sound.
    pub(super) fn toggle_recording(&mut self) {
        if self.rec.as_ref().is_some_and(|s| s.state != RecState::Stopping) {
            self.stop_recording();
        } else if self.recording_busy() {
            self.refuse_if_recording_busy();
        } else {
            let sound = self.hotkey_sound();
            self.open_record_picker(options_of(sound), StartRoute::Hotkey, false);
        }
    }

    /// The sound a hotkey start takes; while it records none for an
    /// upgrader, its first start says so, once.
    fn hotkey_sound(&mut self) -> Sound {
        if !self.settings.hotkey_follows_sound() && self.settings.record_hotkey_notice_pending {
            notify("Snapflare: recording", HOTKEY_SILENT, false);
            let p = patch_of(&self.settings, |s| s.record_hotkey_notice_pending = false);
            self.store_patch(p);
        }
        start_sound(StartRoute::Hotkey, &self.settings)
    }

    /// A pick on the tray's Sound, the value it had or not: the Sound kept,
    /// and the record hotkey follows it from now on.
    pub(super) fn sound_touched(&mut self, sound: RecordingOptions) {
        let name = sound_name(sound);
        let p = patch_of(&self.settings, |s| {
            s.record_sound = name.to_owned();
            s.record_hotkey_follows_sound = Some(true);
        });
        self.store_patch(p);
    }

    /// Starts a `RecSession` recording what `covers` picked (a region, a
    /// monitor or every one) with the sound sources in `opts`, into the
    /// recordings folder under the file name pattern. A GIF recording is silent; on Windows
    /// its session makes the GIF from the recording's work file when it
    /// stops, elsewhere it goes to a work folder as an MP4 that a `Gif` job
    /// makes into the GIF. From the press a small floating panel says it is
    /// starting with a Cancel button, and once it is going shows a red dot,
    /// the time and a Stop button, a one-click way to end it.
    pub(super) fn start_recording(&mut self, opts: RecordingOptions, loop_target: &ActiveEventLoop,
                                  covers: Covers, route: StartRoute) {
        // The capture window's Record button can be pressed while another
        // recording runs, so a refusal has to be said, not just logged.
        if self.refuse_if_recording_busy() { return; }
        let region = covers.region();
        // One countdown at a time.
        let countdown = Duration::from_secs(u64::from(self.settings.record_countdown));
        if !countdown.is_zero() && self.countdown.is_some() {
            notify("Snapflare: recording not started", "A countdown is already running.", false);
            return;
        }
        let dir = self.folders.recordings.clone();
        let (w, h) = region.map(|r| (r.width, r.height)).unwrap_or((0, 0));
        let facts = snapflare_core::file_name::NameFacts::at(Local::now(), w, h);
        let gif = self.settings.record_format() == snapflare_core::settings::RecordFormat::Gif;
        // A GIF has no sound.
        let asked = if gif { RecordingOptions::NONE } else { opts };
        let pattern = self.settings.file_name_pattern.clone();
        let (updates, rx) = snapflare_platform::wake::waking_channel(&self.waker);
        self.next_session += 1;
        // The session decides the folder as it writes; a GIF's is the kept one.
        let folder = super::prefs::write_folder(&self.settings.recordings_directory, &dir, self.folders.videos.as_deref());
        // The encoders the probe proved, best first, then the processor's;
        // before its first answer, the processor's alone. A counted
        // recording takes only those that key its go where it is asked.
        self.poll_rec_probe();
        let ladder = snapflare_core::record::probe::ladder(self.rec_probe.summary.as_ref(), self.settings.record_encoder(),
                                                           !countdown.is_zero(), snapflare_core::run::WallTime::now());
        let first = ladder.first().copied().unwrap_or(snapflare_core::record::probe::CPU);
        let mut profile = snapflare_core::record::args::Profile::from_settings(&self.settings, first.kind, first.proven);
        // The picker's Screen or All screens: the area as picked, the
        // monitor the one holding the picked point.
        profile.area = covers.area(profile.area);
        let (at, profile_area) = (covers.at(), profile.area);
        // The microphone Settings chose (empty: the default as it is now).
        let mic_id = self.settings.record_mic_id.trim().to_owned();
        let mic = (asked.mic && !mic_id.is_empty()).then(|| (mic_id, self.settings.record_mic_name.clone()));
        let job = SessionJob {
            session: SessionId(self.next_session), profile, ladder, probe: Some(self.rec_probe.tx.clone()), folder,
            pattern: pattern.clone(), facts: facts.clone(), sound: sound_of(asked), route, area: region, at, gif,
            // Every start comes from a picker now: the picker has closed,
            // but what was under it still has to be repainted.
            settle: PICKER_SETTLE,
            countdown: (!countdown.is_zero()).then_some(countdown), mic: mic.as_ref().map(|(id, _)| id.clone()),
            updates,
        };
        start_session(self.workers.rec_session, job);
        // A record press is one of the probe's triggers.
        self.push_rec_probe();
        // A chosen microphone is looked for, so one not connected is said.
        if mic.is_some() { self.push_rec_mics(); }
        let mut s = RecordingSession::new(None, rx, RecState::Starting, region, asked,
                                          self.indicator_bounds(loop_target, region), gif.then_some((dir, pattern, facts)));
        s.countdown = countdown;
        s.mic = mic;
        s.area = profile_area;
        // The overlay goes on the recorded monitor: the region's, the one
        // the session reads, or the pointer's for all monitors.
        s.count_at = region.map(|r| (r.x + r.width as i32 / 2, r.y + r.height as i32 / 2)).or(at)
            .or_else(|| snapflare_platform::window_walk::monitor_point(false));
        let bounds = s.panel_bounds;
        self.rec = Some(s);
        // From the press the REC panel says "Starting the recording..." with
        // a Cancel button, until the session says Started (also during a
        // countdown, beside its overlay).
        self.show_rec_panel(loop_target, region, bounds, true);
        // A UAC prompt's secure desktop going away retries a paused
        // recording at once: heard while a recording runs, never at idle.
        #[cfg(target_os = "windows")]
        if let Some(signals) = &self.signals { signals.send(SignalsCmd::DesktopSwitch(true)); }
        if !countdown.is_zero() {
            use crate::schedule::{Countdown, CountdownKind};
            self.countdown = Some(Countdown::start(CountdownKind::Recording, countdown, Instant::now()));
            if let Some(t) = &self.tray { t.set_pending(true); }
        }
    }

    /// What the session's news before go does to its countdown: a part's
    /// first try counts the whole count again (the session's go is on that
    /// try's own base) and ends a wait for the screen; a pause before go
    /// shows the wait and lets the start check be (the next try's phase
    /// re-arms it); a fallback holds the number until its attempt's go.
    fn count_news(&mut self, event: &SessionEvent, now: Instant) {
        use crate::schedule::{Countdown, CountdownKind};
        let Some(s) = self.rec.as_mut().filter(|s| s.state == RecState::Starting) else { return };
        let count = s.countdown;
        match *event {
            SessionEvent::Phase { phase, .. } => {
                s.waiting = false;
                if phase == (StartPhase::Spawned { attempt: 1 }) {
                    if let Some(c) = self.recording_count() { *c = Countdown::start(CountdownKind::Recording, count, now); }
                }
            }
            SessionEvent::Paused { .. } => {
                s.waiting = true;
                s.start_check = None;
            }
            SessionEvent::Fallback { go: Some(go), .. } => {
                if let Some(c) = self.recording_count() { c.rearm(go, now); }
            }
            _ => {}
        }
    }

    /// What the session says it records: the sources that opened at
    /// `Started`, then each change, shown on the REC panel. Only the
    /// session's word counts, never the setting.
    fn sound_news(&mut self, event: &SessionEvent) {
        let Some(s) = self.rec.as_mut() else { return };
        match event {
            SessionEvent::Started { sources, .. } => {
                s.recorded = Some(sources.iter().copied().filter(|&x| x != Source::Screen).collect());
            }
            SessionEvent::SoundChanged { recorded, .. } => s.recorded = Some(recorded.clone()),
            SessionEvent::SourceDropped { source, .. } => {
                if let Some(r) = s.recorded.as_mut() { r.retain(|x| x != source); }
            }
            _ => return,
        }
        let line = s.sound_line();
        if let Some(v) = self.recording_view.as_mut() { v.set_sound(line); }
    }

    /// Starts a `RecMics` job: the microphones as Windows lists them now
    /// (a record press with a chosen microphone, and Settings' Microphone
    /// row when it opens). A newer job replaces one still listing.
    pub(crate) fn push_rec_mics(&mut self) {
        use snapflare_core::record::contract::MicList;
        let job = snapflare_platform::jobs::MicsJob { answer: self.rec_mics.tx.clone() };
        self.rec_mics.listing = true;
        let failed = job.answer.clone();
        let _ = crate::wake::start_job(crate::wake::WorkerKind::RecMics, self.workers.rec_mics, job, move |why| {
            let _ = failed.send(MicList::Failed { why });
        });
    }

    /// The microphone list's answers as they come: the newest kept, and a
    /// recording whose chosen microphone is not in it says, once a run,
    /// that the default records.
    pub(super) fn poll_rec_mics(&mut self) {
        let mut got = false;
        while let Ok(list) = self.rec_mics.rx.try_recv() {
            if let snapflare_core::record::contract::MicList::Failed { why } = &list {
                log!("snapflare: the microphones could not be listed: {why}");
            }
            self.rec_mics.list = Some(list);
            self.rec_mics.listing = false;
            got = true;
        }
        if !got || self.rec_mics.missing_told { return; }
        let (Some(list), Some((id, name))) = (&self.rec_mics.list, self.rec.as_ref().and_then(|s| s.mic.as_ref())) else { return };
        if mic_missing(list, id) {
            self.rec_mics.missing_told = true;
            notify("Snapflare: recording", &mic_missing_words(name), true);
        }
    }

    /// A recording's countdown, if one runs.
    fn recording_count(&mut self) -> Option<&mut crate::schedule::Countdown> {
        self.countdown.as_mut().filter(|c| c.kind == crate::schedule::CountdownKind::Recording)
    }

    /// The recording went or ended: its countdown and overlay go.
    fn end_recording_count(&mut self) {
        if self.recording_count().is_some() { self.end_countdown(); }
    }

    /// Raw mouse input on or off for the click rings.
    #[cfg(target_os = "windows")]
    fn hear_clicks(&self, on: bool) {
        if let Some(s) = &self.signals { s.send(SignalsCmd::Clicks(on)); }
    }

    /// A click while the recording shows its clicks: a ring where it went,
    /// at its monitor's scale.
    #[cfg(target_os = "windows")]
    pub(super) fn show_click(&mut self, loop_target: &ActiveEventLoop, x: i32, y: i32) {
        let Some(rings) = self.rec.as_mut().and_then(|s| s.rings.as_mut()) else { return };
        let scale = loop_target.available_monitors().find(|m| {
            let (p, s) = (m.position(), m.size());
            (p.x..p.x + s.width as i32).contains(&x) && (p.y..p.y + s.height as i32).contains(&y)
        }).map_or(1.0, |m| m.scale_factor() as f32);
        rings.show(x, y, scale, Instant::now());
    }

    /// The rings' fade, stepped on every pass while one shows.
    #[cfg(target_os = "windows")]
    pub(super) fn tick_rings(&mut self) {
        if let Some(r) = self.rec.as_mut().and_then(|s| s.rings.as_mut()) { r.tick(Instant::now()); }
    }

    /// When a ring's fade next steps.
    pub(super) fn rings_frame_at(&self, now: Instant) -> Option<Instant> {
        #[cfg(target_os = "windows")]
        return self.rec.as_ref().and_then(|s| s.rings.as_ref()).and_then(|r| r.next_frame_change(now));
        #[cfg(not(target_os = "windows"))]
        { let _ = now; None }
    }

    /// A lock, sleep, wake, clock, desktop or display notice for the
    /// recording, if one runs; it decides what the notice means in its stage.
    #[cfg(target_os = "windows")]
    pub(super) fn tell_recording(&mut self, cmd: SessionCmd) {
        if let Some(s) = self.rec.as_mut() { s.send(cmd); }
    }

    /// What the recording session said: its link, its start, and its end.
    pub(super) fn drain_recording(&mut self, loop_target: &ActiveEventLoop) {
        loop {
            let Some(s) = self.rec.as_mut() else { return };
            let update = match s.rx.try_recv() {
                Ok(u) => u,
                Err(std::sync::mpsc::TryRecvError::Empty) => return,
                // The session's thread ended with no last word.
                Err(std::sync::mpsc::TryRecvError::Disconnected) => RecUpdate {
                    link: None, event: SessionEvent::Failed { why: FailWhy::Panicked, last_words: vec!["the recording stopped unexpectedly".into()] },
                },
            };
            if let Some(link) = update.link { s.take_link(link); }
            self.count_news(&update.event, Instant::now());
            self.sound_news(&update.event);
            let Some(s) = self.rec.as_mut() else { return };
            match update.event {
                // Each phase of the start gets its own bound from now.
                SessionEvent::Phase { phase, .. } if s.state == RecState::Starting => {
                    s.start_check = Some(Instant::now() + start_bound(phase, s.countdown));
                }
                SessionEvent::Started { sources, dropped, late_by, .. } => {
                    s.start_check = None;
                    if s.state == RecState::Starting { s.state = RecState::Recording; }
                    let (region, asked) = (s.region, s.asked);
                    self.end_recording_count();
                    // What the session wrote of the monitors before its
                    // spawn came first on the probe's channel.
                    self.poll_rec_probe();
                    self.recording_started(loop_target, region, asked, options_from(&sources), &dropped, late_by);
                }
                event if event.is_terminal() => {
                    let Some(s) = self.rec.take() else { return };
                    self.recording_ended(s, event);
                }
                SessionEvent::Paused { reason, part } => {
                    log!("snapflare: the recording paused after part {part}: {reason:?}");
                    // The REC panel says why and its clock stands still.
                    let why = snapflare_core::record::session::pause_words(reason);
                    if let Some(v) = self.recording_view.as_mut() { v.set_paused(Some(why)); }
                    if let Some(words) = s.pause_toast(reason) { notify("Snapflare: recording", words, false); }
                }
                SessionEvent::Resumed { part } => {
                    log!("snapflare: the recording goes on with part {part}");
                    if let Some(v) = self.recording_view.as_mut() { v.set_paused(None); }
                }
                event => recording_notice(&event),
            }
        }
    }

    /// When the recording still starting has been in its phase too long.
    pub(super) fn recorder_start_check_at(&self) -> Option<Instant> {
        self.rec.as_ref().filter(|s| s.state == RecState::Starting).and_then(|s| s.start_check)
    }

    /// The start check's deadline: a start that hung in its phase is
    /// cancelled. It stays `Starting`, and so busy, until the session
    /// answers the cancel.
    pub(super) fn check_recorder_start(&mut self, now: Instant) {
        let Some(s) = self.rec.as_mut().filter(|s| s.state == RecState::Starting) else { return };
        if s.start_check.is_none_or(|t| t > now) { return; }
        s.start_check = None;
        s.send(SessionCmd::Cancel);
        log!("snapflare: the recording's start hung; cancelled");
        notify("Snapflare: recording failed", "The recording couldn't start.", true);
    }

    /// The session's last word: the tray and the REC panel let go, then the
    /// saved notice, the GIF, or what went wrong. A GIF recording ended by
    /// Quit kept its MP4 in the recordings folder and becomes no GIF.
    pub(super) fn recording_ended(&mut self, s: RecordingSession, event: SessionEvent) {
        use snapflare_core::record::contract::{words_v, EndWhy};
        if let Some(t) = &self.tray { t.set_recording(false); }
        self.recording_view = None;
        // Its countdown, overlay and click rings go with it.
        self.end_recording_count();
        #[cfg(target_os = "windows")]
        if s.rings.is_some() { self.hear_clicks(false); }
        #[cfg(target_os = "windows")]
        if let Some(signals) = &self.signals { signals.send(SignalsCmd::DesktopSwitch(false)); }
        let asked_to_stop = s.state == RecState::Stopping;
        match event {
            // The file goes to the finish queue: the next recording can
            // start at once, and its saved notice follows the finish.
            SessionEvent::Ended { job: FinishJob::Queue { entry }, why, .. } => {
                match why {
                    EndWhy::DiskStop => notify("Snapflare: recording stopped", words_v::V_DISK_STOP, true),
                    EndWhy::EncoderDied => notify("Snapflare: recording stopped unexpectedly", words_v::V_ENCODER_DIED, true),
                    EndWhy::PausedTooLong => notify("Snapflare: recording stopped", words_v::V_PAUSED_TOO_LONG, true),
                    _ => {}
                }
                self.start_finish(entry, s.gif.is_some());
            }
            // Quit now or the session's end: the next start finishes it.
            SessionEvent::Ended { job: FinishJob::Kept { .. }, .. } => {
                log!("snapflare: the recording is kept for the next start to finish");
            }
            SessionEvent::Ended { job: FinishJob::Placed { path }, why, .. } => match s.gif {
                Some((dir, pattern, facts)) if why != snapflare_core::record::contract::EndWhy::Quit => {
                    if why == snapflare_core::record::contract::EndWhy::EncoderDied {
                        notify("Snapflare: recording stopped unexpectedly",
                               "The encoder stopped by itself; what it recorded becomes the GIF.", true);
                    }
                    self.start_gif_job(GifPlan { work: path, dir, pattern, facts });
                }
                _ => {
                    if let Some(used) = path.parent() { self.wrote_into(used, &self.folders.recordings); }
                    notify_saved("Snapflare: recording saved", &saved_clip_notice(&path), false, &path);
                    self.last_recording = Some(path);
                }
            },
            SessionEvent::Failed { why, last_words } => {
                if let FailWhy::Output { folder } = &why { self.wrote_into(folder, &self.folders.recordings); }
                let why = last_words.join("\n");
                if s.state == RecState::Starting {
                    report_recording_problem("Snapflare: recording failed", why);
                } else if !asked_to_stop {
                    log!("The recording ended by itself: {why}");
                    notify("Snapflare: recording stopped unexpectedly", &why, true);
                } else if s.gif.is_some() {
                    notify("Snapflare: recording not saved", &why, true);
                } else {
                    // The person thought this was recording, and there is no
                    // usable file, so they hear about it.
                    report_recording_problem("Snapflare: recording not saved", why);
                }
            }
            _ => {}
        }
    }

    /// The session is recording: mark the tray, float the REC panel where
    /// it is safe, and say what is being recorded and how to stop it.
    fn recording_started(&mut self, loop_target: &ActiveEventLoop, region: Option<CaptureRect>,
                         asked: RecordingOptions, effective: RecordingOptions,
                         dropped: &[(Source, snapflare_core::record::contract::DropReason)], late_by: Option<Duration>) {
        let gif = self.rec.as_ref().is_some_and(|s| s.gif.is_some());
        // Clicks show as rings from the go to the end.
        #[cfg(target_os = "windows")]
        if self.settings.record_clicks {
            if let Some(s) = self.rec.as_mut() {
                s.rings = crate::click_rings::ClickRings::new();
                if s.rings.is_some() { self.hear_clicks(true); }
            }
        }
        let bounds = self.rec.as_ref().map(|s| s.panel_bounds).unwrap_or_else(|| self.indicator_bounds(loop_target, region));
        let saving_to = self.folders.recordings.clone();
        // The notice describes the file as it will be: sound is best-effort,
        // and a recording without a reachable audio server still gets its
        // video, so promising a track that is not there would mislead.
        let sound = if gif { "GIF, no sound".to_owned() } else { audio_label_for(effective).to_string() };
        // A source that would not open is named with what to do about it.
        let dropped = if dropped.is_empty() {
            audio_downgrade_note(asked, effective)
        } else {
            let words: Vec<String> = dropped.iter()
                .map(|(source, why)| snapflare_core::record::session::drop_words(*source, *why)).collect();
            format!("\n{}", words.join("\n"))
        };
        let area = self.rec.as_ref().map_or(self.settings.record_area(), |s| s.area);
        let scope = scope_words(region, area);
        // A monitor in the picture has HDR on (until a real HDR display
        // proves the look).
        let dropped = if self.rec_probe.hdr_seen() {
            format!("{dropped}\n{}", snapflare_core::record::contract::words_v::V_HDR_WASHED)
        } else {
            dropped
        };
        let dropped = match late_by {
            Some(late) => format!("{dropped}\n{}", late_words(late)),
            None => dropped,
        };
        // An upgrader's first one-monitor recording on a PC with more than
        // one says it records just this one, once.
        let one_of_many = region.is_none() && area == snapflare_core::settings::RecordArea::Monitor
            && loop_target.available_monitors().count() > 1;
        let dropped = if one_of_many && self.settings.record_area_notice_pending {
            let p = patch_of(&self.settings, |s| s.record_area_notice_pending = false);
            self.store_patch(p);
            format!("{dropped}\n{AREA_UPGRADE}")
        } else {
            dropped
        };
        log!("recording {scope}, {sound}");
        if let Some(t) = &self.tray { t.set_recording(true); }
        // The panel shown at the press starts its clock; a panel the system
        // refused then is tried once more.
        match self.recording_view.as_mut() {
            Some(v) => v.started(),
            None => self.show_rec_panel(loop_target, region, bounds, false),
        }
        let how_to_stop = if self.recording_view.is_some() {
            "Stop it with the floating STOP button, which stays out of the video, or from the tray menu."
        } else {
            "Stop it from the tray menu."
        };
        notify("Snapflare: recording started",
            &format!("{scope} - {sound}{dropped}\nSaving to {}\n\n{how_to_stop}", saving_to.display()),
            true);
    }

    /// Floats the REC panel clear of the recorded area, where it can stay
    /// out of the video.
    ///
    /// Windows and macOS keep the panel out of screen recordings by
    /// themselves; placing it off the region also keeps it from covering
    /// what is being recorded. X11 has no such exclusion, so there the
    /// panel only appears when it fits wholly outside a region (never for
    /// the whole screen). On Wayland the compositor places windows as it
    /// likes and the ScreenCast stream excludes nothing, so there is no
    /// panel at all. If the system refuses the window, the tray menu is
    /// still there to stop the recording.
    fn show_rec_panel(&mut self, loop_target: &ActiveEventLoop, region: Option<CaptureRect>, bounds: DesktopBounds,
                      starting: bool) {
        // At the scale of the screen it lands on: placed once at 100 % to find
        // that screen, then at its scale, the size the panel opens at there.
        let place = |s: f32| indicator_placement(bounds, region, crate::recording_indicator::size_at(s), snapflare_core::dpi::to_device(24.0, s));
        let first = place(1.0);
        let s = snapflare_core::dpi::sanitize_scale(crate::chrome::scale_at((first.x + 1, first.y + 1)) as f32);
        let spot = if s == 1.0 { first } else { place(s) };
        let stays_out_of_video = cfg!(not(target_os = "linux"))
            || (region.is_some() && spot.clear_of_region && !snapflare_platform::session::is_wayland());
        if stays_out_of_video {
            let sound = self.rec.as_ref().map_or_else(|| "No sound".to_owned(), RecordingSession::sound_line);
            match RecordingIndicator::new_at(loop_target, (spot.x, spot.y), sound, starting) {
                Ok(v) => self.recording_view = Some(v),
                Err(e) => log!("REC panel not shown ({e}); the tray menu stops the recording."),
            }
        } else if cfg!(target_os = "linux") {
            log!("REC panel left out: on this Linux desktop it would be in the video. The tray menu stops the recording.");
        }
    }

    /// The desktop area the REC panel is placed in. With a region, that is
    /// the desktop the region was picked on, so the panel can keep clear
    /// of it. Without one there is nothing to keep clear of, and the panel
    /// goes to the top right of the primary monitor as it always has.
    pub(super) fn indicator_bounds(&self, loop_target: &ActiveEventLoop, region: Option<CaptureRect>) -> DesktopBounds {
        if let (Some(_), Some(picked_on)) = (region, self.overlay_desktop) {
            return picked_on;
        }
        let monitor = loop_target.primary_monitor().or_else(|| loop_target.available_monitors().next());
        let size = monitor.map_or(winit::dpi::PhysicalSize::new(1920, 1080), |m| m.size());
        DesktopBounds::new(0, 0, size.width, size.height)
    }

    /// Asks the session to end the recording and finish its file, and
    /// closes the REC panel; the session's `Ended` says where the file is.
    /// A recording still starting ends before it records.
    pub(super) fn stop_recording(&mut self) {
        let Some(s) = self.rec.as_mut() else { return };
        if s.state == RecState::Stopping { return; }
        s.send(SessionCmd::Stop);
        s.state = RecState::Stopping;
        self.recording_view = None;
        // before go: the count's overlay goes at once
        self.end_recording_count();
    }

    /// The REC panel's Cancel, before `Started`: the session cancels the
    /// start (no file, no entry) and the panel and any count go.
    pub(super) fn cancel_recording_start(&mut self) {
        let Some(s) = self.rec.as_mut().filter(|s| s.state == RecState::Starting) else { return };
        s.send(SessionCmd::Cancel);
        s.state = RecState::Stopping;
        self.recording_view = None;
        self.end_recording_count();
    }

    /// The tray's Annotate last recording: a `VideoOpen` job finds the
    /// newest clip and takes its first frame (by ffmpeg, at the clip's own
    /// size), and the editor opens on it at the answer, to be drawn on with
    /// the usual tools. The editor's commit hands back transparent overlays
    /// that `burn_annotations` lays over the clip. A press while one is on
    /// its way does nothing.
    pub(super) fn annotate_last_recording(&mut self) {
        if self.capturing() || self.overlay.is_some() || self.video_opening.is_some() { return; }
        if self.recording_busy() {
            notify("Snapflare: annotate", "Stop the current recording first, and let its GIF finish.", true);
            return;
        }
        let (answer, rx) = snapflare_platform::wake::waking_channel(&self.waker);
        let job = VideoOpenJob { last: self.last_recording.clone(), folder: self.folders.recordings.clone(), answer };
        start_video_open(self.workers.video_open, job);
        self.video_opening = Some(rx);
    }

    /// The clip a `VideoOpen` found, opened in the editor, unless a capture
    /// or another editor came up meanwhile.
    pub(super) fn drain_video_open(&mut self, loop_target: &ActiveEventLoop) {
        let Some(rx) = self.video_opening.as_ref() else { return };
        let answer = match rx.try_recv() {
            Ok(a) => a,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => VideoOpenAnswer::Failed("the clip could not be read".into()),
        };
        self.video_opening = None;
        match answer {
            VideoOpenAnswer::Opened(VideoOpened { video, frame, duration }) => {
                if self.capturing() || self.overlay.is_some() { return; }
                match Overlay::new_for_video(loop_target, frame, self.settings.clone(), video.clone(), duration) {
                    Ok(ov) => {
                        self.overlay = Some(ov);
                        self.video_annotate = Some(video);
                    }
                    Err(e) => notify("Snapflare: annotate failed", &e.to_string(), true),
                }
            }
            VideoOpenAnswer::NoRecording => notify("Snapflare: annotate", "No recording found. Record something first.", true),
            VideoOpenAnswer::Failed(why) => notify("Snapflare: annotate failed", &why, true),
        }
    }

    /// Draws the editor's annotations into a copy of `video`, each during
    /// its own stretch of time (untimed ones over the whole clip), on a
    /// `Burn` job: making the overlays takes an ffmpeg seek per start time
    /// and re-encoding a long clip takes a while, so the tray stays
    /// responsive and a notice follows when it is done. The copy is named
    /// after the original (`<stem>_annotated`), which stays as it is.
    pub(super) fn burn_annotations(&mut self, video: PathBuf, commit: VideoCommit) {
        let (answer, rx) = snapflare_platform::wake::waking_channel(&self.waker);
        let stop = snapflare_platform::child_api::CancelFlag::new();
        let facts = snapflare_core::file_name::NameFacts::at(Local::now(), 0, 0);
        let job = snapflare_platform::jobs::BurnJob { video, ink: commit, facts, stop: stop.clone(), answer };
        let failed = job.answer.clone();
        let _ = crate::wake::start_job(crate::wake::WorkerKind::Burn, self.workers.burn, job, move |why| {
            let _ = failed.send(snapflare_platform::jobs::Converted(Err(why)));
        });
        self.burns.push(BurnRunning { rx, stop });
        notify("Snapflare: annotating recording", "Drawing your annotations into a copy of the clip.", false);
    }

    /// Each burn's answer, as it comes.
    pub(super) fn poll_burns(&mut self) {
        use std::sync::mpsc::TryRecvError;
        self.burns.retain(|burn| {
            let made = match burn.rx.try_recv() {
                Ok(snapflare_platform::jobs::Converted(made)) => made,
                Err(TryRecvError::Empty) => return true,
                Err(TryRecvError::Disconnected) => Err("the annotation worker stopped".to_owned()),
            };
            match made {
                Ok(path) => notify("Snapflare: annotated recording saved", &path.display().to_string(), false),
                Err(e) if e == "cancelled" => {}
                Err(e) => notify("Snapflare: annotate failed", &e, true),
            }
            false
        });
    }

    /// Stop every burn: FFmpeg is killed and the half-made copy removed.
    pub(super) fn cancel_burns(&self) {
        for burn in &self.burns { burn.stop.cancel(); }
        // the start's recovery and the finishes stop between steps, their
        // files kept for the next start
        for r in &self.remux { r.exit.set(); }
    }

    /// Starts a `Remux` job for `what`; a start that fails answers on the
    /// job's own channel.
    pub(super) fn push_remux(&mut self, what: snapflare_platform::jobs::RemuxWhat, finish: Option<super::super::gif_jobs::Finishing>) {
        use snapflare_platform::jobs::{FinishAnswer, RemuxAnswer, RemuxJob};
        let (answer, rx) = snapflare_platform::wake::waking_channel(&self.waker);
        let exit = snapflare_platform::child_api::ExitFlag::default();
        let cancel = snapflare_platform::child_api::CancelFlag::new();
        let job = RemuxJob { what, exit: exit.clone(), cancel: cancel.clone(), answer };
        let failed = job.answer.clone();
        let _ = crate::wake::start_job(crate::wake::WorkerKind::Remux, self.workers.remux, job, move |why| {
            log!("snapflare: a Remux job did not run: {why}");
            let finished = finish.is_some().then_some(FinishAnswer::Kept { words: why });
            let _ = failed.send(RemuxAnswer { finished, ..RemuxAnswer::default() });
        });
        self.remux.push(RemuxRunning { rx, exit, cancel, finish });
    }

    /// Pushes a `RecProbe` job: at the start, at a record press and at a
    /// display change (and, with the Recording page, at its open and Try
    /// again). One runs at a time and a push while one runs joins it; the
    /// job itself decides whether anything needs proving, so a trigger is
    /// cheap.
    pub(crate) fn push_rec_probe(&mut self) { self.push_probe(false) }

    /// The Encoder row's Try again: the probe's rests and answers go first.
    pub(crate) fn push_rec_probe_again(&mut self) { self.push_probe(true) }

    fn push_probe(&mut self, try_again: bool) {
        use snapflare_core::record::contract::{ProbeReq, ProbeResult};
        let req = ProbeReq { area: self.settings.record_area(), encoder: self.settings.record_encoder() };
        // Checking until its Done, so the row never says "unavailable"
        // before the job has looked.
        self.rec_probe.running = true;
        let job = snapflare_platform::jobs::ProbeJob { req, try_again, answer: self.rec_probe.tx.clone() };
        let failed = job.answer.clone();
        let _ = crate::wake::start_job(crate::wake::WorkerKind::RecProbe, self.workers.rec_probe, job, move |why| {
            let _ = failed.send(ProbeResult::Done { best: None, reason: Some(why) });
        });
    }

    /// The probe's news as it comes: the newest `Summary` kept for the next
    /// recording's encoders and the rows; `Running` until `Done`.
    pub(super) fn poll_rec_probe(&mut self) {
        use snapflare_core::record::contract::ProbeResult;
        while let Ok(news) = self.rec_probe.rx.try_recv() {
            match news {
                ProbeResult::Running => self.rec_probe.running = true,
                ProbeResult::Done { best, reason } => {
                    self.rec_probe.running = false;
                    match reason {
                        Some(why) => log!("snapflare: the encoder probe didn't run: {why}"),
                        None => log!("snapflare: the encoder probe's best is {best:?}"),
                    }
                }
                summary @ ProbeResult::Summary { .. } => self.rec_probe.summary = Some(summary),
                ProbeResult::Answer { .. } => {}
            }
        }
    }

    /// The start's `Remux` job: the recordings a dead run left unfinished
    /// finished, the held copies released or counted.
    pub(crate) fn start_remux(&mut self) { self.push_remux(snapflare_platform::jobs::RemuxWhat::AtStart, None); }

    /// The finish queue: the recording `entry` its session handed on is
    /// finished on a `Remux` job (one at a time, in order), and its saved
    /// notice follows. A GIF's finish shows on the tray with Cancel GIF.
    fn start_finish(&mut self, entry: snapflare_core::record::contract::RecId, gif: bool) {
        self.push_remux(snapflare_platform::jobs::RemuxWhat::Finish { entry }, Some(super::super::gif_jobs::Finishing { gif }));
        if gif {
            self.show_converting(true);
            notify("Snapflare: making the GIF", "The recording stopped; the GIF follows in a moment.", false);
        } else {
            self.refresh_tooltip();
        }
    }

    /// Each `Remux` job's answer, as it comes: the start's notices, or a
    /// finished recording's.
    pub(super) fn poll_remux(&mut self) {
        use snapflare_platform::jobs::RemuxAnswer;
        use std::sync::mpsc::TryRecvError;
        let mut done = Vec::new();
        self.remux.retain(|r| match r.rx.try_recv() {
            Ok(answer) => { done.push((r.finish, answer)); false }
            Err(TryRecvError::Empty) => true,
            Err(TryRecvError::Disconnected) => {
                let finished = r.finish.map(|_| snapflare_platform::jobs::FinishAnswer::Kept {
                    words: "the finish stopped unexpectedly; Snapflare finishes it at its next start".into(),
                });
                done.push((r.finish, RemuxAnswer { finished, ..RemuxAnswer::default() }));
                false
            }
        });
        if done.is_empty() { return; }
        if done.iter().any(|(f, _)| f.is_some_and(|f| f.gif)) && !self.session_making_gif() && self.gif_job.is_none() {
            self.show_converting(false);
        } else {
            self.refresh_tooltip();
        }
        for (finish, answer) in done {
            for (title, words) in answer.notices { notify(&title, &words, false); }
            // The held copies told of, and the recordings parked on the
            // person, wait for a pick in the tray's attention group.
            self.held_notices(answer.held);
            let parked_now = !answer.parked.is_empty();
            self.parked_news(answer.parked, &answer.closed);
            match (finish, answer.finished) {
                // A finish that parked on the person says why in its own words.
                (Some(_), Some(snapflare_platform::jobs::FinishAnswer::Kept { words })) if parked_now => {
                    notify("Snapflare: a recording is kept on this computer", &words, true);
                }
                (Some(finish), Some(finished)) => self.recording_finished(finish.gif, finished),
                // A pick that ran the close on.
                (None, Some(finished)) => self.recording_finished(false, finished),
                (_, None) => {}
            }
            // A start, a finish or a pick may have held or freed copies.
            self.push_held_list();
        }
    }

    /// A queued recording's finish: where it was saved and anything kept
    /// as MKV, the GIF or why it is an MP4, or why it waits.
    fn recording_finished(&mut self, gif: bool, finished: snapflare_platform::jobs::FinishAnswer) {
        use snapflare_core::record::journal::EndKind;
        use snapflare_platform::jobs::FinishAnswer;
        match finished {
            FinishAnswer::Saved { path, kind, more } => {
                if let Some(used) = path.parent() { self.wrote_into(used, &self.folders.recordings); }
                let mut body = saved_clip_notice(&path);
                if let Some(more) = &more { body = format!("{more}\n\n{body}"); }
                if gif && kind != EndKind::Gif {
                    // The GIF could not be made, or was cancelled: the
                    // recording was finished to an MP4 instead.
                    let body = format!("The recording is kept as a video instead. {}.", saved_to_words(&path));
                    notify_saved("Snapflare: GIF not made", &body, true, &path);
                } else if gif {
                    notify_saved("Snapflare: GIF saved", &body, false, &path);
                } else {
                    notify_saved("Snapflare: recording saved", &body, more.is_some(), &path);
                }
                self.last_recording = Some(path);
            }
            FinishAnswer::TooShort => log!("snapflare: the recording was too short to keep"),
            FinishAnswer::Kept { words } => notify("Snapflare: recording not finished yet", &words, true),
        }
    }

    /// The tray's Open screenshots folder: the folder captures are saved
    /// to, in the system's file manager.
    pub(super) fn open_save_folder(&self) {
        open_url(&self.folders.screenshots.to_string_lossy());
    }

    /// The tray's Open recordings folder, made first by a `Files` job if it
    /// is not there; the open follows its answer.
    pub(super) fn open_recordings_folder(&self) {
        self.files(snapflare_platform::jobs::FilesWhat::MakeFolder { path: self.folders.recordings.clone() });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recording_says_whether_it_covers_a_region_or_the_whole_screen() {
        let desktop = DesktopBounds::new(0, 0, 1920, 1080);
        let r = record_rect_from_selection((4, 8, 640, 360), desktop).expect("a valid region");
        use snapflare_core::settings::RecordArea;
        assert_eq!(scope_words(Some(r), RecordArea::Monitor), format!("Region {}x{}", r.width, r.height));
        assert_eq!((r.width, r.height), (640, 360));
        if cfg!(windows) {
            assert_eq!(scope_words(None, RecordArea::Monitor), "This monitor");
            assert_eq!(scope_words(None, RecordArea::All), "All monitors");
        } else {
            assert_eq!(scope_words(None, RecordArea::Monitor), "Whole screen");
        }
    }

    /// Each pick maps onto the capture plan's own targets: a region (kept
    /// inside the desktop, evened), the monitor holding the point with the
    /// monitor area, or every monitor, whatever the Capture area setting.
    #[test]
    fn each_pick_maps_to_its_capture_target() {
        use crate::editor::RecordPick;
        use snapflare_core::record::capture::Target;
        use snapflare_core::settings::RecordArea;
        let desktop = Some(DesktopBounds::new(0, 0, 1920, 1080));
        let region = covers_of(RecordPick::Region((10, 20, 641, 361)), desktop).expect("a region");
        let r = region.region().expect("a region");
        assert_eq!((r.x, r.y, r.width, r.height), (10, 20, 640, 360), "evened for H.264");
        assert_eq!(covers_of(RecordPick::Region((10, 20, 8, 8)), desktop), None, "too small to record");
        assert_eq!(covers_of(RecordPick::Region((10, 20, 640, 360)), None), None, "no desktop to keep it in");
        for setting in [RecordArea::Monitor, RecordArea::All] {
            let screen = covers_of(RecordPick::Screen((2500, 300)), desktop).unwrap();
            assert_eq!(Target::of(screen.area(setting), screen.region(), screen.at()), Target::Monitor { at: (2500, 300) });
            let all = covers_of(RecordPick::AllScreens, desktop).unwrap();
            assert_eq!(Target::of(all.area(setting), all.region(), all.at()), Target::All);
            assert_eq!(Target::of(region.area(setting), region.region(), region.at()), Target::Region(r));
        }
    }

    /// Idle, the record shortcut and the tray's Record open the record
    /// picker (nothing records until the pick), each keeping its sound and
    /// route for it; while a recording runs the shortcut stops it.
    #[test]
    fn the_record_shortcut_and_row_open_the_picker_and_the_shortcut_stops_a_recording() {
        use super::super::capture::GrabFor;
        let mut app = TrayApp::resting();
        app.toggle_recording();
        assert!(matches!(app.grab, Some(GrabFor::RecordPicker(_, StartRoute::Hotkey))), "the shortcut opens the picker");
        assert!(app.rec.is_none(), "nothing records before the pick");
        let mut tray = TrayApp::resting();
        tray.open_record_picker(RecordingOptions::MIC_ONLY, StartRoute::TrayRegion, true);
        assert!(matches!(tray.grab, Some(GrabFor::RecordPicker(o, StartRoute::TrayRegion)) if o == RecordingOptions::MIC_ONLY));
        assert!(tray.rec.is_none());
        // Recording: the same key stops it, and no picker opens.
        let mut rec = TrayApp::resting();
        let (_updates, rx) = snapflare_platform::wake::waking_channel(&snapflare_platform::wake::Waker::new());
        let (tx, cmds) = std::sync::mpsc::channel();
        rec.rec = Some(RecordingSession::fake(SessionLink::new(SessionId(1), tx), rx));
        rec.toggle_recording();
        assert_eq!(cmds.try_iter().collect::<Vec<_>>(), [SessionCmd::Stop]);
        assert!(rec.rec.as_ref().is_some_and(|s| s.state == RecState::Stopping));
        assert!(rec.grab.is_none(), "no picker while recording");
    }

    #[test]
    fn a_saved_clip_notice_names_the_folder_and_file_then_the_menu_row() {
        let text = saved_clip_notice(std::path::Path::new("clips/take.mp4"));
        assert!(text.starts_with("Saved to clips as take.mp4.\n\n"), "{text}");
        assert!(text.contains("\"Annotate last recording\""), "{text}");
    }

    fn never_opens(_t: &snapflare_platform::wake::WorkerToken, _job: VideoOpenJob) {
        panic!("a refused open never runs");
    }

    #[test]
    fn a_video_open_that_cannot_start_answers_its_own_failure() {
        let waker = snapflare_platform::wake::Waker::new();
        crate::wake::install_pool(&waker);
        crate::wake::refuse_every_start();
        let (answer, rx) = snapflare_platform::wake::waking_channel(&waker);
        let job = VideoOpenJob { last: None, folder: PathBuf::from("C:\\Videos"), answer };
        start_video_open(snapflare_platform::wake::Entry::new(never_opens), job);
        assert!(matches!(rx.try_recv(), Ok(VideoOpenAnswer::Failed(_))), "the failed start answers");
    }

    fn never_records(_t: &snapflare_platform::wake::WorkerToken, _job: SessionJob) { panic!("a refused session never runs"); }

    fn videos() -> snapflare_platform::jobs::WriteFolder {
        snapflare_platform::jobs::WriteFolder { setting: String::new(), fallback: "C:\\Videos".into() }
    }

    #[test]
    fn a_write_falls_back_to_the_probes_fallback_or_the_system_folder() {
        use super::super::prefs::write_folder;
        let (share, videos) = (PathBuf::from("S:\\clips"), PathBuf::from("C:\\Videos"));
        // The setting was there at the last probe: its fallback is the system folder.
        assert_eq!(write_folder("S:\\clips", &share, Some(&videos)).fallback, videos);
        // It was not: the probe's own fallback stands.
        assert_eq!(write_folder("S:\\clips", &videos, None).fallback, videos);
        // No setting: the kept folder is the system one.
        let none = write_folder("", &videos, None);
        assert_eq!((none.setting.as_str(), none.fallback), ("", videos));
    }

    /// The settings' recording choices as a session takes them.
    fn profile() -> snapflare_core::record::args::Profile {
        snapflare_core::record::args::Profile::from_settings(&snapflare_core::settings::AppSettings::default(),
            snapflare_core::record::contract::EncoderKind::Libx264, Default::default())
    }

    #[test]
    fn a_session_that_cannot_start_answers_its_own_failure() {
        let waker = snapflare_platform::wake::Waker::new();
        crate::wake::install_pool(&waker);
        crate::wake::refuse_every_start();
        let (updates, rx) = snapflare_platform::wake::waking_channel(&waker);
        let job = SessionJob {
            session: SessionId(1), profile: profile(), ladder: vec![snapflare_core::record::probe::CPU], probe: None,
            folder: videos(), pattern: "clip".into(),
            facts: snapflare_core::file_name::NameFacts::at(Local::now(), 0, 0), sound: Sound::None,
            route: StartRoute::Hotkey, area: None, at: None, gif: false, settle: Duration::ZERO, countdown: None, mic: None,
            updates,
        };
        start_session(snapflare_platform::wake::Entry::new(never_records), job);
        let got = rx.try_recv().expect("the failed start answers");
        assert!(got.link.is_none());
        assert!(matches!(got.event, SessionEvent::Failed { why: FailWhy::Unknown, .. }) && got.event.is_terminal());
    }

    #[test]
    fn a_session_whose_job_panics_answers_its_failure_as_its_last_word() {
        let waker = snapflare_platform::wake::Waker::new();
        crate::wake::install_pool(&waker);
        let (updates, rx) = snapflare_platform::wake::waking_channel(&waker);
        let job = SessionJob {
            session: SessionId(1), profile: profile(), ladder: vec![snapflare_core::record::probe::CPU], probe: None,
            folder: videos(), pattern: "clip".into(),
            facts: snapflare_core::file_name::NameFacts::at(Local::now(), 0, 0), sound: Sound::None,
            route: StartRoute::Hotkey, area: None, at: None, gif: false, settle: Duration::ZERO, countdown: None, mic: None,
            updates,
        };
        start_session(snapflare_platform::wake::Entry::new(never_records), job);
        let end = Instant::now() + Duration::from_secs(10);
        let got = loop {
            if let Ok(got) = rx.try_recv() { break got; }
            assert!(Instant::now() < end, "the session never answered");
            std::thread::sleep(Duration::from_millis(5));
        };
        // A terminal event is what the drain takes the recording away on.
        assert!(got.event.is_terminal());
        assert!(matches!(&got.event, SessionEvent::Failed { last_words, .. }
                         if last_words == &[crate::wake::PANIC_WORDS.to_owned()]));
    }

    #[test]
    fn each_pause_reason_is_toasted_once_per_recording() {
        use snapflare_core::record::contract::{words_v, PauseReason};
        let waker = snapflare_platform::wake::Waker::new();
        let (_updates, rx) = snapflare_platform::wake::waking_channel(&waker);
        let (tx, _cmds) = std::sync::mpsc::channel();
        let mut s = RecordingSession::fake(SessionLink::new(SessionId(1), tx), rx);
        let toasts: Vec<_> = [PauseReason::SourceLost, PauseReason::Locked, PauseReason::SourceLost,
                              PauseReason::LockSignal { latch_seq: 2 }, PauseReason::Locked, PauseReason::Suspended]
            .into_iter().filter_map(|r| s.pause_toast(r)).collect();
        assert_eq!(toasts, [words_v::V_PAUSED_LOST, words_v::V_PAUSED_LOCKED, words_v::V_PAUSED_SLEEP]);
    }

    /// A recording counting down from `t0`, its session's commands on the
    /// receiver.
    fn counting_app(t0: Instant) -> (TrayApp, std::sync::mpsc::Receiver<SessionCmd>) {
        use crate::schedule::{Countdown, CountdownKind};
        let mut app = TrayApp::resting();
        let waker = snapflare_platform::wake::Waker::new();
        let (_updates, rx) = snapflare_platform::wake::waking_channel(&waker);
        let (tx, cmds) = std::sync::mpsc::channel();
        let mut s = RecordingSession::fake(SessionLink::new(SessionId(1), tx), rx);
        (s.state, s.countdown) = (RecState::Starting, Duration::from_secs(3));
        app.rec = Some(s);
        app.countdown = Some(Countdown::start(CountdownKind::Recording, Duration::from_secs(3), t0));
        (app, cmds)
    }

    /// The REC panel's Cancel before Started cancels the start (with or
    /// without a count), and does nothing to a recording that runs.
    #[test]
    fn the_rec_panels_cancel_cancels_a_start() {
        let t0 = Instant::now();
        let (mut app, cmds) = counting_app(t0);
        app.cancel_recording_start();
        assert_eq!(cmds.try_iter().collect::<Vec<_>>(), [SessionCmd::Cancel]);
        assert!(app.countdown.is_none(), "the overlay goes at once");
        assert!(app.rec.as_ref().is_some_and(|s| s.state == RecState::Stopping));
        let (mut app, cmds) = counting_app(t0);
        app.countdown = None;
        if let Some(s) = app.rec.as_mut() { s.state = RecState::Recording; }
        app.cancel_recording_start();
        assert!(cmds.try_iter().next().is_none(), "a running recording is stopped, never cancelled");
    }

    #[test]
    fn a_recording_countdown_holds_on_one_until_go_and_esc_cancels_it() {
        use crate::schedule::Deadline;
        let t0 = Instant::now();
        let (mut app, cmds) = counting_app(t0);
        app.countdown_step(t0 + Duration::from_secs(3));
        assert_eq!(app.countdown.map(|c| (c.shown(), c.due())), Some((1, None)), "held on 1");
        app.refresh_schedule(t0 + Duration::from_secs(3));
        assert_eq!(app.schedule.at(Deadline::Countdown), None, "no wakes while it holds");
        assert!(app.rec.is_some(), "the recording goes on");
        // Esc, the tray's row or the record key again: the session cancels
        app.cancel_countdown();
        assert_eq!(cmds.try_iter().collect::<Vec<_>>(), [SessionCmd::Cancel]);
        assert!(app.countdown.is_none() && app.rec.as_ref().is_some_and(|s| s.state == RecState::Stopping));
        // the record key during the count stops it the same way
        let (mut app, cmds) = counting_app(t0);
        app.stop_recording();
        assert_eq!(cmds.try_iter().collect::<Vec<_>>(), [SessionCmd::Stop]);
        assert!(app.countdown.is_none(), "the overlay goes at once");
        // Quit leaves a recording's count to the recording, which Quit tells
        let (mut app, cmds) = counting_app(t0);
        app.cancel_capture_countdown();
        assert!(app.countdown.is_some() && cmds.try_iter().next().is_none());
    }

    #[test]
    fn the_sessions_news_before_go_restarts_moves_and_holds_the_count() {
        use snapflare_core::record::contract::{CaptureKind, EncoderKind, FallbackWhy, PauseReason};
        let t0 = Instant::now();
        let s = Duration::from_secs;
        let (mut app, _cmds) = counting_app(t0);
        app.countdown_step(t0 + s(1));
        // the first try spawned a moment after the press: the count is its
        app.count_news(&SessionEvent::Phase { phase: StartPhase::Spawned { attempt: 1 }, entry: None }, t0 + s(1));
        assert_eq!(app.countdown.map(|c| (c.shown(), c.next)), Some((3, t0 + s(2))));
        // a fallback 1 s in: its go 2 s on
        app.count_news(&SessionEvent::Fallback { why: FallbackWhy::Encoder, capture: CaptureKind::Gdigrab,
                                                 encoder: EncoderKind::Libx264, go: Some(s(2)) }, t0 + s(2));
        assert_eq!(app.countdown.map(|c| (c.shown(), c.next)), Some((2, t0 + s(3))));
        // a pause before go: the overlay waits, the start check lets it be
        app.rec.as_mut().unwrap().start_check = Some(t0 + s(10));
        app.count_news(&SessionEvent::Paused { reason: PauseReason::Locked, part: 1 }, t0 + s(3));
        assert!(app.rec.as_ref().is_some_and(|r| r.waiting && r.start_check.is_none()));
        assert_eq!(app.recorder_start_check_at(), None);
        // the next part's first try: the whole count again, no wait shown
        app.count_news(&SessionEvent::Phase { phase: StartPhase::Spawned { attempt: 1 }, entry: None }, t0 + s(60));
        assert_eq!(app.countdown.map(|c| (c.shown(), c.next)), Some((3, t0 + s(61))));
        assert!(app.rec.as_ref().is_some_and(|r| !r.waiting));
        // a later attempt's phase does not restart it
        app.count_news(&SessionEvent::Phase { phase: StartPhase::Spawned { attempt: 2 }, entry: None }, t0 + s(61));
        assert_eq!(app.countdown.map(|c| c.next), Some(t0 + s(61)));
        assert_eq!(late_words(Duration::from_millis(1400)), "Started 1 s late");
        assert_eq!(late_words(Duration::from_millis(12_600)), "Started 13 s late");
    }

    /// A Format chip's pick (the tray's, or the native menu's row) is kept
    /// in both keys: MKV in `RecordContainer`, `RecordFormat` MP4.
    #[test]
    fn a_format_chip_sets_the_record_format() {
        use snapflare_core::settings::RecordFormat;
        let mut app = TrayApp::resting();
        app.set_record_format(RecordFormat::Mkv);
        assert_eq!(app.settings.record_format(), RecordFormat::Mkv);
        assert_eq!((app.settings.record_format.as_str(), app.settings.record_container.as_str()), ("MP4", "MKV"));
        app.set_record_format(RecordFormat::Gif);
        assert_eq!(app.settings.record_format(), RecordFormat::Gif);
        assert_eq!(app.settings.record_container, "MKV", "a GIF keeps the container it had");
        app.set_record_format(RecordFormat::Mp4);
        assert_eq!(app.settings.record_format(), RecordFormat::Mp4);
    }

    /// The tray's Record row from the press to the finish.
    #[test]
    fn the_tray_record_row_follows_the_session() {
        use crate::tray_menu::RecordRow;
        let t0 = Instant::now();
        let (mut app, _cmds) = counting_app(t0);
        assert_eq!(app.record_row(), RecordRow::Counting);
        app.countdown = None;
        assert_eq!(app.record_row(), RecordRow::Starting);
        app.rec.as_mut().unwrap().state = RecState::Recording;
        assert_eq!(app.record_row(), RecordRow::Recording);
        app.stop_recording();
        assert_eq!(app.record_row(), RecordRow::Stopping);
        app.rec = None;
        assert_eq!(app.record_row(), RecordRow::Idle);
        assert!(!app.finishing_recording());
    }

    #[test]
    fn an_upgraders_hotkey_records_no_sound_until_a_sound_chip_is_clicked() {
        let mut app = TrayApp::resting();
        app.settings.record_sound = "Both".into();
        app.settings.record_hotkey_follows_sound = Some(false);
        app.settings.record_hotkey_notice_pending = true;
        assert_eq!(app.hotkey_sound(), Sound::None);
        assert!(!app.settings.record_hotkey_notice_pending, "said once");
        assert_eq!(app.hotkey_sound(), Sound::None);
        // a click on the Sound already chosen: the hotkey follows it
        app.sound_touched(RecordingOptions::MIC_AND_SYS);
        assert_eq!((app.settings.record_sound.as_str(), app.settings.record_hotkey_follows_sound), ("Both", Some(true)));
        assert_eq!(app.hotkey_sound(), Sound::Both);
        app.sound_touched(RecordingOptions::MIC_ONLY);
        assert_eq!(app.hotkey_sound(), Sound::Mic);
        assert_eq!(options_of(Sound::Pc), RecordingOptions::SYSTEM_ONLY);
    }

    #[test]
    fn the_sound_line_follows_what_the_session_says_it_records() {
        use snapflare_core::record::contract::{CaptureKind, DropReason, EncoderKind, RecId};
        let mut app = TrayApp::resting();
        let waker = snapflare_platform::wake::Waker::new();
        let (_updates, rx) = snapflare_platform::wake::waking_channel(&waker);
        let (tx, _cmds) = std::sync::mpsc::channel();
        let s = RecordingSession::new(Some(SessionLink::new(SessionId(1), tx)), rx, RecState::Starting, None,
                                      RecordingOptions::MIC_AND_SYS, DesktopBounds::new(0, 0, 1920, 1080), None);
        assert_eq!(s.count_line().as_deref(), Some("Mic and PC sound"), "the press's sound before it went");
        app.rec = Some(s);
        let line = |app: &TrayApp| app.rec.as_ref().unwrap().sound_line();
        app.sound_news(&SessionEvent::Started {
            id: RecId(1), go: None, capture: CaptureKind::Gdigrab, encoder: EncoderKind::Libx264,
            sources: vec![Source::Screen, Source::PcSound], dropped: vec![(Source::Mic, DropReason::Blocked)],
            late_by: None, silent_head: None,
        });
        assert_eq!(line(&app), "PC sound (mic unavailable)");
        app.sound_news(&SessionEvent::SoundChanged { recorded: vec![Source::Mic, Source::PcSound], silenced: None });
        assert_eq!(line(&app), "Mic and PC sound");
        app.sound_news(&SessionEvent::SourceDropped { source: Source::PcSound, why: DropReason::PumpFailed });
        assert_eq!(line(&app), "Mic (PC sound unavailable)");
    }

    #[test]
    fn a_chosen_microphone_missing_from_the_list_is_named() {
        use snapflare_core::record::contract::{Mic, MicList};
        let list = MicList::Mics { devices: vec![Mic { id: "{a}".into(), name: "Desk".into(), is_default: true }],
                                   default_id: Some("{a}".into()) };
        assert!(!mic_missing(&list, "{a}"));
        assert!(mic_missing(&list, "{b}"));
        assert!(!mic_missing(&MicList::Failed { why: "x".into() }, "{b}"), "an unread list says nothing");
        assert_eq!(mic_missing_words("USB Headset"), "USB Headset (not connected), using the default");
    }

    #[test]
    fn each_start_phase_has_its_written_bound() {
        let s = Duration::from_secs;
        assert_eq!(start_bound(StartPhase::Launching, s(0)), s(17));
        assert_eq!(start_bound(StartPhase::Spawned { attempt: 3 }, s(0)), s(22));
        assert_eq!(start_bound(StartPhase::WaitingForShare, s(0)), s(102));
        assert_eq!(start_bound(StartPhase::Counting, s(5)), s(7));
    }

    #[test]
    fn commands_asked_before_the_link_reach_the_session_in_order() {
        let waker = snapflare_platform::wake::Waker::new();
        let (_updates, rx) = snapflare_platform::wake::waking_channel(&waker);
        let mut s = RecordingSession::new(None, rx, RecState::Starting, None, RecordingOptions::NONE,
                                          DesktopBounds::new(0, 0, 1920, 1080), None);
        s.send(SessionCmd::Stop);
        s.send(SessionCmd::Quit);
        let (tx, cmds) = std::sync::mpsc::channel();
        s.take_link(SessionLink::new(SessionId(1), tx));
        s.send(SessionCmd::Cancel);
        let got: Vec<_> = cmds.try_iter().collect();
        assert_eq!(got, [SessionCmd::Stop, SessionCmd::Quit, SessionCmd::Cancel]);
        assert_eq!(sound_of(RecordingOptions::MIC_AND_SYS), Sound::Both);
        assert_eq!(options_from(&[Source::Screen, Source::PcSound]), RecordingOptions::SYSTEM_ONLY);
    }

    fn never_makes_a_gif(_t: &snapflare_platform::wake::WorkerToken, _job: snapflare_platform::jobs::GifJob) {
        panic!("a refused GIF never runs");
    }

    #[test]
    fn a_gif_that_cannot_start_answers_its_own_failure() {
        let waker = snapflare_platform::wake::Waker::new();
        crate::wake::install_pool(&waker);
        crate::wake::refuse_every_start();
        let (answer, rx) = snapflare_platform::wake::waking_channel(&waker);
        let job = snapflare_platform::jobs::GifJob {
            what: GifReq::FromMp4 { mp4: "w.mp4".into() }, folder: "C:\\Videos".into(), pattern: "clip".into(),
            facts: snapflare_core::file_name::NameFacts::at(Local::now(), 0, 0),
            stop: snapflare_platform::child_api::CancelFlag::new(), answer,
        };
        start_gif(snapflare_platform::wake::Entry::new(never_makes_a_gif), job);
        assert!(matches!(rx.try_recv(), Ok(GifEvent::Failed { entry: None, why: GifFailWhy::Error { kept: None, .. } })));
    }

    /// A recording handed to the finish queue frees the next recording at
    /// once; Quit waits for its finish, and a GIF's finish holds the next
    /// recording until the GIF is made. A finish that cannot start answers
    /// its own failure, which ends it.
    #[test]
    fn a_recording_on_the_finish_queue_frees_the_next_and_quit_waits_for_its_finish() {
        use snapflare_core::record::contract::{EndWhy, RecId};
        for gif in [false, true] {
            let mut app = TrayApp::resting();
            let waker = snapflare_platform::wake::Waker::new();
            let (_updates, rx) = snapflare_platform::wake::waking_channel(&waker);
            let (tx, _cmds) = std::sync::mpsc::channel();
            let mut session = RecordingSession::fake(SessionLink::new(SessionId(1), tx), rx);
            if gif { session.gif = Some((PathBuf::from("C:\\Videos"), "clip".into(), snapflare_core::file_name::NameFacts::at(Local::now(), 0, 0))); }
            app.recording_ended(session, SessionEvent::Ended { job: FinishJob::Queue { entry: RecId(5) }, split: false,
                                                               why: EndWhy::Asked });
            assert!(app.rec.is_none());
            assert_eq!(app.remux.len(), 1);
            let want = if gif { "Finishing the GIF..." } else { "Finishing the recording..." };
            assert_eq!(app.recording_work(), Some(want));
            assert_eq!(app.recording_busy(), gif, "only a GIF being made holds the next recording");
            app.poll_remux();
            assert!(app.remux.is_empty());
            assert_eq!(app.recording_work(), None);
        }
    }

    #[test]
    fn a_kept_recording_starts_no_finish() {
        use snapflare_core::record::contract::{EndWhy, RecId};
        let mut app = TrayApp::resting();
        let waker = snapflare_platform::wake::Waker::new();
        let (_updates, rx) = snapflare_platform::wake::waking_channel(&waker);
        let (tx, _cmds) = std::sync::mpsc::channel();
        let session = RecordingSession::fake(SessionLink::new(SessionId(1), tx), rx);
        app.recording_ended(session, SessionEvent::Ended { job: FinishJob::Kept { entry: RecId(5) }, split: false,
                                                           why: EndWhy::Quit });
        assert!(app.remux.is_empty() && app.recording_work().is_none());
    }

    /// A burn is recording work from its start, and one that cannot start
    /// answers its own failure, which ends it.
    #[test]
    fn a_burn_that_cannot_start_answers_and_ends() {
        let mut app = TrayApp::resting();
        let ink = VideoCommit { annotations: Vec::new(), frame: image::RgbaImage::new(4, 4), frame_t: 0.0, duration: None };
        app.burn_annotations(PathBuf::from("clip.mp4"), ink);
        assert_eq!(app.burns.len(), 1);
        assert_eq!(app.recording_work(), Some("Finishing the annotated recording..."));
        app.poll_burns();
        assert!(app.burns.is_empty());
        assert_eq!(app.recording_work(), None);
    }
}
