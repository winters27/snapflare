//! A later start's recovery: every dead run's journal file claimed (renamed
//! to this run's name with no replace, merged by write count, then
//! deleted), and each entry's close resumed from what its journal says, in
//! pushes until nothing waits. An entry whose starts keep crashing before it
//! moves on is left alone at the third, and one whose files are all gone is
//! left alone at once, its answer naming what is still there.
//!
//! The steps and their order are the crash model's `process`, `claims`,
//! `claim_one` and `recover_start`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use snapflare_core::log;
use snapflare_core::record::journal::{Answer, Entry, EntryPlace, FileRef, JournalPhase, KeepStep, Parked};
use snapflare_core::run::RunToken;

use super::drive::{Close, Placer};
use super::finish::Finisher;
use super::fs::CloseFs;
use super::journal::{JournalDir, Loaded};
use super::{step, Step};

/// Pushes one start gives its entries.
const PUSHES: usize = 8;

/// Starts in a row that crashed before an entry moved on, after which it
/// is left alone.
const LEFT_ALONE_AT: u8 = 3;

/// A journal file's name read: a plain `<run>.json`, a claimed
/// `<claimer>~<run>.json`, or a torn temp; its owner is the run whose files
/// it holds now, and its rest the name a claim keeps.
#[derive(Debug, PartialEq, Eq)]
enum JName {
    Json { owner: String, rest: String },
    Temp { owner: String, rest: String },
}

/// A run token as a journal name writes it.
fn is_token(s: &str) -> bool { s.len() == 16 && s.bytes().all(|b| b.is_ascii_hexdigit()) }

fn parse_name(name: &str) -> Option<JName> {
    let (base, temp) = if let Some(b) = name.strip_suffix(".json.tmp") {
        (b, true)
    } else {
        (name.strip_suffix(".json")?, false)
    };
    let parts: Vec<&str> = base.split('~').collect();
    if parts.len() > 2 || !parts.iter().all(|p| is_token(p)) { return None; }
    let owner = parts[0].to_owned();
    let last = parts[parts.len() - 1];
    Some(if temp {
        JName::Temp { owner, rest: format!("{last}.json.tmp") }
    } else {
        JName::Json { owner, rest: format!("{last}.json") }
    })
}

/// What a start told the person beyond each entry's own answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    /// A later build's journal was found and kept unread.
    Newer,
}

/// One later start's recovery.
pub struct Recovery<'a> {
    pub fs: &'a mut dyn CloseFs,
    pub dir: &'a mut dyn JournalDir,
    pub finisher: &'a mut dyn Finisher,
    pub placer: &'a mut dyn Placer,
    pub run: RunToken,
    known: BTreeSet<String>,
    started: BTreeSet<String>,
    /// A live writer's journal files and their entries, judged again at
    /// each push.
    waiting: BTreeMap<String, Vec<String>>,
    sent: BTreeSet<String>,
    stopped: bool,
    /// Each answer this start sent, in order.
    pub answers: Vec<(String, Answer)>,
    pub notices: Vec<Notice>,
}

/// Every file an entry names from its piece in hand on.
pub(crate) fn live_refs(e: &Entry) -> Vec<FileRef> {
    let mut out: Vec<FileRef> = e.pieces.iter().skip(e.cur).flatten().cloned().collect();
    out.extend(e.part.clone());
    out.extend(e.roles.iter().cloned());
    out.extend(e.work_deleted.iter().cloned());
    out.extend(e.undeleted.iter().cloned());
    out.extend(e.placeholder.clone());
    out.extend(e.piece_stem.as_ref().and_then(|ps| ps.hold.clone()));
    if let Some(k) = &e.keeping {
        for s in &k.steps {
            match s {
                KeepStep::Move { from, .. } | KeepStep::Copy { from, .. } => out.push(from.clone()),
                KeepStep::Delete { file } => out.push(file.clone()),
            }
        }
    }
    out
}

