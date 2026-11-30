//! Taking pictures: the capture window, full-screen shots, "Capture last
//! region", scrolling captures, reading text and QR codes, and what happens
//! to a finished picture (copied, saved, kept as a recent capture).

use super::*;
use snapflare_core::log;
use snapflare_core::read::{ReadAnswer, ReadKind};
use snapflare_platform::jobs::{
    Copied, CopyAnswer, CopyJob, CopyWhat, DialogAnswer, DialogAsk, DialogEvent, GrabAnswer, GrabJob, Grabbed, ReadGot,
    ReadJob, ReadWhat, SaveAnswer, SaveJob, SaveTo,
};
use snapflare_platform::wake::Entry;

/// The monitor holding the point `(x, y)`, in virtual-screen pixels.
fn monitor_under(monitors: &[MonitorRect], (x, y): (i32, i32)) -> Option<MonitorRect> {
    monitors.iter().copied().find(|m| {
        (m.x..m.x + m.width as i32).contains(&x) && (m.y..m.y + m.height as i32).contains(&y)
    })
}

/// The middle of a rectangle given as (x, y, width, height).
fn middle_of(r: (i32, i32, i32, i32)) -> (i32, i32) {
    (r.0 + r.2 / 2, r.1 + r.3 / 2)
}

/// Announces a screenshot that reached the disk (the `Save` job logged it):
/// its folder and name, and a click that shows it in File Explorer.
fn tell_saved(title: &str, path: &std::path::Path) {
    notify_saved(title, &format!("{}.", saved_to_words(path)), false, path);
}

/// Announces a screenshot that did not.
fn tell_not_saved(e: &str) {
    notify("Snapflare: screenshot not saved", e, true);
}

/// What a `Save` answer leads to.
pub(super) enum SaveThen {
    /// The notice with this title naming the file, or the failure's.
    Notice(&'static str),
    /// The editor's Save As: closed once written (the picture kept as a
    /// recent capture, and copied with auto-copy), back on a failure.
    EditorSaveAs(image::RgbaImage),
}

/// What a `Copy` answer leads to.
pub(super) enum CopyThen {
    /// Nothing more: a failed copy's notice alone.
    Nothing,
    /// The "Copied" toast at this spot, once the picture is there.
    Toast { spot: Option<(i32, i32)>, notice: crate::toast::Notice },
    /// The editor waited in its copying state: it closes, then the toast.
    CloseEditor { spot: Option<(i32, i32)>, notice: crate::toast::Notice },
    /// What was read: its toast under the picture.
    ReadNotice { spot: Option<(i32, i32)>, text: String },
    /// A link off a picture that would not open, copied instead.
    Link,
    /// The update command from the Updates page.
    Command(String),
    /// A replaced picture's memory handed back.
    Release,
}

/// A TEXT or QR read on its way: what it reads, which request it is (only
/// the newest counts), whether a picker waits on it and closes with the
/// answer rather than the editor, and whether the switch key flipped what a
/// QR link does.
pub(super) struct ReadPending {
    kind: ReadKind,
    gen: u64,
    picker: bool,
    flip: bool,
    rx: snapflare_platform::wake::WakingReceiver<ReadGot>,
}

/// Starts a `Read` job; a start that fails answers on the job's own channel
/// as a read that failed.
fn start_read_job(entry: Entry<ReadJob>, job: ReadJob) {
    let failed = job.answer.clone();
    let what = job.what;
    let _ = crate::wake::start_job(crate::wake::WorkerKind::Read, entry, job, move |why| {
        let _ = failed.send(what.failed(why));
    });
}

/// The notice for a picture that did not reach the clipboard, for the
/// clipboard's `reason`.
fn copy_failed(reason: &str) {
    notify("Snapflare: copy failed", &snapflare_core::failure::clipboard_failure(reason), true);
}

/// Starts a `Copy` job; a start that fails answers on the job's own
/// channel as a copy that failed.
fn start_copy_job(entry: Entry<CopyJob>, job: CopyJob) {
    let failed = job.answer.clone();
    let tag = job.tag;
    let kind = match job.what {
        CopyWhat::Release => crate::wake::CopyOp::Release,
        _ => crate::wake::CopyOp::Write,
    };
    let _ = crate::wake::start_job(crate::wake::WorkerKind::Copy(kind), entry, job, move |why| {
        let _ = failed.send(CopyAnswer { tag, result: Err(why) });
    });
}

/// Starts a `Save` job; a start that fails answers on the job's own
/// channel as a save that failed.
fn start_save_job(entry: Entry<SaveJob>, job: SaveJob) {
    let failed = job.answer.clone();
    let tag = job.tag;
    let _ = crate::wake::start_job(crate::wake::WorkerKind::Save, entry, job, move |why| {
        let _ = failed.send(SaveAnswer { tag, result: Err(why) });
    });
}

const CAPTURE_FAILED: &str = "Snapflare: capture failed";
const EDITOR_FAILED: &str = "Snapflare: couldn't open the editor";
const CAPTURE_GONE: (&str, &str) = ("Snapflare: that capture is gone", "It was replaced by newer ones.");

/// What a `Grab` is for: what happens once the screens are read.
pub(super) enum GrabFor {
    /// The capture window, opened in `then`'s mode.
    Window { switch_at_press: bool, then: Opens },
    /// "Capture last region": this region cut out of the shot.
    LastRegion((i32, i32, i32, i32)),
    /// Capture Full Screen: every screen, straight to the folder.
    FullScreen,
    /// A recent capture opened in the editor.
    Edit(image::RgbaImage),
    /// A finished scrolling capture, for the monitors its editor fits on.
    ScrollDone { img: image::RgbaImage, area: (i32, i32, i32, i32) },
    /// The editor's eyedropper.
    ColorPick,
    /// The record picker, from the tray's Record or the record shortcut:
    /// the sound its press asked for and where it came from.
    RecordPicker(RecordingOptions, snapflare_core::record::contract::StartRoute),
}

/// The mode the capture window opens in.
#[derive(Clone, Copy)]
pub(super) enum Opens {
    Pick,
    Reading(ReadKind),
    Scroll,
}

/// Starts a `Grab` job; a start that fails answers on the job's own channel
/// as a grab that failed.
fn start_grab_job(entry: Entry<GrabJob>, job: GrabJob) {
    let failed = job.answer.clone();
    let _ = crate::wake::start_job(crate::wake::WorkerKind::Grab, entry, job, move |why| {
        let _ = failed.send(GrabAnswer(Err(why)));
    });
}

impl GrabFor {
    /// The pointer goes into the pictures a person keeps, as Settings asks.
    fn draws_cursor(&self) -> bool { matches!(self, GrabFor::Window { .. } | GrabFor::LastRegion(_) | GrabFor::FullScreen) }

    /// A capture window opens over the picture, dimmed.
    fn opens_dimmed(&self) -> bool { matches!(self, GrabFor::Window { .. } | GrabFor::RecordPicker(..)) }

    /// The windows on screen name the file and light up under the pointer.
    fn lists_windows(&self) -> bool {
        matches!(self, GrabFor::Window { .. } | GrabFor::LastRegion(_) | GrabFor::RecordPicker(..))
    }
}

impl TrayApp {
    /// A grab is on its way, or a delayed capture counts down to one: any
    /// other capture asked meanwhile is dropped.
    pub(super) fn capturing(&self) -> bool { self.grab.is_some() || self.countdown.is_some() }

