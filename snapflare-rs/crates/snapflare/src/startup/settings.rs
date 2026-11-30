//! Start-up duties 7 and 8: the settings this session starts with, and the
//! sign-in entries they decide.

use std::path::Path;

use snapflare_core::brand;
use snapflare_core::log;
use snapflare_workers::{autostart, settings_file};

/// Whether a session's settings path is Snapflare's own file.
fn ours(paths: &brand::Paths) -> bool { brand::new_config_dir().is_some_and(|d| paths.settings.starts_with(d)) }

/// Whether start-up saves the settings it loaded: after a value moved to
/// its new form, and only into Snapflare's own file.
fn saves_loaded(migrated: bool, in_our_folder: bool) -> bool { migrated && in_our_folder }

/// The settings this session starts with, a note for a file that would not
/// parse, and whether they were read from a file at all (`false` when they
/// are defaults because nothing could be read). Values an older version
/// stored are moved to their new form and saved, but only into Snapflare's
/// own file, never into Frame Fang's. When Frame Fang's file was broken, the
/// defaults are written once, so the next start is no first run. Last, the
/// FFmpeg an upgrader had chosen in Settings, which is dropped.
pub fn load_settings(paths: &brand::Paths) -> (snapflare_core::AppSettings, Option<String>, bool, Option<String>) {
    let exists = paths.settings.exists();
    let (loaded, mut note) = settings_file::load(&paths.settings);
    let known = exists && note.is_none();
    let write = saves_loaded(loaded.migrated, ours(paths)) || (paths.broken_note.is_some() && !exists && ours(paths));
    if write {
        if let Err(e) = settings_file::replace_at(&paths.settings, &loaded.settings) {
            log!("snapflare: settings.json not updated ({e})");
        }
    }
    if note.is_none() { note = paths.broken_note.clone(); }
    (loaded.settings, note, known, loaded.ffmpeg_path_dropped)
}

/// Frame Fang's sign-in entry moved over (or removed), ours put back if its
/// program is gone, and Frame Fang's settings told to stop adding its own.
pub fn sign_in_entries(settings: &mut snapflare_core::AppSettings, known: bool, old_config: Option<&Path>, paths: &brand::Paths) {
    let start = known.then_some(settings.start_with_windows);
    match autostart::move_frame_fangs(start) {
        Ok(autostart::Moved::Nothing) => {}
        Ok(m) => {
            log!("snapflare: Frame Fang's sign-in entry {m:?}");
            // Moved on a guess: the switch says what the entry now does.
            if m == autostart::Moved::Moved && !settings.start_with_windows && ours(paths) {
                settings.start_with_windows = true;
                let _ = settings_file::replace_at(&paths.settings, settings);
            }
        }
        Err(e) => log!("start with system: {e}"),
    }
    if let Err(e) = autostart::ensure(settings.start_with_windows) {
        log!("start with system: {e}");
    }
    // Once everything lives in Snapflare's folder, a Frame Fang copy kept
    // on the machine must not put its own entry back.
    if let Some(old) = old_config {
        if autostart::should_patch_old(super::migrate::moved(old), ours(paths) && known, autostart::allowed()) {
            let _ = super::migrate::turn_off_old_autostart(&old.join(brand::SETTINGS_FILE));
        }
    }
    #[cfg(target_os = "macos")]
    snapflare_workers::leftovers::tell_mac_about_frame_fang_app();
}

#[cfg(test)]
mod tests {
    #[test]
    fn migrated_values_are_saved_only_into_snapflares_file() {
        assert!(super::saves_loaded(true, true));
        assert!(!super::saves_loaded(true, false), "never into Frame Fang's file");
        assert!(!super::saves_loaded(false, true), "nothing to save");
    }
}