impl<'a> Recovery<'a> {
    pub fn new(fs: &'a mut dyn CloseFs, dir: &'a mut dyn JournalDir, finisher: &'a mut dyn Finisher,
               placer: &'a mut dyn Placer, run: RunToken) -> Recovery<'a> {
        Recovery { fs, dir, finisher, placer, run, known: BTreeSet::new(), started: BTreeSet::new(),
                   waiting: BTreeMap::new(), sent: BTreeSet::new(), stopped: false, answers: Vec::new(),
                   notices: Vec::new() }
    }

    /// Whether our own stop cut the recovery.
    pub fn stopped(&self) -> bool { self.stopped }

    fn st(&mut self, s: Step) {
        step(s, None);
        self.fs.at_step(s);
    }

    /// The whole recovery: `before` runs before the claims (a test's press
    /// of the record key), `between` between two pushes (time passing).
    pub fn run(&mut self, before: &mut dyn FnMut(&mut dyn CloseFs, &mut dyn JournalDir),
               between: &mut dyn FnMut(&mut dyn CloseFs, &mut dyn JournalDir)) {
        before(&mut *self.fs, &mut *self.dir);
        self.claims();
        // An entry this run wrote itself is a recording of this run still
        // going (or handed to its finish queue): never recovery's.
        let run = self.run;
        let ids: Vec<String> = self.dir.own().ids().into_iter()
            .filter(|id| self.dir.own().get(id).is_none_or(|e| e.run != run)).collect();
        self.known.extend(ids.iter().cloned());
        let mut todo: Vec<String> = ids.into_iter().filter(|id| self.known.contains(id)).collect();
        for _ in 0..PUSHES {
            for id in todo.clone() {
                if self.dir.own().get(&id).is_none() { continue; }
                if self.started.insert(id.clone()) && self.recover_start(&id) == Start::Skip { continue; }
                self.drive(&id);
                if self.stopped { return; }
            }
            between(&mut *self.fs, &mut *self.dir);
            todo.clear();
            for (name, ids) in std::mem::take(&mut self.waiting) {
                let mut keep = false;
                for id in &ids {
                    match self.finish_claim(&name, id) {
                        Claimed::Live => keep = true,
                        Claimed::Done => {
                            if self.dir.own().get(id).is_some() && self.known.contains(id) && !todo.contains(id) {
                                todo.push(id.clone());
                            }
                        }
                    }
                }
                if keep && self.dir.names().contains(&name) { self.waiting.insert(name, ids); }
            }
            for id in self.dir.own().ids() {
                if todo.contains(&id) || !self.known.contains(&id) { continue; }
                let Some(e) = self.dir.own().get(&id) else { continue };
                if !self.started.contains(&id) || self.waits(&e) { todo.push(id); }
            }
            if todo.is_empty() && self.waiting.is_empty() { break; }
        }
    }

    /// An entry that parked, left something to delete, or has an answer not
    /// yet delivered goes again at the next push.
    fn waits(&mut self, e: &Entry) -> bool {
        // (a park on the person's answer waits for it, or for the next start)
        if e.parked.is_some_and(|p| p.on_person()) { return false; }
        // (a drive still unplugged is not back within the pushes: its files
        // wait for the next start, so the start spends no 40 s on it)
        if e.parked == Some(Parked::FolderMissing) {
            let folder = e.base.parent().map(Path::to_path_buf).unwrap_or_default();
            if !self.fs.reachable(&folder) { return false; }
        }
        if e.parked.is_some() || !e.undeleted.is_empty() || (e.answer.is_some() && !e.delivered) { return true; }
        let mut close = self.close(e.clone());
        e.work_deleted.iter().any(|r| close.owns(r))
    }

    fn close(&mut self, e: Entry) -> Close<'_> {
        Close::new(&mut *self.fs, self.dir.own(), &mut *self.finisher, &mut *self.placer, e)
    }

    /// One job of the entry.
    fn drive(&mut self, id: &str) {
        let Some(e) = self.dir.own().get(id) else { return };
        let already = self.sent.contains(id);
        let mut close = self.close(e);
        close.already_sent = already;
        if let Err(why) = close.job() { log!("snapflare: a recording's close stopped: {why}"); }
        let answered = close.answered().cloned();
        let stopped = close.stopped();
        if let Some(answer) = answered {
            self.sent.insert(id.to_owned());
            self.answers.push((id.to_owned(), answer));
        }
        if stopped { self.stopped = true; }
    }

    // ---- the claims --------------------------------------------------------------------------------------------

    /// Each dead run's journal file claimed and merged, a torn temp claimed
    /// and deleted; a live writer's entries wait.
    fn claims(&mut self) {
        let own = self.run.to_string();
        for name in self.dir.names() {
            let Some(parsed) = parse_name(&name) else { continue };
            let (owner, rest, temp) = match parsed {
                JName::Json { owner, rest } => (owner, rest, false),
                JName::Temp { owner, rest } => (owner, rest, true),
            };
            if owner == own { continue; }
            if self.dir.writer_live(&owner) {
                if !temp {
                    if let Loaded::File(f) = self.dir.load(&name) {
                        self.waiting.insert(name, f.entries.keys().cloned().collect());
                    }
                }
                continue;
            }
            if temp {
                self.st(Step::ClaimTemp);
                let to = format!("{own}~{rest}");
                if !self.dir.rename_no_replace(&name, &to) { continue; }
                self.st(Step::DeleteTemp);
                self.dir.remove(&to);
                continue;
            }
            if let Some(merged) = self.claim_one(&name, &rest) { self.known.extend(merged); }
        }
    }

