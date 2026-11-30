//! "Start with system" in Settings: Snapflare starts when the user signs in.
//!
//! - **Windows:** a "Snapflare" value under the user's
//!   `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`; Windows keeps the
//!   person's on/off switch for it (Settings > Apps > Startup) in
//!   `...\Explorer\StartupApproved\Run` under the same name.
//! - **macOS:** `~/Library/LaunchAgents/io.github.winters27.snapflare.plist`,
//!   run at load.
//! - **Linux:** `~/.config/autostart/snapflare.desktop` (the XDG autostart
//!   folder every desktop reads). An AppImage registers the `.AppImage` file,
//!   not the read-only mount it runs from.
//!
//! Per user, no admin rights. The entry names the copy of Snapflare that is
//! running when the setting is turned on, with `--login`, so a start at sign-in
//! can tell itself apart from one the person asked for.
//!
//! Frame Fang's entries (found by their names, never by guessing at paths)
//! are moved over once with their on/off state, or deleted when Snapflare
//! has its own or the setting is off ([`move_frame_fangs`]). Debug builds and
//! `SNAPFLARE_NO_AUTOSTART=1` touch nothing, so dev runs never rewrite the
//! machine's real sign-in entries.

use std::path::{Path, PathBuf};

use snapflare_core::brand;

/// The argument a sign-in start carries.
pub const LOGIN_ARG: &str = "--login";

/// Whether this run may touch sign-in entries at all.
pub fn allowed() -> bool {
    !cfg!(debug_assertions) && std::env::var_os(brand::NO_AUTOSTART_ENV).map_or(true, |v| v != "1")
}

/// Turn starting at sign-in on or off. Idempotent: turning on rewrites the
/// entry to name this copy, turning off when there is none is fine.
pub fn set(enabled: bool) -> Result<(), String> {
    if !allowed() { return Ok(()); }
    let exe = program()?;
    os::set(enabled, &exe)
}

/// The setting is on but the entry is missing, or names a file that is gone:
/// put it back. An entry naming another existing copy is left alone, so a
/// second copy of Snapflare never takes over another's entry just by running.
pub fn ensure(enabled: bool) -> Result<(), String> {
    if !enabled || !allowed() { return Ok(()); }
    match os::target() {
        Some(t) if t.exists() => Ok(()),
        _ => set(true),
    }
}

/// What to start: the AppImage file on Linux, else this executable.
pub fn program() -> Result<PathBuf, String> {
    if let Some(p) = std::env::var("APPIMAGE").ok().filter(|v| !v.is_empty()) { return Ok(PathBuf::from(p)); }
    std::env::current_exe().map_err(|e| format!("couldn't find Snapflare's own file: {e}"))
}

/// What happened to Frame Fang's sign-in entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Moved {
    /// There was none.
    Nothing,
    /// It became Snapflare's, its on/off state kept.
    Moved,
    /// Snapflare had its own, or start at sign-in is off: it was removed.
    Deleted,
}

/// Move or delete Frame Fang's sign-in entry. `start_with_system` is the
/// setting as migrated (`None` when Frame Fang's settings could not be read:
/// then the entry is moved, never deleted, since the person's choice is
/// unknown).
pub fn move_frame_fangs(start_with_system: Option<bool>) -> Result<Moved, String> {
    if !allowed() { return Ok(Moved::Nothing); }
    let old = os::old_entry();
    match decide(old.is_some(), os::target().is_some(), start_with_system) {
        Moved::Nothing => Ok(Moved::Nothing),
        Moved::Deleted => { os::delete_old()?; Ok(Moved::Deleted) }
        Moved::Moved => {
            os::write_ours(&program()?, &old.unwrap_or_default())?;
            os::delete_old()?;
            Ok(Moved::Moved)
        }
    }
}

