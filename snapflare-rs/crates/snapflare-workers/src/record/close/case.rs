//! The crash test's cases: one (shape, mode, plan) run as the crash model's
//! `run_case` runs it. The recording as its session left it; run A (the
//! first) and each later start cut at the plan's step, with the mode's cut
//! between them (a crash, or a power cut keeping some kinds of pending name
//! operation); after a run that goes to its end a power mode cuts once more
//! and starts again; then a start a week later. One trace runs across them
//! all.

use std::collections::{BTreeMap, BTreeSet};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};

use snapflare_core::record::journal::{
    with_ext, Entry, EntryPlace, FileRef, FinishFormat, GifHand, JournalFile, JournalPhase, KeepStep,
};
use snapflare_core::run::RunToken;

use super::crash::{self, Crash, Traced};
use super::drive::{Close, NoPlacer, Outcome};
use super::fake::{Adversaries, Cut, DestFs, Facts, FakeFs, Folder};
use super::first_run::{fake, part_bytes, tokened, FakeFinish};
use super::fs::CloseFs;
use super::journal::{JournalDir, JournalStore, Loaded};
use super::recover::Recovery;
use super::shapes::{Frames, Mode, Piece, Poison, Shape, Vanish};
use super::Step;

/// The model's runs A to H, then the third dead run W, the start a week
/// later X, and the claim listing's earlier runs Y and Z: tokens in the
/// same name order.
const RUNS: [u64; 8] = [0xa, 0xb, 0xc, 0xd, 0xe, 0xf, 0x10, 0x11];
const RUN_W: u64 = 0x20;
const RUN_X: u64 = 0x21;
const RUN_Y: u64 = 0x22;
const RUN_Z: u64 = 0x23;

fn tok(raw: u64) -> String { RunToken::from_raw(raw).to_string() }

// ---- the journal folder ------------------------------------------------------------------------------------------

/// A journal file as the fake folder holds it.
#[derive(Clone, Debug)]
enum JFile {
    File(JournalFile),
    /// Torn bytes.
    Torn,
    /// A later build's.
    Newer,
}

#[derive(Clone, Debug)]
enum JOp {
    Rename(String, String),
    Delete(String, JFile),
}

/// The state folder's `journal/`: each file written whole and synced, a
/// rename or delete durable only at the next write (whose folder sync
/// covers it), so a power cut can undo it.
#[derive(Default)]
pub(crate) struct FakeJournals {
    files: BTreeMap<String, JFile>,
    pending: Vec<JOp>,
    /// This run's own file.
    own: String,
    /// The runs whose writer still lives.
    live: BTreeSet<String>,
}

impl FakeJournals {
    fn own_file(&mut self) -> &mut JournalFile {
        let name = self.own.clone();
        let file = self.files.entry(name).or_insert_with(|| JFile::File(JournalFile { version: 1, ..JournalFile::default() }));
        if !matches!(file, JFile::File(_)) { *file = JFile::File(JournalFile { version: 1, ..JournalFile::default() }); }
        match file {
            JFile::File(f) => f,
            _ => unreachable!("made a file above"),
        }
    }

    fn own_read(&self) -> Option<&JournalFile> {
        match self.files.get(&self.own) {
            Some(JFile::File(f)) => Some(f),
            _ => None,
        }
    }

    /// The latest copy of every entry, by write count, across every file.
    fn latest(&self) -> BTreeMap<String, Entry> {
        let mut out: BTreeMap<String, Entry> = BTreeMap::new();
        for file in self.files.values() {
            let JFile::File(f) = file else { continue };
            for (id, e) in &f.entries {
                if out.get(id).is_none_or(|have| e.rev > have.rev) { out.insert(id.clone(), e.clone()); }
            }
        }
        out
    }

    /// A power cut: the renames and deletes no write made durable are
    /// undone, but the kinds it keeps.
    fn power(&mut self, renames: bool, deletes: bool) {
        for op in std::mem::take(&mut self.pending).into_iter().rev() {
            match op {
                JOp::Rename(from, to) if !renames => {
                    if !self.files.contains_key(&from) {
                        if let Some(f) = self.files.remove(&to) { self.files.insert(from, f); }
                    }
                }
                JOp::Delete(name, file) if !deletes => { self.files.entry(name).or_insert(file); }
                _ => {}
            }
        }
    }
}

