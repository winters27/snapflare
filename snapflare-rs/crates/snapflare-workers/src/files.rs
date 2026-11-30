//! The `Files` job: every settings, state and small file write the loop
//! asks for, one at a time and in the order asked, so a later settings
//! write always lands after an earlier one.
//!
//! And the placement of a staged file on its destination volume
//! (`place_staged`, in `place`), with its read-back (`read_back`).

/// The placement's crash points and step trace, for tests.
#[cfg(any(test, feature = "fail-points"))]
pub mod fail;
#[cfg(windows)]
mod place;
#[cfg(windows)]
mod read_back;

use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use snapflare_core::file_name::{self, NameFacts};
use snapflare_core::log;
use snapflare_core::run::PlaceStep;
use snapflare_core::settings_store::StoreError;
use snapflare_platform::jobs::{FilesAnswer, FilesJob, FilesWhat, Looked, WriteFailed, Written};
use snapflare_platform::wake::WorkerToken;

use crate::settings_file;

pub use crate::atomic_file::{write_atomic, write_atomic_by};
#[cfg(any(test, feature = "fail-points"))]
pub use fail::fail_point;
#[cfg(windows)]
pub(crate) use place::MemoryLog;
#[cfg(windows)]
pub use place::{next_free_name, place_staged, AdoptJudge, PlaceLog, Sha256Judge};
#[cfg(windows)]
pub(crate) use read_back::{read_back, Read};

/// The point before each placement step: a test's crash point and step
/// trace under the fail-points feature, nothing otherwise.
#[inline]
pub(crate) fn point(step: PlaceStep) {
    #[cfg(any(test, feature = "fail-points"))]
    fail_point(step);
    #[cfg(not(any(test, feature = "fail-points")))]
    let _ = step;
}

/// A create or rename onto a name this run deleted within `DELETE_RECENT`
/// that answers 80, 183 or 5 waits and tries again before the answer
/// counts. Only the first wait is used (`state::settle_after_delete`).
pub const DELETE_SETTLE: [Duration; 3] = [Duration::from_millis(5), Duration::from_millis(20), Duration::from_millis(80)];
/// How long after this run's own delete of a name a refused create or
/// rename onto it may be the delete still pending.
pub const DELETE_RECENT: Duration = Duration::from_secs(1);
/// A read-back's last request is rounded up to the larger of this and the
/// volume's logical sector size.
pub const READ_ALIGN_FLOOR: usize = 4096;
/// A read-back's buffer.
pub const READ_CHUNK: usize = 1048576;

