//! Moving in from Frame Fang at start-up (duty 6): which settings, state and
//! recent captures this session uses, with the copies and the marker that
//! decide it. The pure parts (`Folders`, `Report`, the autostart text edit)
//! are core's `migrate`.
//!
//! Per file (settings.json, state.json):
//!
//! - Snapflare's own file is there: use it.
//! - Else Frame Fang's is there and was not moved before: copy it (beside the
//!   target under a temp name, flushed, then renamed) and use the copy. If the
//!   copy fails, this session reads and writes Frame Fang's file instead, so
//!   nothing the person changes is lost; the next start tries the copy again.
//!   A Frame Fang settings.json that does not parse is kept as
//!   settings.broken.json in Snapflare's folder and counts as moved (the
//!   person is told once).
//! - Else Snapflare's (new) path.
//!
//! Recent captures are copied picture by picture into Snapflare's cache and
//! never hold anything back. Once settings and state both live in Snapflare's
//! folder, a marker goes into Frame Fang's folder, so deleting Snapflare's
//! folder later starts fresh instead of importing again.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use snapflare_core::brand::{self, Paths};
use snapflare_core::log;
use snapflare_core::migrate::{autostart_off, Folders, Report};
use snapflare_workers::atomic_file::write_atomic;

enum Resolved {
    /// Lives in Snapflare's folder from now on.
    New,
    /// This session uses Frame Fang's file.
    Old(PathBuf),
}

/// Decide every path for this session, copying what needs copying.
/// Snapflare's state.json is `new_state` (in the state folder on Windows).
pub fn resolve(f: &Folders, new_state: &Path) -> (Paths, Report) {
    let mut report = Report::default();
    let old_settings = f.old_config.as_ref().map(|d| d.join(brand::SETTINGS_FILE));
    let old_state = f.old_config.as_ref().map(|d| d.join(brand::STATE_FILE));
    let marker = f.old_config.as_ref().map(|d| d.join(brand::MOVED_MARKER));
    let moved_before = marker.as_ref().is_some_and(|m| m.exists());
    let new_settings = f.new_config.join(brand::SETTINGS_FILE);
    let new_state = new_state.to_owned();

    let importable = |old: &Option<PathBuf>| old.as_ref().filter(|p| !moved_before && p.exists()).cloned();
    let first_run = !new_settings.exists() && importable(&old_settings).is_none();

    let mut paths = Paths::fresh(&f.new_config, &f.new_cache, first_run);
    paths.state = new_state.clone();
    let mut all_new = true;

    if !new_settings.exists() {
        if let Some(old) = importable(&old_settings) {
            match move_settings(&old, &f.new_config) {
                Ok(note) => {
                    paths.broken_note = note;
                    report.copied.push(brand::SETTINGS_FILE.to_owned());
                }
                Err(e) => {
                    log!("snapflare: couldn't copy Frame Fang's settings ({e}); using them where they are");
                    report.failed.push(brand::SETTINGS_FILE.to_owned());
                    paths.settings = old;
                    all_new = false;
                }
            }
        }
    }
    if !new_state.exists() {
        if let Some(old) = importable(&old_state) {
            match resolve_file(&old, &new_state) {
                Resolved::New => report.copied.push(brand::STATE_FILE.to_owned()),
                Resolved::Old(p) => {
                    report.failed.push(brand::STATE_FILE.to_owned());
                    paths.state = p;
                    all_new = false;
                }
            }
        }
    }
    if !moved_before {
        if let Some(old_recent) = f.old_cache.as_ref().map(|d| d.join("recent")) {
            let (copied, skipped) = copy_recents(&old_recent, &paths.recent);
            report.recents_copied = copied;
            report.recents_skipped = skipped;
        }
    }
    // The marker means "nothing left to import". Only written in a folder
    // Frame Fang made; never creates one.
    if all_new && !moved_before {
        if let (Some(m), Some(dir)) = (&marker, &f.old_config) {
            if dir.is_dir() && (old_settings.as_ref().is_some_and(|p| p.exists()) || old_state.as_ref().is_some_and(|p| p.exists())) {
                report.marked = write_atomic(m, b"Frame Fang's settings now live in Snapflare's folder.\n").is_ok();
            }
        }
    }
    (paths, report)
}

/// Whether Frame Fang's settings were moved (the marker is there).
pub fn moved(old_config: &Path) -> bool { old_config.join(brand::MOVED_MARKER).exists() }

/// Copy Frame Fang's settings.json into `new_config`. A file that does not
/// parse is kept as settings.broken.json instead, with the note to show.
fn move_settings(old: &Path, new_config: &Path) -> io::Result<Option<String>> {
    let bytes = fs::read(old)?;
    let text = String::from_utf8_lossy(&bytes);
    fs::create_dir_all(new_config)?;
    match snapflare_core::AppSettings::parse(&text) {
        Ok(_) => {
            write_atomic(&new_config.join(brand::SETTINGS_FILE), &bytes)?;
            Ok(None)
        }
        Err(why) => {
            // The person still gets the note (saying whether the copy
            // worked), and Frame Fang's own file stays where it was.
            let kept = write_atomic(&new_config.join(brand::BROKEN_SETTINGS_FILE), &bytes).is_ok();
            Ok(Some(snapflare_core::AppSettings::broken_old_note(&why, kept)))
        }
    }
}

