//! Keeping the app going between window events: the tray icon, the pass
//! each wake makes over everything without a window event of its own, the
//! deadlines it arms and runs, and what each tray menu row does.

use super::*;
use snapflare_core::log;

/// Within this long after the tray menu closed, a click on the icon is the
/// same click that closed it.
const MENU_REOPEN_GUARD: Duration = Duration::from_millis(350);

impl TrayApp {
    /// Make the tray icon, once, from inside the running event loop.
    ///
    /// macOS needs this: a status item created before NSApplication has
    /// finished launching never shows up in the menu bar. Windows and Linux
    /// would accept it earlier, but one path for everyone is simpler.
    ///
    /// Failing here can't be quiet. With no icon there is no menu and so no
    /// Exit, and the app would be an invisible process nobody can close. So
    /// the About window opens in its place (closing it quits, see the
    /// `AboutOutcome::Closed` handling) and a notice says why.
    pub(super) fn ensure_tray(&mut self, loop_target: &ActiveEventLoop) {
        if self.tray_built { return; }
        self.tray_built = true;
        match Tray::new(tray_tooltip(&self.settings), &menu_labels(&self.settings, self.portal_hotkey)) {
            Ok(t) => {
                t.set_format(self.settings.record_format());
                t.set_last_region(self.app_state.last_region.is_some());
                self.tray = Some(t);
                // Frame Fang's icon was on the taskbar; ours starts hidden.
                self.files(snapflare_platform::jobs::FilesWhat::TrayPromotion);
            }
            Err(e) => {
                log!("tray icon: {e}");
                notify("Snapflare: no tray icon",
                    &format!("{e}\n\nSettings is open instead; closing it quits Snapflare."),
                    true);
                self.show_about(loop_target);
                if self.settings_view.is_none() {
                    // Neither an icon nor a window: nothing on screen leads
                    // to this process any more, so end it rather than tick
                    // away unseen.
                    log!("No tray icon and no window to show instead; quitting.");
                    #[cfg(windows)]
                    if let Some(s) = &self.signals { s.send(SignalsCmd::Closing); }
                    loop_target.exit();
                }
            }
        }
        // What this launch asked for: `--settings`, or a capture a running
        // copy that ended first never answered.
        match self.open_first.take() {
            Some(snapflare_core::run::RequestKind::Settings) => self.show_settings(loop_target),
            // A first run opens Welcome, never a capture under it.
            Some(snapflare_core::run::RequestKind::Capture) if !self.first_run => self.capture(),
            _ => {}
        }
        // An update handed off last time whose version never started.
        self.check_update_attempt();
        // The native menu's update row from what state.json knows.
        self.refresh_update_row();
        self.say_hotkey_notice();
    }

    /// Start-up's word about the capture shortcut, once the tray is there.
    /// A notice only when the person has something to fix. A portal
    /// shortcut that registered simply works and needs no word.
    pub(super) fn say_hotkey_notice(&mut self) {
        if let Some(reason) = self.hotkey_error.take() {
            notify("Snapflare: capture shortcut unavailable", &reason, true);
        } else if let Some(advice) = self.rival_notice.take() {
            notify("Snapflare: Print Screen is shared", &advice, true);
        }
    }

