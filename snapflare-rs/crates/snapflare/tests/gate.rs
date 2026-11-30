#![allow(clippy::disallowed_methods, clippy::disallowed_types, clippy::disallowed_macros,
         reason = "TESTS: an integration test, never part of the app")]
//! The clippy gate's own rules, read from the source: one `clippy.toml`
//! that nothing can replace, the three bans lifted only where they are
//! written down, and threads started only through `start_named`.
//!
//! The gate itself (it must exit 0, with `CLIPPY_CONF_DIR` cleared first):
//! `cargo clippy --workspace --all-targets`.

use std::path::{Path, PathBuf};

/// `snapflare-rs`, the workspace.
fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

/// Every file under `dir`, skipping build output and git.
fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(listing) = std::fs::read_dir(dir) else { return };
    for entry in listing.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() {
            if name != "target" && name != ".git" { walk(&path, out); }
        } else {
            out.push(path);
        }
    }
}

const LINTS: [&str; 3] = ["disallowed_methods", "disallowed_types", "disallowed_macros"];

/// Whether a cargo config names one of the three lints (in `rustflags` or a
/// `[target.*]` table, either spelling).
fn names_a_lint(config: &Path) -> bool {
    let text = std::fs::read_to_string(config).unwrap_or_default().replace('-', "_");
    LINTS.iter().any(|lint| text.contains(lint))
}

/// The cargo configs in `dir/.cargo`.
fn cargo_configs(dir: &Path) -> Vec<PathBuf> {
    ["config", "config.toml"].iter().map(|n| dir.join(".cargo").join(n)).filter(|p| p.is_file()).collect()
}

#[test]
fn one_clippy_toml() {
    let root = workspace();
    let mut files = Vec::new();
    walk(&root, &mut files);
    assert!(files.len() > 100, "only {} files under {}: the walk is broken", files.len(), root.display());
    let configs: Vec<&PathBuf> = files.iter()
        .filter(|p| p.file_name().is_some_and(|n| n == "clippy.toml" || n == ".clippy.toml"))
        .collect();
    assert_eq!(configs, vec![&root.join("clippy.toml")], "the one clippy.toml is snapflare-rs/clippy.toml");
    let replacing: Vec<&PathBuf> = files.iter()
        .filter(|p| p.parent().is_some_and(|d| d.ends_with(".cargo")) && names_a_lint(p))
        .collect();
    assert!(replacing.is_empty(), "a cargo config names the banned lints: {replacing:?}");
    // Clippy and cargo both search upward, and cargo reads its home's config.
    for parent in root.ancestors().skip(1) {
        for name in ["clippy.toml", ".clippy.toml"] {
            assert!(!parent.join(name).exists(), "{} would be read instead", parent.join(name).display());
        }
        for config in cargo_configs(parent) {
            assert!(!names_a_lint(&config), "{} names the banned lints", config.display());
        }
    }
    let home = std::env::var_os("CARGO_HOME").map(PathBuf::from)
        .or_else(|| std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(|h| PathBuf::from(h).join(".cargo")));
    if let Some(home) = home {
        for name in ["config", "config.toml"] {
            let config = home.join(name);
            assert!(!config.is_file() || !names_a_lint(&config), "{} names the banned lints", config.display());
        }
    }
}

/// A source file of ours: its crate's name, its module path in the crate,
/// its path from `snapflare-rs` and its text with `\n` line ends.
struct Source {
    krate: String,
    module: String,
    rel: String,
    text: String,
}

fn sources() -> Vec<Source> {
    let root = workspace();
    let mut files = Vec::new();
    walk(&root.join("crates"), &mut files);
    files.into_iter().filter(|p| p.extension().is_some_and(|e| e == "rs")).map(|p| {
        let rel = p.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
        let mut parts = rel.split('/').skip(1);
        let krate = parts.next().unwrap().replace('-', "_");
        let in_src: Vec<&str> = rel.split('/').skip_while(|s| *s != "src").skip(1).collect();
        let module = in_src.iter()
            .map(|s| s.trim_end_matches(".rs"))
            .filter(|s| !matches!(*s, "lib" | "main" | "mod"))
            .collect::<Vec<_>>()
            .join("::");
        let text = std::fs::read_to_string(&p).unwrap().replace("\r\n", "\n");
        Source { krate, module, rel, text }
    }).collect()
}

