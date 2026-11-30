//! The `HeldRelease` job, one per destination volume: the release pass at a
//! start (after the resumes) and whenever a volume a held copy names
//! appears, the count of held copies whose drive stays away, and the
//! person's picks on a held copy's notice (Put it back, Delete copy, Keep)
//! and on Delete held copies.

use snapflare_core::log;
use snapflare_core::record::contract::ParkAction;
use snapflare_core::record::seam::WorkKind;
use snapflare_core::run::{HeldNotice, HeldState, PlaceAnswer, RunToken, StagedTarget, VolumeId, WallTime, WorkPlace};
use snapflare_platform::child_api::{ExitFlag, StateDir};
pub use snapflare_platform::jobs::{HeldAct, HeldAnswer, HeldCopy, HeldJob, HeldWhat, PutBack};
use snapflare_platform::wake::WorkerToken;

use crate::files::{next_free_name, place_staged, MemoryLog, Sha256Judge};
use crate::helpers::{self, Bound, Bounded};
use crate::state::{self, StateSub};

/// A held copy's drive absent at this many later-boot starts gets the
/// `HELD_UNSEEN` notice.
pub const UNSEEN_BOOTS: u8 = 3;

/// Put it back tries this many free names when each it picks is taken
/// before its place.
const PUT_BACK_NAMES: u32 = 8;

/// The work place's read for Put it back is given up after this.
const PLACE_HELPER_BOUND: std::time::Duration = std::time::Duration::from_secs(10);

/// Runs one `HeldRelease` request in the run's state folder and sends its
/// one answer.
pub fn run(t: &WorkerToken, job: HeldJob) {
    match crate::record::env() {
        Some(env) => run_in(t, &env.state, job),
        None => { let _ = job.answer.send(HeldAnswer::Failed { why: "Snapflare has no state folder this run".into() }); }
    }
}

/// The same in `dir`.
pub fn run_in(t: &WorkerToken, dir: &StateDir, job: HeldJob) {
    let exit = &job.exit;
    let answer = match job.what {
        HeldWhat::Release { volume } => HeldAnswer::Notices(state::release_held(dir, exit, &volume)),
        HeldWhat::Unseen => HeldAnswer::Notices(unseen(dir)),
        HeldWhat::Act(act) => pick(t, dir, exit, act),
        HeldWhat::DeleteUntold { drive } => {
            let nonces: Vec<u64> = state::held_records(dir).into_iter()
                .filter(|(_, r)| r.state == HeldState::Held)
                .filter(|(_, r)| drive.as_ref().is_none_or(|d| *d == drive_of(&r.final_path)))
                .map(|(_, r)| r.nonce)
                .collect();
            match state::drop_held(dir, &nonces) {
                Ok(()) => HeldAnswer::Deleted { nonces },
                Err(e) => HeldAnswer::Failed { why: e.to_string() },
            }
        }
        HeldWhat::List => HeldAnswer::Listed { copies: copies(dir), fast_startup: fast_startup() },
        HeldWhat::Arrived { drives } => HeldAnswer::Notices(arrived(dir, exit, drives)),
    };
    let _ = job.answer.send(answer);
}

/// Drives appeared: the release pass, as at a start, for each volume a held
/// copy on one of those letters names. Copies held on this boot are still
/// skipped by the pass (only a later boot's read-back proves them).
fn arrived(dir: &StateDir, exit: &ExitFlag, drives: u32) -> Vec<HeldNotice> {
    let mut volumes: Vec<VolumeId> = Vec::new();
    for (_, r) in state::held_records(dir) {
        let on_them = snapflare_platform::jobs::drive_bit(&drive_of(&r.final_path)) & drives != 0;
        if r.state == HeldState::Held && on_them && !volumes.contains(&r.dest) { volumes.push(r.dest); }
    }
    let mut notices = Vec::new();
    for volume in volumes {
        if exit.is_set() { break; }
        notices.extend(state::release_held(dir, exit, &volume));
    }
    notices
}

/// Every held copy whose file is there, told or not; a copy still being
/// held belongs to its placement and is not listed yet.
pub(crate) fn copies(dir: &StateDir) -> Vec<HeldCopy> {
    state::held_records(dir).into_iter()
        .filter(|(_, r)| r.state != HeldState::Holding && r.copy && state::held_file(dir, r.nonce).is_some())
        .map(|(_, r)| HeldCopy { nonce: r.nonce, drive: drive_of(&r.final_path), bytes: r.len, told: r.state == HeldState::Told })
        .collect()
}

