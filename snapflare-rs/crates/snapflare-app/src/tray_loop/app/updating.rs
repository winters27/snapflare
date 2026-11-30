//! Updates and listening for keys, both owned here so every window shows the
//! same truth.
//!
//! - The one update check in flight (the daily check, a visit to Updates,
//!   Check now), an `UpdateCheck` job, and what it stored in `state.json`.
//! - The update run: an `UpdateDownload` job downloads, checks and places
//!   the new build beside the running one, then the loop hands off (an
//!   `UpdateSwap` job) at once if nothing is busy, or waits in Ready until it
//!   can (Restart now goes ahead after the editor's own discard question).
//! - The listening session for a new shortcut or hold key
//!   (`crate::rebind`).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::TryRecvError;
use std::sync::Arc;

use snapflare_core::app_state::{unix_now, UpdateAttempt};
use snapflare_core::log;
use snapflare_platform::child_api::CancelFlag;
use snapflare_platform::jobs::{
    DownloadEvent, Finish, Handoff, SwapWhat, Swapped, UpdateCheckJob, UpdateChecked, UpdateDownloadJob, UpdateSwapJob,
};
use snapflare_platform::wake::{waking_channel, Entry, WakingReceiver};

use super::*;
use crate::rebind::{self, KeyIn, Owner, Session, Source, Step, Target};
use crate::settings_form::updates::{RunShown, UpdatesInfo};
use crate::settings_form::layout::UpdateBtn;
use crate::update_check;

/// `$APPIMAGE`: the `.AppImage` file this process was started from, which is
/// what an AppImage update overwrites. (`current_exe()` points inside the
/// read-only FUSE mount instead.)
fn appimage_path() -> Option<PathBuf> {
    std::env::var_os("APPIMAGE").filter(|value| !value.is_empty()).map(PathBuf::from)
}

/// Starts an `UpdateCheck` job; a start that fails answers as a check that
/// failed.
fn start_check_job(entry: Entry<UpdateCheckJob>, job: UpdateCheckJob) {
    let failed = job.answer.clone();
    let _ = crate::wake::start_job(crate::wake::WorkerKind::UpdateCheck, entry, job, move |why| {
        let _ = failed.send(UpdateChecked(Err(why)));
    });
}

/// Starts an `UpdateDownload` job; a start that fails answers as a run that
/// failed.
fn start_download_job(entry: Entry<UpdateDownloadJob>, job: UpdateDownloadJob) {
    let failed = job.events.clone();
    let _ = crate::wake::start_job(crate::wake::WorkerKind::UpdateDownload, entry, job, move |why| {
        let _ = failed.send(DownloadEvent::Done(Err(why)));
    });
}

/// Starts an `UpdateSwap` job; a start that fails answers as that step
/// failing, with the running build untouched.
fn start_swap_job(entry: Entry<UpdateSwapJob>, job: UpdateSwapJob) {
    let failed = job.answer.clone();
    let what = job.what.clone();
    let _ = crate::wake::start_job(crate::wake::WorkerKind::UpdateSwap, entry, job, move |why| {
        let _ = failed.send(what.failed(why));
    });
}

/// A prepared update the binary deals with after the loop: taken away, or,
/// with the running build stranded aside, put in (the running build put back
/// when that fails, `state` then written with the attempt).
pub(crate) struct LeftUpdate {
    pub handoff: Handoff,
    pub stranded: bool,
    pub tag: String,
    pub state: AppState,
    pub state_path: PathBuf,
}

/// Where Update now or Try again takes its file from.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Retry {
    /// A run is under way (or stranded): nothing to start.
    Busy,
    /// The failed run's own tag, file, checksum and size.
    Again((String, String, Option<String>, Option<u64>)),
    /// The stored newest release.
    Fresh,
}

pub(crate) fn retry_source(run: Option<&UpdateRun>) -> Retry {
    match run {
        Some(r) if matches!(r.phase, Phase::Failed(_)) => Retry::Again((r.tag.clone(), r.url.clone(), r.sha256.clone(), r.size)),
        Some(_) => Retry::Busy,
        None => Retry::Fresh,
    }
}

/// Whether Restart now, remembered across the editor's question, still
/// stands once the editor closes: only when it closed through that
/// question's yes. Any other close (the person kept editing, then pinned or
/// copied) withdraws it, so it never restarts the app or clears a new pin.
/// Decided at the close itself, never by polling, which can miss a quick
/// "keep editing" and close inside one poll.
pub(crate) fn restart_after_close(asked: bool, closed_by_discard: bool) -> bool { asked && closed_by_discard }

/// Whether a visit to the Updates page fetches: the daily check is on and
/// what is known is missing or over an hour old.
pub(crate) fn visit_fetches(on: bool, last_ok: Option<u64>, now: u64) -> bool {
    on && last_ok.is_none_or(|t| t > now || now - t >= 3600)
}

/// An update being installed.
pub(crate) struct UpdateRun {
    pub tag: String,
    pub url: String,
    /// Its own checksum: Try again uses the run's file, never a newer one.
    pub sha256: Option<String>,
    pub size: Option<u64>,
    pub phase: Phase,
}