impl Source {
    /// Files the bans never apply to: integration tests, build scripts and
    /// test-only files.
    fn exempt(&self) -> bool {
        self.rel.contains("/tests/") || self.rel.ends_with("/build.rs") || self.text.contains("#![cfg(test)]")
    }

    /// The file with its test modules blanked out (each byte but line ends
    /// turned to a space, so offsets stay put): what is left is all that counts.
    fn code(&self) -> String {
        let mut out = self.text.clone().into_bytes();
        let lines: Vec<&str> = self.text.split('\n').collect();
        let mut at = 0;
        let mut blank_until = 0;
        for (i, line) in lines.iter().enumerate() {
            let starts_test = line.starts_with("#[cfg(") && line.contains("test") && {
                let next = lines[i + 1..].iter().find(|l| !l.trim_start().starts_with("#["));
                next.is_some_and(|l| l.starts_with("mod ") || l.starts_with("pub mod "))
            };
            if starts_test && at >= blank_until {
                // From the attribute to the module's closing brace.
                let open = at + self.text[at..].find('{').unwrap_or(0);
                let mut depth = 0;
                let mut end = self.text.len();
                for (j, b) in self.text.as_bytes()[open..].iter().enumerate() {
                    match b {
                        b'{' => depth += 1,
                        b'}' => { depth -= 1; if depth == 0 { end = open + j + 1; break; } }
                        _ => {}
                    }
                }
                for b in &mut out[at..end] { if *b != b'\n' { *b = b' '; } }
                blank_until = end;
            }
            at += line.len() + 1;
        }
        String::from_utf8_lossy(&out).into_owned()
    }
}

/// Every attribute in `code`, with the byte offset just past it.
fn attributes(code: &str) -> Vec<(String, usize)> {
    let mut out = Vec::new();
    let bytes = code.as_bytes();
    let mut i = 0;
    let next = |from: usize| [code[from..].find("#["), code[from..].find("#![")].into_iter().flatten().min();
    while let Some(found) = next(i) {
        let start = i + found;
        let open = start + code[start..].find('[').unwrap();
        let (mut depth, mut j, mut quoted) = (0i32, open, false);
        while j < bytes.len() {
            match bytes[j] {
                b'"' if bytes[j.saturating_sub(1)] != b'\\' => quoted = !quoted,
                b'[' if !quoted => depth += 1,
                b']' if !quoted => { depth -= 1; if depth == 0 { break; } }
                _ => {}
            }
            j += 1;
        }
        out.push((code[start..=j.min(bytes.len() - 1)].to_owned(), j + 1));
        i = j + 1;
    }
    out
}

/// Whether an attribute lifts one of the bans: an `allow` or `expect` (in a
/// `cfg_attr` too) of one of the three lints, or of a group holding them.
fn lifts_a_ban(attr: &str) -> bool {
    if !(attr.contains("allow(") || attr.contains("expect(")) { return false; }
    let words: Vec<&str> = attr.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == ':')).collect();
    words.iter().any(|w| LINTS.iter().any(|l| *w == format!("clippy::{l}"))
        || matches!(*w, "clippy::all" | "clippy::style" | "warnings"))
}

/// The reason string of an attribute.
fn reason(attr: &str) -> &str {
    attr.split_once("reason = \"").map_or("", |(_, r)| r.split('"').next().unwrap_or(""))
}

/// The path of the item the attribute ending at `end` sits on, as
/// `crate::module::[Type::]name`.
fn item_after(src: &Source, code: &str, end: usize) -> String {
    let rest = &code[end..];
    let line = rest.lines()
        .find(|l| { let t = l.trim_start(); !(t.is_empty() || t.starts_with("#[") || t.starts_with("//")) })
        .unwrap_or("");
    let mut words = line.split(|c: char| !(c.is_alphanumeric() || c == '_')).filter(|w| !w.is_empty());
    let name = words.by_ref()
        .skip_while(|w| !matches!(*w, "fn" | "struct" | "enum" | "type" | "const" | "static" | "mod" | "use"))
        .nth(1).unwrap_or("?").to_owned();
    // A method: the type of the `impl` it is in.
    let owner = line.starts_with(' ').then(|| {
        code[..end].lines().rev().find(|l| l.starts_with("impl")).map(|l| {
            let after = l.trim_start_matches("impl");
            let after = if after.starts_with('<') { &after[after.find('>').unwrap() + 1..] } else { after };
            after.split(|c: char| !(c.is_alphanumeric() || c == '_')).find(|w| !w.is_empty()).unwrap_or("?").to_owned()
        })
    }).flatten();
    let mut path = vec![src.krate.clone()];
    if !src.module.is_empty() { path.push(src.module.clone()); }
    path.extend(owner);
    path.push(name);
    path.join("::")
}

