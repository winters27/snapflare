//! A file's identity, read on its own open handle.

use std::fs::File;
use std::io;
use std::os::windows::io::AsRawHandle as _;

use snapflare_core::run::{FileIdentity, WallTime};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    FileBasicInfo, FileIdInfo, FileStandardInfo, GetFileInformationByHandle, GetFileInformationByHandleEx,
    BY_HANDLE_FILE_INFORMATION, FILE_BASIC_INFO, FILE_ID_INFO, FILE_STANDARD_INFO,
};

/// The identity of the file `file` is open on: `FILE_ID_INFO`'s 128-bit id
/// and volume serial, else (that class refused, or an id of all zeros or
/// all ones) `GetFileInformationByHandle`'s 64-bit index and 32-bit serial;
/// the length and times from `FILE_STANDARD_INFO` and `FILE_BASIC_INFO`,
/// else from the same fallback. A file id neither read gives is `None`,
/// never an error.
pub fn identity_of(file: &File) -> io::Result<FileIdentity> {
    let handle = HANDLE(file.as_raw_handle());
    let id = read::<FILE_ID_INFO>(handle, FileIdInfo)
        .map(|info| (info.VolumeSerialNumber, u128::from_le_bytes(info.FileId.Identifier)))
        .filter(|(_, id)| real_id(*id));
    let basic = read::<FILE_BASIC_INFO>(handle, FileBasicInfo);
    let standard = read::<FILE_STANDARD_INFO>(handle, FileStandardInfo);
    let mut by_handle = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is open while `file` lives, and the struct is ours.
    let fallback = unsafe { GetFileInformationByHandle(handle, &mut by_handle) }.ok().map(|()| by_handle);

    let joined = |high: u32, low: u32| (u64::from(high) << 32) | u64::from(low);
    let filetime = |t: windows::Win32::Foundation::FILETIME| joined(t.dwHighDateTime, t.dwLowDateTime) as i64;
    let file_id = id.map(|(_, id)| id).or_else(|| {
        fallback.map(|b| u128::from(joined(b.nFileIndexHigh, b.nFileIndexLow))).filter(|id| real_id(*id))
    });
    let volume = id.map(|(serial, _)| serial).or(fallback.map(|b| u64::from(b.dwVolumeSerialNumber)));
    let len = standard.map(|s| s.EndOfFile as u64).or(fallback.map(|b| joined(b.nFileSizeHigh, b.nFileSizeLow)));
    let modified = basic.map(|b| b.LastWriteTime).or(fallback.map(|b| filetime(b.ftLastWriteTime)));
    let created = basic.map(|b| b.CreationTime).or(fallback.map(|b| filetime(b.ftCreationTime)));
    let (Some(volume), Some(len), Some(modified)) = (volume, len, modified) else {
        return Err(io::Error::other("the file's identity could not be read"));
    };
    Ok(FileIdentity {
        file: file_id,
        volume,
        len,
        modified: WallTime::from_filetime(modified).unwrap_or_default(),
        created: created.and_then(WallTime::from_filetime),
    })
}

/// An id of all zeros or all ones names no file.
fn real_id(id: u128) -> bool { id != 0 && id != u128::MAX && id != u128::from(u64::MAX) }

/// One `GetFileInformationByHandleEx` class, or `None` when it is refused.
fn read<T: Default>(handle: HANDLE, class: windows::Win32::Storage::FileSystem::FILE_INFO_BY_HANDLE_CLASS) -> Option<T> {
    let mut out = T::default();
    // SAFETY: the buffer is a `T` of the size given, the class's own struct.
    unsafe {
        GetFileInformationByHandleEx(handle, class, (&mut out as *mut T).cast(), std::mem::size_of::<T>() as u32)
    }
    .ok()
    .map(|()| out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use snapflare_core::run::{DestKind, IdentityMatch, NetProtocol};

    fn scratch(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("snapflare-ident-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_hard_link_is_the_same_file_and_a_copy_is_not() {
        let dir = scratch("link");
        let first = dir.join("a.png");
        std::fs::write(&first, b"picture").unwrap();
        std::fs::hard_link(&first, dir.join("b.png")).unwrap();
        std::fs::copy(&first, dir.join("c.png")).unwrap();
        let of = |name: &str| identity_of(&File::open(dir.join(name)).unwrap()).unwrap();
        let (a, b, c) = (of("a.png"), of("b.png"), of("c.png"));
        assert!(a.file.is_some(), "NTFS gives a file id");
        assert_eq!(a.len, 7);
        assert!(a.same_file(&b, &DestKind::Local), "two names of one file");
        assert!(a.same_file(&b, &DestKind::Network { protocol: NetProtocol::Smb }), "both have a creation time");
        assert!(!a.same_file(&c, &DestKind::Local), "a copy is another file");
        assert!(a.unchanged(&b));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_write_changes_the_identity_but_not_the_file() {
        let dir = scratch("write");
        let path = dir.join("a.png");
        std::fs::write(&path, b"one").unwrap();
        let before = identity_of(&File::open(&path).unwrap()).unwrap();
        std::fs::write(&path, b"three").unwrap();
        let after = identity_of(&File::open(&path).unwrap()).unwrap();
        assert!(before.same_file(&after, &DestKind::Local));
        assert!(!before.unchanged(&after), "the length moved");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
