//! Reading a placed file back from its drive, past this computer's cache,
//! on a bounded `ReadBack` helper: the one proof a destination kept what it
//! confirmed before any local copy is let go.

use std::alloc::{self, Layout};
use std::fs::{File, OpenOptions};
use std::io::{self, Read as _};
use std::os::windows::fs::OpenOptionsExt as _;
use std::os::windows::io::AsRawHandle as _;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use sha2::{Digest as _, Sha256};
use snapflare_core::record::seam::WorkKind;
use snapflare_platform::child_api::ExitFlag;
use snapflare_platform::wake::WorkerToken;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    FileStorageInfo, GetFileInformationByHandleEx, FILE_FLAG_NO_BUFFERING, FILE_FLAG_SEQUENTIAL_SCAN, FILE_STORAGE_INFO,
};

use super::{READ_ALIGN_FLOOR, READ_CHUNK};
use crate::helpers::{self, Bound, Bounded};

/// What reading a final back found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Read {
    /// Its length and SHA-256 are the ones asked; `proven` when the read
    /// bypassed this computer's cache.
    Equal { proven: bool },
    /// A whole read with another length or SHA-256, or a size by handle
    /// that is not the one asked.
    Differs,
    /// Not there.
    Gone,
    /// Another program holds it (32 or 33).
    Busy,
    /// No answer: a read error after the retries, or the helper given up.
    Failed,
    /// The exit flag was set.
    Stopped,
}

/// A read error is retried this many times over `RETRY_SPAN`.
const RETRIES: u32 = 3;
const RETRY_SPAN: Duration = Duration::from_secs(2);

/// The read-back is given up after this long with no MiB arriving, or after
/// `BASE_BOUND` plus one second per MiB of the file.
const IDLE_BOUND: Duration = Duration::from_secs(30);
const BASE_BOUND: Duration = Duration::from_secs(60);

/// Reads `path` back on a `ReadBack` helper for the volume `key` and
/// compares it with `len` and `sha256`.
pub(crate) fn read_back(t: &WorkerToken, exit: &ExitFlag, key: String, path: &Path, len: u64, sha256: [u8; 32]) -> Read {
    let path = path.to_owned();
    let bound = Bound { idle: Some(IDLE_BOUND), total: BASE_BOUND + Duration::from_secs(len / READ_CHUNK as u64) };
    let kind = WorkKind::ReadBack { job: helpers::parent_id() };
    match helpers::bounded(t, kind, key, exit, bound, move |progress| read_with_retries(&path, len, &sha256, progress)) {
        Bounded::Done(read) => read,
        Bounded::Stopped => Read::Stopped,
        Bounded::Abandoned | Bounded::Refused => Read::Failed,
    }
}

/// One read, and the retries a read error takes. A missing file is an
/// answer, never retried.
fn read_with_retries(path: &Path, len: u64, sha256: &[u8; 32], progress: &AtomicU64) -> Read {
    let mut last = 0;
    for round in 0..=RETRIES {
        if round > 0 { std::thread::sleep(RETRY_SPAN / RETRIES); }
        match read_once(path, len, sha256, progress) {
            Ok(read) => return read,
            Err(e) => last = e.raw_os_error().unwrap_or(0),
        }
    }
    match last {
        32 | 33 => Read::Busy,
        _ => Read::Failed,
    }
}

/// The file opened for an uncached sequential read, else (a driver that
/// refuses the flag) a plain one, which proves nothing about the drive.
fn open(path: &Path) -> io::Result<(File, bool)> {
    let uncached = OpenOptions::new().read(true).share_mode(7)
        .custom_flags(FILE_FLAG_NO_BUFFERING.0 | FILE_FLAG_SEQUENTIAL_SCAN.0).open(path);
    match uncached {
        Ok(file) => Ok((file, true)),
        Err(e) if matches!(e.raw_os_error(), Some(2 | 3)) => Err(e),
        Err(_) => OpenOptions::new().read(true).share_mode(7).custom_flags(FILE_FLAG_SEQUENTIAL_SCAN.0).open(path)
            .map(|file| (file, false)),
    }
}

