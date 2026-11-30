//! The finish queue's job: one recording's close after its session handed
//! it on, on a `Remux` job of its own, so a long finish never holds up the
//! next recording. `Remux` runs one job at a time, so the queue is M's
//! `Single(Queue)`; Quit now stops it between steps (its files kept for the
//! next start) and the person's Cancel GIF keeps the recording as an MP4.

use std::path::{Path, PathBuf};
use std::time::Duration;

use snapflare_core::log;
use snapflare_core::record::journal::{saved_notice, Answer};
#[cfg(test)]
use snapflare_core::record::journal::EndKind;
use snapflare_core::run::RunToken;
use snapflare_platform::child_api::{CancelFlag, ExitFlag, StateDir};
use snapflare_platform::jobs::{FinishAnswer, ParkedRec};

use super::drive::{Close, Outcome};
use super::finish::Finisher;
use super::fs::RealFs;
use super::journal::{JournalStore, RealJournal};
use super::recover::StagedPlacer;
use crate::state::StateSub;

/// A busy placement is tried again after this, within the job.
const BUSY_RETRY: Duration = Duration::from_secs(5);

/// The words when the close could not finish this run.
fn kept_words(work: Option<&Path>, why: &str) -> String {
    match work {
        Some(work) => format!("Snapflare couldn't finish the recording ({why}). What it recorded is kept as {}, which \
                               plays as it is; Snapflare finishes it at its next start.", work.display()),
        None => format!("Snapflare couldn't finish the recording ({why}). Snapflare finishes it at its next start."),
    }
}

/// The finish of entry `id` in this run's journal, through `finisher`.
pub fn finish(state: &StateDir, run: RunToken, id: &str, finisher: &mut dyn Finisher, exit: &ExitFlag) -> FinishAnswer {
    finish_parked(state, run, id, finisher, exit).0
}

/// The same, with the entry as the attention row lists it when its close
/// parked on the person (its words the answer's).
fn finish_parked(state: &StateDir, run: RunToken, id: &str, finisher: &mut dyn Finisher, exit: &ExitFlag)
    -> (FinishAnswer, Option<ParkedRec>) {
    let journal_path = state.path().join(StateSub::Journal.folder()).join(format!("{run}.json"));
    let mut journal = match RealJournal::at(journal_path) {
        Ok(j) => j,
        Err(e) => return (FinishAnswer::Kept { words: kept_words(None, &e.to_string()) }, None),
    };
    let Some(entry) = journal.get(id) else {
        log!("snapflare: a queued recording {id} is no longer journaled");
        return (FinishAnswer::Kept { words: kept_words(None, "its notes are gone") }, None);
    };
    let work: Option<PathBuf> = entry.pieces.iter().flatten().next().map(|r| r.path.clone());
    let mut fs = RealFs::new(exit);
    let mut placer = StagedPlacer { state, exit, run };
    let mut close = Close::new(&mut fs, &mut journal, finisher, &mut placer, entry);
    let outcome = close.run(&mut |_| {
        // a holder lets go: the next push a moment later
        let until = std::time::Instant::now() + BUSY_RETRY;
        while std::time::Instant::now() < until && !exit.is_set() { std::thread::sleep(Duration::from_millis(100)); }
    });
    if let Outcome::Parked(p) = &outcome {
        if p.on_person() {
            if let Some(parked) = close.entry().and_then(super::recover::parked_rec) {
                return (FinishAnswer::Kept { words: parked.words.clone() }, Some(parked));
            }
        }
    }
    (answer_of(outcome, work.as_deref()), None)
}

