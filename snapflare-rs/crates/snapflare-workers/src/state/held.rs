//! Held copies and place records in the state folder.
//!
//! A held copy is a placed file's local copy kept in `held/<A>.<nonce>.<ext>`
//! beside its record `held/<A>.<nonce>.json`, because the destination's
//! read-back could not prove the drive has it (or the drive is Unlisted).
//! A later boot's equal read-back releases it; every other answer keeps it
//! and tells the person, who may put it back or delete it. Every change to
//! `held/` is made under `StateDir::held_lock`, and each delete is the held
//! file first, then its record.
//!
//! A place record (`places/<A>.<nonce>.json`) lists the names a placement
//! deleted on a Network, Virtual or Unlisted destination, whose deletes no
//! folder sync can prove; `repeat_deletes` deletes them again until two
//! passes find them all gone.

use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt as _;
use std::os::windows::io::AsRawHandle as _;
use std::path::{Component, Path, PathBuf};

use sha2::{Digest as _, Sha256};
use snapflare_core::log;
use snapflare_core::run::{
    BootRead, HeldNotice, HeldOn, HeldRecord, HeldState, IdentityMatch as _, MoveAnswer, OwnPath, PlaceRecord, PlaceStep,
    RunToken, VolumeId,
};
use snapflare_platform::child_api::{ExitFlag, StateDir};
use windows::core::PCWSTR;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    FileDispositionInfo, GetFileAttributesW, SetFileInformationByHandle, DELETE, FILE_ATTRIBUTE_OFFLINE,
    FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN, FILE_DISPOSITION_INFO, FILE_READ_ATTRIBUTES,
};

use super::{own, StateSub};
use crate::files::{point, read_back, write_atomic, Read};

/// Where Windows keeps `KUSER_SHARED_DATA.BootId`: the shared page every
/// process maps read-only at `0x7FFE0000`, the field at `0x2C4`.
const BOOT_ID: usize = 0x7FFE_02C4;

/// This boot's `BootRead`.
pub fn boot_read() -> BootRead {
    // SAFETY: KUSER_SHARED_DATA is mapped read-only into every Windows
    // process at this fixed address; BootId is an aligned u32 in it.
    let boot_id = unsafe { std::ptr::read_volatile(BOOT_ID as *const u32) };
    BootRead::Windows { boot_id }
}

/// Whether this run is on a later boot than `placed`: Windows counts a
/// boot in `BootId`, which a resume from hibernation (Fast Startup's shut
/// down included) does not move, so no page a hold's run read can still be
/// cached. Another OS's value never is.
pub fn later_cold_boot(placed: &BootRead) -> bool {
    matches!(placed, BootRead::Windows { .. }) && *placed != boot_read()
}

fn bad_name(e: snapflare_core::run::NameError) -> io::Error { io::Error::other(format!("{e:?}")) }

/// Writes `record` to its file whole.
pub(crate) fn rewrite_record(path: &Path, record: &HeldRecord) -> io::Result<()> {
    write_atomic(path, &serde_json::to_vec_pretty(record).map_err(io::Error::other)?)
}

fn write_places(path: &Path, record: &PlaceRecord) -> io::Result<()> {
    write_atomic(path, &serde_json::to_vec_pretty(record).map_err(io::Error::other)?)
}

fn read_record(path: &Path) -> io::Result<HeldRecord> {
    serde_json::from_slice(&std::fs::read(path)?).map_err(io::Error::other)
}

fn held_folder(dir: &StateDir) -> PathBuf { dir.path().join(StateSub::Held.folder()) }

/// The `held/` file of `nonce` that `pick` accepts by its extension.
fn find_held(dir: &StateDir, nonce: u64, pick: impl Fn(&str) -> bool) -> Option<PathBuf> {
    let want = format!("{nonce:016x}");
    std::fs::read_dir(held_folder(dir)).ok()?.flatten().map(|e| e.path()).find(|path| {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut parts = name.splitn(3, '.');
        let (owner, key, ext) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""), parts.next().unwrap_or(""));
        RunToken::parse(owner).is_some() && key == want && pick(ext)
    })
}

