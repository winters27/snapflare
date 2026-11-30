//! Opt-in: a real start timed step by step, from the press to the first
//! frame, the way the app starts one: the session's own driver over real
//! sound pumps (`--audio-pump`, from the built `snapflare` image beside the
//! test binary's folder), our FFmpeg (`SNAPFLARE_TEST_FFMPEG`, else the
//! build's copy), ddagrab on the primary monitor with `h264_mf`, Sound Both,
//! no countdown. It stops about 1 s after the first frame, prints each step
//! with its time and where the sound and the picture start in the work
//! file, and removes its folder.

use std::cell::RefCell;
use std::ffi::OsString;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use chrono::Local;
use snapflare_core::file_name::NameFacts;
use snapflare_core::record::args::{EncodeFacts, Profile, ScanArgs};
use snapflare_core::record::contract::{EncoderKind, PumpReport, SessionCmd, SessionEvent, Sound, Source};
use snapflare_core::record::probe::{Rung, CPU};
use snapflare_core::record::seam::SessionId;
use snapflare_core::record::session::{PumpFail, SessionInput};
use snapflare_core::record::timeline::Scan;
use snapflare_core::settings::{AppSettings, RecordArea, RecordFormat};
use snapflare_platform::child_api::{AppJob, VerifiedFfmpeg};
use snapflare_platform::jobs::{SessionJob, WriteFolder};
use snapflare_platform::wake::{waking_channel, Waker};

use super::session_kids::{Kids, RealKids};
use crate::rec_session::work::{record, SessionEnv};

/// The real children, each call and each piece of news they bring marked
/// with its time from the press.
struct Timed {
    kids: RealKids,
    t0: Instant,
    marks: Vec<(Duration, String)>,
    /// The session's command channel: Stop goes 1 s after the first frame.
    stop: mpsc::Sender<SessionCmd>,
    first_frame: Option<Instant>,
    stopped: bool,
    /// How long it records after its first frame.
    run_for: Duration,
    /// When FFmpeg's repeated and dropped counts were last marked.
    tallied: Option<Instant>,
    /// Each progress block's repeated plus dropped frames, with its time
    /// from the first frame.
    repeats: Vec<(Duration, u64)>,
}

impl Timed {
    fn mark(&mut self, what: impl Into<String>) { self.marks.push((self.t0.elapsed(), what.into())); }
}

impl Kids for Timed {
    fn launch_pump(&mut self, source: Source) -> Result<(), PumpFail> {
        self.mark(format!("pump {source:?}: start"));
        let got = self.kids.launch_pump(source);
        self.mark(format!("pump {source:?}: launched {:?}", got.is_ok()));
        got
    }
    fn await_pump(&mut self, source: Source) -> Result<(), PumpFail> {
        let got = self.kids.await_pump(source);
        self.mark(format!("pump {source:?}: opened {:?}", got.is_ok()));
        got
    }
    fn start_part(&mut self, source: Source, part: u32, attempt: u8, base_ns: i64) -> Result<String, PumpFail> {
        self.mark(format!("pump {source:?}: part asked"));
        let got = self.kids.start_part(source, part, attempt, base_ns);
        self.mark(format!("pump {source:?}: pipe ready {:?}", got.is_ok()));
        got
    }
    fn spawn(&mut self, args: &[OsString]) -> Result<(), String> {
        let line: Vec<String> = args.iter().map(|a| a.to_string_lossy().into_owned()).collect();
        self.mark(format!("ffmpeg: spawn {}", line.join(" ")));
        let got = self.kids.spawn(args);
        self.mark(format!("ffmpeg: spawned {:?}", got.is_ok()));
        got
    }
    fn ask_to_finish(&mut self) { self.kids.ask_to_finish() }
    fn kill(&mut self) { self.kids.kill() }
    fn end_parts(&mut self) { self.kids.end_parts() }
    fn kill_pump(&mut self, source: Source) { self.kids.kill_pump(source) }
    fn end_input(&mut self, source: Source, disconnect: bool) { self.kids.end_input(source, disconnect) }
    fn keep_pumps(&mut self, keep: &[Source]) { self.kids.keep_pumps(keep) }
    fn poll(&mut self) -> Vec<SessionInput> {
        let got = self.kids.poll();
        for input in &got {
            match input {
                SessionInput::Line(l) if !l.starts_with("frame=") && !l.starts_with("size=") =>
                    self.mark(format!("ffmpeg says: {l}")),
                SessionInput::Progress { frame, .. } if *frame >= 1 && self.first_frame.is_none() => {
                    self.first_frame = Some(Instant::now());
                    self.mark(format!("ffmpeg: first frame (frame={frame})"));
                }
                SessionInput::Progress { frame, dup, drop } if self.tallied.is_none_or(|t| t.elapsed() >= Duration::from_secs(1)) => {
                    self.tallied = Some(Instant::now());
                    self.mark(format!("ffmpeg: frame={frame} dup={dup} drop={drop}"));
                }
                SessionInput::Pump { report: PumpReport::Tick { .. }, .. } => {}
                SessionInput::Pump { source, report } => self.mark(format!("pump {source:?}: {report:?}")),
                SessionInput::Exited => self.mark("ffmpeg: exited"),
                _ => {}
            }
            if let (SessionInput::Progress { dup, drop, .. }, Some(first)) = (input, self.first_frame) {
                self.repeats.push((first.elapsed(), dup + drop));
            }
        }
        if !self.stopped && self.first_frame.is_some_and(|t| t.elapsed() >= self.run_for) {
            self.stopped = true;
            self.mark("stop");
            let _ = self.stop.send(SessionCmd::Stop);
        }
        got
    }
    fn stop_all(&mut self) { self.kids.stop_all() }
    fn kill_all(&mut self) { self.kids.kill_all() }
    fn displays(&mut self) -> snapflare_core::record::capture::DisplayMap {
        self.mark("displays: read");
        let map = self.kids.displays();
        self.mark("displays: done");
        map
    }
}