/// The finish's answer for how its close ended.
pub(super) fn answer_of(outcome: Outcome, work: Option<&Path>) -> FinishAnswer {
    match outcome {
        Outcome::Answered(answer @ Answer::Saved { .. }) => {
            let more = saved_notice(&answer);
            if let Some(more) = &more { log!("snapflare: {more}"); }
            let Answer::Saved { pieces, .. } = &answer else { unreachable!() };
            match pieces.iter().find_map(|p| p.path.clone().map(|path| (path, p.kind))) {
                Some((path, kind)) => {
                    log!("recording saved to {}", path.display());
                    FinishAnswer::Saved { path, kind, more }
                }
                None => FinishAnswer::Kept { words: kept_words(work, "its finished file went missing") },
            }
        }
        Outcome::Answered(Answer::TooShort | Answer::NoFrames) => FinishAnswer::TooShort,
        // (only a later start's recovery leaves an entry alone)
        Outcome::Answered(Answer::LeftAlone { .. }) => FinishAnswer::Kept { words: kept_words(work, "it kept failing") },
        Outcome::Parked(parked) => FinishAnswer::Kept { words: kept_words(work, &format!("{parked:?}")) },
        Outcome::Stopped => FinishAnswer::Kept { words: kept_words(work, "Snapflare was closing") },
        Outcome::Unwritable(e) => FinishAnswer::Kept { words: kept_words(work, &e) },
    }
}