    /// Starts the `Grab` for `why`, after the tray menu has left the screen
    /// when `settle`. A grab already on its way gives `why` back unstarted.
    pub(super) fn start_grab(&mut self, why: GrabFor, settle: bool) -> std::result::Result<(), GrabFor> {
        if self.grab.is_some() { return Err(why); }
        let settle = if settle { settle_tray_menu() } else { Duration::ZERO };
        let job = GrabJob {
            settle,
            cursor: self.settings.capture_cursor && why.draws_cursor(),
            windows: why.lists_windows(),
            dim: why.opens_dimmed(),
            answer: self.grab_tx.clone(),
        };
        self.grab = Some(why);
        start_grab_job(self.workers.grab, job);
        Ok(())
    }

    /// The grabs that answered: each goes on to what it was for.
    pub(super) fn drain_grabs(&mut self, loop_target: &ActiveEventLoop) {
        let answers: Vec<GrabAnswer> = self.grab_rx.try_iter().collect();
        for GrabAnswer(found) in answers {
            let Some(why) = self.grab.take() else { continue };
            self.grabbed(loop_target, why, found);
        }
    }

    fn grabbed(&mut self, loop_target: &ActiveEventLoop, why: GrabFor, found: std::result::Result<Grabbed, String>) {
        match (why, found) {
            (GrabFor::Window { switch_at_press, then }, Ok(g)) => {
                self.open_capture_window(loop_target, g, switch_at_press);
                if let Some(ov) = self.overlay.as_mut() {
                    match then {
                        Opens::Pick => {}
                        Opens::Reading(kind) => ov.open_reading(kind),
                        Opens::Scroll => ov.open_scroll(),
                    }
                }
            }
            (GrabFor::LastRegion(r), found) => self.last_region_grabbed(loop_target, r, found),
            (GrabFor::FullScreen, Ok(g)) => self.full_screen_grabbed(g.shot),
            (GrabFor::Edit(img), Ok(g)) => self.edit_grabbed(loop_target, img, g.shot),
            (GrabFor::Edit(_), Err(_)) => notify(EDITOR_FAILED, "The screen couldn't be read.", true),
            (GrabFor::ScrollDone { img, area }, found) => {
                let monitors = found.map(|g| g.shot.geometry().monitors().to_vec()).unwrap_or_default();
                self.scroll_placed(loop_target, img, area, &monitors);
            }
            (GrabFor::ColorPick, found) => self.color_pick_grabbed(loop_target, found),
            (GrabFor::RecordPicker(opts, route), found) => self.record_picker_grabbed(loop_target, (opts, route), found),
            (GrabFor::Window { .. } | GrabFor::FullScreen, Err(e)) => {
                // A failure is announced, not only logged: whoever pressed
                // the key saw nothing happen, and nobody reads a tray app's
                // stderr.
                log!("screen capture: {e}");
                notify(CAPTURE_FAILED, &e, true);
            }
        }
    }

    /// A new capture session: what it outputs is one recent item.
    pub(super) fn new_session(&mut self) { self.session_id += 1; }

    /// Keep `img` as this session's recent capture (unframed).
    pub(super) fn keep_recent(&self, img: &image::RgbaImage) {
        if self.settings.keep_recent { self.recent.record(self.session_id, img.clone()); }
    }

    /// The tray's RECENT item `index` (newest first): read it back to
    /// copy it or to open it in the editor.
    pub(super) fn open_recent(&mut self, index: usize, edit: bool) {
        match self.recent_list.get(index) {
            Some(e) => self.recent.load(&e.id, edit),
            None => notify(CAPTURE_GONE.0, CAPTURE_GONE.1, false),
        }
    }

    /// What the recent worker said: a new list for the menus, or a
    /// picture read back to copy or edit.
    pub(super) fn poll_recent(&mut self) {
        use crate::recent::Reply;
        for reply in self.recent.poll() {
            match reply {
                Reply::Changed(list) => {
                    if let Some(t) = &self.tray {
                        t.set_recent(&list.iter().map(|e| e.caption()).collect::<Vec<_>>());
                    }
                    self.recent_list = std::sync::Arc::new(list);
                }
                Reply::Loaded { img, edit: false } => {
                    // Copied from the tray: the toast appears beside the
                    // icon, just up and left of where it was clicked.
                    let notice = self.copied_notice(&img);
                    let spot = self.tray_click_at.map(|(x, y)| {
                        // At the click's screen's scale, as the toast will be there.
                        let s = crate::toast::scale_for((x, y));
                        let (w, h) = crate::toast::size_for(&notice, s);
                        (x - w as i32, y - h as i32 - snapflare_core::dpi::to_device(16.0, s))
                    });
                    self.copy_final_then(img, CopyThen::Toast { spot, notice });
                }
                Reply::Loaded { img, edit: true } => self.edit_picture(img),
                Reply::Gone => notify(CAPTURE_GONE.0, CAPTURE_GONE.1, false),
            }
        }
    }

    /// Start following the page under `area` (desktop pixels) and show
    /// the S1 look around it. `flip`: the switch key was held as it was
    /// picked, so the result does the other thing than the setting says.
    pub(super) fn start_scroll(&mut self, loop_target: &ActiveEventLoop, area: (i32, i32, i32, i32), flip: bool) {
        if self.scroll.is_some() || area.2 < 40 || area.3 < 60 {
            notify("Snapflare: area too small to scroll", "Drag over more of the page.", false);
            return;
        }
        self.scroll_flip = flip;
        self.scroll = Some(crate::scroll::Session::start(self.workers.scroll, &self.waker, area));
        match crate::scroll_hud::ScrollHud::new(loop_target, area) {
            Ok(h) => self.scroll_hud = Some(h),
            Err(e) => log!("snapflare: scroll hud: {e}"),
        }
    }

    /// The scrolling capture's progress, and its result once it ends: in
    /// the editor beside where it was taken when it fits, else copied
    /// and saved (the scrolling editor comes next).
    pub(super) fn poll_scroll(&mut self, loop_target: &ActiveEventLoop) {
        use snapflare_platform::jobs::{ScrollEnd as End, ScrollEvent as Event};
        if let Some(h) = self.scroll_hud.as_mut() { h.tick(); }
        let Some(session) = &self.scroll else { return };
        let area = session.area;
        for ev in session.poll() {
            match ev {
                Event::Progress(h) => {
                    if let Some(hud) = self.scroll_hud.as_mut() { hud.set_height(h); }
                }
                Event::Lost(lost) => {
                    if let Some(hud) = self.scroll_hud.as_mut() { hud.set_lost(lost); }
                }
                Event::Done { img, end } => {
                    self.scroll = None;
                    self.scroll_hud = None;
                    match end {
                        End::Cancelled => {}
                        End::Failed(_) => notify("Snapflare: scrolling capture failed",
                                                 &end.notice(0).unwrap_or_default(), true),
                        _ => {
                            if let Some(n) = end.notice(img.height()) { notify("Snapflare: scrolling capture", &n, false); }
                            self.finish_scroll(loop_target, img, area);
                        }
                    }
                    return;
                }
            }
        }
    }

