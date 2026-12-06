//! winit's side: the loop's callbacks, each wake's drain, and handing each
//! window event to the window it belongs to.

use super::*;
use snapflare_core::log;
#[cfg(target_os = "windows")]
use snapflare_core::record::contract::SessionCmd;

/// Which of the app's windows an event is for.
#[derive(Clone, Copy)]
enum Owner {
    TrayMenu,
    ColorPick,
    Editor,
    Toast,
    ScrollHud,
    Settings,
    RecPanel,
    Welcome,
    ConvertImage,
    ConvertVideo,
    Countdown,
    Pin(usize),
}

/// Outcomes that hand a finished picture out of an in-place capture. The
/// selection they came from is then the region "Capture last region"
/// takes again.
fn hands_out_picture(out: &OverlayOutcome) -> bool {
    matches!(out, OverlayOutcome::Copied(_) | OverlayOutcome::CopiedOpen(_)
        | OverlayOutcome::Accepted(_) | OverlayOutcome::SaveAs(_) | OverlayOutcome::Pinned(..))
}

/// Outcomes after which the capture window or editor closes. (Save As
/// closes it too, but only once the file is written.)
fn closes_editor(out: &OverlayOutcome) -> bool {
    matches!(out, OverlayOutcome::Cancelled | OverlayOutcome::Accepted(_) | OverlayOutcome::AcceptedVideo(_)
        | OverlayOutcome::Copied(_) | OverlayOutcome::Pinned(..) | OverlayOutcome::Record(_)
        | OverlayOutcome::Chosen(_) | OverlayOutcome::Scroll(..))
}

impl TrayApp {
    /// The window `id` belongs to, if it is one of ours. Events for any
    /// other id (a window already closed, say) are ignored.
    fn owner_of(&self, id: WindowId) -> Option<Owner> {
        let windows = [
            (self.tray_menu.as_ref().map(|w| w.window_id()), Owner::TrayMenu),
            (self.color_pick.as_ref().map(|w| w.window_id()), Owner::ColorPick),
            (self.overlay.as_ref().map(|w| w.window_id()), Owner::Editor),
            (self.toast.as_ref().map(|w| w.window_id()), Owner::Toast),
            (self.scroll_hud.as_ref().map(|w| w.window_id()), Owner::ScrollHud),
            (self.settings_view.as_ref().map(|w| w.window_id()), Owner::Settings),
            (self.recording_view.as_ref().map(|w| w.window_id()), Owner::RecPanel),
            (self.firstrun_view.as_ref().map(|w| w.window_id()), Owner::Welcome),
            (self.convert_image_view.as_ref().map(|w| w.window_id()), Owner::ConvertImage),
            (self.convert_video_view.as_ref().map(|w| w.window_id()), Owner::ConvertVideo),
            (self.count_overlay.as_ref().map(|w| w.window_id()), Owner::Countdown),
        ];
        windows.into_iter().find(|(w, _)| *w == Some(id)).map(|(_, owner)| owner)
            .or_else(|| self.pinned.iter().position(|p| p.window_id() == id).map(Owner::Pin))
    }

    /// Without a tray icon, the window being closed may be the last way to
    /// reach the app, and closing it has to quit.
    fn running_without_tray(&self) -> bool {
        self.tray_built && self.tray.is_none()
    }

    /// A long-lived thread died of a panic. Without the signals thread no
    /// hotkey, Esc or update timer works, and without `probe-write` the
    /// probe's readings stop unseen, so the app quits through Quit's gate
    /// (a recording finishes its file first); the others are only logged.
    fn drain_listed_deaths(&mut self) {
        use crate::wake::ThreadEntry;
        let Some(deaths) = self.listed_deaths.as_ref() else { return };
        let names: Vec<&'static str> = deaths.try_iter().map(|crate::wake::ListedDied(name)| name).collect();
        for name in names {
            log!("snapflare: the {name} thread stopped after a panic");
            let ends = name == ThreadEntry::SIGNALS.name() || name == ThreadEntry::PROBE_WRITE.name();
            if ends && !self.closing() { self.quit(); }
        }
    }