pub(crate) enum Phase {
    /// The `UpdateDownload` job's answers, and its byte count so far.
    Downloading { events: WakingReceiver<DownloadEvent>, got: Arc<AtomicU64> },
    Ready(Handoff),
    Installing,
    Failed(String),
    Installed(Handoff),
    /// The running build was moved aside and couldn't be put back: the
    /// prepared copy is the only one at the install. It is put in every few
    /// seconds whatever is busy (nothing is started), and the run is then
    /// `Installed` like any swap whose start failed; at Quit it goes in, or
    /// the running build goes back. Never offered as Try again.
    Stranded(Handoff),
}

/// The update side of the tray.
pub(crate) struct Updates {
    /// The `UpdateCheck` on its way, and whether the person asked for it.
    pub check: Option<(WakingReceiver<UpdateChecked>, bool)>,
    /// The `UpdateSwap` step on its way.
    pub swap: Option<WakingReceiver<Swapped>>,
    /// When the daily check next asks the wall clock whether it is due.
    #[cfg(not(target_os = "windows"))]
    pub next_poll: Instant,
    /// The daily check's earliest time: [`update_check::FIRST_LOOK`] after
    /// start, by the wall clock the signals thread's timer runs on.
    #[cfg(target_os = "windows")]
    pub first_look: std::time::SystemTime,
    pub run: Option<UpdateRun>,
    /// An earlier hand-off whose version never started.
    pub not_installed: Option<String>,
    /// When a stranded build is next tried.
    pub stranded_retry: Instant,
    /// Restart now was pressed and the editor asked about its marks.
    pub restart_asked: bool,
    /// ...and it closed through that question's yes: pins close too and the
    /// hand-off goes ahead.
    pub restart_go: bool,
}

impl Updates {
    pub(crate) fn new(now: Instant) -> Updates {
        Updates {
            check: None, swap: None,
            #[cfg(not(target_os = "windows"))]
            next_poll: now + update_check::FIRST_LOOK,
            #[cfg(target_os = "windows")]
            first_look: std::time::SystemTime::now() + update_check::FIRST_LOOK,
            run: None, not_installed: None, stranded_retry: now, restart_asked: false, restart_go: false,
        }
    }
}

/// The listening side.
#[derive(Default)]
pub(crate) struct Listening {
    pub session: Option<Session>,
    pub gen: u64,
    /// A refusal the session said just before focus left and it ended: kept
    /// in its window (Settings or Welcome) until the next action there, or
    /// nobody would see it.
    pub left: Option<(Owner, Target, String)>,
}

impl TrayApp {
    /// What the Updates page and the tray show.
    pub(crate) fn updates_info(&self) -> UpdatesInfo {
        let (install, action) = self.install.clone();
        let s = &self.app_state;
        let run = self.upd.run.as_ref().map(|r| match &r.phase {
            Phase::Downloading { got, .. } => {
                RunShown::Downloading { tag: r.tag.clone(), got: got.load(Ordering::Relaxed), total: r.size }
            }
            Phase::Ready(_) => RunShown::Ready {
                tag: r.tag.clone(),
                waiting_for: self.busy().unwrap_or("nothing else is running"),
                // Restart now can close an editor or pins, never stop work.
                can_restart: self.busy_working().is_none(),
            },
            Phase::Installing => RunShown::Installing { tag: r.tag.clone() },
            Phase::Failed(why) => RunShown::Failed { tag: r.tag.clone(), why: why.clone() },
            Phase::Installed(_) => RunShown::Installed { tag: r.tag.clone() },
            Phase::Stranded(_) => RunShown::Installing { tag: r.tag.clone() },
        });
        UpdatesInfo {
            installed: env!("CARGO_PKG_VERSION"),
            latest: s.latest_known.clone(),
            asset: s.latest_asset.clone(),
            last_check: s.last_update_check,
            now: unix_now(),
            error: s.last_update_error.clone(),
            checking: self.upd.check.is_some(),
            switch_on: self.settings.check_for_updates,
            action,
            install,
            run,
            not_installed: self.upd.not_installed.clone(),
            windows_build: update_check::this_windows_build(),
        }
    }

    /// Write `state.json` as it is now, on a `Files` job. Those run one at a
    /// time in the order asked, so the last write is always the last change.
    pub(crate) fn save_state(&self) {
        self.files(snapflare_platform::jobs::FilesWhat::SaveState { path: self.paths.state.clone(), state: self.app_state.clone() });
    }

    /// What has to finish before an update can restart Snapflare, as the
    /// end of "It restarts when ...", or `None` when nothing does.
    pub(crate) fn busy(&self) -> Option<&'static str> { self.busy_working().or_else(|| self.busy_open()) }

