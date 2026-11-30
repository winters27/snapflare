//! Scrolling capture's engine: you scroll the page, at your own pace and
//! either way, and it stitches what passes through the area (`stitch`).
//!
//! It runs on its own thread, grabbing the area every few milliseconds; a
//! grab that changed is matched to the last one and its new rows added. It
//! scrolls nothing itself (Brandon 2026-11-20: scrolling for you jumped the
//! page and stopped as soon as the mouse moved). A scroll too fast to line
//! up is skipped, and the indicator says to scroll back a little; the next
//! grab that lines up with the last one goes on from there.
//!
//! Enter or a click finishes it, Esc cancels it. They are caught before the
//! page gets them, so Enter can't send a chat message and the click doesn't
//! press anything (`input`, on a `ScrollKeys` helper). The capture key
//! pressed again also finishes it, through the job's stop flag.
//!
//! Windows only for now; elsewhere SCROLL isn't offered.

use std::time::{Duration, Instant};

use image::RgbaImage;
use snapflare_platform::child_api::CancelFlag;
use snapflare_platform::jobs::{ScrollEnd as End, ScrollEvent as Event, ScrollJob};
use snapflare_platform::wake::WorkerToken;

use crate::stitch::{Stitcher, Step};

/// A stitched picture stops growing past this many pixels.
pub const CAP_PIXELS: u64 = 32_000_000;

/// How often the area is grabbed.
const EVERY: Duration = Duration::from_millis(15);

/// Changed grabs in a row that don't line up before the indicator says it
/// lost its place (one alone is a hover or a blink).
const LOST_AFTER: u32 = 3;

/// The `Scroll` job: follows the page until it is finished, saying how it
/// goes, and ends with the picture and why it ended.
pub fn run(t: &WorkerToken, job: ScrollJob) {
    let say = |ev| { let _ = job.events.send(ev); };
    let (img, end) = follow(t, job.area, &job.stop, &say);
    say(Event::Done { img, end });
}

/// Follow the page until it is finished; the picture and why it ended.
fn follow(t: &WorkerToken, area: (i32, i32, i32, i32), stop: &CancelFlag, say: &dyn Fn(Event)) -> (RgbaImage, End) {
    let (x, y, w, h) = area;
    let grab = || crate::capture::capture_area(x, y, w as u32, h as u32);
    let mut trail = Trail::start(area);
    let keys = input::watch(t);
    // The capture screen has just closed: let the page repaint.
    std::thread::sleep(Duration::from_millis(150));
    let first = match grab() {
        Ok(f) => f,
        Err(e) => {
            trail.last(format_args!("end: the first grab failed: {e}"));
            return (RgbaImage::new(1, 1), End::Failed(e.to_string()));
        }
    };
    trail.line(format_args!("first grab {} x {}", first.width(), first.height()));
    let mut prev = first.clone();
    let mut s = Stitcher::new(first);
    let mut follow = Follow::default();
    // Once finishing: until when it waits for a last whole picture (a page
    // that never stops moving keeps what it has).
    let mut finishing: Option<Instant> = None;
    let end = loop {
        if let Some(input::Said::Cancel) = keys.said() { break End::Cancelled; }
        let finish = matches!(keys.said(), Some(input::Said::Finish)) || stop.is_cancelled();
        if finish {
            let until = *finishing.get_or_insert_with(|| Instant::now() + Duration::from_millis(500));
            if Instant::now() >= until { break End::Done; }
        }
        std::thread::sleep(EVERY);
        let next = match grab() {
            Ok(n) => n,
            Err(e) => break End::Failed(e.to_string()),
        };
        if next == prev {
            if finish { break End::Done; }
            continue;
        }
        // Only a whole picture: a window can be grabbed halfway through
        // painting what it scrolled into view (Notepad stitched a ghosted
        // line that way, 2026-11-20). Two grabs in a row the same are done.
        trail.changed += 1;
        match grab() {
            Ok(again) if again == next => {}
            Ok(_) => { trail.painting += 1; continue; }
            Err(e) => break End::Failed(e.to_string()),
        }
        prev = next.clone();
        let step = s.push(next);
        trail.line(format_args!("{step:?}, {} rows", s.height()));
        // Finishing: the page has stopped; this last whole picture is in.
        if finish { break End::Done; }
        if let Some(lost) = follow.after(step) {
            trail.line(if lost { "lost its place" } else { "found its place again" });
            say(Event::Lost(lost));
        }
        if let Step::Moved(_) = step {
            say(Event::Progress(s.height()));
            if s.height() as u64 * w as u64 >= CAP_PIXELS { break End::Cap; }
        }
    };
    let (changed, painting) = (trail.changed, trail.painting);
    trail.last(format_args!("end: {end:?}, {} rows; {changed} changed grabs, {painting} still painting", s.height()));
    // A click that finished it: its release is caught too before the
    // watcher stops.
    keys.let_go();
    (s.finish(), end)
}