/// This process's open handles.
fn handles() -> u32 {
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};
    let mut n = 0;
    // SAFETY: the pseudo handle needs no closing.
    unsafe { let _ = GetProcessHandleCount(GetCurrentProcess(), &mut n); }
    n
}

/// Seconds of `t` on `num/den`.
fn secs(t: i64, num: i64, den: i64) -> f64 { t as f64 * num as f64 / den as f64 }

#[test]
#[ignore = "records about 2 s of this PC's primary monitor, microphone and system sound with the local FFmpeg"]
fn a_real_start_is_timed_from_the_press_to_the_first_frame() {
    let (marks, _) = timed_recording(Sound::Both, Duration::from_secs(1), true);
    assert!(marks.iter().any(|(_, w)| w.contains("[Screen, Mic, PcSound] dropped []")), "both sounds recorded");
}

/// How many more repeated or dropped frames a recording with sound may
/// have than one without, over the 5 s after its first second: a busy PC
/// varies by about this much from run to run, while the sound holding the
/// picture back adds about 10 a second (half fixed: 107 in 10 s against 9;
/// before both fixes: 527 of 583 frames).
const SOUND_MARGIN: u64 = 25;

/// Repeated plus dropped frames from 1 s after the first frame to the end:
/// the first second is the start's, with or without sound.
fn late_repeats(repeats: &[(Duration, u64)]) -> u64 {
    let at_one = repeats.iter().take_while(|(t, _)| *t <= Duration::from_secs(1)).last().map_or(0, |r| r.1);
    repeats.last().map_or(0, |r| r.1).saturating_sub(at_one)
}

/// Six seconds with no sound, then six with each sound: after the first
/// second, each sound repeats or drops about as few frames as no sound
/// (FFmpeg's `dup_frames` and `drop_frames`; a soak's overload notice
/// can't tell, as it fires only above about 15 a second). Prints each
/// count and whether the notice came.
#[test]
#[ignore = "records about 30 s of this PC's primary monitor, microphone and system sound with the local FFmpeg"]
fn sound_adds_no_repeated_frames() {
    let late = |sound: Sound| {
        let (marks, repeats) = timed_recording(sound, Duration::from_secs(6), false);
        let overloaded = marks.iter().any(|(_, w)| w.contains("Overloaded"));
        let n = late_repeats(&repeats);
        println!("{sound:?}: {n} repeated or dropped after the first second; overload notice {overloaded}");
        n
    };
    let none = late(Sound::None);
    for sound in [Sound::Pc, Sound::Mic, Sound::Both] {
        let n = late(sound);
        assert!(n <= none + SOUND_MARGIN, "{sound:?}: {n} repeated or dropped against {none} with no sound");
    }
}

#[test]
fn the_first_second_of_repeats_is_left_out() {
    let s = Duration::from_millis;
    assert_eq!(late_repeats(&[(s(0), 3), (s(900), 5), (s(1900), 6), (s(5900), 9)]), 4);
    assert_eq!(late_repeats(&[]), 0);
    assert_eq!(late_repeats(&[(s(1500), 2), (s(3000), 7)]), 7, "no block in the first second");
}

/// Three short recordings with the PC's sound, the soak's: after the first
/// (which loads what a recording needs), each leaves this process's handle
/// count where it was (before the Cloud Files fix: 203, 204, 205).
#[test]
#[ignore = "records about 9 s of this PC's primary monitor and system sound with the local FFmpeg"]
fn recordings_leave_no_handle_behind() {
    let mut after = Vec::new();
    for _ in 0..3 {
        timed_recording(Sound::Pc, Duration::from_secs(1), false);
        std::thread::sleep(Duration::from_millis(500));
        after.push(handles());
    }
    println!("handles after each recording: {after:?}");
    assert_eq!(after[1], after[2], "{after:?}");
}