    /// A finished scrolling capture: its editor needs the monitors, which a
    /// grab reads first; copied and saved needs nothing more.
    fn finish_scroll(&mut self, loop_target: &ActiveEventLoop, img: image::RgbaImage, area: (i32, i32, i32, i32)) {
        if !self.settings.scroll_opens_editor(self.scroll_flip) {
            return self.scroll_placed(loop_target, img, area, &[]);
        }
        // A grab already on its way leaves no monitors to go by, as a grab
        // that failed does.
        if let Err(GrabFor::ScrollDone { img, area }) = self.start_grab(GrabFor::ScrollDone { img, area }, false) {
            self.scroll_placed(loop_target, img, area, &[]);
        }
    }

    fn scroll_placed(&mut self, loop_target: &ActiveEventLoop, img: image::RgbaImage, area: (i32, i32, i32, i32),
                     monitors: &[MonitorRect]) {
        // Where it was taken, as tall as it came out.
        let pic = (area.0, area.1, img.width() as i32, img.height() as i32);
        // After a scrolling capture, its own setting (not a region's).
        let copy_first = self.settings.scroll_copies(self.scroll_flip);
        if self.settings.scroll_opens_editor(self.scroll_flip) {
            let s = crate::toast::scale_for(middle_of(pic));
            if let Some(c) = crate::editor::chosen_for(img.clone(), pic, monitors, s) {
                self.open_chosen(loop_target, c, copy_first);
                return;
            }
            // Taller than the screen: the scrolling editor.
            let work = crate::tray_menu::work_area(loop_target, middle_of(area));
            if let Some(t) = crate::editor::tall_for(img.clone(), area.0, work, crate::toast::scale_for(middle_of(area))) {
                self.open_tall(loop_target, t, copy_first);
                return;
            }
        }
        // Copy only, or too wide for any editor window: copied and saved.
        self.copy_final(img.clone());
        self.save_final(img);
    }

    /// A picture taller than the screen goes to the scrolling editor;
    /// copied first when `copy_first`, as `open_chosen` does.
    pub(super) fn open_tall(&mut self, loop_target: &ActiveEventLoop, t: crate::editor::TallChosen, copy_first: bool) {
        if copy_first {
            self.keep_recent(&t.picture);
            self.copy_final(t.picture.clone());
        }
        match Overlay::new_for_tall_editor(loop_target, t, self.settings.clone()) {
            Ok(ov) => self.overlay = Some(ov),
            Err(e) => {
                log!("scrolling editor: {e}");
                notify(EDITOR_FAILED, &e.to_string(), true);
            }
        }
    }

    /// Opens the full capture window over a frozen desktop with `pic`
    /// (virtual-screen pixels) already selected, as a drag that has just
    /// ended would leave it.
    fn open_in_place(&mut self, loop_target: &ActiveEventLoop, geom: DesktopGeometry,
                     bitmap: image::RgbaImage, map: snapflare_core::dpi::DisplayMap,
                     bounds: DesktopBounds, pic: (i32, i32, i32, i32)) -> Result<()> {
        let mut ov = Overlay::new(loop_target, geom, bitmap, None, self.settings.clone())?;
        ov.set_display_map(map);
        ov.preselect(pic);
        self.overlay_desktop = Some(bounds);
        self.pending_record = None;
        self.overlay = Some(ov);
        Ok(())
    }

    /// Open `img` (a recent capture) in the editor: in its own window
    /// in the middle of the screen the tray is on, or, when that window
    /// wouldn't fit, over the frozen screen in place. Saving it is a new
    /// recent item.
    pub(super) fn edit_picture(&mut self, img: image::RgbaImage) {
        if self.capturing() || self.overlay.is_some() {
            notify("Snapflare: busy", "Finish what is open first, then try again.", false);
            return;
        }
        let _ = self.start_grab(GrabFor::Edit(img), false);
    }

    /// `edit_picture`'s second half, once the screens are read.
    fn edit_grabbed(&mut self, loop_target: &ActiveEventLoop, img: image::RgbaImage,
                    shot: snapflare_platform::capture::Captured) {
        self.new_session();
        self.session_facts = None;
        let geom = shot.geometry();
        let at = self.tray_click_at.unwrap_or(geom.origin());
        let monitors = geom.monitors();
        let Some(m) = monitor_under(monitors, at).or_else(|| monitors.first().copied()) else { return };
        let (w, h) = (img.width() as i32, img.height() as i32);
        let pic = (m.x + (m.width as i32 - w) / 2, m.y + (m.height as i32 - h) / 2, w, h);
        let s = crate::toast::scale_for(middle_of(pic));
        if let Some(c) = crate::editor::chosen_for(img.clone(), pic, monitors, s) {
            if let Err(e) = Overlay::new_for_editor(loop_target, c, self.settings.clone()).map(|ov| self.overlay = Some(ov)) {
                notify(EDITOR_FAILED, &e.to_string(), true);
            }
            return;
        }
        // Taller than the screen (a scrolling capture): the scrolling
        // editor.
        if h > m.height as i32 {
            let work = crate::tray_menu::work_area(loop_target, at);
            if let Some(t) = crate::editor::tall_for(img.clone(), pic.0, work, crate::toast::scale_for(at)) {
                if let Err(e) = Overlay::new_for_tall_editor(loop_target, t, self.settings.clone()).map(|ov| self.overlay = Some(ov)) {
                    notify(EDITOR_FAILED, &e.to_string(), true);
                }
                return;
            }
        }
        // Too big for its own window: over the frozen screen, where it fits.
        let (ox, oy) = geom.origin();
        let bounds = shot.desktop_bounds();
        let mut desktop = shot.bitmap;
        let (dw, dh) = (desktop.width() as i32, desktop.height() as i32);
        if w > dw || h > dh {
            notify("Snapflare: too big to edit", "It is bigger than the screens. It was copied instead.", false);
            self.copy_final(img);
            return;
        }
        let (px, py) = ((pic.0 - ox).clamp(0, dw - w), (pic.1 - oy).clamp(0, dh - h));
        image::imageops::replace(&mut desktop, &img, px as i64, py as i64);
        if let Err(e) = self.open_in_place(loop_target, geom, desktop, shot.map, bounds, (px + ox, py + oy, w, h)) {
            notify(EDITOR_FAILED, &e.to_string(), true);
        }
    }

    pub(super) fn capture(&mut self) {
        self.capture_after(Duration::ZERO);
    }

    /// The picker took `r` (virtual-screen pixels): keep it for "Capture
    /// last region". Written off the event loop; the newest wins.
    pub(super) fn remember_region(&mut self, r: (i32, i32, i32, i32)) {
        let rect = [r.0, r.1, r.2, r.3];
        if !snapflare_core::app_state::valid_rect(rect) || self.app_state.last_region == Some(rect) { return; }
        self.app_state.last_region = Some(rect);
        self.save_state();
        if let Some(t) = &self.tray { t.set_last_region(true); }
    }

    /// Whether a region capture is on the clipboard before its editor
    /// opens: with auto-copy, or copy-only with the switch key held.
    pub(super) fn region_copies_first(&self) -> bool { self.settings.auto_copy || !self.settings.open_editor }

