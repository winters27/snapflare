//! A real recording's close on our FFmpeg: a part recorded through
//! `RecordArgs`' own list (the capture and the pipes swapped for lavfi
//! sources) into its work file beside its reserved name, then the close on
//! the real volumes: scanned, finished to MP4 and to MKV, judged by its
//! packets, moved onto the reserved name, its work files gone. In a folder
//! whose name holds a space, an apostrophe and an e with an accent.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use snapflare_core::record::args::{Capture, Profile, RecordArgs, Run, SoundIn, Sources, Track};
use snapflare_core::record::contract::{EncoderKind, RecId};
use snapflare_core::record::journal::{
    with_ext, Answer, EndKind, Entry, EntryPlace, FileRef, FinishFormat, GifHand, JournalFile, JournalPhase,
    SavedPiece,
};
use snapflare_core::record::args::ScanArgs;
use snapflare_core::record::timeline::Scan;
use snapflare_core::run::RunToken;
use snapflare_core::settings::{RecordArea, RecordFormat, RecordQuality, RecordSize};
use snapflare_platform::child_api::{ExitFlag, VerifiedFfmpeg};

use super::drive::{Close, NoPlacer, Outcome};
use super::finish::FfmpegFinisher;
use super::fs::{CloseFs, RealFs};
use super::journal::{JournalStore, RealJournal};

const RUN: RunToken = RunToken::from_raw(0x7e57);
const SECS: u32 = 4;
const FPS: u32 = 30;

/// One part of `SECS` seconds with both sounds on their own tracks, into
/// `work`, which exists already, as the session makes it.
fn record_part(ffmpeg: &Path, work: &Path, graph: &Path) {
    record_part_n(ffmpeg, work, graph, 1, (320, 240), None, SECS);
}

/// Part `part` of `secs` seconds at the capture size `size`, scaled into
/// `pin` when it is a later part of its piece.
fn record_part_n(ffmpeg: &Path, work: &Path, graph: &Path, part: u32, size: (u32, u32), pin: Option<(u32, u32)>,
                 secs: u32) {
    let profile = Profile {
        area: RecordArea::Monitor,
        fps: FPS, size: RecordSize::Source, quality: RecordQuality::Balanced, encoder: EncoderKind::Libx264,
        proven: Default::default(), format: RecordFormat::Mp4, tracks: true, kbps: 160, cursor: true, gif_fps: 15, gif_width: 0,
    };
    let run = Run { id: RecId(0x7e57), part, base_wall_us: 0, go: None, work: work.to_path_buf(),
                    graph: graph.to_path_buf(), size: pin };
    let pipes = vec![SoundIn { track: Track::Mic, pipe: "a".into() }, SoundIn { track: Track::Sys, pipe: "b".into() }];
    let sources = Sources { capture: Capture::Gdigrab { region: None, desktop: size }, sound: pipes };
    for (path, text) in RecordArgs::graphs(&profile, &run, &sources) { std::fs::write(path, text).unwrap(); }
    let args = crate::record::lists::on_lavfi(RecordArgs::build(&profile, &run, &sources), size, FPS, secs);
    let done = Command::new(ffmpeg).args(args).stdin(Stdio::null()).output().unwrap();
    // (the caller removes the video graph, as the session does)
    std::fs::remove_file(run.sound_graph()).unwrap();
    assert!(std::fs::metadata(work).is_ok_and(|m| m.len() > 0), "{}", String::from_utf8_lossy(&done.stderr));
}

/// The capture rate of a GIF recording: the GIF's own.
const GIF_FPS: u32 = 15;