    /// What the signals thread told the loop.
    #[cfg(target_os = "windows")]
    fn drain_signals(&mut self, loop_target: &ActiveEventLoop) {
        let events: Vec<SignalsEvent> = self.signal_events.as_ref().map(|rx| rx.try_iter().collect()).unwrap_or_default();
        for event in events {
            match event {
                SignalsEvent::Pressed(action) => self.run_hotkey(action),
                SignalsEvent::Hotkeys(statuses) => self.hotkeys_answered(statuses),
                SignalsEvent::Esc => {
                    if self.countdown.is_some() { self.cancel_countdown(); }
                    if let Some(ov) = self.overlay.as_mut() { ov.outside_esc(); }
                    if let Some(c) = self.color_pick.as_mut() { c.outside_esc(); }
                }
                SignalsEvent::Click { x, y } => self.show_click(loop_target, x, y),
                SignalsEvent::Trial { gen, hotkey, free } => self.listening_trial(gen, hotkey, free),
                SignalsEvent::Key(k) => self.listening_raw_key(k),
                // No check starts while quitting.
                SignalsEvent::UpdateDue if self.closing() => {}
                SignalsEvent::UpdateDue => self.update_due(),
                // The clock set: gdigrab's part starts again on a fresh base.
                SignalsEvent::ClockChanged => {
                    self.arm_update_timer();
                    self.tell_recording(SessionCmd::ClockStep);
                }
                // A wake: a paused recording retries.
                SignalsEvent::Resumed => {
                    self.arm_update_timer();
                    self.tell_recording(SessionCmd::RetrySource);
                }
                SignalsEvent::SessionEnd => self.session_end(Instant::now()),
                SignalsEvent::Lock { locked } => {
                    // The soak driver voids an iteration that saw a lock.
                    #[cfg(feature = "soak")]
                    if let Some(s) = self.soak.as_mut() { s.lock(locked); }
                    self.tell_recording(SessionCmd::Lock { locked });
                }
                // A larger monitor may need a larger proven box; a paused
                // recording retries on the monitors as they are now.
                SignalsEvent::DisplayChanged => {
                    self.push_rec_probe();
                    self.tell_recording(SessionCmd::RetrySource);
                }
                SignalsEvent::DesktopSwitch => self.tell_recording(SessionCmd::RetrySource),
                // A recording's part ends before the machine sleeps (the
                // signals thread holds the notice for it).
                SignalsEvent::Suspending => self.tell_recording(SessionCmd::Suspend),
                SignalsEvent::Launch(kind) => self.launch_requested(kind, loop_target),
                SignalsEvent::SettingsEdited => self.look_at_settings_file(),
                // Its wake is enough: the drain lets go of a replaced
                // picture of ours (`release_clipboard`).
                SignalsEvent::ClipboardChanged => {}
                // A drive with copies kept for it: their release, settled.
                SignalsEvent::VolumeArrived { drives } => self.volume_arrived(drives, Instant::now()),
            }
        }
    }

    /// Everything that came since the last wake: worker answers, the
    /// signals thread's word, the tray, and each window's look on the
    /// clock. Runs on every wake, from `about_to_wait` and from
    /// `user_event` too, since during a native move or size loop winit
    /// delivers the waker's events without `about_to_wait`.
    fn drain(&mut self, loop_target: &ActiveEventLoop) {
        // Cleared before anything is read, so a send from here on wakes
        // the loop again.
        self.waker.begin_drain();
        // A line the panic hook pushed starts no writer by itself.
        log::kick();
        self.drain_listed_deaths();
        #[cfg(target_os = "windows")]
        self.drain_signals(loop_target);
        self.drain_launch_failures();
        self.drain_folders();
        self.drain_files(loop_target);
        self.drain_grabs(loop_target);
        self.drain_saves();
        self.drain_save_as();
        self.drain_copies(loop_target);
        self.drain_video_open(loop_target);
        self.drain_recording(loop_target);
        self.poll(loop_target);
        // What the drain took may have ended what quitting waits for.
        self.step_closing(Instant::now());
    }

