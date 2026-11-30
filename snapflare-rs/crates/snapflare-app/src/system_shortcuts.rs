//! The operating system's own screenshot shortcut, and the settings page that
//! changes it.
//!
//! Windows 11 hands plain Print Screen to the Snipping Tool unless "Use the
//! Print screen key to open screen capture" is off, and when it is on a
//! Snapflare binding on that key never fires. macOS and the Linux desktops have
//! their own screenshot shortcuts too. Settings shows one button that opens
//! the right page for the platform, where there is one.

use std::sync::OnceLock;

use snapflare_core::Hotkey;
use snapflare_platform::jobs::SystemShortcutFacts;

/// Win32 `VK_SNAPSHOT`.
const VK_PRINT_SCREEN: u32 = 0x2C;

/// What the Settings line says and which page its button opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Page {
    /// The quiet line beside the button.
    pub line: &'static str,
    pub button: &'static str,
    target: Target,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    #[cfg_attr(not(windows), allow(dead_code))]
    WindowsKeyboard,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    MacKeyboard,
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    Program(&'static str, &'static [&'static str]),
}

/// The page for this platform, or `None` where there is nothing to open (a
/// Linux desktop without a known shortcuts page).
pub fn page() -> Option<Page> {
    #[cfg(windows)]
    {
        Some(Page {
            line: "Windows' own Print Screen shortcut",
            button: "Open Windows Settings",
            target: Target::WindowsKeyboard,
        })
    }
    #[cfg(target_os = "macos")]
    {
        Some(Page {
            line: "macOS screenshot shortcuts",
            button: "Open System Settings",
            target: Target::MacKeyboard,
        })
    }
    #[cfg(target_os = "linux")]
    {
        linux_page(&std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default())
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        None
    }
}

/// Which desktop's shortcuts page to open, from `XDG_CURRENT_DESKTOP`
/// (a colon-separated list such as `ubuntu:GNOME`).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn linux_page(desktop: &str) -> Option<Page> {
    let has = |name: &str| desktop.split(':').any(|d| d.eq_ignore_ascii_case(name));
    let (line, target) = if has("GNOME") || has("Unity") || has("ubuntu") || has("Pantheon") {
        ("GNOME screenshot shortcuts", Target::Program("gnome-control-center", &["keyboard"]))
    } else if has("KDE") {
        ("Plasma screenshot shortcuts", Target::Program("systemsettings", &["kcm_keys"]))
    } else if has("X-Cinnamon") || has("Cinnamon") {
        ("Cinnamon screenshot shortcuts", Target::Program("cinnamon-settings", &["keyboard"]))
    } else if has("XFCE") {
        ("Xfce keyboard shortcuts", Target::Program("xfce4-keyboard-settings", &[]))
    } else {
        return None;
    };
    Some(Page { line, button: "Open keyboard settings", target })
}

impl Page {
    /// Windows' page, which Settings explains as a guide card rather than a
    /// one-line link.
    pub fn is_windows(&self) -> bool { matches!(self.target, Target::WindowsKeyboard) }

    /// The page as something the shell opens, or `None` for a Linux
    /// desktop's settings program (`open_program`).
    pub fn uri(&self) -> Option<String> {
        match self.target {
            Target::WindowsKeyboard => Some(windows_keyboard_uri()),
            Target::MacKeyboard => Some("x-apple.systempreferences:com.apple.preference.keyboard?Shortcuts".to_owned()),
            Target::Program(..) => None,
        }
    }

    /// A Linux desktop's settings program for its page, which a `Launch`
    /// job starts.
    pub fn program(&self) -> Option<snapflare_platform::jobs::Launch> {
        match self.target {
            Target::Program(cmd, args) => Some(snapflare_platform::jobs::Launch::Program { cmd, args }),
            Target::WindowsKeyboard | Target::MacKeyboard => None,
        }
    }
}

/// What start-up read about Windows' own Print Screen shortcut.
static FACTS: OnceLock<SystemShortcutFacts> = OnceLock::new();

/// Keeps what start-up read, for the session. Only the first call counts.
pub(crate) fn set_facts(facts: SystemShortcutFacts) { let _ = FACTS.set(facts); }

fn facts() -> SystemShortcutFacts { FACTS.get().cloned().unwrap_or_default() }

/// The switch's name exactly as this Windows shows it (its language, its
/// build's wording), so the guide in Settings matches what the user sees.
pub fn switch_name() -> String { facts().switch_name }

/// Where the switch lives, as a path through Windows Settings.
pub fn windows_page_path() -> &'static str { facts().page_path }

/// The Windows Settings page the Print Screen switch is on.
fn windows_keyboard_uri() -> String { facts().page_uri.to_owned() }

/// True when the system itself takes `hk`, so a Snapflare binding on it never
/// fires. Only Windows' Print Screen is detected; elsewhere this is `false`.
pub fn system_takes(hk: &Hotkey) -> bool {
    is_plain_print_screen(hk) && windows_print_screen_opens_snipping()
}

fn is_plain_print_screen(hk: &Hotkey) -> bool {
    hk.virtual_key == VK_PRINT_SCREEN && hk.modifiers.is_empty()
}

/// What to tell someone at start-up when their capture key `hk` is plain
/// Print Screen and `rival` (another tool that wants it, found by the
/// `Probe` job) is running.
pub fn print_screen_rival_advice(hk: &Hotkey, rival: Option<&snapflare_core::rivals::Rival>) -> Option<String> {
    if !is_plain_print_screen(hk) { return None; }
    rival.map(snapflare_core::rivals::advice)
}

/// `HKCU\Control Panel\Keyboard\PrintScreenKeyForSnippingEnabled`. When the
/// value is missing, Windows 11 22H2 and later treat it as on (the default
/// changed in 2023); earlier builds as off.
#[cfg(windows)]
fn windows_print_screen_opens_snipping() -> bool {
    use windows::core::w;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
    let mut value: u32 = 0;
    let mut size = std::mem::size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Control Panel\\Keyboard"),
            w!("PrintScreenKeyForSnippingEnabled"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut value as *mut u32).cast()),
            Some(&mut size),
        )
    };
    if status.is_ok() {
        value != 0
    } else {
        crate::recording_indicator::windows_build_number() >= 22621
    }
}

#[cfg(not(windows))]
fn windows_print_screen_opens_snipping() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_desktops_map_to_their_shortcuts_page() {
        let line = |d: &str| linux_page(d).map(|p| p.line);
        assert_eq!(line("ubuntu:GNOME"), Some("GNOME screenshot shortcuts"));
        assert_eq!(line("KDE"), Some("Plasma screenshot shortcuts"));
        assert_eq!(line("X-Cinnamon"), Some("Cinnamon screenshot shortcuts"));
        assert_eq!(line("XFCE"), Some("Xfce keyboard shortcuts"));
        assert_eq!(line("sway"), None);
        assert_eq!(line(""), None);
    }

    #[test]
    fn before_start_up_reads_them_the_facts_are_the_defaults() {
        assert!(!switch_name().trim().is_empty());
        assert!(!windows_page_path().is_empty());
    }

    #[test]
    fn only_plain_print_screen_can_be_taken() {
        use snapflare_core::Modifiers;
        let with = |m: Modifiers, vk: u32| Hotkey { modifiers: m, virtual_key: vk };
        // A modified chord or another key is never the system's.
        assert!(!system_takes(&with(Modifiers::CONTROL, VK_PRINT_SCREEN)));
        assert!(!system_takes(&with(Modifiers::empty(), 0x41)));
    }
}