/// One silent part of `SECS` seconds recorded as a GIF recording records
/// it (at the GIF's rate) into `work`, which exists already.
fn record_gif_part(ffmpeg: &Path, work: &Path, graph: &Path) {
    let profile = Profile {
        area: RecordArea::Monitor,
        fps: FPS, size: RecordSize::Source, quality: RecordQuality::Balanced, encoder: EncoderKind::Libx264,
        proven: Default::default(), format: RecordFormat::Gif, tracks: false, kbps: 160, cursor: true, gif_fps: GIF_FPS, gif_width: 0,
    };
    let run = Run { id: RecId(0x91f), part: 1, base_wall_us: 0, go: None, work: work.to_path_buf(),
                    graph: graph.to_path_buf(), size: None };
    let sources = Sources { capture: Capture::Gdigrab { region: None, desktop: (320, 240) }, sound: Vec::new() };
    for (path, text) in RecordArgs::graphs(&profile, &run, &sources) { std::fs::write(path, text).unwrap(); }
    let args = crate::record::lists::on_lavfi(RecordArgs::build(&profile, &run, &sources), (320, 240),
                                              profile.capture_fps(), SECS);
    let done = Command::new(ffmpeg).args(args).stdin(Stdio::null()).output().unwrap();
    assert!(std::fs::metadata(work).is_ok_and(|m| m.len() > 0), "{}", String::from_utf8_lossy(&done.stderr));
}

fn scan(ffmpeg: &Path, file: &Path) -> Scan {
    let out = Command::new(ffmpeg).args(ScanArgs::build(file)).stdin(Stdio::null()).output().unwrap();
    Scan::read(&String::from_utf8_lossy(&out.stdout)).unwrap()
}

/// Runs `body` on a worker thread, as every close and placement runs.
fn on_worker<T: Send + 'static>(body: impl FnOnce() -> T + Send + 'static) -> T {
    use snapflare_platform::wake::{start_named, Body};
    let (tx, rx) = std::sync::mpsc::channel();
    start_named("work-test", Body::new(move |_| {
        let _ = tx.send(std::panic::catch_unwind(std::panic::AssertUnwindSafe(body)));
    })).unwrap();
    match rx.recv_timeout(std::time::Duration::from_secs(600)).expect("the test body ended") {
        Ok(v) => v,
        Err(panic) => std::panic::resume_unwind(panic),
    }
}

/// How one staged case ended once the next start recovered it.
#[derive(Debug)]
struct StagedEnd {
    /// The run's steps, cut at the plan's step.
    steps: Vec<(super::Step, Option<super::Role>)>,
    /// The finals on the destination, each with its video frame count.
    finals: Vec<(String, usize)>,
    /// A copy of the recording still on this computer (a work file or a held
    /// copy).
    local: bool,
    /// The entry still journaled.
    waiting: bool,
}