    /// A picked region goes to its own editor window, on the clipboard
    /// first when `copy_first`.
    pub(super) fn open_chosen(&mut self, loop_target: &ActiveEventLoop, c: ChosenRegion, copy_first: bool) {
        if copy_first {
            self.keep_recent(&c.picture);
            self.copy_final(c.picture.clone());
        }
        match Overlay::new_for_editor(loop_target, c, self.settings.clone()) {
            Ok(ov) => self.overlay = Some(ov),
            Err(e) => {
                log!("editor window: {e}");
                notify(CAPTURE_FAILED, &format!("Couldn't open the editor window: {e}"), true);
            }
        }
    }

    /// Read `img` for text or QR codes, off the event loop. A TEXT or QR
    /// picker waits for the answer; the editor carries on.
    pub(super) fn start_read(&mut self, img: image::RgbaImage, kind: ReadKind, flip: bool) {
        let picker = self.overlay.as_ref().is_some_and(|ov| ov.is_reading());
        self.read_gen += 1;
        let (answer, rx) = snapflare_platform::wake::waking_channel(&self.waker);
        start_read_job(self.workers.read, ReadJob { what: ReadWhat::Kind(kind), img, answer });
        self.read_job = Some(ReadPending { kind, gen: self.read_gen, picker, flip, rx });
    }

    /// The editor that read Highlight's words closed: a `Read` job ends the
    /// reading child kept for it. Nobody waits for its answer.
    pub(super) fn end_word_reading(&mut self) {
        let (answer, _ended) = snapflare_platform::wake::waking_channel(&self.waker);
        start_read_job(self.workers.read, ReadJob { what: ReadWhat::End, img: image::RgbaImage::new(0, 0), answer });
    }

    /// A read finished: its text (or QR codes) goes on the clipboard and
    /// a pill under the picture says what was copied (a link, a Wi-Fi
    /// password...), or that nothing was there. A QR web link opens
    /// instead when Settings says so, or (the switch key held as the read
    /// was let go) when it says copy. A picker that waited closes; the
    /// editor stays. An answer for a session that is gone is dropped.
    pub(super) fn poll_read_job(&mut self, loop_target: &ActiveEventLoop) {
        use std::sync::mpsc::TryRecvError;
        let Some(job) = self.read_job.as_ref() else { return };
        let answer = match job.rx.try_recv() {
            Ok(ReadGot::Read(a)) => a,
            Err(TryRecvError::Empty) => return,
            // A newer read took this one's place before it ran.
            Ok(ReadGot::Words(_) | ReadGot::Ended) | Err(TryRecvError::Disconnected) =>
                ReadAnswer::Failed("The reader stopped before it finished.".to_owned()),
        };
        let (kind, gen, picker, flip) = (job.kind, job.gen, job.picker, job.flip);
        self.read_job = None;
        let alive = self.overlay.as_ref().is_some_and(|ov| ov.is_reading() == picker);
        if gen != self.read_gen || !alive { return; }
        let link = answer.link_to_open(self.settings.open_qr_links != flip);
        let text = match &link {
            Some((_, host)) => snapflare_core::read::opened_notice(host),
            None => answer.notice(kind),
        };
        let spot = self.overlay.as_ref()
            .and_then(|ov| crate::toast::placed(&crate::toast::Notice::said(&text, false), |size| ov.notice_spot(size)));
        if picker {
            self.drain_overlay_patch();
            self.overlay = None;
        }
        if let Some((url, _)) = link {
            // Opened, not copied. If the browser can't be started, the
            // link is copied after all when that answer comes, so it isn't
            // lost.
            let copy = answer.clipboard_text().unwrap_or_else(|| url.clone());
            launch(Launch::Open { target: url }, OnFail::CopyLink(copy));
            self.show_read_notice(loop_target, spot, &text, true);
            return;
        }
        // What was read goes on the clipboard, and its toast follows once
        // it is there.
        if let Some(t) = answer.clipboard_text() {
            self.copy_then(CopyWhat::Text(t), CopyThen::ReadNotice { spot, text });
            return;
        }
        if let ReadAnswer::Failed(why) = &answer {
            notify("Snapflare: couldn't read it", why, true);
        }
        self.show_read_notice(loop_target, spot, &text, false);
    }

    /// The toast under a read picture, when there is somewhere to put it:
    /// the sentence alone (a link's domain is already in it, a password
    /// never shows, a text's line count is the title), a warning when
    /// nothing was done.
    fn show_read_notice(&mut self, loop_target: &ActiveEventLoop, spot: Option<(i32, i32)>, text: &str, done: bool) {
        let Some(spot) = spot else { return };
        match crate::toast::Toast::show(loop_target, spot, crate::toast::Notice::said(text, !done)) {
            Ok(t) => self.toast = Some(t),
            Err(e) => log!("snapflare: read notice: {e}"),
        }
    }

    /// Copy, and show the toast at the spot `spot_for` picks for its size
    /// once it worked.
    pub(super) fn copy_with_toast(&mut self, img: image::ImageBuffer<image::Rgba<u8>, Vec<u8>>,
                                  spot_for: impl Fn(&Self, (u32, u32)) -> Option<(i32, i32)>) {
        self.keep_recent(&img);
        let notice = self.copied_notice(&img);
        let spot = crate::toast::placed(&notice, |size| spot_for(self, size));
        self.copy_final_then(img, CopyThen::Toast { spot, notice });
    }

    /// The "Copied" toast at `spot`, when there is one.
    fn show_copied(&mut self, loop_target: &ActiveEventLoop, spot: Option<(i32, i32)>, notice: crate::toast::Notice) {
        let Some(spot) = spot else { return };
        match crate::toast::Toast::show(loop_target, spot, notice) {
            Ok(t) => self.toast = Some(t),
            Err(e) => log!("snapflare: copied notice: {e}"),
        }
    }

    /// Take the last captured rectangle again, then do what a released
    /// drag does: copy it, or open it in its own editor window, or (when
    /// the editor wouldn't fit beside it) edit it in place. Decided
    /// before any capture window exists, so nothing flashes up for a
    /// copy.
    /// `settle` for the tray, as `capture_inner`.
    pub(super) fn capture_last_region(&mut self, settle: bool) {
        if self.capturing() || self.overlay.is_some() { return; }
        let Some([x, y, w, h]) = self.app_state.last_region else {
            notify("Snapflare: no last region yet",
                "Capture a region once; Capture last region then takes it again.", false);
            return;
        };
        self.toast = None;
        self.new_session();
        let _ = self.start_grab(GrabFor::LastRegion((x, y, w, h)), settle);
    }

    /// "Capture last region" once the screens are read.
    fn last_region_grabbed(&mut self, loop_target: &ActiveEventLoop, region: (i32, i32, i32, i32),
                           found: std::result::Result<Grabbed, String>) {
        let (shot, windows) = match found {
            Ok(g) => (Ok(g.shot), g.windows),
            Err(e) => (Err(e), Vec::new()),
        };
        self.session_facts = Some(facts_at(&windows, region));
        self.session_windows = windows;
        #[cfg(target_os = "windows")]
        dismiss_shell_popups();
        match shot {
            Ok(shot) => {
                if self.take_region_from(loop_target, shot, region).is_none() {
                    notify("Snapflare: the last region is off screen now", "Drag a new one.", false);
                    self.capture_from_hotkey();
                }
            }
            Err(e) => notify(CAPTURE_FAILED, &e, true),
        }
    }