    /// Work under way, which nothing stops without asking.
    pub(crate) fn busy_working(&self) -> Option<&'static str> {
        if self.rec.is_some() { return Some("you finish the recording"); }
        if self.gif_job.is_some() || self.session_making_gif() { return Some("the GIF is made"); }
        if self.remux.iter().any(|r| r.finish.is_some()) { return Some("the recording is saved"); }
        if self.convert_video_view.as_ref().is_some_and(|v| v.converting()) { return Some("the video is converted"); }
        if self.convert_image_view.as_ref().is_some_and(|v| v.converting()) { return Some("the picture is converted"); }
        if !self.burns.is_empty() { return Some("the annotated recording is saved"); }
        if self.scroll.is_some() { return Some("the scrolling capture ends"); }
        if self.read_job.is_some() { return Some("the text is read"); }
        if !self.saves.is_empty() { return Some("the screenshot is saved"); }
        if self.copying() { return Some("the picture is copied"); }
        // A settings write on its way. Not every `Files` job: the
        // once-a-second look would make the gate flicker, and a file left
        // broken by a hand edit would hold the update for good.
        if !self.unsaved.settled() { return Some("your settings are saved"); }
        None
    }

    /// Windows the person may still want, which Restart now may close (the
    /// editor asks its own question first).
    fn busy_open(&self) -> Option<&'static str> {
        if self.overlay.is_some() || self.color_pick.is_some() { return Some("you close the editor"); }
        if !self.pinned.is_empty() { return Some("you close your pinned pictures"); }
        None
    }

    /// The signals thread's update timer set for the next daily check: the
    /// later of when it is due and a little after start, or off with checks
    /// off. Asked again after each check, a change of the switch, the clock
    /// being set and a wake from sleep.
    #[cfg(target_os = "windows")]
    pub(crate) fn arm_update_timer(&mut self) {
        let Some(signals) = &self.signals else { return };
        let s = &self.app_state;
        let due = update_check::next_due(self.settings.check_for_updates, s.last_update_check, s.last_update_attempt, unix_now())
            .map(|secs| (std::time::UNIX_EPOCH + Duration::from_secs(secs)).max(self.upd.first_look));
        signals.send(SignalsCmd::UpdateDue(due));
    }

    /// The update timer reached its time: the daily check runs if the wall
    /// clock agrees it is due, and the timer is set again otherwise.
    #[cfg(target_os = "windows")]
    pub(crate) fn update_due(&mut self) {
        let s = &self.app_state;
        if update_check::due(self.settings.check_for_updates, s.last_update_check, s.last_update_attempt, unix_now()) {
            self.start_check(false);
        } else {
            self.arm_update_timer();
        }
    }

    /// Start a check unless one is running. `explicit`: asked for by the
    /// person, so a failure is shown even with the switch off.
    pub(crate) fn start_check(&mut self, explicit: bool) {
        if self.upd.check.is_some() { return; }
        let (answer, rx) = waking_channel(&self.waker);
        start_check_job(self.workers.update_check, UpdateCheckJob { stop: CancelFlag::new(), answer });
        self.upd.check = Some((rx, explicit));
        self.push_updates();
    }

    /// The release check's answer, judged for this machine and install.
    fn drain_check(&mut self) {
        let Some((rx, _)) = self.upd.check.as_ref() else { return };
        let checked = match rx.try_recv() {
            Ok(UpdateChecked(raw)) => raw,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("the check stopped unexpectedly".to_owned()),
        };
        self.upd.check = None;
        let (install, _) = self.install;
        let found = checked.and_then(|raw| update_check::checked(raw, install, std::env::consts::OS, std::env::consts::ARCH));
        let at = unix_now();
        self.app_state.last_update_attempt = Some(at);
        match found {
            Ok(found) => {
                let s = &mut self.app_state;
                s.last_update_check = Some(at);
                s.last_update_error = None;
                // A newer release whose floor could not be read is not
                // offered this time: what was known stays.
                if let Some(found) = found {
                    s.latest_asset = found.asset;
                    s.latest_known = Some(found.release);
                }
            }
            Err(why) => self.app_state.last_update_error = Some(why),
        }
        self.save_state();
        self.refresh_update_row();
        #[cfg(target_os = "windows")]
        self.arm_update_timer();
    }

    /// The download's progress and its end. True when the run changed.
    fn drain_download(&mut self) -> bool {
        let Some(run) = self.upd.run.as_mut() else { return false };
        let Phase::Downloading { events, .. } = &run.phase else { return false };
        let mut done = None;
        loop {
            match events.try_recv() {
                Ok(DownloadEvent::Progress(_)) => {}
                Ok(DownloadEvent::Done(ready)) => { done = Some(ready); break; }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => { done = Some(Err("the update stopped unexpectedly".to_owned())); break; }
            }
        }
        let Some(ready) = done else { return false };
        run.phase = match ready {
            Ok(handoff) => Phase::Ready(handoff),
            Err(why) => Phase::Failed(why),
        };
        if let Phase::Failed(why) = &run.phase {
            let why = why.clone();
            self.report_update_failure(why);
        }
        true
    }

    /// Starts an `UpdateSwap` step, unless one is on its way.
    fn start_swap(&mut self, what: SwapWhat) {
        if self.upd.swap.is_some() { return; }
        let (answer, rx) = waking_channel(&self.waker);
        start_swap_job(self.workers.update_swap, UpdateSwapJob { what, answer });
        self.upd.swap = Some(rx);
    }

    /// What an `UpdateSwap` step did. True when the run changed.
    fn drain_swap(&mut self, loop_target: &ActiveEventLoop) -> bool {
        let Some(rx) = self.upd.swap.as_ref() else { return false };
        let swapped = match rx.try_recv() {
            Ok(s) => s,
            Err(TryRecvError::Empty) => return false,
            // Nothing is known about the step: the run is left as it is.
            Err(TryRecvError::Disconnected) => { self.upd.swap = None; return false; }
        };
        self.upd.swap = None;
        match swapped {
            Swapped::Discarded => false,
            Swapped::PutIn { handoff, result } => {
                let Some(run) = self.upd.run.as_mut() else { return false };
                if !matches!(run.phase, Phase::Stranded(_)) { return false; }
                match (result, handoff.in_place()) {
                    (Ok(()), Some(next)) => { run.phase = Phase::Ready(next); true }
                    _ => false,
                }
            }
            Swapped::Finished { handoff, finish } => { self.handed_off(loop_target, handoff, finish); true }
        }
    }

    /// The loop's poll: the daily check, a finished check, the run.
    pub(crate) fn poll_updates(&mut self, loop_target: &ActiveEventLoop) {
        let now = Instant::now();
        #[cfg(not(target_os = "windows"))]
        if now >= self.upd.next_poll {
            // Asked by the wall clock every minute: a monotonic clock stops
            // while the PC sleeps.
            self.upd.next_poll = now + update_check::POLL_EVERY;
            let s = &self.app_state;
            if update_check::due(self.settings.check_for_updates, s.last_update_check, s.last_update_attempt, unix_now()) {
                self.start_check(false);
            }
        }
        self.drain_check();
        let mut changed = self.drain_download();
        changed |= self.drain_swap(loop_target);
        let ready = matches!(self.upd.run.as_ref().map(|r| &r.phase), Some(Phase::Ready(_)));
        if !ready { self.upd.restart_asked = false; self.upd.restart_go = false; }
        // Restart now was asked and the editor it asked about closed through
        // its discard (decided at the close, `restart_after_close`): the pins
        // and the eyedropper close too, as Restart now does.
        if self.upd.restart_go && self.overlay.is_none() && self.busy_working().is_none() {
            self.color_pick = None;
            self.pinned.clear();
            self.upd.restart_go = false;
        }
        // Ready and nothing busy: go.
        if ready && self.busy().is_none() {
            self.hand_off();
            changed = true;
        }
        // Stranded: put the prepared build in every few seconds, whatever
        // is busy (nothing is started, so no work is lost), so a Snapflare
        // is at the install as soon as it can be. Then only starting it is
        // left, and that goes through the one Ready gate above: when nothing
        // is busy, `hand_off` saves, records the attempt, starts and exits.
        // The put-in's answer makes the run Ready (`drain_swap`).
        if now >= self.upd.stranded_retry {
            self.upd.stranded_retry = now + std::time::Duration::from_secs(5);
            let stranded = self.upd.run.as_ref().and_then(|r| match &r.phase { Phase::Stranded(h) => Some(h.clone()), _ => None });
            if let Some(h) = stranded { self.start_swap(SwapWhat::PutIn(h)); }
        }
        if changed { self.refresh_update_row(); }
        self.push_updates();
    }

    /// While the run is stranded, when its prepared build is put in again
    /// (`poll_updates` does it; the loop wakes for it).
    pub(crate) fn stranded_retry_at(&self) -> Option<Instant> {
        matches!(self.upd.run.as_ref().map(|r| &r.phase), Some(Phase::Stranded(_))).then_some(self.upd.stranded_retry)
    }

    /// The Settings window and the tray row follow what is known.
    pub(crate) fn push_updates(&mut self) {
        if self.settings_view.is_none() { return; }
        let info = self.updates_info();
        if let Some(v) = self.settings_view.as_mut() { v.set_updates(info); }
    }

    /// The native menu's update row, from what is known now.
    pub(crate) fn refresh_update_row(&mut self) {
        let row = self.updates_info().tray_row();
        if let Some(t) = &self.tray { t.set_update_row(row.as_deref()); }
    }

    /// A failure: on Windows a message box (a `Dialog` job, never shown on
    /// the loop), elsewhere or while a key is being listened for (a box
    /// would take focus) a notification.
    fn report_update_failure(&mut self, why: String) {
        log!("update failed: {why}");
        // With Settings open its card already says it (and lights the
        // Updates row): a notification is enough then.
        if cfg!(windows) && self.listen.session.is_none() && self.settings_view.is_none() {
            crate::file_dialog::show_box("Snapflare update failed", &why, true);
        } else {
            notify("Snapflare update failed", &why, true);
        }
    }

    /// Update now: start a run with the stored file. Try again: the failed
    /// run's own file and checksum.
    pub(crate) fn start_update(&mut self) {
        let (tag, url, sha256, size) = match retry_source(self.upd.run.as_ref()) {
            Retry::Busy => return,
            Retry::Again(a) => a,
            Retry::Fresh => {
                let info = self.updates_info();
                let Some(a) = info.asset_for_latest().cloned() else { return };
                (a.tag, a.url, a.sha256, a.size)
            }
        };
        self.upd.not_installed = None;
        let phase = match update_check::refusal(self.install.0) {
            // A package manager owns this copy: no download at all.
            Some(why) => {
                self.report_update_failure(why.clone());
                Phase::Failed(why)
            }
            None => {
                let (events, rx) = waking_channel(&self.waker);
                let got = Arc::new(AtomicU64::new(0));
                start_download_job(self.workers.update_download, UpdateDownloadJob {
                    url: url.clone(), sha256: sha256.clone(), total: size, appimage: appimage_path(),
                    got: got.clone(), stop: CancelFlag::new(), events,
                });
                Phase::Downloading { events: rx, got }
            }
        };
        self.upd.run = Some(UpdateRun { tag, url, sha256, size, phase });
        self.refresh_update_row();
        self.push_updates();
    }

    /// The hand-off, with nothing busy: record the attempt, then an
    /// `UpdateSwap` job writes it, swaps and starts; `handed_off` takes its
    /// answer.
    pub(crate) fn hand_off(&mut self) {
        if self.upd.swap.is_some() { return; }
        let Some(run) = self.upd.run.as_mut() else { return };
        let Phase::Ready(handoff) = std::mem::replace(&mut run.phase, Phase::Installing) else { return };
        let tag = run.tag.clone();
        self.end_listening();
        // Settings changes still unsaved stay with the app: written by a
        // later try while it runs on, or by the binary after the loop ends,
        // before this copy lets the new one start. The binary also waits
        // for the last recent capture's write then.
        self.app_state.update_attempt = Some(UpdateAttempt { tag, kind: handoff.kind().to_owned(), at: unix_now() });
        let state = self.app_state.clone();
        self.start_swap(SwapWhat::Finish { handoff, state_path: self.paths.state.clone(), state });
    }

    /// The hand-off's answer: the new build started (exit now), or why not.
    fn handed_off(&mut self, loop_target: &ActiveEventLoop, handoff: Handoff, outcome: Finish) {
        let tag = self.upd.run.as_ref().map(|r| r.tag.clone()).unwrap_or_default();
        if outcome != Finish::Started {
            // Still running: the attempt is not one.
            self.app_state.update_attempt = None;
            self.save_state();
        }
        match outcome {
            Finish::Started => {
                // A launch while this copy takes its time to exit waits for
                // it to go and then runs, instead of seeing a running copy
                // and leaving none.
                #[cfg(windows)]
                if let Some(s) = &self.signals { s.send(SignalsCmd::Closing); }
                loop_target.exit();
            }
            Finish::Installed(why) => {
                log!("update: installed, but the new build didn't start ({why})");
                if let Some(r) = self.upd.run.as_mut() { r.phase = Phase::Installed(handoff); }
                notify("Snapflare is updated", &format!("Snapflare {} is installed. Restart to use it.", crate::settings_form::updates::plain(&tag)), false);
            }
            Finish::Failed { why, intact: true } => {
                self.start_swap(SwapWhat::Discard(handoff));
                if let Some(r) = self.upd.run.as_mut() { r.phase = Phase::Failed(why.clone()); }
                self.report_update_failure(why);
            }
            // With the running build gone, the prepared copy is the only
            // Snapflare there: keep it and keep trying to put it in.
            Finish::Failed { why, intact: false } => {
                if let Some(r) = self.upd.run.as_mut() { r.phase = Phase::Stranded(handoff); }
                self.report_update_failure(format!("{why}. Snapflare keeps trying to finish it."));
            }
        }
    }

    /// Start-up: an update handed off earlier whose version is newer than
    /// this one never started. Say so once, then forget it.
    pub(crate) fn check_update_attempt(&mut self) {
        let Some(a) = self.app_state.update_attempt.take() else { return };
        self.save_state();
        if update_check::is_newer(&a.tag, env!("CARGO_PKG_VERSION")) {
            notify("Snapflare: the update didn't install",
                   &format!("Snapflare {} didn't start. Try again from Settings > Updates.", crate::settings_form::updates::plain(&a.tag)), true);
            self.upd.not_installed = Some(a.tag);
        }
    }

    /// A button on the Updates page.
    pub(crate) fn update_button(&mut self, b: UpdateBtn, loop_target: &ActiveEventLoop) {
        let info = self.updates_info();
        match b {
            UpdateBtn::UpdateNow | UpdateBtn::TryAgain => self.start_update(),
            UpdateBtn::Download => { if let Some(a) = info.asset_for_latest() { open_url(&a.url); } }
            UpdateBtn::CopyCommand => {
                if let snapflare_core::install_channel::UpdateAction::Managed { command: Some(cmd), .. } = &info.action {
                    let what = snapflare_platform::jobs::CopyWhat::Text(cmd.clone());
                    self.copy_then(what, super::capture::CopyThen::Command(cmd.clone()));
                }
            }
            UpdateBtn::SeeReleases => { open_url(&update_check::releases_page()); }
            UpdateBtn::CheckNow => self.start_check(true),
            UpdateBtn::RestartNow => {
                // Only offered when no work is under way. The editor asks
                // about unsaved marks its own way; pinned pictures close.
                if self.busy_working().is_none() {
                    // The editor decides first: with marks to lose it asks,
                    // and until it closes nothing else is touched.
                    let editor_gone = match self.overlay.as_mut().map(|ov| ov.ask_to_close()) {
                        None => true,
                        Some(true) => { self.close_editor(&OverlayOutcome::Cancelled); true }
                        Some(false) => false,
                    };
                    // Asked: once the editor closes (its question answered),
                    // the poll closes the rest and hands off.
                    self.upd.restart_asked = !editor_gone;
                    if editor_gone {
                        self.color_pick = None;
                        self.pinned.clear();
                        if self.busy().is_none() { self.hand_off(); }
                    }
                }
            }
            UpdateBtn::Restart => {
                // Installed but not started: starting it again goes through
                // the same gate as Restart now (never past running work, the
                // editor asked first, settings saved, the attempt recorded).
                if let Some(run) = self.upd.run.as_mut() {
                    if let Phase::Installed(h) = &run.phase {
                        if let Some(next) = h.in_place() { run.phase = Phase::Ready(next); }
                    }
                }
                if matches!(self.upd.run.as_ref().map(|r| &r.phase), Some(Phase::Ready(_))) {
                    self.update_button(UpdateBtn::RestartNow, loop_target);
                }
            }
        }
        self.push_updates();
    }

    // ── listening for a key ─────────────────────────────────────────────

    /// Start listening for `target` in `owner`'s window: the newest Change
    /// wins, the shortcuts let go until it ends.
    pub(crate) fn start_listening(&mut self, owner: Owner, target: Target) {
        self.end_listening();
        self.listen.left = None;
        self.listen.gen += 1;
        #[cfg(windows)]
        let raw_running = matches!(target, Target::Shortcut(_)) && self.signals.as_ref().is_some_and(|s| s.raw_keys());
        #[cfg(not(windows))]
        let raw_running = false;
        self.listen.session = Some(Session::new(self.listen.gen, owner, target, raw_running));
        self.sync_hotkeys_with_settings();
        #[cfg(windows)]
        if raw_running {
            if let Some(s) = &self.signals { s.send(SignalsCmd::Listen(Some(self.listen.gen))); }
        }
        self.show_listening();
    }

    /// End the session, binding nothing.
    pub(crate) fn end_listening(&mut self) {
        if self.listen.session.take().is_none() { return; }
        #[cfg(windows)]
        if let Some(s) = &self.signals { s.send(SignalsCmd::Listen(None)); }
        self.sync_hotkeys_with_settings();
        self.show_listening();
    }

    /// The owning window shows the session as it is.
    fn show_listening(&mut self) {
        let (target, msg) = match &self.listen.session {
            Some(s) if s.owner == Owner::Settings => (Some(s.target), s.message.clone()),
            _ => (None, None),
        };
        let left_in = |owner: Owner| self.listen.left.clone().filter(|l| l.0 == owner).map(|(_, t, m)| (t, m));
        let (settings_left, welcome_left) = (left_in(Owner::Settings), left_in(Owner::Welcome));
        if let Some(v) = self.settings_view.as_mut() {
            v.set_listening(target, msg);
            v.set_left_message(settings_left);
        }
        let (target, msg) = match &self.listen.session {
            Some(s) if s.owner == Owner::Welcome => (Some(s.target), s.message.clone()),
            // Welcome shows a kept refusal as its row's message.
            _ => (None, welcome_left.map(|(_, m)| m)),
        };
        if let Some(v) = self.firstrun_view.as_mut() { v.set_listening(target, msg); }
    }

    /// A key from a window event of `owner`'s window.
    pub(crate) fn listening_window_key(&mut self, owner: Owner, ev: &winit::event::KeyEvent, mods: winit::keyboard::ModifiersState) -> bool {
        let Some(s) = self.listen.session.as_ref() else { return false };
        if s.owner != owner { return false; }
        if ev.repeat { return true; }
        let (vk, hk_mods, escape) = crate::settings_form::keys::window_key(ev.physical_key, mods);
        let k = KeyIn { vk, mods: hk_mods, escape, at: Instant::now(), source: Source::Window };
        if ev.state == winit::event::ElementState::Pressed {
            self.listening_step(|s, settings| s.key(k, settings));
        } else {
            self.listening_step(|s, settings| s.key_up(k, settings));
        }
        true
    }

    /// The owner window gained or lost focus.
    pub(crate) fn listening_focus(&mut self, owner: Owner, focused: bool) {
        if self.listen.session.as_ref().is_some_and(|s| s.owner == owner) {
            let at = Instant::now();
            self.listening_step(|s, _| s.focus(focused, at));
        }
    }

    /// A raw key the signals thread heard for a listening session.
    #[cfg(windows)]
    pub(crate) fn listening_raw_key(&mut self, k: snapflare_platform::signals_api::RawKey) {
        if Some(k.session) != self.listen.session.as_ref().map(|s| s.gen) { return; }
        let ki = KeyIn { vk: Some(k.vk as u32), mods: k.mods, escape: k.vk == 0x1B, at: k.at, source: Source::Raw };
        self.listening_step(|s, settings| s.key(ki, settings));
    }

    /// The signals thread's answer to a [`Step::Trial`] of session `gen`.
    #[cfg(windows)]
    pub(crate) fn listening_trial(&mut self, gen: u64, hk: snapflare_core::settings::Hotkey, free: bool) {
        if Some(gen) != self.listen.session.as_ref().map(|s| s.gen) { return; }
        self.listening_step(|s, _| s.trial(hk, free));
    }

    /// The listening deadline: the trial window and the focus grace.
    pub(crate) fn poll_listening(&mut self) {
        if self.listen.session.is_some() {
            let now = Instant::now();
            self.listening_step(|s, _| s.tick(now));
        }
    }

    fn listening_step(&mut self, f: impl FnOnce(&mut Session, &AppSettings) -> Step) {
        let settings = self.settings.clone();
        let Some(s) = self.listen.session.as_mut() else { return };
        let mut step = f(s, &settings);
        loop {
            match step {
                Step::Nothing => break,
                Step::Say(_) => { self.show_listening(); break; }
                Step::Trial(hk) => {
                    // The signals thread tries it and answers
                    // (`listening_trial`).
                    #[cfg(windows)]
                    if let Some(signals) = &self.signals {
                        let gen = self.listen.gen;
                        signals.send(SignalsCmd::Trial { gen, hotkey: hk });
                        break;
                    }
                    let Some(s) = self.listen.session.as_mut() else { break };
                    step = s.trial(hk, true);
                }
                Step::BindShortcut(a, hk) => {
                    // Saved first, so ending the session registers the new
                    // keys once, not the old ones and then the new.
                    let mut next = self.settings.clone();
                    next.set_hotkey_for(a, Some(hk));
                    self.store_patch(snapflare_core::settings_store::diff(&self.settings, &next));
                    // A typing key now gone from typing is said in its row.
                    let owner = self.listen.session.as_ref().map(|s| (s.owner, s.target));
                    if let (Some((owner, target)), Some(note)) = (owner, rebind::typing_note(hk)) {
                        self.listen.left = Some((owner, target, note));
                    }
                    self.end_listening();
                    break;
                }
                Step::BindHold(h, key) => {
                    let mut next = self.settings.clone();
                    let name = key.name();
                    match h {
                        crate::settings_form::layout::Hold::Capture => next.switch_key = name,
                        crate::settings_form::layout::Hold::Qr => next.qr_switch_key = name,
                        crate::settings_form::layout::Hold::Scroll => next.scroll_switch_key = name,
                    }
                    self.store_patch(snapflare_core::settings_store::diff(&self.settings, &next));
                    self.end_listening();
                    break;
                }
                Step::End => {
                    // Ended because focus stayed away, right after a refusal:
                    // the refusal stays in its row.
                    if let Some(s) = self.listen.session.as_ref().filter(|s| s.away()) {
                        if let Some(m) = s.message.clone() { self.listen.left = Some((s.owner, s.target, m)); }
                    }
                    self.end_listening();
                    break;
                }
            }
        }
    }

}