/// One recording closed onto a destination folder standing in for a NAS
/// (`network`) or a cloud folder on this computer, through M's own
/// placement, cut at the run's step `cut`; then the next start's recovery.
fn staged_case(ffmpeg: &Path, part: &Path, network: bool, cut: Option<usize>) -> StagedEnd {
    use snapflare_core::run::{DestKind, NetProtocol, PlaceCap, StagedTarget};
    use super::crash;
    let (ffmpeg, part) = (ffmpeg.to_path_buf(), part.to_path_buf());
    on_worker(move || {
        let dir = std::env::temp_dir().join(format!("snapflare v8 staged {} {network} {cut:?}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let dest = dir.join("dest");
        std::fs::create_dir_all(&dest).unwrap();
        let state = dir.join("state");
        let held = crate::state::at(&state).unwrap();
        let rec_work = state.join("rec-work");
        std::fs::create_dir_all(&rec_work).unwrap();
        let id = "0000000000000000000000000000057a".to_owned();
        let work = rec_work.join(format!("{RUN}.{id}-rec1.mkv"));
        std::fs::copy(&part, &work).unwrap();
        let exit = ExitFlag::default();
        let mut fs = RealFs::new(&exit);
        let mut r = FileRef::tokened(work.clone());
        r.id = Some(fs.identity(&work).unwrap());
        r.len = fs.identity(&work).unwrap().len;
        let volume = crate::state::work_place(&held, &dest).unwrap().dest().clone();
        let kind = if network { DestKind::Network { protocol: NetProtocol::Smb } } else { DestKind::Local };
        let base = dest.join("clip");
        let target = StagedTarget { final_path: with_ext(&base, ".mp4"), dest: snapflare_core::run::DestVolume { kind, ..volume },
                                    cap: PlaceCap::Rename, same_volume: false, item: 0 };
        let entry = Entry {
            id: id.clone(), run: RUN, format: FinishFormat::Mp4, fps: FPS, go_us: None, kbps: 160, base,
            place: EntryPlace::Staged { target: Box::new(target), work: rec_work.clone() },
            phase: JournalPhase::Remuxing, cur: 0, pieces: vec![vec![r]], placeholder: None, part: None,
            roles: Vec::new(), final_path: None, final_id: None, piece_stem: None, attempts: 0, scan: false,
            interrupted: false, redo: 0, gone: 0, placed: Vec::new(), work_deleted: Vec::new(), undeleted: Vec::new(),
            parked: None, keeping: None, staged: None, any_video: false, left: Vec::new(), answer: None,
            delivered: false, rev: 1, starts: 0, gif: None,
        };
        let journal = state.join("journal");
        let mut own = RealJournal::at(journal.join(format!("{RUN}.json"))).unwrap();
        own.put(&id, Some(&entry)).unwrap();
        crash::reset();
        crash::bridge_place_steps(|_| None);
        crash::start_run(cut);
        let stop = || false;
        let mut finisher = FfmpegFinisher::new(VerifiedFfmpeg::checked(ffmpeg.clone()), FPS, 160,
                                               rec_work.join(format!("{RUN}.{id}")), &stop);
        let mut placer = super::recover::StagedPlacer { state: &held, exit: &exit, run: RUN };
        let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            Close::new(&mut fs, &mut own, &mut finisher, &mut placer, entry).run(&mut |_: &mut dyn CloseFs| {})
        }));
        if let Err(panic) = ran {
            if panic.downcast_ref::<crash::Crash>().is_none() { std::panic::resume_unwind(panic); }
        }
        let steps = crash::take_trace();
        crash::start_run(None);
        let next = RunToken::from_raw(0xb0b);
        super::recover::at_start(&held, next, VerifiedFfmpeg::checked(ffmpeg.clone()), &exit);
        crash::reset();
        let mut finals = Vec::new();
        for e in std::fs::read_dir(&dest).unwrap().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.contains(".snapflare-") { continue; }
            finals.push((name, scan(&ffmpeg, &e.path()).video.len()));
        }
        finals.sort();
        let files_in = |p: &Path| std::fs::read_dir(p).map(|d| d.flatten().any(|e| e.path().is_file())).unwrap_or(false);
        let local = files_in(&rec_work) || files_in(&state.join("held"));
        let waiting = std::fs::read_dir(&journal).unwrap().flatten().any(|e| {
            std::fs::read(e.path()).ok().and_then(|b| serde_json::from_slice::<JournalFile>(&b).ok())
                .is_some_and(|f| !f.entries.is_empty())
        });
        drop(held);
        let _ = std::fs::remove_dir_all(&dir);
        StagedEnd { steps, finals, local, waiting }
    })
}