impl JournalStore for FakeJournals {
    fn put(&mut self, id: &str, entry: Option<&Entry>) -> std::io::Result<()> {
        let file = self.own_file();
        match entry {
            Some(e) => { file.entries.insert(id.to_owned(), e.clone()); }
            None => { file.entries.remove(id); }
        }
        self.pending.clear();
        Ok(())
    }

    fn other_stems(&self, id: &str) -> Vec<PathBuf> {
        let mut out = Vec::new();
        for (name, file) in &self.files {
            let JFile::File(f) = file else { continue };
            for (k, e) in &f.entries {
                if *name == self.own && k == id { continue; }
                out.extend(e.stems());
            }
        }
        out
    }

    fn get(&self, id: &str) -> Option<Entry> { self.own_read().and_then(|f| f.entries.get(id).cloned()) }

    fn ids(&self) -> Vec<String> { self.own_read().map(|f| f.entries.keys().cloned().collect()).unwrap_or_default() }

    fn merge(&mut self, entries: Vec<Entry>) -> std::io::Result<()> {
        let file = self.own_file();
        for e in entries {
            match file.entries.get(&e.id) {
                Some(have) if have.rev >= e.rev => {}
                _ => { file.entries.insert(e.id.clone(), e); }
            }
        }
        self.pending.clear();
        Ok(())
    }
}

impl JournalDir for FakeJournals {
    fn names(&mut self) -> Vec<String> { self.files.keys().cloned().collect() }

    fn load(&mut self, name: &str) -> Loaded {
        match self.files.get(name) {
            Some(JFile::File(f)) => Loaded::File(f.clone()),
            Some(JFile::Newer) => Loaded::Newer,
            _ => Loaded::Unreadable,
        }
    }

    fn rename_no_replace(&mut self, from: &str, to: &str) -> bool {
        if !self.files.contains_key(from) || self.files.contains_key(to) { return false; }
        let f = self.files.remove(from).expect("checked above");
        self.files.insert(to.to_owned(), f);
        self.pending.push(JOp::Rename(from.to_owned(), to.to_owned()));
        true
    }

    fn remove(&mut self, name: &str) {
        if let Some(f) = self.files.remove(name) { self.pending.push(JOp::Delete(name.to_owned(), f)); }
    }

    fn writer_live(&mut self, owner: &str) -> bool { self.live.contains(owner) }

    fn own(&mut self) -> &mut dyn JournalStore { self }

    fn as_any(&mut self) -> Option<&mut dyn std::any::Any> { Some(self) }
}

fn fake_journals(dir: &mut dyn JournalDir) -> &mut FakeJournals {
    dir.as_any().and_then(|any| any.downcast_mut::<FakeJournals>()).expect("the fake journal folder")
}

/// A press of the record key before recovery's merge: the new recording's
/// claim picks the first stem no journal holds and no file starts with, and
/// makes its file there.
fn press(fs: &mut FakeFs, dir: &mut FakeJournals) {
    let mut taken: BTreeSet<PathBuf> = BTreeSet::new();
    for file in dir.files.values() {
        let JFile::File(f) = file else { continue };
        for e in f.entries.values() { taken.extend(e.stems()); }
    }
    for n in 2u32.. {
        let stem = Path::new("D").join(format!("S ({n})"));
        let head = format!("{}.", stem.display());
        let named = fs.files().any(|(p, _)| p.to_string_lossy().starts_with(&head));
        if taken.contains(&stem) || named { continue; }
        fs.foreign_file(&with_ext(&stem, ".mp4"));
        return;
    }
}

// ---- the world ---------------------------------------------------------------------------------------------------

