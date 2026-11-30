//! What Windows itself says about its Print Screen shortcut, read once at
//! start-up from its settings index files: which Settings page the switch
//! is on, and what the switch is called in this Windows' language.

use snapflare_platform::jobs::SystemShortcutFacts;

// The index parsing below is pure text, so it is tested on every OS, but only
// Windows calls it.

/// Where the Print Screen switch lives before newer builds moved it.
#[cfg_attr(not(windows), allow(dead_code))]
const PRINT_SCREEN_PAGE_OLD: &str = "ms-settings:easeofaccess-keyboard";
/// Bluetooth & devices > Keyboard, where newer Windows 11 builds put it.
#[cfg_attr(not(windows), allow(dead_code))]
const PRINT_SCREEN_PAGE_NEW: &str = "ms-settings:devices-keyboard";

/// The switch's page, its path in words and its name, as this Windows has
/// them; the English defaults off Windows.
pub fn facts() -> SystemShortcutFacts {
    #[cfg(windows)]
    {
        let files = index_files();
        let page_uri = print_screen_page_from(files.iter().map(String::as_str));
        let page_path = if page_uri == PRINT_SCREEN_PAGE_OLD { "Accessibility > Keyboard" } else { "Bluetooth & devices > Keyboard" };
        let switch_name = switch_name(&files).unwrap_or_else(|| SystemShortcutFacts::default().switch_name);
        SystemShortcutFacts { page_uri, page_path, switch_name }
    }
    #[cfg(not(windows))]
    SystemShortcutFacts::default()
}

/// The Settings page one index file (`AllSystemSettings_*.xml`) puts the
/// Print Screen switch on: the first `<PageID>` after the switch's entry.
/// `None` when the file lacks the switch or names its page some other way
/// (newer builds ship an extra index whose PageIDs are GUIDs; reading that
/// one as "the old page" sent the button to Accessibility on build 26300).
#[cfg_attr(not(windows), allow(dead_code))]
fn print_screen_page_in(index_xml: &str) -> Option<&'static str> {
    let at = index_xml.find("UsePrintScreenKeyForSnippingEnabled")?;
    let rest = &index_xml[at..];
    let page = &rest[rest.find("<PageID>")? + "<PageID>".len()..];
    if page.starts_with("SettingsPageDevicesKeyboard") {
        Some(PRINT_SCREEN_PAGE_NEW)
    } else if page.starts_with("SettingsPageEaseOfAccessKeyboard") {
        Some(PRINT_SCREEN_PAGE_OLD)
    } else {
        None
    }
}

/// Across every index file: Bluetooth & devices > Keyboard if any names it
/// (the switch moved there, and no file names it otherwise), else the
/// Accessibility page if one does, else the newer page, which is where
/// current Windows 11 keeps it.
#[cfg_attr(not(windows), allow(dead_code))]
fn print_screen_page_from<'a>(index_files: impl IntoIterator<Item = &'a str>) -> &'static str {
    let found: Vec<&'static str> = index_files.into_iter().filter_map(print_screen_page_in).collect();
    if found.contains(&PRINT_SCREEN_PAGE_NEW) || found.is_empty() {
        PRINT_SCREEN_PAGE_NEW
    } else {
        PRINT_SCREEN_PAGE_OLD
    }
}

/// Windows' settings index files (`AllSystemSettings_*.xml`), as text.
#[cfg(windows)]
fn index_files() -> Vec<String> {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    let dir = std::path::Path::new(&root).join("ImmersiveControlPanel").join("Settings");
    std::fs::read_dir(dir).into_iter().flatten().flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("AllSystemSettings_"))
        .filter_map(|e| std::fs::read_to_string(e.path()).ok())
        .collect()
}

/// The resource reference Windows' index gives as the switch's name, e.g.
/// `@{windows?ms-resource://.../UsePrintScreenKeyForSnippingEnabled3/Description}`.
#[cfg_attr(not(windows), allow(dead_code))]
fn switch_name_resource(index_xml: &str) -> Option<&str> {
    let at = index_xml.find("UsePrintScreenKeyForSnippingEnabled")?;
    let rest = &index_xml[at..];
    let start = rest.find("<Description>")? + "<Description>".len();
    let end = start + rest[start..].find("</Description>")?;
    let value = rest[start..end].trim();
    (value.starts_with("@{") && value.contains("UsePrintScreenKeyForSnippingEnabled")).then_some(value)
}