/// Each step of a recording with its time from the press.
type Marks = Vec<(Duration, String)>;

/// A real recording of `sound` that stops `run_for` after its first frame:
/// prints every step with its time and (with `scan_part`) where the picture and
/// each sound start in the work file, and answers the marks and each progress
/// block's repeated plus dropped frames from the first frame.
fn timed_recording(sound: Sound, run_for: Duration, scan_part: bool) -> (Marks, Vec<(Duration, u64)>) {
    let ffmpeg = super::lists::ffmpeg().expect("an FFmpeg to record with");
    let exe = std::env::current_exe().unwrap();
    let image = exe.parent().and_then(|d| d.parent()).unwrap().join("snapflare.exe");
    assert!(image.is_file(), "{} (build the snapflare binary first)", image.display());
    crate::children::install(image, AppJob::new().ok());
    let dir = std::env::temp_dir().join(format!("sf-start-timing-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let state = crate::state::at(&dir.join("state")).unwrap();

    let mut profile = Profile::from_settings(&AppSettings::default(), EncoderKind::H264Mf, EncodeFacts::default());
    (profile.area, profile.fps, profile.format, profile.tracks) = (RecordArea::Monitor, 60, RecordFormat::Mp4, false);
    let (updates, _rx) = waking_channel(&Waker::new());
    let job = SessionJob {
        session: SessionId(1), profile, ladder: vec![Rung { kind: EncoderKind::H264Mf, proven: EncodeFacts::default() }, CPU],
        probe: None, folder: WriteFolder { setting: dir.to_string_lossy().into_owned(), fallback: dir.join("never") },
        pattern: "timing".into(), facts: NameFacts::at(Local::now(), 0, 0), sound,
        route: snapflare_core::record::contract::StartRoute::Hotkey, area: None, at: Some((0, 0)), gif: false,
        settle: Duration::ZERO, countdown: None, mic: None, updates,
    };
    let (stop, cmds) = mpsc::channel();
    let t0 = Instant::now();
    let events = RefCell::new(Vec::new());
    let mut kids = Timed { kids: RealKids::new(VerifiedFfmpeg::checked(ffmpeg.clone()), None), t0, marks: Vec::new(),
                           stop, first_frame: None, stopped: false, run_for, tallied: None, repeats: Vec::new() };
    let env = SessionEnv { state: &state, run: snapflare_core::run::RunToken::from_raw(0x71), probe: None };
    let answer = record(&mut kids, &job, &dir, &env, &cmds, &|e: SessionEvent| {
        let what = match &e {
            SessionEvent::Started { capture, encoder, sources, dropped, silent_head, late_by, .. } =>
                format!("Started {capture:?} {encoder:?} {sources:?} dropped {dropped:?} silent head {silent_head:?} late {late_by:?}"),
            other => format!("{other:?}"),
        };
        events.borrow_mut().push((t0.elapsed(), format!("event: {what}")));
    });
    drop(kids.kids);
    let repeats = kids.repeats;
    let mut marks = kids.marks;
    marks.extend(events.into_inner());
    marks.sort_by_key(|(t, _)| *t);
    for (t, what) in &marks {
        println!("{:>6} ms  {what}", t.as_millis());
    }
    let first = marks.iter().find(|(_, w)| w.starts_with("ffmpeg: first frame")).map(|(t, _)| *t);
    println!("press to first frame: {:?}", first.map(|t| t.as_millis()));
    assert!(matches!(answer, SessionEvent::Ended { .. }), "{answer:?}");

    // Where the picture and each sound start in the part, on its base.
    if scan_part {
        let work = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path())
            .find(|p| p.to_string_lossy().ends_with("-part.mkv")).expect("the work file");
        let out = Command::new(&ffmpeg).args(ScanArgs::build(&work)).stdin(Stdio::null()).stderr(Stdio::null()).output().unwrap();
        let scan = Scan::read(&String::from_utf8_lossy(&out.stdout)).unwrap();
        if let (Some(tb), Some(v)) = (scan.video_tb, scan.video.first()) {
            println!("video: {} frames from {:.3} s", scan.video.len(), secs(v.pts, tb.num, tb.den));
        }
        for (n, s) in &scan.sound {
            println!("sound {n}: from {:.3} s to {:.3} s", secs(s.first_pts, s.tb.num, s.tb.den), secs(s.end, s.tb.num, s.tb.den));
        }
    }
    // (the state folder's handle refuses its deletion while it is open)
    drop(state);
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(first.is_some(), "no first frame");
    (marks, repeats)
}