#[allow(dead_code)]
fn _uses(_: rebind::Owner) {}

#[cfg(test)]
mod tests {
    use super::*;

    /// Everything that must finish before an update restarts Snapflare.
    #[test]
    fn busy_covers_every_worker() {
        let src = include_str!("updating.rs");
        let body = &src[src.find("pub(crate) fn busy_working(").unwrap()..];
        let body = &body[..body.find("fn update_button").unwrap_or(body.len()).min(body.find("/// Start a check").unwrap_or(body.len()))];
        for worker in ["self.rec.is_some()", "gif_job", "converting()", "self.burns",
                       "self.scroll", "read_job", "self.overlay", "color_pick", "self.pinned"] {
            assert!(body.contains(worker), "busy() misses {worker}");
        }
    }

    #[test]
    fn try_again_takes_the_failed_runs_own_file_and_a_run_under_way_blocks() {
        use super::{retry_source, Phase, Retry, UpdateRun};
        assert_eq!(retry_source(None), Retry::Fresh);
        let failed = UpdateRun { tag: "v1.8.1".into(), url: "https://dl/old.msi".into(), sha256: Some("ab".into()), size: Some(9),
                                 phase: Phase::Failed("checksum".into()) };
        assert_eq!(retry_source(Some(&failed)),
                   Retry::Again(("v1.8.1".into(), "https://dl/old.msi".into(), Some("ab".into()), Some(9))));
        let installing = UpdateRun { phase: Phase::Installing, ..failed };
        assert_eq!(retry_source(Some(&installing)), Retry::Busy);
        // A stranded run is never retried with a fresh download: its file
        // is the only Snapflare at the install.
        let stranded = UpdateRun { phase: Phase::Stranded(Handoff::Msi { msi: "x.msi".into() }), ..installing };
        assert_eq!(retry_source(Some(&stranded)), Retry::Busy);
    }

