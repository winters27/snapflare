//! The soak build's driver (feature `soak`, never shipped): the `SoakStep`
//! deadline's steps, calling the app's own methods as a person's clicks
//! would (winit's key events cannot be built, so nothing goes through
//! `window_event`).
//!
//! - `cycles`: 20 open and close cycles of Settings, Welcome, the tray menu,
//!   the editor and a recording (6 s of the last region with PC sound,
//!   stopped and finished the way the REC panel's Stop would).
//! - `soak <n>`: n captures of the last region (the grab answered by one
//!   fixed picture), the editor's frames drawn, its own copy and close.
//!
//! The probe stamps each close and reads 5 s and 11 s after it, so a step
//! waits 12 s after each close. An iteration during which the screen was
//! locked or someone used the PC is void: it is run again once 60 s have
//! passed with no input and the screen is unlocked, and when the clipboard
//! changed meanwhile it is saved again, so the end of the run puts back
//! what the person copied.

use super::*;

/// How long a window stays open before it is closed.
const OPEN_FOR: Duration = Duration::from_secs(2);
/// How long a recording runs before it is stopped.
const RECORD_FOR: Duration = Duration::from_secs(6);
/// The region a recording covers: the last region's.
const RECORD_REGION: (i32, i32, i32, i32) = (100, 100, 1280, 720);
/// After a close: past the probe's +11 s reading.
const SETTLE: Duration = Duration::from_secs(12);
/// Between looks while a close finishes or the run is paused.
const LOOK: Duration = Duration::from_millis(500);
const PAUSE_LOOK: Duration = Duration::from_secs(10);
/// No input for this long ends a pause.
const QUIET: Duration = Duration::from_secs(60);
/// A close that has not finished by then is logged and passed.
const CLOSE_BOUND: Duration = Duration::from_secs(30);
/// The cycles `cycles` runs.
const CYCLES: u32 = 20;
/// The recent list is seeded to its size before the first iteration.
const SEED: usize = 10;
/// One cycle's units, in order.
const CYCLE: [Unit; 5] = [Unit::Settings, Unit::Welcome, Unit::TrayMenu, Unit::Editor, Unit::Record];
const UNITS_PER_CYCLE: u32 = CYCLE.len() as u32;

/// What one step opens and closes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unit {
    Settings,
    Welcome,
    TrayMenu,
    /// The editor, closed by a cancel.
    Editor,
    /// The editor, closed by its own copy.
    EditorCopy,
    /// A recording, stopped once it has run `RECORD_FOR`.
    Record,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Seed,
    Open,
    Close,
    Closing { since: Instant },
    Settle,
    Done,
}

pub(super) struct Driver {
    plan: SoakPlan,
    /// When the next step is due.
    pub(super) next: Instant,
    step: Step,
    /// The valid units done so far.
    done: u32,
    /// When this unit opened.
    opened: Instant,
    /// The input time and the lock seen when this unit started.
    input_at_start: u32,
    saw_lock: bool,
    locked: bool,
    /// Input was seen since then; the run waits until `QUIET` after it.
    last_input: Option<Instant>,
    /// The clipboard's change count after the run's last copy.
    our_clipboard: u32,
    paused: bool,
}

/// The time of the last input Windows saw, in its tick count.
fn last_input() -> u32 {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    let mut info = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    unsafe { let _ = GetLastInputInfo(&mut info); }
    info.dwTime
}

/// The fixed 1280 x 720 picture the recent list is seeded with.
fn seed_picture() -> image::RgbaImage {
    image::RgbaImage::from_fn(1280, 720, |x, y| image::Rgba([(x % 256) as u8, (y % 256) as u8, 128, 255]))
}

impl Driver {
    pub(super) fn new(plan: SoakPlan, now: Instant) -> Driver {
        let step = if matches!(plan, SoakPlan::Soak(_)) { Step::Seed } else { Step::Open };
        // A first look after the tray and the signals thread are up.
        Driver {
            plan, next: now + Duration::from_secs(5), step, done: 0, opened: now, input_at_start: last_input(), saw_lock: false,
            locked: false, last_input: None, our_clipboard: 0, paused: false,
        }
    }

    /// A lock or unlock from the signals thread.
    pub(super) fn lock(&mut self, locked: bool) {
        self.locked = locked;
        self.saw_lock = true;
    }

    /// The units in the run.
    fn total(&self) -> u32 {
        match self.plan {
            SoakPlan::Cycles => CYCLES * UNITS_PER_CYCLE,
            SoakPlan::Soak(n) => n,
        }
    }

    /// The unit at `index`.
    fn unit(&self, index: u32) -> Unit {
        match self.plan {
            SoakPlan::Cycles => CYCLE[(index % UNITS_PER_CYCLE) as usize],
            SoakPlan::Soak(_) => Unit::EditorCopy,
        }
    }

