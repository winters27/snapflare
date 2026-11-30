//! Settings: the Settings window, putting new settings into effect, and
//! keeping `settings.json` and the running app in step (changes written as
//! patches, hand edits picked up while running).

use std::path::Path;

use super::*;
use snapflare_core::log;
use snapflare_core::settings_store::{self as store, Patch, StoreError};
use snapflare_platform::jobs::{
    FilesAnswer, FilesJob, FilesWhat, FoldersAnswer, FoldersJob, Looked, WriteFailed, WriteFolder, Written,
};
use snapflare_platform::wake::{Entry, WakingSender};

/// Settings changes in use but not yet confirmed on disk. Each write sent
/// carries all of them, so a write that fails, or one overtaken by a later
/// one, loses nothing; they are cleared only when the newest write lands.
#[derive(Default)]
pub(super) struct Unsaved {
    patch: Patch,
    /// The generation of the newest write sent, and of the newest answered.
    sent: u64,
    answered: u64,
}

impl Unsaved {
    /// Adds `later` to what is unsaved; the write to send now, and its
    /// generation.
    pub(super) fn add(&mut self, later: Patch) -> (u64, Patch) {
        store::merge(&mut self.patch, later);
        self.next()
    }

    /// Everything unsaved becomes `whole` (an import replaces the file).
    pub(super) fn replace(&mut self, whole: Patch) -> u64 {
        self.patch = whole;
        self.sent += 1;
        self.sent
    }

    /// The write that sends everything unsaved again, if anything is.
    pub(super) fn resend(&mut self) -> Option<(u64, Patch)> { (!self.patch.is_empty()).then(|| self.next()) }

    fn next(&mut self) -> (u64, Patch) {
        self.sent += 1;
        (self.sent, self.patch.clone())
    }

    /// A write answered. True when it is the newest sent, whose result the
    /// loop takes; an older one was overtaken by a write that carries all of
    /// it. The newest landing clears what was unsaved.
    pub(super) fn answered(&mut self, gen: u64, landed: bool) -> bool {
        self.answered = self.answered.max(gen);
        let newest = gen == self.sent;
        if newest && landed { self.patch.clear(); }
        newest
    }

    /// Every write sent has answered.
    pub(super) fn settled(&self) -> bool { self.answered == self.sent }

    pub(super) fn is_empty(&self) -> bool { self.patch.is_empty() }

    pub(super) fn into_patch(self) -> Option<Patch> { (!self.patch.is_empty()).then_some(self.patch) }
}

/// Starts a `Files` job; a start that fails answers on `answer` as that
/// job's own failure.
pub(super) fn start_files(entry: Entry<FilesJob>, what: FilesWhat, answer: &WakingSender<FilesAnswer>) {
    let failed = answer.clone();
    let again = what.clone();
    let job = FilesJob { what, answer: answer.clone() };
    let _ = crate::wake::start_job(crate::wake::WorkerKind::Files, entry, job, move |why| {
        let _ = failed.send(again.failed(why));
    });
}

/// Starts a `Probe` job resolving `asked`; a start that fails answers on
/// `answer` like any other `Probe`.
pub(super) fn start_folders_probe(entry: Entry<FoldersJob>, asked: FolderSettings, answer: &WakingSender<FoldersAnswer>) {
    let failed = answer.clone();
    let again = asked.clone();
    let job = FoldersJob { asked, answer: answer.clone() };
    let _ = crate::wake::start_job(crate::wake::WorkerKind::Probe, entry, job, move |why| {
        let _ = failed.send(FoldersAnswer { asked: again, found: Err(why) });
    });
}

/// Keeps a `Probe` answer in `kept` when it is for the settings `in_use`.
/// `None`: it is for older settings, so a new probe is due; otherwise
/// whether `kept` changed.
pub(super) fn take_probe_answer(kept: &mut Folders, in_use: &FolderSettings, a: FoldersAnswer) -> Option<bool> {
    if a.asked != *in_use { return None; }
    let Ok(found) = a.found else { return Some(false) };
    if found == *kept { return Some(false); }
    *kept = found;
    Some(true)
}