/// The switch's name exactly as this Windows shows it (its language, its
/// build's wording), so the guide in Settings matches what the user sees.
#[cfg(windows)]
fn switch_name(index_files: &[String]) -> Option<String> {
    use windows::core::HSTRING;
    use windows::Win32::UI::Shell::SHLoadIndirectString;
    for xml in index_files {
        let Some(res) = switch_name_resource(xml) else { continue };
        let mut buf = [0u16; 512];
        if unsafe { SHLoadIndirectString(&HSTRING::from(res), &mut buf, None) }.is_ok() {
            let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            let name = String::from_utf16_lossy(&buf[..len]);
            if !name.trim().is_empty() { return Some(name); }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_button_opens_the_page_this_windows_keeps_the_switch_on() {
        // Shaped like the real index: the entry before belongs to another
        // page, the switch's own PageID comes after its name.
        let moved = "<PageID>SettingsPageEaseOfAccessAudio</PageID>\
            <Filename>AAA_SystemSettings_Accessibility_UsePrintScreenKeyForSnippingEnabled3</Filename>\
            <SettingIdentity><PageID>SettingsPageDevicesKeyboard</PageID></SettingIdentity>";
        let old = "<Filename>AAA_SystemSettings_Accessibility_UsePrintScreenKeyForSnippingEnabled3</Filename>\
            <SettingIdentity><PageID>SettingsPageEaseOfAccessKeyboard</PageID></SettingIdentity>";
        assert_eq!(print_screen_page_in(moved), Some(PRINT_SCREEN_PAGE_NEW));
        assert_eq!(print_screen_page_in(old), Some(PRINT_SCREEN_PAGE_OLD));
        assert_eq!(print_screen_page_in("<PageID>SettingsPageDevicesKeyboard</PageID>"), None);
    }

    #[test]
    fn the_switch_name_comes_from_its_own_index_entry() {
        let xml = "<Filename>AAA_SystemSettings_Accessibility_SoundSentry</Filename>\
            <Description>@{windows?ms-resource://X/SearchResources/SystemSettings_Accessibility_SoundSentry/Description}</Description>\
            <Filename>AAA_SystemSettings_Accessibility_UsePrintScreenKeyForSnippingEnabled3</Filename>\
            <PageID>SettingsPageDevicesKeyboard</PageID>\
            <Description>@{windows?ms-resource://X/SearchResources/SystemSettings_Accessibility_UsePrintScreenKeyForSnippingEnabled3/Description}</Description>";
        assert_eq!(switch_name_resource(xml),
            Some("@{windows?ms-resource://X/SearchResources/SystemSettings_Accessibility_UsePrintScreenKeyForSnippingEnabled3/Description}"));
        // Never another setting's name.
        assert_eq!(switch_name_resource("<Filename>UsePrintScreenKeyForSnippingEnabled</Filename><Description>plain</Description>"), None);
        assert!(!facts().switch_name.trim().is_empty());
    }

    #[test]
    fn an_index_naming_pages_by_guid_does_not_decide_the_page() {
        // Build 26300 ships three index files; the first one read names the
        // switch's page by GUID. That must not win over the two that say
        // Bluetooth & devices > Keyboard.
        let guid = "<Filename>AAA_SystemSettings_Accessibility_UsePrintScreenKeyForSnippingEnabled3</Filename>\
            <SettingIdentity><PageID>{6E6DDBCB-9C89-434B-A994-D5F22239523B}</PageID></SettingIdentity>";
        let named = "<Filename>AAA_SystemSettings_Accessibility_UsePrintScreenKeyForSnippingEnabled3</Filename>\
            <SettingIdentity><PageID>SettingsPageDevicesKeyboard</PageID></SettingIdentity>";
        let old = "<Filename>UsePrintScreenKeyForSnippingEnabled</Filename>\
            <SettingIdentity><PageID>SettingsPageEaseOfAccessKeyboard</PageID></SettingIdentity>";
        assert_eq!(print_screen_page_in(guid), None);
        assert_eq!(print_screen_page_from([guid, named, named]), PRINT_SCREEN_PAGE_NEW);
        assert_eq!(print_screen_page_from([old]), PRINT_SCREEN_PAGE_OLD);
        assert_eq!(print_screen_page_from([guid]), PRINT_SCREEN_PAGE_NEW, "nothing named: today's page");
    }

    #[test]
    fn the_defaults_name_the_newer_page() {
        assert_eq!(SystemShortcutFacts::default().page_uri, PRINT_SCREEN_PAGE_NEW);
    }
}