    /// Launches that failed: the fallback each asked for.
    fn drain_launch_failures(&mut self) {
        let failed: Vec<_> = self.launch_failed.try_iter().collect();
        for f in failed {
            match f.on_fail {
                OnFail::Log => {}
                OnFail::CopyLink(text) => {
                    self.copy_then(snapflare_platform::jobs::CopyWhat::Text(text), super::capture::CopyThen::Link);
                }
                OnFail::SystemPage => notify("Snapflare: couldn't open that page", &f.why, true),
                OnFail::SystemPageInSettings => {
                    // The log has the shell's reason; the row says it plainly.
                    let why = if cfg!(windows) { "Couldn't open Windows Settings".to_owned() } else { f.why };
                    if let Some(v) = self.settings_view.as_mut() { v.set_system_error(why); }
                }
            }
        }
    }

    /// One event for the capture window or editor, and everything its
    /// answer leads to, in this order: the eyedropper or Save As, the
    /// "Copied" pill's spot, saving the editor's own setting changes, the
    /// remembered region, closing the window, and then the picture's way
    /// out (saved, copied, pinned, recorded, read...). Recording starts
    /// last of all, once the window is gone, so its first frames do not
    /// show the dimmed picker.
    fn editor_event(&mut self, loop_target: &ActiveEventLoop, ev: WindowEvent) {
        let Some(ov) = self.overlay.as_mut() else { return self.drain_overlay_patch() };
        let out = ov.handle_event(ev);
        self.editor_answered(loop_target, out);
    }

    /// What the capture window or editor answered, followed through.
    pub(super) fn editor_answered(&mut self, loop_target: &ActiveEventLoop, out: OverlayOutcome) {
        let Some(ov) = self.overlay.as_mut() else { return self.drain_overlay_patch() };
        let mut picked = if hands_out_picture(&out) { ov.picker_rect() } else { None };
        // Read on the event that picked it: the window may close below.
        if let Some(r) = ov.take_picked_rect() { picked = Some(r); }
        let closes = closes_editor(&out);
        match &out {
            OverlayOutcome::PickScreenColor => self.open_color_pick(),
            OverlayOutcome::SaveAs(img) => self.save_as_from_editor(img),
            _ => {}
        }
        // A copy's toast is placed by the window before it may go: under
        // the picture when the window closes, above it (clear of the action
        // bar) when the editor stays.
        let toast_at = match &out {
            OverlayOutcome::Copied(img) | OverlayOutcome::CopiedOpen(img) => {
                let notice = self.copied_notice(img);
                self.overlay.as_ref().and_then(|ov| crate::toast::placed(&notice, |size| {
                    if closes { ov.notice_spot(size) } else { ov.notice_spot_open(size) }
                }))
            }
            _ => None,
        };
        // A tool, knob or mode the editor changed is saved before it closes.
        self.drain_overlay_patch();
        if let Some(r) = picked {
            self.session_facts = Some(facts_at(&self.session_windows, r));
            self.remember_region(r);
        }
        // A copy that closes the window keeps it up, taking no input, until
        // the picture is on the clipboard, so a paste after it is gone
        // always gets the picture.
        if closes && !matches!(out, OverlayOutcome::Copied(_)) { self.close_editor(&out); }
        match out {
            OverlayOutcome::ReadText(img, kind, flip) => self.start_read(img, kind, flip),
            // The frozen screen is gone, so the real page can scroll now.
            OverlayOutcome::Scroll(area, flip) => self.start_scroll(loop_target, area, flip),
            // The picker let go of the desktop: the picture opens in its own
            // editor window, where it was on screen.
            OverlayOutcome::Chosen(c) => {
                let copy_first = self.region_copies_first();
                self.open_chosen(loop_target, *c, copy_first);
            }
            OverlayOutcome::AcceptedVideo(commit) => {
                if let Some(video) = self.video_annotate.take() { self.burn_annotations(video, commit); }
            }
            OverlayOutcome::Accepted(img) => {
                // With auto-copy the finished picture replaces the raw one
                // copied when the region was picked.
                if self.settings.auto_copy { self.copy_final(img.clone()); }
                self.save_final(img);
            }
            OverlayOutcome::Copied(img) => {
                if let Some(ov) = self.overlay.as_mut() { ov.set_copying(); }
                self.keep_recent(&img);
                let notice = self.copied_notice(&img);
                self.copy_final_then(img, super::capture::CopyThen::CloseEditor { spot: toast_at, notice });
            }
            OverlayOutcome::CopiedOpen(img) => self.copy_with_toast(img, |_, _| toast_at),
            OverlayOutcome::Pinned(payload, at) => self.pin(loop_target, payload, at),
            OverlayOutcome::Record(pick) => self.start_from_pick(pick, loop_target),
            // Continue, Cancelled and SaveAs need nothing more; PickScreenColor
            // was handled above, and only an eyedropper session answers
            // with ColorPicked.
            OverlayOutcome::Continue | OverlayOutcome::Cancelled | OverlayOutcome::SaveAs(_)
            | OverlayOutcome::PickScreenColor | OverlayOutcome::ColorPicked(_) => {}
        }
    }

