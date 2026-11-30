//! What holds memory, and how each holder lets it go.
//!
//! Every holder is a [`Resource`]. Two trims exist:
//! - [`Trim::Hidden`], at once when a window is minimized: the window drops
//!   its sprites, base layers, scratch buffers and drawing surface, all
//!   made again at its next draw.
//! - [`Trim::Background`], once the app has settled with nothing on screen
//!   that draws through the process caches ([`background`]): the glyph
//!   caches and the editor's sprite caches are emptied with their storage.
//!
//! Window holders implement [`Resource`] on the window's own state. The
//! process holders are [`process`]'s fixed list; their trims only try their
//! locks, and one that finds a worker holding its lock answers
//! [`Trimmed::Busy`] and stays pending until it is freed ([`Trims`]).
//!
//! Holders that are never trimmed, each small or needed whole:
//! - recent thumbnails: their PNG bytes only, about 50 KB for ten, read
//!   again at the next menu open; the decoded copies go with the menu;
//! - the clipboard: our picture is handed back by the `Copy` worker's
//!   release once another app replaces it;
//! - the window icon: one shared icon handle, its pixels built in;
//! - the log ring (64 KB) and the update state the loop keeps, each small.

use std::rc::Rc;
use std::time::{Duration, Instant};

use winit::window::Window;

use crate::schedule::Retry;

pub(crate) trait Resource {
    fn name(&self) -> &'static str;
    /// The bytes held now, read without taking any lock.
    fn bytes(&self) -> usize;
    fn trim(&mut self, level: Trim) -> Trimmed;
}

/// How much to let go, the higher the more.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Trim {
    Hidden,
    Background,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Trimmed {
    /// Done: the bytes really released.
    Freed(usize),
    /// A worker holds the owner's lock: try again later.
    Busy,
}

/// The holders every window draws through, shared by the whole process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ProcessOwner {
    /// The annotation text's glyphs (`snapflare_core::text`), shared by the
    /// editor and the video burn.
    AnnotationGlyphs,
    /// The UI text's glyphs and hinting instances (`text::ui`).
    UiGlyphs,
    /// The editor's sprites, kept on the loop thread between editors.
    EditorSprites,
}

/// The process holders, a fixed list.
pub(crate) fn process() -> [ProcessOwner; 3] {
    [ProcessOwner::AnnotationGlyphs, ProcessOwner::UiGlyphs, ProcessOwner::EditorSprites]
}

/// Everything put in the process caches since start: a change means there
/// is something new to trim.
pub(crate) fn process_inserts() -> u64 {
    snapflare_core::text::cache_inserts() + snapflare_core::text::ui::raster_count() + crate::editor::sprite_cache_inserts()
}

impl Resource for ProcessOwner {
    fn name(&self) -> &'static str {
        match self {
            ProcessOwner::AnnotationGlyphs => "annotation glyphs",
            ProcessOwner::UiGlyphs => "UI glyphs",
            ProcessOwner::EditorSprites => "editor sprites",
        }
    }

    fn bytes(&self) -> usize {
        match self {
            ProcessOwner::AnnotationGlyphs => snapflare_core::text::cache_bytes(),
            ProcessOwner::UiGlyphs => snapflare_core::text::ui::cache_bytes(),
            ProcessOwner::EditorSprites => crate::editor::sprite_cache_bytes(),
        }
    }

    fn trim(&mut self, level: Trim) -> Trimmed {
        // Nothing of theirs belongs to one window.
        if level == Trim::Hidden { return Trimmed::Freed(0); }
        let freed = match self {
            ProcessOwner::AnnotationGlyphs => snapflare_core::text::trim(),
            ProcessOwner::UiGlyphs => snapflare_core::text::ui::trim(),
            ProcessOwner::EditorSprites => Some(crate::editor::empty_sprite_caches()),
        };
        freed.map_or(Trimmed::Busy, Trimmed::Freed)
    }
}

/// How long Background must hold before its trim runs, so quick captures
/// one after another do not trim between each.
pub(crate) const BACKGROUND_SETTLE: Duration = Duration::from_secs(2);