    /// The second half of "Capture last region": `region` cut out of a
    /// fresh shot and sent where a finished drag would go. `None` when no
    /// part of the region is on any screen any more.
    fn take_region_from(&mut self, loop_target: &ActiveEventLoop, shot: snapflare_platform::capture::Captured,
                        region: (i32, i32, i32, i32)) -> Option<()> {
        let geom = shot.geometry();
        let (ox, oy) = geom.origin();
        let whole = (0, 0, shot.bitmap.width() as i32, shot.bitmap.height() as i32);
        let local = (region.0 - ox, region.1 - oy, region.2, region.3);
        let b = snapflare_core::virtual_desktop::intersect_rect(local, whole)?;
        let picture = crate::editor::crop(&shot.bitmap, b);
        let pic = (b.0 + ox, b.1 + oy, b.2, b.3);
        if !self.settings.opens_editor(false) {
            let monitor = monitor_under(geom.monitors(), middle_of(pic));
            let s = crate::toast::scale_for(middle_of(pic));
            self.copy_with_toast(picture, |_, size| monitor.map(|m| crate::editor::toast_spot(pic, m, size, s)));
        } else if let Some(c) = crate::editor::chosen_for(picture, pic, geom.monitors(), crate::toast::scale_for(middle_of(pic))) {
            let copy_first = self.region_copies_first();
            self.open_chosen(loop_target, c, copy_first);
        } else {
            let bounds = shot.desktop_bounds();
            if let Err(e) = self.open_in_place(loop_target, geom, shot.bitmap, shot.map, bounds, pic) {
                notify(CAPTURE_FAILED, &format!("Couldn't open the editor window: {e}"), true);
            }
        }
        Some(())
    }

    /// The tray's Capture and its delayed variants (3, 5 or 10 s): wait
    /// `user_delay`, then open the capture window to pick a region in.
    /// The countdown is a deadline, so everything else keeps working
    /// meanwhile; the tray's "Cancel pending capture" row and Esc end it.
    pub(super) fn capture_after(&mut self, user_delay: Duration) {
        self.capture_inner(user_delay, true, Opens::Pick);
    }

    /// The capture hotkey: no tray menu is open, so there is nothing to
    /// wait out and the screen freezes the moment the key goes down.
    pub(super) fn capture_from_hotkey(&mut self) {
        self.capture_inner(Duration::ZERO, false, Opens::Pick);
    }

    /// Copy screen text, or Read QR code: the picker opens in that mode.
    /// `settle` for the tray, as `capture_inner`.
    pub(super) fn capture_reading(&mut self, kind: ReadKind, settle: bool) {
        if self.capturing() || self.overlay.is_some() { return; }
        self.capture_inner(Duration::ZERO, settle, Opens::Reading(kind));
    }

    /// Scrolling capture: the picker opens in SCROLL mode. Its own key
    /// pressed while one runs finishes it.
    pub(super) fn capture_scroll(&mut self, settle: bool) {
        if let Some(s) = &self.scroll { s.stop(); return; }
        if self.capturing() || self.overlay.is_some() || !crate::scroll::supported() { return; }
        self.capture_inner(Duration::ZERO, settle, Opens::Scroll);
    }

    /// Freeze the desktop and open the capture window over it in `then`'s
    /// mode, after `user_delay`. `settle` is for captures started from the
    /// tray menu, which has to be off the screen before the shot.
    fn capture_inner(&mut self, user_delay: Duration, settle: bool, then: Opens) {
        // A capture key while a page scrolls ends the scrolling instead.
        if let Some(s) = &self.scroll { s.stop(); return; }
        // One countdown at a time; any other capture waits for its end.
        if self.countdown.is_some() {
            if !user_delay.is_zero() { notify("Snapflare: capture not delayed", "A countdown is already running.", false); }
            return;
        }
        if self.capturing() || self.overlay.is_some() { return; }
        if !user_delay.is_zero() { return self.start_countdown(user_delay); }
        // A pill still fading from the last copy would sit on top of the
        // new frozen desktop (it is kept out of the capture itself).
        self.toast = None;
        self.new_session();
        snapflare_core::stages::begin();
        // Read now, while the hotkey is still down: holding the switch
        // key with it makes this capture do the other thing.
        let switch_at_press = !settle && switch_key_down(self.settings.switch_key());
        let _ = self.start_grab(GrabFor::Window { switch_at_press, then }, settle);
    }

    /// A delayed capture's countdown starts: one step a second on its
    /// deadline, the tray's "Cancel pending capture" row lit meanwhile.
    fn start_countdown(&mut self, delay: Duration) {
        use crate::schedule::{Countdown, CountdownKind};
        log!("Capture in {} s.", delay.as_secs());
        if let Some(t) = &self.tray { t.set_pending(true); }
        self.countdown = Some(Countdown::start(CountdownKind::Capture, delay, Instant::now()));
    }

    /// The countdown's deadline: the seconds that ended by `now` are
    /// counted, and at the last the capture window opens, after the tray
    /// menu's settle like any capture from the tray.
    pub(super) fn countdown_step(&mut self, now: Instant) {
        use crate::schedule::CountdownKind;
        let Some(c) = self.countdown.as_mut() else { return };
        if !c.step(now) { return; }
        match c.kind {
            CountdownKind::Capture => {
                self.end_countdown();
                self.capture_inner(Duration::ZERO, true, Opens::Pick);
            }
            // Held on 1 until the session says the recording went.
            CountdownKind::Recording => {}
        }
    }

    /// "Cancel pending", Esc or the record key again: the countdown ends
    /// and nothing is captured, or the recording is cancelled before go.
    pub(super) fn cancel_countdown(&mut self) {
        let Some(c) = self.countdown else { return };
        match c.kind {
            crate::schedule::CountdownKind::Capture => log!("Delayed capture cancelled."),
            crate::schedule::CountdownKind::Recording => {
                log!("snapflare: the recording's countdown was cancelled");
                if let Some(s) = self.rec.as_mut() {
                    s.send(snapflare_core::record::contract::SessionCmd::Cancel);
                    s.state = super::recording::RecState::Stopping;
                }
            }
        }
        self.end_countdown();
    }

    /// Quit's and the session end's: a delayed capture's countdown ends; a
    /// recording's is the recording's, which Quit tells itself.
    pub(super) fn cancel_capture_countdown(&mut self) {
        if self.countdown.is_some_and(|c| c.kind == crate::schedule::CountdownKind::Capture) { self.cancel_countdown(); }
    }

    /// The countdown is over: the tray's pending row and the overlay go.
    pub(super) fn end_countdown(&mut self) {
        self.countdown = None;
        self.count_overlay = None;
        self.count_overlay_tried = false;
        if let Some(t) = &self.tray { t.set_pending(false); }
    }

    /// The overlay as the countdown is now: opened on the countdown's first
    /// wake, then drawn only when its number or lines change.
    pub(super) fn sync_count_overlay(&mut self, loop_target: &ActiveEventLoop) {
        use crate::countdown_overlay::{CountdownOverlay, Shown};
        use crate::schedule::CountdownKind;
        let Some(c) = self.countdown else {
            self.count_overlay = None;
            return;
        };
        let (waiting, line, at) = match (c.kind, self.rec.as_ref()) {
            (CountdownKind::Recording, Some(s)) => (s.waiting, s.count_line(), s.count_at),
            _ => (false, None, snapflare_platform::window_walk::monitor_point(false)),
        };
        let shown = Shown { number: c.shown(), line, waiting };
        match self.count_overlay.as_mut() {
            Some(o) => o.show(shown),
            None if !self.count_overlay_tried => {
                self.count_overlay_tried = true;
                match CountdownOverlay::open(loop_target, at, shown) {
                    Ok(o) => self.count_overlay = Some(o),
                    Err(e) => log!("countdown overlay not shown ({e}); the tray's Cancel pending row still ends it"),
                }
            }
            None => {}
        }
    }

