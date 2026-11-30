//! The loop's timed work. Every time the loop wakes on its own is a named
//! [`Deadline`] in one [`Schedule`], armed by its owner at the end of each
//! wake, and [`control_flow`] turns the schedule into winit's wait. With
//! nothing armed the loop waits for an event and never wakes by itself:
//! the tray at rest costs no wakes at all.

use std::time::{Duration, Instant};

use winit::event_loop::ControlFlow;

/// How often a small window steps an animation while one runs, about 30
/// times a second, the pace the old timed poll gave them.
pub(crate) const FRAME_STEP: Duration = Duration::from_millis(33);

/// The windows that change on a clock, one frame deadline each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WindowKind {
    Toast,
    /// The capture window or editor.
    Editor,
    TrayMenu,
    Settings,
    /// The REC panel.
    RecIndicator,
    ImageConverter,
    VideoConverter,
    ScrollHud,
    /// A recording's click rings, while one fades.
    ClickRings,
    /// The welcome window, on its way in or from step to step.
    Welcome,
}

impl WindowKind {
    pub(crate) const ALL: [WindowKind; 10] = [
        WindowKind::Toast, WindowKind::Editor, WindowKind::TrayMenu, WindowKind::Settings, WindowKind::RecIndicator,
        WindowKind::ImageConverter, WindowKind::VideoConverter, WindowKind::ScrollHud, WindowKind::ClickRings,
        WindowKind::Welcome,
    ];
}

/// Every reason the loop wakes on its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Deadline {
    /// A window's next frame change: an animation step, a blink, a tip
    /// coming up. Armed only while something it draws changes on a clock.
    WindowFrame(WindowKind),
    /// A key listening session's trial window or focus grace ends.
    ListeningGrace,
    /// A stranded update build is put in again, every 5 s.
    StrandedRetry,
    /// A settings write that failed on the disk is tried again: 1 s,
    /// doubling to 30 s.
    SettingsWriteRetry,
    /// A clipboard release whose open failed is tried again: 20 ms,
    /// doubling to 60 s.
    ClipboardRetry,
    /// The running countdown's next step.
    Countdown,
    /// A full-screen capture window behind another takes the foreground
    /// back, in 33 ms steps through its first 2 s.
    ForegroundRetry,
    /// A recording still starting past its phase's bound is cancelled.
    RecorderStartCheck,
    /// Quit's next bound: 3 s after "Quit now" for the work it stopped, and
    /// the end of the wait for each piece of work quitting lets finish.
    QuitBound,
    /// A trim whose owner was busy is tried again: 100 ms, doubling to 5 s.
    TrimRetry,
    /// Background has held 2 s since it turned true: its trim runs.
    BackgroundSettle,
    /// The resource probe's next sample (only while the probe is on).
    ProbeSample,
    /// The soak build's driver takes its next step (never armed in a
    /// shipped build).
    SoakStep,
    /// A drive holding kept copies appeared: their release pass runs 2 s
    /// after the last such drive.
    HeldArrival,
}

const COUNT: usize = WindowKind::ALL.len() + 13;

impl Deadline {
    pub(crate) const ALL: [Deadline; COUNT] = [
        Deadline::WindowFrame(WindowKind::Toast),
        Deadline::WindowFrame(WindowKind::Editor),
        Deadline::WindowFrame(WindowKind::TrayMenu),
        Deadline::WindowFrame(WindowKind::Settings),
        Deadline::WindowFrame(WindowKind::RecIndicator),
        Deadline::WindowFrame(WindowKind::ImageConverter),
        Deadline::WindowFrame(WindowKind::VideoConverter),
        Deadline::WindowFrame(WindowKind::ScrollHud),
        Deadline::WindowFrame(WindowKind::ClickRings),
        Deadline::WindowFrame(WindowKind::Welcome),
        Deadline::ListeningGrace,
        Deadline::StrandedRetry,
        Deadline::SettingsWriteRetry,
        Deadline::ClipboardRetry,
        Deadline::Countdown,
        Deadline::ForegroundRetry,
        Deadline::RecorderStartCheck,
        Deadline::QuitBound,
        Deadline::TrimRetry,
        Deadline::BackgroundSettle,
        Deadline::ProbeSample,
        Deadline::SoakStep,
        Deadline::HeldArrival,
    ];