/// Whether a refused shortcut is Frame Fang's doing: a Frame Fang started
/// after us (on a machine where it had no folder when we started, so its
/// lock is not ours) is running and holds keys. Never asked while we hold its
/// lock, which would read as taken by ourselves. Never by process name: the
/// lock is what says a Frame Fang runs.
pub(super) fn frame_fang_holds_keys(we_hold_its_lock: bool) -> bool {
    !we_hold_its_lock && snapflare_core::brand::old_config_dir().is_some_and(|d| crate::allowlisted::frame_fang_lock_taken(&d))
}

impl TrayApp {
    /// The tray's Settings row. The window is built the first time it is
    /// asked for, so nothing of it exists until then; asking again while it
    /// is open does nothing.
    pub(super) fn show_settings(&mut self, loop_target: &ActiveEventLoop) {
        self.open_settings_on(loop_target, crate::settings_form::Page::General);
    }

    /// Open Settings on `page`, or switch an open one to it and bring it
    /// forward (restoring it if minimized).
    ///
    /// The shortcuts stay on while it is open, except while a key is being
    /// listened for (see `sync_hotkeys_with_settings`).
    pub(super) fn open_settings_on(&mut self, loop_target: &ActiveEventLoop, page: crate::settings_form::Page) {
        if let Some(v) = self.settings_view.as_mut() {
            v.open_page(page);
            return;
        }
        match SettingsView::new(loop_target, self.settings.clone(), page, self.updates_info()) {
            Ok(mut view) => {
                view.set_refused(self.refused.clone());
                view.set_portal(self.portal_hotkey);
                view.set_folders(self.folders.clone());
                view.set_held(self.held.clone());
                view.set_kept(self.kept_rows(), self.attn.fast_startup);
                self.settings_view = Some(view);
            }
            Err(e) => log!("Settings window: {e}"),
        }
    }

    /// Global shortcuts off exactly while a key is being listened for:
    /// binding one means pressing it, and that press must reach the
    /// listener instead of starting a capture. Back on as soon as it ends.
    pub(super) fn sync_hotkeys_with_settings(&mut self) {
        // A shortcut that is a bare typing key is off while the editor is
        // open: its tools and its text use those keys.
        let typing_off = self.overlay.is_some();
        let typing_changed = typing_off != self.typing_keys_off
            && snapflare_core::settings::without_typing_shortcuts(&self.settings) != self.settings;
        self.typing_keys_off = typing_off;
        let want_off = self.listen.session.is_some();
        if want_off == self.hotkeys_held_off {
            if typing_changed && !want_off { self.register_hotkeys(); }
            return;
        }
        self.hotkeys_held_off = want_off;
        if want_off {
            #[cfg(not(target_os = "windows"))]
            if let Some(hk) = self.hotkeys.as_mut() { hk.unregister_all(); }
            #[cfg(target_os = "windows")]
            if let Some(s) = &self.signals { s.send(SignalsCmd::Release); }
        } else {
            self.register_hotkeys();
        }
    }