#[test]
fn disallowed_lints_are_allowed_only_where_written() {
    // The crate roots that lift the bans for a whole crate, by their first line.
    let crate_roots = [
        ("crates/snapflare-workers/src/lib.rs", "#![allow(", "WORKERS:"),
        ("crates/snapflare/src/main.rs", "#![allow(", "ROOT:"),
        ("crates/snapflare-core/src/lib.rs", "#![cfg_attr(test, allow(", "TESTS:"),
        ("crates/snapflare-platform/src/lib.rs", "#![cfg_attr(test, allow(", "TESTS:"),
        ("crates/snapflare-app/src/lib.rs", "#![cfg_attr(test, allow(", "TESTS:"),
    ];
    let mut wrong = Vec::new();
    let mut not_blocking = Vec::new();
    let mut later = Vec::new();
    let mut rows = 0;
    for src in sources().iter().filter(|s| !s.exempt()) {
        let code = src.code();
        let code = code.as_str();
        for (attr, end) in attributes(code) {
            if !lifts_a_ban(&attr) { continue; }
            let why = reason(&attr);
            let at_root = crate_roots.iter().find(|(file, _, _)| src.rel == *file);
            if let Some((_, form, prefix)) = at_root {
                if code.starts_with(&attr) && attr.starts_with(form) && why.starts_with(prefix) { continue; }
            }
            let item = item_after(src, code, end);
            if !attr.starts_with("#[expect(") {
                wrong.push(format!("{}: {item}: only an expect, not {attr}", src.rel));
            } else if why.starts_with("NOT-BLOCKING:") {
                not_blocking.push(item);
            } else if why.starts_with("PIECE-") || why.starts_with("SLICE-V:") {
                later.push(format!("{item} ({why})"));
            } else if src.rel == "crates/snapflare-app/src/allowlisted.rs" {
                rows += 1;
            } else {
                wrong.push(format!("{}: {item}: {attr}", src.rel));
            }
        }
    }
    assert!(wrong.is_empty(), "the bans are lifted where nothing says they may be: {wrong:#?}");
    not_blocking.sort();
    let mut listed: Vec<String> = snapflare_app::NOT_BLOCKING.iter().map(|s| (*s).to_owned()).collect();
    listed.sort();
    assert_eq!(not_blocking, listed, "the NOT-BLOCKING reasons and the NOT_BLOCKING list differ");
    assert!(rows >= 5, "allowlisted.rs holds the allow-list rows, found {rows}");
    println!("allow-list rows: {rows}; waits a later piece moves: {}", later.len());
    for item in &later { println!("  {item}"); }
}

/// Files that may start a thread themselves, each with why.
const THREAD_EXCEPTIONS: &[(&str, &str)] = &[
    ("crates/snapflare-platform/src/wake.rs", "start_named, the one thread start"),
    ("crates/snapflare-platform/src/hotkey_portal.rs", "Linux (frozen): the GlobalShortcuts portal thread"),
    ("crates/snapflare-workers/src/recorder_wayland.rs", "Linux (frozen): the ScreenCast session's threads"),
    ("crates/snapflare-workers/src/recorder_macos_audio.rs", "macOS (frozen): the system sound capture thread"),
    ("crates/snapflare-workers/src/ocr.rs", "the --ocr child's strip readers (a child process has no pool) and Linux's tesseract pipes (frozen)"),
    ("crates/snapflare-workers/src/launch.rs", "the --shell-open child's own 30 s bound (a child process has no pool)"),
];