    /// One dead run's journal file: claimed, merged by one write, deleted.
    /// `None` when another start claimed it first.
    fn claim_one(&mut self, name: &str, rest: &str) -> Option<Vec<String>> {
        self.st(Step::ClaimJournal);
        let to = format!("{}~{rest}", self.run);
        if !self.dir.rename_no_replace(name, &to) { return None; }
        let file = match self.dir.load(&to) {
            Loaded::File(file) => file,
            Loaded::Newer => {
                self.notices.push(Notice::Newer);
                return Some(Vec::new());
            }
            Loaded::Unreadable => {
                log!("snapflare: an unreadable recording journal {to} is kept as it is");
                return Some(Vec::new());
            }
        };
        self.st(Step::MergeJournal);
        let ids: Vec<String> = file.entries.keys().cloned().collect();
        if let Err(why) = self.dir.own().merge(file.entries.into_values().collect()) {
            log!("snapflare: a dead run's recordings could not be merged: {why}");
            return Some(Vec::new());
        }
        self.st(Step::DeleteClaimed);
        self.dir.remove(&to);
        Some(ids)
    }

    /// A live writer's file judged again: dead now, it is claimed.
    fn finish_claim(&mut self, name: &str, id: &str) -> Claimed {
        if self.dir.names().iter().any(|n| n == name) {
            let Some(JName::Json { owner, rest }) = parse_name(name) else { return Claimed::Done };
            if self.dir.writer_live(&owner) { return Claimed::Live; }
            if let Some(merged) = self.claim_one(name, &rest) { self.known.extend(merged); }
            return Claimed::Done;
        }
        if self.dir.own().get(id).is_some() { self.known.insert(id.to_owned()); }
        Claimed::Done
    }

    // ---- each entry's start ------------------------------------------------------------------------------------

    /// The start of an entry's recovery: counted (the third crashed start
    /// in a row leaves it alone), and an entry whose files are all gone left
    /// alone.
    fn recover_start(&mut self, id: &str) -> Start {
        let Some(e) = self.dir.own().get(id) else { return Start::Skip };
        if matches!(e.place, EntryPlace::InPlace) {
            let folder = e.base.parent().map(Path::to_path_buf).unwrap_or_default();
            // (its job parks it until the volume is back)
            if !self.fs.reachable(&folder) { return Start::Go; }
        }
        let person = e.parked.is_some_and(|p| p.on_person());
        if e.answer.is_none() && e.phase != JournalPhase::LeftAlone && !e.interrupted && !person {
            let mut close = self.close(e);
            if let Err(why) = close.write(Step::CountRecoveryStart, |x| x.starts = x.starts.saturating_add(1)) {
                log!("snapflare: a recording's recovery start was not written: {why}");
                return Start::Skip;
            }
            let Some(e) = self.dir.own().get(id) else { return Start::Skip };
            if e.starts >= LEFT_ALONE_AT {
                self.left_alone(e);
                return Start::Go;
            }
        }
        let Some(e) = self.dir.own().get(id) else { return Start::Go };
        if e.answer.is_none() && e.phase != JournalPhase::LeftAlone && self.all_gone(&e) { self.left_alone(e); }
        Start::Go
    }

    /// Every file the entry names is gone, though its parts were journaled
    /// with bytes.
    fn all_gone(&mut self, e: &Entry) -> bool {
        let listed = |r: &FileRef| e.work_deleted.iter().any(|w| w.same(r));
        let any_bytes = e.pieces.iter().skip(e.cur).flatten().any(|r| r.len > 0 && !listed(r));
        if !any_bytes { return false; }
        let refs = live_refs(e);
        let mut close = self.close(e.clone());
        !refs.iter().any(|r| close.owns(r))
    }

    /// The entry left alone, its answer naming every file of it still there.
    fn left_alone(&mut self, e: Entry) {
        let refs = live_refs(&e);
        let mut extra: Vec<PathBuf> = e.final_path.iter().cloned().collect();
        extra.extend(e.left.iter().cloned());
        extra.extend(e.placed.iter().filter_map(|p| p.path.clone()));
        let mut close = self.close(e);
        let mut files: Vec<PathBuf> = Vec::new();
        for r in refs {
            if close.there(&r.path) && !files.contains(&r.path) { files.push(r.path); }
        }
        for p in extra {
            if close.there(&p) && !files.contains(&p) { files.push(p); }
        }
        files.sort();
        if let Err(why) = close.write(Step::RecordLeftAlone, |x| {
            x.answer = Some(Answer::LeftAlone { files });
            x.phase = JournalPhase::LeftAlone;
        }) {
            log!("snapflare: a recording could not be left alone: {why}");
        }
    }
}

