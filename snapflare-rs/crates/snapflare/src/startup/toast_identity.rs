/*!
Who Snapflare's Windows toasts come from.

Windows files a toast under the identity (AppUserModelID) it is sent with.
It shows that identity's name and icon when it can tie the identity to an app,
which for an app without an MSIX package means a Start menu shortcut carrying
the ID, or the name and logo registered under
`HKCU\Software\Classes\AppUserModelId\<ID>` (the logo a file on disk, written
to Snapflare's config folder).

The person's on/off switch for an app's notifications lives in Windows' own
database; an app cannot set it (an `Enabled=0` written by an app is ignored,
spike S8, 2026-11-21). So a person who had switched Frame Fang's toasts off
keeps that switch: Snapflare goes on sending under Frame Fang's identity
(1.7.1's `winters27.FrameFang`, or `Framefang` before it), renamed
"Snapflare" in the registry, so Windows' Notifications page lists it as
Snapflare and the switch still works both ways. Everyone else gets
`winters27.Snapflare`, the identity the installer's shortcut carries.

A click on a toast reaches no app without a package or a COM server, so a
saved file's toast is clicked through links in Snapflare's own `snapflare:`
scheme, registered here at every start (toast_action.rs in the workers).
*/

#![cfg(target_os = "windows")]

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use snapflare_core::brand;

/// The identity this run sends toasts under, decided by [`register`].
static CHOSEN: OnceLock<&'static str> = OnceLock::new();

/// The identity every toast is sent under.
pub fn app_id() -> &'static str { CHOSEN.get().copied().unwrap_or(brand::AUMID) }

/// Which identity to send under, given each old identity's `Enabled` value
/// under `Notifications\Settings` (the value the Settings app writes when a
/// person switches an app off).
pub fn choose(enabled_of: &dyn Fn(&str) -> Option<u32>) -> &'static str {
    brand::old::AUMIDS.iter().copied().find(|id| enabled_of(id) == Some(0)).unwrap_or(brand::AUMID)
}

/// The logo for toasts, a file in the config folder.
fn logo_path() -> Option<PathBuf> {
    Some(brand::new_config_dir()?.join("toast-icon.png"))
}

/// Pick the identity, save the logo and register the name and icon, and
/// the `snapflare:` links a saved file's toast is clicked through. Cheap
/// and idempotent, so it runs at every start, before anything can notify.
/// Best effort: a failure only costs toasts their name, logo or click, and
/// is logged.
pub fn register() {
    let id = choose(&|old| reg_dword(&format!("Software\\Microsoft\\Windows\\CurrentVersion\\Notifications\\Settings\\{old}"), "Enabled"));
    let _ = CHOSEN.set(id);
    match save_logo() {
        Ok(Some(logo)) => register_name(id, &logo),
        Ok(None) => {}
        Err(e) => snapflare_core::log!("toasts: couldn't save their logo ({e})"),
    }
    match std::env::current_exe() {
        Ok(exe) => register_scheme(&exe),
        Err(e) => snapflare_core::log!("toasts: no path to this program, so their clicks do nothing ({e})"),
    }
}

/// The values that make Windows open a `snapflare:` link with this image as
/// a `--toast-action` child, each a key under `HKCU\Software\Classes`, a
/// value name (`None` the key's default) and the value. Written to the
/// running copy's path at every start, so a moved copy still answers.
pub fn scheme_values(exe: &Path) -> [(String, Option<&'static str>, String); 3] {
    let key = format!("Software\\Classes\\{}", brand::URI_SCHEME);
    [
        (key.clone(), None, format!("URL:{}", brand::NAME)),
        (key.clone(), Some("URL Protocol"), String::new()),
        (format!("{key}\\shell\\open\\command"), None, format!("\"{}\" {} \"%1\"", exe.display(), brand::TOAST_ACTION_MODE)),
    ]
}

fn register_scheme(exe: &Path) {
    for (key, name, value) in scheme_values(exe) {
        if let Err(e) = set_sz(&key, name, &value) {
            snapflare_core::log!("toasts: couldn't register their link scheme ({e:?})");
            return;
        }
    }
}

/// A `REG_SZ` under `HKCU`, the key made if it is not there.
fn set_sz(key: &str, name: Option<&str>, value: &str) -> windows::core::Result<()> {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::System::Registry::{RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ};
    let wide: Vec<u16> = value.encode_utf16().chain([0]).collect();
    let name = name.map(HSTRING::from);
    let name = name.as_ref().map_or(PCWSTR::null(), |n| PCWSTR(n.as_ptr()));
    // SAFETY: the key, name and data live through the call; the size is
    // the data's, its closing NUL included.
    unsafe {
        RegSetKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), name, REG_SZ.0, Some(wide.as_ptr().cast()),
                        (wide.len() * 2) as u32)
    }.ok()
}