    /// Called from the window event router after the settings dialog
    /// produces an outcome. `Changed` applies and saves at once (there is
    /// no Save button); `Closed` closes it (the caller then turns back on
    /// any shortcuts a waiting box held off); `OpenJson` opens
    /// settings.json and leaves the dialog open. `true` closes it.
    pub(super) fn apply_settings_outcome(&mut self, outcome: SettingsOutcome, loop_target: &ActiveEventLoop) -> bool {
        use crate::rebind::Owner;
        // Any action in Settings retires a refusal left from an ended session
        // of its own.
        if self.listen.left.as_ref().is_some_and(|l| l.0 == Owner::Settings) {
            self.listen.left = None;
            if let Some(v) = self.settings_view.as_mut() { v.set_left_message(None); }
        }
        match outcome {
            SettingsOutcome::Patch(p) => self.store_patch(p),
            SettingsOutcome::Replace(s) => { self.end_listening(); self.store_replace(s) }
            SettingsOutcome::Closed => {
                if self.listen.session.as_ref().is_some_and(|s| s.owner == Owner::Settings) { self.end_listening(); }
                return true;
            }
            SettingsOutcome::OpenJson => self.open_settings_file(),
            SettingsOutcome::Export(path, settings) => self.files(FilesWhat::Export { path, settings }),
            SettingsOutcome::Import(path) => self.files(FilesWhat::Import { path }),
            SettingsOutcome::Listen(t) => self.start_listening(Owner::Settings, t),
            SettingsOutcome::StopListening => {
                if self.listen.session.as_ref().is_some_and(|s| s.owner == Owner::Settings) { self.end_listening(); }
            }
            SettingsOutcome::Update(b) => self.update_button(b, loop_target),
            SettingsOutcome::OpenUrl(url) => open_url(&url),
            SettingsOutcome::FindFolders => self.probe_folders(),
            SettingsOutcome::OpenSystemPage(page) => {
                if let Err(e) = open_system_page(page, OnFail::SystemPageInSettings) {
                    if let Some(v) = self.settings_view.as_mut() { v.set_system_error(e); }
                }
            }
            SettingsOutcome::VisitedUpdates => {
                // A visit fetches with the daily check on when what is known
                // is over an hour old; Check now always fetches.
                if updating::visit_fetches(self.settings.check_for_updates, self.app_state.last_update_check,
                                           snapflare_core::app_state::unix_now()) {
                    self.start_check(false);
                }
            }
            // The Recording page's rows: the encoders checked, the
            // microphones listed (each job decides what needs doing).
            SettingsOutcome::RecordingOpened => {
                self.push_rec_probe();
                self.push_rec_mics();
            }
            SettingsOutcome::ProbeTryAgain => self.push_rec_probe_again(),
            SettingsOutcome::HeldPick(at, pick) => self.held_pick(at, pick),
            SettingsOutcome::KeptDelete(at) => self.delete_kept(at),
        }
        false
    }

    /// What the Recording page shows from the loop: the probe, the
    /// microphones, whether one records. Given to an open Settings each
    /// pass; it redraws only on a change.
    pub(super) fn show_recording_in_settings(&mut self) {
        let Some(v) = self.settings_view.as_mut() else { return };
        v.set_recording_shown(crate::settings_form::RecordingShown {
            summary: self.rec_probe.summary.clone(),
            probing: self.rec_probe.running,
            mics: self.rec_mics.list.clone(),
            listing_mics: self.rec_mics.listing,
            recording: self.rec.is_some(),
        });
    }

    /// Edit as JSON: settings.json in the system's editor for it, written
    /// out first if it does not exist yet so there is a file to open (the
    /// open follows the `Files` answer).
    fn open_settings_file(&mut self) {
        self.files(FilesWhat::EnsureJson { path: self.paths.settings.clone(), settings: self.settings.clone() });
    }

    /// Starts a `Files` job; its answer comes back to `drain_files`.
    pub(super) fn files(&self, what: FilesWhat) { start_files(self.workers.files, what, &self.files_tx) }

    /// Asks a `Probe` job where screenshots and recordings go now, and
    /// which FFmpeg to use. A probe already running takes this one's place,
    /// and its answer, being for older settings, asks again.
    pub(super) fn probe_folders(&self) {
        start_folders_probe(self.workers.probe, FolderSettings::of(&self.settings), &self.folders_tx);
    }

    /// A save or recording went into `used`, not the kept folder `kept`:
    /// the folder came up or went away since the last probe, so the menu
    /// and Settings catch up.
    pub(super) fn wrote_into(&self, used: &Path, kept: &Path) {
        if used != kept { self.probe_folders(); }
    }
}

/// The folder a save or recording goes to, decided by its worker as it
/// writes: `setting` while it is a folder then, else the folder the last
/// probe fell back to (`kept`, when it is not the setting's own), else the
/// system folder `system`, else the temp folder.
pub(super) fn write_folder(setting: &str, kept: &Path, system: Option<&Path>) -> WriteFolder {
    let fallback = if !setting.is_empty() && kept == Path::new(setting) {
        system.map_or_else(std::env::temp_dir, Path::to_path_buf)
    } else {
        kept.to_path_buf()
    };
    WriteFolder { setting: setting.to_owned(), fallback }
}