/// One case's world: the volumes, the journal folder, the finish.
struct World {
    shape: &'static Shape,
    mode: Mode,
    fs: FakeFs,
    journals: FakeJournals,
    finish: FakeFinish,
    vanish_done: BTreeSet<(String, usize)>,
    /// Each part with frames, by its bytes.
    frames: Vec<Vec<u8>>,
    pressed: bool,
}

/// The final name the model's piece `i` takes when nothing collides.
fn final_of(base: &Path, i: usize) -> PathBuf {
    let name = base.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let stem = if i == 0 { name } else { format!("{name} ({})", i + 1) };
    base.with_file_name(format!("{stem}.mp4"))
}

fn id_of(n: u8) -> String { format!("{n:032x}") }

fn world(shape: &'static Shape, mode: Mode) -> World {
    let facts = Facts { kind: DestFs::Local, birth: shape.birth, ..Facts::default() };
    let adversaries = Adversaries { race: shape.race.to_vec(), busy: shape.busy.to_vec(),
                                    busy_push: shape.busy_push.to_vec(), fail_flush: shape.failsync.to_vec() };
    let mut fs = FakeFs::new(Path::new("S"), Path::new("W"), Path::new("D"), facts, adversaries);
    let mut journals = FakeJournals::default();
    let mut specs: Vec<(String, &str, &'static [Piece], u64)> = vec![(id_of(2), "S", shape.pieces, RUNS[0])];
    if !shape.pieces2.is_empty() { specs.push((id_of(1), "T", shape.pieces2, RUNS[0])); }
    if !shape.pieces3.is_empty() { specs.push((id_of(3), "U", shape.pieces3, RUN_W)); }
    let mut pieces_all = Vec::new();
    let mut piece_of = BTreeMap::new();
    let mut frames = Vec::new();
    for (id, base_name, pieces, owner) in specs {
        let run = RunToken::from_raw(owner);
        let base = Path::new("D").join(base_name);
        // a GIF recording reserves its `.gif` name, its parts beside it
        let gif = pieces.first().is_some_and(|p| p.gif).then_some(GifHand { fps: 15, ..GifHand::default() });
        let placeholder = with_ext(&base, if gif.is_some() { ".gif" } else { ".mp4" });
        fs.create_new(&placeholder).unwrap();
        let ph = FileRef::final_name(placeholder.clone(), Some(fs.identity(&placeholder).unwrap()));
        let mut plist = Vec::new();
        for (i, piece) in pieces.iter().enumerate() {
            let global = pieces_all.len();
            pieces_all.push(*piece);
            let mut parts = Vec::new();
            for k in 0..usize::from(piece.parts) {
                let mut name = placeholder.as_os_str().to_owned();
                name.push(format!(".{run}.snapflare-rec{}-{k}-part.mkv", i + 1));
                let path = PathBuf::from(name);
                fs.create_new(&path).unwrap();
                let bytes = part_bytes(piece.frames, global, k);
                fs.append(&path, &bytes).unwrap();
                fs.flush(&path).unwrap();
                let taken = piece.vanish == Vanish::MoveLive && k == 0;
                if piece.frames == Frames::Full && !taken { frames.push(bytes.clone()); }
                let mut r = FileRef::tokened(path.clone());
                r.id = Some(fs.identity(&path).unwrap());
                r.len = bytes.len() as u64;
                parts.push(r);
                piece_of.insert(path, global);
            }
            match piece.vanish {
                Vanish::Place => {
                    let mut fin = final_of(&base, i).into_os_string();
                    fin.push(format!(".{run}.snapflare-fin-part"));
                    fs.vanish_on(Step::RecordPlacing, PathBuf::from(fin));
                }
                Vanish::MoveLive => fs.vanish_on(Step::KeepMove, parts[0].path.clone()),
                _ => {}
            }
            plist.push(parts);
        }
        let entry = Entry {
            id: id.clone(), run, format: FinishFormat::Mp4, fps: 30, go_us: None, kbps: 160, base,
            place: EntryPlace::InPlace, phase: JournalPhase::Remuxing, cur: 0, pieces: plist, placeholder: Some(ph),
            part: None, roles: Vec::new(), final_path: None, final_id: None, piece_stem: None, attempts: 0,
            scan: false, interrupted: false, redo: 0, gone: 0, placed: Vec::new(), work_deleted: Vec::new(),
            undeleted: Vec::new(), parked: None, keeping: None, staged: None, any_video: false, left: Vec::new(),
            answer: None, delivered: false, rev: 1, starts: 0, gif,
        };
        journals.own = format!("{run}.json");
        journals.put(&id, Some(&entry)).unwrap();
    }
    fs.sync_folder(Folder::Dest).unwrap();
    if shape.plants {
        let (y, z) = (tok(RUN_Y), tok(RUN_Z));
        journals.files.insert(format!("{y}.bad-1.json"), JFile::Torn);
        journals.files.insert(format!("{y}.json.tmp"), JFile::Torn);
        journals.files.insert(format!("{z}.json"), JFile::Newer);
    }
    if shape.survivor { journals.live.insert(tok(RUNS[0])); }
    let _ = tokened;
    let finish = FakeFinish { pieces: pieces_all, piece_of, failed_once: BTreeSet::new(), quit: !shape.quits.is_empty(),
                              gos: Vec::new() };
    World { shape, mode, fs, journals, finish, vanish_done: BTreeSet::new(), frames, pressed: false }
}

impl World {
    /// The cut that ended run `r` (by a crash point, our own stop, or after
    /// a whole run in a power mode), and what happens while we are down.
    fn crash(&mut self, r: usize, quit: bool) {
        if quit {
            self.fs.cut(Cut::Quit);
        } else {
            match self.mode {
                Mode::Power(k) => {
                    self.fs.cut(Cut::Power { deletes: k.deletes, creates: k.creates, renames: k.renames });
                    self.journals.power(k.renames, k.deletes);
                }
                Mode::Server => { self.fs.cut(Cut::Server); }
                Mode::Restart => { self.fs.cut(Cut::Restart); }
                Mode::Crash => { self.fs.cut(Cut::Crash); }
            }
        }
        if r == 0 && self.shape.away && !quit { self.fs.go_away(); }
        let latest = self.journals.latest();
        for (id, e) in &latest {
            let Some(spec) = e.pieces.get(e.cur).and(self.spec_piece(id, e.cur)) else { continue };
            if spec.vanish == Vanish::RestartMove && e.phase == JournalPhase::Keeping
                && !self.vanish_done.contains(&(id.clone(), e.cur)) {
                let Some(k) = &e.keeping else { continue };
                if let Some(KeepStep::Move { from, .. }) = k.steps.get(k.next) {
                    if self.fs.exists(&from.path).unwrap_or(false) {
                        // (another program's loss, not ours)
                        if let Some(data) = self.fs.data(&from.path) {
                            let data = data.to_vec();
                            self.frames.retain(|f| *f != data);
                        }
                        self.fs.other_deletes(&from.path);
                        self.vanish_done.insert((id.clone(), e.cur));
                    }
                }
            }
        }
        if self.shape.foreign && !quit { self.foreign_takes(&latest); }
    }

    fn spec_piece(&self, id: &str, cur: usize) -> Option<Piece> {
        let pieces = if *id == id_of(2) { self.shape.pieces } else if *id == id_of(1) { self.shape.pieces2 } else {
            self.shape.pieces3
        };
        pieces.get(cur).copied()
    }

    /// Another computer makes its own empty file at each free final name
    /// the journal names but has not made yet.
    fn foreign_takes(&mut self, latest: &BTreeMap<String, Entry>) {
        let mut names = BTreeSet::new();
        for e in latest.values() {
            if let Some(ps) = &e.piece_stem { names.insert(e.final_of(&ps.stem)); }
            if let Some(f) = &e.final_path { names.insert(f.clone()); }
            if let Some(k) = &e.keeping {
                for s in &k.steps {
                    if let KeepStep::Move { to, .. } | KeepStep::Copy { to, .. } = s { names.insert(to.clone()); }
                }
            }
        }
        if self.fs.is_away() { return; }
        for n in names {
            let tokened = n.to_string_lossy().contains(".snapflare-");
            if !tokened && !self.fs.exists(&n).unwrap_or(true) { self.fs.foreign_file(&n); }
        }
    }
}

/// How one run ended.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Ended {
    Done,
    Crash,
    Quit,
}

