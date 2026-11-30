//! The close's first run on the fake volumes, against the crash model: each
//! InPlace shape's whole run traces the model's own words for it
//! (`crash-first-runs-windows.txt`, from `--trace <shape> crash n`), and a
//! cut before any of its steps, by a crash or by a power cut keeping any
//! kinds of name operation, leaves every frame in a recorded part or a
//! finished file, never in neither. The recovery that finishes from there
//! is the next start's.

use std::collections::{BTreeMap, BTreeSet};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};

use snapflare_core::record::contract::words_v;
use snapflare_core::record::journal::{
    saved_notice, with_ext, Answer, EndKind, Entry, EntryPlace, FileRef, FinishFormat, GifHand, JournalPhase,
    SavedPiece,
};
use snapflare_core::run::RunToken;

use super::crash::{self, Crash};
use super::drive::{Close, NoPlacer, Outcome};
use super::fake::{Adversaries, Cut, DestFs, Facts, FakeFs};
use super::finish::{Finished, Finisher, Scanned};
use super::fs::CloseFs;
use super::gate::word;
use super::journal::MemoryJournal;
use super::shapes::{Fail, Frames, Piece, Shape, Vanish, POWER, SHAPES};
use super::Step;

const FIRST_RUNS: &str = include_str!("../../../tests/fixtures/crash-first-runs-windows.txt");

/// The run every case's names carry.
const RUN: RunToken = RunToken::from_raw(0xA);

/// One recorded part's bytes: unique, so a check can find its frames in
/// any file that holds them.
pub(crate) fn part_bytes(frames: Frames, piece: usize, part: usize) -> Vec<u8> {
    match frames {
        Frames::Full => format!("F{piece}-{part};").into_bytes(),
        Frames::Short => format!("s{piece}-{part};").into_bytes(),
        Frames::None => Vec::new(),
    }
}

/// The fake's finish: frames when a part's bytes say so, a failure as the
/// shape's piece fails (a stuck child holding its output once), our own
/// Quit now once when the shape quits, and the parts' bytes joined into the
/// finished file.
pub(crate) struct FakeFinish {
    pub pieces: Vec<Piece>,
    pub piece_of: BTreeMap<PathBuf, usize>,
    pub failed_once: BTreeSet<usize>,
    pub quit: bool,
    /// Each scan's piece and the go it was handed.
    pub gos: Vec<(usize, Option<std::time::Duration>)>,
}

impl FakeFinish {
    fn piece(&self, parts: &[PathBuf]) -> usize { parts.first().and_then(|p| self.piece_of.get(p)).copied().unwrap_or(0) }
}

/// The fake volumes behind the close's file steps.
pub(crate) fn fake(fs: &mut dyn CloseFs) -> &mut FakeFs {
    fs.as_any().and_then(|any| any.downcast_mut::<FakeFs>()).expect("the fake volumes")
}

impl Finisher for FakeFinish {
    fn room(&mut self, _fs: &mut dyn CloseFs, parts: &[PathBuf], _out: &Path) -> bool {
        !self.pieces[self.piece(parts)].no_room
    }

    fn scan(&mut self, fs: &mut dyn CloseFs, parts: &[PathBuf], go: Option<std::time::Duration>) -> Scanned {
        self.gos.push((self.piece(parts), go));
        let fake = fake(fs);
        let data: Vec<u8> = parts.iter().filter_map(|p| fake.data(p)).flat_map(|d| d.to_vec()).collect();
        if data.contains(&b'F') { Scanned::Frames } else if data.contains(&b's') { Scanned::Short } else { Scanned::NoFrames }
    }

    fn finish(&mut self, fs: &mut dyn CloseFs, parts: &[PathBuf], _role: &Path, out: &Path, _format: FinishFormat)
        -> Finished {
        let i = self.piece(parts);
        let fake = fake(fs);
        if self.quit {
            self.quit = false;
            return Finished::Stopped;
        }
        match self.pieces[i].fail {
            Fail::Always => return Finished::Failed("the input breaks the finish".into()),
            Fail::Once if self.failed_once.insert(i) => {
                fake.hold(out);
                return Finished::Failed("the child is stuck".into());
            }
            _ => {}
        }
        let mut data = b"FIN|".to_vec();
        for p in parts { data.extend_from_slice(fake.data(p).unwrap_or_default()); }
        fake.append(out, &data).expect("the finish part");
        Finished::Done
    }