/// The staged placement through M's `place_staged`.
#[cfg(windows)]
pub struct StagedPlacer<'a> {
    pub state: &'a snapflare_platform::child_api::StateDir,
    pub exit: &'a snapflare_platform::child_api::ExitFlag,
    pub run: RunToken,
}

#[cfg(windows)]
impl Placer for StagedPlacer<'_> {
    fn place(&mut self, src: &Path, target: &snapflare_core::run::StagedTarget, log: &mut dyn crate::files::PlaceLog)
        -> snapflare_core::run::PlaceAnswer {
        let src = snapflare_core::run::OwnPath::from_parts(src.to_path_buf(), self.run);
        crate::files::place_staged(self.state, self.exit, &src, target, log, &mut crate::files::Sha256Judge, None)
    }

    /// Network, Virtual and Unlisted destinations prove no delete: the
    /// names go in a place record first, and each start deletes them again.
    fn list(&mut self, target: &snapflare_core::run::StagedTarget, deleted: Vec<snapflare_core::run::Deleted>) {
        use snapflare_core::run::{DestKind, PlaceRecord, WallTime};
        if !matches!(target.dest.kind, DestKind::Network { .. } | DestKind::Virtual | DestKind::Unlisted) { return; }
        let record = PlaceRecord {
            dest: target.dest.id.clone(), folder_rel: target.dest.rel.clone(), deleted, written: WallTime::now(),
            boot: crate::state::boot_read(), clean_passes: 0,
        };
        if let Err(e) = crate::state::write_place_record(self.state, &record) {
            log!("snapflare: a discarded recording's names were not listed: {e}");
        }
    }
}