/// A recording placed onto a NAS (read back, then the local copy deleted)
/// and onto a cloud folder, cut at every placement step of M's own
/// placement, then recovered at the next start: placed exactly once, every
/// frame there, or still kept on this computer with its entry waiting;
/// never lost, never a torn final.
#[test]
fn every_cut_of_a_staged_close_ends_placed_once_or_kept() {
    let Some(ffmpeg) = crate::record::lists::ffmpeg() else { return };
    let dir = std::env::temp_dir().join(format!("snapflare v8 staged part {}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let part = dir.join("part.mkv");
    std::fs::File::create(&part).unwrap();
    record_part(&ffmpeg, &part, &dir.join("graph.txt"));
    for network in [true, false] {
        let whole = staged_case(&ffmpeg, &part, network, None);
        assert_eq!(whole.finals, [("clip.mp4".to_owned(), (SECS * FPS) as usize)], "network {network}: {whole:?}");
        assert!(!whole.local && !whole.waiting, "network {network}: no backup kept: {whole:?}");
        let names: Vec<&str> = whole.steps.iter().map(|(s, _)| s.name()).collect();
        if network { assert!(names.contains(&"ReadBack"), "{names:?}"); }
        let places: Vec<usize> = whole.steps.iter().enumerate()
            .filter(|(_, (s, _))| snapflare_core::run::PlaceStep::ALL.iter().any(|p| p.name() == s.name()))
            .map(|(i, _)| i).collect();
        assert!(places.len() >= 6, "{names:?}");
        for at in places {
            let end = staged_case(&ffmpeg, &part, network, Some(at));
            let step = end.steps.last().map(|(s, _)| s.name()).unwrap_or_default();
            let whole_finals = end.finals.iter().all(|(_, frames)| *frames == (SECS * FPS) as usize);
            assert!(whole_finals, "network {network}, cut at {at} ({step}): a torn final: {end:?}");
            assert!(end.finals.len() <= 1, "network {network}, cut at {at} ({step}): placed twice: {end:?}");
            assert!(end.finals.len() == 1 || (end.local && end.waiting),
                    "network {network}, cut at {at} ({step}): lost: {end:?}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_recording_a_crash_left_finishes_at_the_next_start() {
    let Some(path) = crate::record::lists::ffmpeg() else { return };
    let dir = std::env::temp_dir().join(format!("snapflare v8 recovery {}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let state = dir.join("state");
    std::fs::create_dir_all(state.join("rec-work")).unwrap();
    let exit = ExitFlag::default();
    let mut fs = RealFs::new(&exit);
    let base = dir.join("clip");
    let final_path = with_ext(&base, ".mp4");
    let placeholder = FileRef::final_name(final_path.clone(), Some(fs.create_new(&final_path).unwrap()));
    let work = PathBuf::from(format!("{}.{RUN}.snapflare-rec1-part.mkv", final_path.display()));
    let mut part = FileRef::tokened(work.clone());
    part.id = Some(fs.create_new(&work).unwrap());
    record_part(&path, &work, &state.join("rec-work").join("graph.txt"));
    std::fs::remove_file(state.join("rec-work").join("graph.txt")).unwrap();
    part.len = fs.identity(&work).unwrap().len;
    // the run that recorded it died with its entry still Remuxing
    let entry = Entry {
        id: "000000000000000000000000000c7a54".into(), run: RUN, format: FinishFormat::Mp4, fps: FPS, go_us: None,
        kbps: 160, base, place: EntryPlace::InPlace, phase: JournalPhase::Remuxing, cur: 0, pieces: vec![vec![part]],
        placeholder: Some(placeholder), part: None, roles: Vec::new(), final_path: None, final_id: None,
        piece_stem: None, attempts: 1, scan: true, interrupted: false, redo: 0, gone: 0, placed: Vec::new(),
        work_deleted: Vec::new(), undeleted: Vec::new(), parked: None, keeping: None, staged: None, any_video: false,
        left: Vec::new(), answer: None, delivered: false, rev: 4, starts: 0, gif: None,
    };
    let journal = state.join("journal");
    RealJournal::at(journal.join(format!("{RUN}.json"))).unwrap().put(&entry.id, Some(&entry)).unwrap();
    let held = crate::state::at(&state).unwrap();
    let next = RunToken::from_raw(0xb0b);
    let answers = super::recover::at_start(&held, next, VerifiedFfmpeg::checked(path.clone()), &exit);
    assert_eq!(answers, [(entry.id.clone(), Answer::Saved {
        pieces: vec![SavedPiece { path: Some(final_path.clone()), kind: EndKind::Finished }], left: Vec::new() })]);
    assert_eq!(scan(&path, &final_path).video.len() as u32, SECS * FPS, "every frame");
    assert!(!work.exists(), "the part is gone once the finished file is placed");
    let names: Vec<String> = std::fs::read_dir(&journal).unwrap().flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(names, [format!("{next}.json")], "the dead run's journal claimed and deleted");
    let file: JournalFile = serde_json::from_slice(&std::fs::read(journal.join(format!("{next}.json"))).unwrap()).unwrap();
    assert!(file.entries.is_empty());
    drop(held);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_recorded_part_finishes_to_mp4_and_mkv_on_its_reserved_name() {
    let Some(path) = crate::record::lists::ffmpeg() else { return };
    for format in [FinishFormat::Mp4, FinishFormat::Mkv] {
        let dir = std::env::temp_dir().join(format!("snapflare v7 it's \u{e9} {} {format:?}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let state = dir.join("state");
        std::fs::create_dir_all(state.join("rec-work")).unwrap();
        let exit = ExitFlag::default();
        let mut fs = RealFs::new(&exit);
        let base = dir.join("clip");
        let final_path = with_ext(&base, format.ext());
        let placeholder = FileRef::final_name(final_path.clone(), Some(fs.create_new(&final_path).unwrap()));
        let work = PathBuf::from(format!("{}.{RUN}.snapflare-rec1-part.mkv", final_path.display()));
        let mut part = FileRef::tokened(work.clone());
        part.id = Some(fs.create_new(&work).unwrap());
        record_part(&path, &work, &state.join("rec-work").join("graph.txt"));
        std::fs::remove_file(state.join("rec-work").join("graph.txt")).unwrap();
        part.len = fs.identity(&work).unwrap().len;
        let entry = Entry {
            id: "00000000000000000000000000007e57".into(), run: RUN, format, fps: FPS, go_us: None, kbps: 160,
            base, place: EntryPlace::InPlace, phase: JournalPhase::Remuxing, cur: 0, pieces: vec![vec![part]],
            placeholder: Some(placeholder), part: None, roles: Vec::new(), final_path: None, final_id: None,
            piece_stem: None, attempts: 0, scan: false, interrupted: false, redo: 0, gone: 0, placed: Vec::new(),
            work_deleted: Vec::new(), undeleted: Vec::new(), parked: None, keeping: None, staged: None,
            any_video: false, left: Vec::new(), answer: None, delivered: false, rev: 0, starts: 0, gif: None,
        };
        let journal_path = state.join("journal").join(format!("{RUN}.json"));
        let mut journal = RealJournal::at(journal_path.clone()).unwrap();
        journal.put(&entry.id, Some(&entry)).unwrap();
        let stop = || false;
        let mut finisher = FfmpegFinisher::new(VerifiedFfmpeg::checked(path.clone()), FPS, 160,
                                               state.join("rec-work").join(format!("{RUN}.{}", entry.id)), &stop);
        let mut placer = NoPlacer;
        let outcome = Close::new(&mut fs, &mut journal, &mut finisher, &mut placer, entry)
            .run(&mut |_: &mut dyn CloseFs| {});
        assert_eq!(outcome, Outcome::Answered(Answer::Saved {
            pieces: vec![SavedPiece { path: Some(final_path.clone()), kind: EndKind::Finished }], left: Vec::new() }),
            "{format:?}");
        let made = scan(&path, &final_path);
        assert_eq!(made.video.len() as u32, SECS * FPS, "{format:?}: every frame");
        assert_eq!(made.sound.len(), 3, "{format:?}: the mix, the mic and the computer's sound");
        let mut left: Vec<String> = std::fs::read_dir(&dir).unwrap().flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        left.sort();
        assert_eq!(left, [final_path.file_name().unwrap().to_string_lossy().into_owned(), "state".to_owned()]);
        let scratch: Vec<_> = std::fs::read_dir(state.join("rec-work")).unwrap().flatten().collect();
        assert!(scratch.is_empty(), "{format:?}: {scratch:?}");
        let file: JournalFile = serde_json::from_slice(&std::fs::read(&journal_path).unwrap()).unwrap();
        assert!(file.entries.is_empty(), "{format:?}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

/// A recording paused once: part 1, then (the monitor's shape changed
/// during the pause) part 2 scaled and padded into part 1's size, each on its
/// own base, closed on our FFmpeg into one MP4 with every frame of both
/// parts, numbered on from part 1's last with no gap and no repeat, at part
/// 1's size, with all three sound tracks.
#[test]
fn two_parts_with_a_pause_between_close_into_one_continuous_file() {
    let Some(path) = crate::record::lists::ffmpeg() else { return };
    const PART_SECS: u32 = 2;
    let dir = std::env::temp_dir().join(format!("snapflare v13 it's \u{e9} {}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let state = dir.join("state");
    std::fs::create_dir_all(state.join("rec-work")).unwrap();
    let exit = ExitFlag::default();
    let mut fs = RealFs::new(&exit);
    let base = dir.join("clip");
    let final_path = with_ext(&base, ".mp4");
    let placeholder = FileRef::final_name(final_path.clone(), Some(fs.create_new(&final_path).unwrap()));
    let graph = state.join("rec-work").join("graph.txt");
    let mut parts = Vec::new();
    for (n, size, pin) in [(1, (320, 240), None), (2, (480, 240), Some((320, 240)))] {
        let work = PathBuf::from(format!("{}.{RUN}.snapflare-rec{n}-part.mkv", final_path.display()));
        let mut part = FileRef::tokened(work.clone());
        part.id = Some(fs.create_new(&work).unwrap());
        record_part_n(&path, &work, &graph, n, size, pin, PART_SECS);
        part.len = fs.identity(&work).unwrap().len;
        parts.push(part);
    }
    std::fs::remove_file(&graph).unwrap();
    let entry = Entry {
        id: "0000000000000000000000000000013a".into(), run: RUN, format: FinishFormat::Mp4, fps: FPS, go_us: None,
        kbps: 160, base, place: EntryPlace::InPlace, phase: JournalPhase::Remuxing, cur: 0, pieces: vec![parts],
        placeholder: Some(placeholder), part: None, roles: Vec::new(), final_path: None, final_id: None,
        piece_stem: None, attempts: 0, scan: false, interrupted: false, redo: 0, gone: 0, placed: Vec::new(),
        work_deleted: Vec::new(), undeleted: Vec::new(), parked: None, keeping: None, staged: None, any_video: false,
        left: Vec::new(), answer: None, delivered: false, rev: 0, starts: 0, gif: None,
    };
    let journal_path = state.join("journal").join(format!("{RUN}.json"));
    let mut journal = RealJournal::at(journal_path.clone()).unwrap();
    journal.put(&entry.id, Some(&entry)).unwrap();
    let stop = || false;
    let mut finisher = FfmpegFinisher::new(VerifiedFfmpeg::checked(path.clone()), FPS, 160,
                                           state.join("rec-work").join(format!("{RUN}.{}", entry.id)), &stop);
    let outcome = Close::new(&mut fs, &mut journal, &mut finisher, &mut NoPlacer, entry).run(&mut |_: &mut dyn CloseFs| {});
    assert_eq!(outcome, Outcome::Answered(Answer::Saved {
        pieces: vec![SavedPiece { path: Some(final_path.clone()), kind: EndKind::Finished }], left: Vec::new() }));
    let made = scan(&path, &final_path);
    let tb = made.video_tb.expect("video");
    let mut frames: Vec<i64> = made.video.iter().map(|f| tb.frame(f.pts, FPS)).collect();
    frames.sort_unstable();
    let want: Vec<i64> = (0..i64::from(2 * PART_SECS * FPS)).collect();
    assert_eq!(frames, want, "both parts' frames, one after the other with no gap");
    assert_eq!(made.sound.len(), 3, "the mix, the mic and the computer's sound");
    let probe = Command::new(&path).args(["-hide_banner", "-i"]).arg(&final_path).stdin(Stdio::null()).output().unwrap();
    let said = String::from_utf8_lossy(&probe.stderr);
    assert!(said.contains(" 320x240") && !said.contains(" 480x240"), "part 1's size throughout:\n{said}");
    let left: Vec<String> = std::fs::read_dir(&dir).unwrap().flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n != "state").collect();
    assert_eq!(left, [final_path.file_name().unwrap().to_string_lossy().into_owned()], "both parts are gone");
    let file: JournalFile = serde_json::from_slice(&std::fs::read(&journal_path).unwrap()).unwrap();
    assert!(file.entries.is_empty());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A GIF recording's part closed on our FFmpeg: the palette run, then the
/// GIF run from the work file, judged by its frames and placed on the
/// reserved `.gif` name; and the same part with the person's Cancel during
/// the GIF runs, kept as an MP4 instead. Nothing else is left either way.
#[test]
fn a_gif_recording_closes_to_its_gif_or_when_cancelled_to_an_mp4() {
    let Some(path) = crate::record::lists::ffmpeg() else { return };
    for cancel in [false, true] {
        let dir = std::env::temp_dir().join(format!("snapflare v9 it's \u{e9} {} {cancel}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let state = dir.join("state");
        std::fs::create_dir_all(state.join("rec-work")).unwrap();
        let exit = ExitFlag::default();
        let mut fs = RealFs::new(&exit);
        let base = dir.join("clip");
        let reserved = with_ext(&base, ".gif");
        let placeholder = FileRef::final_name(reserved.clone(), Some(fs.create_new(&reserved).unwrap()));
        let work = PathBuf::from(format!("{}.{RUN}.snapflare-rec1-part.mkv", reserved.display()));
        let mut part = FileRef::tokened(work.clone());
        part.id = Some(fs.create_new(&work).unwrap());
        record_gif_part(&path, &work, &state.join("rec-work").join("graph.txt"));
        std::fs::remove_file(state.join("rec-work").join("graph.txt")).unwrap();
        part.len = fs.identity(&work).unwrap().len;
        let entry = Entry {
            id: "0000000000000000000000000000091f".into(), run: RUN, format: FinishFormat::Mp4, fps: GIF_FPS,
            go_us: None, kbps: 160, base: base.clone(), place: EntryPlace::InPlace, phase: JournalPhase::Remuxing,
            cur: 0, pieces: vec![vec![part]], placeholder: Some(placeholder), part: None, roles: Vec::new(),
            final_path: None, final_id: None, piece_stem: None, attempts: 0, scan: false, interrupted: false, redo: 0,
            gone: 0, placed: Vec::new(), work_deleted: Vec::new(), undeleted: Vec::new(), parked: None, keeping: None,
            staged: None, any_video: false, left: Vec::new(), answer: None, delivered: false, rev: 0, starts: 0,
            gif: Some(GifHand { fps: GIF_FPS, width: 0, ..GifHand::default() }),
        };
        let journal_path = state.join("journal").join(format!("{RUN}.json"));
        let mut journal = RealJournal::at(journal_path.clone()).unwrap();
        journal.put(&entry.id, Some(&entry)).unwrap();
        let stop = || false;
        let cancelled = || cancel;
        let mut finisher = FfmpegFinisher::new(VerifiedFfmpeg::checked(path.clone()), GIF_FPS, 160,
                                               state.join("rec-work").join(format!("{RUN}.{}", entry.id)), &stop)
            .cancelled_by(&cancelled);
        let mut placer = NoPlacer;
        let outcome = Close::new(&mut fs, &mut journal, &mut finisher, &mut placer, entry)
            .run(&mut |_: &mut dyn CloseFs| {});
        let (made, kind) = if cancel { (with_ext(&base, ".mp4"), EndKind::Finished) } else { (reserved.clone(), EndKind::Gif) };
        assert_eq!(outcome, Outcome::Answered(Answer::Saved {
            pieces: vec![SavedPiece { path: Some(made.clone()), kind }], left: Vec::new() }), "cancel {cancel}");
        // every kept frame: the GIF at its own rate, which here is the capture's
        assert_eq!(scan(&path, &made).video.len() as u32, SECS * GIF_FPS, "cancel {cancel}");
        let left: Vec<String> = std::fs::read_dir(&dir).unwrap().flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n != "state").collect();
        assert_eq!(left, [made.file_name().unwrap().to_string_lossy().into_owned()], "cancel {cancel}");
        let scratch: Vec<_> = std::fs::read_dir(state.join("rec-work")).unwrap().flatten().collect();
        assert!(scratch.is_empty(), "cancel {cancel}: the palette and the words are gone: {scratch:?}");
        let file: JournalFile = serde_json::from_slice(&std::fs::read(&journal_path).unwrap()).unwrap();
        assert!(file.entries.is_empty(), "cancel {cancel}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