    fn gif(&mut self, fs: &mut dyn CloseFs, parts: &[PathBuf], _role: &Path, out: &Path, _gif: GifHand) -> Finished {
        let i = self.piece(parts);
        if self.pieces[i].gif_fail { return Finished::Failed("the GIF runs fail".into()); }
        let fake = fake(fs);
        let mut data = b"GIF|".to_vec();
        for p in parts { data.extend_from_slice(fake.data(p).unwrap_or_default()); }
        fake.append(out, &data).expect("the GIF part");
        Finished::Done
    }
}

/// The recording as its session left it: the reserved placeholder at
/// `D/S.mp4`, each part beside it, everything synced; the entry in
/// `Remuxing`.
struct World {
    fs: FakeFs,
    entry: Entry,
    finish: FakeFinish,
    /// Each part with frames, by its bytes.
    frames: Vec<Vec<u8>>,
}

pub(crate) fn tokened(final_path: &Path, kind: &str) -> PathBuf {
    let mut name = final_path.as_os_str().to_owned();
    name.push(format!(".{RUN}.snapflare-{kind}"));
    PathBuf::from(name)
}

/// The final name the model's piece `i` takes when nothing collides.
fn final_of(i: usize) -> PathBuf {
    let stem = if i == 0 { "S".to_owned() } else { format!("S ({})", i + 1) };
    Path::new("D").join(format!("{stem}.mp4"))
}

fn world(shape: &Shape) -> World {
    let facts = Facts { kind: DestFs::Local, birth: shape.birth, ..Facts::default() };
    let adversaries = Adversaries { race: shape.race.to_vec(), busy: shape.busy.to_vec(),
                                    busy_push: shape.busy_push.to_vec(), fail_flush: shape.failsync.to_vec() };
    let mut fs = FakeFs::new(Path::new("S"), Path::new("W"), Path::new("D"), facts, adversaries);
    let base = Path::new("D").join("S");
    let placeholder = with_ext(&base, ".mp4");
    fs.create_new(&placeholder).unwrap();
    let ph = FileRef::final_name(placeholder.clone(), Some(fs.identity(&placeholder).unwrap()));
    let mut pieces = Vec::new();
    let mut piece_of = BTreeMap::new();
    let mut frames = Vec::new();
    let mut n = 0;
    for (i, piece) in shape.pieces.iter().enumerate() {
        let mut parts = Vec::new();
        for k in 0..usize::from(piece.parts) {
            n += 1;
            let path = PathBuf::from(format!("{}.mkv", tokened(&placeholder, &format!("rec{n}-part")).display()));
            fs.create_new(&path).unwrap();
            let bytes = part_bytes(piece.frames, i, k);
            fs.append(&path, &bytes).unwrap();
            fs.flush(&path).unwrap();
            // (a part another program deletes is that program's loss)
            let taken = piece.vanish == Vanish::MoveLive && k == 0;
            if piece.frames == Frames::Full && !taken { frames.push(bytes.clone()); }
            let mut r = FileRef::tokened(path.clone());
            r.id = Some(fs.identity(&path).unwrap());
            r.len = bytes.len() as u64;
            parts.push(r);
            piece_of.insert(path, i);
        }
        match piece.vanish {
            Vanish::Place => fs.vanish_on(Step::RecordPlacing, tokened(&final_of(i), "fin-part")),
            Vanish::MoveLive => fs.vanish_on(Step::KeepMove, parts[0].path.clone()),
            _ => {}
        }
        pieces.push(parts);
    }
    fs.sync_folder(super::fake::Folder::Dest).unwrap();
    let entry = Entry {
        id: "00000000000000000000000000000001".into(), run: RUN, format: FinishFormat::Mp4, fps: 30, go_us: None,
        kbps: 160, base, place: EntryPlace::InPlace, phase: JournalPhase::Remuxing, cur: 0, pieces,
        placeholder: Some(ph), part: None, roles: Vec::new(), final_path: None, final_id: None, piece_stem: None,
        attempts: 0, scan: false, interrupted: false, redo: 0, gone: 0, placed: Vec::new(), work_deleted: Vec::new(),
        undeleted: Vec::new(), parked: None, keeping: None, staged: None, any_video: false, left: Vec::new(),
        answer: None, delivered: false, rev: 1, starts: 0, gif: None,
    };
    let finish = FakeFinish { pieces: shape.pieces.to_vec(), piece_of, failed_once: BTreeSet::new(),
                              quit: !shape.quits.is_empty(), gos: Vec::new() };
    World { fs, entry, finish, frames }
}

