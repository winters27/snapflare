#![allow(clippy::disallowed_methods, clippy::disallowed_types, clippy::disallowed_macros,
         reason = "TESTS: an integration test, never part of the app")]
//! The child modes, run as real children of the built `snapflare` image.
//! `SNAPFLARE_TEST_FAKE` makes each mode answer without showing or opening
//! anything (debug builds only), so no dialog ever reaches the screen and
//! the app itself never starts. A release build has no fakes, so these tests
//! are left out of `cargo test --release`: there they opened real dialogs and
//! waited for a click.
#![cfg(all(windows, debug_assertions))]

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Once};
use std::time::{Duration, Instant};

use image::RgbaImage;
use snapflare_core::read::WordBox;
use snapflare_core::record::seam::{JobHandle, JobId, SpawnError, WorkKind};
use snapflare_platform::child_api::{AppJob, KillSlot};
use snapflare_platform::jobs::{DialogAnswer, DialogAsk};
use snapflare_platform::wake::{start_named, Body, Spawn, WorkerToken};
use snapflare_workers::{dialog, read};

/// The helpers a job body starts, each on its own thread.
struct Direct;

impl Spawn for Direct {
    fn spawn(&self, _t: &WorkerToken, _kind: WorkKind, body: Body, on_end: Body) -> Result<JobHandle, SpawnError> {
        let ended = Arc::new(AtomicBool::new(false));
        let done = ended.clone();
        start_named("work-test", Body::new(move |t| {
            body.run(t);
            done.store(true, Ordering::Release);
            on_end.run(t);
        })).map_err(|e| SpawnError::Os(e.to_string()))?;
        Ok(JobHandle::new(JobId(0), ended, Box::new(|| {})))
    }
}

static DIRECT: Direct = Direct;

/// The image every child starts, with the fakes on.
fn setup() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        std::env::set_var("SNAPFLARE_TEST_FAKE", "1");
        snapflare_workers::children::install(PathBuf::from(env!("CARGO_BIN_EXE_snapflare")), AppJob::new().ok());
        snapflare_workers::helpers::install(&DIRECT);
    });
}

/// `f` run on a worker thread, as a job body runs.
fn on_worker<T: Send + 'static>(f: impl FnOnce(&WorkerToken) -> T + Send + 'static) -> T {
    let (tx, rx) = mpsc::channel();
    start_named("work-test", Body::new(move |t| { let _ = tx.send(f(t)); })).unwrap();
    rx.recv_timeout(Duration::from_secs(60)).expect("the job answers")
}

