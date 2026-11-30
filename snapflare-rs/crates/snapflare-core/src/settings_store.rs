//! `settings.json` on disk is the one truth; every change is a patch.
//!
//! Several things hold a copy of the settings: the tray, the Settings window,
//! an open capture editor. Saving a whole copy wrote back whatever that copy
//! had gone stale on (the editor once undid a Settings change, a tray save
//! once dropped a mode picked a second earlier). So nothing saves a whole
//! copy any more. Each holder sends only what it changed, as a [`Patch`],
//! and the `Files` worker applies it to the file as it is on disk right now,
//! then writes the result. Holders then take the result as their new copy.
//!
//! A patch holds whole top-level keys, except that a key holding a map
//! (`ToolStyles`) holds only the entries that changed, each entry whole. Two
//! holders changing different tools' styles therefore never undo each other.
//!
//! A file that doesn't parse (a hand edit in progress) is never written
//! over: the worker refuses and the caller keeps the patch for later.
//!
//! This module is the pure part; the reads and writes are the workers'
//! `settings_file`.

use std::io;
use std::time::SystemTime;

use serde_json::{Map, Value};

use crate::settings::AppSettings;

/// Keys and values that differ, ready to apply to any copy.
pub type Patch = Map<String, Value>;

/// What a file on disk looked like when it was last read or written, so a
/// change by anything else (a hand edit, a restored backup with an older
/// date) is noticed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    pub modified: Option<SystemTime>,
    pub len: u64,
    pub hash: u64,
}

#[derive(Debug)]
pub enum StoreError {
    /// The file is there but isn't valid settings; the message names the
    /// line. Nothing was written.
    Unparsable(String),
    Io(io::Error),
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StoreError::Unparsable(e) => write!(f, "settings.json couldn't be read ({e})"),
            StoreError::Io(e) => write!(f, "settings.json couldn't be saved ({e})"),
        }
    }
}

/// What the one parse of a settings file at start-up gives.
#[derive(Debug, Clone, PartialEq)]
pub struct Loaded {
    pub settings: AppSettings,
    /// A stored value moved to its new form, an upgrader's recording keys
    /// were decided, or a retired key was there: the caller saves, so the
    /// file holds the decision and no reader meets "absent" again.
    pub migrated: bool,
    /// The FFmpeg an upgrader chose in Settings (`FfmpegPath`), which
    /// Snapflare no longer uses; said once, since the save drops the key.
    pub ffmpeg_path_dropped: Option<String>,
    pub upgrade: Upgrade,
}

/// What the parse learned about a file from before recording's settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Upgrade {
    /// Read: `predates_v` when it had no `RecordArea` (the one-monitor
    /// notice is then pending); `hotkey_resolved_false` when it had no
    /// `RecordHotkeyFollowsSound` and its saved sound was not None, so the
    /// record hotkey now records no sound until the person chooses (that
    /// notice is pending too). No file at all is a new install: both false.
    Read { predates_v: bool, hotkey_resolved_false: bool },
    /// The file could not be read: nothing is decided and nothing written.
    Unknown,
}

/// The settings in `text`, read the way start-up reads them: the typed
/// parse with its value migrations, then the raw keys (the upgrader's
/// recording keys decided, a retired `FfmpegPath` dropped). An error names
/// the line, as [`AppSettings::parse`] does.
pub fn from_raw(text: &str) -> Result<Loaded, String> {
    let (mut settings, migrated) = AppSettings::parse_migrating(text)?;
    let (upgrade, decided, ffmpeg_path_dropped, dropped) = resolve(text, &mut settings)?;
    Ok(Loaded { settings, migrated: migrated || decided || dropped, ffmpeg_path_dropped, upgrade })
}

/// The settings exactly as stored, with no value moved to a new form (what a
/// patch lands on, so a migration never reaches the file by the way), but
/// with an upgrader's recording keys decided as [`from_raw`] decides them, so
/// the first write holds them.
pub fn stored(text: &str) -> Result<AppSettings, String> {
    let mut settings = AppSettings::parse_raw(text)?;
    resolve(text, &mut settings)?;
    Ok(settings)
}

/// The raw keys' part of the one parse: decides an upgrader's recording keys
/// on `s` and drops `FfmpegPath` from its kept keys. Gives the upgrade, whether
/// anything was decided, the dropped FFmpeg path (when not blank) and whether
/// the key was there at all.
fn resolve(text: &str, s: &mut AppSettings) -> Result<(Upgrade, bool, Option<String>, bool), String> {
    let raw: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let absent = |key: &str| raw.get(key).map_or(true, Value::is_null);
    let predates_v = absent("RecordArea");
    let hotkey_absent = absent("RecordHotkeyFollowsSound");
    let mut hotkey_resolved_false = false;
    if hotkey_absent {
        let sound = s.record_sound.trim().to_ascii_lowercase();
        let silent = !matches!(sound.as_str(), "mic" | "pc" | "system" | "both");
        s.record_hotkey_follows_sound = Some(silent);
        if !silent {
            s.record_hotkey_notice_pending = true;
            hotkey_resolved_false = true;
        }
    }
    if predates_v { s.record_area_notice_pending = true; }
    let ffmpeg = s.extra.remove("FfmpegPath");
    let dropped = ffmpeg.as_ref().and_then(Value::as_str).map(str::trim).filter(|p| !p.is_empty()).map(str::to_owned);
    let upgrade = Upgrade::Read { predates_v, hotkey_resolved_false };
    Ok((upgrade, predates_v || hotkey_absent, dropped, ffmpeg.is_some()))
}

