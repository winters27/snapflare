//! The close's crash hook, for tests only. Each step the close reaches on
//! this thread is traced with its role; a test sets the step count of the
//! run at which the run is cut (the step is traced, then the run ends with a
//! [`Crash`] panic before the step does anything, as a crash would), and may
//! act before every step (a seam, as the fake volumes use to know the step
//! in hand). The placement steps M's `place_staged` runs reach this hook
//! too once [`bridge_place_steps`] is called, so one count runs across the
//! close and its placements.

use std::cell::RefCell;

use snapflare_core::run::PlaceStep;

use super::{Role, Step};
use crate::files::fail as place_fail;

/// The panic a cut raises, so a test tells it from a real failure.
#[derive(Debug)]
pub struct Crash(pub Step);

/// One traced step and what it acted on.
pub type Traced = (Step, Option<Role>);

/// A test's action before each step.
type Seam = Box<dyn FnMut(Step)>;
/// Which role a placement step acts on, which M's crash point does not say.
type PlaceRole = Box<dyn FnMut(PlaceStep) -> Option<Role>>;

/// A crash that strikes at a step whatever the plan: once for each piece,
/// or its first `n` times.
#[derive(Clone, Copy, Debug)]
pub enum Poison {
    PerPiece(Step),
    Times(Step, u8),
}

#[derive(Default)]
struct Hook {
    trace: Vec<Traced>,
    count: usize,
    cut: Option<usize>,
    seam: Option<Seam>,
    place_role: Option<PlaceRole>,
    poison: Option<Poison>,
    /// The piece in hand, and the pieces a per-piece poison struck.
    piece: Option<(String, usize)>,
    struck: Vec<(String, usize)>,
    times: u8,
}

/// Crashes at `poison`'s step from now on, across runs, until `reset`.
pub fn poison(poison: Poison) { HOOK.with(|h| h.borrow_mut().poison = Some(poison)); }

/// The piece the close has in hand.
pub fn piece(id: &str, cur: usize) { HOOK.with(|h| h.borrow_mut().piece = Some((id.to_owned(), cur))); }

fn poisoned(h: &mut Hook, step: Step) -> bool {
    match h.poison {
        Some(Poison::PerPiece(at)) if at == step => {
            let Some(key) = h.piece.clone() else { return false };
            if h.struck.contains(&key) { return false; }
            h.struck.push(key);
            true
        }
        Some(Poison::Times(at, n)) if at == step && h.times < n => {
            h.times += 1;
            true
        }
        _ => false,
    }
}

thread_local! {
    static HOOK: RefCell<Hook> = RefCell::new(Hook::default());
}

/// Called before each step of the close: traces it, runs the seam, and
/// ends the run with a `Crash` panic when this is the run's cut step.
pub fn before(step: Step, role: Option<Role>) {
    let seam = HOOK.with(|h| {
        let mut h = h.borrow_mut();
        h.trace.push((step, role));
        h.seam.take()
    });
    if let Some(mut seam) = seam {
        seam(step);
        HOOK.with(|h| h.borrow_mut().seam = Some(seam));
    }
    let cut = HOOK.with(|h| {
        let mut h = h.borrow_mut();
        if h.cut == Some(h.count) {
            h.cut = None;
            return true;
        }
        if poisoned(&mut h, step) {
            h.cut = None;
            return true;
        }
        h.count += 1;
        false
    });
    if cut { std::panic::panic_any(Crash(step)); }
}

/// Clears this thread's trace, count, cut, seam and placement bridge.
pub fn reset() {
    HOOK.with(|h| *h.borrow_mut() = Hook::default());
    place_fail::reset();
}

/// Starts the count of a new run: `cut` is the step count (from 0) at which
/// the run is cut, `None` for a run that goes to its end. The trace goes on
/// across runs. Puts the placement bridge back, which a cut inside a
/// placement took with it.
pub fn start_run(cut: Option<usize>) {
    let bridged = HOOK.with(|h| {
        let mut h = h.borrow_mut();
        h.count = 0;
        h.cut = cut;
        h.place_role.is_some()
    });
    if bridged { install_place_seam(); }
}

