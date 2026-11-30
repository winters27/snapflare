//! Running FFmpeg for a job: only the FFmpeg this build ships, checked on
//! the job's own thread against the stamp the build wrote, and a run to the
//! end with its stderr kept for the reason a run failed.
//!
//! The MSI's FFmpeg sits beside the app. The portable exe carries its FFmpeg
//! deflated inside itself and unpacks it on first need into the state
//! folder, `%LOCALAPPDATA%\Snapflare\ffmpeg\<first 16 hex of its SHA-256>\`,
//! checked against the stamp before it is used; the copy there is reused
//! while it matches and unpacked again when it is missing or damaged, and a
//! new build (a new stamp, a new folder) clears the older builds' folders.

use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

use sha2::{Digest as _, Sha256};
use snapflare_core::log;
use snapflare_core::record::contract::FfmpegFault;
use snapflare_platform::child_api::{BundledFfmpeg, FfmpegStamp, VerifiedFfmpeg};

/// The bundled FFmpeg, as the root found it at start-up.
static BUNDLED: OnceLock<BundledFfmpeg> = OnceLock::new();

/// The file's length and modified time when it last matched its stamp, so
/// a later check reads them again and hashes only when they changed.
static SEEN: Mutex<Option<Seen>> = Mutex::new(None);

/// Held while the portable exe's FFmpeg is unpacked, so two jobs that find
/// it missing at once unpack it once.
static UNPACKING: Mutex<()> = Mutex::new(());

type Seen = (u64, Option<SystemTime>);

/// Called once by the root at start-up, before any job runs.
pub fn install(bundled: BundledFfmpeg) {
    let _ = BUNDLED.set(bundled);
}

/// The bundled FFmpeg if it is there and whole: a regular file of the
/// stamp's size and SHA-256 (for the portable exe, unpacked first when it
/// is missing or damaged). On the job's worker thread, never the loop: the
/// first check hashes about 24 MB, and an unpack writes as much.
pub fn verify() -> Result<VerifiedFfmpeg, FfmpegFault> {
    let Some(bundled) = BUNDLED.get() else { return Err(FfmpegFault::NotBuilt) };
    let checked = verify_in(bundled, &SEEN, &UNPACKING);
    if let Err(fault) = &checked {
        log!("ffmpeg: {} is not usable: {fault:?}", bundled.path.display());
    }
    checked
}

/// [`check`], and for the portable exe a missing or damaged copy unpacked
/// from the image and checked again.
fn verify_in(bundled: &BundledFfmpeg, seen: &Mutex<Option<Seen>>, unpacking: &Mutex<()>)
    -> Result<VerifiedFfmpeg, FfmpegFault> {
    let first = check(bundled, seen);
    let (Some(embedded), Some(stamp), Err(FfmpegFault::Missing | FfmpegFault::Damaged { .. })) =
        (bundled.embedded, bundled.stamp, &first) else { return first };
    let _one = unpacking.lock().unwrap_or_else(|p| p.into_inner());
    // Another job may have unpacked it while this one waited.
    if let ok @ Ok(_) = check(bundled, seen) { return ok; }
    if let Err(e) = unpack(&bundled.path, stamp, embedded.0) {
        let folder = bundled.path.parent().map(Path::to_owned).unwrap_or_default();
        return Err(FfmpegFault::Unpack { folder, why: e.to_string() });
    }
    log!("ffmpeg: unpacked to {}", bundled.path.display());
    check(bundled, seen)
}

/// Where the portable exe's FFmpeg of `stamp` is unpacked:
/// `%LOCALAPPDATA%\Snapflare\ffmpeg\<16 hex>\ffmpeg.exe`.
#[cfg(windows)]
pub fn embedded_path(stamp: &FfmpegStamp) -> Option<PathBuf> {
    let state = crate::state::local_app_data().ok()?.join(snapflare_core::brand::LOCAL_FOLDER);
    Some(state.join(crate::state::StateSub::Ffmpeg.folder()).join(stamp.short_hex()).join("ffmpeg.exe"))
}