    fn never_runs<R>(_t: &snapflare_platform::wake::WorkerToken, _job: R) { panic!("a refused job never runs"); }

    #[test]
    fn each_update_step_that_cannot_start_answers_its_own_failure() {
        use snapflare_platform::wake::Waker;
        let waker = Waker::new();
        crate::wake::install_pool(&waker);
        crate::wake::refuse_every_start();
        let (answer, rx) = waking_channel(&waker);
        start_check_job(Entry::new(never_runs), UpdateCheckJob { stop: CancelFlag::new(), answer });
        assert!(matches!(rx.try_recv(), Ok(UpdateChecked(Err(_)))));
        let (events, rx) = waking_channel(&waker);
        let job = UpdateDownloadJob { url: "https://dl/a.msi".into(), sha256: None, total: None, appimage: None,
                                      got: Default::default(), stop: CancelFlag::new(), events };
        start_download_job(Entry::new(never_runs), job);
        assert!(matches!(rx.try_recv(), Ok(DownloadEvent::Done(Err(_)))));
        let (answer, rx) = waking_channel(&waker);
        let handoff = Handoff::Msi { msi: "a.msi".into() };
        let what = SwapWhat::Finish { handoff: handoff.clone(), state_path: "state.json".into(), state: Default::default() };
        start_swap_job(Entry::new(never_runs), UpdateSwapJob { what, answer });
        match rx.try_recv() {
            Ok(Swapped::Finished { handoff: h, finish: Finish::Failed { intact: true, .. } }) => assert_eq!(h, handoff),
            other => panic!("the hand-off that never started keeps the running build: {other:?}"),
        }
    }