    /// The drain's last part, on every wake, over everything that has no
    /// window event of its own: the tray, the hotkeys, background jobs and
    /// the small windows' looks on the clock, each of which asks for a
    /// frame only when what it shows changed. The order is kept as it is on
    /// purpose (the tray's own loop runs before its events are read, for
    /// instance).
    pub(super) fn poll(&mut self, loop_target: &ActiveEventLoop) {
        // A change the editor made on its own tick is saved too.
        self.drain_overlay_patch();
        // A picture we copied and someone else has since replaced: let
        // Windows free it here (it waits for us to touch the clipboard).
        // The clipboard's change notice wakes the loop for it; a retry
        // waits for its own deadline.
        if self.clip_retry.at.is_none() { self.release_clipboard(); }
        // The "Copied" pill fades on a clock, and closes at its end.
        if self.toast.as_mut().is_some_and(|t| !t.tick()) { self.toast = None; }
        self.poll_tray(loop_target);
        // The capture dock animates on time, not on events.
        if let Some(ov) = self.overlay.as_mut() { ov.tick(); }
        // A full-screen capture window holds on to the keyboard, so it still
        // hears Esc when Windows hands the keyboard to something else: while
        // one is behind another window (a foreground change wakes the loop
        // for this), or a countdown runs, the signals thread holds Esc.
        #[cfg(windows)]
        {
            let behind = self.overlay.as_mut().is_some_and(|ov| ov.guard_focus());
            let behind = self.color_pick.as_mut().is_some_and(|c| c.guard_focus()) || behind;
            let wanted = behind || self.countdown.is_some();
            if wanted != self.esc_held {
                self.esc_held = wanted;
                if let Some(s) = &self.signals { s.send(SignalsCmd::Esc(wanted)); }
            }
        }
        // An open Settings window takes a picker's answer, whose change is
        // applied here.
        if let Some(v) = self.settings_view.as_mut() { v.tick(); }
        let outs = self.settings_view.as_mut().map(|v| v.take_outcomes()).unwrap_or_default();
        for out in outs {
            if self.apply_settings_outcome(out, loop_target) { self.settings_view = None; break; }
        }
        self.sync_hotkeys_with_settings();
        #[cfg(not(target_os = "windows"))]
        self.poll_hotkeys();
        self.poll_gif_job();
        self.poll_burns();
        self.poll_remux();
        self.poll_held();
        self.poll_attention();
        self.poll_rec_probe();
        self.poll_rec_mics();
        self.show_recording_in_settings();
        self.poll_read_job(loop_target);
        self.poll_recent();
        self.poll_scroll(loop_target);
        // These animate even with the mouse elsewhere: the REC dot blinks,
        // and the update check and the video converter take in their
        // workers' answers and keep their "working" dots moving.
        if let Some(v) = &self.recording_view { v.tick(); }
        #[cfg(target_os = "windows")]
        self.tick_rings();
        if let Some(v) = self.convert_video_view.as_mut() { v.tick(); }
        if let Some(v) = self.convert_image_view.as_mut() { v.tick(); }
        if let Some(v) = &self.firstrun_view { v.tick(); }
        // The daily check, a finished check, the update run.
        self.poll_updates(loop_target);
        // Last, over what this pass opened and closed: whether the app is
        // in Background now, and any trim a busy owner left pending.
        let now = Instant::now();
        self.trims.observe(self.background_now(), crate::resources::process_inserts(), now);
        self.run_trims(now);
    }

    /// Whether the app is in Background: no window shown that draws through
    /// the process caches (minimized ones count as hidden, the editor under
    /// its own Save As as shown, pins and the REC panel never count), no
    /// toast, and no job that draws through or fills the caches.
    pub(super) fn background_now(&self) -> bool {
        use crate::resources::Shown;
        let drawing = |open: bool, minimized: bool| open.then_some(Shown::Drawing { minimized });
        let editor = self.overlay.as_ref().map(|_| match self.save_as {
            Some(_) => Shown::ForItsDialog,
            None => Shown::Drawing { minimized: false },
        });
        let shown: Vec<Shown> = [
            editor,
            drawing(self.color_pick.is_some(), false),
            drawing(self.tray_menu.is_some(), false),
            drawing(self.scroll.is_some() || self.scroll_hud.is_some(), false),
            self.settings_view.as_ref().map(|v| Shown::Drawing { minimized: v.minimized() }),
            self.firstrun_view.as_ref().map(|v| Shown::Drawing { minimized: v.minimized() }),
            self.convert_image_view.as_ref().map(|v| Shown::Drawing { minimized: v.minimized() }),
            self.convert_video_view.as_ref().map(|v| Shown::Drawing { minimized: v.minimized() }),
            self.toast.as_ref().map(|_| Shown::Toast),
            self.count_overlay.as_ref().map(|_| Shown::Toast),
            self.recording_view.as_ref().map(|_| Shown::Pin),
        ].into_iter().flatten().chain(self.pinned.iter().map(|_| Shown::Pin)).collect();
        crate::resources::background(&shown, crate::wake::holds_background_now())
    }

    /// The process owners' trims that are due: Background's, once it has
    /// settled, and any a busy owner left pending.
    fn run_trims(&mut self, now: Instant) {
        let mut owners = crate::resources::process();
        let mut list: Vec<&mut dyn crate::resources::Resource> =
            owners.iter_mut().map(|o| o as &mut dyn crate::resources::Resource).collect();
        self.trims.run_due(&mut list, crate::resources::process_inserts, now);
    }

