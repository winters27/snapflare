//! The small windows the tray opens (the first-run welcome, the two
//! converters), and the routes into Settings' About and Updates pages.
//!
//! Each window is built only when asked for, and asking again while it is
//! open does nothing, so no window is ever stacked on its own copy.

use super::*;

impl TrayApp {
    /// About: Settings' About page.
    pub(super) fn show_about(&mut self, loop_target: &ActiveEventLoop) {
        self.open_settings_on(loop_target, crate::settings_form::Page::About);
    }

    /// Put the welcome window up on the first launch, once.
    ///
    /// Sequenced after `ensure_tray` on purpose: the window's whole job is
    /// to point at the tray icon, so it must not open before the icon
    /// exists. When the tray failed to build, `ensure_tray` has already
    /// raised the About window as the fallback surface and closing that
    /// one quits; stacking a second window on top of it would only give
    /// the user two things to dismiss and one misleading instruction.
    pub(super) fn maybe_show_first_run(&mut self, loop_target: &ActiveEventLoop) {
        if !self.first_run || !self.tray_built { return; }
        self.first_run = false;
        if self.tray.is_none() { return; }
        let folder = self.folders.screenshots.to_string_lossy().into_owned();
        match FirstRunView::new(loop_target, &self.settings, &folder, self.wayland, self.folders.rival.map(|r| r.name)) {
            Ok(mut v) => {
                v.set_refused(self.refused.contains(&HotkeyAction::Capture));
                self.firstrun_view = Some(v);
            }
            Err(e) => snapflare_core::log!("welcome window: {e}"),
        }
    }

    /// An event for the welcome window: a listening session hears its keys
    /// and focus first, then the window; then what it asked for.
    pub(super) fn welcome_event(&mut self, ev: WindowEvent) {
        use crate::firstrun_form::FirstRunOutcome as Out;
        use crate::rebind::Owner;
        match &ev {
            WindowEvent::ModifiersChanged(m) => self.welcome_mods = m.state(),
            WindowEvent::KeyboardInput { event, .. } => {
                let mods = self.welcome_mods;
                if self.listening_window_key(Owner::Welcome, event, mods) { return; }
            }
            WindowEvent::Focused(f) => self.listening_focus(Owner::Welcome, *f),
            _ => {}
        }
        let outs = match self.firstrun_view.as_mut() {
            Some(v) => { v.handle_event(ev); v.take_outcomes() }
            None => return,
        };
        let mine = |s: &Self| s.listen.session.as_ref().is_some_and(|x| x.owner == Owner::Welcome);
        // Any action in Welcome retires a refusal kept from its last session
        // (the window has cleared what it shows already).
        if !outs.is_empty() && self.listen.left.as_ref().is_some_and(|l| l.0 == Owner::Welcome) {
            self.listen.left = None;
        }
        for out in outs {
            match out {
                Out::Closed => {
                    if mine(self) { self.end_listening(); }
                    self.firstrun_view = None;
                    self.welcome_closed = Some(std::time::Instant::now());
                    return;
                }
                Out::Listen(t) => self.start_listening(Owner::Welcome, t),
                Out::StopListening => if mine(self) { self.end_listening(); },
                Out::OpenFolder => self.open_save_folder(),
                Out::OpenSystemPage => {
                    if let Some(p) = crate::system_shortcuts::page() {
                        if let Err(e) = open_system_page(p, OnFail::SystemPage) {
                            notify("Snapflare: couldn't open that page", &e, true);
                        }
                    }
                }
                // The kept refusal was cleared above, with any action.
                Out::StepChanged => {}
            }
        }
    }

    /// The tray's update row: Settings' Updates page, and a check (asked for
    /// by the person, so it runs whatever the switch says). "Update to X"
    /// starts the update too.
    pub(super) fn show_updates(&mut self, loop_target: &ActiveEventLoop) {
        let offered = self.updates_info().tray_row().is_some_and(|t| t.starts_with("Update to"));
        self.open_settings_on(loop_target, crate::settings_form::Page::Updates);
        if offered && self.updates_info().installs_in_place() {
            self.start_update();
        } else if self.upd.run.is_none() {
            self.start_check(true);
        }
        self.push_updates();
    }

    /// The image converter.
    pub(super) fn show_convert_image(&mut self, loop_target: &ActiveEventLoop) {
        if self.convert_image_view.is_some() { return; }
        match ConvertImageView::new(loop_target, self.folders.pictures.clone()) {
            Ok(v) => self.convert_image_view = Some(v),
            Err(e) => snapflare_core::log!("image converter window: {e}"),
        }
    }

    /// The video converter, which runs the bundled FFmpeg.
    pub(super) fn show_convert_video(&mut self, loop_target: &ActiveEventLoop) {
        if self.convert_video_view.is_some() { return; }
        match ConvertVideoView::new(loop_target, self.folders.videos.clone()) {
            Ok(v) => self.convert_video_view = Some(v),
            Err(e) => snapflare_core::log!("video converter window: {e}"),
        }
    }
}
