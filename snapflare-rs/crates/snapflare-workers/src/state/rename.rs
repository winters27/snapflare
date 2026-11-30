//! The one no-replace rename, its answer for every Windows code, and the
//! short wait a create or rename takes onto a name this run just deleted.

use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::ffi::OsStrExt as _;
use std::os::windows::fs::OpenOptionsExt as _;
use std::os::windows::io::AsRawHandle as _;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use snapflare_core::run::{DeniedWhy, MoveAnswer};
use snapflare_platform::child_api::{ExitFlag, StateDir};
use windows::core::PCWSTR;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    FileRenameInfo, MoveFileExW, SetFileInformationByHandle, DELETE, FILE_ADD_FILE, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_READ_ATTRIBUTES, FILE_RENAME_INFO, MOVEFILE_WRITE_THROUGH,
};
use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Favorites, FOLDERID_Music, FOLDERID_Pictures, FOLDERID_Videos,
};

use super::reg::Key;
use crate::files::{DELETE_RECENT, DELETE_SETTLE};

/// What is renamed: a file by its name, or the file an open handle (opened
/// with `DELETE` access) is on.
#[derive(Clone, Copy, Debug)]
pub enum MoveFrom<'a> {
    Path(&'a Path),
    Handle(&'a File),
}

/// Error 5's one retry comes after this.
const DENIED_RETRY: Duration = Duration::from_millis(50);

/// Every share mode, so a look never refuses another program's open.
const SHARE_ALL: u32 = 7;

/// Rename `from` to `to` only if nothing is at `to`: `MoveFileExW` written
/// through, or the handle's `FILE_RENAME_INFO` with the full destination
/// path and no replace. Never waits on the exit flag; it is read before
/// each try.
pub fn rename_no_replace(exit: &ExitFlag, from: MoveFrom<'_>, to: &Path) -> MoveAnswer {
    if exit.is_set() { return MoveAnswer::Stopped; }
    let mut code = match attempt(from, to) {
        Ok(()) => return MoveAnswer::Moved,
        Err(code) => code,
    };
    if code == 5 {
        thread::sleep(DENIED_RETRY);
        if exit.is_set() { return MoveAnswer::Stopped; }
        code = match attempt(from, to) {
            Ok(()) => return MoveAnswer::Moved,
            Err(code) => code,
        };
    }
    match code_answer(code) {
        Code::Answer(answer) => answer,
        Code::Denied => denied_look(from, to),
        Code::Missing => missing_look(from, to),
    }
}

/// One rename try, as its Win32 error code.
fn attempt(from: MoveFrom<'_>, to: &Path) -> Result<(), u32> {
    match from {
        MoveFrom::Path(from) => {
            let (from_w, to_w) = (super::wide(from), super::wide(to));
            // SAFETY: both names are NUL-ended and live for the call.
            unsafe { MoveFileExW(PCWSTR(from_w.as_ptr()), PCWSTR(to_w.as_ptr()), MOVEFILE_WRITE_THROUGH) }
                .map_err(|e| super::win32_code(&e))
        }
        MoveFrom::Handle(file) => rename_handle(file, to),
    }
}

/// `FILE_RENAME_INFO` on `file`'s handle: the full destination path (a bare
/// name would resolve against the process's current folder), no replace.
fn rename_handle(file: &File, to: &Path) -> Result<(), u32> {
    let full = std::path::absolute(to).map_err(|e| e.raw_os_error().unwrap_or(87) as u32)?;
    let name: Vec<u16> = full.as_os_str().encode_wide().collect();
    let head = std::mem::size_of::<FILE_RENAME_INFO>();
    let bytes = head + name.len() * 2;
    // u64 words keep the struct's alignment.
    let mut buf = vec![0u64; bytes.div_ceil(8)];
    let info = buf.as_mut_ptr().cast::<FILE_RENAME_INFO>();
    // SAFETY: the buffer holds the struct and the name after it; the name's
    // length is its byte count with no NUL, as the call reads it.
    unsafe {
        (*info).Anonymous.ReplaceIfExists = false;
        (*info).RootDirectory = HANDLE::default();
        (*info).FileNameLength = (name.len() * 2) as u32;
        let first = std::ptr::addr_of_mut!((*info).FileName).cast::<u16>();
        std::ptr::copy_nonoverlapping(name.as_ptr(), first, name.len());
        SetFileInformationByHandle(HANDLE(file.as_raw_handle()), FileRenameInfo, info.cast(), bytes as u32)
    }
    .map_err(|e| super::win32_code(&e))
}

/// A Windows code's meaning for a rename or a create, before the looks
/// error 5 and errors 2 and 3 need.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Code {
    Answer(MoveAnswer),
    /// 5: delete-pending, no delete right, a refusing folder or Controlled
    /// folder access.
    Denied,
    /// 2 or 3: the target's folder or the source is gone.
    Missing,
}