/// Writes the deflated FFmpeg `deflated` to `path`: inflated into
/// `<path>.tmp` beside it, which must have `stamp`'s size and SHA-256 before
/// it can be used, flushed, then renamed over whatever is at `path` (a
/// damaged copy is replaced). Then every other entry in the folder above
/// goes: an older build's folder (one still in use stays until the next
/// unpack) and the copy earlier Snapflares downloaded there. Only
/// [`verify`] calls it.
pub fn unpack(path: &Path, stamp: FfmpegStamp, deflated: &[u8]) -> std::io::Result<()> {
    unpack_with(path, stamp, deflated, &|_| {})
}

/// [`unpack`], with `written` called on the checked new file just before it
/// is renamed into place (a test holds it open there, as a scanner does).
fn unpack_with(path: &Path, stamp: FfmpegStamp, deflated: &[u8], written: &dyn Fn(&Path)) -> std::io::Result<()> {
    let folder = path.parent().filter(|f| !f.as_os_str().is_empty())
        .ok_or_else(|| std::io::Error::other("there is no folder to unpack it in"))?;
    std::fs::create_dir_all(folder)?;
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    let placed = inflate_to(&tmp, deflated).and_then(|(size, sha256)| {
        if size != stamp.size || sha256 != stamp.sha256 {
            return Err(std::io::Error::other(format!("the copy inside Snapflare is {size} bytes and not its stamp's")));
        }
        written(&tmp);
        rename_retrying(&tmp, path)
    });
    if placed.is_err() { let _ = std::fs::remove_file(&tmp); }
    placed?;
    forget_other_builds(folder);
    Ok(())
}

/// How long a rename the unpack's new file refuses is tried again, and how
/// often.
const RENAME_FOR: std::time::Duration = std::time::Duration::from_secs(2);
const RENAME_EVERY: std::time::Duration = std::time::Duration::from_millis(50);

/// `from` renamed over `to`, tried again every 50 ms for up to 2 s while
/// Windows answers access denied (5), sharing violation (32) or lock
/// violation (33): an antivirus scanning a new exe holds it open without
/// delete sharing for a moment after it is written.
fn rename_retrying(from: &Path, to: &Path) -> std::io::Result<()> {
    let until = std::time::Instant::now() + RENAME_FOR;
    loop {
        match std::fs::rename(from, to) {
            Err(e) if matches!(e.raw_os_error(), Some(5 | 32 | 33)) && std::time::Instant::now() < until => {
                std::thread::sleep(RENAME_EVERY);
            }
            done => return done,
        }
    }
}

/// `deflated` inflated into a new file at `tmp`, flushed: its size and
/// SHA-256.
fn inflate_to(tmp: &Path, deflated: &[u8]) -> std::io::Result<(u64, [u8; 32])> {
    let mut out = std::fs::File::create(tmp)?;
    let mut inflater = flate2::read::DeflateDecoder::new(deflated);
    let (mut hasher, mut size) = (Sha256::new(), 0u64);
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = inflater.read(&mut buf)?;
        if n == 0 { break; }
        hasher.update(&buf[..n]);
        out.write_all(&buf[..n])?;
        size += n as u64;
    }
    out.sync_all()?;
    Ok((size, hasher.finalize().into()))
}

/// Every entry beside `own` (this build's folder) in its parent, deleted;
/// one that refuses (a copy still running) is tried again at the next unpack.
fn forget_other_builds(own: &Path) {
    let (Some(parent), Some(name)) = (own.parent(), own.file_name()) else { return };
    for entry in std::fs::read_dir(parent).into_iter().flatten().flatten() {
        if entry.file_name() == name { continue; }
        let p = entry.path();
        let gone = if p.is_dir() { std::fs::remove_dir_all(&p) } else { std::fs::remove_file(&p) };
        if let Err(e) = gone { log!("ffmpeg: {} stays for now ({e})", p.display()); }
    }
}