#[test]
fn threads_start_only_through_start_named() {
    let mut found = Vec::new();
    for src in sources().iter().filter(|s| !s.exempt()) {
        let code = src.code();
        let lines: Vec<&str> = code.lines().map(|l| l.split("//").next().unwrap_or("")).collect();
        for (i, line) in lines.iter().enumerate() {
            let builder = line.contains("thread::Builder::new()")
                && lines[i..lines.len().min(i + 4)].iter().any(|l| l.contains(".spawn("));
            if builder || line.contains("thread::spawn(") || line.contains("thread::scope(") || line.contains("spawn_scoped(") {
                found.push((src.rel.clone(), i + 1));
            }
        }
    }
    let outside: Vec<&(String, usize)> = found.iter()
        .filter(|(rel, _)| !THREAD_EXCEPTIONS.iter().any(|(file, _)| file == rel))
        .collect();
    assert!(outside.is_empty(), "threads started outside start_named: {outside:?}");
    for (file, why) in THREAD_EXCEPTIONS {
        assert!(found.iter().any(|(rel, _)| rel == file), "{file} ({why}) starts no thread now: drop it from the list");
    }
    let named = found.iter().filter(|(rel, _)| rel == "crates/snapflare-platform/src/wake.rs").count();
    assert_eq!(named, 1, "platform's wake.rs starts its one thread in start_named");
}

/// Whether a body's first statement (comments passed over) is the panic
/// wrap.
fn starts_with_wrap(body: &str) -> bool {
    let first = body.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with("//")).unwrap_or("");
    first.contains("catch_unwind")
}

/// The lines in `code` of each FFI entry whose body does not start with the
/// panic wrap: an `extern "system"` or `extern "C"` fn with a body, and a
/// closure handed to one of wasapi's callback setters (it runs on Windows'
/// own threads).
fn unwrapped_ffi(code: &str) -> Vec<usize> {
    let line_of = |at: usize| code[..at].matches('\n').count() + 1;
    let mut out = Vec::new();
    for pattern in ["extern \"system\" fn ", "extern \"C\" fn "] {
        let mut from = 0;
        while let Some(found) = code[from..].find(pattern) {
            let at = from + found;
            from = at + pattern.len();
            // (a declaration in an `extern` block has no body)
            let Some(open) = code[at..].find(['{', ';']).map(|o| at + o) else { continue };
            if code[open..].starts_with('{') && !starts_with_wrap(&code[open + 1..]) { out.push(line_of(at)); }
        }
    }
    let mut from = 0;
    while let Some(found) = code[from..].find("_callback(move |") {
        let at = from + found;
        let params = at + "_callback(move |".len();
        from = params;
        let Some(close) = code[params..].find('|').map(|c| params + c + 1) else { continue };
        let body = code[close..].trim_start();
        if !starts_with_wrap(body.strip_prefix('{').unwrap_or(body)) { out.push(line_of(at)); }
    }
    out
}

/// A panic never unwinds out through FFI (an abort): every window
/// procedure, hook and enumeration callback, and every closure Windows'
/// sound calls back, wraps its body in `catch_unwind` first and answers a
/// safe default (RECORDING-SLICE 4.13, PLAN 3.9 X5).
#[test]
fn every_ffi_entry_catches_its_panic_first() {
    // What must fail, and what must pass.
    assert_eq!(unwrapped_ffi("extern \"system\" fn p(h: HWND) -> LRESULT {\n    unsafe { DefWindowProcW(h, 0, w, l) }\n}"), [1]);
    assert_eq!(unwrapped_ffi("\n\ncalls.set_device_added_callback(move |_id| { poke(); });"), [3]);
    assert!(unwrapped_ffi("unsafe extern \"system\" fn p(h: HWND) {\n    // why\n    let _ = catch_unwind(AssertUnwindSafe(|| go(h)));\n}").is_empty());
    assert!(unwrapped_ffi("calls.set_device_added_callback(move |_id| { let _ = std::panic::catch_unwind(poke); });").is_empty());
    assert!(unwrapped_ffi("type Proc = Option<unsafe extern \"system\" fn(HWND) -> LRESULT>;").is_empty());
    assert!(unwrapped_ffi("unsafe extern \"system\" { fn GetTickCount() -> u32; }").is_empty());
    let (mut bad, mut seen) = (Vec::new(), 0);
    for src in sources().iter().filter(|s| !s.exempt()) {
        let code = src.code();
        seen += code.matches("extern \"system\" fn ").count();
        bad.extend(unwrapped_ffi(&code).into_iter().map(|line| format!("{}:{line}", src.rel)));
    }
    assert!(seen >= 8, "only {seen} found: the search is broken");
    assert!(bad.is_empty(), "a panic here would unwind through FFI and abort: {bad:?}");
}
