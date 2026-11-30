//! The panic hook and the crash file.
//!
//! The root installs the hook first thing at start-up. It replaces std's own,
//! whose stderr write on the panicking thread could block the loop on a full
//! pipe: the message goes into the log ring without waiting (a ring that is
//! held drops it), and as one write of at most 512 bytes to `crash.log` in
//! the state folder once the root has opened it. The hook formats into a
//! fixed buffer and only tries locks, so a panic anywhere, inside the ring's
//! own lock included, never hangs or panics again in it.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic, clippy::unreachable,
        clippy::todo, clippy::unimplemented, clippy::arithmetic_side_effects)]

use std::fmt::Write as _;
use std::io::Write as _;
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

/// The longest crash line, its newline included.
pub const LINE: usize = 512;

/// A crash file over this size is emptied when the main process opens it.
pub const CRASH_FILE_LIMIT: u64 = 1024 * 1024;

/// `crash.log`, open for appending, once the root has handed it over.
#[expect(clippy::disallowed_types,
         reason = "NOT-BLOCKING: one write of at most 512 bytes to a local append-only file, by the panic hook only")]
static CRASH: OnceLock<std::fs::File> = OnceLock::new();

/// One line in a fixed buffer: what does not fit is cut, and a write never
/// fails.
struct Line {
    buf: [u8; LINE],
    len: usize,
}

impl Line {
    fn new() -> Line { Line { buf: [0; LINE], len: 0 } }

    fn push(&mut self, b: u8) {
        if let Some(slot) = self.buf.get_mut(self.len) {
            *slot = b;
            self.len = self.len.saturating_add(1);
        }
    }

    fn bytes(&self) -> &[u8] { self.buf.get(..self.len).unwrap_or_default() }
}

impl std::fmt::Write for Line {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        // One byte stays free for the newline.
        for &b in s.as_bytes() {
            if self.len.saturating_add(1) >= LINE { break; }
            self.push(b);
        }
        Ok(())
    }
}

/// The line's start: the time in Unix seconds and our process id.
fn stamped() -> Line {
    let mut line = Line::new();
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let _ = write!(line, "{secs} snapflare {}: ", std::process::id());
    line
}

/// The line into the log ring, then into the crash file.
fn put(mut line: Line) {
    snapflare_core::log::push_from_hook(String::from_utf8_lossy(line.bytes()).into_owned());
    line.push(b'\n');
    if let Some(mut file) = CRASH.get() {
        let _ = file.write(line.bytes());
    }
}

/// Sets the process's panic hook. Called once, first thing at start-up.
pub fn install_hook() {
    std::panic::set_hook(Box::new(|info| {
        let mut line = stamped();
        let _ = line.write_str("panicked");
        if let Some(at) = info.location() {
            let _ = write!(line, " at {}:{}:{}", at.file(), at.line(), at.column());
        }
        let payload = info.payload();
        let text = payload.downcast_ref::<&str>().copied().or_else(|| payload.downcast_ref::<String>().map(String::as_str));
        if let Some(text) = text {
            let _ = write!(line, ": {text}");
        }
        put(line);
    }));
}

/// Hands the hook `crash.log`, which the root opened. Only the first call
/// counts.
#[expect(clippy::disallowed_types, reason = "NOT-BLOCKING: it only keeps the file the root opened, for the hook's write")]
pub fn set_crash_file(file: std::fs::File) { let _ = CRASH.set(file); }

/// One line about an end that is not a panic (a body run off a worker
/// thread, just before the process aborts), written the way the hook writes.
pub fn write_crash_line(text: &str) {
    let mut line = stamped();
    let _ = line.write_str(text);
    put(line);
}

/// Ends the process at once with `code`, after its last write. On Windows
/// `TerminateProcess`, since `ExitProcess` runs every library's detach with
/// the other threads already killed, which can hang.
pub fn end_process(code: u32) -> ! {
    #[cfg(windows)]
    {
        use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
        // SAFETY: the pseudo handle of our own process is always valid.
        unsafe { let _ = TerminateProcess(GetCurrentProcess(), code); }
    }
    std::process::exit(i32::try_from(code).unwrap_or(1))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing, reason = "tests")]
mod tests {
    use super::*;

    #[test]
    fn a_long_line_is_cut_and_still_ends_its_line() {
        let mut line = Line::new();
        let _ = line.write_str(&"x".repeat(2 * LINE));
        line.push(b'\n');
        assert_eq!(line.bytes().len(), LINE);
        assert_eq!(line.bytes().last(), Some(&b'\n'));
    }

    /// In a child process of this test binary: a hook and a crash file in a
    /// temp folder, then a panic on another thread; the line lands in the
    /// file with the panic's place and words.
    #[test]
    fn a_panic_writes_its_line_to_the_crash_file() {
        const CHILD: &str = "SNAPFLARE_CRASH_LINE_CHILD";
        if let Some(path) = std::env::var_os(CHILD) {
            install_hook();
            set_crash_file(std::fs::OpenOptions::new().append(true).create(true).open(path).unwrap());
            let _ = std::thread::spawn(|| panic!("the crash test's panic")).join();
            write_crash_line("and one line of its own");
            return;
        }
        let dir = std::env::temp_dir().join(format!("snapflare-crash-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("crash.log");
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "panic::tests::a_panic_writes_its_line_to_the_crash_file", "--nocapture", "--test-threads=1"])
            .env(CHILD, &path)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        let text = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2, "{text}");
        assert!(lines[0].contains("panicked at") && lines[0].contains("panic.rs:"), "{text}");
        assert!(lines[0].ends_with(": the crash test's panic"), "{text}");
        assert!(lines[1].ends_with(": and one line of its own"), "{text}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