/// The capture's trail in `snapflare-scroll.log` in the temp folder, the
/// last capture only, for a capture that went wrong where no one saw its
/// log (Explorer drops a release build's stderr): the area, each changed
/// grab's step (how far the page moved, or that nothing lined up) with the
/// height so far, losing and finding its place, and why it ended. Written
/// from the job's own thread; a file that can't be written leaves no trail.
struct Trail {
    out: Option<std::io::BufWriter<std::fs::File>>,
    started: Instant,
    lines: u32,
    /// Grabs that changed, and of those, grabs caught mid-paint.
    changed: u32,
    painting: u32,
}

impl Trail {
    /// So a long capture's trail stays small.
    const MOST_LINES: u32 = 5000;

    fn start(area: (i32, i32, i32, i32)) -> Trail {
        Trail::start_at(&std::env::temp_dir().join("snapflare-scroll.log"), area, &crate::capture::monitor_named_at(area))
    }

    fn start_at(path: &std::path::Path, area: (i32, i32, i32, i32), screen: &str) -> Trail {
        let out = std::fs::File::create(path).ok().map(std::io::BufWriter::new);
        let mut trail = Trail { out, started: Instant::now(), lines: 0, changed: 0, painting: 0 };
        trail.line(format_args!("scrolling capture of {area:?} (x, y, w, h in desktop pixels), on {screen}"));
        trail
    }

    /// One step's line, until [`Self::MOST_LINES`].
    fn line(&mut self, text: impl std::fmt::Display) {
        if self.lines >= Self::MOST_LINES { return; }
        self.lines += 1;
        self.write(text);
        if self.lines == Self::MOST_LINES { self.write("(the steps stop here)"); }
    }

    /// The end's line, written however long the trail grew.
    fn last(&mut self, text: impl std::fmt::Display) { self.write(text); }

    /// Written through to the file at once, so a capture that hangs or is
    /// killed still leaves its trail so far.
    fn write(&mut self, text: impl std::fmt::Display) {
        use std::io::Write as _;
        let Some(out) = self.out.as_mut() else { return };
        let _ = writeln!(out, "{:>7} ms  {text}", self.started.elapsed().as_millis()).and_then(|()| out.flush());
    }
}

/// Whether the stitch has lost its place: [`LOST_AFTER`] changed grabs in a
/// row that didn't line up, until one does.
#[derive(Default)]
struct Follow {
    misses: u32,
    lost: bool,
}

impl Follow {
    /// After a changed grab: `Some` when lost turns on or off.
    fn after(&mut self, step: Step) -> Option<bool> {
        match step {
            Step::Moved(_) | Step::Same => {
                self.misses = 0;
                if self.lost { self.lost = false; return Some(false); }
            }
            Step::NoMatch => {
                self.misses += 1;
                if !self.lost && self.misses >= LOST_AFTER { self.lost = true; return Some(true); }
            }
        }
        None
    }
}

/// Enter, Esc and the left button while a capture runs, caught before any
/// window gets them (low-level hooks on a `ScrollKeys` helper of their own,
/// which pumps messages so the mouse never waits on the grabbing).
#[cfg(windows)]
mod input {
    use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
    use std::time::{Duration, Instant};