    /// Each deadline whose time came by `now`, as the last wake armed them.
    /// Every one checks its owner first: what the drain just took may have
    /// settled it already.
    pub(super) fn due(&mut self, now: Instant) {
        use crate::schedule::Deadline;
        for d in self.schedule.take_due(now) {
            match d {
                // Their owners look on every pass (`poll`): the wake was
                // all they needed.
                Deadline::WindowFrame(_) | Deadline::ForegroundRetry | Deadline::StrandedRetry => {}
                Deadline::ListeningGrace => self.poll_listening(),
                Deadline::SettingsWriteRetry => self.retry_settings_write(now),
                Deadline::ClipboardRetry => {
                    if self.clip_retry.take_due(now) { self.release_clipboard(); }
                }
                Deadline::Countdown => self.countdown_step(now),
                Deadline::RecorderStartCheck => self.check_recorder_start(now),
                Deadline::QuitBound => self.step_closing(now),
                // `run_trims` below looks at both whatever woke the loop.
                Deadline::TrimRetry | Deadline::BackgroundSettle => {}
                // Below, after the drain's close is stamped.
                Deadline::ProbeSample => {}
                // `about_to_wait` runs the soak step, which needs the loop.
                Deadline::SoakStep => {}
                Deadline::HeldArrival => self.release_arrived(now),
            }
        }
        self.run_trims(now);
        self.probe_due(now);
    }

    /// The windows open (the toast aside, which fades on its own) and
    /// whether a capture is under way, for the probe's close and capture
    /// end stamps.
    fn probe_open_and_busy(&self) -> (usize, bool) {
        let open = [
            self.overlay.is_some(), self.color_pick.is_some(), self.tray_menu.is_some(), self.settings_view.is_some(),
            self.firstrun_view.is_some(), self.convert_image_view.is_some(), self.convert_video_view.is_some(),
            self.scroll_hud.is_some(), self.recording_view.is_some(),
        ].into_iter().filter(|o| *o).count() + self.pinned.len();
        let busy = self.grab.is_some() || !self.saves.is_empty() || !self.copies.is_empty() || self.scroll.is_some()
            || self.read_job.is_some();
        (open, busy)
    }