/// What becomes of Frame Fang's entry: deleted when Snapflare has its own
/// or start at sign-in is known to be off, else moved. Unknown settings
/// (never read) always move it: a person's sign-in choice is never deleted
/// on a guess.
pub fn decide(old_exists: bool, ours_exists: bool, start_with_system: Option<bool>) -> Moved {
    if !old_exists { Moved::Nothing }
    else if ours_exists || start_with_system == Some(false) { Moved::Deleted }
    else { Moved::Moved }
}

/// Whether Frame Fang's settings get `StartWithWindows` turned off: only
/// once everything lives in Snapflare's folder (`moved`), this session's
/// settings are Snapflare's own, and sign-in entries may be touched.
pub fn should_patch_old(moved: bool, settings_are_ours: bool, allowed: bool) -> bool {
    moved && settings_are_ours && allowed
}

/// Frame Fang's entry as found: what keeps its on/off state.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OldEntry {
    /// Windows: the StartupApproved value, copied byte for byte (its first
    /// byte is 02 when the person switched the entry off). Linux: the lines
    /// of the desktop entry that switch it off (`Hidden=`,
    /// `X-GNOME-Autostart-enabled=`). Empty when it was simply on.
    pub state: Vec<u8>,
}

/// The Run value: the path in quotes (it usually has spaces), then `--login`.
#[cfg_attr(not(windows), allow(dead_code))]
fn run_command(exe: &Path) -> String {
    format!("\"{}\" {LOGIN_ARG}", exe.display())
}

/// The program a Run value names: the quoted path, or everything up to the
/// first space when unquoted.
#[cfg_attr(not(windows), allow(dead_code))]
fn run_target(command: &str) -> Option<PathBuf> {
    let c = command.trim();
    let path = match c.strip_prefix('"') {
        Some(rest) => &rest[..rest.find('"')?],
        None => c.split(' ').next()?,
    };
    (!path.is_empty()).then(|| PathBuf::from(path))
}

// ── Windows ─────────────────────────────────────────────────────────────────

#[cfg(windows)]
mod os {
    use super::*;
    use windows::core::HSTRING;
    use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
    use windows::Win32::System::Registry::{
        RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_BINARY, REG_SZ, RRF_RT_REG_BINARY,
        RRF_RT_REG_SZ,
    };

    const RUN: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    const APPROVED: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run";

    fn get(key: &str, name: &str, kind: windows::Win32::System::Registry::REG_ROUTINE_FLAGS) -> Option<Vec<u8>> {
        let (key, name) = (HSTRING::from(key), HSTRING::from(name));
        let mut size = 0u32;
        unsafe { RegGetValueW(HKEY_CURRENT_USER, &key, &name, kind, None, None, Some(&mut size)) }.ok().ok()?;
        let mut buf = vec![0u8; size as usize];
        unsafe { RegGetValueW(HKEY_CURRENT_USER, &key, &name, kind, None, Some(buf.as_mut_ptr().cast()), Some(&mut size)) }
            .ok().ok()?;
        buf.truncate(size as usize);
        Some(buf)
    }