    /// The capture window over a fresh shot of every screen, the pointer
    /// already drawn in when Settings asks.
    fn open_capture_window(&mut self, loop_target: &ActiveEventLoop, grabbed: Grabbed, switch_at_press: bool) {
        // The windows as the frozen picture shows them, read before the
        // capture window opens on top of them all.
        let Grabbed { shot, windows, dimmed } = grabbed;
        snapflare_core::stages::mark("answer");
        self.session_windows = windows.clone();
        self.session_facts = None;
        // The Start menu and the other shell popups are in the picture now;
        // close the real ones, which would sit above the capture window.
        #[cfg(target_os = "windows")]
        dismiss_shell_popups();
        snapflare_core::stages::mark("popups");
        // Should the selection become a recording (the Record button), the
        // rectangle is kept inside this desktop.
        self.overlay_desktop = Some(shot.desktop_bounds());
        self.pending_record = None;
        // The geometry gives the window its place over every monitor and
        // turns a selection back into desktop pixels; the display map does
        // the same between logical and device pixels on scaled screens.
        let geom = shot.geometry();
        match Overlay::new(loop_target, geom, shot.bitmap, dimmed, self.settings.clone()) {
            Ok(mut ov) => {
                snapflare_core::stages::mark("session");
                ov.set_display_map(shot.map);
                ov.hold_at_press = switch_at_press;
                ov.set_windows(windows);
                self.overlay = Some(ov);
            }
            Err(e) => {
                log!("capture window: {e}");
                notify(CAPTURE_FAILED, &format!("Couldn't open the editor window: {e}"), true);
            }
        }
    }

    /// Capture Full Screen: every screen, straight to the screenshots
    /// folder (and the clipboard with auto-copy), with no window to pick
    /// or edit in. The notice naming the file is the only sign it worked.
    /// `settle` waits for the tray menu to leave first; the hotkey does not.
    pub(super) fn capture_full_screen(&mut self, settle: bool) {
        if self.capturing() || self.overlay.is_some() { return; }
        self.toast = None;
        // The whole desktop is no one app's.
        self.session_facts = None;
        let _ = self.start_grab(GrabFor::FullScreen, settle);
    }

    /// Capture Full Screen once the screens are read.
    fn full_screen_grabbed(&mut self, shot: snapflare_platform::capture::Captured) {
        let img = shot.bitmap;
        self.new_session();
        self.keep_recent(&img);
        if self.settings.auto_copy { self.copy_final(img.clone()); }
        self.save_screenshot(img, SaveThen::Notice("Snapflare: full screen saved"));
    }

    /// A `Save` job writing `img` to `to`, its answer leading to `then`.
    fn start_save(&mut self, img: image::RgbaImage, to: SaveTo, then: SaveThen) {
        self.last_tag += 1;
        let tag = self.last_tag;
        self.saves.insert(tag, then);
        let job = SaveJob { tag, img, frame: self.settings.output_frame(), to, answer: self.save_tx.clone() };
        start_save_job(self.workers.save, job);
    }

    /// Save a screenshot into the screenshots folder (named and framed
    /// per Settings) on a `Save` job, which decides the folder as it writes.
    /// The folder is kept in Settings the first time.
    pub(super) fn save_screenshot(&mut self, img: image::RgbaImage, then: SaveThen) {
        let to = SaveTo::Folder {
            folder: super::prefs::write_folder(&self.settings.save_directory, &self.folders.screenshots,
                                               self.folders.pictures.as_deref()),
            pattern: self.settings.file_name_pattern.clone(),
            facts: self.name_facts(&img),
            first_folder: self.settings.save_directory.is_empty(),
        };
        self.start_save(img, to, then);
    }

    /// The `Save` answers since the last drain.
    pub(super) fn drain_saves(&mut self) {
        let answers: Vec<SaveAnswer> = self.save_rx.try_iter().collect();
        for SaveAnswer { tag, result } in answers {
            let Some(then) = self.saves.remove(&tag) else { continue };
            if let Some(used) = result.as_ref().ok().and_then(|s| s.folder.as_deref()) {
                self.wrote_into(used, &self.folders.screenshots);
            }
            if let Some(dir) = result.as_ref().ok().and_then(|s| s.new_folder.clone()) {
                let p = patch_of(&self.settings, |s| s.save_directory = dir.to_string_lossy().into_owned());
                self.store_patch(p);
            }
            match (then, result) {
                (SaveThen::Notice(title), Ok(saved)) => tell_saved(title, &saved.path),
                (SaveThen::Notice(_), Err(e)) => tell_not_saved(&e),
                (SaveThen::EditorSaveAs(img), Ok(saved)) => {
                    self.keep_recent(&img);
                    if self.settings.auto_copy { self.copy_final(img); }
                    tell_saved("Snapflare: screenshot saved", &saved.path);
                    if self.overlay.is_some() { self.close_editor(&OverlayOutcome::Cancelled); }
                }
                (SaveThen::EditorSaveAs(_), Err(e)) => {
                    tell_not_saved(&e);
                    // The editor comes back with the picture.
                    if let Some(ov) = self.overlay.as_mut() { ov.set_hidden(false); }
                }
            }
        }
    }

    /// What this capture's file name is built from: now, its size, and
    /// the app and title of the window it was taken from, if any.
    pub(super) fn name_facts(&self, bmp: &image::ImageBuffer<image::Rgba<u8>, Vec<u8>>) -> snapflare_core::file_name::NameFacts {
        let mut facts = name_facts(bmp);
        if let Some((app, title)) = &self.session_facts {
            facts.app = app.clone();
            facts.title = title.clone();
        }
        facts
    }

    /// Saves a finished picture to the screenshots folder and says where.
    /// The capture window is gone by now, so the notice (or the failure
    /// notice) is the only word the person gets.
    pub(super) fn save_final(&mut self, img: image::ImageBuffer<image::Rgba<u8>, Vec<u8>>) {
        self.keep_recent(&img);
        self.save_screenshot(img, SaveThen::Notice("Snapflare: screenshot saved"));
    }

    /// Puts a finished picture on the clipboard on a `Copy` job, framed as
    /// Settings say, the same pixels `save_final` would write. arboard
    /// handles each system's clipboard; on Linux it serves the picture from
    /// its own thread, which works because Snapflare keeps running.
    ///
    /// A failed copy is announced at the answer: the picture goes nowhere
    /// else, and without the notice the person would paste whatever was
    /// there before.
    pub(super) fn copy_final(&mut self, img: image::ImageBuffer<image::Rgba<u8>, Vec<u8>>) {
        self.copy_final_then(img, CopyThen::Nothing);
    }

    /// `copy_final`, its answer leading to `then`.
    pub(super) fn copy_final_then(&mut self, img: image::RgbaImage, then: CopyThen) {
        let frame = self.settings.output_frame();
        self.copy_then(CopyWhat::Picture { img, frame }, then);
    }