    /// Its place in the schedule.
    fn index(self) -> usize {
        let windows = WindowKind::ALL.len();
        match self {
            Deadline::WindowFrame(kind) => kind as usize,
            Deadline::ListeningGrace => windows,
            Deadline::StrandedRetry => windows + 1,
            Deadline::SettingsWriteRetry => windows + 2,
            Deadline::ClipboardRetry => windows + 3,
            Deadline::Countdown => windows + 4,
            Deadline::ForegroundRetry => windows + 5,
            Deadline::RecorderStartCheck => windows + 6,
            Deadline::QuitBound => windows + 7,
            Deadline::TrimRetry => windows + 8,
            Deadline::BackgroundSettle => windows + 9,
            Deadline::ProbeSample => windows + 10,
            Deadline::SoakStep => windows + 11,
            Deadline::HeldArrival => windows + 12,
        }
    }
}

/// When each deadline is armed for, `None` while it is not.
pub(crate) struct Schedule([Option<Instant>; COUNT]);

impl Schedule {
    pub(crate) fn new() -> Schedule { Schedule([None; COUNT]) }

    pub(crate) fn set(&mut self, d: Deadline, at: Option<Instant>) { self.0[d.index()] = at; }

    pub(crate) fn at(&self, d: Deadline) -> Option<Instant> { self.0[d.index()] }

    /// The soonest armed time.
    pub(crate) fn earliest(&self) -> Option<Instant> { self.0.iter().flatten().min().copied() }

    /// The deadlines whose time has come by `now`, each disarmed.
    pub(crate) fn take_due(&mut self, now: Instant) -> Vec<Deadline> {
        let due: Vec<Deadline> = Deadline::ALL.into_iter().filter(|d| self.at(*d).is_some_and(|t| t <= now)).collect();
        for d in &due { self.set(*d, None); }
        due
    }
}

/// The loop's wait after a wake at `now`: for an event alone when nothing
/// is armed, else until the earliest deadline. A deadline at or before
/// `now` is a bug: its owner should have done its work this wake.
pub(crate) fn control_flow(schedule: &Schedule, now: Instant) -> ControlFlow {
    match schedule.earliest() {
        None => ControlFlow::Wait,
        Some(at) => {
            debug_assert!(at > now, "a deadline armed at or before the wake that armed it");
            ControlFlow::WaitUntil(at)
        }
    }
}

/// The sooner of two times, either of which may be missing.
pub(crate) fn sooner(a: Option<Instant>, b: Option<Instant>) -> Option<Instant> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

/// The first time after `now` that is a whole number of `step`s after
/// `origin`; `origin` itself while it is still ahead.
pub(crate) fn step_after(origin: Instant, step: Duration, now: Instant) -> Instant {
    let Some(gone) = now.checked_duration_since(origin) else { return origin };
    let steps = gone.as_nanos() / step.as_nanos().max(1) + 1;
    origin + Duration::from_nanos((step.as_nanos() * steps).min(u128::from(u64::MAX)) as u64)
}

/// A retry's wait: `first` after the first failure, doubling after each
/// further one up to `cap`, and back to `first` once a try works.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Retry {
    first: Duration,
    cap: Duration,
    next: Duration,
    /// When the next try is due, while one is armed.
    pub(crate) at: Option<Instant>,
}

impl Retry {
    pub(crate) const fn new(first: Duration, cap: Duration) -> Retry { Retry { first, cap, next: first, at: None } }

    /// A try failed at `now`: the next is armed.
    pub(crate) fn failed(&mut self, now: Instant) {
        self.at = Some(now + self.next);
        self.next = (self.next * 2).min(self.cap);
    }

    /// A try worked: nothing is armed and the next failure starts over.
    pub(crate) fn succeeded(&mut self) {
        self.at = None;
        self.next = self.first;
    }

    /// Whether the try is due by `now`; it is disarmed when it is.
    pub(crate) fn take_due(&mut self, now: Instant) -> bool {
        let due = self.at.is_some_and(|t| t <= now);
        if due { self.at = None; }
        due
    }