    fn get_sz(key: &str, name: &str) -> Option<String> {
        let b = get(key, name, RRF_RT_REG_SZ)?;
        let wide: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&u| u != 0).collect();
        Some(String::from_utf16_lossy(&wide))
    }

    fn put(key: &str, name: &str, kind: windows::Win32::System::Registry::REG_VALUE_TYPE, data: &[u8]) -> Result<(), String> {
        let st = unsafe {
            RegSetKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name), kind.0,
                            Some(data.as_ptr().cast()), data.len() as u32)
        };
        st.ok().map_err(|e| format!("couldn't write {name} under {key}: {e}"))
    }

    fn delete(key: &str, name: &str) -> Result<(), String> {
        let st = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name)) };
        if st == ERROR_FILE_NOT_FOUND { return Ok(()); }
        st.ok().map_err(|e| format!("couldn't remove {name} from Windows startup: {e}"))
    }

    fn sz(text: &str) -> Vec<u8> { text.encode_utf16().chain(Some(0)).flat_map(u16::to_le_bytes).collect() }

    pub fn set(enabled: bool, exe: &Path) -> Result<(), String> {
        if enabled {
            put(RUN, brand::RUN_VALUE, REG_SZ, &sz(&run_command(exe)))
        } else {
            delete(RUN, brand::RUN_VALUE)?;
            delete(APPROVED, brand::RUN_VALUE)
        }
    }

    /// The program our entry starts, when there is one.
    pub fn target() -> Option<PathBuf> { get_sz(RUN, brand::RUN_VALUE).and_then(|c| run_target(&c)) }

    pub fn old_entry() -> Option<OldEntry> {
        get_sz(RUN, brand::old::RUN_VALUE)?;
        Some(OldEntry { state: get(APPROVED, brand::old::RUN_VALUE, RRF_RT_REG_BINARY).unwrap_or_default() })
    }

    pub fn write_ours(exe: &Path, old: &OldEntry) -> Result<(), String> {
        put(RUN, brand::RUN_VALUE, REG_SZ, &sz(&run_command(exe)))?;
        if !old.state.is_empty() { put(APPROVED, brand::RUN_VALUE, REG_BINARY, &old.state)?; }
        Ok(())
    }

    pub fn delete_old() -> Result<(), String> {
        delete(RUN, brand::old::RUN_VALUE)?;
        delete(APPROVED, brand::old::RUN_VALUE)
    }
}

// ── macOS and Linux: a file in the user's startup folder ────────────────────

#[cfg(not(windows))]
mod os {
    use super::*;

    fn folder() -> Option<PathBuf> {
        let home = directories::BaseDirs::new()?;
        Some(if cfg!(target_os = "macos") { home.home_dir().join("Library/LaunchAgents") } else { home.config_dir().join("autostart") })
    }

    fn file(new: bool) -> Option<PathBuf> {
        let name = match (cfg!(target_os = "macos"), new) {
            (true, true) => format!("{}.plist", brand::MAC_LABEL),
            (true, false) => format!("{}.plist", brand::old::MAC_LABEL),
            (false, true) => brand::DESKTOP_FILE.to_owned(),
            (false, false) => brand::old::DESKTOP_FILE.to_owned(),
        };
        folder().map(|f| f.join(name))
    }

    fn write(path: &Path, text: &str) -> Result<(), String> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("couldn't make {}: {e}", dir.display()))?;
        }
        std::fs::write(path, text).map_err(|e| format!("couldn't write {}: {e}", path.display()))
    }

    fn remove(path: &Path) -> Result<(), String> {
        match std::fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("couldn't remove {}: {e}", path.display())),
            _ => Ok(()),
        }
    }

    pub fn set(enabled: bool, exe: &Path) -> Result<(), String> {
        let path = file(true).ok_or("no home folder")?;
        if !enabled { return remove(&path); }
        let text = if cfg!(target_os = "macos") { launch_agent(exe) } else { desktop_entry(exe, &[]) };
        write(&path, &text)
    }

    pub fn target() -> Option<PathBuf> {
        let text = std::fs::read_to_string(file(true)?).ok()?;
        if cfg!(target_os = "macos") { plist_program(&text) } else { desktop_exec(&text) }
    }

    pub fn old_entry() -> Option<OldEntry> {
        let text = std::fs::read_to_string(file(false)?).ok()?;
        let state = if cfg!(target_os = "macos") { Vec::new() } else { off_lines(&text).into_bytes() };
        Some(OldEntry { state })
    }

    pub fn write_ours(exe: &Path, old: &OldEntry) -> Result<(), String> {
        let path = file(true).ok_or("no home folder")?;
        let text = if cfg!(target_os = "macos") {
            launch_agent(exe)
        } else {
            let state = String::from_utf8_lossy(&old.state).into_owned();
            desktop_entry(exe, &state.lines().collect::<Vec<_>>())
        };
        write(&path, &text)
    }

    pub fn delete_old() -> Result<(), String> { remove(&file(false).ok_or("no home folder")?) }
}