/// Frame Fang's own name and icon registration, which would keep its old
/// name in Windows' list. Only once no Frame Fang can be running (its lock
/// is ours, or it has no folder): a running Frame Fang 1.7.1 still uses it.
pub fn forget_frame_fangs() {
    let id = app_id();
    for old in brand::old::AUMIDS {
        if old != id {
            delete_key(&format!("Software\\Classes\\AppUserModelId\\{old}"));
        }
    }
}

fn save_logo() -> std::io::Result<Option<PathBuf>> {
    let Some(logo) = logo_path() else { return Ok(None) };
    if !std::fs::read(&logo).is_ok_and(|on_disk| on_disk == snapflare_app::BRAND_PNG) {
        if let Some(dir) = logo.parent() { std::fs::create_dir_all(dir)?; }
        std::fs::write(&logo, snapflare_app::BRAND_PNG)?;
    }
    Ok(Some(logo))
}

/// `DisplayName` and `IconUri` under the ID's key, as the Windows App SDK
/// registers an unpackaged app.
fn register_name(id: &str, logo: &Path) {
    use windows::core::HSTRING;
    use windows::Win32::System::Registry::{RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ};
    let key = HSTRING::from(format!("Software\\Classes\\AppUserModelId\\{id}"));
    for (name, value) in [("DisplayName", brand::NAME.to_owned()), ("IconUri", logo.display().to_string())] {
        let wide: Vec<u16> = value.encode_utf16().chain([0]).collect();
        let status = unsafe {
            RegSetKeyValueW(HKEY_CURRENT_USER, &key, &HSTRING::from(name), REG_SZ.0,
                            Some(wide.as_ptr().cast()), (wide.len() * 2) as u32)
        };
        if status.is_err() { snapflare_core::log!("toasts: couldn't register their {name} ({status:?})"); }
    }
}

fn reg_dword(key: &str, value: &str) -> Option<u32> {
    use windows::core::HSTRING;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
    let mut data = 0u32;
    let mut size = 4u32;
    unsafe {
        RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(value), RRF_RT_REG_DWORD, None,
                     Some((&mut data as *mut u32).cast()), Some(&mut size))
    }.ok().ok()?;
    Some(data)
}

fn delete_key(key: &str) {
    use windows::core::HSTRING;
    use windows::Win32::System::Registry::{RegDeleteTreeW, HKEY_CURRENT_USER};
    let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(key)) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_installer_shortcut_carries_the_new_id() {
        let wxs = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../wix/main.wxs"));
        assert!(wxs.contains(r#"<ShortcutProperty Key="System.AppUserModel.ID" Value="winters27.Snapflare" />"#));
        assert_eq!(brand::AUMID, "winters27.Snapflare");
    }

    #[test]
    fn a_snapflare_link_starts_this_copy_as_the_toast_action_child() {
        let exe = Path::new(r"C:\Users\me\try out\app\snapflare.exe");
        let values = scheme_values(exe);
        assert_eq!(values[0], (r"Software\Classes\snapflare".to_owned(), None, "URL:Snapflare".to_owned()));
        assert_eq!(values[1], (r"Software\Classes\snapflare".to_owned(), Some("URL Protocol"), String::new()));
        assert_eq!(values[2], (r"Software\Classes\snapflare\shell\open\command".to_owned(), None,
                               r#""C:\Users\me\try out\app\snapflare.exe" --toast-action "%1""#.to_owned()));
    }

    #[test]
    fn a_frame_fang_identity_switched_off_is_kept_so_the_switch_still_works() {
        let none = |_: &str| None;
        assert_eq!(choose(&none), "winters27.Snapflare", "nothing switched off: the new identity");
        let on = |_: &str| Some(1);
        assert_eq!(choose(&on), "winters27.Snapflare");
        let off_171 = |id: &str| (id == "winters27.FrameFang").then_some(0);
        assert_eq!(choose(&off_171), "winters27.FrameFang");
        let off_old = |id: &str| (id == "Framefang").then_some(0);
        assert_eq!(choose(&off_old), "Framefang", "1.0 to 1.7.0 sent toasts as Framefang");
        let both = |_: &str| Some(0);
        assert_eq!(choose(&both), "winters27.FrameFang", "the newest wins");
    }
}