/// What is on screen, one entry per open window, for [`background`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shown {
    /// A window that draws through the process caches; a minimized one
    /// counts as hidden.
    Drawing { minimized: bool },
    /// A window hidden while its own dialog is up (the editor under its
    /// Save As): it comes back, so it counts as shown.
    ForItsDialog,
    /// A pin or the recording indicator: never counted, so a pin left up
    /// all day does not keep the caches.
    Pin,
    /// The toast.
    Toast,
}

/// Whether the app is in Background: no window shown that draws through
/// the process caches, no toast, and no job that draws through or fills
/// them (`worker_holds`).
pub(crate) fn background(shown: &[Shown], worker_holds: bool) -> bool {
    !worker_holds && shown.iter().all(|s| match s {
        Shown::Drawing { minimized } => *minimized,
        Shown::ForItsDialog | Shown::Toast => false,
        Shown::Pin => true,
    })
}

/// When the trims run: the Background edge and its settle, and the trims a
/// busy owner keeps pending.
pub(crate) struct Trims {
    /// Each process owner's trim still to do, by its place in the list.
    pending: Vec<Option<Trim>>,
    /// While any trim is pending: 100 ms, doubling to 5 s.
    pub(crate) retry: Retry,
    /// Background held at the last look.
    background: bool,
    /// When a Background that holds that long is trimmed.
    pub(crate) settle: Option<Instant>,
    /// Something was put in a cache since the last trim.
    trimmable: bool,
    /// The cache inserts as last seen.
    inserts_seen: u64,
}

impl Trims {
    pub(crate) fn new() -> Trims {
        Trims {
            pending: Vec::new(),
            retry: Retry::new(Duration::from_millis(100), Duration::from_secs(5)),
            // At start nothing is cached yet, so the first look is no edge.
            background: true,
            settle: None,
            trimmable: false,
            inserts_seen: 0,
        }
    }

    /// The wake's look: whether Background holds now, and the caches'
    /// insert count. Turning true arms the settle; turning false disarms it
    /// and drops a pending Background trim (an editor opened meanwhile).
    pub(crate) fn observe(&mut self, background: bool, inserts: u64, now: Instant) {
        if inserts != self.inserts_seen {
            self.inserts_seen = inserts;
            self.trimmable = true;
        }
        if background && !self.background { self.settle = Some(now + BACKGROUND_SETTLE); }
        if !background {
            self.settle = None;
            for p in self.pending.iter_mut().filter(|p| **p == Some(Trim::Background)) { *p = None; }
            if self.pending.iter().all(Option::is_none) { self.retry.succeeded(); }
        }
        self.background = background;
    }

    /// The deadlines' work, whenever the loop wakes: the settle when its
    /// time came, then every pending trim (at each drain, and at its retry
    /// time while it stays busy).
    pub(crate) fn run_due(&mut self, owners: &mut [&mut dyn Resource], inserts_now: impl FnOnce() -> u64, now: Instant) {
        if self.settle.is_some_and(|t| t <= now) {
            self.settle = None;
            if self.background && self.trimmable {
                self.trimmable = false;
                self.pending.resize(owners.len(), None);
                for p in self.pending.iter_mut() { *p = (*p).max(Some(Trim::Background)); }
            }
        }
        let retry_due = self.retry.take_due(now);
        if self.pending.iter().all(Option::is_none) { return; }
        let mut busy = false;
        for (p, owner) in self.pending.iter_mut().zip(owners.iter_mut()) {
            let Some(level) = *p else { continue };
            match owner.trim(level) {
                Trimmed::Freed(n) => {
                    *p = None;
                    snapflare_core::log!("snapflare: {} let go of {n} bytes; {} kept", owner.name(), owner.bytes());
                }
                Trimmed::Busy => busy = true,
            }
        }
        // What the trims let go is not new.
        self.inserts_seen = inserts_now();
        if !busy { return self.retry.succeeded(); }
        if retry_due || self.retry.at.is_none() { self.retry.failed(now); }
    }
}

/// A window's softbuffer surface, let go while the window is minimized and
/// made again at its next draw.
pub(crate) struct WindowSurface {
    window: Rc<Window>,
    // Kept for as long as a surface may be made through it.
    context: softbuffer::Context<Rc<Window>>,
    surface: Option<softbuffer::Surface<Rc<Window>, Rc<Window>>>,
}