impl TrayApp {

    /// The folders and FFmpeg a `Probe` found, kept when they are for the
    /// settings in use and shown in Settings.
    pub(super) fn drain_folders(&mut self) {
        let answers: Vec<FoldersAnswer> = self.folders_rx.try_iter().collect();
        for a in answers {
            match take_probe_answer(&mut self.folders, &FolderSettings::of(&self.settings), a) {
                None => self.probe_folders(),
                Some(true) => {
                    if let Some(v) = self.settings_view.as_mut() { v.set_folders(self.folders.clone()); }
                    if let Some(v) = self.firstrun_view.as_mut() { v.set_rival(self.folders.rival.map(|r| r.name)); }
                }
                Some(false) => {}
            }
        }
    }

    /// Make `new` the settings in use: the color scheme, the sign-in
    /// entry, the tray's tooltip and menu words, and the shortcuts. The
    /// shortcuts wait while a Settings box is waiting for a key, and come
    /// on when it is done.
    pub(super) fn apply_settings(&mut self, new: AppSettings) {
        let old = std::mem::replace(&mut self.settings, new);
        if FolderSettings::of(&old) != FolderSettings::of(&self.settings) { self.probe_folders(); }
        crate::look::apply(&self.settings);
        // Turned off (Settings, a hand edit or an import): what was kept
        // is deleted.
        if old.keep_recent != self.settings.keep_recent {
            self.recent.set_enabled(self.settings.keep_recent);
        }
        if old.check_for_updates != self.settings.check_for_updates {
            self.refresh_update_row();
            #[cfg(target_os = "windows")]
            self.arm_update_timer();
        }
        if old.start_with_windows != self.settings.start_with_windows {
            self.files(FilesWhat::Autostart { on: self.settings.start_with_windows });
        }
        // Every surface that quotes a hotkey (the hover tooltip and the
        // menu rows) is rebuilt in place, so a rebind shows at once.
        if let Some(t) = &self.tray {
            if let Err(e) = t.set_tooltip(&self.tooltip_now()) {
                log!("tray tooltip: {e}");
            }
            t.set_hotkey_labels(&menu_labels(&self.settings, self.portal_hotkey));
            t.set_format(self.settings.record_format());
        }
        let keys = |s: &AppSettings| (s.hotkey_bindings(), s.switch_key.clone());
        if !self.hotkeys_held_off && keys(&old) != keys(&self.settings) {
            self.register_hotkeys();
        }
    }

    /// Register the configured shortcuts. A rebind the user just made is
    /// the one failure they will notice and least expect (on the portal
    /// backend it can be refused outright), so say so where they look.
    #[cfg(not(target_os = "windows"))]
    pub(super) fn register_hotkeys(&mut self) {
        let settings = self.registered_settings();
        let Some(hk) = self.hotkeys.as_mut() else { return };
        let refused = apply_hotkeys(hk, &settings);
        self.show_refused(refused);
    }

    /// Windows: the signals thread registers them and answers
    /// (`hotkeys_answered`).
    #[cfg(target_os = "windows")]
    pub(crate) fn register_hotkeys(&mut self) {
        if let Some(s) = &self.signals { s.send(bindings_cmd(&self.registered_settings())); }
    }

    /// The settings whose shortcuts are registered now.
    fn registered_settings(&self) -> AppSettings {
        if self.typing_keys_off { snapflare_core::settings::without_typing_shortcuts(&self.settings) } else { self.settings.clone() }
    }