fn resolve_file(old: &Path, new: &Path) -> Resolved {
    let done = new.parent().map_or(Ok(()), fs::create_dir_all).and_then(|()| fs::read(old)).and_then(|b| write_atomic(new, &b));
    match done {
        Ok(()) => Resolved::New,
        Err(e) => {
            log!("snapflare: couldn't copy {} ({e}); using it where it is", old.display());
            Resolved::Old(old.to_owned())
        }
    }
}

/// Copy every recent capture in `from` that `to` lacks, thumbnail before its
/// picture (a picture is what makes an entry). Returns (copied, skipped).
fn copy_recents(from: &Path, to: &Path) -> (usize, usize) {
    let Ok(listing) = fs::read_dir(from) else { return (0, 0) };
    let mut names: Vec<String> = listing.flatten()
        .filter_map(|e| e.file_name().to_str().map(str::to_owned))
        .filter(|n| n.ends_with(".png") && !n.starts_with('.'))
        .collect();
    // "x.thumb.png" sorts after "x.png"; put every thumbnail first.
    names.sort_by_key(|n| (!n.ends_with(".thumb.png"), n.clone()));
    if names.is_empty() || fs::create_dir_all(to).is_err() { return (0, 0); }
    let (mut copied, mut skipped) = (0, 0);
    for name in names {
        let target = to.join(&name);
        if target.exists() { continue; }
        let once = || fs::read(from.join(&name)).and_then(|b| write_atomic(&target, &b));
        // A scanner holding a fresh file lets go within a few dozen
        // milliseconds; four tries 40 ms apart cover it.
        let mut result = once();
        for _ in 1..4 {
            if result.is_ok() { break; }
            std::thread::sleep(std::time::Duration::from_millis(40));
            result = once();
        }
        match result {
            Ok(()) => copied += 1,
            Err(e) => {
                log!("snapflare: skipped a recent capture from Frame Fang ({name}: {e})");
                skipped += 1;
            }
        }
    }
    (copied, skipped)
}