    /// A stranded run waits for nothing before it puts its build in (the
    /// put-in starts nothing, so no work is lost), then is Ready with only
    /// the start left, which the one Ready gate (`hand_off`) does.
    #[test]
    fn a_stranded_build_goes_in_whatever_is_busy_and_starts_through_the_gate() {
        let src = include_str!("updating.rs");
        let body = &src[src.find("// Stranded: put the prepared build in").unwrap()..];
        let body = &body[..body.find("if changed {").unwrap()];
        assert!(!body.contains("busy()") && !body.contains("busy_working()"), "no busy gate on the put-in");
        assert!(body.contains("SwapWhat::PutIn(h)"));
        assert!(!body.contains("Finish {") && !body.contains("hand_off("), "it never starts the build itself");
        // Its answer makes the run Ready, with only the start left.
        let answer = &src[src.find("Swapped::PutIn { handoff, result } =>").unwrap()..];
        let answer = &answer[..answer.find("Swapped::Finished").unwrap()];
        assert!(answer.contains("Phase::Ready(next)") && !answer.contains("busy"), "{answer}");
        let h = Handoff::Swap { beside: "a.new".into(), target: "a.exe".into(), appimage: false };
        assert!(matches!(h.in_place(), Some(Handoff::InPlace { program }) if program == std::path::Path::new("a.exe")));
        // Installed's Restart goes through Restart now, never straight to start and exit.
        let restart = &src[src.find("UpdateBtn::Restart =>").unwrap()..];
        let cut = restart.char_indices().map(|(i, _)| i).take_while(|&i| i <= 800).last().unwrap_or(0);
        let restart = &restart[..cut];
        assert!(restart.contains("self.update_button(UpdateBtn::RestartNow, loop_target)"), "{restart}");
        assert!(!restart.contains("SwapWhat::Finish"), "never straight to start and exit");
    }

