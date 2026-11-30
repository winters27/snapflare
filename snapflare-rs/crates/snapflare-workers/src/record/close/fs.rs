//! The file steps the close takes, as one trait: the real volumes on
//! Windows, and the crash test's fake volumes. Each call is one step of the
//! close, made after its `close::step`.

use std::path::{Path, PathBuf};

use snapflare_core::run::{DestKind, FileIdentity, IdentityMatch as _, MoveAnswer};

use super::Step;

/// A refused file step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FsError {
    NotFound,
    Taken,
    Busy,
    /// The folder's volume is offline or pulled.
    Gone,
    /// A flush or sync answered an error.
    Refused,
    Io(String),
}

impl std::fmt::Display for FsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FsError::NotFound => f.write_str("not found"),
            FsError::Taken => f.write_str("the name is taken"),
            FsError::Busy => f.write_str("another program is using it"),
            FsError::Gone => f.write_str("the folder can't be reached"),
            FsError::Refused => f.write_str("the disk refused to flush it"),
            FsError::Io(why) => f.write_str(why),
        }
    }
}

/// The close's file steps.
pub trait CloseFs {
    /// The step about to run, for a test's adversaries.
    fn at_step(&mut self, _step: Step) {}
    fn exists(&mut self, path: &Path) -> Result<bool, FsError>;
    /// An exclusive create of an empty file: its identity.
    fn create_new(&mut self, path: &Path) -> Result<FileIdentity, FsError>;
    fn identity(&mut self, path: &Path) -> Result<FileIdentity, FsError>;
    /// A delete by name; a missing file is already gone.
    fn delete(&mut self, path: &Path) -> Result<(), FsError>;
    /// Windows' one-step delete of a final name by identity: `Ok(true)` when
    /// ours was there and is gone (or nothing was), `Ok(false)` when another
    /// file is at the name, which is left.
    fn delete_checked(&mut self, path: &Path, want: &FileIdentity) -> Result<bool, FsError>;
    fn move_no_replace(&mut self, from: &Path, to: &Path) -> MoveAnswer;
    /// The file's data and length made durable.
    fn flush(&mut self, path: &Path) -> Result<(), FsError>;
    /// A folder (by its `folder_key`) synced: its creates, deletes and
    /// renames made durable.
    fn sync_folder(&mut self, folder: &Path) -> Result<(), FsError>;
    /// Which folder a path is in, as a key.
    fn folder_key(&self, path: &Path) -> PathBuf;
    /// The folders holding a delete that no sync has made durable yet.
    fn pending_deletes(&self) -> Vec<PathBuf>;
    /// Free bytes on the volume holding `path`, when they can be read.
    fn free_space(&mut self, _path: &Path) -> Option<u64> { None }
    /// Whether the folder's volume is there now (not offline, not pulled).
    fn reachable(&mut self, _folder: &Path) -> bool { true }
    /// The volumes as themselves, for a test's finisher to reach the fake.
    #[cfg(test)]
    fn as_any(&mut self) -> Option<&mut dyn std::any::Any> { None }
}

/// Whether `have` is the file `want` names (an InPlace volume: local, ids
/// stable).
pub(crate) fn is_file(want: &FileIdentity, have: &FileIdentity) -> bool { want.same_file(have, &DestKind::Local) }

#[cfg(windows)]
pub use real::RealFs;

#[cfg(windows)]
mod real {
    use std::fs::{File, OpenOptions};
    use std::os::windows::fs::OpenOptionsExt as _;
    use std::path::{Path, PathBuf};