#[test]
fn a_scroll_probe_session_asks_one_child_and_ends_it() {
    setup();
    let waker = snapflare_platform::wake::Waker::new();
    let (answer, answers) = snapflare_platform::wake::waking_channel(&waker);
    let (asks, asked) = snapflare_platform::jobs::scroll_asks();
    let (done, ended) = mpsc::channel();
    let job = snapflare_platform::jobs::ScrollProbeJob { asks: asked, answer };
    start_named("work-scrprobe", Body::new(move |t| {
        snapflare_workers::scroll_parts::probe(t, job);
        let _ = done.send(());
    })).unwrap();
    let next = || {
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            if let Ok(a) = answers.try_recv() { return a; }
            assert!(Instant::now() < end, "no answer");
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    // No window: no part, from the child, twice.
    asks.send((0, (10, 10))).unwrap();
    assert_eq!(next(), ((0, (10, 10)), None));
    asks.send((0, (20, 20))).unwrap();
    assert_eq!(next(), ((0, (20, 20)), None));
    drop(asks);
    ended.recv_timeout(Duration::from_secs(5)).expect("the session's end ends the job");
}

/// The `--scroll-parts` child reads the window's parts in the screen's own
/// pixels, as the app asks and answers in them: per-monitor DPI aware, read
/// from outside the running child. Unaware, it worked in a 150 % screen's
/// logical pixels and SCROLL followed the wrong part (Brandon 2026-11-29).
#[test]
fn the_scroll_parts_child_works_in_the_screens_own_pixels() {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::UI::HiDpi::{GetProcessDpiAwareness, PROCESS_PER_MONITOR_DPI_AWARE};
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_snapflare"))
        .arg("--scroll-parts")
        .env("SNAPFLARE_TEST_FAKE", "1")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("the child starts");
    let handle = HANDLE(child.as_raw_handle());
    // It decides as it starts, before it reads a question: wait for that.
    let end = Instant::now() + Duration::from_secs(10);
    let aware = loop {
        // SAFETY: `handle` is the running child's, owned by `child`.
        let now = unsafe { GetProcessDpiAwareness(Some(handle)) };
        if now == Ok(PROCESS_PER_MONITOR_DPI_AWARE) || Instant::now() >= end { break now; }
        std::thread::sleep(Duration::from_millis(50));
    };
    // Its stdin closed, it ends.
    drop(child.stdin.take());
    let _ = child.wait();
    assert_eq!(aware, Ok(PROCESS_PER_MONITOR_DPI_AWARE), "the scroll parts child is not per-monitor DPI aware");
}

#[test]
fn an_ocr_child_that_does_not_answer_is_killed_at_its_bound() {
    setup();
    let session: &'static read::OcrSession = Box::leak(Box::new(read::OcrSession::new(Duration::from_millis(300))));
    // A picture one pixel wide is one the fake child never answers.
    let words = |width: u32| on_worker(move |t| session.words(t, RgbaImage::new(width, 4)));
    let fake = vec![WordBox { text: "fake".into(), rect: (1.0, 2.0, 3.0, 4.0), line: 0 }];
    assert_eq!(words(4), Ok(fake.clone()), "the child answers");
    assert_eq!(words(4), Ok(fake.clone()), "the same child reads again");
    let pid = session.pid().expect("the session keeps its child");
    let started = Instant::now();
    assert_eq!(words(1), Err(read::STOPPED.into()));
    assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
    assert!(gone_within(pid, Duration::from_secs(5)), "killed at the bound");
    // A fresh child after the first stop; after a second, reading stops for the session.
    assert_eq!(words(1), Err(read::STOPPED.into()));
    assert_eq!(words(4), Err(read::STOPPED_TWICE.into()));
    session.end();
    assert_eq!(session.pid(), None);
    assert_eq!(words(4), Ok(fake), "the next session reads again");
    let last = session.pid().unwrap();
    session.end();
    assert!(gone_within(last, Duration::from_secs(5)), "the end ends the child");
    let text = on_worker(|t| read::read_text_in_child(t, RgbaImage::new(4, 4), Duration::from_secs(10)));
    assert_eq!(text, Ok("fake text".to_owned()), "TEXT mode's own child");
}

/// Whether process `pid` still runs.
fn running(pid: u32) -> bool {
    let out = std::process::Command::new("tasklist").args(["/FI", &format!("PID eq {pid}"), "/NH"]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).contains(&pid.to_string())
}

fn gone_within(pid: u32, bound: Duration) -> bool {
    let end = Instant::now() + bound;
    while Instant::now() < end {
        if !running(pid) { return true; }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

#[test]
fn a_shell_open_child_ends_itself_at_its_bound() {
    setup();
    let shell_open = |target: &str, bound_ms: u64| {
        let arg = format!(r#"{{"verb":"open","target":"{target}","bound_ms":{bound_ms}}}"#);
        let started = Instant::now();
        let status = std::process::Command::new(env!("CARGO_BIN_EXE_snapflare")).args(["--shell-open", &arg])
            .stdin(std::process::Stdio::null()).status().unwrap();
        (status.code(), started.elapsed())
    };
    let (code, took) = shell_open("fake:hang", 300);
    assert_eq!(code, Some(3), "timed out");
    assert!(took < Duration::from_secs(10), "{took:?}");
    assert_eq!(shell_open("fake:ok", 30_000).0, Some(0));
    assert_eq!(snapflare_workers::launch::open("fake:ok"), Ok(()), "the Launch side reads the exit code");
}

#[test]
fn a_toast_link_starts_the_toast_action_child() {
    use snapflare_workers::toast_action::{link, ToastAction};
    setup();
    let code = |arg: &str| {
        std::process::Command::new(env!("CARGO_BIN_EXE_snapflare")).args(["--toast-action", arg])
            .stdin(std::process::Stdio::null()).status().unwrap().code()
    };
    let gif = std::path::Path::new(r"C:\Users\me\Videos\2026-11-28 10-03-20.gif");
    assert_eq!(code(&link(ToastAction::Show, gif)), Some(0), "a click on the toast");
    assert_eq!(code(&link(ToastAction::Open, gif)), Some(0), "its Open button");
    assert_eq!(code(&link(ToastAction::Open, std::path::Path::new(r"C:\Users\me\Downloads\setup.exe"))), Some(2),
               "Open never starts a program");
    assert_eq!(code("snapflare:delete?C%3A%5Cx.png"), Some(2));
}

#[test]
fn a_file_dialog_request_round_trips_through_the_child() {
    setup();
    let start = std::env::temp_dir();
    let save = DialogAsk::Save { title: "shot.png".into(), start: start.clone(), file_name: "shot.png".into(), filters: vec![] };
    let mut pid = None;
    let answer = dialog::ask(&save, &KillSlot::new(), |p| pid = Some(p));
    assert_eq!(answer, DialogAnswer::Picked(vec![start.join("shot.png")]));
    assert!(pid.is_some(), "Spawned came first");
    let message = DialogAsk::Message { title: "Snapflare test".into(), body: "two\nlines".into(), error: true };
    assert_eq!(dialog::ask(&message, &KillSlot::new(), |_| {}), DialogAnswer::Button("ok".into()));
}

#[test]
fn a_dialog_child_that_exits_with_no_answer_is_a_crash() {
    setup();
    let ask = DialogAsk::Folder { title: "fake:exit".into(), start: std::env::temp_dir() };
    assert_eq!(dialog::ask(&ask, &KillSlot::new(), |_| {}), DialogAnswer::Failed(dialog::CLOSED.into()));
}

#[test]
fn cancel_kills_the_dialog_child() {
    setup();
    let slot = KillSlot::new();
    let (tx, pids) = mpsc::channel();
    let killer = slot.clone();
    let ask = DialogAsk::Open { title: "fake:hang".into(), start: std::env::temp_dir(), filters: vec![] };
    let asked = std::thread::spawn(move || dialog::ask(&ask, &slot, |p| { let _ = tx.send(p); }));
    let pid = pids.recv_timeout(Duration::from_secs(20)).expect("the child started");
    std::thread::sleep(Duration::from_millis(300));
    assert!(running(pid), "the dialog is up");
    killer.kill_all();
    assert_eq!(asked.join().unwrap(), DialogAnswer::Cancelled);
    assert!(gone_within(pid, Duration::from_secs(5)), "the child was killed");
}