/// A busy or offline entry is pushed again after this, within the start.
#[cfg(windows)]
const PUSH_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// The recovery at this run's start, on the real volumes, through our own
/// FFmpeg: every recording a dead run left unfinished is finished, kept as
/// MKV or left alone. Answers each recording's answer, in order. Runs on a
/// worker thread; `exit` (Quit) stops it between steps, the files kept for
/// the next start.
#[cfg(windows)]
pub fn at_start(state: &snapflare_platform::child_api::StateDir, run: RunToken,
                ffmpeg: snapflare_platform::child_api::VerifiedFfmpeg, exit: &snapflare_platform::child_api::ExitFlag)
    -> Vec<(String, Answer)> {
    use crate::state::StateSub;
    let mut fs = super::fs::RealFs::new(exit);
    let mut dir = match super::journal::RealJournalDir::at(state.path().join(StateSub::Journal.folder()), run) {
        Ok(dir) => dir,
        Err(why) => {
            log!("snapflare: the recording journal can't be read: {why}");
            return Vec::new();
        }
    };
    let stop = || exit.is_set();
    let scratch = state.path().join(StateSub::RecWork.folder()).join(run.to_string());
    let mut finisher = super::finish::FfmpegFinisher::new(ffmpeg, 30, 160, scratch, &stop);
    let mut placer = StagedPlacer { state, exit, run };
    let mut rec = Recovery::new(&mut fs, &mut dir, &mut finisher, &mut placer, run);
    rec.run(&mut |_, _| {}, &mut |_, dir: &mut dyn JournalDir| {
        // only an entry still journaled can wait for another push (this
        // run's own recordings are not recovery's)
        let own = dir.own();
        if own.ids().iter().filter_map(|id| own.get(id)).all(|e| e.run == run) { return; }
        let until = std::time::Instant::now() + PUSH_WAIT;
        while std::time::Instant::now() < until && !exit.is_set() {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    });
    rec.answers
}

/// The `Remux` job at each start: the recovery, then the entries that wait
/// on the person named, the place records' deletes repeated, each held
/// copy's drive that is there released (an equal read-back only) and the
/// copies whose drive stays away counted. Its answer is one notice each.
pub fn remux_job(_t: &snapflare_platform::wake::WorkerToken, job: snapflare_platform::jobs::RemuxJob) {
    #[cfg(not(windows))]
    let answer = snapflare_platform::jobs::RemuxAnswer::default();
    #[cfg(windows)]
    use snapflare_platform::jobs::{FinishAnswer, RemuxAnswer, RemuxWhat};
    #[cfg(windows)]
    let answer = match (job.what, crate::record::env()) {
        (RemuxWhat::AtStart, Some(env)) => start_pass(&env.state, env.run, &job.exit),
        // The finish queue's close of one recording.
        (RemuxWhat::Finish { entry }, Some(env)) => {
            let (finished, parked) = super::queue::finish_with_ffmpeg(&env.state, env.run, entry, &job.exit, &job.cancel);
            RemuxAnswer { finished: Some(finished), parked: parked.into_iter().collect(), ..RemuxAnswer::default() }
        }
        // The person's pick on a recording parked on them.
        (RemuxWhat::Act { entry, action }, Some(env)) => act(&env.state, env.run, entry, action, &job.exit),
        (RemuxWhat::AtStart | RemuxWhat::Act { .. }, None) => RemuxAnswer::default(),
        (RemuxWhat::Finish { .. }, None) => RemuxAnswer {
            finished: Some(FinishAnswer::Kept { words: "Snapflare has no state folder this run".into() }),
            ..RemuxAnswer::default()
        },
    };
    let _ = job.answer.send(answer);
}

/// The start's notices, the recordings that wait on the person, and the
/// held copies' notices again as they are, for the person's picks on them.
#[cfg(windows)]
fn start_pass(state: &snapflare_platform::child_api::StateDir, run: RunToken,
              exit: &snapflare_platform::child_api::ExitFlag) -> snapflare_platform::jobs::RemuxAnswer {
    let mut answer = snapflare_platform::jobs::RemuxAnswer::default();
    answer.notices = start_notices(state, run, exit, &mut answer.held, &mut answer.parked);
    answer
}

#[cfg(windows)]
fn start_notices(state: &snapflare_platform::child_api::StateDir, run: RunToken,
                 exit: &snapflare_platform::child_api::ExitFlag, held: &mut Vec<snapflare_core::run::HeldNotice>,
                 parked: &mut Vec<snapflare_platform::jobs::ParkedRec>) -> Vec<(String, String)> {
    use super::journal::{JournalStore as _, RealJournal};
    use crate::state::StateSub;
    let mut out = Vec::new();
    match crate::ffmpeg::verify() {
        Ok(ffmpeg) => out.extend(at_start(state, run, ffmpeg, exit).iter().filter_map(|(_, a)| answer_words(a))),
        Err(why) => log!("snapflare: the recordings left unfinished wait for a working FFmpeg: {why:?}"),
    }
    if let Ok(own) = RealJournal::at(state.path().join(StateSub::Journal.folder()).join(format!("{run}.json"))) {
        let waiting: Vec<_> = own.ids().iter().filter_map(|id| own.get(id)).filter_map(|e| parked_rec(&e)).collect();
        out.extend(waiting.iter().map(|p| (PARKED_TITLE.to_owned(), p.words.clone())));
        parked.extend(waiting);
    }
    // The copies told at an earlier start keep their picks.
    held.extend(crate::state::told_again(state));
    if exit.is_set() { return out; }
    let repeated = crate::state::repeat_deletes(state);
    if repeated > 0 { log!("snapflare: {repeated} leftover names deleted again"); }
    let mut volumes = Vec::new();
    for (_, r) in crate::state::held_records(state) {
        if r.state == snapflare_core::run::HeldState::Held && !volumes.contains(&r.dest) { volumes.push(r.dest); }
    }
    for volume in volumes {
        if exit.is_set() { return out; }
        let told = crate::state::release_held(state, exit, &volume);
        out.extend(told.iter().map(held_words));
        held.extend(told);
    }
    let unseen = crate::held::unseen(state);
    out.extend(unseen.iter().map(held_words));
    held.extend(unseen);
    out
}

fn file_name(path: &Path) -> String { path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default() }

/// A recovered recording's notice; none for one too short to keep.
pub fn answer_words(answer: &Answer) -> Option<(String, String)> {
    use snapflare_core::record::contract::words_v;
    match answer {
        Answer::Saved { pieces, .. } => {
            let names: Vec<String> = pieces.iter().filter_map(|p| p.path.as_deref()).map(file_name).collect();
            let mut body = names.join(", ");
            if let Some(more) = snapflare_core::record::journal::saved_notice(answer) { body = format!("{body}\n{more}"); }
            Some(("Snapflare: an earlier recording is saved".to_owned(), body))
        }
        Answer::LeftAlone { files } => {
            let names: Vec<String> = files.iter().map(|p| p.display().to_string()).collect();
            Some(("Snapflare: an earlier recording".to_owned(), words_v::V_LEFT_FILES.replace("<files>", &names.join(", "))))
        }
        Answer::TooShort | Answer::NoFrames => None,
    }
}

/// The title of a parked recording's notice.
pub const PARKED_TITLE: &str = "Snapflare: a recording is kept on this computer";

/// An entry parked on the person's answer, as the attention row lists it
/// and its notice says it.
pub fn parked_rec(e: &Entry) -> Option<snapflare_platform::jobs::ParkedRec> {
    use snapflare_core::record::contract::{words, RecId, WaitWhy};
    use snapflare_core::record::journal::Parked;
    let EntryPlace::Staged { target, .. } = &e.place else { return None };
    // the file the piece in hand places: a kept MKV's copy, or the finished piece
    let at = match (&e.keeping, e.phase) {
        (Some(k), JournalPhase::Keeping) => match k.steps.get(k.next) {
            Some(KeepStep::Copy { to, .. }) => Some(to.clone()),
            _ => None,
        },
        _ => None,
    };
    let at = at.or_else(|| e.final_path.clone()).unwrap_or_else(|| target.final_path.clone());
    let folder = at.parent().map(Path::to_path_buf).unwrap_or_default();
    let (text, why) = match e.parked? {
        Parked::NotConfirmed => (words::NOT_CONFIRMED_V, WaitWhy::NotConfirmed { folder }),
        Parked::ChangedBeforeCheck => (words::CHANGED_BEFORE_CHECK, WaitWhy::ChangedBeforeCheck { folder }),
        _ => return None,
    };
    let (name, drive) = (file_name(&at), target.dest.label.clone());
    let words = text.replace("<name>", &name).replace("<drive>", &drive);
    let entry = RecId(u128::from_str_radix(&e.id, 16).ok()?);
    Some(snapflare_platform::jobs::ParkedRec { entry, name, drive, why, words })
}

/// The person's pick on the parked recording `entry`, through our own
/// FFmpeg: its record first, then the close runs on from it. A pick its
/// park no longer offers answers the entry's park as it is; one naming no
/// journaled entry is dropped and logged.
#[cfg(windows)]
fn act(state: &snapflare_platform::child_api::StateDir, run: RunToken, entry: snapflare_core::record::contract::RecId,
       action: snapflare_core::record::contract::ParkAction, exit: &snapflare_platform::child_api::ExitFlag)
    -> snapflare_platform::jobs::RemuxAnswer {
    use super::drive::{Acted, Pick};
    use super::journal::{JournalStore as _, RealJournal};
    use crate::state::StateSub;
    use snapflare_core::record::contract::{CloseWhy, ParkAction};
    use snapflare_platform::jobs::{FinishAnswer, RemuxAnswer};
    let id = format!("{:032x}", entry.0);
    let journal_path = state.path().join(StateSub::Journal.folder()).join(format!("{run}.json"));
    let mut journal = match RealJournal::at(journal_path) {
        Ok(j) => j,
        Err(e) => {
            log!("snapflare: a pick on a parked recording: the journal can't be read: {e}");
            return RemuxAnswer::default();
        }
    };
    let Some(e) = journal.get(&id) else {
        log!("snapflare: a pick on recording {id}, which is no longer journaled, dropped: {action:?}");
        return RemuxAnswer::default();
    };
    let still = |e: &Entry| RemuxAnswer { parked: parked_rec(e).into_iter().collect(), ..RemuxAnswer::default() };
    let old = e.final_path.clone();
    let pick = match action {
        ParkAction::TryAgain => Pick::TryAgain,
        ParkAction::Discard { delete_unconfirmed } => Pick::Discard { delete_unconfirmed },
        ParkAction::PutBack => Pick::PutBack,
        ParkAction::SaveElsewhere(folder) => match elsewhere(state, exit, &e, &folder) {
            Some(target) => Pick::SaveElsewhere(Box::new(target)),
            None => {
                let mut answer = still(&e);
                let name = old.as_deref().map(file_name).unwrap_or_default();
                answer.notices.push(("Snapflare: not saved there".to_owned(), format!(
                    "Snapflare couldn't save {name} in {}. It is still kept on this computer.", folder.display())));
                return answer;
            }
        },
        other => {
            log!("snapflare: a pick no recording's park offers, dropped: {other:?}");
            return still(&e);
        }
    };
    let ffmpeg = match crate::ffmpeg::verify() {
        Ok(f) => f,
        Err(fault) => {
            let mut answer = still(&e);
            answer.notices.push((PARKED_TITLE.to_owned(), fault.words()));
            return answer;
        }
    };
    let put_back = pick == Pick::PutBack;
    let stop = || exit.is_set();
    let scratch = state.path().join(StateSub::RecWork.folder()).join(format!("{run}.{id}"));
    let mut finisher = super::finish::FfmpegFinisher::new(ffmpeg, e.fps, e.kbps, scratch, &stop);
    let mut fs = super::fs::RealFs::new(exit);
    let mut placer = StagedPlacer { state, exit, run };
    let mut close = super::drive::Close::new(&mut fs, &mut journal, &mut finisher, &mut placer, e);
    let acted = close.act(pick, &mut |_| {
        // a holder lets go: the next push a moment later
        let until = std::time::Instant::now() + PUSH_WAIT;
        while std::time::Instant::now() < until && !exit.is_set() { std::thread::sleep(std::time::Duration::from_millis(100)); }
    });
    let now = close.entry().cloned();
    match acted {
        Acted::Discarded => RemuxAnswer { closed: vec![(entry, CloseWhy::Discarded)], ..RemuxAnswer::default() },
        Acted::NotOffered(_) => now.as_ref().map(still).unwrap_or_default(),
        Acted::Ran(outcome) => {
            let parked = now.as_ref().and_then(parked_rec);
            let mut answer = RemuxAnswer::default();
            if let Some(p) = parked {
                // parked on the person again: its notice once more
                answer.notices.push((PARKED_TITLE.to_owned(), p.words.clone()));
                answer.parked.push(p);
                return answer;
            }
            let mut finished = super::queue::answer_of(outcome, None);
            if let (true, FinishAnswer::Saved { path, more, .. }, Some(old)) = (put_back, &mut finished, old.as_deref()) {
                if path.as_path() != old && old.exists() { *more = Some(put_back_words(path, Some(old))); }
            }
            answer.finished = Some(finished);
            answer
        }
    }
}

/// Save to another folder's new target: `folder`'s volume read on a
/// bounded helper, the piece in hand's name in it.
#[cfg(windows)]
fn elsewhere(state: &snapflare_platform::child_api::StateDir, exit: &snapflare_platform::child_api::ExitFlag, e: &Entry,
             folder: &Path) -> Option<snapflare_core::run::StagedTarget> {
    use snapflare_core::record::seam::WorkKind;
    use snapflare_core::run::{StagedTarget, VolumeId, WorkPlace};
    use crate::helpers::{self, Bound, Bounded};
    let (state_path, durable, read) = (state.path().to_owned(), state.durable(), folder.to_owned());
    let kind = WorkKind::PlaceHelper { job: helpers::parent_id() };
    let bound = Bound { idle: None, total: std::time::Duration::from_secs(10) };
    let key = folder.components().next().map(|c| c.as_os_str().to_string_lossy().into_owned()).unwrap_or_default();
    let place = snapflare_platform::wake::on_worker(|t| {
        match helpers::bounded(t, kind, key, exit, bound, move |_| crate::state::work_place_at(&state_path, durable, &read)) {
            Bounded::Done(Ok(place)) => Some(place),
            _ => {
                log!("snapflare: Save to another folder couldn't read {}", folder.display());
                None
            }
        }
    }).flatten()?;
    let (dest, cap, same_volume) = match place {
        WorkPlace::InPlace { dest, cap } => {
            let state_root = state.path().ancestors().last().map(Path::to_owned).unwrap_or_default();
            let same = dest.id != VolumeId::Unknown && crate::state::volume_id(&state_root).is_ok_and(|id| id == dest.id);
            (dest, cap, same)
        }
        WorkPlace::Staged { dest, cap, same_volume, .. } => (dest, cap, same_volume),
    };
    let name = e.final_path.as_deref().and_then(Path::file_name).map(PathBuf::from).unwrap_or_default();
    Some(StagedTarget { final_path: folder.join(name), dest, cap, same_volume, item: 0 })
}

/// A held copy's notice.
pub fn held_words(n: &snapflare_core::run::HeldNotice) -> (String, String) {
    (HELD_TITLE.to_owned(), n.words())
}

/// The title of a held copy's notice.
pub const HELD_TITLE: &str = "Snapflare: a copy kept on this computer";

/// Put it back's result, as its notice says it: the new name and the file
/// left at the old one (`PUT_BACK_NEXT_NAME`), or the new name alone.
pub fn put_back_words(path: &Path, left: Option<&Path>) -> String {
    use snapflare_core::record::contract::words;
    match left {
        Some(old) => words::PUT_BACK_NEXT_NAME.replace("<new name>", &file_name(path)).replace("<old name>", &file_name(old)),
        None => file_name(path),
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Start {
    Go,
    Skip,
}

enum Claimed {
    Live,
    Done,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_notices_fill_their_words() {
        use snapflare_core::run::{HeldNotice, WallTime};
        let (_, unseen) = held_words(&HeldNotice::Unseen { drive: "NAS".into(), bytes: 3 << 30, since: WallTime(0) });
        assert!(unseen.starts_with("Snapflare is keeping 3.0 GB for NAS, which it hasn't seen since "), "{unseen}");
        let (_, gone) = held_words(&HeldNotice::NotWhole { nonce: 1, name: "a.mp4".into(), drive: "NAS".into(), copy: false });
        assert_eq!(gone, "After the restart, a.mp4 wasn't whole on NAS, and Snapflare had no copy of it on this computer.");
        assert_eq!(put_back_words(Path::new(r"D:\a (2).mp4"), Some(Path::new(r"D:\a.mp4"))),
                   "Snapflare saved its copy as a (2).mp4 and left a.mp4 as it was.");
        let left = answer_words(&Answer::LeftAlone { files: vec![PathBuf::from("x.mkv")] }).unwrap().1;
        assert_eq!(left, "Snapflare left x.mkv: this recording was finished by another copy of Snapflare, or its files were removed.");
        assert_eq!(answer_words(&Answer::TooShort), None);
    }

    /// A recording of this run, still going while the start's recovery
    /// runs, is left as it is: no recovery start counted, nothing touched,
    /// and no push waited for it.
    #[cfg(windows)]
    #[test]
    fn a_live_sessions_entry_is_left_alone_by_the_boot_recovery() {
        use super::super::fs::CloseFs as _;
        use super::super::journal::{JournalStore as _, RealJournal};
        use crate::state::StateSub;
        use snapflare_core::record::journal::{FinishFormat, JournalPhase};
        let dir = std::env::temp_dir().join(format!("sf-recover-live-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let state = crate::state::at(&dir.join("state")).unwrap();
        let run = RunToken::from_raw(0x11fe);
        let work = dir.join(format!("clip.mp4.{run}.snapflare-rec1-part.mkv"));
        std::fs::write(&work, b"moov").unwrap();
        let exit = snapflare_platform::child_api::ExitFlag::default();
        let mut part = FileRef::tokened(work.clone());
        part.id = Some(super::super::fs::RealFs::new(&exit).identity(&work).unwrap());
        let id = format!("{:032x}", 0x11fe_u128);
        let entry = Entry {
            id: id.clone(), run, format: FinishFormat::Mp4, fps: 30, go_us: None, kbps: 160, base: dir.join("clip"),
            place: EntryPlace::InPlace, phase: JournalPhase::Recording, cur: 0, pieces: vec![vec![part]],
            placeholder: None, part: None, roles: Vec::new(), final_path: None, final_id: None, piece_stem: None,
            attempts: 0, scan: false, interrupted: false, redo: 0, gone: 0, placed: Vec::new(), work_deleted: Vec::new(),
            undeleted: Vec::new(), parked: None, keeping: None, staged: None, any_video: false, left: Vec::new(),
            answer: None, delivered: false, rev: 0, starts: 0, gif: None,
        };
        let path = state.path().join(StateSub::Journal.folder()).join(format!("{run}.json"));
        RealJournal::at(path.clone()).unwrap().put(&id, Some(&entry)).unwrap();
        // (no FFmpeg is run for it: a path that is none)
        let ffmpeg = snapflare_platform::child_api::VerifiedFfmpeg::checked(dir.join("no-ffmpeg.exe"));
        let started = std::time::Instant::now();
        let answers = at_start(&state, run, ffmpeg, &exit);
        assert!(answers.is_empty(), "{answers:?}");
        assert!(started.elapsed() < PUSH_WAIT, "no push waited for the live entry");
        assert_eq!(RealJournal::at(path).unwrap().get(&id), Some(entry), "the entry is untouched");
        assert_eq!(std::fs::read(&work).unwrap(), b"moov");
        // (the state folder's handle refuses its deletion while it is open)
        drop(state);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn journal_names_parse_as_the_claims_read_them() {
        let a = "000000000000000a";
        let b = "000000000000000b";
        assert_eq!(parse_name(&format!("{a}.json")), Some(JName::Json { owner: a.into(), rest: format!("{a}.json") }));
        assert_eq!(parse_name(&format!("{b}~{a}.json")),
                   Some(JName::Json { owner: b.into(), rest: format!("{a}.json") }));
        assert_eq!(parse_name(&format!("{a}.json.tmp")),
                   Some(JName::Temp { owner: a.into(), rest: format!("{a}.json.tmp") }));
        assert_eq!(parse_name(&format!("{a}.bad-1.json")), None);
        assert_eq!(parse_name(&format!("{b}~{a}~{a}.json")), None);
        assert_eq!(parse_name("notes.txt"), None);
    }
}