/// The code map: 80 and 183 Taken; 32 and 33 Busy; 1, 17, 50 and 87
/// Unsupported (the next capability); 19 (write-protected) Denied by the
/// folder; 21, 64 and 1167 the target's folder gone; 5, 2 and 3 by their
/// looks; any other code Io.
pub(crate) fn code_answer(code: u32) -> Code {
    match code {
        80 | 183 => Code::Answer(MoveAnswer::Taken),
        32 | 33 => Code::Answer(MoveAnswer::Busy),
        1 | 17 | 50 | 87 => Code::Answer(MoveAnswer::Unsupported),
        19 => Code::Answer(MoveAnswer::Denied { why: DeniedWhy::Folder }),
        21 | 64 | 1167 => Code::Answer(MoveAnswer::TargetFolderGone),
        5 => Code::Denied,
        2 | 3 => Code::Missing,
        other => Code::Answer(MoveAnswer::Io { why: io::Error::from_raw_os_error(other as i32).to_string() }),
    }
}

/// `path` opened with only `access`, sharing everything; a folder takes
/// backup semantics. The answer is the open's Win32 code.
fn open_code(path: &Path, access: u32, folder: bool) -> Result<(), u32> {
    let mut options = OpenOptions::new();
    options.access_mode(access).share_mode(SHARE_ALL);
    if folder { options.custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0); }
    options.open(path).map(drop).map_err(|e| e.raw_os_error().unwrap_or(0) as u32)
}

/// Error 5's three meanings, in one order: the source with
/// `FILE_READ_ATTRIBUTES` (5 or 2: delete-pending, Busy); Controlled folder
/// access (on, and the folder under a protected root); the source with
/// `DELETE` (5: no delete right); the folder with `FILE_ADD_FILE` (5: the
/// folder refuses, anything else Busy). A handle's source is already open
/// with `DELETE`, so it skips the source's two looks.
fn denied_look(from: MoveFrom<'_>, to: &Path) -> MoveAnswer {
    let folder = to.parent().unwrap_or(to);
    if let MoveFrom::Path(source) = from {
        if matches!(open_code(source, FILE_READ_ATTRIBUTES.0, false), Err(5 | 2)) { return MoveAnswer::Busy; }
    }
    if controlled_folder_access_on() && under_protected_root(folder) {
        return MoveAnswer::Denied { why: DeniedWhy::ControlledFolder };
    }
    if let MoveFrom::Path(source) = from {
        if open_code(source, DELETE.0 | FILE_READ_ATTRIBUTES.0, false) == Err(5) {
            return MoveAnswer::Denied { why: DeniedWhy::NoDelete };
        }
    }
    match open_code(folder, FILE_ADD_FILE.0, true) {
        Err(5) => MoveAnswer::Denied { why: DeniedWhy::Folder },
        _ => MoveAnswer::Busy,
    }
}

/// A create in `folder` refused with error 5: Controlled folder access
/// first, then the folder with `FILE_ADD_FILE` (5: the folder refuses,
/// anything else Busy).
pub(crate) fn create_denied(folder: &Path) -> MoveAnswer {
    if controlled_folder_access_on() && under_protected_root(folder) {
        return MoveAnswer::Denied { why: DeniedWhy::ControlledFolder };
    }
    match open_code(folder, FILE_ADD_FILE.0, true) {
        Err(5) => MoveAnswer::Denied { why: DeniedWhy::Folder },
        _ => MoveAnswer::Busy,
    }
}

/// Errors 2 and 3: the target's folder first, then the source.
fn missing_look(from: MoveFrom<'_>, to: &Path) -> MoveAnswer {
    let folder = to.parent().unwrap_or(to);
    if matches!(open_code(folder, FILE_READ_ATTRIBUTES.0, true), Err(2 | 3)) { return MoveAnswer::TargetFolderGone; }
    match from {
        MoveFrom::Path(source) => match open_code(source, FILE_READ_ATTRIBUTES.0, false) {
            Err(2 | 3) => MoveAnswer::SourceGone,
            _ => MoveAnswer::Io { why: io::Error::from_raw_os_error(2).to_string() },
        },
        // An open handle whose rename finds no file: it was deleted under us.
        MoveFrom::Handle(_) => MoveAnswer::SourceGone,
    }
}