fn to_value(s: &AppSettings) -> Map<String, Value> {
    match serde_json::to_value(s) {
        Ok(Value::Object(m)) => m,
        _ => Map::new(),
    }
}

/// What changed from `base` to `new`.
pub fn diff(base: &AppSettings, new: &AppSettings) -> Patch {
    let (a, b) = (to_value(base), to_value(new));
    let mut out = Patch::new();
    for (key, nv) in &b {
        let ov = a.get(key);
        if ov == Some(nv) { continue; }
        match (ov, nv) {
            (Some(Value::Object(om)), Value::Object(nm)) => {
                let mut entries = Map::new();
                for (k, v) in nm {
                    if om.get(k) != Some(v) { entries.insert(k.clone(), v.clone()); }
                }
                if !entries.is_empty() { out.insert(key.clone(), Value::Object(entries)); }
            }
            _ => { out.insert(key.clone(), nv.clone()); }
        }
    }
    out
}

/// Every key of `s`: a patch that makes any file exactly `s` (an import
/// waiting to be written).
pub fn whole(s: &AppSettings) -> Patch { to_value(s) }

/// Merge two patches; `later` wins key by key (and entry by entry).
pub fn merge(into: &mut Patch, later: Patch) {
    for (k, v) in later {
        match (into.get_mut(&k), v) {
            (Some(Value::Object(a)), Value::Object(b)) => { for (ek, ev) in b { a.insert(ek, ev); } }
            (_, v) => { into.insert(k, v); }
        }
    }
}

/// `patch` applied to `base`, key by key. A key whose value would not make
/// valid settings is left out and named in the second value.
pub fn apply(base: &AppSettings, patch: &Patch) -> (AppSettings, Vec<String>) {
    let mut cur = to_value(base);
    let mut refused = Vec::new();
    for (key, v) in patch {
        let mut candidate = cur.clone();
        match (candidate.get_mut(key), v) {
            (Some(Value::Object(a)), Value::Object(b)) => { for (ek, ev) in b { a.insert(ek.clone(), ev.clone()); } }
            _ => { candidate.insert(key.clone(), v.clone()); }
        }
        if serde_json::from_value::<AppSettings>(Value::Object(candidate.clone())).is_ok() {
            cur = candidate;
        } else {
            refused.push(key.clone());
        }
    }
    let mut out: AppSettings = serde_json::from_value(Value::Object(cur)).unwrap_or_else(|_| base.clone());
    out.clamp();
    (out, refused)
}