    use snapflare_core::record::seam::WorkKind;
    use snapflare_platform::wake::{Body, WorkerToken};
    use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_RETURN};
    use windows::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, GetMessageW, PostThreadMessageW, SetWindowsHookExW, UnhookWindowsHookEx, KBDLLHOOKSTRUCT,
        MSG, WH_KEYBOARD_LL, WH_MOUSE_LL, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_QUIT,
        WM_SYSKEYDOWN, WM_SYSKEYUP,
    };

    pub enum Said { Finish, Cancel }

    const NOTHING: u8 = 0;
    const FINISH: u8 = 1;
    const CANCEL: u8 = 2;
    /// What was pressed (one capture runs at a time).
    static SAID: AtomicU8 = AtomicU8::new(NOTHING);
    /// A press was caught: its release is caught too.
    static BUTTON_HELD: AtomicBool = AtomicBool::new(false);

    pub struct Watch { thread: u32 }

    pub fn watch(t: &WorkerToken) -> Watch {
        SAID.store(NOTHING, Ordering::Relaxed);
        BUTTON_HELD.store(false, Ordering::Relaxed);
        let (tx, rx) = std::sync::mpsc::channel();
        let hooks = Body::new(move |_| unsafe {
            let mouse = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook), None, 0);
            let keys = SetWindowsHookExW(WH_KEYBOARD_LL, Some(key_hook), None, 0);
            let _ = tx.send(GetCurrentThreadId());
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).0 > 0 {}
            if let Ok(h) = mouse { let _ = UnhookWindowsHookEx(h); }
            if let Ok(h) = keys { let _ = UnhookWindowsHookEx(h); }
        });
        let kind = WorkKind::ScrollKeys(crate::helpers::parent_id());
        // Its own kind, so it never waits behind the scroll that waits on it.
        let started = crate::helpers::spawn().spawn(t, kind, hooks, Body::new(|_| {})).is_ok();
        let thread = if started { rx.recv_timeout(Duration::from_secs(2)).unwrap_or(0) } else { 0 };
        Watch { thread }
    }

    impl Watch {
        pub fn said(&self) -> Option<Said> {
            match SAID.load(Ordering::Relaxed) {
                FINISH => Some(Said::Finish),
                CANCEL => Some(Said::Cancel),
                _ => None,
            }
        }

        /// Wait (briefly) for a caught press to be released.
        pub fn let_go(&self) {
            let until = Instant::now() + Duration::from_millis(600);
            while BUTTON_HELD.load(Ordering::Relaxed) && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }

    impl Drop for Watch {
        fn drop(&mut self) {
            if self.thread != 0 { unsafe { let _ = PostThreadMessageW(self.thread, WM_QUIT, WPARAM(0), LPARAM(0)); } }
        }
    }

    /// A panic stops here and the click goes on to the next hook: an unwind
    /// through `extern "system"` would abort the process.
    unsafe extern "system" fn mouse_hook(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
        let ours = std::panic::catch_unwind(|| {
            if code >= 0 {
                match w.0 as u32 {
                    WM_LBUTTONDOWN => {
                        let _ = SAID.compare_exchange(NOTHING, FINISH, Ordering::Relaxed, Ordering::Relaxed);
                        BUTTON_HELD.store(true, Ordering::Relaxed);
                        return true;
                    }
                    WM_LBUTTONUP if BUTTON_HELD.swap(false, Ordering::Relaxed) => return true,
                    _ => {}
                }
            }
            false
        });
        if matches!(ours, Ok(true)) { return LRESULT(1); }
        unsafe { CallNextHookEx(None, code, w, l) }
    }

    /// As `mouse_hook`, for a key.
    unsafe extern "system" fn key_hook(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
        let ours = std::panic::catch_unwind(|| {
            if code >= 0 {
                let vk = unsafe { (*(l.0 as *const KBDLLHOOKSTRUCT)).vkCode };
                let down = matches!(w.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
                let up = matches!(w.0 as u32, WM_KEYUP | WM_SYSKEYUP);
                let said = if vk == VK_RETURN.0 as u32 { FINISH } else if vk == VK_ESCAPE.0 as u32 { CANCEL } else { NOTHING };
                if said != NOTHING && (down || up) {
                    if down { let _ = SAID.compare_exchange(NOTHING, said, Ordering::Relaxed, Ordering::Relaxed); }
                    return true;
                }
            }
            false
        });
        if matches!(ours, Ok(true)) { return LRESULT(1); }
        unsafe { CallNextHookEx(None, code, w, l) }
    }
}

#[cfg(not(windows))]
mod input {
    use snapflare_platform::wake::WorkerToken;

    #[allow(dead_code)]
    pub enum Said { Finish, Cancel }
    pub struct Watch;
    pub fn watch(_t: &WorkerToken) -> Watch { Watch }
    impl Watch {
        pub fn said(&self) -> Option<Said> { None }
        pub fn let_go(&self) {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_trail_says_where_it_looked_what_each_step_did_and_stops_growing() {
        let dir = std::env::temp_dir().join(format!("sf-trail-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("snapflare-scroll.log");
        {
            let mut trail = Trail::start_at(&path, (-1800, 40, 900, 600), "the screen at (-1800, 0) of 1800 x 2880");
            trail.line(format_args!("{:?}, {} rows", Step::Moved(42), 642));
            trail.line(format_args!("{:?}, {} rows", Step::NoMatch, 642));
            for _ in 0..Trail::MOST_LINES + 50 { trail.line("again"); }
            trail.last("end: Done");
            // Written through at once: readable before the trail is dropped.
            let so_far = std::fs::read_to_string(&path).unwrap();
            assert!(so_far.trim_end().ends_with("end: Done"), "the end line is on disk");
        }
        let text = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(text.lines().next().unwrap().contains("(-1800, 40, 900, 600)"), "{}", &text[..200]);
        assert!(text.contains("Moved(42), 642 rows") && text.contains("NoMatch, 642 rows"));
        // The steps capped, with a line saying so, and the end still written.
        assert_eq!(text.lines().count() as u32, Trail::MOST_LINES + 2);
        assert!(text.contains("(the steps stop here)"));
    }

    #[test]
    fn it_says_it_lost_its_place_only_after_a_few_misses_and_found_it_again() {
        let mut f = Follow::default();
        assert_eq!(f.after(Step::NoMatch), None, "one miss is a hover or a blink");
        assert_eq!(f.after(Step::Moved(40)), None);
        for _ in 1..LOST_AFTER { assert_eq!(f.after(Step::NoMatch), None); }
        assert_eq!(f.after(Step::NoMatch), Some(true), "lost");
        assert_eq!(f.after(Step::NoMatch), None, "said once");
        assert_eq!(f.after(Step::Moved(30)), Some(false), "lined up again");
    }

    #[test]
    fn ends_that_need_a_notice_say_why() {
        assert_eq!(End::Done.notice(900), None);
        assert_eq!(End::Cancelled.notice(900), None);
        assert!(End::Cap.notice(31_000).unwrap().contains("31000 px"));
        assert!(End::Failed("x".into()).notice(0).unwrap().contains("x"));
    }
}