/// Whether Windows' Fast Startup is on (`HiberbootEnabled` reads 1): a
/// shut down then resumes from hibernation, which is no restart for a held
/// copy, so its words say to choose Restart.
pub fn fast_startup() -> bool {
    use windows::core::w;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD};
    let mut value = 0u32;
    let mut size = std::mem::size_of::<u32>() as u32;
    // SAFETY: the key and value names are NUL-ended literals; the buffer is
    // a u32 of the size given.
    let read = unsafe {
        RegGetValueW(HKEY_LOCAL_MACHINE, w!(r"SYSTEM\CurrentControlSet\Control\Session Manager\Power"),
                     w!("HiberbootEnabled"), RRF_RT_REG_DWORD, None, Some((&mut value as *mut u32).cast()), Some(&mut size))
    };
    read.is_ok() && value == 1
}

fn drive_of(path: &std::path::Path) -> String {
    path.components().next().map(|c| c.as_os_str().to_string_lossy().into_owned()).unwrap_or_default()
}

/// Counts, once per start, each held copy whose drive is not there on a
/// later boot than its hold, and answers one `Unseen` notice per drive whose
/// copies reached `UNSEEN_BOOTS`. A drive that is there sets its copies'
/// count back to 0.
pub(crate) fn unseen(dir: &StateDir) -> Vec<HeldNotice> {
    let mut notices: Vec<HeldNotice> = Vec::new();
    for (path, mut record) in state::held_records(dir) {
        if record.state == HeldState::Holding || !record.copy || !state::later_cold_boot(&record.placed_boot) { continue; }
        let root = record.final_path.ancestors().last().map(std::path::Path::to_owned).unwrap_or_default();
        if state::volume_id(&root).ok().as_ref() == Some(&record.dest) {
            (record.unseen_boots, record.last_seen) = (0, WallTime::now());
        } else {
            record.unseen_boots = record.unseen_boots.saturating_add(1);
        }
        if let Err(e) = dir.held_lock().hold(|()| state::rewrite_record(&path, &record)) {
            log!("snapflare: held record not rewritten: {e}");
            continue;
        }
        if record.unseen_boots < UNSEEN_BOOTS { continue; }
        let drive = drive_of(&record.final_path);
        let found = notices.iter_mut().find(|n| matches!(n, HeldNotice::Unseen { drive: d, .. } if *d == drive));
        match found {
            Some(HeldNotice::Unseen { bytes, since, .. }) => {
                *bytes += record.len;
                *since = (*since).min(record.last_seen);
            }
            _ => notices.push(HeldNotice::Unseen { drive, bytes: record.len, since: record.last_seen }),
        }
    }
    notices
}

/// The person's pick, honoured only while the record is in the state its
/// notice showed.
fn pick(t: &WorkerToken, dir: &StateDir, exit: &ExitFlag, act: HeldAct) -> HeldAnswer {
    let nonce = act.nonce;
    let record = state::held_records(dir).into_iter().find(|(_, r)| r.nonce == nonce);
    let refused = || {
        log!("snapflare: a held copy's pick dropped: {:?} for {nonce:016x}", act.action);
        HeldAnswer::Refused { nonce }
    };
    let Some((path, mut record)) = record else { return refused() };
    match act.action {
        ParkAction::PutBack if record.state == HeldState::Told && record.copy => {
            HeldAnswer::PutBack { nonce, placed: put_back(t, dir, exit, nonce, &record.final_path) }
        }
        ParkAction::DeleteCopy if record.state == HeldState::Told => match state::drop_held(dir, &[nonce]) {
            Ok(()) => HeldAnswer::Deleted { nonces: vec![nonce] },
            Err(e) => HeldAnswer::Failed { why: e.to_string() },
        },
        ParkAction::Keep if record.unseen_boots >= UNSEEN_BOOTS => {
            (record.unseen_boots, record.last_seen) = (0, WallTime::now());
            match dir.held_lock().hold(|()| state::rewrite_record(&path, &record)) {
                Ok(()) => HeldAnswer::Kept { nonce },
                Err(e) => HeldAnswer::Failed { why: e.to_string() },
            }
        }
        _ => refused(),
    }
}

