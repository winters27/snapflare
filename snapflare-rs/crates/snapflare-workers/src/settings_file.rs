//! `settings.json` and `state.json` on disk: every read and write of them,
//! for the `Files` job and for start-up. The patch rules themselves are
//! core's `settings_store`.

use std::fs;
use std::io;
use std::path::Path;

use snapflare_core::app_state::AppState;
use snapflare_core::settings_store::{apply, from_raw, hash, stored, Loaded, Patch, Stamp, StoreError, Upgrade};
use snapflare_core::AppSettings;

/// The file's stamp now, or `None` when it doesn't exist.
pub fn stamp_of(path: &Path) -> Option<Stamp> {
    let bytes = fs::read(path).ok()?;
    let modified = fs::metadata(path).ok().and_then(|m| m.modified().ok());
    Some(Stamp { modified, len: bytes.len() as u64, hash: hash(&bytes) })
}

/// The settings in `path` and their stamp. A missing file is the defaults
/// (stamp `None`); a file that doesn't parse is an error naming the line.
pub fn read(path: &Path) -> Result<(AppSettings, Option<Stamp>), StoreError> {
    match fs::read(path) {
        Ok(bytes) => {
            let text = String::from_utf8_lossy(&bytes);
            let s = from_raw(&text).map_err(StoreError::Unparsable)?.settings;
            let modified = fs::metadata(path).ok().and_then(|m| m.modified().ok());
            Ok((s, Some(Stamp { modified, len: bytes.len() as u64, hash: hash(&bytes) })))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok((AppSettings::default(), None)),
        Err(e) => Err(StoreError::Io(e)),
    }
}

fn write(path: &Path, s: &AppSettings) -> Result<Stamp, StoreError> {
    if let Some(dir) = path.parent() { fs::create_dir_all(dir).map_err(StoreError::Io)?; }
    let json = serde_json::to_string_pretty(s).map_err(|e| StoreError::Io(io::Error::other(e)))?;
    crate::atomic_file::write_atomic(path, json.as_bytes()).map_err(StoreError::Io)?;
    let modified = fs::metadata(path).ok().and_then(|m| m.modified().ok());
    Ok(Stamp { modified, len: json.len() as u64, hash: hash(json.as_bytes()) })
}

/// Apply `patch` to the file at `path` as it is now and write the result.
/// Returns the new settings (with any old value moved to its new form, as
/// [`read`] gives them), the keys that were refused, and the stamp of what
/// was written. The patch lands on the file as stored, so only the change is
/// written, never a value migration; an upgrader's recording keys, decided
/// as start-up decides them, go with it. A file that doesn't parse is left
/// alone.
pub fn update_at(path: &Path, patch: &Patch) -> Result<(AppSettings, Vec<String>, Stamp), StoreError> {
    let on_disk = match fs::read(path) {
        Ok(bytes) => stored(&String::from_utf8_lossy(&bytes)).map_err(StoreError::Unparsable)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => AppSettings::default(),
        Err(e) => return Err(StoreError::Io(e)),
    };
    let (mut new, refused) = apply(&on_disk, patch);
    // A scheme picked now is the person's choice under today's look, not a
    // value to migrate: record the look with it, or the next load (this
    // one included) would move it back to Mono.
    if patch.contains_key("Theme") && !refused.iter().any(|k| k == "Theme") {
        new.look_version = snapflare_core::settings::CURRENT_LOOK;
    }
    let stamp = write(path, &new)?;
    if new.migrate_values() { new.clamp(); }
    Ok((new, refused, stamp))
}

/// Replace the whole file (Import). Still refuses nothing: an import is the
/// user asking for exactly these settings.
pub fn replace_at(path: &Path, s: &AppSettings) -> Result<Stamp, StoreError> {
    let mut s = s.clone();
    s.clamp();
    write(path, &s)
}

/// The settings in `path` (the one parse, `settings_store::from_raw`), plus
/// a note for the user when the file is there but won't parse (usually a
/// slip in a hand edit). `migrated` tells the caller to save, into
/// Snapflare's own file only; the FFmpeg path an upgrader had chosen comes
/// with it. The app then runs on the defaults, and the bad file is first
/// copied to settings.broken.json so the next save can't destroy the only
/// copy of what the user typed. No file at all is a normal first run and
/// gets no note; a file that can't be read or parsed decides nothing
/// (`Upgrade::Unknown`).
pub fn load(path: &Path) -> (Loaded, Option<String>) {
    let fresh = |upgrade| Loaded { settings: AppSettings::default(), migrated: false, ffmpeg_path_dropped: None, upgrade };
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return (fresh(Upgrade::Read { predates_v: false, hotkey_resolved_false: false }), None);
        }
        Err(_) => return (fresh(Upgrade::Unknown), None),
    };
    match from_raw(&text) {
        Ok(loaded) => (loaded, None),
        Err(why) => {
            let kept = fs::copy(path, path.with_file_name(snapflare_core::brand::BROKEN_SETTINGS_FILE)).is_ok();
            (fresh(Upgrade::Unknown), Some(AppSettings::broken_old_note(&why, kept)))
        }
    }
}