impl WindowSurface {
    pub(crate) fn new(window: &Rc<Window>) -> Result<WindowSurface, softbuffer::SoftBufferError> {
        let context = softbuffer::Context::new(window.clone())?;
        let surface = softbuffer::Surface::new(&context, window.clone())?;
        Ok(WindowSurface { window: window.clone(), context, surface: Some(surface) })
    }

    /// The surface, made again if it was let go.
    pub(crate) fn get(&mut self) -> Result<&mut softbuffer::Surface<Rc<Window>, Rc<Window>>, softbuffer::SoftBufferError> {
        if self.surface.is_none() { self.surface = Some(softbuffer::Surface::new(&self.context, self.window.clone())?); }
        Ok(self.surface.as_mut().expect("just made"))
    }

    /// What its buffer holds: the window's pixels while the surface lives.
    pub(crate) fn bytes(&self) -> usize {
        let size = self.window.inner_size();
        self.surface.as_ref().map_or(0, |_| size.width as usize * size.height as usize * 4)
    }

    /// Lets the surface go; the bytes it held.
    pub(crate) fn free(&mut self) -> usize {
        let held = self.bytes();
        self.surface = None;
        held
    }
}

/// Whether `event` is a window being minimized: Windows reports that as a
/// resize to 0 x 0.
pub(crate) fn minimizes(event: &winit::event::WindowEvent) -> bool {
    matches!(event, winit::event::WindowEvent::Resized(s) if s.width == 0 || s.height == 0)
}

/// A buffer a window can make again: let go by [`Kept::free`] (never just
/// cleared, so no copy can assume its old length) and made at the next
/// [`Kept::get`].
pub(crate) struct Kept<T>(Option<T>);

impl<T> Kept<T> {
    pub(crate) fn new(value: T) -> Kept<T> { Kept(Some(value)) }

    pub(crate) fn get(&mut self, make: impl FnOnce() -> T) -> &mut T { self.0.get_or_insert_with(make) }

    pub(crate) fn is_kept(&self) -> bool { self.0.is_some() }

    pub(crate) fn free(&mut self) -> Option<T> { self.0.take() }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An owner whose lock a worker may hold.
    struct Fake { busy: std::cell::Cell<u32>, trims: Vec<Trim> }

    impl Resource for Fake {
        fn name(&self) -> &'static str { "fake" }
        fn bytes(&self) -> usize { 0 }
        fn trim(&mut self, level: Trim) -> Trimmed {
            self.trims.push(level);
            match self.busy.get() {
                0 => Trimmed::Freed(10),
                n => { self.busy.set(n - 1); Trimmed::Busy }
            }
        }
    }

    fn fake(busy: u32) -> Fake { Fake { busy: std::cell::Cell::new(busy), trims: Vec::new() } }

    fn ms(n: u64) -> Duration { Duration::from_millis(n) }

    #[test]
    fn the_background_rules() {
        use Shown::*;
        assert!(background(&[], false), "nothing open");
        assert!(!background(&[], true), "a job that fills the caches holds it");
        assert!(background(&[Pin, Pin], false), "pins and the recording indicator never count");
        assert!(!background(&[Drawing { minimized: false }], false));
        assert!(background(&[Drawing { minimized: true }, Pin], false), "a minimized window counts as hidden");
        assert!(!background(&[ForItsDialog], false), "the editor under its Save As counts as shown");
        assert!(!background(&[Toast], false));
    }