/// One first run, cut at `cut` (a step count from 0): its trace, its step
/// count, how it ended, and the volumes and journal it left.
struct Ran {
    words: Vec<String>,
    steps: usize,
    ended: Result<Outcome, Step>,
    fs: FakeFs,
    journal: MemoryJournal,
    frames: Vec<Vec<u8>>,
}

fn run_first(shape: &Shape, cut: Option<usize>) -> Ran {
    let World { mut fs, entry, mut finish, frames } = world(shape);
    let mut journal = MemoryJournal::default();
    journal.entries.insert(entry.id.clone(), entry.clone());
    crash::reset();
    crash::start_run(cut);
    let ended = {
        let mut placer = NoPlacer;
        let mut close = Close::new(&mut fs, &mut journal, &mut finish, &mut placer, entry);
        let mut between = |fs: &mut dyn CloseFs| {
            // time passes: a stuck child lets go, and so does a holder
            let fake = fake(fs);
            fake.cut(Cut::Quit);
            fake.end_push();
        };
        catch_unwind(AssertUnwindSafe(|| close.run(&mut between)))
    };
    let steps = crash::steps();
    let words: Vec<String> = crash::take_trace().iter().map(word).collect();
    crash::reset();
    let ended = ended.map_err(|panic| match panic.downcast::<Crash>() {
        Ok(crash) => crash.0,
        Err(other) => std::panic::resume_unwind(other),
    });
    Ran { words, steps, ended, fs, journal, frames }
}

/// The kept shapes with a fixture line, each with its line's words.
fn cases() -> Vec<(&'static Shape, usize, Vec<String>)> {
    let lines: Vec<&str> = FIRST_RUNS.lines().filter(|l| !l.starts_with('#') && !l.is_empty()).collect();
    lines.iter().filter_map(|line| {
        let mut f = line.splitn(3, '|');
        let name = f.next().unwrap();
        let steps: usize = f.next().unwrap().parse().unwrap();
        let words: Vec<String> = f.next().unwrap().split(' ').map(str::to_owned).collect();
        assert_eq!(words.len(), steps, "{name}");
        // (a shape cut since the fixture was made is passed over)
        if super::shapes::LEFT_OUT_SHAPES.iter().any(|(n, _)| *n == name) { return None; }
        let shape = SHAPES.iter().find(|s| s.name == name).unwrap_or_else(|| panic!("{name} is a kept shape"));
        Some((shape, steps, words))
    }).collect()
}

/// Whether a file is a recorded part or a final name the person sees (a
/// finish part, a role file and a placeholder hold no frame of theirs).
fn keeps_frames(path: &Path) -> bool {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    name.contains(".snapflare-rec") || !name.contains(".snapflare-")
}

/// Every frame of the recording still in a recorded part or a final.
fn lost_frames(fs: &FakeFs, frames: &[Vec<u8>]) -> Vec<String> {
    frames.iter().filter(|want| {
        !fs.files().any(|(path, f)| keeps_frames(path) && f.data.windows(want.len()).any(|w| w == want.as_slice()))
    }).map(|w| String::from_utf8_lossy(w).into_owned()).collect()
}

#[test]
fn every_inplace_first_run_traces_the_models_words() {
    for (shape, steps, words) in cases() {
        let ran = run_first(shape, None);
        assert_eq!(ran.words, words, "{}", shape.name);
        assert_eq!(ran.steps, steps, "{}", shape.name);
        assert!(lost_frames(&ran.fs, &ran.frames).is_empty(), "{}", shape.name);
        let quit = !shape.quits.is_empty();
        assert_eq!(ran.ended.as_ref().ok(), Some(&if quit { Outcome::Stopped } else { ran_answer(&ran) }), "{}", shape.name);
        if !quit {
            // a whole run leaves no work file and no entry
            let left: Vec<&PathBuf> = ran.fs.files().map(|(p, _)| p).filter(|p| p.to_string_lossy().contains(".snapflare-"))
                .collect();
            assert!(left.is_empty(), "{}: {left:?}", shape.name);
            assert!(ran.journal.entries.is_empty(), "{}", shape.name);
        }
    }
}

/// The answer a whole run sent.
fn ran_answer(ran: &Ran) -> Outcome {
    match &ran.ended {
        Ok(Outcome::Answered(a)) => Outcome::Answered(a.clone()),
        other => panic!("no answer: {other:?}"),
    }
}