/// The record of the held copy `nonce`.
pub(crate) fn record_path(dir: &StateDir, nonce: u64) -> Option<PathBuf> { find_held(dir, nonce, |ext| ext == "json") }

/// The held file of `nonce`, when it is there.
pub(crate) fn held_file(dir: &StateDir, nonce: u64) -> Option<PathBuf> { find_held(dir, nonce, |ext| ext != "json") }

/// Every held record that reads, with its path. One that does not read is
/// logged and left, and its held file with it, for the next start.
pub(crate) fn held_records(dir: &StateDir) -> Vec<(PathBuf, HeldRecord)> {
    let Ok(entries) = std::fs::read_dir(held_folder(dir)) else { return Vec::new() };
    let mut records: Vec<(PathBuf, HeldRecord)> = entries.flatten().map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .filter_map(|p| match read_record(&p) {
            Ok(record) => Some((p, record)),
            Err(e) => {
                log!("snapflare: held record {} unreadable, kept: {e}", p.display());
                None
            }
        })
        .collect();
    records.sort_by_key(|(_, r)| r.nonce);
    records
}

/// Sets `file`'s delete on its own handle (opened with `DELETE`); the name
/// goes when the last handle closes.
pub(crate) fn delete_by_handle(file: &File) -> io::Result<()> {
    let info = FILE_DISPOSITION_INFO { DeleteFile: true };
    // SAFETY: the struct is the class's own, of the size given.
    unsafe {
        SetFileInformationByHandle(HANDLE(file.as_raw_handle()), FileDispositionInfo, (&info as *const FILE_DISPOSITION_INFO).cast(),
            std::mem::size_of::<FILE_DISPOSITION_INFO>() as u32)
    }
    .map_err(|e| super::os_error(&e))
}

/// Whether `path` is a cloud placeholder whose bytes are not on this
/// computer (reading it would download it).
pub(crate) fn is_dataless(path: &Path) -> bool {
    let wide = super::wide(path);
    // SAFETY: the name is NUL-ended.
    let attrs = unsafe { GetFileAttributesW(PCWSTR(wide.as_ptr())) };
    let dataless = FILE_ATTRIBUTE_OFFLINE.0 | FILE_ATTRIBUTE_RECALL_ON_OPEN.0 | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0;
    attrs != u32::MAX && attrs & dataless != 0
}

