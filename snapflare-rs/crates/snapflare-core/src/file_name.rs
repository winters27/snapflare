//! How saved screenshots and recordings are named.
//!
//! A pattern is text with tokens in braces, set in Settings (three presets)
//! or by hand in `settings.json` (`FileNamePattern`):
//!
//! | Token | Gives |
//! | --- | --- |
//! | `{yyyy}` `{MM}` `{dd}` `{HH}` `{mm}` `{ss}` | the parts of the date and time |
//! | `{date}` | `2026-11-19` |
//! | `{time}` | `11-42-07` |
//! | `{app}` | the app whose window was captured, else nothing |
//! | `{title}` | that window's title, else nothing |
//! | `{w}` `{h}` | the picture's size in pixels |
//! | `{n}` | the first number that gives a free name in the folder |
//!
//! Unknown tokens stay as written. The result is cleaned for every file
//! system Snapflare runs on: characters Windows refuses are dropped, the
//! separators an empty token leaves behind are collapsed, and an empty
//! result falls back to the default pattern.
//!
//! The workers' `files::claim` then creates the file with `create_new`, trying
//! each [`candidate`] in turn, so a name is never written over: two captures
//! in one second become `name` and `name (2)`.

use chrono::{DateTime, Datelike, Local, Timelike};

/// The default name: `snapflare_20261119_114207`. Frame Fang's default,
/// `framefang_...` ([`crate::brand::old::DEFAULT_PATTERN`]), becomes this when
/// its settings load; a pattern someone typed is kept as it is.
pub const DEFAULT_PATTERN: &str = "snapflare_{yyyy}{MM}{dd}_{HH}{mm}{ss}";

/// Settings' three presets, in chip order: (chip word, pattern).
pub const PRESETS: [(&str, &str); 3] = [
    ("Snapflare", DEFAULT_PATTERN),
    ("DATE", "{date} {time}"),
    ("APP + DATE", "{app} {date} {time}"),
];

/// Longest name (without extension) a pattern may give.
pub const MAX_LEN: usize = 120;

/// What a name can be built from. Missing facts are empty strings or 0.
#[derive(Debug, Clone)]
pub struct NameFacts {
    pub now: DateTime<Local>,
    pub app: String,
    pub title: String,
    pub w: u32,
    pub h: u32,
}

impl NameFacts {
    /// Only the time: full-screen captures, recordings, anything without a
    /// window behind it.
    pub fn at(now: DateTime<Local>, w: u32, h: u32) -> NameFacts {
        NameFacts { now, app: String::new(), title: String::new(), w, h }
    }
}

/// The preset `pattern` is, if any (by index into [`PRESETS`]).
pub fn preset_index(pattern: &str) -> Option<usize> {
    PRESETS.iter().position(|(_, p)| *p == pattern)
}

/// `pattern` with its tokens filled in and cleaned, for name number `n`
/// (`{n}` gives `n`; a pattern without `{n}` ignores it).
pub fn render_numbered(pattern: &str, f: &NameFacts, n: u32) -> String {
    let d = f.now;
    let mut out = String::with_capacity(pattern.len() + 16);
    let mut rest = pattern;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else {
            out.push_str(&rest[open..]);
            rest = "";
            break;
        };
        let token = &after[..close];
        let value = match token {
            "yyyy" => Some(format!("{:04}", d.year())),
            "MM" => Some(format!("{:02}", d.month())),
            "dd" => Some(format!("{:02}", d.day())),
            "HH" => Some(format!("{:02}", d.hour())),
            "mm" => Some(format!("{:02}", d.minute())),
            "ss" => Some(format!("{:02}", d.second())),
            "date" => Some(format!("{:04}-{:02}-{:02}", d.year(), d.month(), d.day())),
            "time" => Some(format!("{:02}-{:02}-{:02}", d.hour(), d.minute(), d.second())),
            "app" => Some(f.app.clone()),
            "title" => Some(f.title.clone()),
            "w" => Some(f.w.to_string()),
            "h" => Some(f.h.to_string()),
            "n" => Some(n.to_string()),
            _ => None,
        };
        match value {
            Some(v) => out.push_str(&v),
            None => { out.push('{'); out.push_str(token); out.push('}'); }
        }
        rest = &after[close + 1..];
    }
    out.push_str(rest);
    let clean = sanitize(&out);
    if clean.is_empty() && pattern != DEFAULT_PATTERN {
        return render_numbered(DEFAULT_PATTERN, f, n);
    }
    clean
}

/// `pattern` rendered for the first name number.
pub fn render(pattern: &str, f: &NameFacts) -> String {
    render_numbered(pattern, f, 1)
}