    /// The label the probe stamps this unit's close with.
    fn label(&self) -> String {
        match self.plan {
            SoakPlan::Cycles => format!("cycle {} {:?}", self.done / UNITS_PER_CYCLE + 1, self.unit(self.done)),
            SoakPlan::Soak(n) => format!("soak {}/{n}", self.done + 1),
        }
    }
}

/// Runs `step` while it leaves the next step due at `now`, so a step whose
/// follower is due at once runs it in the same pass instead of waiting for
/// another wake. `step` answers the next step's time, or `None` when
/// nothing ran.
fn run_due(now: Instant, mut step: impl FnMut() -> Option<Instant>) {
    while step().is_some_and(|next| next <= now) {}
}

impl TrayApp {
    /// The soak driver's steps that are due.
    pub(super) fn soak_step(&mut self, loop_target: &ActiveEventLoop, now: Instant) {
        run_due(now, || self.soak_one(loop_target, now));
    }

    /// The soak driver's step, when it is due: the next step's time.
    fn soak_one(&mut self, loop_target: &ActiveEventLoop, now: Instant) -> Option<Instant> {
        let d = self.soak.as_ref()?;
        if now < d.next || self.closing() { return None; }
        let step = d.step;
        let next = match step {
            Step::Seed => self.soak_seed(now),
            Step::Open => self.soak_open(loop_target, now),
            Step::Close => self.soak_close(loop_target, now),
            Step::Closing { since } => self.soak_closing(since, now),
            Step::Settle => self.soak_settle(now),
            Step::Done => None,
        };
        let d = self.soak.as_mut()?;
        d.next = next.unwrap_or(now + PAUSE_LOOK);
        Some(d.next)
    }

    fn soak_line(text: String) { crate::probe::line(format!("soak: {text}")); }

    /// The recent list filled to its size with the fixed picture.
    fn soak_seed(&mut self, now: Instant) -> Option<Instant> {
        let picture = seed_picture();
        for _ in 0..SEED {
            self.new_session();
            self.keep_recent(&picture);
        }
        Self::soak_line(format!("seeded the recent list with {SEED} pictures"));
        if let Some(d) = self.soak.as_mut() { d.step = Step::Open; }
        Some(now + SETTLE)
    }

    /// The next unit opens, unless the run is paused or over.
    fn soak_open(&mut self, loop_target: &ActiveEventLoop, now: Instant) -> Option<Instant> {
        let input = last_input();
        let d = self.soak.as_mut()?;
        if d.done >= d.total() {
            d.step = Step::Done;
            Self::soak_line(format!("done: {} units", d.done));
            self.quit();
            return None;
        }
        // Paused: until the screen is unlocked and 60 s passed with no input.
        if input != d.input_at_start {
            d.input_at_start = input;
            d.last_input = Some(now);
        }
        let quiet = d.last_input.is_none_or(|t| now.duration_since(t) >= QUIET);
        if d.locked || !quiet {
            if !d.paused { Self::soak_line("paused: the screen is locked or someone is at the PC".into()); }
            d.paused = true;
            return Some(now + PAUSE_LOOK);
        }
        if d.paused {
            d.paused = false;
            Self::soak_line("going on".into());
            // Someone copied meanwhile: that is what the end puts back.
            if snapflare_platform::clipboard::change_count() != d.our_clipboard {
                if let Some(p) = &self.probe { p.send(snapflare_platform::probe_api::ProbeMsg::SaveClipboard); }
            }
        }
        let d = self.soak.as_mut()?;
        d.saw_lock = false;
        d.last_input = None;
        d.opened = now;
        let unit = d.unit(d.done);
        d.step = Step::Close;
        match unit {
            Unit::Settings => self.show_settings(loop_target),
            Unit::Welcome => {
                self.first_run = true;
                self.maybe_show_first_run(loop_target);
            }
            Unit::TrayMenu => self.tray_clicked(crate::tray::TrayClick { x: 600, y: 600, icon: (600, 600, 24, 24) }, loop_target),
            Unit::Editor | Unit::EditorCopy => self.capture_last_region(false),
            // The picker's confirmed region, as `start_from_pick` gets it
            // from a person's drag, with the tray's PC sound.
            Unit::Record => {
                self.pending_record = Some((RecordingOptions::SYSTEM_ONLY, snapflare_core::record::contract::StartRoute::TrayRegion));
                self.overlay_desktop = Some(self.indicator_bounds(loop_target, None));
                self.start_from_pick(crate::editor::RecordPick::Region(RECORD_REGION), loop_target);
                return Some(now + RECORD_FOR);
            }
        }
        Some(now + OPEN_FOR)
    }

    /// The recording is still starting (or counting down) and may still go.
    fn soak_record_starting(&self, since: Instant, now: Instant) -> bool {
        use crate::tray_menu::RecordRow;
        matches!(self.record_row(), RecordRow::Starting | RecordRow::Counting) && now.duration_since(since) < CLOSE_BOUND
    }