    /// The signals thread's answer to the bindings. The first is start-up's:
    /// only a capture shortcut that won't work is said, once the tray is
    /// there. Later ones are rebinds, said where the person looks.
    #[cfg(target_os = "windows")]
    pub(super) fn hotkeys_answered(&mut self, statuses: Vec<snapflare_platform::signals_api::HotkeyStatus>) {
        let refused = refused_of(&self.settings, statuses);
        if self.hotkeys_started { return self.show_refused(refused); }
        self.hotkeys_started = true;
        let problem = start_problem(&self.settings, refused);
        // Another screenshot tool on Print Screen: said once at start-up,
        // unless the shortcut already failed for a reason of its own.
        self.rival_notice = problem.is_none()
            .then(|| crate::system_shortcuts::print_screen_rival_advice(&self.settings.hotkey(), self.folders.rival))
            .flatten();
        log_how_to_capture(&self.settings, problem.is_some(), false);
        self.hotkey_error = problem;
        if self.tray_built { self.say_hotkey_notice(); }
    }

    /// The registration's refusals: kept for Settings and the welcome
    /// window, and each one said.
    fn show_refused(&mut self, refused: Vec<(HotkeyAction, snapflare_platform::Error)>) {
        self.refused = refused.iter().map(|(a, _)| *a).collect();
        if let Some(v) = self.settings_view.as_mut() { v.set_refused(self.refused.clone()); }
        let capture_refused = self.refused.contains(&HotkeyAction::Capture);
        if let Some(v) = self.firstrun_view.as_mut() { v.set_refused(capture_refused); }
        let frame_fang = !refused.is_empty() && frame_fang_holds_keys(self.old_config.is_some());
        for (action, e) in refused {
            let why = if frame_fang {
                "Frame Fang is running and holds your shortcut; quit it from its tray icon.".to_owned()
            } else {
                e.to_string()
            };
            notify("Snapflare: couldn't set that shortcut", &format!("{}: {why}", action.label()), true);
        }
    }

    /// Save a change: it is in use everywhere at once (tray, Settings
    /// window, open editor), and a `Files` job applies it to `settings.json`
    /// as the file is on disk then (see `settings_store`). While the file
    /// doesn't parse the change is used but kept back, and written once the
    /// file is fixed.
    pub(super) fn store_patch(&mut self, patch: Patch) {
        if patch.is_empty() { return; }
        let (in_use, refused) = store::apply(&self.settings, &patch);
        if !refused.is_empty() { log!("snapflare: settings refused {refused:?}"); }
        let (gen, all) = self.unsaved.add(patch);
        self.files(FilesWhat::Patch { gen, path: self.paths.settings.clone(), patch: all });
        self.adopt_settings(in_use);
    }

    /// Import: these settings replace the file.
    pub(super) fn store_replace(&mut self, mut s: AppSettings) {
        s.clamp();
        // Every key, so a retry after a failure writes the whole import.
        let gen = self.unsaved.replace(store::whole(&s));
        self.files(FilesWhat::Replace { gen, path: self.paths.settings.clone(), settings: s.clone() });
        self.adopt_settings(s);
    }

    /// Every change not yet on disk, sent as one write.
    fn write_unsaved(&mut self) {
        if let Some((gen, all)) = self.unsaved.resend() {
            self.files(FilesWhat::Patch { gen, path: self.paths.settings.clone(), patch: all });
        }
    }

    /// The `Files` answers since the last drain.
    pub(super) fn drain_files(&mut self, loop_target: &ActiveEventLoop) {
        let answers: Vec<FilesAnswer> = self.files_rx.try_iter().collect();
        for a in answers { self.files_answered(a, loop_target); }
    }