/// The whole file read once: the size by handle first (another size is
/// `Differs` with no read), then `READ_CHUNK` reads into an aligned buffer,
/// the last request rounded up to the sector size, stopping once the size
/// is read (never a read at the end, which SMB answers 87).
fn read_once(path: &Path, len: u64, sha256: &[u8; 32], progress: &AtomicU64) -> io::Result<Read> {
    let (mut file, proven) = match open(path) {
        Ok(opened) => opened,
        Err(e) if matches!(e.raw_os_error(), Some(2 | 3)) => return Ok(Read::Gone),
        Err(e) => return Err(e),
    };
    if crate::state::identity_of(&file)?.len != len { return Ok(Read::Differs); }
    let align = sector_size(&file).max(READ_ALIGN_FLOOR);
    let mut buf = AlignedBuf::new(READ_CHUNK, align)?;
    let mut digest = Sha256::new();
    let mut done = 0u64;
    while done < len {
        let left = len - done;
        let want = match usize::try_from(left) {
            Ok(left) if left < READ_CHUNK && proven => left.div_ceil(align) * align,
            Ok(left) if left < READ_CHUNK => left,
            _ => READ_CHUNK,
        };
        let got = file.read(&mut buf.as_mut()[..want])?;
        if got == 0 { break; }
        let take = (got as u64).min(left) as usize;
        digest.update(&buf.as_mut()[..take]);
        done += take as u64;
        progress.fetch_add(take as u64, Ordering::Relaxed);
    }
    let equal = done == len && digest.finalize().as_slice() == sha256;
    Ok(if equal { Read::Equal { proven } } else { Read::Differs })
}

/// The volume's logical sector size, or 0 when the query fails (50 on some
/// redirectors), which leaves `READ_ALIGN_FLOOR`.
fn sector_size(file: &File) -> usize {
    let mut info = FILE_STORAGE_INFO::default();
    // SAFETY: the buffer is the class's own struct, of the size given.
    let read = unsafe {
        GetFileInformationByHandleEx(HANDLE(file.as_raw_handle()), FileStorageInfo,
            (&mut info as *mut FILE_STORAGE_INFO).cast(), std::mem::size_of::<FILE_STORAGE_INFO>() as u32)
    };
    if read.is_ok() { info.LogicalBytesPerSector as usize } else { 0 }
}

/// A buffer aligned for uncached reads, freed on drop.
struct AlignedBuf {
    ptr: *mut u8,
    layout: Layout,
}

impl AlignedBuf {
    fn new(size: usize, align: usize) -> io::Result<AlignedBuf> {
        let layout = Layout::from_size_align(size, align.next_power_of_two().max(4096))
            .map_err(|e| io::Error::other(e.to_string()))?;
        // SAFETY: the layout's size is not zero.
        let ptr = unsafe { alloc::alloc_zeroed(layout) };
        if ptr.is_null() { return Err(io::Error::from(io::ErrorKind::OutOfMemory)); }
        Ok(AlignedBuf { ptr, layout })
    }

    fn as_mut(&mut self) -> &mut [u8] {
        // SAFETY: the allocation is `layout.size()` bytes, zeroed, and owned here.
        unsafe { std::slice::from_raw_parts_mut(self.ptr, self.layout.size()) }
    }
}

impl Drop for AlignedBuf {
    fn drop(&mut self) {
        // SAFETY: allocated by `alloc_zeroed` with this layout.
        unsafe { alloc::dealloc(self.ptr, self.layout) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("snapflare-readback-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_file_reads_back_whole_past_the_cache_at_every_length() {
        let dir = scratch("lengths");
        let progress = AtomicU64::new(0);
        for len in [0usize, 1, 4095, 4097, READ_CHUNK, READ_CHUNK + 1234, 3 * READ_CHUNK - 7] {
            let bytes: Vec<u8> = (0..len).map(|i| (i * 31 % 251) as u8).collect();
            let path = dir.join(format!("{len}.bin"));
            std::fs::write(&path, &bytes).unwrap();
            let sha: [u8; 32] = Sha256::digest(&bytes).into();
            assert_eq!(read_once(&path, len as u64, &sha, &progress).unwrap(), Read::Equal { proven: true }, "{len}");
            let mut other = sha;
            other[0] ^= 1;
            assert_eq!(read_once(&path, len as u64, &other, &progress).unwrap(), Read::Differs, "{len}");
            assert_eq!(read_once(&path, len as u64 + 1, &sha, &progress).unwrap(), Read::Differs, "short by handle");
        }
        assert_eq!(read_once(&dir.join("none.bin"), 1, &[0; 32], &progress).unwrap(), Read::Gone);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