    #[test]
    fn a_busy_trim_stays_pending_and_is_retried_by_its_deadline_until_freed() {
        let t0 = Instant::now();
        let mut trims = Trims::new();
        let (mut a, mut b) = (fake(0), fake(2));
        trims.observe(false, 1, t0);
        trims.observe(true, 1, t0);
        assert_eq!(trims.settle, Some(t0 + BACKGROUND_SETTLE));
        let at = t0 + BACKGROUND_SETTLE;
        trims.run_due(&mut [&mut a, &mut b], || 1, at);
        assert_eq!((a.trims.len(), b.trims.len()), (1, 1));
        assert_eq!(trims.retry.at, Some(at + ms(100)), "busy: armed");
        // A drain before the retry time tries again, keeping the time.
        trims.run_due(&mut [&mut a, &mut b], || 1, at + ms(50));
        assert_eq!((a.trims.len(), b.trims.len()), (1, 2), "the freed owner is not trimmed again");
        assert_eq!(trims.retry.at, Some(at + ms(100)));
        // At the retry time it is freed, and nothing more is armed.
        trims.run_due(&mut [&mut a, &mut b], || 1, at + ms(100));
        assert_eq!(b.trims, [Trim::Background; 3]);
        assert_eq!(trims.retry.at, None);
        trims.run_due(&mut [&mut a, &mut b], || 1, at + ms(500));
        assert_eq!(b.trims.len(), 3);
    }

    #[test]
    fn a_pending_background_trim_is_dropped_when_background_ends() {
        let t0 = Instant::now();
        let mut trims = Trims::new();
        let mut owner = fake(u32::MAX);
        trims.observe(false, 1, t0);
        trims.observe(true, 1, t0);
        trims.run_due(&mut [&mut owner], || 1, t0 + BACKGROUND_SETTLE);
        assert_eq!(owner.trims.len(), 1);
        assert!(trims.retry.at.is_some());
        // An editor opens meanwhile.
        trims.observe(false, 1, t0 + ms(2100));
        trims.run_due(&mut [&mut owner], || 1, t0 + ms(5000));
        assert_eq!(owner.trims.len(), 1, "dropped, not retried");
        assert_eq!(trims.retry.at, None);
    }

    /// A folder looked at every 2 s for a minute after one capture: the
    /// probes never turn Background off, so it is trimmed once.
    #[test]
    fn a_minute_of_folder_probes_after_one_capture_trims_once() {
        let t0 = Instant::now();
        let mut trims = Trims::new();
        let mut owner = fake(0);
        // The capture's editor is open, then closed.
        trims.observe(false, 40, t0);
        trims.observe(true, 40, t0 + ms(500));
        let mut now = t0 + ms(500);
        while now < t0 + Duration::from_secs(60) {
            now += ms(100);
            // Each probe is a wake; its job never holds Background.
            let shown_now = background(&[], false);
            trims.observe(shown_now, 40, now);
            trims.run_due(&mut [&mut owner], || 40, now);
        }
        assert_eq!(owner.trims, [Trim::Background]);
        // Captures inside the settle give one trim too.
        let mut trims = Trims::new();
        let mut owner = fake(0);
        for i in 0..3 {
            let at = t0 + ms(1000 * i);
            trims.observe(false, 50 + i, at);
            trims.observe(true, 50 + i, at + ms(400));
            trims.run_due(&mut [&mut owner], || 50 + i, at + ms(400));
        }
        trims.run_due(&mut [&mut owner], || 52, t0 + ms(2400) + BACKGROUND_SETTLE);
        assert_eq!(owner.trims.len(), 1);
        // With nothing new in the caches, Background again trims nothing.
        trims.observe(false, 52, t0 + ms(9000));
        trims.observe(true, 52, t0 + ms(9100));
        trims.run_due(&mut [&mut owner], || 52, t0 + ms(9100) + BACKGROUND_SETTLE);
        assert_eq!(owner.trims.len(), 1);
    }

    #[test]
    fn a_minimize_is_a_resize_to_nothing() {
        use winit::dpi::PhysicalSize;
        use winit::event::WindowEvent;
        assert!(minimizes(&WindowEvent::Resized(PhysicalSize::new(0, 0))));
        assert!(!minimizes(&WindowEvent::Resized(PhysicalSize::new(960, 700))));
        assert!(!minimizes(&WindowEvent::RedrawRequested));
    }

    /// Welcome's base layer, let go at a minimize, is made again the same.
    #[test]
    fn a_freed_buffer_is_made_again_the_same_at_the_next_draw() {
        let mut base = Kept::new(crate::firstrun_form::base_layer(1.0));
        let first = base.get(Vec::new).clone();
        assert!(base.free().is_some_and(|b| b.len() == first.len()));
        assert!(!base.is_kept());
        assert_eq!(*base.get(|| crate::firstrun_form::base_layer(1.0)), first);
    }
}