/// A LaunchAgent that starts `exe --login` when the user logs in.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn launch_agent(exe: &Path) -> String {
    let xml = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n<dict>\n\
         \t<key>Label</key>\n\t<string>{label}</string>\n\
         \t<key>ProgramArguments</key>\n\t<array>\n\t\t<string>{}</string>\n\t\t<string>{LOGIN_ARG}</string>\n\t</array>\n\
         \t<key>RunAtLoad</key>\n\t<true/>\n\
         </dict>\n</plist>\n",
        xml(&exe.to_string_lossy()), label = brand::MAC_LABEL)
}

/// `ProgramArguments[0]` of a LaunchAgent.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn plist_program(text: &str) -> Option<PathBuf> {
    let after = &text[text.find("<key>ProgramArguments</key>")?..];
    let start = after.find("<string>")? + "<string>".len();
    let end = start + after[start..].find("</string>")?;
    let unxml = after[start..end].replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&");
    Some(PathBuf::from(unxml))
}

/// An XDG autostart entry for `exe --login`, with `extra` lines (the old
/// entry's switched-off state) after the rest. The path is quoted, with the
/// characters the Desktop Entry spec reserves inside quotes escaped.
#[cfg_attr(any(windows, target_os = "macos"), allow(dead_code))]
fn desktop_entry(exe: &Path, extra: &[&str]) -> String {
    let mut quoted = String::from("\"");
    for ch in exe.to_string_lossy().chars() {
        if matches!(ch, '"' | '`' | '$' | '\\') { quoted.push('\\'); }
        quoted.push(ch);
    }
    quoted.push('"');
    let enabled = !extra.iter().any(|l| l.trim().starts_with("X-GNOME-Autostart-enabled"));
    let mut text = format!("[Desktop Entry]\nType=Application\nName={}\nExec={quoted} {LOGIN_ARG}\nIcon={}\n",
                           brand::NAME, brand::BIN);
    if enabled { text.push_str("X-GNOME-Autostart-enabled=true\n"); }
    for line in extra { text.push_str(line.trim()); text.push('\n'); }
    text
}

/// The lines of a desktop entry that switch it off.
#[cfg_attr(any(windows, target_os = "macos"), allow(dead_code))]
fn off_lines(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .filter(|l| l.eq_ignore_ascii_case("Hidden=true") || l.eq_ignore_ascii_case("X-GNOME-Autostart-enabled=false"))
        .map(|l| format!("{l}\n"))
        .collect()
}