    use snapflare_core::run::{FileIdentity, MoveAnswer};
    use snapflare_platform::child_api::ExitFlag;
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, DELETE, FILE_FLAG_BACKUP_SEMANTICS, FILE_READ_ATTRIBUTES};

    use super::{CloseFs, FsError};
    use crate::state::{self, MoveFrom};

    /// Every share mode, so a look never refuses another program's open.
    const SHARE_ALL: u32 = 7;

    /// The real volumes: each call one Windows file step. The deletes not
    /// yet synced are this run's own, by folder.
    pub struct RealFs<'a> {
        pub exit: &'a ExitFlag,
        pending: Vec<PathBuf>,
    }

    impl<'a> RealFs<'a> {
        pub fn new(exit: &'a ExitFlag) -> RealFs<'a> { RealFs { exit, pending: Vec::new() } }
    }

    fn io(e: std::io::Error) -> FsError {
        match e.kind() {
            std::io::ErrorKind::NotFound => FsError::NotFound,
            std::io::ErrorKind::AlreadyExists => FsError::Taken,
            _ => match e.raw_os_error() {
                Some(32 | 33) => FsError::Busy,
                Some(3 | 21 | 53 | 64 | 67 | 1167) => FsError::Gone,
                _ => FsError::Io(e.to_string()),
            },
        }
    }

    /// A look at a file that never refuses another program's open.
    fn look(path: &Path, access: u32) -> std::io::Result<File> {
        OpenOptions::new().access_mode(access).share_mode(SHARE_ALL).custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
            .open(path)
    }

    impl CloseFs for RealFs<'_> {
        fn exists(&mut self, path: &Path) -> Result<bool, FsError> {
            match look(path, FILE_READ_ATTRIBUTES.0) {
                Ok(_) => Ok(true),
                Err(e) if matches!(e.raw_os_error(), Some(2)) => Ok(false),
                Err(e) => Err(io(e)),
            }
        }

        fn create_new(&mut self, path: &Path) -> Result<FileIdentity, FsError> {
            let file = OpenOptions::new().write(true).create_new(true).open(path).map_err(io)?;
            state::identity_of(&file).map_err(io)
        }

        fn identity(&mut self, path: &Path) -> Result<FileIdentity, FsError> {
            let file = look(path, FILE_READ_ATTRIBUTES.0).map_err(io)?;
            state::identity_of(&file).map_err(io)
        }

        fn delete(&mut self, path: &Path) -> Result<(), FsError> {
            match std::fs::remove_file(path) {
                Ok(()) => {
                    self.pending.push(self.folder_key(path));
                    Ok(())
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(io(e)),
            }
        }

        fn delete_checked(&mut self, path: &Path, want: &FileIdentity) -> Result<bool, FsError> {
            let file = match look(path, DELETE.0 | FILE_READ_ATTRIBUTES.0) {
                Ok(file) => file,
                Err(e) if matches!(e.raw_os_error(), Some(2)) => return Ok(true),
                Err(e) => return Err(io(e)),
            };
            let seen = state::identity_of(&file).map_err(io)?;
            if !super::is_file(want, &seen) { return Ok(false); }
            state::delete_by_handle(&file).map_err(io)?;
            self.pending.push(self.folder_key(path));
            Ok(true)
        }

        fn move_no_replace(&mut self, from: &Path, to: &Path) -> MoveAnswer {
            state::rename_no_replace(self.exit, MoveFrom::Path(from), to)
        }

        fn flush(&mut self, path: &Path) -> Result<(), FsError> {
            let file = OpenOptions::new().write(true).share_mode(SHARE_ALL).open(path).map_err(io)?;
            file.sync_all().map_err(|_| FsError::Refused)
        }

        fn sync_folder(&mut self, folder: &Path) -> Result<(), FsError> {
            // A folder's handle opened for writing flushes its entries; a
            // volume that refuses the open has nothing more to make durable.
            if let Ok(dir) = OpenOptions::new().write(true).share_mode(SHARE_ALL)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0).open(folder) {
                let _ = dir.sync_all();
            }
            self.pending.retain(|p| p != folder);
            Ok(())
        }

        fn folder_key(&self, path: &Path) -> PathBuf { path.parent().map(Path::to_path_buf).unwrap_or_default() }

        fn pending_deletes(&self) -> Vec<PathBuf> {
            let mut out = self.pending.clone();
            out.sort();
            out.dedup();
            out
        }

        fn reachable(&mut self, folder: &Path) -> bool { std::fs::metadata(folder).is_ok() }

        fn free_space(&mut self, path: &Path) -> Option<u64> {
            let folder = self.folder_key(path);
            let wide = state::wide(&folder);
            let mut free = 0u64;
            // SAFETY: the name is NUL-ended and lives for the call.
            unsafe { GetDiskFreeSpaceExW(PCWSTR(wide.as_ptr()), Some(&mut free), None, None) }.ok()?;
            Some(free)
        }
    }
}

#[cfg(test)]
mod fake_fs {
    use std::path::{Path, PathBuf};

    use snapflare_core::run::{FileIdentity, MoveAnswer};

    use super::super::fake::{FakeError, FakeFs, Folder};
    use super::super::Step;
    use super::{CloseFs, FsError};

    fn err(e: FakeError) -> FsError {
        match e {
            FakeError::NotFound => FsError::NotFound,
            FakeError::Taken => FsError::Taken,
            FakeError::Busy => FsError::Busy,
            FakeError::Offline | FakeError::Unplugged => FsError::Gone,
            FakeError::Refused => FsError::Refused,
            FakeError::ReadFailed => FsError::Io("read failed".into()),
        }
    }

    fn key(folder: Folder) -> PathBuf {
        PathBuf::from(match folder { Folder::State => "S", Folder::Work => "W", Folder::Dest => "D" })
    }

    impl CloseFs for FakeFs {
        fn at_step(&mut self, step: Step) {
            self.set_step(step);
            self.vanish_at(step);
        }

        fn as_any(&mut self) -> Option<&mut dyn std::any::Any> { Some(self) }

        fn reachable(&mut self, folder: &Path) -> bool { !(self.folder(folder) == Folder::Dest && self.is_away()) }

        fn exists(&mut self, path: &Path) -> Result<bool, FsError> { FakeFs::exists(self, path).map_err(err) }

        fn create_new(&mut self, path: &Path) -> Result<FileIdentity, FsError> {
            FakeFs::create_new(self, path).map_err(err)?;
            FakeFs::identity(self, path).map_err(err)
        }

        fn identity(&mut self, path: &Path) -> Result<FileIdentity, FsError> { FakeFs::identity(self, path).map_err(err) }

        fn delete(&mut self, path: &Path) -> Result<(), FsError> { FakeFs::delete(self, path).map_err(err) }

        fn delete_checked(&mut self, path: &Path, want: &FileIdentity) -> Result<bool, FsError> {
            FakeFs::delete_checked(self, path, |seen| super::is_file(want, seen)).map_err(err)
        }

        fn move_no_replace(&mut self, from: &Path, to: &Path) -> MoveAnswer { self.rename_no_replace(from, to) }

        fn flush(&mut self, path: &Path) -> Result<(), FsError> { FakeFs::flush(self, path).map_err(err) }

        fn sync_folder(&mut self, folder: &Path) -> Result<(), FsError> {
            let folder = self.folder(folder);
            if folder == Folder::Dest && self.facts.kind == super::super::fake::DestFs::Network {
                // a share takes no folder-sync call: its server holds them
                return Ok(());
            }
            FakeFs::sync_folder(self, folder).map_err(err)
        }

        fn folder_key(&self, path: &Path) -> PathBuf { key(self.folder(path)) }

        fn pending_deletes(&self) -> Vec<PathBuf> { self.pending_delete_folders().into_iter().map(key).collect() }
    }
}