/// Defender's Controlled folder access keys: the policy first, then the
/// setting.
const CFA_KEYS: [&str; 2] = [
    r"SOFTWARE\Policies\Microsoft\Windows Defender\Windows Defender Exploit Guard\Controlled Folder Access",
    r"SOFTWARE\Microsoft\Windows Defender\Windows Defender Exploit Guard\Controlled Folder Access",
];

/// Whether Controlled folder access blocks: either key's
/// `EnableControlledFolderAccess` reads 1 (0 is off, 2 to 4 audit only). An
/// unreadable key is unknown, never on.
fn controlled_folder_access_on() -> bool {
    CFA_KEYS.iter().any(|sub| {
        Key::open(HKEY_LOCAL_MACHINE, sub).and_then(|key| key.dword("EnableControlledFolderAccess")) == Some(1)
    })
}

/// Whether `folder` is under a folder Controlled folder access protects:
/// Windows' own (Documents, Pictures, Videos, Music, Desktop, Favorites) or
/// one added under either key's `ProtectedFolders`.
fn under_protected_root(folder: &Path) -> bool {
    let own = [FOLDERID_Documents, FOLDERID_Pictures, FOLDERID_Videos, FOLDERID_Music, FOLDERID_Desktop,
        FOLDERID_Favorites];
    let mut roots: Vec<PathBuf> = own.iter().filter_map(|id| super::known_folder(id).ok()).collect();
    for sub in CFA_KEYS {
        if let Some(key) = Key::open(HKEY_LOCAL_MACHINE, &format!(r"{sub}\ProtectedFolders")) {
            roots.extend(key.value_names().into_iter().map(PathBuf::from));
        }
    }
    roots.iter().any(|root| super::under_root(folder, root))
}

/// Records that this run deleted or renamed away `path` on a destination,
/// and drops the records older than `DELETE_RECENT`.
pub fn note_deleted(dir: &StateDir, path: &Path) {
    let now = Instant::now();
    let mut deleted = dir.deleted().lock().unwrap_or_else(|p| p.into_inner());
    deleted.retain(|_, at| now.duration_since(*at) < DELETE_RECENT);
    deleted.insert(super::plain(path).into(), now);
}

/// Whether this run deleted `path` within `DELETE_RECENT`.
fn recently_deleted(dir: &StateDir, path: &Path) -> bool {
    let deleted = dir.deleted().lock().unwrap_or_else(|p| p.into_inner());
    deleted.get(&PathBuf::from(super::plain(path))).is_some_and(|at| at.elapsed() < DELETE_RECENT)
}

/// A rename answer that may be our own delete of that name still pending:
/// what 80, 183 and 5 answer.
pub fn delete_pending(answer: &MoveAnswer) -> bool {
    matches!(answer, MoveAnswer::Taken | MoveAnswer::Busy | MoveAnswer::Denied { .. })
}

/// Runs `attempt`, a create or rename onto `to`. When it answers
/// `pending` and this run deleted `to` within `DELETE_RECENT`, it waits and
/// runs once more, and that answer stands.
pub fn settle_after_delete<T>(dir: &StateDir, to: &Path, pending: impl Fn(&T) -> bool, mut attempt: impl FnMut() -> T) -> T {
    let first = attempt();
    if !pending(&first) || !recently_deleted(dir, to) { return first; }
    // One plain retry after DELETE_SETTLE's first wait, not its whole
    // backoff: Brandon's cut of 2026-11-26 (item 3).
    thread::sleep(DELETE_SETTLE[0]);
    attempt()
}