/// Frame Fang's settings.json with `"StartWithWindows": true` turned to
/// `false`, every other byte kept, so a Frame Fang copy left on the machine
/// stops putting its own sign-in entry back. `Ok(true)` when written.
pub fn turn_off_old_autostart(old_settings: &Path) -> io::Result<bool> {
    let text = fs::read_to_string(old_settings)?;
    let Some(patched) = autostart_off(&text) else { return Ok(false) };
    write_atomic(old_settings, patched.as_bytes())?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Tmp(PathBuf);
    impl Tmp {
        fn new(tag: &str) -> Tmp {
            let d = std::env::temp_dir().join(format!("snapflare-migrate-{}-{tag}", std::process::id()));
            let _ = fs::remove_dir_all(&d);
            fs::create_dir_all(&d).unwrap();
            Tmp(d)
        }
        fn folders(&self) -> Folders {
            Folders {
                new_config: self.0.join("new-config"),
                new_cache: self.0.join("new-cache"),
                old_config: Some(self.0.join("old-config")),
                old_cache: Some(self.0.join("old-cache")),
            }
        }
    }
    impl Drop for Tmp { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }

    /// Where state.json goes: the state folder, beside the config folder.
    fn state_file(f: &Folders) -> PathBuf { f.new_config.with_file_name("state").join("state.json") }

    fn put(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    const OLD: &str = "{\n  \"Theme\": \"Pink\",\n  \"StartWithWindows\": true\n}";

    #[test]
    fn a_fresh_machine_is_a_first_run_on_new_paths() {
        let t = Tmp::new("fresh");
        let f = t.folders();
        let (p, r) = resolve(&f, &state_file(&f));
        assert!(p.first_run);
        assert_eq!(p.settings, f.new_config.join("settings.json"));
        assert_eq!(p.state, state_file(&f));
        assert_eq!(p.recent, f.new_cache.join("recent"));
        assert_eq!(r, Report::default());
        assert!(!f.old_config.unwrap().exists(), "Frame Fang's folder is never created");
    }

    #[test]
    fn frame_fang_files_are_copied_and_marked_once() {
        let t = Tmp::new("copy");
        let f = t.folders();
        let old = f.old_config.clone().unwrap();
        put(&old.join("settings.json"), OLD);
        put(&old.join("state.json"), "{\"LastRegion\":[1,2,3,4]}");
        put(&f.old_cache.clone().unwrap().join("recent/1-2-3.png"), "pic");
        put(&f.old_cache.clone().unwrap().join("recent/1-2-3.thumb.png"), "thumb");
        let (p, r) = resolve(&f, &state_file(&f));
        assert!(!p.first_run, "an upgrade is not a first run");
        assert_eq!(p.settings, f.new_config.join("settings.json"));
        assert_eq!(fs::read_to_string(&p.settings).unwrap(), OLD);
        assert_eq!(fs::read_to_string(&p.state).unwrap(), "{\"LastRegion\":[1,2,3,4]}");
        assert_eq!(fs::read_to_string(p.recent.join("1-2-3.png")).unwrap(), "pic");
        assert_eq!(r.recents_copied, 2);
        assert!(r.marked && moved(&old));
        assert_eq!(fs::read_to_string(old.join("settings.json")).unwrap(), OLD, "Frame Fang's file is left as it was");
        // Snapflare's folder deleted later: a fresh start, nothing imported.
        fs::remove_dir_all(&f.new_config).unwrap();
        fs::remove_dir_all(&f.new_cache).unwrap();
        let (again, r2) = resolve(&f, &state_file(&f));
        assert!(again.first_run && !again.settings.exists());
        assert_eq!(r2.copied.len() + r2.recents_copied, 0);
    }

    #[test]
    fn snapflares_own_file_wins() {
        let t = Tmp::new("own");
        let f = t.folders();
        put(&f.old_config.clone().unwrap().join("settings.json"), OLD);
        put(&f.new_config.join("settings.json"), "{\"Theme\":\"Mono\"}");
        let (p, r) = resolve(&f, &state_file(&f));
        assert_eq!(fs::read_to_string(&p.settings).unwrap(), "{\"Theme\":\"Mono\"}");
        assert!(r.copied.is_empty() && !p.first_run);
    }

    #[test]
    fn a_failed_copy_keeps_using_frame_fangs_file_until_it_works() {
        let t = Tmp::new("fail");
        let f = t.folders();
        let old = f.old_config.clone().unwrap();
        put(&old.join("settings.json"), OLD);
        // A file where Snapflare's config folder should be: nothing can be
        // written into it.
        put(&f.new_config, "not a folder");
        let (p, r) = resolve(&f, &state_file(&f));
        assert_eq!(p.settings, old.join("settings.json"), "this session reads and writes Frame Fang's file");
        assert_eq!(r.failed, vec!["settings.json".to_owned()]);
        assert!(!r.marked && !moved(&old), "nothing marked while a file still lives there");
        // A change saved this session lands in Frame Fang's file ...
        put(&old.join("settings.json"), "{\"Theme\":\"Green\"}");
        // ... and the next start, with the folder fixed, carries it over.
        fs::remove_file(&f.new_config).unwrap();
        let (next, r2) = resolve(&f, &state_file(&f));
        assert_eq!(fs::read_to_string(&next.settings).unwrap(), "{\"Theme\":\"Green\"}");
        assert!(r2.marked);
    }

    #[test]
    fn a_broken_frame_fang_file_is_kept_aside_and_counts_as_moved() {
        let t = Tmp::new("broken");
        let f = t.folders();
        let old = f.old_config.clone().unwrap();
        put(&old.join("settings.json"), "{ \"Theme\": ");
        let (p, r) = resolve(&f, &state_file(&f));
        assert_eq!(p.settings, f.new_config.join("settings.json"));
        assert!(!p.settings.exists(), "Snapflare starts on its defaults");
        assert_eq!(fs::read_to_string(f.new_config.join("settings.broken.json")).unwrap(), "{ \"Theme\": ");
        assert!(p.broken_note.as_deref().is_some_and(|n| n.contains("settings.broken.json")), "the copy worked, so it says so");
        assert!(!p.first_run, "the person has used the app before");
        assert!(r.marked);
    }

    #[test]
    fn copies_leave_no_temp_files() {
        let t = Tmp::new("tmp");
        let f = t.folders();
        put(&f.old_config.clone().unwrap().join("settings.json"), OLD);
        resolve(&f, &state_file(&f));
        let stray: Vec<_> = fs::read_dir(&f.new_config).unwrap().flatten()
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp")).collect();
        assert!(stray.is_empty());
    }

    #[test]
    fn recents_copy_only_what_is_missing() {
        let t = Tmp::new("recent");
        let f = t.folders();
        let (from, to) = (f.old_cache.clone().unwrap().join("recent"), f.new_cache.join("recent"));
        put(&from.join("5-1-1.png"), "old pic");
        put(&from.join("5-1-1.thumb.png"), "old thumb");
        put(&from.join(".tmp-6-1-1.png"), "half");
        put(&to.join("5-1-1.png"), "kept");
        let (copied, skipped) = copy_recents(&from, &to);
        assert_eq!((copied, skipped), (1, 0));
        assert_eq!(fs::read_to_string(to.join("5-1-1.png")).unwrap(), "kept");
        assert_eq!(fs::read_to_string(to.join("5-1-1.thumb.png")).unwrap(), "old thumb");
        assert!(!to.join(".tmp-6-1-1.png").exists(), "work files are not copied");
    }

    #[test]
    fn turning_off_old_autostart_rewrites_the_file() {
        let t = Tmp::new("off");
        let p = t.0.join("settings.json");
        put(&p, OLD);
        assert!(turn_off_old_autostart(&p).unwrap());
        assert_eq!(fs::read_to_string(&p).unwrap(), OLD.replace("true", "false"));
        assert!(!turn_off_old_autostart(&p).unwrap());
    }
}