/// The drive a path names, for the words: `E:`, or `\\server\share`.
fn drive_of(path: &Path) -> String {
    match path.components().next() {
        Some(Component::Prefix(prefix)) => {
            let text = prefix.as_os_str().to_string_lossy().into_owned();
            text.strip_prefix(r"\\?\UNC\").map(|rest| format!(r"\\{rest}"))
                .or_else(|| text.strip_prefix(r"\\?\").map(str::to_owned)).unwrap_or(text)
        }
        _ => String::new(),
    }
}

/// The root folder of the volume a path is on.
fn root_of(path: &Path) -> PathBuf { path.ancestors().last().map(Path::to_owned).unwrap_or_default() }

/// Writes `record` to `places/<A>.<nonce>.json`, whole. One placement's
/// record keeps one name as its list grows (the name is drawn from the
/// volume and its first listed name), so each write replaces the last.
pub fn write_place_record(dir: &StateDir, record: &PlaceRecord) -> io::Result<()> {
    let first = record.deleted.first().map(|d| d.path.to_string_lossy().into_owned()).unwrap_or_default();
    let key = Sha256::digest(format!("{:?}\n{first}", record.dest).as_bytes());
    let nonce = u64::from_le_bytes(key[..8].try_into().expect("8 bytes"));
    let path = own(dir, super::run_owner(), StateSub::Places, &format!("{nonce:016x}.json")).map_err(bad_name)?;
    std::fs::create_dir_all(dir.path().join(StateSub::Places.folder()))?;
    write_places(path.path(), record)
}

/// One pass over every place record: each listed name still there is
/// deleted again by name (a tokened name whatever its identity reads, a
/// final name only while its identity is unchanged; a final holding another
/// file counts as gone). A record whose names were all gone at two passes
/// is dropped. Answers how many names were deleted.
pub fn repeat_deletes(dir: &StateDir) -> usize {
    let Ok(entries) = std::fs::read_dir(dir.path().join(StateSub::Places.folder())) else { return 0 };
    let mut deleted = 0;
    for path in entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "json")) {
        let Ok(mut record) = std::fs::read(&path)
            .and_then(|bytes| serde_json::from_slice::<PlaceRecord>(&bytes).map_err(io::Error::other)) else {
            log!("snapflare: place record {} unreadable, kept", path.display());
            continue;
        };
        let mut clean = true;
        for listed in &record.deleted {
            let file = match OpenOptions::new().access_mode(DELETE.0 | FILE_READ_ATTRIBUTES.0).share_mode(7).open(&listed.path) {
                Ok(file) => file,
                Err(e) if matches!(e.raw_os_error(), Some(2 | 3)) => continue,
                Err(_) => { clean = false; continue; }
            };
            let tokened = listed.path.file_name().is_some_and(|n| n.to_string_lossy().contains(".snapflare-"));
            let ours = tokened || super::identity_of(&file).is_ok_and(|id| listed.id.unchanged(&id));
            if !ours { continue; }
            clean = false;
            point(PlaceStep::RepeatDeletes);
            if delete_by_handle(&file).is_ok() { deleted += 1; }
        }
        if clean { record.clean_passes = record.clean_passes.saturating_add(1); }
        let kept = if record.clean_passes >= 2 {
            std::fs::remove_file(&path)
        } else if clean {
            write_places(&path, &record)
        } else {
            Ok(())
        };
        if let Err(e) = kept { log!("snapflare: place record {}: {e}", path.display()); }
    }
    deleted
}

/// The hold: under the held lock, the record written (`state: Holding`)
/// unless it is there, the local file `src` renamed with no replace into
/// `held/<A>.<nonce>.<ext>`, then the held file flushed. Each part already
/// done is passed over, so a resume runs the same call; a local file that
/// another program deleted leaves the record with `copy: false`. Answers
/// the held file.
pub fn hold_placed(dir: &StateDir, src: &OwnPath, record: &HeldRecord) -> io::Result<OwnPath> {
    let ext = record.final_path.extension().map(|e| e.to_string_lossy().into_owned()).filter(|e| !e.is_empty() && e != "json")
        .unwrap_or_else(|| "bin".to_owned());
    let held = own(dir, src.owner(), StateSub::Held, &format!("{:016x}.{ext}", record.nonce)).map_err(bad_name)?;
    let rec_path = own(dir, src.owner(), StateSub::Held, &format!("{:016x}.json", record.nonce)).map_err(bad_name)?;
    std::fs::create_dir_all(held_folder(dir))?;
    dir.held_lock().hold(|()| {
        point(PlaceStep::WriteHeldRecord);
        if !rec_path.path().exists() { rewrite_record(rec_path.path(), record)?; }
        point(PlaceStep::HoldLocal);
        if src.path().exists() {
            match super::rename_no_replace(&ExitFlag::new(), super::MoveFrom::Path(src.path()), held.path()) {
                MoveAnswer::Moved => {}
                other => return Err(io::Error::other(format!("the local copy was not held: {other:?}"))),
            }
        } else if !held.path().exists() {
            let mut no_copy = read_record(rec_path.path())?;
            no_copy.copy = false;
            rewrite_record(rec_path.path(), &no_copy)?;
        }
        point(PlaceStep::SyncHeld);
        // Windows has no folder sync; flushing the renamed file commits
        // its rename.
        if held.path().exists() { OpenOptions::new().write(true).open(held.path())?.sync_all()?; }
        Ok(held.clone())
    })
}

/// MarkHeld: the record of `nonce` rewritten `state: Held`.
pub fn mark_held(dir: &StateDir, nonce: u64) -> io::Result<()> {
    dir.held_lock().hold(|()| {
        let path = record_path(dir, nonce).ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
        let mut record = read_record(&path)?;
        if record.state == HeldState::Holding { record.state = HeldState::Held; }
        rewrite_record(&path, &record)
    })
}

/// The release pass for the volume `volume`: on a later boot than each
/// copy's hold, every held (or told) copy whose final is on that volume is
/// read back past the cache. Equal: the held file deleted, then its record.
/// Gone or other bytes: the record turns `Told` and the person is told, the
/// copy kept. A volume not there, or another volume at the final's root,
/// skips the copy until a later pass; so does a read with no answer.
/// Records still `Holding` belong to their placement's resume.
pub fn release_held(dir: &StateDir, exit: &ExitFlag, volume: &VolumeId) -> Vec<HeldNotice> {
    snapflare_platform::wake::on_worker(|t| {
        let mut notices = Vec::new();
        for (path, mut record) in held_records(dir) {
            if exit.is_set() { break; }
            if record.dest != *volume || record.state == HeldState::Holding || !later_cold_boot(&record.placed_boot) {
                continue;
            }
            if super::volume_id(&root_of(&record.final_path)).ok().as_ref() != Some(volume) { continue; }
            let held = held_file(dir, record.nonce);
            point(PlaceStep::ReleaseReadBack);
            let read = read_back(t, exit, format!("{volume:?}"), &record.final_path, record.len, record.sha256);
            match read {
                Read::Equal { .. } => {
                    if let Err(e) = drop_held(dir, &[record.nonce]) { log!("snapflare: held copy not released: {e}"); }
                }
                Read::Gone | Read::Differs => {
                    let copy = record.copy && held.is_some();
                    point(PlaceStep::MarkTold);
                    (record.state, record.copy) = (HeldState::Told, copy);
                    if let Err(e) = dir.held_lock().hold(|()| rewrite_record(&path, &record)) {
                        log!("snapflare: held record not rewritten: {e}");
                        continue;
                    }
                    let name = record.final_path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    let drive = drive_of(&record.final_path);
                    notices.push(match (read, copy) {
                        (Read::Gone, true) => HeldNotice::Gone { nonce: record.nonce, name, drive },
                        _ => HeldNotice::NotWhole { nonce: record.nonce, name, drive, copy },
                    });
                }
                _ => {}
            }
        }
        notices
    })
    .unwrap_or_default()
}

/// The copies told at an earlier start and still waiting for the person's
/// pick, told again (no read-back, no record written) so their picks
/// survive a restart: gone when nothing is at the final's name now, not
/// whole otherwise. Only a copy whose held file is there has picks.
pub fn told_again(dir: &StateDir) -> Vec<HeldNotice> {
    held_records(dir).into_iter()
        .filter(|(_, r)| r.state == HeldState::Told && r.copy && held_file(dir, r.nonce).is_some())
        .map(|(_, r)| {
            let name = r.final_path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let drive = drive_of(&r.final_path);
            if r.final_path.exists() {
                HeldNotice::NotWhole { nonce: r.nonce, name, drive, copy: true }
            } else {
                HeldNotice::Gone { nonce: r.nonce, name, drive }
            }
        })
        .collect()
}

/// Deletes the held copies `nonces`: under the held lock, each held file
/// (DeleteHeld), then its record (DropHeldRecord). Nothing else is ever
/// deleted here: never a final, never another record's file.
pub fn drop_held(dir: &StateDir, nonces: &[u64]) -> io::Result<()> {
    let gone_ok = |r: io::Result<()>| match r {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    };
    dir.held_lock().hold(|()| {
        for &nonce in nonces {
            if let Some(file) = held_file(dir, nonce) {
                point(PlaceStep::DeleteHeld);
                gone_ok(std::fs::remove_file(file))?;
            }
            if let Some(record) = record_path(dir, nonce) {
                point(PlaceStep::DropHeldRecord);
                gone_ok(std::fs::remove_file(record))?;
            }
        }
        Ok(())
    })
}

/// The held bytes per destination drive, for the room words and Settings'
/// row: the copies whose held file is there.
pub fn held_bytes(dir: &StateDir) -> Vec<HeldOn> {
    let mut on: Vec<HeldOn> = Vec::new();
    for (_, record) in held_records(dir) {
        if !record.copy || held_file(dir, record.nonce).is_none() { continue; }
        let drive = drive_of(&record.final_path);
        match on.iter_mut().find(|h| h.drive == drive) {
            Some(held) => held.bytes += record.len,
            None => on.push(HeldOn { drive, bytes: record.len }),
        }
    }
    on
}

#[cfg(test)]
mod tests {
    use super::*;
    use snapflare_core::run::{HeldWhy, WallTime};
    use snapflare_platform::wake::{start_named, Body};
    use std::time::Duration;

    const TOKEN: RunToken = RunToken::from_raw(0xa1);

    /// Runs `body` on a worker thread, as every held-copy job runs.
    fn worker(body: impl FnOnce() + Send + 'static) {
        let (tx, rx) = std::sync::mpsc::channel();
        start_named("work-test", Body::new(move |_| {
            let _ = tx.send(std::panic::catch_unwind(std::panic::AssertUnwindSafe(body)));
        })).unwrap();
        if let Err(panic) = rx.recv_timeout(Duration::from_secs(120)).expect("the body ended") {
            std::panic::resume_unwind(panic);
        }
    }

    struct Bed {
        root: PathBuf,
        dir: StateDir,
        dest: PathBuf,
        volume: VolumeId,
    }

    fn bed(tag: &str) -> Bed {
        let root = std::env::temp_dir().join(format!("snapflare-held-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dest = root.join("dest");
        std::fs::create_dir_all(&dest).unwrap();
        let dir = super::super::at(&root.join("state")).unwrap();
        let volume = super::super::volume_id(&root_of(&dest)).unwrap();
        Bed { root, dir, dest, volume }
    }

    /// A placed final and its local copy held, as a hold on an earlier boot
    /// leaves them.
    fn held(bed: &Bed, nonce: u64, bytes: &[u8]) -> (PathBuf, HeldRecord) {
        let final_path = bed.dest.join(format!("{nonce}.mp4"));
        std::fs::write(&final_path, bytes).unwrap();
        let src = own(&bed.dir, TOKEN, StateSub::RecWork, &format!("{nonce}.mp4")).unwrap();
        std::fs::create_dir_all(src.path().parent().unwrap()).unwrap();
        std::fs::write(src.path(), bytes).unwrap();
        let BootRead::Windows { boot_id } = boot_read() else { unreachable!() };
        let record = HeldRecord {
            nonce,
            why: HeldWhy::UnprovenRead,
            final_path: final_path.clone(),
            dest: bed.volume.clone(),
            rel: PathBuf::from("dest"),
            len: bytes.len() as u64,
            sha256: Sha256::digest(bytes).into(),
            placed_boot: BootRead::Windows { boot_id: boot_id.wrapping_sub(1) },
            state: HeldState::Holding,
            unseen_boots: 0,
            last_seen: WallTime::now(),
            copy: true,
        };
        let held = hold_placed(&bed.dir, &src, &record).unwrap();
        assert!(!src.path().exists() && std::fs::read(held.path()).unwrap() == bytes);
        mark_held(&bed.dir, nonce).unwrap();
        (final_path, record)
    }

    fn state_of(bed: &Bed, nonce: u64) -> Option<HeldState> {
        record_path(&bed.dir, nonce).map(|p| read_record(&p).unwrap().state)
    }

    #[test]
    fn a_held_copy_is_released_only_on_an_equal_read_back() {
        worker(|| {
            let bed = bed("release");
            let exit = ExitFlag::new();
            let (final_path, _) = held(&bed, 1, b"the recording");
            let (gone_path, _) = held(&bed, 2, b"another recording");
            std::fs::write(&final_path, b"the recordinG").unwrap();
            std::fs::remove_file(&gone_path).unwrap();
            let notices = release_held(&bed.dir, &exit, &bed.volume);
            assert_eq!(notices.len(), 2, "{notices:?}");
            assert!(matches!(&notices[0], HeldNotice::NotWhole { nonce: 1, copy: true, name, .. } if name == "1.mp4"));
            assert!(matches!(&notices[1], HeldNotice::Gone { nonce: 2, .. }));
            assert!(held_file(&bed.dir, 1).is_some() && held_file(&bed.dir, 2).is_some(), "both copies kept");
            assert_eq!(state_of(&bed, 1), Some(HeldState::Told));
            assert_eq!(held_bytes(&bed.dir).iter().map(|h| h.bytes).sum::<u64>(), 13 + 17);

            // Whole again: released, the held file and then its record.
            std::fs::write(&final_path, b"the recording").unwrap();
            let notices = release_held(&bed.dir, &exit, &bed.volume);
            assert!(notices.iter().all(|n| !matches!(n, HeldNotice::NotWhole { nonce: 1, .. })), "{notices:?}");
            assert!(held_file(&bed.dir, 1).is_none() && record_path(&bed.dir, 1).is_none());
            assert_eq!(std::fs::read(&final_path).unwrap(), b"the recording", "the final is never touched");
            assert!(held_file(&bed.dir, 2).is_some(), "the gone one stays held");
            drop(bed.dir);
            let _ = std::fs::remove_dir_all(&bed.root);
        });
    }

    #[test]
    fn the_same_boot_a_holding_record_and_another_volume_release_nothing() {
        worker(|| {
            let bed = bed("skip");
            let exit = ExitFlag::new();
            let (_, mut record) = held(&bed, 3, b"bytes");
            let path = record_path(&bed.dir, 3).unwrap();
            record.placed_boot = boot_read();
            record.state = HeldState::Held;
            rewrite_record(&path, &record).unwrap();
            assert!(release_held(&bed.dir, &exit, &bed.volume).is_empty());
            assert!(held_file(&bed.dir, 3).is_some(), "the same boot proves nothing");
            let BootRead::Windows { boot_id } = boot_read() else { unreachable!() };
            record.placed_boot = BootRead::Windows { boot_id: boot_id.wrapping_add(5) };
            record.state = HeldState::Holding;
            rewrite_record(&path, &record).unwrap();
            assert!(release_held(&bed.dir, &exit, &bed.volume).is_empty());
            assert!(held_file(&bed.dir, 3).is_some(), "a Holding record is its placement's");
            record.state = HeldState::Held;
            rewrite_record(&path, &record).unwrap();
            let elsewhere = VolumeId::Share { server: "nas".into(), share: "x".into(), serial: None };
            assert!(release_held(&bed.dir, &exit, &elsewhere).is_empty());
            assert!(held_file(&bed.dir, 3).is_some());
            assert!(release_held(&bed.dir, &exit, &bed.volume).is_empty());
            assert!(held_file(&bed.dir, 3).is_none(), "released on its own volume at a later boot");
            drop(bed.dir);
            let _ = std::fs::remove_dir_all(&bed.root);
        });
    }

    /// A copy told at an earlier start is told again at the next, its
    /// picks with it, as gone or not whole by what is at its final's name
    /// now; an untold copy is not.
    #[test]
    fn a_restart_tells_the_told_copies_again() {
        let bed = bed("told-again");
        let (final_1, _) = held(&bed, 11, b"one");
        let (final_2, _) = held(&bed, 12, b"two");
        let _ = held(&bed, 13, b"three");
        for nonce in [11, 12] {
            let path = record_path(&bed.dir, nonce).unwrap();
            let mut record = read_record(&path).unwrap();
            record.state = HeldState::Told;
            rewrite_record(&path, &record).unwrap();
        }
        std::fs::write(&final_1, b"changed").unwrap();
        std::fs::remove_file(&final_2).unwrap();
        let again = told_again(&bed.dir);
        assert_eq!(again.len(), 2, "{again:?}");
        assert!(matches!(&again[0], HeldNotice::NotWhole { nonce: 11, copy: true, .. }), "{again:?}");
        assert!(matches!(&again[1], HeldNotice::Gone { nonce: 12, .. }), "{again:?}");
        assert_eq!(state_of(&bed, 11), Some(HeldState::Told), "nothing written");
        drop(bed.dir);
        let _ = std::fs::remove_dir_all(&bed.root);
    }

    #[test]
    fn a_hold_whose_local_file_went_keeps_a_record_with_no_copy() {
        let bed = bed("nocopy");
        let src = own(&bed.dir, TOKEN, StateSub::RecWork, "gone.mp4").unwrap();
        let record = HeldRecord {
            nonce: 9, why: HeldWhy::Unlisted, final_path: bed.dest.join("gone.mp4"), dest: bed.volume.clone(),
            rel: PathBuf::new(), len: 1, sha256: [0; 32], placed_boot: boot_read(), state: HeldState::Holding,
            unseen_boots: 0, last_seen: WallTime(0), copy: true,
        };
        hold_placed(&bed.dir, &src, &record).unwrap();
        let read = read_record(&record_path(&bed.dir, 9).unwrap()).unwrap();
        assert!(!read.copy);
        assert!(held_file(&bed.dir, 9).is_none());
        assert!(held_bytes(&bed.dir).is_empty());
        drop_held(&bed.dir, &[9]).unwrap();
        assert!(record_path(&bed.dir, 9).is_none());
        drop(bed.dir);
        let _ = std::fs::remove_dir_all(&bed.root);
    }

    #[test]
    fn a_place_record_repeats_its_deletes_and_is_dropped_after_two_clean_passes() {
        let bed = bed("places");
        let part = bed.dest.join("a.png.00000000000000a1-00000007-0000000000000001.snapflare-place-part");
        let final_path = bed.dest.join("other.png");
        std::fs::write(&part, b"part").unwrap();
        std::fs::write(&final_path, b"theirs").unwrap();
        let id = |p: &Path| super::super::identity_of(&File::open(p).unwrap()).unwrap();
        let mut stale = id(&final_path);
        stale.len += 1;
        let record = PlaceRecord {
            dest: bed.volume.clone(),
            folder_rel: PathBuf::from("dest"),
            deleted: vec![
                snapflare_core::run::Deleted { path: part.clone(), id: id(&part) },
                snapflare_core::run::Deleted { path: final_path.clone(), id: stale },
            ],
            written: WallTime::now(),
            boot: boot_read(),
            clean_passes: 0,
        };
        write_place_record(&bed.dir, &record).unwrap();
        write_place_record(&bed.dir, &record).unwrap();
        let places = bed.dir.path().join("places");
        assert_eq!(std::fs::read_dir(&places).unwrap().count(), 1, "one placement, one record");
        assert_eq!(repeat_deletes(&bed.dir), 1);
        assert!(!part.exists(), "a tokened name goes whatever its identity");
        assert!(final_path.exists(), "a final holding another file is left");
        assert_eq!(repeat_deletes(&bed.dir), 0);
        assert_eq!(std::fs::read_dir(&places).unwrap().count(), 1);
        assert_eq!(repeat_deletes(&bed.dir), 0);
        assert_eq!(std::fs::read_dir(&places).unwrap().count(), 0, "dropped after two clean passes");
        drop(bed.dir);
        let _ = std::fs::remove_dir_all(&bed.root);
    }

    #[test]
    fn a_drive_reads_from_its_path() {
        assert_eq!(drive_of(Path::new(r"E:\shots\a.png")), "E:");
        assert_eq!(drive_of(Path::new(r"\\nas\photos\a.png")), r"\\nas\photos");
        assert!(later_cold_boot(&BootRead::Windows { boot_id: 0 }) != (boot_read() == BootRead::Windows { boot_id: 0 }));
        assert!(!later_cold_boot(&boot_read()));
    }
}