/// Whether `pattern` numbers its names itself.
pub fn has_counter(pattern: &str) -> bool {
    pattern.contains("{n}")
}

/// A name every file system accepts.
pub fn sanitize(s: &str) -> String {
    const SEPARATORS: [char; 3] = [' ', '_', '-'];
    // A run of one separator (two spaces left by an empty `{app}`) becomes
    // one; separators at either end go.
    let mut out = String::with_capacity(s.len());
    let mut prev: Option<char> = None;
    for c in s.chars() {
        if c.is_control() || matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
            continue;
        }
        if SEPARATORS.contains(&c) && (prev == Some(c) || prev.is_none()) {
            continue;
        }
        out.push(c);
        prev = Some(c);
    }
    let mut out: String = out.trim_end_matches(|c: char| SEPARATORS.contains(&c) || c == '.').to_owned();
    if out.chars().count() > MAX_LEN {
        out = out.chars().take(MAX_LEN).collect();
        out = out.trim_end_matches(|c: char| SEPARATORS.contains(&c) || c == '.').to_owned();
    }
    let stem = out.split('.').next().unwrap_or("").to_ascii_uppercase();
    const RESERVED: [&str; 22] = [
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9",
        "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    if RESERVED.contains(&stem.as_str()) { out.push('_'); }
    out
}

/// How many names a claim tries before it gives up.
pub const CLAIM_TRIES: u32 = 9999;

/// The stem of a claim's try `i` (from 1): with `{n}` the number counts up
/// from 1; without it the name gets ` (2)`, ` (3)` ... when taken.
pub fn candidate(pattern: &str, facts: &NameFacts, i: u32) -> String {
    let counted = if has_counter(pattern) { Some(render_numbered(pattern, facts, i)) } else { None };
    // A name cut to the length limit can lose its `{n}`; then the
    // number goes on the end like an unnumbered name's.
    match counted {
        Some(s) if i == 1 || s != render_numbered(pattern, facts, i - 1) => s,
        _ if i == 1 => render(pattern, facts),
        _ => format!("{} ({i})", render(pattern, facts)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn facts() -> NameFacts {
        NameFacts {
            now: Local.with_ymd_and_hms(2026, 11, 19, 11, 42, 7).unwrap(),
            app: "Chrome".into(),
            title: "Docs: notes/1".into(),
            w: 1280,
            h: 720,
        }
    }

    #[test]
    fn the_default_renders_the_old_name() {
        assert_eq!(render(DEFAULT_PATTERN, &facts()), "snapflare_20261119_114207");
        assert_eq!(render("{date} {time}", &facts()), "2026-11-19 11-42-07");
        assert_eq!(render("{app} {date} {time}", &facts()), "Chrome 2026-11-19 11-42-07");
        assert_eq!(render("{w}x{h}", &facts()), "1280x720");
    }

    #[test]
    fn empty_tokens_leave_no_stray_separators() {
        let mut f = facts();
        f.app.clear();
        f.title.clear();
        assert_eq!(render("{app} {date} {time}", &f), "2026-11-19 11-42-07");
        assert_eq!(render("{date} - {app}", &f), "2026-11-19");
        assert_eq!(render("{date}_{app}_{title}", &f), "2026-11-19");
        assert_eq!(render("{date} {app} {time}", &f), "2026-11-19 11-42-07");
        assert_eq!(render("{date} - {app}", &facts()), "2026-11-19 - Chrome", "a chosen dash stays");
        assert_eq!(render("{app}", &f), "snapflare_20261119_114207", "empty falls back to the default");
    }

    #[test]
    fn illegal_characters_and_reserved_names_are_cleaned() {
        assert_eq!(render("{title}", &facts()), "Docs notes1");
        assert_eq!(sanitize("a:b*c?d\"e<f>g|h\\i/j"), "abcdefghij");
        assert_eq!(sanitize("  name.  "), "name");
        assert_eq!(sanitize("CON"), "CON_");
        assert_eq!(sanitize("nul.txt"), "nul.txt_");
        assert_eq!(sanitize(&"x".repeat(200)).len(), MAX_LEN);
        assert_eq!(render("{nope} {date}", &facts()), "{nope} 2026-11-19", "unknown tokens stay");
        assert_eq!(render("half {date", &facts()), "half {date");
    }

    #[test]
    fn presets_are_found_by_pattern() {
        assert_eq!(preset_index(DEFAULT_PATTERN), Some(0));
        assert_eq!(preset_index("{date} {time}"), Some(1));
        assert_eq!(preset_index("mine {n}"), None);
    }
}