/// Put it back: the held copy placed at the final's own name when nothing
/// is there, else at the next free name, touching nothing at the final's
/// name. Once placed, the held copy's record goes (and its file, unless the
/// placement held it again under a new record).
fn put_back(t: &WorkerToken, dir: &StateDir, exit: &ExitFlag, nonce: u64, final_path: &std::path::Path)
    -> Result<PutBack, PlaceAnswer> {
    let held = state::held_file(dir, nonce).ok_or(PlaceAnswer::SourceGone)?;
    let name = held.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let (owner, rest) = name.split_once('.').ok_or(PlaceAnswer::SourceGone)?;
    let owner = RunToken::parse(owner).ok_or(PlaceAnswer::SourceGone)?;
    let src = state::own(dir, owner, StateSub::Held, rest).map_err(|_| PlaceAnswer::SourceGone)?;
    let folder = final_path.parent().map(std::path::Path::to_owned).unwrap_or_default();
    let (state_path, durable, read) = (dir.path().to_owned(), dir.durable(), folder.clone());
    let kind = WorkKind::PlaceHelper { job: helpers::parent_id() };
    let key = drive_of(final_path);
    let bound = Bound { idle: None, total: PLACE_HELPER_BOUND };
    let place = match helpers::bounded(t, kind, key, exit, bound, move |_| state::work_place_at(&state_path, durable, &read)) {
        Bounded::Done(Ok(place)) => place,
        Bounded::Stopped => return Err(PlaceAnswer::Stopped { why: snapflare_core::run::StopWhy::Exit }),
        _ => return Err(PlaceAnswer::FolderMissing),
    };
    let (dest, cap, same_volume) = match place {
        WorkPlace::InPlace { dest, cap } => {
            let state_root = dir.path().ancestors().last().map(std::path::Path::to_owned).unwrap_or_default();
            let same = dest.id != VolumeId::Unknown && state::volume_id(&state_root).is_ok_and(|id| id == dest.id);
            (dest, cap, same)
        }
        WorkPlace::Staged { dest, cap, same_volume, .. } => (dest, cap, same_volume),
    };
    let left = final_path.exists().then(|| final_path.to_owned());
    let mut target = StagedTarget { final_path: next_free_name(final_path), dest, cap, same_volume, item: state::random_u64() as u32 };
    let mut log = MemoryLog::default();
    for _ in 0..PUT_BACK_NAMES {
        match place_staged(dir, exit, &src, &target, &mut log, &mut Sha256Judge, None) {
            PlaceAnswer::Placed { path, .. } => {
                // Held again (an unproven read): the file moved under a new
                // record, so only this record goes; otherwise both go.
                if let Err(e) = state::drop_held(dir, &[nonce]) { log!("snapflare: put back's held copy not dropped: {e}"); }
                return Ok(PutBack { path, left });
            }
            PlaceAnswer::Taken { .. } => target.final_path = next_free_name(final_path),
            other => return Err(other),
        }
    }
    Err(PlaceAnswer::Busy { retry_at: WallTime::now() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest as _, Sha256};
    use snapflare_core::run::{BootRead, HeldRecord, HeldWhy};
    use snapflare_platform::wake::{start_named, waking_channel, Body, Waker};
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    const TOKEN: RunToken = RunToken::from_raw(0xb2);

    struct Bed {
        root: PathBuf,
        dir: Arc<StateDir>,
        dest: PathBuf,
    }

    fn bed(tag: &str) -> Bed {
        let root = std::env::temp_dir().join(format!("snapflare-heldjob-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dest = root.join("dest");
        std::fs::create_dir_all(&dest).unwrap();
        let dir = Arc::new(state::at(&root.join("state")).unwrap());
        Bed { root, dir, dest }
    }

    /// A copy held and told: its final at `name` holds `now`, its copy
    /// `bytes`.
    fn told(bed: &Bed, nonce: u64, name: &str, bytes: &[u8], now: Option<&[u8]>) -> PathBuf {
        let final_path = bed.dest.join(name);
        if let Some(now) = now { std::fs::write(&final_path, now).unwrap(); }
        let src = state::own(&bed.dir, TOKEN, StateSub::RecWork, &format!("{nonce}.mp4")).unwrap();
        std::fs::create_dir_all(src.path().parent().unwrap()).unwrap();
        std::fs::write(src.path(), bytes).unwrap();
        let root = final_path.ancestors().last().unwrap().to_owned();
        let record = HeldRecord {
            nonce,
            why: HeldWhy::UnprovenRead,
            final_path: final_path.clone(),
            dest: state::volume_id(&root).unwrap(),
            rel: PathBuf::from("dest"),
            len: bytes.len() as u64,
            sha256: Sha256::digest(bytes).into(),
            placed_boot: BootRead::Windows { boot_id: 0 },
            state: HeldState::Told,
            unseen_boots: 0,
            last_seen: WallTime::now(),
            copy: true,
        };
        state::hold_placed(&bed.dir, &src, &record).unwrap();
        final_path
    }

    fn ask(bed: &Bed, what: HeldWhat) -> HeldAnswer {
        let waker = Waker::new();
        let (tx, rx) = waking_channel(&waker);
        let (dir, job) = (bed.dir.clone(), HeldJob { exit: ExitFlag::new(), what, answer: tx });
        start_named("work-held", Body::new(move |t| run_in(t, &dir, job))).unwrap();
        let end = Instant::now() + Duration::from_secs(60);
        loop {
            if let Ok(answer) = rx.try_recv() { return answer; }
            assert!(Instant::now() < end, "no answer");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn act(nonce: u64, action: ParkAction) -> HeldWhat { HeldWhat::Act(HeldAct { nonce, action }) }

    fn names(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(folder).unwrap().flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    #[test]
    fn put_it_back_takes_the_next_free_name_and_leaves_the_final_as_it_was() {
        let bed = bed("putback");
        let final_path = told(&bed, 1, "clip.mp4", b"the whole recording", Some(b"the torn recor"));
        let HeldAnswer::PutBack { nonce: 1, placed: Ok(back) } = ask(&bed, act(1, ParkAction::PutBack)) else {
            panic!("placed")
        };
        assert_eq!(back.path, bed.dest.join("clip (2).mp4"));
        assert_eq!(back.left.as_deref(), Some(final_path.as_path()));
        assert_eq!(std::fs::read(&back.path).unwrap(), b"the whole recording");
        assert_eq!(std::fs::read(&final_path).unwrap(), b"the torn recor", "the final's name untouched");
        assert!(state::held_file(&bed.dir, 1).is_none() && state::record_path(&bed.dir, 1).is_none());
        assert_eq!(names(&bed.dest), ["clip (2).mp4", "clip.mp4"], "nothing else left beside them");

        // Nothing at the final's name: the copy goes back there.
        let gone = told(&bed, 2, "gone.mp4", b"another", None);
        let HeldAnswer::PutBack { placed: Ok(back), .. } = ask(&bed, act(2, ParkAction::PutBack)) else { panic!("placed") };
        assert_eq!((back.path.as_path(), back.left), (gone.as_path(), None));
        assert_eq!(std::fs::read(&gone).unwrap(), b"another");
        drop(bed.dir);
        let _ = std::fs::remove_dir_all(&bed.root);
    }

    #[test]
    fn delete_copy_removes_only_our_own_held_copy() {
        let bed = bed("deletecopy");
        let final_path = told(&bed, 3, "a.mp4", b"ours", Some(b"theirs"));
        let _other = told(&bed, 4, "b.mp4", b"keep", Some(b"keep"));
        assert_eq!(ask(&bed, act(3, ParkAction::DeleteCopy)), HeldAnswer::Deleted { nonces: vec![3] });
        assert!(state::held_file(&bed.dir, 3).is_none() && state::record_path(&bed.dir, 3).is_none());
        assert_eq!(std::fs::read(&final_path).unwrap(), b"theirs", "the destination is never touched");
        assert!(state::held_file(&bed.dir, 4).is_some() && state::record_path(&bed.dir, 4).is_some());
        assert_eq!(ask(&bed, act(3, ParkAction::DeleteCopy)), HeldAnswer::Refused { nonce: 3 }, "a doubled pick");
        assert_eq!(ask(&bed, act(4, ParkAction::Keep)), HeldAnswer::Refused { nonce: 4 }, "no unseen row shows");
        drop(bed.dir);
        let _ = std::fs::remove_dir_all(&bed.root);
    }

    /// The held rows' list: each copy whose file is there, by its record,
    /// told or not, and its drive as Delete held copies matches it.
    #[test]
    fn the_list_names_each_held_copy_by_its_record() {
        let bed = bed("list");
        let final_path = told(&bed, 6, "a.mp4", b"12345", Some(b"12345"));
        let HeldAnswer::Listed { copies, .. } = ask(&bed, HeldWhat::List) else { panic!("listed") };
        assert_eq!(copies, [HeldCopy { nonce: 6, drive: drive_of(&final_path), bytes: 5, told: true }]);
        assert_eq!(ask(&bed, act(6, ParkAction::DeleteCopy)), HeldAnswer::Deleted { nonces: vec![6] });
        assert_eq!(ask(&bed, HeldWhat::List), HeldAnswer::Listed { copies: Vec::new(), fast_startup: fast_startup() });
        drop(bed.dir);
        let _ = std::fs::remove_dir_all(&bed.root);
    }

    /// A drive that appears releases the held copies on its letter: an equal
    /// read lets the copy go, other bytes tell the person; another letter's
    /// arrival touches nothing.
    #[test]
    fn a_drive_appearing_releases_the_copies_held_for_it() {
        use snapflare_platform::jobs::drive_bit;
        assert_eq!((drive_bit("E:"), drive_bit(r"e:\"), drive_bit(r"\\?\C:"), drive_bit(r"\\nas\clips"), drive_bit("")),
                   (1 << 4, 1 << 4, 1 << 2, 0, 0));
        let bed = bed("arrived");
        let same = told(&bed, 7, "same.mp4", b"the recording", Some(b"the recording"));
        let _differs = told(&bed, 8, "differs.mp4", b"the recording", Some(b"the recordinX"));
        for nonce in [7, 8] {
            let path = state::record_path(&bed.dir, nonce).unwrap();
            let (_, mut record) = state::held_records(&bed.dir).into_iter().find(|(p, _)| *p == path).unwrap();
            record.state = HeldState::Held;
            state::rewrite_record(&path, &record).unwrap();
        }
        let here = drive_bit(&drive_of(&same));
        assert_ne!(here, 0, "{}", same.display());
        let elsewhere = if here == 1 << 25 { 1 << 24 } else { 1 << 25 };
        assert_eq!(ask(&bed, HeldWhat::Arrived { drives: elsewhere }), HeldAnswer::Notices(Vec::new()));
        assert!(state::held_file(&bed.dir, 7).is_some() && state::held_file(&bed.dir, 8).is_some(), "another drive: nothing");
        let HeldAnswer::Notices(notices) = ask(&bed, HeldWhat::Arrived { drives: here | elsewhere }) else { panic!() };
        assert!(matches!(notices.as_slice(), [HeldNotice::NotWhole { nonce: 8, copy: true, .. }]), "{notices:?}");
        assert!(state::held_file(&bed.dir, 7).is_none() && state::record_path(&bed.dir, 7).is_none(), "an equal read lets it go");
        assert!(state::held_file(&bed.dir, 8).is_some(), "the changed one is kept for the person");
        drop(bed.dir);
        let _ = std::fs::remove_dir_all(&bed.root);
    }

    #[test]
    fn a_drive_unseen_at_three_later_boots_is_told_and_keep_starts_the_count_again() {
        let bed = bed("unseen");
        let _ = told(&bed, 5, "a.mp4", b"12345", Some(b"12345"));
        let path = state::record_path(&bed.dir, 5).unwrap();
        let (_, mut record) = state::held_records(&bed.dir).into_iter().find(|(p, _)| *p == path).unwrap();
        record.state = HeldState::Held;
        record.dest = VolumeId::Share { server: "nas".into(), share: "gone".into(), serial: None };
        state::rewrite_record(&path, &record).unwrap();
        for _ in 1..UNSEEN_BOOTS { assert_eq!(ask(&bed, HeldWhat::Unseen), HeldAnswer::Notices(Vec::new())); }
        let HeldAnswer::Notices(notices) = ask(&bed, HeldWhat::Unseen) else { panic!() };
        assert!(matches!(notices.as_slice(), [HeldNotice::Unseen { bytes: 5, .. }]), "{notices:?}");
        assert_eq!(ask(&bed, act(5, ParkAction::Keep)), HeldAnswer::Kept { nonce: 5 });
        assert_eq!(ask(&bed, HeldWhat::Unseen), HeldAnswer::Notices(Vec::new()));
        assert_eq!(ask(&bed, HeldWhat::DeleteUntold { drive: None }), HeldAnswer::Deleted { nonces: vec![5] });
        assert!(state::held_file(&bed.dir, 5).is_none());
        drop(bed.dir);
        let _ = std::fs::remove_dir_all(&bed.root);
    }
}