    fn files_answered(&mut self, a: FilesAnswer, loop_target: &ActiveEventLoop) {
        match a {
            FilesAnswer::Settings { gen, result } => self.settings_written(gen, result),
            FilesAnswer::Looked(looked) => self.settings_looked(looked),
            FilesAnswer::JsonReady { path, stamp, result } => {
                if stamp.is_some() { self.settings_stamp = stamp; }
                if let Err(e) = result {
                    notify("Snapflare: settings not saved yet", &snapflare_core::failure::settings_write_failure(&e), true);
                }
                open_url(&path.to_string_lossy());
            }
            FilesAnswer::StateSaved(Ok(())) => {}
            FilesAnswer::StateSaved(Err(e)) => log!("snapflare: state.json: {e}"),
            FilesAnswer::Exported { path, result } => {
                if let Some(v) = self.settings_view.as_mut() { v.exported(&path, result); }
            }
            FilesAnswer::Imported { path, result } => {
                // The window turns what it read into its own outcomes (the
                // replace, a stop to listening), taken here as if from it.
                let outs = self.settings_view.as_mut()
                    .map(|v| { v.imported(&path, result); v.take_outcomes() })
                    .unwrap_or_default();
                for out in outs {
                    if self.apply_settings_outcome(out, loop_target) { self.settings_view = None; break; }
                }
            }
            FilesAnswer::FolderMade { path, result } => {
                if let Err(e) = result { log!("snapflare: couldn't make {}: {e}", path.display()); }
                open_url(&path.to_string_lossy());
            }
            FilesAnswer::TrayPromotion(Some((title, body))) => notify(&title, &body, false),
            FilesAnswer::TrayPromotion(None) => {}
            FilesAnswer::FrameLogged(Ok(())) => {}
            FilesAnswer::FrameLogged(Err(e)) => log!("snapflare: snapflare-frames.log: {e}"),
            FilesAnswer::Autostart(Ok(())) => {}
            FilesAnswer::Autostart(Err(e)) => {
                log!("start with system: {e}");
                notify("Snapflare: start with system", &e, true);
            }
        }
    }

    /// A settings write answered. Only the newest write's result is taken:
    /// an older one was overtaken by a write that carries all of it.
    fn settings_written(&mut self, gen: u64, result: Result<Written, WriteFailed>) {
        if let Ok(w) = &result { self.settings_stamp = Some(w.stamp); }
        if !self.unsaved.answered(gen, result.is_ok()) { return; }
        match result {
            Ok(w) => {
                self.settings_bad_reported = None;
                self.settings_unparsable = false;
                self.settings_io_failing = false;
                self.settings_retry.succeeded();
                if !w.refused.is_empty() { log!("snapflare: settings refused {:?}", w.refused); }
                // The file's settings: these changes on top of any hand edit.
                if w.settings != self.settings { self.adopt_settings(w.settings); }
            }
            Err(WriteFailed::Unparsable { why, stamp }) => {
                self.settings_unparsable = true;
                if self.settings_bad_reported != stamp {
                    self.settings_bad_reported = stamp;
                    notify("Snapflare: settings.json has a mistake",
                        &format!("{}. Your change is in use and is saved once the file is fixed.", StoreError::Unparsable(why)),
                        true);
                }
            }
            Err(WriteFailed::Io(why)) => {
                // Kept and tried again on `SettingsWriteRetry`, 1 s first
                // (the file may only be locked for a moment by a scanner).
                if !self.settings_io_failing {
                    self.settings_io_failing = true;
                    notify("Snapflare: settings not saved yet", &snapflare_core::failure::settings_write_failure(&why), true);
                }
                self.settings_retry.failed(Instant::now());
            }
        }
    }

    /// A look at the file answered. A version we wrote ourselves is
    /// ignored; a hand edit is taken everywhere.
    fn settings_looked(&mut self, looked: Looked) {
        self.settings_looking = false;
        if std::mem::take(&mut self.settings_look_again) { self.look_at_settings_file(); }
        let Looked::Changed { stamp, read } = looked else { return };
        if Some(stamp) == self.settings_stamp { return; }
        self.settings_stamp = Some(stamp);
        match read {
            Ok(s) => {
                self.settings_bad_reported = None;
                self.settings_unparsable = false;
                // A change held back while the file was broken goes in now,
                // on top of this version.
                if !self.unsaved.is_empty() { return self.write_unsaved(); }
                if s != self.settings { self.adopt_settings(s); }
            }
            Err(why) => {
                if self.settings_bad_reported == Some(stamp) { return; }
                self.settings_bad_reported = Some(stamp);
                notify("Snapflare: settings.json has a mistake",
                    &format!("{}. Snapflare keeps your current settings until it's fixed.", StoreError::Unparsable(why)),
                    true);
            }
        }
    }