/// Create a new file in `dir` named by `pattern` with extension `ext`
/// (without the dot), never touching a file that is already there: each
/// `file_name::candidate` in turn, by `create_new`. Returns the path and the
/// open, empty file.
pub fn claim(dir: &Path, pattern: &str, facts: &NameFacts, ext: &str) -> io::Result<(PathBuf, File)> {
    for i in 1..=file_name::CLAIM_TRIES {
        let path = dir.join(format!("{}.{ext}", file_name::candidate(pattern, facts, i)));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(f) => return Ok((path, f)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other("no free file name"))
}

/// Adds `text` to `snapflare-frames.log` in the temp folder.
fn append_frame_log(text: &str) -> io::Result<()> {
    use std::io::Write as _;
    let path = std::env::temp_dir().join("snapflare-frames.log");
    OpenOptions::new().create(true).append(true).open(path)?.write_all(text.as_bytes())
}

/// Runs one `Files` request and sends its one answer.
pub fn run(_t: &WorkerToken, job: FilesJob) {
    let answer = match job.what {
        FilesWhat::Patch { gen, path, patch } => {
            let result = settings_file::update_at(&path, &patch)
                .map(|(settings, refused, stamp)| Written { settings, refused, stamp })
                .map_err(|e| failed_write(e, &path));
            FilesAnswer::Settings { gen, result }
        }
        FilesWhat::Replace { gen, path, settings } => {
            let result = settings_file::replace_at(&path, &settings)
                .map(|stamp| Written { settings, refused: Vec::new(), stamp })
                .map_err(|e| failed_write(e, &path));
            FilesAnswer::Settings { gen, result }
        }
        FilesWhat::EnsureJson { path, settings } => {
            if path.exists() {
                FilesAnswer::JsonReady { path, stamp: None, result: Ok(()) }
            } else {
                match settings_file::replace_at(&path, &settings) {
                    Ok(stamp) => FilesAnswer::JsonReady { path, stamp: Some(stamp), result: Ok(()) },
                    Err(e) => FilesAnswer::JsonReady { path, stamp: None, result: Err(e.to_string()) },
                }
            }
        }
        FilesWhat::Look { path, known } => FilesAnswer::Looked(look(&path, known)),
        FilesWhat::SaveState { path, state } => {
            FilesAnswer::StateSaved(crate::settings_file::save_state(&state, &path).map_err(|e| e.to_string()))
        }
        FilesWhat::Export { path, settings } => {
            let result = settings_file::export_to(&settings, &path).map_err(|e| e.to_string());
            FilesAnswer::Exported { path, result }
        }
        FilesWhat::Import { path } => {
            let result = settings_file::import_from(&path);
            FilesAnswer::Imported { path, result }
        }
        FilesWhat::MakeFolder { path } => {
            let result = std::fs::create_dir_all(&path).map_err(|e| e.to_string());
            FilesAnswer::FolderMade { path, result }
        }
        FilesWhat::TrayPromotion => FilesAnswer::TrayPromotion(
            crate::tray_promotion::check_once().map(|(t, b)| (t.to_owned(), b.to_owned()))),
        FilesWhat::Autostart { on } => FilesAnswer::Autostart(crate::autostart::set(on)),
        FilesWhat::AppendFrameLog { text } => FilesAnswer::FrameLogged(append_frame_log(&text).map_err(|e| e.to_string())),
    };
    let _ = job.answer.send(answer);
}

fn failed_write(e: StoreError, path: &std::path::Path) -> WriteFailed {
    match e {
        StoreError::Unparsable(why) => WriteFailed::Unparsable { why, stamp: settings_file::stamp_of(path) },
        StoreError::Io(e) => {
            log!("snapflare: settings.json not written: {e}");
            WriteFailed::Io(e.to_string())
        }
    }
}

/// The settings file's stamp, and its settings when it is not the version
/// `known`.
fn look(path: &std::path::Path, known: Option<snapflare_core::settings_store::Stamp>) -> Looked {
    let Some(stamp) = settings_file::stamp_of(path) else { return Looked::Same };
    if Some(stamp) == known { return Looked::Same; }
    match settings_file::read(path) {
        Ok((settings, _)) => Looked::Changed { stamp, read: Ok(settings) },
        Err(StoreError::Unparsable(why)) => Looked::Changed { stamp, read: Err(why) },
        Err(StoreError::Io(e)) => Looked::Io(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use snapflare_core::settings_store::Patch;
    use snapflare_core::AppSettings;
    use snapflare_platform::wake::{start_named, waking_channel, Body, Entry, Waker};
    use std::time::{Duration, Instant};

    /// Runs `what` as a real `Files` job and returns its answer.
    fn answer(what: FilesWhat) -> FilesAnswer {
        let waker = Waker::new();
        let (tx, rx) = waking_channel(&waker);
        let job = Entry::new(run).body(FilesJob { what, answer: tx });
        start_named("work-files", Body::new(move |t| job.run(t))).unwrap();
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            if let Ok(a) = rx.try_recv() { return a; }
            assert!(Instant::now() < end, "no answer");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn temp(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("snapflare-files-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("settings.json")
    }

    #[test]
    fn claim_counts_up_and_never_overwrites() {
        use chrono::TimeZone;
        let facts = || NameFacts {
            now: chrono::Local.with_ymd_and_hms(2026, 11, 19, 11, 42, 7).unwrap(),
            app: "Chrome".into(),
            title: "Docs: notes/1".into(),
            w: 1280,
            h: 720,
        };
        let dir = std::env::temp_dir().join(format!("ff-names-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("snapflare_20261119_114207.png"), b"keep").unwrap();
        let default = file_name::DEFAULT_PATTERN;
        let (p2, _) = claim(&dir, default, &facts(), "png").unwrap();
        assert_eq!(p2.file_name().unwrap(), "snapflare_20261119_114207 (2).png");
        assert_eq!(std::fs::read(dir.join("snapflare_20261119_114207.png")).unwrap(), b"keep");
        let (p3, _) = claim(&dir, default, &facts(), "png").unwrap();
        assert_eq!(p3.file_name().unwrap(), "snapflare_20261119_114207 (3).png");
        let (n1, _) = claim(&dir, "shot {n}", &facts(), "png").unwrap();
        let (n2, _) = claim(&dir, "shot {n}", &facts(), "png").unwrap();
        assert_eq!((n1.file_name().unwrap(), n2.file_name().unwrap()), ("shot 1.png".as_ref(), "shot 2.png".as_ref()));
        // A title so long the number is cut off still gives a new name.
        let mut long = facts();
        long.title = "t".repeat(200);
        let (a, _) = claim(&dir, "{title} {n}", &long, "png").unwrap();
        let (b, _) = claim(&dir, "{title} {n}", &long, "png").unwrap();
        assert_ne!(a, b);
        assert!(b.to_string_lossy().ends_with(" (2).png"), "{}", b.display());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn toggle(on: bool) -> Patch {
        let mut p = Patch::new();
        p.insert("AutoCopy".into(), serde_json::Value::Bool(on));
        p
    }

    #[test]
    fn two_quick_patches_land_in_order_with_their_generations_and_stamps() {
        let path = temp("order");
        // On, then straight back off: the loop sends the second as the
        // merge of everything not yet confirmed.
        let first = answer(FilesWhat::Patch { gen: 1, path: path.clone(), patch: toggle(true) });
        let second = answer(FilesWhat::Patch { gen: 2, path: path.clone(), patch: toggle(false) });
        let (FilesAnswer::Settings { gen: 1, result: Ok(a) }, FilesAnswer::Settings { gen: 2, result: Ok(b) }) = (first, second)
            else { panic!("both writes land, each with its own generation") };
        assert!(a.settings.auto_copy);
        assert!(!b.settings.auto_copy, "the toggle ends as the second patch left it");
        assert_ne!(a.stamp, b.stamp);
        assert_eq!(settings_file::stamp_of(&path), Some(b.stamp), "the answer's stamp is the file's");
        assert!(!settings_file::read(&path).unwrap().0.auto_copy);
    }

    #[test]
    fn a_look_reports_only_a_version_it_does_not_know() {
        let path = temp("look");
        assert!(matches!(answer(FilesWhat::Look { path: path.clone(), known: None }), FilesAnswer::Looked(Looked::Same)),
                "no file yet");
        let stamp = settings_file::replace_at(&path, &AppSettings::default()).unwrap();
        assert!(matches!(answer(FilesWhat::Look { path: path.clone(), known: Some(stamp) }),
                         FilesAnswer::Looked(Looked::Same)), "our own write");
        std::fs::write(&path, "{ \"Theme\": ").unwrap();
        assert!(matches!(answer(FilesWhat::Look { path, known: Some(stamp) }),
                         FilesAnswer::Looked(Looked::Changed { read: Err(_), .. })), "a broken hand edit");
    }

    #[test]
    fn a_broken_file_refuses_the_patch_and_names_its_version() {
        let path = temp("broken");
        std::fs::write(&path, "{ \"Theme\": ").unwrap();
        let FilesAnswer::Settings { gen: 7, result: Err(WriteFailed::Unparsable { stamp, .. }) } =
            answer(FilesWhat::Patch { gen: 7, path: path.clone(), patch: toggle(true) })
            else { panic!("refused as unparsable") };
        assert_eq!(stamp, settings_file::stamp_of(&path));
    }
}