fn ended<T>(got: std::thread::Result<T>) -> Result<T, ()> {
    got.map_err(|panic| match panic.downcast::<Crash>() {
        Ok(_) => (),
        Err(other) => std::panic::resume_unwind(other),
    })
}

/// Time passing between two pushes: a stuck child lets go, and so does a
/// holder met in this push; at a later start the volume comes back.
fn push_end(fs: &mut dyn CloseFs, later: bool) {
    let fake = fake(fs);
    fake.cut(Cut::Quit);
    fake.end_push();
    if later { fake.come_back(); }
}

/// The first run: the session's own close of its entry.
fn first_run(w: &mut World, cut: Option<usize>) -> Ended {
    crash::start_run(cut);
    w.journals.own = format!("{}.json", tok(RUNS[0]));
    let Some(entry) = w.journals.get(&id_of(2)) else { return Ended::Done };
    let World { fs, journals, finish, .. } = w;
    let got = catch_unwind(AssertUnwindSafe(|| {
        let mut placer = NoPlacer;
        let mut close = Close::new(fs, journals, finish, &mut placer, entry);
        close.run(&mut |fs: &mut dyn CloseFs| push_end(fs, false))
    }));
    match ended(got) {
        Ok(Outcome::Stopped) => Ended::Quit,
        Ok(_) => Ended::Done,
        Err(()) => Ended::Crash,
    }
}

