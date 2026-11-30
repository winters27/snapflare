//! Moving in from Frame Fang: the folders the move works between, what it
//! did, and the text edit that turns Frame Fang's own sign-in entry off. The
//! copies, probes and marker run at start-up, in the `snapflare` binary's
//! `startup::migrate`.

use std::path::PathBuf;

use crate::brand;

/// The four folders the move works between. Tests pass temp folders.
#[derive(Debug, Clone)]
pub struct Folders {
    pub new_config: PathBuf,
    pub new_cache: PathBuf,
    pub old_config: Option<PathBuf>,
    pub old_cache: Option<PathBuf>,
}

impl Folders {
    /// The real folders of this user, or `None` without a home folder.
    pub fn of_this_user() -> Option<Folders> {
        Some(Folders {
            new_config: brand::new_config_dir()?,
            new_cache: brand::new_cache_dir()?,
            old_config: brand::old_config_dir(),
            old_cache: brand::old_cache_dir(),
        })
    }
}

/// What happened, for the log and the tests.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Report {
    /// Files copied from Frame Fang this run.
    pub copied: Vec<String>,
    /// Files whose copy failed; the session uses Frame Fang's.
    pub failed: Vec<String>,
    /// Recent captures copied, and those skipped after failing twice.
    pub recents_copied: usize,
    pub recents_skipped: usize,
    /// The marker was written this run.
    pub marked: bool,
}

/// Frame Fang's settings.json text with `"StartWithWindows": true` turned to
/// `false`, every other byte kept, so a Frame Fang copy left on the machine
/// stops putting its own sign-in entry back. Only text that parses as an
/// object with that key `true` is changed; `None` otherwise.
pub fn autostart_off(text: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    if value.as_object()?.get("StartWithWindows")?.as_bool() != Some(true) { return None; }
    let key = "\"StartWithWindows\"";
    let mut from = 0;
    while let Some(at) = text[from..].find(key).map(|i| i + from) {
        let rest = &text[at + key.len()..];
        let colon = rest.len() - rest.trim_start().len();
        if rest[colon..].starts_with(':') {
            let after = &rest[colon + 1..];
            let gap = after.len() - after.trim_start().len();
            if after[gap..].starts_with("true") {
                let start = at + key.len() + colon + 1 + gap;
                return Some(format!("{}false{}", &text[..start], &text[start + 4..]));
            }
        }
        from = at + key.len();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turning_off_old_autostart_changes_one_value_only() {
        let pretty = "{\n  \"Theme\": \"Pink\",\n  \"StartWithWindows\"  :   true,\n  \"Note\": \"\\\"StartWithWindows\\\": true\"\n}";
        assert_eq!(autostart_off(pretty).as_deref(),
            Some("{\n  \"Theme\": \"Pink\",\n  \"StartWithWindows\"  :   false,\n  \"Note\": \"\\\"StartWithWindows\\\": true\"\n}"));
        assert_eq!(autostart_off("{\"StartWithWindows\":false}"), None, "already off");
        assert_eq!(autostart_off("{\"Theme\":\"Pink\"}"), None, "no key");
        assert_eq!(autostart_off("[true]"), None, "not an object");
        assert_eq!(autostart_off("{ \"StartWithWindows\": tr"), None, "not JSON");
    }
}
