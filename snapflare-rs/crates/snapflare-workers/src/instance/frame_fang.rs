//! Frame Fang's lock in its own folder, taken the way Frame Fang takes it,
//! so the two never run together: a lock file held by an open handle for
//! the life of the process (Unix `flock(LOCK_EX | LOCK_NB)`; Windows an open
//! with a share mode of 0). The kernel ends it with the process.

use std::fs::{File, OpenOptions};
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

/// The lock file's name in Frame Fang's folder.
const LOCK_NAME: &str = "instance.lock";

/// How often a waiting claim tries again while the lock is taken.
const RETRY_EVERY: Duration = Duration::from_millis(100);

/// Frame Fang's lock while we hold it. It is released when this is dropped,
/// so start-up keeps it for the run.
pub struct FrameFangLock {
    /// The handle the lock lives on. Its contents are never touched.
    _handle: File,
}

/// What happened when we tried to take Frame Fang's lock in its own folder.
pub enum OldLock {
    /// We hold it: no Frame Fang can start beside us. Keep it for the run.
    Held(FrameFangLock),
    /// A Frame Fang is running.
    Taken,
    /// There is no Frame Fang folder, or locks can't be told here.
    Absent,
}

/// Take Frame Fang's lock in `old_dir`. Only when the folder exists: it is
/// never created.
pub fn claim_old_lock(old_dir: &Path) -> OldLock {
    if !old_dir.is_dir() { return OldLock::Absent; }
    match claim_lock(&old_dir.join(LOCK_NAME)) {
        Claim::Held(handle) => OldLock::Held(FrameFangLock { _handle: handle }),
        Claim::Taken => OldLock::Taken,
        Claim::Unknown => OldLock::Absent,
    }
}

/// Like [`claim_old_lock`], trying again for up to `grace` while it is taken
/// (a Frame Fang that just started Snapflare as its update is on its way out).
pub fn claim_old_lock_waiting(old_dir: &Path, grace: Duration) -> OldLock {
    let give_up_at = Instant::now() + grace;
    let mut outcome = claim_old_lock(old_dir);
    while matches!(outcome, OldLock::Taken) && Instant::now() < give_up_at {
        thread::sleep(RETRY_EVERY);
        outcome = claim_old_lock(old_dir);
    }
    outcome
}

/// The result of trying to take the lock file.
enum Claim {
    /// We hold it, on this handle.
    Held(File),
    /// Someone else holds it.
    Taken,
    /// Locking is not possible here, so we cannot tell.
    Unknown,
}

/// Unix: open (never truncating) and then `flock` without blocking.
#[cfg(unix)]
fn claim_lock(path: &Path) -> Claim {
    use std::os::unix::io::AsRawFd as _;

    // Any failure to open is about the environment, not another instance:
    // on Unix contention only shows up at the flock.
    let Ok(handle) = open_token(path) else { return Claim::Unknown };
    let mode = libc::LOCK_EX | libc::LOCK_NB;
    if unsafe { libc::flock(handle.as_raw_fd(), mode) } == 0 {
        return Claim::Held(handle);
    }
    match std::io::Error::last_os_error().raw_os_error() {
        Some(code) if code == libc::EWOULDBLOCK => Claim::Taken,
        // Some network filesystems do not implement flock at all.
        _ => Claim::Unknown,
    }
}

/// Windows: the exclusive open is the whole lock.
#[cfg(windows)]
fn claim_lock(path: &Path) -> Claim {
    /// Another handle's share mode shuts us out.
    const ERROR_SHARING_VIOLATION: i32 = 32;
    /// Some filesystems report the same situation as access denied.
    const ERROR_ACCESS_DENIED: i32 = 5;

    match open_token(path) {
        Ok(file) => Claim::Held(file),
        Err(e) => match e.raw_os_error() {
            Some(ERROR_SHARING_VIOLATION) => Claim::Taken,
            // Access denied is also what a read-only lock file gives (a
            // restored backup, a copied profile). Asking for read access
            // alone, still sharing nothing, tells the two apart: another
            // holder still shuts us out, a plain read-only file lets us in.
            Some(ERROR_ACCESS_DENIED) => {
                use std::os::windows::fs::OpenOptionsExt as _;
                match OpenOptions::new().read(true).share_mode(0).open(path) {
                    Ok(file) => Claim::Held(file),
                    Err(e) => match e.raw_os_error() {
                        Some(ERROR_SHARING_VIOLATION) => Claim::Taken,
                        _ => Claim::Unknown,
                    },
                }
            }
            _ => Claim::Unknown,
        },
    }
}

/// Open (creating if needed) the lock file without truncating it: it is a
/// token another process may have open, not data to rewrite.
fn open_token(path: &Path) -> std::io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        // Share mode 0: no other open of this file succeeds until our handle
        // closes, which the kernel guarantees even if we crash.
        options.share_mode(0);
    }
    options.open(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// A fresh, empty directory for one test, removed when it ends.
    struct TestDir(PathBuf);

    impl TestDir {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("snapflare-old-lock-test-{}-{tag}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("temp dir should be writable");
            TestDir(dir)
        }

        fn lock_path(&self) -> PathBuf { self.0.join(LOCK_NAME) }
    }

    impl Drop for TestDir {
        fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
    }

    #[test]
    fn the_lock_is_exclusive_until_released() {
        let dir = TestDir::new("exclusive");
        let Claim::Held(holder) = claim_lock(&dir.lock_path()) else { panic!("the first claim should win") };
        assert!(matches!(claim_lock(&dir.lock_path()), Claim::Taken), "a second claim must see the lock as taken");
        drop(holder);
        assert!(matches!(claim_lock(&dir.lock_path()), Claim::Held(_)), "dropping the holder must free the lock");
    }

    #[test]
    fn opening_the_lock_file_keeps_its_contents() {
        let dir = TestDir::new("keep");
        std::fs::write(dir.lock_path(), b"held by someone").unwrap();
        drop(open_token(&dir.lock_path()).unwrap());
        assert_eq!(std::fs::read(dir.lock_path()).unwrap(), b"held by someone");
    }

    #[test]
    fn frame_fangs_lock_is_taken_only_in_its_own_existing_folder() {
        let dir = TestDir::new("old");
        let missing = dir.0.join("no-frame-fang");
        assert!(matches!(claim_old_lock(&missing), OldLock::Absent));
        assert!(!missing.exists(), "the old folder is never created");
        // A running Frame Fang holds it.
        let Claim::Held(frame_fang) = claim_lock(&dir.lock_path()) else { panic!() };
        assert!(matches!(claim_old_lock(&dir.0), OldLock::Taken));
        assert!(matches!(claim_old_lock_waiting(&dir.0, Duration::from_millis(250)), OldLock::Taken));
        // It quits: the lock is ours, and a Frame Fang launch finds it taken.
        drop(frame_fang);
        let OldLock::Held(ours) = claim_old_lock(&dir.0) else { panic!("free lock not taken") };
        assert!(matches!(claim_lock(&dir.lock_path()), Claim::Taken));
        drop(ours);
    }

    #[test]
    fn a_relaunched_copy_waits_for_frame_fang_to_let_go() {
        let dir = TestDir::new("handoff");
        let Claim::Held(frame_fang) = claim_lock(&dir.lock_path()) else { panic!() };
        let releaser = thread::spawn(move || { thread::sleep(Duration::from_millis(250)); drop(frame_fang); });
        assert!(matches!(claim_old_lock_waiting(&dir.0, Duration::from_secs(5)), OldLock::Held(_)));
        releaser.join().unwrap();
    }
}