/// A stamp's hash of the file's bytes. FNV-1a: stable across runs, enough
/// to tell two versions apart.
pub fn hash(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes { h ^= *b as u64; h = h.wrapping_mul(0x0000_0100_0000_01b3); }
    h
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::ToolStyle;
    use crate::tool::Tool;

    #[test]
    fn a_patch_holds_only_what_changed() {
        let a = AppSettings::default();
        let mut b = a.clone();
        b.theme = "Orange".into();
        b.set_tool_style(Tool::Arrow, ToolStyle { color_argb: 1, thickness: 5.0 });
        let p = diff(&a, &b);
        assert_eq!(p.keys().collect::<Vec<_>>(), vec!["Theme", "ToolStyles"]);
        assert_eq!(p["ToolStyles"].as_object().unwrap().keys().collect::<Vec<_>>(), vec!["Arrow"]);
        assert!(diff(&a, &a).is_empty());
    }

    #[test]
    fn a_bad_key_is_refused_alone() {
        let mut p = Patch::new();
        p.insert("AutoCopy".into(), Value::String("yes".into()));
        p.insert("Theme".into(), Value::String("Cyan".into()));
        let (s, refused) = apply(&AppSettings::default(), &p);
        assert_eq!(refused, vec!["AutoCopy".to_owned()]);
        assert_eq!(s.theme, "Cyan");
    }

    #[test]
    fn an_upgraders_chosen_ffmpeg_is_named_once_and_its_key_saved_away() {
        let custom = include_str!("../testdata/settings-1.6.2-custom.json");
        let loaded = from_raw(custom).unwrap();
        assert_eq!(loaded.ffmpeg_path_dropped.as_deref(), Some("C:\\Tools\\ffmpeg.exe"));
        assert!(loaded.migrated, "the save writes the file without the key");
        let saved = serde_json::to_string_pretty(&loaded.settings).unwrap();
        assert!(!saved.contains("FfmpegPath"), "{saved}");
        let again = from_raw(&saved).unwrap();
        assert_eq!(again.ffmpeg_path_dropped, None, "the notice shows once");
        assert!(!again.migrated);
        let blank = from_raw("{ \"FfmpegPath\": \"  \", \"LookVersion\": 2, \"RecordArea\": \"Monitor\", \
            \"RecordHotkeyFollowsSound\": true }").unwrap();
        assert_eq!(blank.ffmpeg_path_dropped, None, "an empty choice says nothing");
        assert!(blank.migrated, "but the key still goes");
        assert!(from_raw("{ \"AutoCopy\": \"yes\" }").unwrap_err().contains("line 1"));
    }

    /// A file from before recording's settings (a literal 1.6.2 file: it
    /// holds no recording key, as 1.7.1's did not) with each saved sound.
    #[test]
    fn an_upgraders_record_hotkey_keeps_its_sound_off_until_chosen() {
        let custom = include_str!("../testdata/settings-1.6.2-custom.json");
        for (sound, follows) in [("Both", false), ("Mic", false), ("PC", false), ("None", true)] {
            let text = custom.replace("\"RecordSound\": \"Both\"", &format!("\"RecordSound\": \"{sound}\""));
            let loaded = from_raw(&text).unwrap();
            let s = &loaded.settings;
            assert_eq!(loaded.upgrade, Upgrade::Read { predates_v: true, hotkey_resolved_false: !follows }, "{sound}");
            assert_eq!(s.record_hotkey_follows_sound, Some(follows), "{sound}");
            assert_eq!(s.record_hotkey_notice_pending, !follows, "{sound}");
            assert!(s.record_area_notice_pending, "{sound}: the one-monitor notice waits");
            assert!(loaded.migrated, "{sound}: the save writes the decision");
            // Saved and read again, nothing is decided twice.
            let again = from_raw(&serde_json::to_string_pretty(s).unwrap()).unwrap();
            assert_eq!(again.upgrade, Upgrade::Read { predates_v: false, hotkey_resolved_false: false });
            assert_eq!(&again.settings, s);
            assert!(!again.migrated);
        }
        // Every new value a pre-recording file loads with.
        let s = from_raw(custom).unwrap().settings;
        assert_eq!(s.record_format(), crate::settings::RecordFormat::Gif, "its GIF choice stays");
        assert_eq!((s.record_area.as_str(), s.record_fps, s.record_size.as_str()), ("Monitor", 60, "Source"));
        assert_eq!((s.record_quality.as_str(), s.record_encoder.as_str(), s.record_container.as_str()), ("Balanced", "Auto", "MP4"));
        assert_eq!((s.record_gif_fps, s.record_gif_width, s.record_audio_kbps, s.record_countdown), (15, 1280, 160, 0));
        assert_eq!((s.record_mic_id.as_str(), s.record_mic_name.as_str()), ("", ""));
        assert!(!s.record_tracks && !s.record_clicks && s.record_cursor);
        assert!(s.extra.is_empty());
    }

    #[test]
    fn a_patch_lands_with_the_upgraders_decision_but_no_migration() {
        let s = stored("{ \"RecordSound\": \"Mic\", \"Theme\": \"Pink\" }").unwrap();
        assert_eq!(s.theme, "Pink", "no value migration");
        assert_eq!(s.record_hotkey_follows_sound, Some(false));
        assert!(s.record_hotkey_notice_pending && s.record_area_notice_pending);
        let later = stored("{ \"RecordSound\": \"Mic\", \"RecordArea\": \"All\", \"RecordHotkeyFollowsSound\": true }").unwrap();
        assert_eq!(later.record_hotkey_follows_sound, Some(true), "a decided file keeps its choice");
        assert!(!later.record_hotkey_notice_pending && !later.record_area_notice_pending);
    }

    #[test]
    fn merged_patches_keep_the_later_value_and_every_entry() {
        let a = AppSettings::default();
        let mut b = a.clone();
        b.set_tool_style(Tool::Pen, ToolStyle { color_argb: 1, thickness: 1.0 });
        b.theme = "Green".into();
        let mut c = a.clone();
        c.set_tool_style(Tool::Arrow, ToolStyle { color_argb: 2, thickness: 2.0 });
        c.theme = "Cyan".into();
        let mut p = diff(&a, &b);
        merge(&mut p, diff(&a, &c));
        let (s, _) = apply(&a, &p);
        assert_eq!(s.theme, "Cyan");
        assert_eq!(s.tool_style(Tool::Pen).color_argb, 1);
        assert_eq!(s.tool_style(Tool::Arrow).color_argb, 2);
    }
}