    /// A `Copy` job for `what`, its answer leading to `then`.
    pub(super) fn copy_then(&mut self, what: CopyWhat, then: CopyThen) {
        self.last_tag += 1;
        let tag = self.last_tag;
        self.copies.insert(tag, then);
        start_copy_job(self.workers.copy, CopyJob { tag, what, answer: self.copy_tx.clone() });
    }

    /// A picture of ours that another app replaced on the clipboard gets
    /// its memory handed back by a `Copy(Release)` job, one at a time.
    pub(super) fn release_clipboard(&mut self) {
        let releasing = self.copies.values().any(|t| matches!(t, CopyThen::Release));
        if releasing { return; }
        if snapflare_platform::clipboard::release_owed().is_some() {
            self.copy_then(CopyWhat::Release, CopyThen::Release);
        } else {
            // Nothing owed (a copy of ours since replaced it): a retry
            // still armed has nothing left to do.
            self.clip_retry.succeeded();
        }
    }

    /// A release answered. Still `owed`, the clipboard would not open
    /// (right after a change every clipboard listener races to read it):
    /// it is tried again on `ClipboardRetry`, the first failure logged.
    pub(super) fn release_answered(&mut self, owed: bool) {
        if !owed { return self.clip_retry.succeeded(); }
        if self.clip_retry.at_rest() { log!("snapflare: the clipboard is busy; letting go of a replaced picture later"); }
        self.clip_retry.failed(Instant::now());
    }

    /// A picture or text copy on its way, which the update gate waits for.
    pub(super) fn copying(&self) -> bool { self.copies.values().any(|t| !matches!(t, CopyThen::Release)) }

    /// The `Copy` answers since the last drain. Each answer settles the
    /// copies asked before it that never ran (a newer copy replaced them):
    /// a waiting editor closes without its toast.
    pub(super) fn drain_copies(&mut self, loop_target: &ActiveEventLoop) {
        let answers: Vec<CopyAnswer> = self.copy_rx.try_iter().collect();
        for CopyAnswer { tag, result } in answers {
            let replaced: Vec<u64> = self.copies.range(..tag).map(|(t, _)| *t).collect();
            for t in replaced {
                if let Some(CopyThen::CloseEditor { .. }) = self.copies.remove(&t) { self.close_copying_editor(); }
            }
            let Some(then) = self.copies.remove(&tag) else { continue };
            self.copied(loop_target, then, result);
        }
    }

    /// An editor that waited for its copy closes.
    fn close_copying_editor(&mut self) {
        if self.overlay.as_ref().is_some_and(|ov| ov.is_copying()) { self.close_editor(&OverlayOutcome::Cancelled); }
    }

    fn copied(&mut self, loop_target: &ActiveEventLoop, then: CopyThen, result: std::result::Result<Copied, String>) {
        match (then, result) {
            (CopyThen::Release, _) => self.release_answered(snapflare_platform::clipboard::release_owed().is_some()),
            (CopyThen::Nothing, Ok(_)) => {}
            (CopyThen::Toast { spot, notice }, Ok(copied)) => {
                if let Copied::Picture(size) = copied {
                    debug_assert_eq!(notice, crate::toast::Notice::copied(size), "the toast's size must be the copy's");
                }
                self.show_copied(loop_target, spot, notice);
            }
            (CopyThen::CloseEditor { spot, notice }, Ok(_)) => {
                self.close_copying_editor();
                self.show_copied(loop_target, spot, notice);
            }
            (CopyThen::Nothing | CopyThen::Toast { .. }, Err(reason)) => copy_failed(&reason),
            (CopyThen::CloseEditor { .. }, Err(reason)) => {
                self.close_copying_editor();
                copy_failed(&reason);
            }
            (CopyThen::ReadNotice { spot, text }, Ok(_)) => self.show_read_notice(loop_target, spot, &text, true),
            (CopyThen::ReadNotice { .. }, Err(e)) => {
                notify("Snapflare: copy failed", &format!("Couldn't put what was read on the clipboard: {e}"), true);
            }
            (CopyThen::Link, Ok(_)) => notify("Snapflare: couldn't open the link", "It is on the clipboard instead.", true),
            (CopyThen::Link, Err(e)) => notify("Snapflare: couldn't open the link",
                &format!("Couldn't put it on the clipboard either: {e}"), true),
            (CopyThen::Command(cmd), Ok(_)) => notify("Snapflare: update command copied", &cmd, false),
            (CopyThen::Command(cmd), Err(e)) => notify("Snapflare: copy failed",
                &format!("The update command couldn't be put on the clipboard ({e}). Run it yourself:\n{cmd}"), true),
        }
    }

    /// The toast a copy of `img` will show, known before the copy.
    pub(super) fn copied_notice(&self, img: &image::ImageBuffer<image::Rgba<u8>, Vec<u8>>) -> crate::toast::Notice {
        crate::toast::Notice::copied(snapflare_core::frame::clipboard_size(img.dimensions(), self.settings.output_frame()))
    }

    /// Save As: the user names the file and picks PNG or JPEG in a `Dialog`
    /// job, and `drain_save_as` takes the answer.
    pub(super) fn save_final_as(&mut self, img: &image::ImageBuffer<image::Rgba<u8>, Vec<u8>>) {
        if self.save_as.is_some() { return; }
        let Some(window) = self.overlay.as_ref().map(|ov| ov.window_id()) else { return };
        let suggested = snapflare_core::file_name::render(&self.settings.file_name_pattern, &self.name_facts(img));
        let ask = DialogAsk::Save {
            title: "Save screenshot as".to_owned(),
            start: self.folders.screenshots.clone(),
            file_name: format!("{suggested}.png"),
            filters: vec![("PNG image".to_owned(), vec!["png".to_owned()]),
                          ("JPEG image".to_owned(), vec!["jpg".to_owned(), "jpeg".to_owned()])],
        };
        if let Some(asked) = crate::file_dialog::ask(window, ask) { self.save_as = Some((asked, img.clone())); }
    }