    /// The unit's window closes, the way a person's close or copy would.
    fn soak_close(&mut self, loop_target: &ActiveEventLoop, now: Instant) -> Option<Instant> {
        let d = self.soak.as_ref()?;
        let (unit, opened) = (d.unit(d.done), d.opened);
        // A stop before go would cancel it: it records first.
        if unit == Unit::Record && self.soak_record_starting(opened, now) { return Some(now + LOOK); }
        let d = self.soak.as_mut()?;
        let label = d.label();
        d.step = Step::Closing { since: now };
        if let Some(p) = self.probe.as_mut() { p.label_next(label); }
        match unit {
            Unit::Settings => self.settings_view = None,
            Unit::Welcome => self.firstrun_view = None,
            Unit::TrayMenu => {
                if self.tray_menu.take().is_some() { self.tray_menu_closed = Some(now); }
            }
            Unit::Editor => {
                if self.overlay.is_some() { self.close_editor(&OverlayOutcome::Cancelled); }
            }
            Unit::EditorCopy => {
                if let Some(out) = self.overlay.as_mut().map(Overlay::soak_copy) { self.editor_answered(loop_target, out); }
            }
            Unit::Record => {
                if self.rec.is_none() { Self::soak_line("a recording did not start (its notice says why)".into()); }
                self.stop_recording();
            }
        }
        Some(now + LOOK)
    }

    /// Whether the unit's close has finished: its window gone and no copy
    /// or grab still on its way.
    fn soak_closing(&mut self, since: Instant, now: Instant) -> Option<Instant> {
        let gone = self.settings_view.is_none() && self.firstrun_view.is_none() && self.tray_menu.is_none()
            && self.overlay.is_none() && self.grab.is_none() && self.copies.is_empty()
            && self.rec.is_none() && self.remux.is_empty() && self.gif_job.is_none();
        let late = now.duration_since(since) >= CLOSE_BOUND;
        if !gone && !late { return Some(now + LOOK); }
        if late && !gone { Self::soak_line("a close did not finish within 30 s".into()); }
        let d = self.soak.as_mut()?;
        d.our_clipboard = snapflare_platform::clipboard::change_count();
        d.step = Step::Settle;
        Some(now + SETTLE)
    }

    /// The unit's readings are in: it counts, or is void when the screen
    /// was locked or someone used the PC meanwhile.
    fn soak_settle(&mut self, now: Instant) -> Option<Instant> {
        let input = last_input();
        let d = self.soak.as_mut()?;
        let label = d.label();
        if d.saw_lock || input != d.input_at_start {
            Self::soak_line(format!("{label} is void (a lock or input during it); it runs again"));
            if input != d.input_at_start {
                d.input_at_start = input;
                d.last_input = Some(now);
            }
        } else {
            Self::soak_line(format!("{label} done"));
            d.done += 1;
        }
        d.step = Step::Open;
        Some(now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The run's notices go to the run log, never to the desktop.
    #[test]
    fn a_notice_in_a_soak_build_posts_nothing_and_goes_to_the_run_log() {
        let (tx, rx) = std::sync::mpsc::channel();
        crate::probe::set_lines(tx);
        notify("Snapflare: a title", "its words", true);
        let lines: Vec<String> = rx.try_iter().map(|m| match m {
            snapflare_platform::probe_api::ProbeMsg::Line(text) => text,
            other => panic!("{other:?}"),
        }).collect();
        // Other tests' notices may land here too.
        assert!(lines.iter().any(|l| l == "notify: Snapflare: a title: its words"), "{lines:?}");
    }

    #[test]
    fn cycles_go_through_every_window_and_a_recording_20_times() {
        let mut d = Driver::new(SoakPlan::Cycles, Instant::now());
        assert_eq!(d.total(), 100);
        let units: Vec<Unit> = (0..6).map(|i| d.unit(i)).collect();
        assert_eq!(units, [Unit::Settings, Unit::Welcome, Unit::TrayMenu, Unit::Editor, Unit::Record, Unit::Settings]);
        assert_eq!(d.label(), "cycle 1 Settings");
        d.done = 9;
        assert_eq!(d.label(), "cycle 2 Record");
        let s = Driver::new(SoakPlan::Soak(50), Instant::now());
        assert_eq!((s.total(), s.unit(7), s.label()), (50, Unit::EditorCopy, "soak 1/50".to_owned()));
    }

    /// Two steps due at once both run in one pass; the step due later waits.
    #[test]
    fn steps_due_at_once_run_without_another_wake() {
        let now = Instant::now();
        let mut answers = [Some(now), Some(now + SETTLE), Some(now)].into_iter();
        let mut ran = 0;
        run_due(now, || { ran += 1; answers.next().flatten() });
        assert_eq!(ran, 2);
        let mut ran = 0;
        run_due(now, || { ran += 1; None });
        assert_eq!(ran, 1);
    }
}