    /// Everything that ends with the capture window or editor.
    pub(super) fn close_editor(&mut self, out: &OverlayOutcome) {
        // A Restart now waiting on the editor's question goes ahead only
        // when the editor closed through that question's yes.
        let by_discard = self.overlay.as_ref().is_some_and(|ov| ov.closed_by_discard());
        self.upd.restart_go = super::updating::restart_after_close(self.upd.restart_asked, by_discard);
        self.upd.restart_asked = false;
        // The text reading child kept for Highlight's words ends with it.
        if self.overlay.as_ref().is_some_and(|ov| ov.read_any_words()) { self.end_word_reading(); }
        self.overlay = None;
        // An eyedropper session has no editor left to answer, nor does a
        // read that waited on it, nor a Save As picker (dropping it kills it).
        self.color_pick = None;
        self.read_job = None;
        self.save_as = None;
        // A cancelled record pick must not leave its sound choice set for
        // the next capture window that commits.
        if !matches!(out, OverlayOutcome::Record(_)) { self.pending_record = None; }
        // Annotating a clip ends with its window; only AcceptedVideo carries
        // something to draw into it.
        if !matches!(out, OverlayOutcome::Accepted(_) | OverlayOutcome::AcceptedVideo(_)) { self.video_annotate = None; }
    }

    /// Save As with the editor hidden once the dialog is up, so the dialog
    /// has the screen. It stays hidden while the file is written and closes
    /// once it is; on a cancel (or, at the write's answer, a failed write)
    /// it comes back (`drain_save_as`).
    fn save_as_from_editor(&mut self, img: &image::RgbaImage) {
        self.save_final_as(img);
    }

    /// The editor's eyedropper: the whole screen frozen again, editor and
    /// all, to pick a color from anywhere. If that can't open, the editor
    /// is told the pick is off.
    fn open_color_pick(&mut self) {
        if self.start_grab(super::capture::GrabFor::ColorPick, false).is_err() {
            if let Some(ov) = self.overlay.as_mut() { ov.screen_color_cancelled(); }
        }
    }

