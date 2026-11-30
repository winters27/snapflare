//! Windows 11 keeps a new tray icon in the hidden icons (^) until it is
//! dragged out, and remembers that per program path. Someone who had Frame
//! Fang's icon on the taskbar finds Snapflare's hidden after the update, so
//! Snapflare says so, once.

/// One remembered tray icon: its program and whether it shows on the
/// taskbar (`IsPromoted`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Remembered {
    pub program: String,
    pub promoted: bool,
}

/// Whether to say where the icon went: Frame Fang's icon was on the taskbar
/// and Snapflare's (`ours`) is not.
pub(crate) fn notice_due(list: &[Remembered], ours: &str) -> bool {
    // By file name: Windows stores Program Files paths under a known-folder
    // id ("{6D809377-...}\Snapflare\snapflare.exe"), never as written.
    let name = |p: &str| p.rsplit(['\\', '/']).next().unwrap_or(p).to_ascii_lowercase();
    let frame_fang_shown = list.iter().any(|r| r.promoted && name(&r.program) == "framefang.exe");
    let ours_shown = list.iter().any(|r| r.promoted && name(&r.program) == name(ours));
    frame_fang_shown && !ours_shown
}

/// The words of the notice.
pub(crate) const TITLE: &str = "Snapflare's icon is in the hidden icons";
pub(crate) const BODY: &str = "Frame Fang's icon was on your taskbar. Click ^ near the clock and drag Snapflare's icon next to it to keep it in view.";

/// Once per machine and user: the first time the tray is up, check and
/// say so if due. A marker in Snapflare's config folder keeps it to once.
pub(crate) fn check_once() -> Option<(&'static str, &'static str)> {
    let marker = snapflare_core::brand::new_config_dir()?.join("tray-icon.checked");
    if marker.exists() { return None; }
    let _ = marker.parent().map(std::fs::create_dir_all);
    let _ = std::fs::write(&marker, b"checked\n");
    let ours = std::env::current_exe().ok()?.to_string_lossy().into_owned();
    notice_due(&remembered(), &ours).then_some((TITLE, BODY))
}

#[cfg(windows)]
fn remembered() -> Vec<Remembered> {
    use windows::core::{HSTRING, PWSTR};
    use windows::Win32::System::Registry::{
        RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, KEY_READ, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
    };
    const ROOT: &str = "Control Panel\\NotifyIconSettings";
    let mut out = Vec::new();
    let mut key = HKEY::default();
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(ROOT), None, KEY_READ, &mut key) }.is_err() { return out; }
    for i in 0..4096u32 {
        let mut name = [0u16; 256];
        let mut len = name.len() as u32;
        if unsafe { RegEnumKeyExW(key, i, Some(PWSTR(name.as_mut_ptr())), &mut len, None, None, None, None) }.is_err() { break; }
        let sub = HSTRING::from(format!("{ROOT}\\{}", String::from_utf16_lossy(&name[..len as usize])));
        let mut buf = [0u16; 1024];
        let mut size = (buf.len() * 2) as u32;
        let path = unsafe { RegGetValueW(HKEY_CURRENT_USER, &sub, &HSTRING::from("ExecutablePath"), RRF_RT_REG_SZ, None,
                                         Some(buf.as_mut_ptr().cast()), Some(&mut size)) };
        if path.is_err() { continue; }
        let program = String::from_utf16_lossy(&buf[..(size as usize / 2).saturating_sub(1)]);
        let mut v: u32 = 0;
        let mut vs = 4u32;
        let promoted = unsafe { RegGetValueW(HKEY_CURRENT_USER, &sub, &HSTRING::from("IsPromoted"), RRF_RT_REG_DWORD, None,
                                             Some(std::ptr::from_mut(&mut v).cast()), Some(&mut vs)) }.is_ok() && v == 1;
        out.push(Remembered { program, promoted });
    }
    unsafe { let _ = RegCloseKey(key); }
    out
}

#[cfg(not(windows))]
fn remembered() -> Vec<Remembered> { Vec::new() }

#[cfg(test)]
mod tests {
    use super::*;

    fn r(p: &str, promoted: bool) -> Remembered { Remembered { program: p.into(), promoted } }

    #[test]
    fn only_a_shown_frame_fang_icon_with_ours_hidden_is_worth_a_word() {
        let ours = "C:\\Program Files\\Snapflare\\snapflare.exe";
        assert!(notice_due(&[r("C:\\Program Files\\Framefang\\framefang.exe", true)], ours));
        assert!(notice_due(&[r("D:\\tools\\FrameFang.EXE", true), r(ours, false)], ours));
        assert!(!notice_due(&[r("C:\\Program Files\\Framefang\\framefang.exe", false)], ours), "it was hidden too");
        assert!(!notice_due(&[r("C:\\Program Files\\Framefang\\framefang.exe", true), r(ours, true)], ours), "already dragged out");
        let stored = "{6D809377-6AF0-444B-8957-A3773F02200E}\\Snapflare\\snapflare.exe";
        assert!(!notice_due(&[r("{6D809377-6AF0-444B-8957-A3773F02200E}\\Framefang\\framefang.exe", true), r(stored, true)], ours),
                "known-folder paths match by name");
        assert!(!notice_due(&[r("C:\\x\\framefang-helper.exe", true)], ours));
        assert!(!notice_due(&[], ours));
    }
}