/// The bundled FFmpeg's stamp, which keys the encoder probe's answers
/// (`None` before the root installed it, or for a build with none).
pub fn stamp() -> Option<snapflare_platform::child_api::FfmpegStamp> { BUNDLED.get().and_then(|b| b.stamp) }

/// [`verify`] with the fault in words, for jobs that answer with text.
pub fn find() -> Result<VerifiedFfmpeg, String> {
    verify().map_err(|fault| fault.words())
}

/// [`check_file`], a pass remembered only until a check fails: another file
/// put there with the same size and time is then hashed, not taken for the
/// one that passed.
fn check(bundled: &BundledFfmpeg, seen: &Mutex<Option<Seen>>) -> Result<VerifiedFfmpeg, FfmpegFault> {
    let checked = check_file(bundled, seen);
    if checked.is_err() { *seen.lock().unwrap_or_else(|p| p.into_inner()) = None; }
    checked
}

fn check_file(bundled: &BundledFfmpeg, seen: &Mutex<Option<Seen>>) -> Result<VerifiedFfmpeg, FfmpegFault> {
    let Some(stamp) = bundled.stamp else { return Err(FfmpegFault::NotBuilt) };
    let damaged = |why: String| FfmpegFault::Damaged { why };
    let mut file = match std::fs::File::open(&bundled.path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(FfmpegFault::Missing),
        Err(e) => return Err(damaged(format!("open: {e}"))),
    };
    let meta = file.metadata().map_err(|e| damaged(format!("stat: {e}")))?;
    if !meta.is_file() {
        return Err(damaged("not a regular file".to_owned()));
    }
    if meta.len() != stamp.size {
        return Err(damaged(format!("{} bytes, the build shipped {}", meta.len(), stamp.size)));
    }
    let now: Seen = (meta.len(), meta.modified().ok());
    // Held while hashing, so two jobs starting together hash once.
    let mut last = seen.lock().unwrap_or_else(|p| p.into_inner());
    if now.1.is_some() && *last == Some(now) {
        return Ok(VerifiedFfmpeg::checked(bundled.path.clone()));
    }
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buf).map_err(|e| damaged(format!("read: {e}")))?;
        if n == 0 { break; }
        hasher.update(&buf[..n]);
    }
    if hasher.finalize().as_slice() != stamp.sha256 {
        return Err(damaged("its SHA-256 is not the build's".to_owned()));
    }
    *last = Some(now);
    Ok(VerifiedFfmpeg::checked(bundled.path.clone()))
}

/// A command for `ffmpeg` that shows no console window (Windows flashes
/// one for every child otherwise).
pub fn quiet(ffmpeg: &VerifiedFfmpeg) -> Command {
    let mut cmd = Command::new(ffmpeg.path());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Runs `cmd` to the end with no input, discarding stdout and keeping
/// stderr.
pub fn run_quiet(mut cmd: Command) -> Result<Output, String> {
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
    cmd.output().map_err(|e| format!("could not start ffmpeg: {e}"))
}

/// The last few non-empty lines of FFmpeg's stderr: enough to say why it
/// stopped without pasting its whole banner into a notice.
pub fn stderr_tail(stderr: &str) -> String {
    let mut newest: Vec<&str> = stderr
        .lines()
        .rev()
        .filter_map(|line| Some(line.trim()).filter(|t| !t.is_empty()))
        .take(4)
        .collect();
    newest.reverse();
    newest.join(" | ")
}

/// Hands out a number per FFmpeg run for temp file names. The process id
/// alone repeats when one session pulls many scrub frames.
static TICKET: AtomicU64 = AtomicU64::new(0);

/// A temp file name no other run of this process uses: `<stem>_<pid>_<n>.<ext>`.
pub fn temp_file(stem: &str, ext: &str) -> PathBuf {
    let n = TICKET.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("{stem}_{}_{n}.{ext}", std::process::id()))
}