/// The steps this run took so far, the cut step not among them.
pub fn steps() -> usize { HOOK.with(|h| h.borrow().count) }

/// The steps traced since the last `reset` or `take_trace`.
pub fn take_trace() -> Vec<Traced> { HOOK.with(|h| std::mem::take(&mut h.borrow_mut().trace)) }

/// Runs `seam` before every step from now on.
pub fn seam(seam: impl FnMut(Step) + 'static) { HOOK.with(|h| h.borrow_mut().seam = Some(Box::new(seam))); }

/// Routes each placement step M's `place_staged` reaches into this hook, its
/// role chosen by `role`, so it is traced, counted and may be cut like any
/// other step. A Windows build's placement never reaches a step `Step` does
/// not have.
pub fn bridge_place_steps(role: impl FnMut(PlaceStep) -> Option<Role> + 'static) {
    HOOK.with(|h| h.borrow_mut().place_role = Some(Box::new(role)));
    install_place_seam();
}

fn install_place_seam() {
    place_fail::seam(|place| {
        let Some(step) = Step::of_place(place) else { return };
        let role = HOOK.with(|h| {
            let mut role_of = h.borrow_mut().place_role.take();
            let role = role_of.as_mut().and_then(|f| f(place));
            h.borrow_mut().place_role = role_of;
            role
        });
        before(step, role);
    });
}

#[cfg(test)]
mod tests {
    use std::panic::{catch_unwind, AssertUnwindSafe};

    use super::*;

    fn run(steps: &[Step]) {
        for s in steps { before(*s, None); }
    }

    #[test]
    fn a_cut_traces_its_step_and_ends_the_run_before_it() {
        reset();
        start_run(Some(2));
        let ended = catch_unwind(AssertUnwindSafe(|| run(&[Step::CountAttempt, Step::ScanParts, Step::PieceStart,
            Step::CreatePart])));
        let crash = ended.expect_err("cut").downcast::<Crash>().expect("a Crash");
        assert_eq!(crash.0, Step::PieceStart);
        assert_eq!(steps(), 2);
        start_run(None);
        run(&[Step::ClaimJournal]);
        assert_eq!(steps(), 1);
        let names: Vec<&str> = take_trace().iter().map(|(s, _)| s.name()).collect();
        assert_eq!(names, ["CountAttempt", "ScanParts", "PieceStart", "ClaimJournal"]);
        reset();
    }

    #[test]
    fn the_seam_sees_every_step_before_the_cut() {
        reset();
        let seen = std::rc::Rc::new(RefCell::new(Vec::new()));
        let log = seen.clone();
        seam(move |s| log.borrow_mut().push(s));
        start_run(Some(1));
        let ended = catch_unwind(AssertUnwindSafe(|| run(&[Step::RecordNamed, Step::DeleteTarget, Step::CreateTarget])));
        assert!(ended.is_err());
        assert_eq!(*seen.borrow(), [Step::RecordNamed, Step::DeleteTarget]);
        reset();
    }

    #[test]
    fn placement_steps_reach_the_hook_with_their_role() {
        reset();
        bridge_place_steps(|p| (p == PlaceStep::CreateTarget).then_some(Role::Place));
        start_run(Some(1));
        crate::files::fail_point(PlaceStep::RecordNamed);
        let ended = catch_unwind(AssertUnwindSafe(|| crate::files::fail_point(PlaceStep::CreateTarget)));
        assert_eq!(ended.expect_err("cut").downcast::<Crash>().expect("a Crash").0, Step::CreateTarget);
        start_run(None);
        crate::files::fail_point(PlaceStep::CopyData);
        assert_eq!(take_trace(), [(Step::RecordNamed, None), (Step::CreateTarget, Some(Role::Place)),
            (Step::CopyData, None)]);
        reset();
    }
}
