#![cfg(test)]
//! The session's tests: on Windows through fake children and a temp state
//! folder, elsewhere through a fake recorder.

use super::*;
use snapflare_core::file_name::NameFacts;
use snapflare_core::record::contract::{FinishJob, Sound, StartRoute};
use snapflare_core::record::seam::SessionId;
use snapflare_platform::jobs::WriteFolder;
use snapflare_platform::wake::{waking_channel, WakingReceiver, Waker};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use chrono::Local;

fn job(dir: &Path, gif: bool, sound: Sound, updates: WakingSender<RecUpdate>) -> SessionJob {
    let mut profile = snapflare_core::record::args::Profile::from_settings(
        &snapflare_core::settings::AppSettings::default(), snapflare_core::record::contract::EncoderKind::Libx264,
        Default::default());
    if gif { profile.format = snapflare_core::settings::RecordFormat::Gif; }
    SessionJob {
        session: SessionId(7),
        profile,
        ladder: vec![snapflare_core::record::probe::CPU],
        probe: None,
        folder: WriteFolder { setting: dir.to_string_lossy().into_owned(), fallback: dir.join("never") },
        pattern: "clip".into(),
        facts: NameFacts::at(Local::now(), 0, 0), sound, route: StartRoute::TrayScreen, area: None, at: None, gif,
        settle: Duration::ZERO, countdown: None, mic: None, updates,
    }
}

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("sf-session-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The next update, waiting up to 5 s.
fn next(rx: &WakingReceiver<RecUpdate>) -> RecUpdate {
    let end = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok(u) = rx.try_recv() { return u; }
        assert!(std::time::Instant::now() < end, "no update");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Updates until the session's last word, which is the last.
fn until_end(rx: &WakingReceiver<RecUpdate>) -> Vec<SessionEvent> {
    let mut seen = Vec::new();
    loop {
        let e = next(rx).event;
        let last = e.is_terminal();
        seen.push(e);
        if last { return seen; }
    }
}

#[test]
fn no_ffmpeg_fails_with_its_own_words() {
    let dir = scratch("noffmpeg");
    let (tx, rx) = waking_channel(&Waker::new());
    drive(Err(FfmpegFault::Missing), job(&dir, false, Sound::None, tx), None);
    let _ = next(&rx);
    match next(&rx).event {
        SessionEvent::Failed { why: FailWhy::NoFfmpeg { fault: FfmpegFault::Missing }, last_words } => {
            assert_eq!(last_words, [snapflare_core::record::contract::words_v::V_FFMPEG_MISSING]);
        }
        other => panic!("expected Failed, got {other:?}"),
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_recordings_folder_missing_at_its_start_falls_back_and_one_that_came_up_is_used() {
    let dir = scratch("atwrite");
    let (configured, fallback) = (dir.join("share"), dir.join("videos"));
    let (tx, _rx) = waking_channel(&Waker::new());
    let mut j = job(&dir, false, Sound::None, tx);
    j.folder = WriteFolder { setting: configured.to_string_lossy().into_owned(), fallback: fallback.clone() };
    assert_eq!(crate::probe::at_write(&j.folder), fallback);
    std::fs::create_dir_all(&configured).unwrap();
    assert_eq!(crate::probe::at_write(&j.folder), configured);
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(windows)]
mod windows {
    use super::*;
    use crate::record::session_kids::Kids;
    use snapflare_core::record::capture::{Adapter, DisplayMap, Output, Rect};
    use snapflare_core::record::contract::{DropReason, Source};
    use snapflare_core::record::session::PumpFail;
    use snapflare_core::record::session::SessionInput;
    use std::ffi::OsString;

    /// What a fake FFmpeg does once spawned.
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Ff {
        /// Records until `q`, then exits.
        Records,
        /// Records, then dies by itself.
        Dies,
    }

    /// Children that write `bytes` into the work file when FFmpeg starts,
    /// and keep a log of what they were asked.
    struct FakeKids {
        ff: Ff,
        bytes: &'static [u8],
        mic: Result<(), PumpFail>,
        asked: Arc<Mutex<Vec<String>>>,
        running: bool,
        to_say: Vec<SessionInput>,
        /// The monitors it describes (none: gdigrab), and the identity lines
        /// a ddagrab FFmpeg prints.
        map: DisplayMap,
        identity: Vec<&'static str>,
    }

    impl FakeKids {
        fn new(ff: Ff, asked: &Arc<Mutex<Vec<String>>>) -> FakeKids {
            FakeKids { ff, bytes: b"moov", mic: Ok(()), asked: asked.clone(), running: false, to_say: Vec::new(),
                       map: DisplayMap::default(), identity: Vec::new() }
        }
        fn note(&self, what: impl Into<String>) { self.asked.lock().unwrap().push(what.into()); }
    }

    impl Kids for FakeKids {
        fn launch_pump(&mut self, source: Source) -> Result<(), PumpFail> {
            self.note(format!("pump {source:?}"));
            if source == Source::Mic { self.mic } else { Ok(()) }
        }
        fn start_part(&mut self, source: Source, _: u32, _: u8, _: i64) -> Result<String, PumpFail> {
            Ok(format!(r"\\.\pipe\snapflare-rec-{source:?}"))
        }
        fn spawn(&mut self, args: &[OsString]) -> Result<(), String> {
            use std::io::Write as _;
            let dda = args.iter().any(|a| a == "-init_hw_device");
            self.note(if dda { "start ddagrab" } else { "start" });
            // FFmpeg writes into the journaled work file, its last argument
            let work = PathBuf::from(args.last().unwrap());
            std::fs::OpenOptions::new().write(true).open(&work).unwrap().write_all(self.bytes).unwrap();
            self.running = true;
            self.to_say = if dda {
                self.identity.iter().map(|l| SessionInput::Line((*l).into())).collect()
            } else {
                vec![SessionInput::Line("Input #0, gdigrab".into())]
            };
            self.to_say.push(SessionInput::Progress { frame: 1, dup: 0, drop: 0 });
            if self.ff == Ff::Dies { self.to_say.push(SessionInput::Exited); }
            Ok(())
        }
        fn ask_to_finish(&mut self) {
            self.note("q");
            if self.running { self.to_say.push(SessionInput::Exited); }
        }
        fn kill(&mut self) {
            if self.running { self.note("kill"); }
            self.running = false;
            self.to_say.retain(|i| *i != SessionInput::Exited);
        }
        fn end_parts(&mut self) { self.note("end parts"); }
        fn kill_pump(&mut self, source: Source) { self.note(format!("kill pump {source:?}")); }
        fn end_input(&mut self, _: Source, _: bool) {}
        fn keep_pumps(&mut self, _: &[Source]) {}
        fn poll(&mut self) -> Vec<SessionInput> {
            let said = std::mem::take(&mut self.to_say);
            if said.contains(&SessionInput::Exited) { self.running = false; }
            said
        }
        fn stop_all(&mut self) { self.note("stop all"); }
        fn kill_all(&mut self) { self.note("kill all"); }
        fn displays(&mut self) -> DisplayMap { self.map.clone() }
    }

    /// One 1920 x 1080 monitor on one card.
    fn one_monitor() -> DisplayMap {
        DisplayMap {
            adapters: vec![Adapter { vendor: 0x10de, device: 0x2208, subsys: 1, revision: 1 }],
            outputs: vec![Output { adapter: 0, index: 0, device: r"\\.\DISPLAY1".into(),
                                   desktop: Rect { left: 0, top: 0, width: 1920, height: 1080 }, ..Output::default() }],
        }
    }

    const GOOD_LINES: [&str; 3] = ["[AVHWDeviceContext @ 1] Using device 10de:2208 (NVIDIA GeForce RTX 3080 Ti).",
                                   "[Parsed_ddagrab_0 @ 2] Opened dxgi output 0 with dimensions 1920x1080",
                                   "[Parsed_crop_3 @ 3] w:1920 h:1080 sar:1/1 -> w:1920 h:1080 sar:1/1"];

    #[test]
    fn a_monitor_records_with_ddagrab_once_ffmpeg_names_it() {
        let dir = scratch("dda");
        let asked = Arc::new(Mutex::new(Vec::new()));
        let mut kids = FakeKids::new(Ff::Records, &asked);
        (kids.map, kids.identity) = (one_monitor(), GOOD_LINES.to_vec());
        let (handle, link, rx) = session(&dir, false, Sound::None, kids, 0xaf);
        let started = loop {
            if let SessionEvent::Started { capture, .. } = next(&rx).event { break capture; }
        };
        assert_eq!(started, snapflare_core::record::contract::CaptureKind::Ddagrab);
        assert!(link.send(SessionCmd::Stop));
        assert!(matches!(until_end(&rx).last(), Some(SessionEvent::Ended { .. })));
        handle.join().unwrap();
        assert_eq!(asked.lock().unwrap()[0], "start ddagrab");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_hdr_monitor_reaches_the_loop_through_the_probe_cache_before_started() {
        use snapflare_core::record::contract::ProbeResult;
        let dir = scratch("hdr");
        let asked = Arc::new(Mutex::new(Vec::new()));
        let mut kids = FakeKids::new(Ff::Records, &asked);
        let mut map = one_monitor();
        map.outputs[0].hdr = true;
        (kids.map, kids.identity) = (map, GOOD_LINES.to_vec());
        let waker = Waker::new();
        let ((tx, rx), (probe_tx, probe_rx)) = (waking_channel(&waker), waking_channel(&waker));
        let mut j = job(&dir, false, Sound::None, tx);
        j.probe = Some(probe_tx);
        let state = crate::state::at(&dir.join("state")).unwrap();
        let cache = crate::record::probe::ProbeCache::at(dir.join("probe"), snapflare_core::run::RunToken::from_raw(0xb1));
        let handle = std::thread::spawn(move || {
            let env = work::SessionEnv { state: &state, run: snapflare_core::run::RunToken::from_raw(0xb1), probe: Some(&cache) };
            drive(Ok(&mut kids), j, Some(&env));
        });
        let link = next(&rx).link.unwrap();
        while !matches!(next(&rx).event, SessionEvent::Started { .. }) {}
        // sent before the spawn, so it is there once Started is
        let Ok(ProbeResult::Summary { hdr_seen, identical_cards, .. }) = probe_rx.try_recv() else { panic!("no summary") };
        assert_eq!((hdr_seen, identical_cards), (Some(true), Some(false)));
        assert!(link.send(SessionCmd::Stop));
        assert!(matches!(until_end(&rx).last(), Some(SessionEvent::Ended { .. })));
        handle.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_ddagrab_that_opened_another_card_falls_back_to_gdigrab() {
        use snapflare_core::record::contract::{CaptureKind, FallbackWhy};
        let dir = scratch("ddawrong");
        let asked = Arc::new(Mutex::new(Vec::new()));
        let mut kids = FakeKids::new(Ff::Records, &asked);
        // the device fell back to the default card: no "Using device" line
        (kids.map, kids.identity) = (one_monitor(), GOOD_LINES[1..].to_vec());
        let (handle, link, rx) = session(&dir, false, Sound::None, kids, 0xb0);
        let mut seen = Vec::new();
        loop {
            let e = next(&rx).event;
            let started = matches!(e, SessionEvent::Started { .. });
            seen.push(e);
            if started { break; }
        }
        assert!(seen.iter().any(|e| matches!(e, SessionEvent::Fallback { why: FallbackWhy::IdentityMismatch,
                                                                          capture: CaptureKind::Gdigrab, .. })), "{seen:?}");
        assert!(matches!(seen.last(), Some(SessionEvent::Started { capture: CaptureKind::Gdigrab, .. })));
        assert!(link.send(SessionCmd::Stop));
        assert!(matches!(until_end(&rx).last(), Some(SessionEvent::Ended { .. })));
        handle.join().unwrap();
        assert_eq!(asked.lock().unwrap()[..3], ["start ddagrab", "kill", "start"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The session on its own thread with `kids`; its link and the
    /// receiver.
    fn session(dir: &Path, gif: bool, sound: Sound, kids: FakeKids, run: u64)
        -> (std::thread::JoinHandle<()>, SessionLink, WakingReceiver<RecUpdate>) {
        let (tx, rx) = waking_channel(&Waker::new());
        let j = job(dir, gif, sound, tx);
        let state = crate::state::at(&dir.join("state")).unwrap();
        let handle = std::thread::spawn(move || {
            let mut kids = kids;
            let env = work::SessionEnv { state: &state, run: snapflare_core::run::RunToken::from_raw(run), probe: None };
            drive(Ok(&mut kids), j, Some(&env));
        });
        let first = next(&rx);
        assert!(matches!(first.event, SessionEvent::Phase { phase: StartPhase::Launching, entry: None }));
        (handle, first.link.expect("the first update carries the link"), rx)
    }

    fn journal(dir: &Path, run: u64) -> snapflare_core::record::journal::JournalFile {
        let run = snapflare_core::run::RunToken::from_raw(run);
        let text = std::fs::read_to_string(dir.join("state").join("journal").join(format!("{run}.json"))).unwrap();
        serde_json::from_str(&text).unwrap()
    }

    #[test]
    fn a_stopped_recording_goes_to_the_finish_queue_with_its_part_journaled() {
        let dir = scratch("stop");
        let asked = Arc::new(Mutex::new(Vec::new()));
        let (handle, link, rx) = session(&dir, false, Sound::Pc, FakeKids::new(Ff::Records, &asked), 0xab);
        let mut seen = Vec::new();
        loop {
            let e = next(&rx).event;
            let started = matches!(e, SessionEvent::Started { .. });
            seen.push(e);
            if started { break; }
        }
        assert!(matches!(&seen[0], SessionEvent::Phase { phase: StartPhase::Launching, entry: Some(_) }), "{seen:?}");
        let SessionEvent::Started { id, sources, dropped, .. } = seen.last().unwrap().clone() else { unreachable!() };
        assert_eq!(sources, [Source::Screen, Source::PcSound]);
        assert!(dropped.is_empty());
        assert!(link.send(SessionCmd::Stop));
        let end = until_end(&rx);
        assert_eq!(end.last(), Some(&SessionEvent::Ended { job: FinishJob::Queue { entry: id }, split: false,
                                                           why: snapflare_core::record::contract::EndWhy::Asked }));
        handle.join().unwrap();
        // the pumps' parts ended before q, the children let go at the end
        assert_eq!(*asked.lock().unwrap(), ["pump PcSound", "start", "end parts", "q", "stop all"]);
        let file = journal(&dir, 0xab);
        let entry = file.entries.values().next().expect("the entry waits for its finish");
        assert_eq!(entry.phase, snapflare_core::record::journal::JournalPhase::Remuxing);
        assert_eq!(entry.pieces[0][0].len, 4);
        assert!(!entry.interrupted);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_lock_and_its_unlock_record_two_parts_journaled_in_one_piece() {
        use snapflare_core::record::contract::PauseReason;
        let dir = scratch("pause");
        let asked = Arc::new(Mutex::new(Vec::new()));
        let (handle, link, rx) = session(&dir, false, Sound::None, FakeKids::new(Ff::Records, &asked), 0xa1);
        while !matches!(next(&rx).event, SessionEvent::Started { .. }) {}
        assert!(link.send(SessionCmd::Lock { locked: true }));
        assert_eq!(next(&rx).event, SessionEvent::Paused { reason: PauseReason::Locked, part: 1 });
        // the first part is journaled before the second starts
        let entry = journal(&dir, 0xa1).entries.into_values().next().unwrap();
        assert_eq!(entry.pieces[0].len(), 1);
        assert!(link.send(SessionCmd::Lock { locked: false }));
        assert_eq!(next(&rx).event, SessionEvent::Resumed { part: 2 });
        let entry = journal(&dir, 0xa1).entries.into_values().next().unwrap();
        let names: Vec<String> = entry.pieces[0].iter()
            .map(|r| r.path.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert!(names.len() == 2 && names[0].contains(".snapflare-rec1-part.mkv") && names[1].contains(".snapflare-rec2-part.mkv"),
                "{names:?}");
        assert!(link.send(SessionCmd::Stop));
        assert!(matches!(until_end(&rx).last(), Some(SessionEvent::Ended { job: FinishJob::Queue { .. }, .. })));
        handle.join().unwrap();
        assert_eq!(*asked.lock().unwrap(), ["start", "q", "start", "q", "stop all"]);
        let entry = journal(&dir, 0xa1).entries.into_values().next().unwrap();
        assert_eq!(entry.pieces.len(), 1, "one encoder, one piece");
        assert!(entry.pieces[0].iter().all(|r| r.len == 4 && r.path.exists()), "{:?}", entry.pieces);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A counted session on its own thread; its link and the receiver.
    fn counted(dir: &Path, secs: u64, kids: FakeKids, run: u64)
        -> (std::thread::JoinHandle<()>, SessionLink, WakingReceiver<RecUpdate>) {
        let (tx, rx) = waking_channel(&Waker::new());
        let mut j = job(dir, false, Sound::None, tx);
        j.countdown = Some(Duration::from_secs(secs));
        let state = crate::state::at(&dir.join("state")).unwrap();
        let handle = std::thread::spawn(move || {
            let mut kids = kids;
            let env = work::SessionEnv { state: &state, run: snapflare_core::run::RunToken::from_raw(run), probe: None };
            drive(Ok(&mut kids), j, Some(&env));
        });
        let link = next(&rx).link.expect("the first update carries the link");
        (handle, link, rx)
    }

    #[test]
    fn a_counted_recording_journals_its_go_and_starts_there() {
        let dir = scratch("counted");
        let asked = Arc::new(Mutex::new(Vec::new()));
        let (handle, link, rx) = counted(&dir, 1, FakeKids::new(Ff::Records, &asked), 0xc1);
        while !matches!(next(&rx).event, SessionEvent::Phase { phase: StartPhase::Counting, .. }) {}
        let entry = journal(&dir, 0xc1).entries.into_values().next().unwrap();
        assert_eq!(entry.go_us, Some(1_000_000), "journaled before its FFmpeg");
        let go = loop {
            if let SessionEvent::Started { go, .. } = next(&rx).event { break go; }
        };
        assert_eq!(go, Some(Duration::from_secs(1)));
        assert!(link.send(SessionCmd::Stop));
        assert!(matches!(until_end(&rx).last(), Some(SessionEvent::Ended { job: FinishJob::Queue { .. }, .. })));
        handle.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_stop_during_the_count_leaves_no_file_and_no_entry() {
        let dir = scratch("countstop");
        let asked = Arc::new(Mutex::new(Vec::new()));
        let (handle, link, rx) = counted(&dir, 5, FakeKids::new(Ff::Records, &asked), 0xc2);
        while !matches!(next(&rx).event, SessionEvent::Phase { phase: StartPhase::Counting, .. }) {}
        assert!(link.send(SessionCmd::Stop));
        assert_eq!(until_end(&rx).last(), Some(&SessionEvent::Cancelled { reason: CancelReason::BeforeGo }));
        handle.join().unwrap();
        assert!(journal(&dir, 0xc2).entries.is_empty(), "the entry is cleared");
        let left: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name()).filter(|n| n != "state").collect();
        assert!(left.is_empty(), "no work file or placeholder: {left:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_stop_before_the_start_cancels_and_records_nothing() {
        let dir = scratch("early");
        let asked = Arc::new(Mutex::new(Vec::new()));
        let (tx, rx) = waking_channel(&Waker::new());
        let mut j = job(&dir, false, Sound::None, tx);
        j.settle = Duration::from_millis(300);
        let mut kids = FakeKids::new(Ff::Records, &asked);
        let session = std::thread::spawn(move || drive(Ok(&mut kids), j, None));
        let link = next(&rx).link.unwrap();
        assert!(link.send(SessionCmd::Cancel));
        assert!(matches!(next(&rx).event, SessionEvent::Cancelled { reason: CancelReason::Asked }));
        session.join().unwrap();
        assert!(asked.lock().unwrap().is_empty(), "nothing started");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_dead_encoder_ends_a_gif_recording_into_the_finish_queue() {
        let dir = scratch("died");
        let asked = Arc::new(Mutex::new(Vec::new()));
        let (handle, _link, rx) = session(&dir, true, Sound::Both, FakeKids::new(Ff::Dies, &asked), 0xac);
        let end = until_end(&rx);
        assert!(matches!(end.last(), Some(SessionEvent::Ended { job: FinishJob::Queue { .. },
                                                               why: snapflare_core::record::contract::EndWhy::EncoderDied, .. })),
                "{end:?}");
        handle.join().unwrap();
        assert!(!asked.lock().unwrap().iter().any(|a| a.starts_with("pump")), "a GIF has no sound");
        let file = journal(&dir, 0xac);
        assert!(file.entries.values().next().unwrap().gif.is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_microphone_that_will_not_open_is_dropped_and_the_recording_goes_on() {
        let dir = scratch("nomic");
        let asked = Arc::new(Mutex::new(Vec::new()));
        let mut kids = FakeKids::new(Ff::Records, &asked);
        kids.mic = Err(PumpFail::Drop(DropReason::Blocked));
        let (handle, link, rx) = session(&dir, false, Sound::Both, kids, 0xad);
        let started = loop {
            if let SessionEvent::Started { sources, dropped, .. } = next(&rx).event { break (sources, dropped); }
        };
        assert_eq!(started, (vec![Source::Screen, Source::PcSound], vec![(Source::Mic, DropReason::Blocked)]));
        assert!(link.send(SessionCmd::Stop));
        assert!(matches!(until_end(&rx).last(), Some(SessionEvent::Ended { .. })));
        handle.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn quit_now_kills_everything_and_keeps_the_entry_for_the_next_start() {
        let dir = scratch("quitnow");
        let asked = Arc::new(Mutex::new(Vec::new()));
        let (handle, link, rx) = session(&dir, false, Sound::None, FakeKids::new(Ff::Records, &asked), 0xae);
        while !matches!(next(&rx).event, SessionEvent::Started { .. }) {}
        assert!(link.send(SessionCmd::QuitNow));
        assert!(matches!(until_end(&rx).last(), Some(SessionEvent::Ended { job: FinishJob::Kept { .. }, .. })));
        handle.join().unwrap();
        assert_eq!(asked.lock().unwrap().last().map(String::as_str), Some("kill all"));
        let entry = journal(&dir, 0xae).entries.into_values().next().unwrap();
        assert!(entry.interrupted);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_windows_recording_with_no_state_folder_fails_before_it_records() {
        let dir = scratch("nostate");
        let asked = Arc::new(Mutex::new(Vec::new()));
        let (tx, rx) = waking_channel(&Waker::new());
        let mut kids = FakeKids::new(Ff::Records, &asked);
        drive(Ok(&mut kids), job(&dir, false, Sound::None, tx), None);
        let _ = next(&rx);
        assert!(matches!(next(&rx).event, SessionEvent::Failed { why: FailWhy::Output { .. }, .. }));
        assert!(asked.lock().unwrap().is_empty(), "nothing started");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(not(windows))]
mod direct_tests {
    use super::*;

    /// A recorder that writes `bytes` into its file at start and keeps a log
    /// of what it was asked; `dies` makes its health check fail.
    struct Fake {
        file: Option<PathBuf>,
        bytes: &'static [u8],
        dies: bool,
        asked: Arc<Mutex<Vec<&'static str>>>,
    }

    impl Rec for Fake {
        fn start(&mut self, out: PathBuf, _: RecordingOptions, _: Option<CaptureRect>) -> Result<RecordingOptions, String> {
            self.asked.lock().unwrap().push("start");
            std::fs::write(&out, self.bytes).unwrap();
            self.file = Some(out);
            Ok(RecordingOptions::MIC_ONLY)
        }
        fn stop(&mut self) -> Result<PathBuf, String> {
            self.asked.lock().unwrap().push("stop");
            self.file.take().ok_or_else(|| "not recording".to_owned())
        }
        fn health(&mut self) -> Result<(), String> {
            if self.dies { self.file = None; Err("the encoder quit by itself".into()) } else { Ok(()) }
        }
    }

    #[test]
    fn a_session_answers_its_start_and_its_stop_as_events() {
        let dir = scratch("stop");
        let (tx, rx) = waking_channel(&Waker::new());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let mut fake = Fake { file: None, bytes: b"moov", dies: false, asked: asked.clone() };
        let j = job(&dir, false, Sound::Mic, tx);
        let session = std::thread::spawn(move || drive(Ok(&mut fake), j, None));
        let link = next(&rx).link.expect("the first update carries the link");
        assert!(matches!(next(&rx).event, SessionEvent::Started { .. }));
        assert!(link.send(SessionCmd::Stop));
        assert!(matches!(next(&rx).event, SessionEvent::Ended { job: FinishJob::Placed { .. }, .. }));
        session.join().unwrap();
        assert_eq!(*asked.lock().unwrap(), ["start", "stop"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