/// A dev build's FFmpeg, for the opt-in probes: the copy the root's build
/// script put in `target/<profile>/`, one folder above a test binary's
/// `deps/`.
#[cfg(test)]
pub(crate) fn dev_copy() -> VerifiedFfmpeg {
    let exe = std::env::current_exe().unwrap();
    let profile = exe.parent().and_then(std::path::Path::parent).unwrap();
    let file = profile.join(if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" });
    assert!(file.is_file(), "no dev FFmpeg at {} (build with SNAPFLARE_FFMPEG set)", file.display());
    VerifiedFfmpeg::checked(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use snapflare_platform::child_api::Embedded;

    fn stamp_of(bytes: &[u8]) -> FfmpegStamp {
        FfmpegStamp { size: bytes.len() as u64, sha256: Sha256::digest(bytes).into() }
    }

    #[test]
    fn only_the_stamped_file_passes() {
        let dir = std::env::temp_dir().join(format!("snapflare-verify-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("ffmpeg.exe");
        let shipped = b"the ffmpeg this build shipped";
        let bundled = BundledFfmpeg { path: path.clone(), stamp: Some(stamp_of(shipped)), embedded: None };
        let seen = Mutex::new(None);

        assert_eq!(check(&bundled, &seen), Err(FfmpegFault::Missing));
        std::fs::write(&path, shipped).unwrap();
        assert_eq!(check(&bundled, &seen).map(|f| f.path().to_path_buf()), Ok(path.clone()));
        assert!(seen.lock().unwrap().is_some(), "a pass is kept");
        assert!(check(&bundled, &seen).is_ok(), "and passes again");
        let passed_at = std::fs::metadata(&path).unwrap().modified().unwrap();

        std::fs::write(&path, b"short").unwrap();
        assert!(matches!(check(&bundled, &seen), Err(FfmpegFault::Damaged { .. })), "a different size");
        assert!(seen.lock().unwrap().is_none(), "a failure forgets the pass");
        std::fs::write(&path, b"THE ffmpeg this build shipped").unwrap();
        // Both within one tick of the clock, as they are on a quick machine.
        std::fs::File::options().write(true).open(&path).unwrap().set_modified(passed_at).unwrap();
        assert!(matches!(check(&bundled, &seen), Err(FfmpegFault::Damaged { .. })), "same size, other bytes");

        let unstamped = BundledFfmpeg { path: path.clone(), stamp: None, embedded: None };
        assert_eq!(check(&unstamped, &seen), Err(FfmpegFault::NotBuilt));
        let folder = BundledFfmpeg { path: dir.clone(), stamp: Some(stamp_of(shipped)), embedded: None };
        assert!(check(&folder, &seen).is_err(), "a folder is never FFmpeg");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// `bytes` deflated as build.rs does it, kept for the test's life.
    fn embedded_of(bytes: &[u8]) -> Embedded {
        let mut enc = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::best());
        enc.write_all(bytes).unwrap();
        Embedded(Box::leak(enc.finish().unwrap().into_boxed_slice()))
    }

    /// The portable exe's FFmpeg of `bytes`, in `<root>/ffmpeg/<hex>/`.
    fn portable(root: &Path, bytes: &[u8]) -> BundledFfmpeg {
        let stamp = stamp_of(bytes);
        let path = root.join("ffmpeg").join(stamp.short_hex()).join("ffmpeg.exe");
        BundledFfmpeg { path, stamp: Some(stamp), embedded: Some(embedded_of(bytes)) }
    }

    fn scratch(tag: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("snapflare-unpack-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        root
    }

    /// The first need unpacks the copy, checked against the stamp; a later
    /// one reuses it untouched; a missing or damaged copy is unpacked again.
    #[test]
    fn the_portable_ffmpeg_is_unpacked_once_reused_and_replaced_when_damaged() {
        let root = scratch("reuse");
        let shipped: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
        let bundled = portable(&root, &shipped);
        let (seen, unpacking) = (Mutex::new(None), Mutex::new(()));
        assert_eq!(check(&bundled, &seen), Err(FfmpegFault::Missing), "nothing there before the first need");
        let first = verify_in(&bundled, &seen, &unpacking).expect("unpacked and verified");
        assert_eq!(first.path(), bundled.path);
        assert_eq!(std::fs::read(&bundled.path).unwrap(), shipped);
        let mut tmp = bundled.path.clone().into_os_string();
        tmp.push(".tmp");
        assert!(!Path::new(&tmp).exists(), "no half-written copy left");

        // Reused: the file is not written again while it matches.
        let written = std::fs::metadata(&bundled.path).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert!(verify_in(&bundled, &seen, &unpacking).is_ok());
        assert_eq!(std::fs::metadata(&bundled.path).unwrap().modified().unwrap(), written, "the copy is reused");

        // Damaged (same size, other bytes): replaced from the image.
        let mut bad = shipped.clone();
        bad[1000] ^= 0xFF;
        std::fs::write(&bundled.path, &bad).unwrap();
        assert!(matches!(check(&bundled, &seen), Err(FfmpegFault::Damaged { .. })));
        assert!(verify_in(&bundled, &seen, &unpacking).is_ok());
        assert_eq!(std::fs::read(&bundled.path).unwrap(), shipped, "the damaged copy is replaced");
        // Cut short, then deleted: unpacked again each time.
        std::fs::write(&bundled.path, &shipped[..10]).unwrap();
        assert!(verify_in(&bundled, &seen, &unpacking).is_ok());
        std::fs::remove_file(&bundled.path).unwrap();
        assert!(verify_in(&bundled, &seen, &unpacking).is_ok());
        assert_eq!(std::fs::read(&bundled.path).unwrap(), shipped);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A new build's FFmpeg goes in its own folder, and the older builds'
    /// folders (and an old loose download) go once it is in.
    #[test]
    fn a_new_build_unpacks_beside_and_clears_the_older_builds() {
        let root = scratch("newer");
        let (seen, unpacking) = (Mutex::new(None), Mutex::new(()));
        let old = portable(&root, b"the ffmpeg of the build before");
        verify_in(&old, &seen, &unpacking).unwrap();
        std::fs::write(root.join("ffmpeg").join("ffmpeg.exe"), b"an earlier download").unwrap();
        let new = portable(&root, b"the ffmpeg of this build, a new one");
        assert_ne!(old.path.parent(), new.path.parent());
        verify_in(&new, &Mutex::new(None), &unpacking).unwrap();
        let left: Vec<_> = std::fs::read_dir(root.join("ffmpeg")).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(left, [new.path.parent().unwrap().file_name().unwrap().to_owned()], "only this build's folder");
        assert_eq!(std::fs::read(&new.path).unwrap(), b"the ffmpeg of this build, a new one");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A copy inside the image that does not match its stamp is never put
    /// in place, and a build with no embedded copy unpacks nothing.
    #[test]
    fn a_copy_that_does_not_match_its_stamp_is_never_used() {
        let root = scratch("mismatch");
        let (seen, unpacking) = (Mutex::new(None), Mutex::new(()));
        let wrong = BundledFfmpeg { embedded: Some(embedded_of(b"other bytes")), ..portable(&root, b"the stamped ffmpeg") };
        let fault = verify_in(&wrong, &seen, &unpacking).unwrap_err();
        assert!(matches!(&fault, FfmpegFault::Unpack { folder, .. } if folder == wrong.path.parent().unwrap()), "{fault:?}");
        assert!(fault.words().starts_with("Snapflare couldn't write its FFmpeg to "), "its own words, not Reinstall");
        assert!(!wrong.path.exists(), "nothing placed");
        let folder = wrong.path.parent().unwrap();
        assert_eq!(std::fs::read_dir(folder).unwrap().count(), 0, "and no half-written copy left");
        let beside = BundledFfmpeg { embedded: None, ..portable(&root, b"the stamped ffmpeg") };
        assert_eq!(verify_in(&beside, &seen, &unpacking), Err(FfmpegFault::Missing), "the MSI's copy is never unpacked");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A scanner holding the new file open without delete sharing for a
    /// moment after it is written (rename answers 32) only delays the
    /// unpack: the rename is tried again and the copy goes in.
    #[cfg(windows)]
    #[test]
    fn an_unpack_waits_out_a_scanner_holding_the_new_file() {
        use std::os::windows::fs::OpenOptionsExt as _;
        const FILE_SHARE_READ: u32 = 1;
        const FILE_SHARE_WRITE: u32 = 2;
        let root = scratch("scanner");
        let shipped = b"the ffmpeg a scanner looks at first";
        let bundled = portable(&root, shipped);
        let held = std::cell::Cell::new(None);
        let scanner = |tmp: &Path| {
            let file = std::fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
                .open(tmp).expect("the scanner opens the new file");
            held.set(Some(std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(200));
                drop(file);
            })));
        };
        let started = std::time::Instant::now();
        unpack_with(&bundled.path, bundled.stamp.unwrap(), bundled.embedded.unwrap().0, &scanner).expect("placed after the scan");
        assert!(started.elapsed() >= std::time::Duration::from_millis(150), "it waited for the scanner");
        held.take().unwrap().join().unwrap();
        assert_eq!(std::fs::read(&bundled.path).unwrap(), shipped);
        assert_eq!(std::fs::read_dir(bundled.path.parent().unwrap()).unwrap().count(), 1, "no tmp left");

        // A holder that never lets go: the unpack gives up after 2 s with
        // nothing at the final's name, and the next one goes in.
        let other = portable(&root.join("stuck"), b"another ffmpeg");
        let kept = std::cell::RefCell::new(None);
        let stuck = |tmp: &Path| {
            *kept.borrow_mut() = Some(std::fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(tmp).unwrap());
        };
        let err = unpack_with(&other.path, other.stamp.unwrap(), other.embedded.unwrap().0, &stuck).unwrap_err();
        assert_eq!(err.raw_os_error(), Some(32), "{err}");
        assert!(!other.path.exists());
        drop(kept.take());
        unpack(&other.path, other.stamp.unwrap(), other.embedded.unwrap().0).expect("the next need unpacks it");
        assert_eq!(std::fs::read(&other.path).unwrap(), b"another ffmpeg");
        assert_eq!(std::fs::read_dir(other.path.parent().unwrap()).unwrap().count(), 1, "no tmp left");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(windows)]
    #[test]
    fn the_portable_ffmpeg_lives_in_the_state_folder_by_its_stamp() {
        let stamp = stamp_of(b"x");
        let path = embedded_path(&stamp).unwrap();
        assert!(path.ends_with(Path::new("Snapflare").join("ffmpeg").join(stamp.short_hex()).join("ffmpeg.exe")),
                "{}", path.display());
    }

    #[test]
    fn only_the_last_four_lines_of_stderr_survive() {
        let text = "banner\n\nline1\nline2\nline3\nline4\nline5\n";
        assert_eq!(stderr_tail(text), "line2 | line3 | line4 | line5");
        assert_eq!(stderr_tail("  one  \n\n  two\n"), "one | two", "trimmed, blanks skipped");
        assert_eq!(stderr_tail(""), "");
    }

    #[test]
    fn two_temp_files_never_share_a_name() {
        assert_ne!(temp_file("snapflare_test", "png"), temp_file("snapflare_test", "png"));
    }
}