#[test]
fn a_cut_before_any_first_run_step_keeps_every_frame() {
    let mut runs = 0;
    for (shape, steps, _) in cases() {
        for at in 0..steps {
            let modes = std::iter::once(Cut::Crash).chain(POWER.iter().map(|(_, k)| Cut::Power {
                deletes: k.deletes, creates: k.creates, renames: k.renames }));
            for cut in modes {
                let mut ran = run_first(shape, Some(at));
                assert!(ran.ended.is_err(), "{} cut at {at}: the run went on", shape.name);
                ran.fs.cut(cut);
                let lost = lost_frames(&ran.fs, &ran.frames);
                assert!(lost.is_empty(), "{} cut at {at} by {cut:?} ({}): lost {lost:?}", shape.name,
                        ran.ended.unwrap_err().name());
                runs += 1;
            }
        }
    }
    assert!(runs > 5000, "{runs}");
}

#[test]
fn a_two_piece_recording_answers_one_saved_naming_both() {
    let shape = SHAPES.iter().find(|s| s.name == "two pieces").unwrap();
    let ran = run_first(shape, None);
    assert_eq!(ran.words.iter().filter(|w| *w == "SendAnswer").count(), 1);
    let finished = |p: &str| SavedPiece { path: Some(Path::new("D").join(p)), kind: EndKind::Finished };
    assert_eq!(ran.ended.unwrap(), Outcome::Answered(Answer::Saved {
        pieces: vec![finished("S.mp4"), finished("S (2).mp4")], left: Vec::new() }));
    for name in ["S.mp4", "S (2).mp4"] {
        assert!(ran.fs.data(&Path::new("D").join(name)).is_some_and(|d| d.starts_with(b"FIN|")), "{name}");
    }
}

#[test]
fn a_countdowns_go_cuts_only_the_first_piece() {
    let shape = SHAPES.iter().find(|s| s.name == "two pieces").unwrap();
    let World { mut fs, mut entry, mut finish, .. } = world(shape);
    entry.go_us = Some(3_000_000);
    let mut journal = MemoryJournal::default();
    journal.entries.insert(entry.id.clone(), entry.clone());
    crash::reset();
    crash::start_run(None);
    let ended = Close::new(&mut fs, &mut journal, &mut finish, &mut NoPlacer, entry).run(&mut |_: &mut dyn CloseFs| {});
    crash::reset();
    assert!(matches!(ended, Outcome::Answered(_)), "{ended:?}");
    // the second piece keeps its first seconds
    assert_eq!(finish.gos, vec![(0, Some(std::time::Duration::from_secs(3))), (1, None)]);
}

#[test]
fn disk_full_keeps_the_mkv_with_its_notice() {
    let shape = SHAPES.iter().find(|s| s.name == "no room: the free-space end").unwrap();
    let ran = run_first(shape, None);
    let kept = |p: &str| SavedPiece { path: Some(Path::new("D").join(p)), kind: EndKind::FreeSpace };
    let answer = Answer::Saved { pieces: vec![kept("S.mkv"), kept("S (2).mkv")], left: Vec::new() };
    assert_eq!(ran.ended.as_ref().unwrap(), &Outcome::Answered(answer.clone()));
    // each part kept whole as its own MKV, the placeholder gone
    assert_eq!(ran.fs.data(&Path::new("D").join("S.mkv")), Some(&b"F0-0;"[..]));
    assert_eq!(ran.fs.data(&Path::new("D").join("S (2).mkv")), Some(&b"F0-1;"[..]));
    assert!(ran.fs.data(&Path::new("D").join("S.mp4")).is_none());
    let notice = saved_notice(&answer).expect("a notice");
    assert_eq!(notice, words_v::V_KEPT_LOSSLESS.replace("<name>", "S.mkv, S (2).mkv"));
}

#[test]
fn a_piece_that_fails_twice_ends_kept_as_mkv_and_the_other_finishes() {
    let shape = SHAPES.iter().find(|s| s.name == "raw MKV second piece (Keeping Move)").unwrap();
    let ran = run_first(shape, None);
    let Ok(Outcome::Answered(answer)) = &ran.ended else { panic!("{:?}", ran.ended) };
    assert_eq!(answer, &Answer::Saved { pieces: vec![
        SavedPiece { path: Some(Path::new("D").join("S.mp4")), kind: EndKind::Finished },
        SavedPiece { path: Some(Path::new("D").join("S (2).mkv")), kind: EndKind::RawMkv },
    ], left: Vec::new() });
    assert_eq!(saved_notice(answer), Some(words_v::V_SPLIT_MKV.replace("<name>", "S (2).mkv")));
}