/// Settings read from a file the user picked (Import in Settings), through
/// the same parse as start-up's.
pub fn import_from(path: &Path) -> Result<AppSettings, String> {
    let text = fs::read_to_string(path).map_err(|e| e.to_string())?;
    if text.trim().is_empty() { return Err("the file is empty".to_owned()); }
    from_raw(&text).map(|loaded| loaded.settings)
}

/// `s` written to a file the user picked (Export in Settings), in the same
/// form as `settings.json`.
pub fn export_to(s: &AppSettings, path: &Path) -> io::Result<()> {
    let json = serde_json::to_string_pretty(s).map_err(io::Error::other)?;
    crate::atomic_file::write_atomic(path, json.as_bytes())
}

/// The state in `path` (`brand::Paths::state`). Anything missing,
/// unreadable or out of range reads as nothing remembered.
pub fn load_state(path: &Path) -> AppState {
    fs::read_to_string(path).map(|t| AppState::from_json(&t)).unwrap_or_default()
}

/// `state` written to `path`, in one step.
pub fn save_state(state: &AppState, path: &Path) -> io::Result<()> {
    if let Some(dir) = path.parent() { fs::create_dir_all(dir)?; }
    let json = serde_json::to_string_pretty(state).map_err(io::Error::other)?;
    crate::atomic_file::write_atomic(path, json.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use snapflare_core::app_state::{KnownAsset, KnownRelease, UpdateAttempt};
    use snapflare_core::settings::ToolStyle;
    use snapflare_core::settings_store::diff;
    use snapflare_core::tool::Tool;
    use std::path::PathBuf;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ff-store-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir.join("settings.json")
    }

    #[test]
    fn two_holders_changing_different_tools_keep_both() {
        let path = temp("tools");
        let base = AppSettings::default();
        // The Settings window imported a Pen style; the editor, opened
        // before that, then picks an Arrow color.
        let mut imported = base.clone();
        imported.set_tool_style(Tool::Pen, ToolStyle { color_argb: 7, thickness: 2.0 });
        replace_at(&path, &imported).unwrap();
        let mut editor = base.clone();
        editor.set_tool_style(Tool::Arrow, ToolStyle { color_argb: 9, thickness: 4.0 });
        let (after, refused, _) = update_at(&path, &diff(&base, &editor)).unwrap();
        assert!(refused.is_empty());
        assert_eq!(after.tool_style(Tool::Pen).color_argb, 7, "the import survives");
        assert_eq!(after.tool_style(Tool::Arrow).color_argb, 9, "the editor's change lands");
    }

    #[test]
    fn a_stale_holder_never_writes_back_what_it_did_not_change() {
        let path = temp("stale");
        let base = AppSettings::default();
        let mut hand = base.clone();
        hand.auto_copy = true;
        replace_at(&path, &hand).unwrap();
        // The tray, still holding `base`, changes the sound.
        let mut tray = base.clone();
        tray.record_sound = "Mic".into();
        let (after, _, _) = update_at(&path, &diff(&base, &tray)).unwrap();
        assert!(after.auto_copy, "the hand edit stays");
        assert_eq!(after.record_sound, "Mic");
    }

    #[test]
    fn a_file_that_does_not_parse_is_never_written_over() {
        let path = temp("broken");
        fs::write(&path, "{ \"Theme\": ").unwrap();
        let mut p = Patch::new();
        p.insert("Theme".into(), Value::String("Green".into()));
        assert!(matches!(update_at(&path, &p), Err(StoreError::Unparsable(_))));
        assert_eq!(fs::read_to_string(&path).unwrap(), "{ \"Theme\": ");
    }

    #[test]
    fn a_patch_never_writes_a_value_migration_into_the_file() {
        let path = temp("raw");
        let old = "{\n  \"Theme\": \"Pink\",\n  \"FileNamePattern\": \"framefang_{yyyy}{MM}{dd}_{HH}{mm}{ss}\"\n}";
        fs::write(&path, old).unwrap();
        let mut p = Patch::new();
        p.insert("AutoCopy".into(), Value::Bool(true));
        let (in_use, _, _) = update_at(&path, &p).unwrap();
        assert_eq!(in_use.theme, "Mono", "the session runs on the migrated values");
        let on_disk: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(on_disk["Theme"], "Pink", "the file keeps what it said");
        assert_eq!(on_disk["FileNamePattern"], "framefang_{yyyy}{MM}{dd}_{HH}{mm}{ss}");
        assert_eq!(on_disk["AutoCopy"], true, "only the change is written");
    }

    #[test]
    fn a_scheme_picked_on_an_old_file_stays_picked() {
        let path = temp("picked");
        fs::write(&path, "{\n  \"Theme\": \"Green\"\n}").unwrap();
        let mut p = Patch::new();
        p.insert("Theme".into(), Value::String("Pink".into()));
        let (in_use, _, _) = update_at(&path, &p).unwrap();
        assert_eq!(in_use.theme, "Pink", "the choice is shown, not migrated back to Mono");
        let on_disk: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!((on_disk["Theme"].as_str(), on_disk["LookVersion"].as_u64()), (Some("Pink"), Some(2)));
        let (again, _) = read(&path).unwrap();
        assert_eq!(again.theme, "Pink", "and after a restart");
    }

    /// Start-up's load and its migration save, then the `Files` job's
    /// read, on a file from before recording's settings.
    #[test]
    fn an_upgraders_decision_is_written_once_and_read_back() {
        let path = temp("upgrade");
        let old = include_str!("../../snapflare-core/testdata/settings-1.6.2-custom.json")
            .replace("\"RecordSound\": \"Both\"", "\"RecordSound\": \"Mic\"");
        fs::write(&path, &old).unwrap();
        let (loaded, note) = load(&path);
        assert!(note.is_none());
        assert_eq!(loaded.upgrade, Upgrade::Read { predates_v: true, hotkey_resolved_false: true });
        assert!(loaded.migrated);
        replace_at(&path, &loaded.settings).unwrap();
        let on_disk: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(on_disk["RecordHotkeyFollowsSound"], false);
        assert_eq!((on_disk["RecordAreaNoticePending"].as_bool(), on_disk["RecordHotkeyNoticePending"].as_bool()),
                   (Some(true), Some(true)));
        assert!(on_disk.get("FfmpegPath").is_none(), "the retired key is gone");
        let (read_back, _) = read(&path).unwrap();
        assert_eq!(read_back, loaded.settings, "the Files job reads what start-up decided");
        let (again, _) = load(&path);
        assert_eq!(again.upgrade, Upgrade::Read { predates_v: false, hotkey_resolved_false: false });
        assert!(!again.migrated, "nothing is decided twice");
    }

    #[test]
    fn a_file_that_cannot_be_read_decides_nothing() {
        let folder = temp("unreadable");
        fs::create_dir_all(&folder).unwrap();
        let (loaded, _) = load(&folder);
        assert_eq!(loaded.upgrade, Upgrade::Unknown);
        assert!(!loaded.migrated, "so nothing is written");
        let (missing, note) = load(&folder.with_file_name("none.json"));
        assert_eq!(missing.upgrade, Upgrade::Read { predates_v: false, hotkey_resolved_false: false }, "a new install");
        assert!(note.is_none());
        let broken = temp("broken-upgrade");
        fs::write(&broken, "{ \"Theme\": ").unwrap();
        assert_eq!(load(&broken).0.upgrade, Upgrade::Unknown);
    }

    #[test]
    fn a_stamp_changes_when_the_content_does() {
        let path = temp("stamp");
        let s1 = replace_at(&path, &AppSettings::default()).unwrap();
        assert_eq!(stamp_of(&path), Some(s1));
        let mut other = AppSettings::default();
        other.theme = "Yellow".into();
        let s2 = replace_at(&path, &other).unwrap();
        assert_ne!(s1.hash, s2.hash);
    }

    #[test]
    fn export_then_import_gives_the_same_settings() {
        let path = temp("export").with_file_name("exported.json");
        let mut s = AppSettings::default();
        s.theme = "Orange".into();
        s.auto_copy = true;
        s.record_sound = "Both".into();
        export_to(&s, &path).unwrap();
        assert_eq!(import_from(&path).unwrap(), s);
        fs::write(&path, "").unwrap();
        assert!(import_from(&path).is_err(), "an empty file is refused");
    }

    #[test]
    fn an_old_export_moves_to_mono_on_import() {
        let path = temp("look").with_file_name("old-export.json");
        fs::write(&path, "{ \"Theme\": \"Green\" }").unwrap();
        assert_eq!(import_from(&path).unwrap().theme, "Mono");
    }

    #[test]
    fn state_round_trips_and_a_missing_file_is_nothing_remembered() {
        let path = temp("state").with_file_name(snapflare_core::brand::STATE_FILE);
        let s = AppState {
            last_region: Some([-1920, 0, 800, 600]),
            last_update_check: Some(1_800_000_000),
            last_update_error: Some("timed out".into()),
            latest_known: Some(KnownRelease { tag: "v1.8.0".into(), date: "2026-11-30".into(), notes: "# New\n".into(), windows_floor: Some(19045) }),
            latest_asset: Some(KnownAsset { url: "https://dl.example/Snapflare.msi".into(), sha256: None, size: Some(9), tag: "v1.8.0".into() }),
            update_attempt: Some(UpdateAttempt { tag: "v1.8.0".into(), kind: "msi".into(), at: 1_800_000_100 }),
            ..AppState::default()
        };
        save_state(&s, &path).unwrap();
        assert_eq!(load_state(&path), s);
        assert_eq!(load_state(&path.with_file_name("missing.json")), AppState::default());
    }
}