/// `rename_no_replace` onto a name this run may have just deleted: the
/// settle's one retry, after which a 5 is Busy (the delete still pending),
/// never a refusal.
pub fn rename_after_delete(dir: &StateDir, exit: &ExitFlag, from: MoveFrom<'_>, to: &Path) -> MoveAnswer {
    let settled = recently_deleted(dir, to);
    let answer = settle_after_delete(dir, to, delete_pending, || rename_no_replace(exit, from, to));
    match answer {
        MoveAnswer::Denied { .. } if settled => MoveAnswer::Busy,
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("snapflare-rename-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_taken_final_is_refused_and_both_files_stay() {
        let dir = scratch("taken");
        let (part, done) = (dir.join("a.part"), dir.join("a.png"));
        std::fs::write(&part, b"new").unwrap();
        std::fs::write(&done, b"old").unwrap();
        let exit = ExitFlag::new();
        assert_eq!(rename_no_replace(&exit, MoveFrom::Path(&part), &done), MoveAnswer::Taken);
        assert_eq!(std::fs::read(&part).unwrap(), b"new");
        assert_eq!(std::fs::read(&done).unwrap(), b"old");
        let by_handle = OpenOptions::new().access_mode(DELETE.0 | FILE_READ_ATTRIBUTES.0).share_mode(SHARE_ALL)
            .open(&part).unwrap();
        assert_eq!(rename_no_replace(&exit, MoveFrom::Handle(&by_handle), &done), MoveAnswer::Taken);
        drop(by_handle);
        assert_eq!(std::fs::read(&done).unwrap(), b"old");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_free_name_is_moved_onto_by_name_or_by_handle() {
        let dir = scratch("free");
        let exit = ExitFlag::new();
        std::fs::write(dir.join("a.part"), b"one").unwrap();
        assert_eq!(rename_no_replace(&exit, MoveFrom::Path(&dir.join("a.part")), &dir.join("a.png")), MoveAnswer::Moved);
        assert_eq!(std::fs::read(dir.join("a.png")).unwrap(), b"one");
        std::fs::write(dir.join("b.part"), b"two").unwrap();
        let by_handle = OpenOptions::new().access_mode(DELETE.0 | FILE_READ_ATTRIBUTES.0).share_mode(SHARE_ALL)
            .open(dir.join("b.part")).unwrap();
        assert_eq!(rename_no_replace(&exit, MoveFrom::Handle(&by_handle), &dir.join("b.png")), MoveAnswer::Moved);
        drop(by_handle);
        assert_eq!(std::fs::read(dir.join("b.png")).unwrap(), b"two");
        assert!(!dir.join("b.part").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_gone_folder_a_gone_source_and_the_exit_flag_answer_as_such() {
        let dir = scratch("gone");
        let exit = ExitFlag::new();
        std::fs::write(dir.join("a.part"), b"x").unwrap();
        assert_eq!(rename_no_replace(&exit, MoveFrom::Path(&dir.join("a.part")), &dir.join("no").join("a.png")),
            MoveAnswer::TargetFolderGone);
        assert_eq!(rename_no_replace(&exit, MoveFrom::Path(&dir.join("none.part")), &dir.join("a.png")),
            MoveAnswer::SourceGone);
        exit.set();
        assert_eq!(rename_no_replace(&exit, MoveFrom::Path(&dir.join("a.part")), &dir.join("a.png")), MoveAnswer::Stopped);
        assert!(dir.join("a.part").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn every_listed_code_has_its_answer_and_any_other_is_io() {
        let answer = |code| match code_answer(code) { Code::Answer(a) => Some(a), _ => None };
        for code in [80, 183] { assert_eq!(answer(code), Some(MoveAnswer::Taken), "{code}"); }
        for code in [32, 33] { assert_eq!(answer(code), Some(MoveAnswer::Busy), "{code}"); }
        for code in [1, 17, 50, 87] { assert_eq!(answer(code), Some(MoveAnswer::Unsupported), "{code}"); }
        assert_eq!(answer(19), Some(MoveAnswer::Denied { why: DeniedWhy::Folder }));
        for code in [21, 64, 1167] { assert_eq!(answer(code), Some(MoveAnswer::TargetFolderGone), "{code}"); }
        assert_eq!(code_answer(5), Code::Denied);
        for code in [2, 3] { assert_eq!(code_answer(code), Code::Missing, "{code}"); }
        assert!(matches!(answer(1392), Some(MoveAnswer::Io { .. })), "an unlisted code");
    }

    #[test]
    fn a_name_just_deleted_gets_one_plain_retry() {
        let root = scratch("settle");
        let dir = super::super::at(&root.join("state")).unwrap();
        let name = root.join("a.png");
        let tries = Cell::new(0);
        let refused_then_free = || { tries.set(tries.get() + 1); tries.get() > 1 };
        // Not deleted by this run: the first answer stands.
        assert!(!settle_after_delete(&dir, &name, |ok: &bool| !ok, refused_then_free));
        assert_eq!(tries.get(), 1);
        note_deleted(&dir, &name);
        tries.set(0);
        assert!(settle_after_delete(&dir, &name, |ok: &bool| !ok, refused_then_free), "the retry lands");
        assert_eq!(tries.get(), 2);
        tries.set(0);
        assert!(!settle_after_delete(&dir, &name, |ok: &bool| !ok, || { tries.set(tries.get() + 1); false }));
        assert_eq!(tries.get(), 2, "one retry, no more");
        drop(dir);
        let _ = std::fs::remove_dir_all(&root);
    }
}