    /// The eyedropper's screens, read: its window opens over them.
    pub(super) fn color_pick_grabbed(&mut self, loop_target: &ActiveEventLoop,
                                     found: std::result::Result<snapflare_platform::jobs::Grabbed, String>) {
        let opened = found
            .map_err(|e| format!("screen capture: {e}"))
            .and_then(|g| {
                let shot = g.shot;
                let geom = shot.geometry();
                let mut pick = Overlay::new_for_color_pick(loop_target, geom, shot.bitmap, self.settings.clone())
                    .map_err(|e| format!("window: {e}"))?;
                pick.set_display_map(shot.map);
                Ok(pick)
            });
        match opened {
            Ok(pick) => self.color_pick = Some(pick),
            Err(why) => {
                log!("snapflare: eyedropper {why}");
                if let Some(ov) = self.overlay.as_mut() { ov.screen_color_cancelled(); }
            }
        }
    }

    /// An event for the eyedropper's window. Its color, or its cancel, goes
    /// back to the editor.
    fn color_pick_event(&mut self, ev: WindowEvent) {
        let Some(pick) = self.color_pick.as_mut() else { return };
        match pick.handle_event(ev) {
            OverlayOutcome::ColorPicked(c) => {
                self.color_pick = None;
                if let Some(ov) = self.overlay.as_mut() { ov.take_screen_color(c); }
            }
            OverlayOutcome::Cancelled => {
                self.color_pick = None;
                if let Some(ov) = self.overlay.as_mut() { ov.screen_color_cancelled(); }
            }
            _ => {}
        }
    }

    /// Pins a picture on top of everything at `at`.
    fn pin(&mut self, loop_target: &ActiveEventLoop, payload: crate::pin::PinPayload, at: (i32, i32)) {
        self.keep_recent(&payload.rendered);
        if self.settings.auto_copy { self.copy_final(payload.rendered.clone()); }
        match PinView::new(loop_target, payload, at) {
            Ok(pv) => self.pinned.push(pv),
            Err(e) => {
                log!("pin window: {e}");
                notify("Snapflare: pin failed", &snapflare_core::failure::pin_failure(&e.to_string()), true);
            }
        }
    }

    /// Unpin a floating screenshot back into the editor right where it sits on
    /// screen, restoring any live annotations it carried.
    fn unpin_to_editor(&mut self, loop_target: &ActiveEventLoop, index: usize) {
        if self.overlay.is_some() {
            if let Some(ov) = self.overlay.as_mut() { ov.ask_to_close(); }
            return;
        }
        let pin = self.pinned.swap_remove(index);
        let pos = pin.screen_pos();
        let rendered = pin.bitmap().clone();
        let (base, ink) = pin.into_editable();
        let monitors: Vec<MonitorRect> = loop_target.available_monitors().map(|m| MonitorRect {
            x: m.position().x,
            y: m.position().y,
            width: m.size().width,
            height: m.size().height,
        }).collect();
        let (w, h) = (base.width() as i32, base.height() as i32);
        let pic = (pos.0, pos.1, w, h);
        let center = (pos.0 + w / 2, pos.1 + h / 2);
        let s = crate::toast::scale_for(center);
        let opened = crate::editor::chosen_for(base.clone(), pic, &monitors, s)
            .or_else(|| {
                let m = monitors.iter().copied()
                    .find(|m| (m.x..m.x + m.width as i32).contains(&center.0) && (m.y..m.y + m.height as i32).contains(&center.1))
                    .or_else(|| monitors.first().copied())?;
                let centered = (m.x + (m.width as i32 - w) / 2, m.y + (m.height as i32 - h) / 2, w, h);
                crate::editor::chosen_for(base.clone(), centered, &monitors, s)
            });
        if let Some(c) = opened {
            self.new_session();
            self.session_facts = None;
            match Overlay::new_for_editor(loop_target, c, self.settings.clone()) {
                Ok(mut ov) => {
                    ov.restore_ink(ink);
                    self.overlay = Some(ov);
                }
                Err(e) => {
                    log!("unpin editor: {e}");
                    notify("Snapflare: couldn't reopen pinned capture", &e.to_string(), true);
                }
            }
            return;
        }
        // Taller than the monitor: reopen in the scrolling editor.
        let work = crate::tray_menu::work_area(loop_target, center);
        if let Some(t) = crate::editor::tall_for(base.clone(), pos.0, work, s) {
            self.new_session();
            self.session_facts = None;
            match Overlay::new_for_tall_editor(loop_target, t, self.settings.clone()) {
                Ok(mut ov) => {
                    ov.restore_ink(ink);
                    self.overlay = Some(ov);
                }
                Err(e) => {
                    log!("unpin tall editor: {e}");
                    notify("Snapflare: couldn't reopen pinned capture", &e.to_string(), true);
                }
            }
            return;
        }
        // Couldn't fit an editor window: put the pin back rather than losing it.
        let payload = crate::pin::PinPayload {
            rendered,
            source: (!ink.is_empty()).then(|| Box::new(crate::pin::PinEditable { base, ink })),
        };
        self.pin(loop_target, payload, pos);
    }