/// A later start: the recovery of every dead run's entries.
fn later_run(w: &mut World, run: u64, cut: Option<usize>) -> Ended {
    crash::start_run(cut);
    w.journals.own = format!("{}.json", tok(run));
    let pressing = w.shape.press && !w.pressed;
    w.pressed |= pressing;
    let World { fs, journals, finish, .. } = w;
    let got = catch_unwind(AssertUnwindSafe(|| {
        let mut placer = NoPlacer;
        let mut rec = Recovery::new(fs, journals, finish, &mut placer, RunToken::from_raw(run));
        let mut before = |fs: &mut dyn CloseFs, dir: &mut dyn JournalDir| {
            if pressing { press(fake(fs), fake_journals(dir)); }
        };
        let mut between = |fs: &mut dyn CloseFs, dir: &mut dyn JournalDir| {
            push_end(fs, true);
            // the survivor's recorder ends
            fake_journals(dir).live.clear();
        };
        rec.run(&mut before, &mut between);
        rec.stopped()
    }));
    match ended(got) {
        Ok(true) => Ended::Quit,
        Ok(false) => Ended::Done,
        Err(()) => Ended::Crash,
    }
}

/// One case's trace, each run's step count, and what its checks found.
pub(crate) struct Ran {
    pub trace: Vec<Traced>,
    pub steps: Vec<usize>,
    pub problems: Vec<String>,
}

/// Whether a file is a recorded part or a final name the person sees.
fn keeps_frames(path: &Path) -> bool {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    name.contains(".snapflare-rec") || !name.contains(".snapflare-")
}

/// Runs one case as the model's `run_case` does.
pub(crate) fn run_case(shape: &'static Shape, mode: Mode, plan: &[Option<usize>]) -> Ran {
    crash::reset();
    if let Some(p) = shape.poison {
        crash::poison(match p {
            Poison::PerPiece(s) => crash::Poison::PerPiece(s),
            Poison::Times(s, n) => crash::Poison::Times(s, n),
        });
    }
    let mut w = world(shape, mode);
    let cuts = !matches!(mode, Mode::Crash);
    let mut cut_done = false;
    let r0 = usize::from(shape.survivor || shape.plants);
    let mut steps = Vec::new();
    let mut r = r0;
    while r < RUNS.len() {
        let cut = plan.get(r - r0).copied().flatten();
        let outcome = if r == 0 { first_run(&mut w, cut) } else { later_run(&mut w, RUNS[r], cut) };
        steps.push(crash::steps());
        match outcome {
            Ended::Crash => w.crash(r, false),
            Ended::Quit => w.crash(r, true),
            Ended::Done if cuts && !cut_done => {
                cut_done = true;
                w.crash(r, false);
            }
            Ended::Done => break,
        }
        r += 1;
    }
    w.fs.come_back();
    w.journals.live.clear();
    later_run(&mut w, RUN_X, None);
    let trace = crash::take_trace();
    crash::reset();
    let mut problems = Vec::new();
    for want in &w.frames {
        let kept = w.fs.files().any(|(path, f)| keeps_frames(path) && f.data.windows(want.len()).any(|x| x == want.as_slice()));
        if !kept { problems.push(format!("lost the frames {}", String::from_utf8_lossy(want))); }
    }
    Ran { trace, steps, problems }
}

