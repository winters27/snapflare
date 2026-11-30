//! Nothing a person sees still says Frame Fang, except where the old name is
//! the point: finding and moving what Frame Fang left behind, history
//! sentences, the FFmpeg asset's published name and old test fixtures. Every
//! such file is listed here with why; the list shrinks as the rename ends.
//! The repository's address is `winters27/snapflare` (`brand::REPO`).
//!
//! Also the source rules that keep every reader and writer of a file on the
//! one path decided at start-up.

#![cfg(test)]

use std::path::{Path, PathBuf};

/// Files that may name Frame Fang, by path from the repository root.
const ALLOWED: &[(&str, &str)] = &[
    (".github/workflows/release.yml", "falls back to the first FFmpeg build's zip by its published name"),
    (".github/workflows/ffmpeg.yml", "names the first FFmpeg build's zip"),
    ("ARCHITECTURE.md", "says how Frame Fang's files move over"),
    ("NOTICE", "says Snapflare was Frame Fang"),
    ("snapflare-rs/wix/main.wxs", "the UpgradeCode Frame Fang's MSIs share"),
    ("snapflare-rs/crates/snapflare-core/src/brand.rs", "brand::old"),
    ("snapflare-rs/crates/snapflare-core/src/migrate.rs", "the folders Frame Fang's files move between"),
    ("snapflare-rs/crates/snapflare/src/startup/migrate.rs", "moves Frame Fang's files"),
    ("snapflare-rs/crates/snapflare-core/src/install_channel.rs", "packages installed under the old name"),
    ("snapflare-rs/crates/snapflare-core/src/settings.rs", "loads Frame Fang's settings files"),
    ("snapflare-rs/crates/snapflare-core/src/file_name.rs", "Frame Fang's default name pattern moves"),
    ("snapflare-rs/crates/snapflare-core/src/text.rs", "a measured fixture sentence"),
    ("snapflare-rs/crates/snapflare-core/src/lib.rs", "names the migrate module's job"),
    ("snapflare-rs/crates/snapflare-core/src/hotkeys.rs", "a ShareX settings fixture"),
    ("snapflare-rs/crates/snapflare-core/src/app_state.rs", "a Frame Fang 1.7.1 state file (test)"),
    ("snapflare-rs/crates/snapflare-workers/src/settings_file.rs", "Frame Fang's file-name pattern is never written back (test)"),
    ("snapflare-rs/crates/snapflare-app/src/tray_loop/app/prefs.rs", "says a running Frame Fang holds the shortcut"),
    ("snapflare-rs/crates/snapflare-workers/src/tray_promotion.rs", "finds Frame Fang's tray icon on the taskbar"),
    ("snapflare-rs/crates/snapflare-core/testdata/settings-1.6.2-default.json", "a Frame Fang 1.6.2 file"),
    ("snapflare-rs/crates/snapflare-workers/src/instance/frame_fang.rs", "takes Frame Fang's lock"),
    ("snapflare-rs/crates/snapflare-app/src/allowlisted.rs", "asks whether a Frame Fang holds its lock"),
    ("snapflare-rs/crates/snapflare-workers/src/child_guard.rs", "reaps Frame Fang's recorder"),
    ("snapflare-rs/crates/snapflare-workers/src/autostart.rs", "moves Frame Fang's sign-in entry"),
    ("snapflare-rs/crates/snapflare-workers/src/leftovers.rs", "Frame Fang's leftovers"),
    ("snapflare-rs/crates/snapflare/src/startup/mod.rs", "start-up duties for Frame Fang upgraders"),
    ("snapflare-rs/crates/snapflare/src/startup/settings.rs", "moves Frame Fang's sign-in entry"),
    ("snapflare-rs/crates/snapflare/src/startup/toast_identity.rs", "keeps a Frame Fang toast switch"),
    ("snapflare-rs/crates/snapflare-app/src/tray_loop.rs", "Frame Fang's folder while its lock is held"),
    ("snapflare-rs/crates/snapflare-app/src/tray_loop/app.rs", "Frame Fang's folder while its lock is held"),
    ("snapflare-rs/crates/snapflare-app/src/tray_loop/app/driver.rs", "Frame Fang's icon on the taskbar"),
    ("snapflare-rs/crates/snapflare-workers/src/gif_work.rs", "sweeps Frame Fang's GIF work"),
    ("snapflare-rs/crates/snapflare/src/startup/install_source.rs", "a Homebrew cask from before the rename"),
    ("snapflare-rs/crates/snapflare-app/src/brand_scan.rs", "this list"),
];

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..").canonicalize().unwrap()
}

