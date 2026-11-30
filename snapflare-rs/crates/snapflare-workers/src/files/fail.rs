//! Crash points before each placement step, for tests only: the steps a
//! thread's placement runs are traced, a test may cut the run at the n-th
//! time a step is reached (as a crash or a power cut would), and a test may
//! act at a step (a seam that alters a file before it is read back).

use std::cell::RefCell;

use snapflare_core::run::PlaceStep;

/// The panic a cut raises, so a test tells it from a real failure.
#[derive(Debug)]
pub struct Cut(pub PlaceStep);

/// A test's action at a step, run before the step.
type Seam = Box<dyn FnMut(PlaceStep)>;

#[derive(Default)]
struct Points {
    trace: Vec<PlaceStep>,
    cut: Option<(PlaceStep, usize)>,
    seam: Option<Seam>,
}

thread_local! {
    static POINTS: RefCell<Points> = RefCell::new(Points::default());
}

/// Called before each placement step: traces it, runs the seam, and ends
/// the run with a `Cut` panic at the cut chosen.
pub fn fail_point(step: PlaceStep) {
    let seam = POINTS.with(|p| {
        let mut p = p.borrow_mut();
        p.trace.push(step);
        p.seam.take()
    });
    if let Some(mut seam) = seam {
        seam(step);
        POINTS.with(|p| p.borrow_mut().seam = Some(seam));
    }
    let cut = POINTS.with(|p| {
        let mut p = p.borrow_mut();
        match p.cut {
            Some((at, 0)) if at == step => { p.cut = None; true }
            Some((at, n)) if at == step => { p.cut = Some((at, n - 1)); false }
            _ => false,
        }
    });
    if cut { std::panic::panic_any(Cut(step)); }
}

/// Clears this thread's trace, cut and seam.
pub fn reset() { POINTS.with(|p| *p.borrow_mut() = Points::default()); }

/// The steps this thread ran since the last `reset` or `take_trace`.
pub fn take_trace() -> Vec<PlaceStep> { POINTS.with(|p| std::mem::take(&mut p.borrow_mut().trace)) }

/// Cuts the run the `nth` time (from 0) `step` is reached.
pub fn cut_at(step: PlaceStep, nth: usize) { POINTS.with(|p| p.borrow_mut().cut = Some((step, nth))); }

/// Runs `seam` before every step from now on.
pub fn seam(seam: impl FnMut(PlaceStep) + 'static) { POINTS.with(|p| p.borrow_mut().seam = Some(Box::new(seam))); }