    /// Make `new` the settings of every holder: the Settings window (its
    /// draft and the base it diffs from), an open editor (keeping its own
    /// changes not yet sent), and the tray itself.
    pub(super) fn adopt_settings(&mut self, new: AppSettings) {
        if let Some(v) = self.settings_view.as_mut() { v.replace_draft(new.clone()); }
        if let Some(v) = self.firstrun_view.as_mut() { v.adopt_settings(&new); }
        if let Some(ov) = self.overlay.as_mut() { ov.adopt_settings(&new); }
        self.apply_settings(new);
    }

    /// Save what the open editor changed (a tool, a color, the capture
    /// mode). Called after every call into it.
    pub(super) fn drain_overlay_patch(&mut self) {
        if let Some(p) = self.overlay.as_mut().and_then(|o| o.take_patch()) {
            self.store_patch(p);
        }
    }

    /// The settings write retry's deadline: a change that couldn't be
    /// written (a locked file) is tried again, once the last try has
    /// answered (a failed answer arms the next). The signals thread's
    /// watch says when the file changed by hand.
    pub(super) fn retry_settings_write(&mut self, now: Instant) {
        if !self.settings_retry.take_due(now) { return; }
        if self.settings_io_failing && !self.settings_unparsable && self.unsaved.settled() { self.write_unsaved(); }
    }