/// A recording whose drive is unplugged at a start parks on the missing
/// folder and waits for the next start: the start pushes it once, never
/// the 8 pushes 5 s apart, and keeps its entry. Once the drive is back
/// it goes again at the next push.
#[test]
fn an_unplugged_drive_costs_a_start_one_push() {
    use snapflare_core::record::journal::Parked;
    let mut fs = FakeFs::new(Path::new("S"), Path::new("W"), Path::new("D"), Facts::default(), Adversaries::default());
    fs.go_away();
    let base = Path::new("D").join("S");
    let part = FileRef::tokened(PathBuf::from(format!("{}.mkv", tokened(&with_ext(&base, ".mp4"), "rec1-part").display())));
    let entry = Entry {
        id: id_of(1), run: RunToken::from_raw(RUNS[0]), format: FinishFormat::Mp4, fps: 30, go_us: None, kbps: 160,
        base, place: EntryPlace::InPlace, phase: JournalPhase::Remuxing, cur: 0, pieces: vec![vec![part]],
        placeholder: None, part: None, roles: Vec::new(), final_path: None, final_id: None, piece_stem: None,
        attempts: 0, scan: false, interrupted: false, redo: 0, gone: 0, placed: Vec::new(), work_deleted: Vec::new(),
        undeleted: Vec::new(), parked: Some(Parked::FolderMissing), keeping: None, staged: None, any_video: false,
        left: Vec::new(), answer: None, delivered: false, rev: 1, starts: 0, gif: None,
    };
    let mut dead = JournalFile { version: 1, ..JournalFile::default() };
    dead.entries.insert(entry.id.clone(), entry.clone());
    let mut journals = FakeJournals { own: format!("{}.json", tok(RUNS[1])), ..FakeJournals::default() };
    journals.files.insert(format!("{}.json", tok(RUNS[0])), JFile::File(dead));
    let mut finish = FakeFinish { pieces: Vec::new(), piece_of: BTreeMap::new(), failed_once: BTreeSet::new(), quit: false,
                                  gos: Vec::new() };
    let mut placer = NoPlacer;
    crash::reset();
    crash::start_run(None);
    let mut pushes = 0;
    {
        let mut rec = Recovery::new(&mut fs, &mut journals, &mut finish, &mut placer, RunToken::from_raw(RUNS[1]));
        rec.run(&mut |_: &mut dyn CloseFs, _: &mut dyn JournalDir| {},
                &mut |_: &mut dyn CloseFs, _: &mut dyn JournalDir| pushes += 1);
    }
    assert_eq!(pushes, 1, "no wait for a drive that is still away");
    assert_eq!(journals.get(&entry.id).and_then(|e| e.parked), Some(Parked::FolderMissing), "kept for the next start");
    // the drive back within the pushes: it goes again
    let mut back = 0;
    {
        let mut rec = Recovery::new(&mut fs, &mut journals, &mut finish, &mut placer, RunToken::from_raw(RUNS[1]));
        rec.run(&mut |_: &mut dyn CloseFs, _: &mut dyn JournalDir| {}, &mut |fs: &mut dyn CloseFs, _: &mut dyn JournalDir| {
            back += 1;
            fake(fs).come_back();
        });
    }
    crash::reset();
    assert!(back > 1, "{back}");
}