    /// An event for Settings: a listening session hears its keys and focus
    /// first; everything else goes to the window.
    fn settings_event(&mut self, ev: WindowEvent) -> Vec<SettingsOutcome> {
        use crate::rebind::Owner;
        match &ev {
            WindowEvent::ModifiersChanged(m) => self.settings_mods = m.state(),
            WindowEvent::KeyboardInput { event, .. } => {
                let mods = self.settings_mods;
                if self.listening_window_key(Owner::Settings, event, mods) { return Vec::new(); }
            }
            WindowEvent::Focused(f) => self.listening_focus(Owner::Settings, *f),
            _ => {}
        }
        match self.settings_view.as_mut() {
            Some(view) => { view.handle_event(ev); view.take_outcomes() }
            None => Vec::new(),
        }
    }
}

impl ApplicationHandler for TrayApp {
    /// Each wake's cause, counted for the resource probe.
    fn new_events(&mut self, _loop_target: &ActiveEventLoop, cause: winit::event::StartCause) {
        if let Some(p) = self.probe.as_mut() { p.woke(cause); }
    }

    fn resumed(&mut self, loop_target: &ActiveEventLoop) {
        // The first moment the system's event loop is sure to be running,
        // which the tray icon needs.
        self.ensure_tray(loop_target);
    }