    /// The Save As picker: the editor hides once its child is up, so the
    /// dialog has the screen. A picked file goes to a `Save` job, whose
    /// answer closes the editor, or brings it back with the picture when the
    /// write failed; a cancel or a failed dialog brings it back at once.
    pub(super) fn drain_save_as(&mut self) {
        let events = match self.save_as.as_ref() { Some((asked, _)) => asked.events(), None => return };
        for event in events {
            let answer = match event {
                DialogEvent::Spawned { .. } => {
                    if let Some(ov) = self.overlay.as_mut() { ov.set_hidden(true); }
                    continue;
                }
                DialogEvent::Done(answer) => answer,
            };
            let Some((_, img)) = self.save_as.take() else { return };
            let path = match answer {
                DialogAnswer::Picked(paths) => paths.into_iter().next(),
                DialogAnswer::Failed(why) => {
                    notify("Snapflare: Save As failed", &why, true);
                    None
                }
                DialogAnswer::Cancelled | DialogAnswer::Button(_) => None,
            };
            match path {
                Some(path) => self.start_save(img.clone(), SaveTo::Path(path), SaveThen::EditorSaveAs(img)),
                None => if let Some(ov) = self.overlay.as_mut() { ov.set_hidden(false); },
            }
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use snapflare_platform::wake::{waking_channel, Waker, WorkerToken};

    fn never_runs<R>(_t: &WorkerToken, _job: R) { panic!("a refused job never runs"); }

    #[test]
    fn a_grab_that_cannot_start_answers_its_own_failure() {
        let waker = Waker::new();
        crate::wake::install_pool(&waker);
        crate::wake::refuse_every_start();
        let (answer, answers) = waking_channel(&waker);
        let job = GrabJob { settle: Duration::ZERO, cursor: false, windows: true, dim: false, answer };
        start_grab_job(Entry::new(never_runs::<GrabJob>), job);
        let GrabAnswer(found) = answers.try_recv().expect("the failed start answers");
        assert!(found.is_err());
    }

    #[test]
    fn a_copy_or_release_that_cannot_start_answers_its_own_failure() {
        let waker = Waker::new();
        crate::wake::install_pool(&waker);
        crate::wake::refuse_every_start();
        let (answer, answers) = waking_channel(&waker);
        let what = CopyWhat::Text("never".into());
        start_copy_job(Entry::new(never_runs::<CopyJob>), CopyJob { tag: 4, what, answer: answer.clone() });
        start_copy_job(Entry::new(never_runs::<CopyJob>), CopyJob { tag: 5, what: CopyWhat::Release, answer });
        let got: Vec<_> = answers.try_iter().map(|a| (a.tag, a.result.is_err())).collect();
        assert_eq!(got, [(4, true), (5, true)]);
    }

    #[test]
    fn a_read_that_cannot_start_answers_its_own_failure() {
        let waker = Waker::new();
        crate::wake::install_pool(&waker);
        crate::wake::refuse_every_start();
        let (answer, answers) = waking_channel(&waker);
        let img = image::RgbaImage::new(2, 2);
        start_read_job(Entry::new(never_runs::<ReadJob>), ReadJob { what: ReadWhat::Kind(ReadKind::Qr), img, answer });
        assert!(matches!(answers.try_recv(), Ok(ReadGot::Read(ReadAnswer::Failed(_)))));
    }

    fn wait_gate(_t: &WorkerToken, gate: std::sync::mpsc::Receiver<()>) {
        let _ = gate.recv_timeout(Duration::from_secs(10));
    }

    fn answers(_t: &WorkerToken, job: ReadJob) { let _ = job.answer.send(ReadGot::Read(ReadAnswer::Nothing)); }

    #[test]
    fn the_newest_read_waiting_wins_and_the_one_it_replaced_sees_its_channel_close() {
        let waker = Waker::new();
        crate::wake::install_pool(&waker);
        let (open, gate) = std::sync::mpsc::channel();
        let _running = crate::wake::start_job(crate::wake::WorkerKind::Read, Entry::new(wait_gate), gate, |_| {});
        let read = |answer| ReadJob { what: ReadWhat::Kind(ReadKind::Text), img: image::RgbaImage::new(2, 2), answer };
        let (older, older_rx) = waking_channel(&waker);
        let (newer, newer_rx) = waking_channel(&waker);
        start_read_job(Entry::new(answers), read(older));
        start_read_job(Entry::new(answers), read(newer));
        assert!(matches!(older_rx.try_recv(), Err(std::sync::mpsc::TryRecvError::Disconnected)),
                "the older one was dropped unrun");
        open.send(()).unwrap();
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            if let Ok(got) = newer_rx.try_recv() { assert!(matches!(got, ReadGot::Read(ReadAnswer::Nothing))); break; }
            assert!(Instant::now() < end, "the newest read answers");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_save_that_cannot_start_answers_its_own_failure() {
        let waker = Waker::new();
        crate::wake::install_pool(&waker);
        crate::wake::refuse_every_start();
        let (answer, answers) = waking_channel(&waker);
        let img = image::RgbaImage::new(2, 2);
        let job = SaveJob { tag: 3, img, frame: snapflare_core::settings::OutputFrame::None,
                            to: SaveTo::Path(PathBuf::from("never.png")), answer };
        start_save_job(Entry::new(never_runs::<SaveJob>), job);
        let SaveAnswer { tag, result } = answers.try_recv().expect("the failed start answers");
        assert_eq!(tag, 3);
        assert!(result.is_err());
    }

    /// The first answer on `rx`, waited for.
    fn answered<T>(rx: &snapflare_platform::wake::WakingReceiver<T>) -> T {
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            if let Ok(got) = rx.try_recv() { return got; }
            assert!(Instant::now() < end, "no answer");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_grab_whose_job_panics_answers_its_failure() {
        let mut app = TrayApp::panicking_jobs();
        assert!(app.start_grab(GrabFor::FullScreen, false).is_ok());
        let GrabAnswer(found) = answered(&app.grab_rx);
        assert_eq!(found.err().as_deref(), Some(crate::wake::PANIC_WORDS));
    }

    #[test]
    fn a_copy_whose_job_panics_answers_its_failure() {
        let mut app = TrayApp::panicking_jobs();
        app.copy_then(CopyWhat::Text("never".into()), CopyThen::Nothing);
        let CopyAnswer { tag, result } = answered(&app.copy_rx);
        assert_eq!(tag, app.last_tag);
        assert_eq!(result.err().as_deref(), Some(crate::wake::PANIC_WORDS));
    }

    #[test]
    fn a_save_whose_job_panics_answers_its_failure_and_is_no_longer_waited_for() {
        let mut app = TrayApp::panicking_jobs();
        app.save_screenshot(image::RgbaImage::new(2, 2), SaveThen::Notice("never"));
        assert_eq!(app.saves.len(), 1);
        let end = Instant::now() + Duration::from_secs(10);
        while !app.saves.is_empty() {
            assert!(Instant::now() < end, "the save never answered");
            std::thread::sleep(Duration::from_millis(5));
            app.drain_saves();
        }
    }

    #[test]
    fn a_read_whose_job_panics_answers_its_failure() {
        let mut app = TrayApp::panicking_jobs();
        app.start_read(image::RgbaImage::new(2, 2), ReadKind::Text, false);
        let got = answered(&app.read_job.as_ref().expect("a read on its way").rx);
        assert!(matches!(got, ReadGot::Read(ReadAnswer::Failed(why)) if why == crate::wake::PANIC_WORDS));
    }

    #[test]
    fn the_monitor_under_a_point_counts_its_left_and_top_edges_only() {
        let screens = [MonitorRect::new(0, 0, 1920, 1080), MonitorRect::new(1920, -200, 1280, 1024)];
        assert_eq!(monitor_under(&screens, (0, 0)), Some(screens[0]));
        assert_eq!(monitor_under(&screens, (1919, 1079)), Some(screens[0]));
        assert_eq!(monitor_under(&screens, (1920, 0)), Some(screens[1]), "a shared edge belongs to the right-hand one");
        assert_eq!(monitor_under(&screens, (2000, -200)), Some(screens[1]));
        assert_eq!(monitor_under(&screens, (2000, 900)), None, "below the second screen");
        assert_eq!(monitor_under(&screens, (-1, 10)), None);
    }

    #[test]
    fn the_middle_of_a_rectangle_rounds_toward_its_top_left() {
        assert_eq!(middle_of((10, 20, 100, 50)), (60, 45));
        assert_eq!(middle_of((0, 0, 5, 3)), (2, 1));
        assert_eq!(middle_of((-10, -10, 4, 4)), (-8, -8));
    }
}