    #[test]
    fn a_remembered_restart_goes_only_when_the_editor_closed_through_its_yes() {
        use super::restart_after_close;
        assert!(restart_after_close(true, true), "closed through its discard: go ahead");
        assert!(!restart_after_close(true, false), "kept editing, then pinned or copied: withdrawn");
        assert!(!restart_after_close(false, true), "nothing was asked");
        // Wired at the close itself, the one path every editor close takes,
        // never by polling the editor's state.
        let events = include_str!("events.rs");
        let close = &events[events.find("fn close_editor").unwrap()..];
        let drop = close.find("self.overlay = None").unwrap();
        let decide = close.find("restart_after_close(").expect("the close decides");
        assert!(decide < drop, "decided before the editor is dropped");
        let src = include_str!("updating.rs");
        let code = &src[..src.find("mod tests").unwrap()];
        assert!(code.contains("self.upd.restart_go && self.overlay.is_none()"), "the poll acts on the close's answer");
        assert!(!code.contains("asking_to_close"), "no polling of the question");
    }

    #[test]
    fn a_visit_fetches_when_what_is_known_is_an_hour_old() {
        use super::visit_fetches;
        let now = 1_800_000_000;
        assert!(visit_fetches(true, None, now));
        assert!(!visit_fetches(true, Some(now - 600), now));
        assert!(visit_fetches(true, Some(now - 3600), now));
        assert!(!visit_fetches(false, None, now), "off: only Check now fetches");
        // A stamp from the future (the clock was set back) is not trusted.
        assert!(visit_fetches(true, Some(now + 600), now));
    }

    /// Raw keyboard registration is one per process and belongs to the raw
    /// keys thread: nothing else may ask winit for device events.
    #[test]
    fn nothing_else_registers_for_raw_device_events() {
        fn walk(dir: &std::path::Path, hits: &mut Vec<String>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() { walk(&p, hits); continue; }
                if p.extension().is_some_and(|x| x == "rs") {
                    let text = std::fs::read_to_string(&p).unwrap();
                    let code = text.split("#[cfg(test)]").next().unwrap_or("");
                    if code.contains("listen_device_events") { hits.push(p.display().to_string()); }
                }
            }
        }
        let mut hits = Vec::new();
        walk(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut hits);
        assert!(hits.is_empty(), "{hits:?}");
    }
}