    /// No failure since the last success.
    pub(crate) fn at_rest(&self) -> bool { self.next == self.first && self.at.is_none() }
}

/// Which countdown runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CountdownKind {
    /// The tray's delayed capture.
    Capture,
    /// A recording's count to its go: FFmpeg already records, and the clip
    /// starts where the session says `Started`.
    Recording,
}

/// The one countdown that may run: its kind, the whole seconds still to
/// count and when the next of them ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Countdown {
    pub(crate) kind: CountdownKind,
    pub(crate) steps: u32,
    pub(crate) next: Instant,
}

impl Countdown {
    /// A countdown of `length` (whole seconds, at least one) from `now`.
    pub(crate) fn start(kind: CountdownKind, length: Duration, now: Instant) -> Countdown {
        let steps = length.as_secs().clamp(1, u64::from(u32::MAX)) as u32;
        Countdown { kind, steps, next: now + Duration::from_secs(1) }
    }

    /// Counts the seconds that ended by `now`. True once the last has:
    /// the countdown is over and what it waited for goes.
    pub(crate) fn step(&mut self, now: Instant) -> bool {
        while self.steps > 0 && self.next <= now {
            self.steps -= 1;
            if self.steps > 0 { self.next += Duration::from_secs(1); }
        }
        self.steps == 0
    }

    /// The count moved to end `go` after `now` (a recording's fallback:
    /// its new attempt's go). The number shown never goes back up: it holds
    /// until the time left is below it.
    pub(crate) fn rearm(&mut self, go: Duration, now: Instant) {
        let end = now + go;
        let left = u32::try_from(go.as_nanos().div_ceil(1_000_000_000)).unwrap_or(u32::MAX).max(1);
        self.steps = if self.steps == 0 { 1 } else { self.steps.min(left) };
        self.next = end.checked_sub(Duration::from_secs(u64::from(self.steps - 1))).unwrap_or(end);
    }

    /// The number shown: the seconds still to count, held at 1 once the
    /// count is over and what it waits for has not come.
    pub(crate) fn shown(&self) -> u32 { self.steps.max(1) }

    /// When the count next steps, while it still counts.
    pub(crate) fn due(&self) -> Option<Instant> { (self.steps > 0).then_some(self.next) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: u64) -> Duration { Duration::from_millis(n) }

    #[test]
    fn each_deadline_has_its_own_place() {
        for (i, d) in Deadline::ALL.into_iter().enumerate() { assert_eq!(d.index(), i, "{d:?}"); }
        for k in WindowKind::ALL { assert!(Deadline::ALL.contains(&Deadline::WindowFrame(k))); }
    }

    #[test]
    fn an_empty_schedule_waits_for_an_event() {
        assert_eq!(control_flow(&Schedule::new(), Instant::now()), ControlFlow::Wait);
    }