    fn window_event(&mut self, loop_target: &ActiveEventLoop, id: WindowId, ev: WindowEvent) {
        let mut from_settings = Vec::new();
        match self.owner_of(id) {
            // Runs its own follow-up, including saving the editor's changes.
            Some(Owner::Editor) => return self.editor_event(loop_target, ev),
            Some(Owner::ColorPick) => self.color_pick_event(ev),
            Some(Owner::Settings) => from_settings = self.settings_event(ev),
            Some(Owner::RecPanel) => {
                let asked = self.recording_view.as_mut().and_then(|v| {
                    v.handle_event(ev);
                    v.stop_requested.then(|| v.starting())
                });
                match asked {
                    // Cancel, before the session says Started
                    Some(true) => self.cancel_recording_start(),
                    Some(false) => self.stop_recording(),
                    None => {}
                }
            }
            // Closing the welcome window leaves Snapflare in the tray, which
            // is what the window is there to show.
            Some(Owner::Welcome) => self.welcome_event(ev),
            Some(Owner::ConvertImage) => {
                let answer = self.convert_image_view.as_mut().and_then(|v| { v.handle_event(ev); v.outcome.take() });
                if matches!(answer, Some(ConvertImageOutcome::Closed)) { self.convert_image_view = None; }
            }
            Some(Owner::ConvertVideo) => {
                let answer = self.convert_video_view.as_mut().and_then(|v| { v.handle_event(ev); v.outcome.take() });
                if matches!(answer, Some(ConvertVideoOutcome::Closed)) { self.convert_video_view = None; }
            }
            Some(Owner::Pin(i)) => {
                use crate::pin::PinAction;
                let action = self.pinned.get_mut(i).map_or(PinAction::Stay, |p| p.handle_event(ev));
                match action {
                    PinAction::Stay => {}
                    PinAction::Close => { self.pinned.swap_remove(i); }
                    PinAction::Edit => self.unpin_to_editor(loop_target, i),
                    PinAction::Copy => {
                        if let Some(p) = self.pinned.get(i) {
                            let img = p.bitmap().clone();
                            let pos = p.screen_pos();
                            let (w, h) = (img.width() as i32, img.height() as i32);
                            let mid = (pos.0 + w / 2, pos.1 + h / 2);
                            let s = crate::toast::scale_for(mid);
                            let mon = loop_target.available_monitors()
                                .map(|m| MonitorRect { x: m.position().x, y: m.position().y, width: m.size().width, height: m.size().height })
                                .find(|m| (m.x..m.x + m.width as i32).contains(&mid.0) && (m.y..m.y + m.height as i32).contains(&mid.1))
                                .unwrap_or(MonitorRect { x: 0, y: 0, width: 1920, height: 1080 });
                            self.copy_with_toast(img, |_, size| Some(crate::editor::toast_spot((pos.0, pos.1, w, h), mon, size, s)));
                        }
                    }
                }
            }
            Some(Owner::Toast) => {
                if matches!(ev, WindowEvent::RedrawRequested) {
                    if let Some(t) = self.toast.as_mut() { t.redraw(); }
                }
            }
            Some(Owner::ScrollHud) => {
                if matches!(ev, WindowEvent::RedrawRequested) {
                    if let Some(h) = self.scroll_hud.as_mut() { h.redraw(); }
                }
            }
            Some(Owner::Countdown) => {
                if matches!(ev, WindowEvent::RedrawRequested) {
                    if let Some(o) = self.count_overlay.as_mut() { o.redraw(); }
                }
            }
            Some(Owner::TrayMenu) => {
                if let Some(m) = self.tray_menu.as_mut() { m.handle_event(ev); }
                self.finish_tray_menu(loop_target);
            }
            None => {}
        }
        self.drain_overlay_patch();
        for out in from_settings {
            if self.apply_settings_outcome(out, loop_target) {
                self.settings_view = None;
                // With no tray this window was all there was, and the tray's
                // Quit, the only other way out, does not exist: quit the
                // whole way (a recording finishes, nothing is left behind).
                if self.running_without_tray() { self.quit(); }
                break;
            }
        }
        self.push_updates();
        self.sync_hotkeys_with_settings();
    }

    /// A wake from another thread. During a native move or size loop no
    /// `about_to_wait` follows, so the drain runs here too; its deadlines
    /// wait for the loop to come back.
    fn user_event(&mut self, loop_target: &ActiveEventLoop, _woken: ()) {
        if let Some(p) = self.probe.as_mut() { p.woken(); }
        self.drain(loop_target);
        self.exit_if_done(loop_target);
    }

    /// The end of every wake: the drain, the deadlines whose time came,
    /// and the wait until the next one. With nothing armed the loop waits
    /// for an event and never wakes on its own.
    fn about_to_wait(&mut self, loop_target: &ActiveEventLoop) {
        // In case `resumed` never comes on some system; does nothing once
        // the icon exists.
        self.ensure_tray(loop_target);
        // Here and not in `resumed`, and after `ensure_tray`, so the welcome
        // window can never open before the icon it points at.
        self.maybe_show_first_run(loop_target);
        // Taken first, so a deadline that comes due during the drain is
        // still ahead of it and wakes the loop again at once.
        let now = Instant::now();
        self.drain(loop_target);
        self.due(now);
        // after the countdown's step, so the overlay shows its new number
        self.sync_count_overlay(loop_target);
        #[cfg(feature = "soak")]
        self.soak_step(loop_target, now);
        self.exit_if_done(loop_target);
        #[cfg(target_os = "windows")]
        self.hold_foreground_hook();
        self.refresh_schedule(now);
        loop_target.set_control_flow(crate::schedule::control_flow(&self.schedule, now));
    }
}