    /// Every owner's bytes now, read without a lock.
    fn probe_owners(&self) -> Vec<(&'static str, usize)> {
        use crate::resources::Resource as _;
        let mut owners: Vec<(&'static str, usize)> = crate::resources::process().iter().map(|o| (o.name(), o.bytes())).collect();
        if let Some(v) = &self.settings_view { owners.push((v.name(), v.bytes())); }
        if let Some(v) = &self.firstrun_view { owners.push((v.name(), v.bytes())); }
        owners
    }

    /// The probe's look at what closed this pass, then its samples due by
    /// `now`.
    pub(super) fn probe_due(&mut self, now: Instant) {
        if self.probe.is_none() { return; }
        let (open, busy) = self.probe_open_and_busy();
        let owners = self.probe_owners();
        if let Some(p) = self.probe.as_mut() {
            p.observe(open, busy, now);
            p.due(now, &|| owners.clone());
        }
    }

    /// A mark from `--resource-mark`: the probe's baseline, and the label of
    /// the next close or capture end.
    #[cfg(target_os = "windows")]
    pub(super) fn probe_mark(&mut self, label: String, now: Instant) {
        match self.probe.as_mut() {
            Some(p) => {
                log!("probe: mark {label:?}");
                p.mark(label, now);
            }
            None => log!("probe: a mark came with the resource probe off ({}=1 turns it on)",
                snapflare_platform::probe_api::PROBE_ENV),
        }
    }

    /// Asks each owner, at the end of a wake, when it next needs one.
    pub(super) fn refresh_schedule(&mut self, now: Instant) {
        use crate::schedule::{Deadline, WindowKind};
        let frames = [
            (WindowKind::Toast, self.toast.as_ref().and_then(|t| t.next_frame_change(now))),
            (WindowKind::Editor, self.overlay.as_ref().and_then(|o| o.next_frame_change(now))),
            (WindowKind::TrayMenu, self.tray_menu.as_ref().and_then(|m| m.next_frame_change(now))),
            (WindowKind::Settings, self.settings_view.as_ref().and_then(|v| v.next_frame_change(now))),
            (WindowKind::RecIndicator, self.recording_view.as_ref().and_then(|v| v.next_frame_change(now))),
            (WindowKind::ImageConverter, self.convert_image_view.as_ref().and_then(|v| v.next_frame_change(now))),
            (WindowKind::VideoConverter, self.convert_video_view.as_ref().and_then(|v| v.next_frame_change(now))),
            (WindowKind::ScrollHud, self.scroll_hud.as_ref().and_then(|h| h.next_frame_change(now))),
            (WindowKind::ClickRings, self.rings_frame_at(now)),
            (WindowKind::Welcome, self.firstrun_view.as_ref().and_then(|v| v.next_frame_change(now))),
        ];
        for (kind, at) in frames { self.schedule.set(Deadline::WindowFrame(kind), at); }
        let listening = self.listen.session.as_ref().and_then(crate::rebind::Session::deadline);
        self.schedule.set(Deadline::ListeningGrace, listening);
        self.schedule.set(Deadline::StrandedRetry, self.stranded_retry_at());
        self.schedule.set(Deadline::SettingsWriteRetry, self.settings_retry.at);
        self.schedule.set(Deadline::ClipboardRetry, self.clip_retry.at);
        self.schedule.set(Deadline::Countdown, self.countdown.and_then(|c| c.due()));
        #[cfg(windows)]
        let claim = crate::schedule::sooner(
            self.overlay.as_ref().and_then(|o| o.foreground_retry_at(now)),
            self.color_pick.as_ref().and_then(|c| c.foreground_retry_at(now)),
        );
        #[cfg(not(windows))]
        let claim = None;
        self.schedule.set(Deadline::ForegroundRetry, claim);
        self.schedule.set(Deadline::RecorderStartCheck, self.recorder_start_check_at());
        self.schedule.set(Deadline::QuitBound, self.quit_bound_at(now));
        // A time this wake already passed was run by `due`'s trims.
        let ahead = |at: Option<Instant>| at.filter(|t| *t > now);
        self.schedule.set(Deadline::TrimRetry, ahead(self.trims.retry.at));
        self.schedule.set(Deadline::BackgroundSettle, ahead(self.trims.settle));
        self.schedule.set(Deadline::ProbeSample, ahead(self.probe.as_ref().map(crate::probe::Probe::next_at)));
        self.schedule.set(Deadline::HeldArrival, ahead(self.attn.arrival_at));
        #[cfg(feature = "soak")]
        self.schedule.set(Deadline::SoakStep, ahead(self.soak.as_ref().map(|s| s.next)));
    }

    /// Windows: the foreground hook is held exactly while the tray menu or
    /// a full-screen capture window is open.
    #[cfg(windows)]
    pub(super) fn hold_foreground_hook(&mut self) {
        let wanted = self.tray_menu.is_some() || self.color_pick.is_some()
            || self.overlay.as_ref().is_some_and(Overlay::holds_focus);
        if wanted == self.foreground_hook.is_some() { return; }
        self.foreground_hook = if wanted { crate::foreground::ForegroundHook::hold(&self.waker) } else { None };
    }

    /// The tray's own loop (GTK on Linux), then whatever it delivered: a
    /// menu row picked, or a click on the icon, and the app menu's state.
    fn poll_tray(&mut self, loop_target: &ActiveEventLoop) {
        let (picked, clicked) = match &self.tray {
            Some(tray) => {
                // Run first, so menu clicks have reached the channel.
                tray.pump_events();
                (tray.try_recv(), tray.take_click())
            }
            None => (TrayEvent::None, None),
        };
        self.run_tray_event(picked, loop_target);
        if let Some(c) = clicked { self.tray_clicked(c, loop_target); }
        if let Some(m) = self.tray_menu.as_mut() { m.tick(); }
        self.finish_tray_menu(loop_target);
    }

    /// The hotkeys pressed since the last pass, each run in turn.
    #[cfg(not(target_os = "windows"))]
    fn poll_hotkeys(&mut self) {
        // Taken out first: the manager is not borrowed while the actions
        // change `self`.
        let pressed = self.hotkeys.as_ref().map(|hk| hk.drain_pressed()).unwrap_or_default();
        for action in pressed { self.run_hotkey(action); }
    }

    /// What a hotkey's press does: nothing while quitting.
    pub(super) fn run_hotkey(&mut self, action: HotkeyAction) {
        use snapflare_core::read::ReadKind;
        if self.closing() {
            log!("snapflare: {action:?} pressed while quitting; nothing is started");
            return;
        }
        match action {
            HotkeyAction::Capture => self.capture_from_hotkey(),
            HotkeyAction::CaptureFullScreen => self.capture_full_screen(false),
            HotkeyAction::ToggleRecording => self.toggle_recording(),
            HotkeyAction::CaptureLastRegion => self.capture_last_region(false),
            HotkeyAction::CaptureText => self.capture_reading(ReadKind::Text, false),
            HotkeyAction::CaptureQr => self.capture_reading(ReadKind::Qr, false),
            HotkeyAction::CaptureScroll => self.capture_scroll(false),
        }
    }

    /// A later launch's request, which the signals thread took over the
    /// request channel: starting Snapflare again while it runs (its icon
    /// double-clicked, `snapflare` typed) captures, and `--settings` shows
    /// Settings. A capture asked in the first seconds after start-up is
    /// dropped: two launches that close together are a login starting the
    /// app twice, not a wish for a screenshot, and a dimmed full-screen
    /// capture is no way to greet a new desktop. One asked while Welcome is
    /// up brings Welcome to the front instead. While quitting, a launch
    /// cancels the quit before "Quit now" and is then acted on; after it,
    /// nothing is.
    #[cfg(target_os = "windows")]
    pub(super) fn launch_requested(&mut self, kind: snapflare_core::run::RequestKind, loop_target: &ActiveEventLoop) {
        use snapflare_core::run::RequestKind;
        // A mark is the resource probe's alone and never cancels a quit.
        if let RequestKind::Mark { label } = kind { return self.probe_mark(label, Instant::now()); }
        if self.launch_while_closing() { return; }
        match kind {
            RequestKind::Capture if self.started_at.elapsed() < STARTUP_CAPTURE_GRACE => {
                log!("snapflare: a second launch's capture right after start-up was dropped");
            }
            // Welcome up, or only just closed: the launch meant the app, and
            // a frozen dimmed desktop over or right after Welcome reads as
            // Skip having started a capture.
            RequestKind::Capture if welcome_takes_launch(self.firstrun_view.is_some(), self.welcome_closed.map(|t| t.elapsed())) => {
                log!("snapflare: a second launch's capture during Welcome was dropped");
                if let Some(v) = &self.firstrun_view { v.focus(); }
            }
            RequestKind::Capture => {
                log!("snapflare: a second launch captures");
                self.capture()
            }
            RequestKind::Settings => self.show_settings(loop_target),
            RequestKind::SignIn | RequestKind::Relaunched | RequestKind::Mark { .. } => {}
        }
    }

    /// Do what a tray menu row asks, from the native menu or the app's own.
    /// While quitting only Quit counts (as "Quit now"); every other row
    /// starts nothing.
    pub(super) fn run_tray_event(&mut self, ev: TrayEvent, loop_target: &ActiveEventLoop) {
        use snapflare_core::read::ReadKind;
        if self.closing() && !matches!(ev, TrayEvent::None | TrayEvent::Exit) {
            log!("snapflare: {ev:?} while quitting; nothing is started");
            return;
        }
        match ev {
            TrayEvent::None => {}
            TrayEvent::Attention(key, pick) => self.attention_pick(key, pick),
            TrayEvent::AttentionNotice(key) => self.attention_notice(key),
            TrayEvent::HeldKept => self.open_settings_on(loop_target, crate::settings_form::Page::Files),
            TrayEvent::CancelPending => self.cancel_countdown(),
            TrayEvent::Capture => self.capture(),
            TrayEvent::CaptureFullScreen => self.capture_full_screen(true),
            // Picked from a menu, which must be gone before the shot.
            TrayEvent::CaptureLastRegion => self.capture_last_region(true),
            TrayEvent::CaptureText => self.capture_reading(ReadKind::Text, true),
            TrayEvent::CaptureQr => self.capture_reading(ReadKind::Qr, true),
            TrayEvent::CaptureScroll => self.capture_scroll(true),
            TrayEvent::CaptureDelayed(secs) => self.capture_after(Duration::from_secs(secs as u64)),
            TrayEvent::RecentCopy(i) => self.open_recent(i, false),
            TrayEvent::RecentEdit(i) => self.open_recent(i, true),
            TrayEvent::SetFormat(f) => self.set_record_format(f),
            TrayEvent::CancelGif => self.cancel_gif(),
            // Picked from a menu, which must be gone before the screen freezes.
            TrayEvent::StartRecording(opts) => {
                self.open_record_picker(opts, snapflare_core::record::contract::StartRoute::TrayRegion, true)
            }
            TrayEvent::StopRecording => self.stop_recording(),
            TrayEvent::AnnotateLastRecording => self.annotate_last_recording(),
            TrayEvent::OpenSaveFolder => self.open_save_folder(),
            TrayEvent::OpenRecordingsFolder => self.open_recordings_folder(),
            TrayEvent::Settings => self.show_settings(loop_target),
            TrayEvent::About => self.show_about(loop_target),
            TrayEvent::CheckForUpdates => self.show_updates(loop_target),
            TrayEvent::ConvertImage => self.show_convert_image(loop_target),
            TrayEvent::ConvertVideo => self.show_convert_video(loop_target),
            TrayEvent::Exit => self.quit(),
        }
    }

    /// A click on the tray icon (Windows): open the app's menu there, or
    /// close it if it is open, like a native menu.
    pub(super) fn tray_clicked(&mut self, click: crate::tray::TrayClick, loop_target: &ActiveEventLoop) {
        if self.tray_menu.take().is_some() {
            self.tray_menu_closed = Some(Instant::now());
            return;
        }
        // The press on the icon took focus from the open menu, which
        // closed it; this is the same click coming up.
        if self.tray_menu_closed.is_some_and(|t| t.elapsed() < MENU_REOPEN_GUARD) {
            return;
        }
        self.tray_click_at = Some((click.x, click.y));
        // A folder made or removed since the last look counts for the next
        // capture or recording and the menu's rows.
        self.probe_folders();
        let key = |a: HotkeyAction| self.settings.hotkey_for(a).map(|h| h.describe());
        let update = self.updates_info().tray_row();
        let finishing = self.finishing(Instant::now());
        let state = crate::tray_menu::MenuState {
            update_dot: update.as_deref().is_some_and(|t| t.starts_with("Update to")),
            update,
            capture_key: key(HotkeyAction::Capture),
            full_key: key(HotkeyAction::CaptureFullScreen),
            record_key: key(HotkeyAction::ToggleRecording),
            record: self.record_row(),
            capture_counting: self.countdown.is_some_and(|c| c.kind == crate::schedule::CountdownKind::Capture),
            saving: self.finishing_recording(),
            sound: sound_from_name(&self.settings.record_sound),
            last_region: self.app_state.last_region.is_some(),
            format: self.settings.record_format(),
            finishing,
            attention: self.attention_items(),
            held_line: self.held_line(),
            asking: None,
        };
        // Keeping off, or quitting: no RECENT column.
        let recent = (self.settings.keep_recent && finishing.is_none()).then(|| self.recent_list.clone());
        match crate::tray_menu::TrayMenu::new(loop_target, (click.x, click.y), state, recent) {
            Ok(m) => self.tray_menu = Some(m),
            Err(e) => {
                log!("snapflare: tray menu: {e}");
                if let Some(t) = &self.tray { t.show_native_menu(); }
            }
        }
    }

    /// Act on the tray menu's answer once it has one: it closes first, so
    /// it is off the screen before whatever was picked starts.
    pub(super) fn finish_tray_menu(&mut self, loop_target: &ActiveEventLoop) {
        use crate::tray_menu::MenuOutcome;
        let Some(out) = self.tray_menu.as_mut().and_then(|m| m.outcome.take()) else { return };
        if let Some(menu) = self.tray_menu.take() {
            // The Sound and Format chips' choices are kept in settings.json;
            // any click on a Sound chip, its value new or not, also makes
            // the record hotkey follow it.
            if menu.sound_touched() {
                self.sound_touched(menu.sound());
            } else {
                let name = sound_name(menu.sound());
                if self.settings.record_sound != name {
                    let p = patch_of(&self.settings, |s| s.record_sound = name.to_owned());
                    self.store_patch(p);
                }
            }
            if menu.format() != self.settings.record_format() { self.set_record_format(menu.format()); }
        }
        self.tray_menu_closed = Some(Instant::now());
        match out {
            MenuOutcome::Run(ev) => self.run_tray_event(ev, loop_target),
            MenuOutcome::Recent { index, edit } => self.open_recent(index, edit),
            MenuOutcome::Closed => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schedule::{control_flow, Deadline};
    use winit::event_loop::ControlFlow;

    fn ms(n: u64) -> Duration { Duration::from_millis(n) }

    /// The tray at rest, no window shown: a wake arms nothing, so the loop
    /// waits for an event and never wakes on its own.
    #[test]
    fn at_rest_a_wake_arms_nothing_and_the_loop_waits_for_an_event() {
        let mut app = TrayApp::resting();
        let now = Instant::now();
        app.due(now);
        app.refresh_schedule(now);
        for d in Deadline::ALL { assert_eq!(app.schedule.at(d), None, "{d:?}"); }
        assert_eq!(control_flow(&app.schedule, now), ControlFlow::Wait);
    }

    #[test]
    fn a_delayed_capture_counts_down_on_its_deadline_and_esc_ends_it() {
        let mut app = TrayApp::resting();
        app.capture_after(Duration::from_secs(3));
        let next = app.countdown.expect("counting").next;
        let now = next - ms(1000);
        app.refresh_schedule(now);
        assert_eq!(control_flow(&app.schedule, now), ControlFlow::WaitUntil(next));
        // Early: nothing moves.
        app.due(next - ms(1));
        assert_eq!(app.countdown.map(|c| c.steps), Some(3));
        app.due(next);
        app.refresh_schedule(next);
        assert_eq!(app.countdown.map(|c| c.steps), Some(2));
        assert_eq!(app.schedule.at(Deadline::Countdown), Some(next + ms(1000)));
        // Any capture asked meanwhile is dropped; a second countdown too.
        app.capture_after(Duration::from_secs(5));
        app.capture_full_screen(false);
        assert_eq!(app.countdown.map(|c| c.steps), Some(2));
        assert!(app.grab.is_none());
        // Esc (or "Cancel pending capture") ends it, capturing nothing.
        app.cancel_countdown();
        app.refresh_schedule(next);
        assert_eq!(app.countdown, None);
        assert_eq!(app.schedule.at(Deadline::Countdown), None);
        assert!(app.grab.is_none());
    }

    /// Starting Snapflare again while Welcome is up, or just as it closes,
    /// opens no capture over or after it; later it does.
    #[test]
    fn a_second_launch_around_welcome_captures_nothing() {
        assert!(welcome_takes_launch(true, None));
        assert!(welcome_takes_launch(false, Some(ms(300))));
        assert!(!welcome_takes_launch(false, Some(ms(2500))));
        assert!(!welcome_takes_launch(false, None), "no Welcome this run");
    }

    /// A release that found the clipboard held by another app waits for
    /// its deadline and goes again at it.
    #[test]
    fn a_clipboard_release_that_failed_is_tried_again_at_its_deadline() {
        let mut app = TrayApp::resting();
        app.release_answered(true);
        let at = app.clip_retry.at.expect("armed");
        let now = at - ms(20);
        app.refresh_schedule(now);
        assert_eq!(control_flow(&app.schedule, now), ControlFlow::WaitUntil(at));
        app.due(at - ms(1));
        assert_eq!(app.clip_retry.at, Some(at), "not yet");
        app.due(at);
        assert_eq!(app.clip_retry.at, None, "taken at its time");
        // Held again, then let go: nothing more is armed.
        app.release_answered(true);
        assert!(app.clip_retry.at.is_some());
        app.release_answered(false);
        app.refresh_schedule(Instant::now());
        assert_eq!(app.schedule.at(Deadline::ClipboardRetry), None);
    }

    /// `about_to_wait`'s last statement sets the loop's wait from the
    /// schedule, and nothing else in the app sets it.
    #[test]
    fn the_wait_is_set_in_one_place_from_the_schedule() {
        let events = include_str!("events.rs").replace("\r\n", "\n");
        let body = &events[events.find("fn about_to_wait(").unwrap()..];
        let body = &body[..body.find("\n    }\n").unwrap()];
        let last = body.lines().rev().find(|l| !l.trim().is_empty()).unwrap().trim();
        assert_eq!(last, "loop_target.set_control_flow(crate::schedule::control_flow(&self.schedule, now));");
        fn walk(dir: &std::path::Path, hits: &mut Vec<String>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() { walk(&p, hits); continue; }
                if p.extension().is_none_or(|x| x != "rs") { continue; }
                let text = std::fs::read_to_string(&p).unwrap();
                let code = text.split("#[cfg(test)]").next().unwrap_or("");
                hits.extend(std::iter::repeat_n(p.display().to_string(), code.matches("set_control_flow(").count()));
            }
        }
        let mut hits = Vec::new();
        walk(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut hits);
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert!(hits[0].ends_with("events.rs"), "{hits:?}");
    }
}