    #[test]
    fn every_kind_of_deadline_sets_the_wait_alone_and_the_earliest_wins() {
        let now = Instant::now();
        for d in Deadline::ALL {
            let mut s = Schedule::new();
            s.set(d, Some(now + ms(40)));
            assert_eq!(control_flow(&s, now), ControlFlow::WaitUntil(now + ms(40)), "{d:?}");
        }
        for (i, soonest) in Deadline::ALL.into_iter().enumerate() {
            let mut s = Schedule::new();
            for (j, d) in Deadline::ALL.into_iter().enumerate() {
                s.set(d, Some(now + ms(if i == j { 5 } else { 100 + j as u64 })));
            }
            assert_eq!(control_flow(&s, now), ControlFlow::WaitUntil(now + ms(5)), "{soonest:?}");
        }
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "at or before")]
    fn a_deadline_not_after_the_wake_is_a_bug() {
        let now = Instant::now();
        let mut s = Schedule::new();
        s.set(Deadline::Countdown, Some(now));
        let _ = control_flow(&s, now);
    }

    #[test]
    fn due_deadlines_are_taken_and_disarmed_and_later_ones_stay() {
        let now = Instant::now();
        let mut s = Schedule::new();
        s.set(Deadline::ClipboardRetry, Some(now));
        s.set(Deadline::WindowFrame(WindowKind::Toast), Some(now + ms(1)));
        s.set(Deadline::Countdown, Some(now - ms(3)));
        assert_eq!(s.take_due(now), [Deadline::ClipboardRetry, Deadline::Countdown]);
        assert!(s.take_due(now).is_empty());
        assert_eq!(s.earliest(), Some(now + ms(1)));
    }

    #[test]
    fn a_step_after_now_lands_on_the_origins_grid() {
        let t0 = Instant::now();
        assert_eq!(step_after(t0, ms(500), t0), t0 + ms(500));
        assert_eq!(step_after(t0, ms(500), t0 + ms(499)), t0 + ms(500));
        assert_eq!(step_after(t0, ms(500), t0 + ms(500)), t0 + ms(1000));
        assert_eq!(step_after(t0 + ms(10), ms(500), t0), t0 + ms(10), "an origin still ahead");
    }

    #[test]
    fn a_retry_waits_its_first_delay_then_doubles_to_its_cap_and_starts_over_after_a_success() {
        let t = Instant::now();
        let mut r = Retry::new(ms(20), ms(60_000));
        assert!(r.at_rest());
        let mut waits = Vec::new();
        for _ in 0..15 {
            r.failed(t);
            waits.push(r.at.unwrap() - t);
        }
        assert_eq!(waits[..4], [ms(20), ms(40), ms(80), ms(160)]);
        assert_eq!(*waits.last().unwrap(), ms(60_000));
        assert!(!r.take_due(t + ms(59_999)));
        assert!(r.take_due(t + ms(60_000)));
        assert_eq!(r.at, None);
        r.succeeded();
        assert!(r.at_rest());
        r.failed(t);
        assert_eq!(r.at, Some(t + ms(20)));
    }

    #[test]
    fn a_countdown_steps_once_a_second_and_goes_at_its_end() {
        let t0 = Instant::now();
        let mut c = Countdown::start(CountdownKind::Capture, Duration::from_secs(3), t0);
        assert_eq!((c.steps, c.next), (3, t0 + ms(1000)));
        assert!(!c.step(t0 + ms(999)));
        assert!(!c.step(t0 + ms(1000)));
        assert_eq!((c.steps, c.next), (2, t0 + ms(2000)));
        assert!(!c.step(t0 + ms(2000)));
        assert!(c.step(t0 + ms(3000)));
        // A loop that woke late counts every second that went meanwhile.
        let mut late = Countdown::start(CountdownKind::Capture, Duration::from_secs(5), t0);
        assert!(!late.step(t0 + ms(3500)));
        assert_eq!((late.steps, late.next), (2, t0 + ms(4000)));
    }

    #[test]
    fn a_recording_count_holds_on_one_and_a_moved_go_never_counts_back_up() {
        let t0 = Instant::now();
        let mut c = Countdown::start(CountdownKind::Recording, Duration::from_secs(3), t0);
        assert_eq!((c.shown(), c.due()), (3, Some(t0 + ms(1000))));
        assert!(c.step(t0 + ms(3000)));
        assert_eq!((c.shown(), c.due()), (1, None), "held on 1, no more wakes");
        // a fallback at 1 s: 1.5 s to its go, from "2"
        let mut c = Countdown::start(CountdownKind::Recording, Duration::from_secs(3), t0);
        c.step(t0 + ms(1000));
        c.rearm(ms(1500), t0 + ms(1000));
        assert_eq!((c.shown(), c.next), (2, t0 + ms(1500)));
        assert!(!c.step(t0 + ms(1500)));
        assert_eq!((c.shown(), c.next), (1, t0 + ms(2500)));
        assert!(c.step(t0 + ms(2500)));
        // a later go holds the number where it is
        let mut c = Countdown::start(CountdownKind::Recording, Duration::from_secs(3), t0);
        c.step(t0 + ms(2000));
        c.rearm(ms(1500), t0 + ms(2000));
        assert_eq!((c.shown(), c.next), (1, t0 + ms(3500)));
        // and one over already shows 1 until its go
        let mut c = Countdown::start(CountdownKind::Recording, Duration::from_secs(3), t0);
        c.step(t0 + ms(3000));
        c.rearm(ms(1500), t0 + ms(3000));
        assert_eq!((c.shown(), c.due()), (1, Some(t0 + ms(4500))));
    }
}