/// The queued finish on our FFmpeg: its GIF's runs end at `cancel`.
pub fn finish_with_ffmpeg(state: &StateDir, run: RunToken, entry: snapflare_core::record::contract::RecId,
                          exit: &ExitFlag, cancel: &CancelFlag) -> (FinishAnswer, Option<ParkedRec>) {
    let ffmpeg = match crate::ffmpeg::verify() {
        Ok(f) => f,
        Err(fault) => return (FinishAnswer::Kept { words: fault.words() }, None),
    };
    let id = format!("{:032x}", entry.0);
    let stop = || exit.is_set();
    let cancelled = || cancel.is_cancelled();
    let scratch = state.path().join(StateSub::RecWork.folder()).join(format!("{run}.{id}"));
    let mut finisher = super::finish::FfmpegFinisher::new(ffmpeg, 30, 160, scratch, &stop).cancelled_by(&cancelled);
    finish_parked(state, run, &id, &mut finisher, exit)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::close::finish::{Finished, Scanned};
    use crate::record::close::fs::CloseFs;
    use snapflare_core::record::journal::{FinishFormat, GifHand};

    /// A finish that copies the parts' bytes into its output: frames when
    /// any part holds bytes.
    struct CopyFinish;

    impl Finisher for CopyFinish {
        fn room(&mut self, _: &mut dyn CloseFs, _: &[PathBuf], _: &Path) -> bool { true }
        fn scan(&mut self, _: &mut dyn CloseFs, parts: &[PathBuf], _: Option<Duration>) -> Scanned {
            let bytes: usize = parts.iter().map(|p| std::fs::read(p).map_or(0, |b| b.len())).sum();
            if bytes > 0 { Scanned::Frames } else { Scanned::NoFrames }
        }
        fn finish(&mut self, _: &mut dyn CloseFs, parts: &[PathBuf], _: &Path, out: &Path, _: FinishFormat) -> Finished {
            let bytes: Vec<u8> = parts.iter().flat_map(|p| std::fs::read(p).unwrap()).collect();
            std::fs::write(out, bytes).unwrap();
            Finished::Done
        }
        fn gif(&mut self, fs: &mut dyn CloseFs, parts: &[PathBuf], role: &Path, out: &Path, _: GifHand) -> Finished {
            self.finish(fs, parts, role, out, FinishFormat::Mp4)
        }
    }

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sf-queue-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A recording's entry as its session hands it on: its work file in
    /// `dir` with bytes, journaled `Remuxing`.
    fn handed_on(dir: &Path, state: &StateDir, run: RunToken, gif: bool) -> String {
        use snapflare_core::record::journal::{Entry, EntryPlace, FileRef, JournalPhase};
        let id = format!("{:032x}", 0x5eed_u128);
        let base = dir.join("clip");
        let ext = if gif { "gif" } else { "mp4" };
        let work = dir.join(format!("clip.{ext}.{run}.snapflare-rec1-part.mkv"));
        std::fs::write(&work, b"moov").unwrap();
        let exit = ExitFlag::default();
        let mut fs = RealFs::new(&exit);
        let mut part = FileRef::tokened(work.clone());
        part.id = Some(fs.identity(&work).unwrap());
        part.len = 4;
        let entry = Entry {
            id: id.clone(), run, format: FinishFormat::Mp4, fps: 30, go_us: None, kbps: 160, base,
            place: EntryPlace::InPlace, phase: JournalPhase::Remuxing, cur: 0, pieces: vec![vec![part]], placeholder: None,
            part: None, roles: Vec::new(), final_path: None, final_id: None, piece_stem: None, attempts: 0, scan: false,
            interrupted: false, redo: 0, gone: 0, placed: Vec::new(), work_deleted: Vec::new(), undeleted: Vec::new(),
            parked: None, keeping: None, staged: None, any_video: false, left: Vec::new(), answer: None, delivered: false,
            rev: 0, starts: 0, gif: gif.then(GifHand::default),
        };
        let mut journal = RealJournal::at(state.path().join(StateSub::Journal.folder()).join(format!("{run}.json"))).unwrap();
        journal.put(&id, Some(&entry)).unwrap();
        id
    }

    #[test]
    fn a_queued_recording_is_finished_and_placed_and_its_entry_cleared() {
        for gif in [false, true] {
            let dir = scratch(if gif { "gif" } else { "mp4" });
            let state = crate::state::at(&dir.join("state")).unwrap();
            let run = RunToken::from_raw(0xf1 + u64::from(gif));
            let id = handed_on(&dir, &state, run, gif);
            let got = finish(&state, run, &id, &mut CopyFinish, &ExitFlag::default());
            let (want, kind) = if gif { ("clip.gif", EndKind::Gif) } else { ("clip.mp4", EndKind::Finished) };
            assert_eq!(got, FinishAnswer::Saved { path: dir.join(want), kind, more: None });
            assert_eq!(std::fs::read(dir.join(want)).unwrap(), b"moov");
            let left: Vec<String> = std::fs::read_dir(&dir).unwrap().flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n != "state").collect();
            assert_eq!(left, [want], "the work file and every role file gone");
            let journal = RealJournal::at(state.path().join(StateSub::Journal.folder()).join(format!("{run}.json"))).unwrap();
            assert!(journal.ids().is_empty());
            // (the state folder's handle refuses its deletion while it is open)
            drop((journal, state));
            std::fs::remove_dir_all(&dir).unwrap();
        }
    }

    #[test]
    fn quit_now_before_the_finish_keeps_the_recording_for_the_next_start() {
        let dir = scratch("stopped");
        let state = crate::state::at(&dir.join("state")).unwrap();
        let run = RunToken::from_raw(0xf3);
        let id = handed_on(&dir, &state, run, false);
        let exit = ExitFlag::default();
        exit.set();
        let got = finish(&state, run, &id, &mut CopyFinish, &exit);
        assert!(matches!(&got, FinishAnswer::Kept { words } if words.contains("next start")), "{got:?}");
        assert!(dir.join(format!("clip.mp4.{run}.snapflare-rec1-part.mkv")).exists(), "the work file is kept");
        drop(state);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_saved_piece_kept_as_mkv_carries_its_notice() {
        use snapflare_core::record::journal::SavedPiece;
        let answer = Answer::Saved {
            pieces: vec![SavedPiece { path: Some(PathBuf::from(r"D:\a.mp4")), kind: EndKind::Finished },
                         SavedPiece { path: Some(PathBuf::from(r"D:\a (2).mkv")), kind: EndKind::RawMkv }],
            left: Vec::new(),
        };
        let FinishAnswer::Saved { path, kind, more } = answer_of(Outcome::Answered(answer), None) else { panic!() };
        assert_eq!((path, kind), (PathBuf::from(r"D:\a.mp4"), EndKind::Finished));
        assert_eq!(more.as_deref(), Some("Saved in two pieces; the second was kept as MKV: a (2).mkv"));
        let lossless = Answer::Saved { pieces: vec![SavedPiece { path: Some(PathBuf::from(r"D:\b.mkv")), kind: EndKind::FreeSpace }],
                                       left: Vec::new() };
        let FinishAnswer::Saved { more, .. } = answer_of(Outcome::Answered(lossless), None) else { panic!() };
        assert_eq!(more.as_deref(), Some("Kept as MKV, uncut, with lossless sound: b.mkv"));
        assert_eq!(answer_of(Outcome::Answered(Answer::TooShort), None), FinishAnswer::TooShort);
    }
}