/// Every text file under `dir`, skipping build output, git and agent folders
/// and the release notes (history).
fn walk(dir: &Path, root: &Path, out: &mut Vec<(String, String)>) {
    let Ok(listing) = std::fs::read_dir(dir) else { return };
    for entry in listing.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() {
            // snapflare-rs/dist is where release steps stage builds; the
            // top-level dist/ holds packaging sources and is scanned.
            let build_output = name == "dist" && path.parent().is_some_and(|p| p.ends_with("snapflare-rs"));
            let skip = matches!(name.as_str(), "target" | ".git" | ".claude" | "release-notes") || build_output;
            if !skip { walk(&path, root, out); }
            continue;
        }
        // A worktree's `.git` is a file pointing at the main repository.
        if name == ".git" { continue; }
        let Ok(bytes) = std::fs::read(&path) else { continue };
        if bytes.iter().take(4096).any(|&b| b == 0) { continue; }
        let rel = path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
        out.push((rel, String::from_utf8_lossy(&bytes).into_owned()));
    }
}

fn mentions_old_name(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("framefang") || lower.contains("frame fang")
}

#[test]
fn only_listed_files_name_frame_fang() {
    let root = repo_root();
    let mut files = Vec::new();
    walk(&root, &root, &mut files);
    assert!(files.len() >= 140, "only {} files found under {}: the walk is broken", files.len(), root.display());
    let offenders: Vec<&str> = files.iter()
        .filter(|(rel, text)| mentions_old_name(text) && !ALLOWED.iter().any(|(p, _)| p == rel))
        .map(|(rel, _)| rel.as_str())
        .collect();
    assert!(offenders.is_empty(), "these files still say Frame Fang: {offenders:#?}");
    // A listed file that no longer names it should leave the list.
    for (path, why) in ALLOWED {
        let text = files.iter().find(|(rel, _)| rel == path).map(|(_, t)| t.as_str());
        assert!(text.is_some_and(mentions_old_name), "{path} ({why}) no longer names Frame Fang: drop it from the list");
    }
}

#[test]
fn file_and_folder_names_are_only_found_through_brand() {
    let root = repo_root().join("snapflare-rs/crates");
    let mut files = Vec::new();
    walk(&root, &root, &mut files);
    let mut offenders = Vec::new();
    for (rel, text) in files.iter().filter(|(rel, _)| rel.ends_with(".rs")) {
        if rel.ends_with("core/src/brand.rs") || rel.ends_with("app/src/brand_scan.rs") { continue; }
        // Tests write their expected paths out (temp folders); only the code
        // before a file's test module counts.
        let normal = text.replace("\r\n", "\n");
        let code = normal.find("#[cfg(test)]\nmod").map_or(normal.as_str(), |at| &normal[..at]);
        for needle in ["\"settings.json\"", "\"state.json\"", "ProjectDirs::from"] {
            if code.contains(needle) { offenders.push(format!("{rel}: {needle}")); }
        }
        // The constants that replaced the literals: only where paths are
        // decided (brand, migrate) and handed out (start-up).
        let decides = ["core/src/migrate.rs", "snapflare/src/startup/migrate.rs", "snapflare/src/startup/mod.rs",
                       "snapflare/src/startup/settings.rs"]
            .iter().any(|f| rel.ends_with(f));
        for needle in ["::SETTINGS_FILE", "::STATE_FILE"] {
            if code.contains(needle) && !decides { offenders.push(format!("{rel}: {needle}")); }
        }
    }
    assert!(offenders.is_empty(), "go through snapflare_core::brand instead: {offenders:#?}");
}