    /// Reads `settings.json` again for a hand edit (Edit as JSON, or any
    /// editor), to apply it everywhere. A file that doesn't parse changes
    /// nothing, and says what is wrong once per version. One look at a time;
    /// a change seen meanwhile looks once more after it.
    pub(super) fn look_at_settings_file(&mut self) {
        if self.settings_looking { self.settings_look_again = true; return; }
        self.settings_looking = true;
        self.files(FilesWhat::Look { path: self.paths.settings.clone(), known: self.settings_stamp });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use snapflare_platform::wake::{waking_channel, Waker, WorkerToken};

    fn toggle(on: bool) -> Patch {
        let mut p = Patch::new();
        p.insert("AutoCopy".into(), serde_json::Value::Bool(on));
        p
    }

    #[test]
    fn two_quick_patches_land_in_order_and_only_the_second_is_taken() {
        let mut unsaved = Unsaved::default();
        let (first, on) = unsaved.add(toggle(true));
        let (second, off) = unsaved.add(toggle(false));
        assert_eq!((first, second), (1, 2));
        assert_eq!(on["AutoCopy"], true);
        assert_eq!(off["AutoCopy"], false, "the later write carries the toggle as the second patch left it");
        assert!(!unsaved.answered(first, true), "the first answer is overtaken: its contents are not taken");
        assert!(!unsaved.is_empty(), "nor does it clear what the second still has to write");
        assert!(!unsaved.settled(), "a write is still on its way: the update gate waits");
        assert!(unsaved.answered(second, true));
        assert!(unsaved.is_empty() && unsaved.settled());
    }

    /// The settings writes a resting app sent: each one's refused start
    /// answered as its own I/O failure, taken as the drain would.
    fn take_writes(app: &mut TrayApp) -> usize {
        let answers: Vec<FilesAnswer> = app.files_rx.try_iter().collect();
        let mut writes = 0;
        for a in answers {
            if let FilesAnswer::Settings { gen, result } = a { writes += 1; app.settings_written(gen, result); }
        }
        writes
    }

    #[test]
    fn a_settings_write_that_failed_on_the_disk_is_tried_again_at_its_deadline() {
        use crate::schedule::{control_flow, Deadline};
        let mut app = TrayApp::resting();
        app.store_patch(toggle(true));
        assert_eq!(take_writes(&mut app), 1);
        let at = app.settings_retry.at.expect("armed");
        let now = at - Duration::from_secs(1);
        app.refresh_schedule(now);
        assert_eq!(control_flow(&app.schedule, now), winit::event_loop::ControlFlow::WaitUntil(at));
        app.due(at - Duration::from_millis(1));
        assert_eq!(take_writes(&mut app), 0, "not before its time");
        app.due(at);
        assert_eq!(take_writes(&mut app), 1, "the write went again");
        // That one failed too: the next waits twice as long.
        let again = app.settings_retry.at.expect("armed again");
        assert!(again - Instant::now() > Duration::from_millis(1900), "{:?}", again - Instant::now());
        app.refresh_schedule(Instant::now());
        assert_eq!(app.schedule.at(Deadline::SettingsWriteRetry), Some(again));
    }

    #[test]
    fn a_failed_newest_write_keeps_every_change_for_the_retry() {
        let mut unsaved = Unsaved::default();
        let (a, _) = unsaved.add(toggle(true));
        let mut theme = Patch::new();
        theme.insert("Theme".into(), serde_json::Value::String("Green".into()));
        let (b, _) = unsaved.add(theme);
        assert!(!unsaved.answered(a, true));
        assert!(unsaved.answered(b, false));
        let (c, again) = unsaved.resend().expect("still unsaved");
        assert_eq!(c, 3);
        assert_eq!((again["AutoCopy"].as_bool(), again["Theme"].as_str()), (Some(true), Some("Green")));
        assert_eq!(unsaved.into_patch().map(|p| p.len()), Some(2), "and the end of the run writes them");
    }

    fn files_never_run(_t: &WorkerToken, _job: FilesJob) { panic!("a refused write never runs"); }

    #[test]
    fn a_files_job_that_cannot_start_answers_its_own_failure() {
        let waker = Waker::new();
        crate::wake::install_pool(&waker);
        crate::wake::refuse_every_start();
        let (tx, answers) = waking_channel(&waker);
        let what = FilesWhat::Patch { gen: 4, path: "settings.json".into(), patch: toggle(true) };
        start_files(Entry::new(files_never_run), what, &tx);
        let answer = answers.try_recv().expect("the failed start answers");
        assert!(matches!(answer, FilesAnswer::Settings { gen: 4, result: Err(WriteFailed::Io(_)) }), "{answer:?}");
    }

    fn never_runs(_t: &WorkerToken, _job: FoldersJob) { panic!("a refused probe never runs"); }

    #[test]
    fn a_probe_that_cannot_start_answers_its_own_failure() {
        let waker = Waker::new();
        crate::wake::install_pool(&waker);
        crate::wake::refuse_every_start();
        let (tx, answers) = waking_channel(&waker);
        let asked = FolderSettings { screenshots: "D:\\Shots".into(), recordings: String::new() };
        start_folders_probe(Entry::new(never_runs), asked.clone(), &tx);
        let answer = answers.try_recv().expect("the failed start answers");
        assert_eq!(answer.asked, asked);
        assert!(answer.found.is_err());
    }

    #[test]
    fn a_probe_answer_updates_the_kept_folders() {
        let in_use = FolderSettings { recordings: "D:\\Clips".into(), ..Default::default() };
        let mut kept = Folders::default();
        let found = Folders { recordings: "D:\\Clips".into(), ..Default::default() };
        let answer = FoldersAnswer { asked: in_use.clone(), found: Ok(found.clone()) };
        assert_eq!(take_probe_answer(&mut kept, &in_use, answer), Some(true));
        assert_eq!(kept.recordings, found.recordings);
        let gone = FoldersAnswer { asked: in_use.clone(), found: Ok(Folders::default()) };
        assert_eq!(take_probe_answer(&mut kept, &in_use, gone), Some(true));
        assert_eq!(kept.recordings, std::path::PathBuf::new(), "a folder gone since is no longer found");
        let older = FoldersAnswer { asked: FolderSettings::default(), found: Ok(found) };
        assert_eq!(take_probe_answer(&mut kept, &in_use, older), None, "older settings ask again");
        assert_eq!(kept.recordings, std::path::PathBuf::new());
        let failed = FoldersAnswer { asked: in_use.clone(), found: Err("refused".into()) };
        assert_eq!(take_probe_answer(&mut kept, &in_use, failed), Some(false));
    }
}