/// The program of a desktop entry's `Exec=` line, unescaped.
#[cfg_attr(any(windows, target_os = "macos"), allow(dead_code))]
pub(crate) fn desktop_exec(text: &str) -> Option<PathBuf> {
    let exec = text.lines().find_map(|l| l.trim().strip_prefix("Exec="))?.trim();
    let mut out = String::new();
    match exec.strip_prefix('"') {
        Some(rest) => {
            let mut chars = rest.chars();
            while let Some(c) = chars.next() {
                match c {
                    '\\' => out.extend(chars.next()),
                    '"' => break,
                    c => out.push(c),
                }
            }
        }
        None => out.push_str(exec.split(' ').next()?),
    }
    (!out.is_empty()).then(|| PathBuf::from(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_windows_command_is_quoted_and_says_login() {
        assert_eq!(run_command(Path::new(r"C:\Program Files\Snapflare\snapflare.exe")),
                   r#""C:\Program Files\Snapflare\snapflare.exe" --login"#);
    }

    #[test]
    fn run_values_name_their_program_quoted_or_not() {
        assert_eq!(run_target(r#""C:\Program Files\Framefang\framefang.exe""#), Some(PathBuf::from(r"C:\Program Files\Framefang\framefang.exe")));
        assert_eq!(run_target(r#""C:\a b\snapflare.exe" --login"#), Some(PathBuf::from(r"C:\a b\snapflare.exe")));
        assert_eq!(run_target(r"C:\tools\snapflare.exe --login"), Some(PathBuf::from(r"C:\tools\snapflare.exe")));
        assert_eq!(run_target("\"unclosed"), None);
        assert_eq!(run_target("  "), None);
    }

    #[test]
    fn the_linux_entry_quotes_escapes_and_says_login() {
        let e = desktop_entry(Path::new("/home/a b/Snap $flare.AppImage"), &[]);
        assert!(e.contains("Exec=\"/home/a b/Snap \\$flare.AppImage\" --login\n"), "{e}");
        assert!(e.starts_with("[Desktop Entry]\n") && e.contains("Name=Snapflare\n") && e.contains("Icon=snapflare\n"));
        assert_eq!(desktop_exec(&e), Some(PathBuf::from("/home/a b/Snap $flare.AppImage")));
        assert_eq!(desktop_exec("[Desktop Entry]\nExec=/usr/bin/framefang\n"), Some(PathBuf::from("/usr/bin/framefang")));
    }

    #[test]
    fn a_switched_off_linux_entry_stays_off_when_moved() {
        let old = "[Desktop Entry]\nName=Frame Fang\nExec=\"/opt/ff\"\nX-GNOME-Autostart-enabled=false\nHidden=true\n";
        let lines = off_lines(old);
        assert_eq!(lines, "X-GNOME-Autostart-enabled=false\nHidden=true\n");
        let moved = desktop_entry(Path::new("/opt/snapflare"), &lines.lines().collect::<Vec<_>>());
        assert!(moved.contains("X-GNOME-Autostart-enabled=false\n") && moved.contains("Hidden=true\n"));
        assert!(!moved.contains("X-GNOME-Autostart-enabled=true"), "{moved}");
        assert_eq!(off_lines("[Desktop Entry]\nX-GNOME-Autostart-enabled=true\n"), "");
    }

    #[test]
    fn the_launch_agent_runs_at_load_escapes_xml_and_reads_back() {
        let p = launch_agent(Path::new("/Applications/A&B.app/Contents/MacOS/snapflare"));
        assert!(p.contains("<string>/Applications/A&amp;B.app/Contents/MacOS/snapflare</string>"));
        assert!(p.contains("<string>--login</string>") && p.contains("<string>io.github.winters27.snapflare</string>"));
        assert!(p.contains("<key>RunAtLoad</key>\n\t<true/>"));
        assert_eq!(plist_program(&p), Some(PathBuf::from("/Applications/A&B.app/Contents/MacOS/snapflare")));
    }

    #[test]
    fn frame_fangs_entry_is_moved_unless_known_to_be_unwanted() {
        assert_eq!(decide(false, false, Some(true)), Moved::Nothing, "nothing to move");
        assert_eq!(decide(true, false, Some(true)), Moved::Moved);
        assert_eq!(decide(true, true, Some(true)), Moved::Deleted, "Snapflare already has its own");
        assert_eq!(decide(true, false, Some(false)), Moved::Deleted, "start at sign-in is off");
        assert_eq!(decide(true, false, None), Moved::Moved, "settings never read: moved, never deleted");
        assert_eq!(decide(true, true, None), Moved::Deleted);
    }

    #[test]
    fn frame_fangs_settings_are_patched_only_when_everything_moved() {
        assert!(should_patch_old(true, true, true));
        assert!(!should_patch_old(false, true, true), "not before the marker");
        assert!(!should_patch_old(true, false, true), "not while this session uses Frame Fang's file");
        assert!(!should_patch_old(true, true, false), "not from a dev run");
    }

    // Only in debug test builds: a release test run must never reach the
    // machine's real sign-in entries.
    #[cfg(debug_assertions)]
    #[test]
    fn debug_builds_never_touch_sign_in_entries() {
        assert!(!allowed());
        assert_eq!(move_frame_fangs(Some(true)), Ok(Moved::Nothing));
        assert_eq!(set(true), Ok(()));
    }
}
