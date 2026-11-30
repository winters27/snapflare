//! What earlier runs (Frame Fang's included) left behind, tidied at start-up:
//! update downloads and their unpacked folders in the temp folder older than
//! a day, and on Linux a Frame Fang applications entry that starts this very
//! binary, rewritten under Snapflare's name. GIF work folders are swept by
//! `gif_work::sweep`.

use std::path::Path;
use std::time::{Duration, SystemTime};

use snapflare_core::brand;

/// Older than this, an update download is no longer in use.
const STALE: Duration = Duration::from_secs(24 * 60 * 60);

pub fn sweep() {
    sweep_update_downloads(&std::env::temp_dir(), SystemTime::now());
    #[cfg(target_os = "linux")]
    rename_applications_entry();
}

/// Whether `name` is an update download or its unpacked folder, from either
/// app.
fn is_update_leftover(name: &str) -> bool {
    ["framefang-update-", "snapflare-update-"].iter().any(|p| name.starts_with(p))
}

fn sweep_update_downloads(temp: &Path, now: SystemTime) {
    let Ok(listing) = std::fs::read_dir(temp) else { return };
    for entry in listing.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !is_update_leftover(&name) { continue; }
        let old = entry.metadata().ok().and_then(|m| m.modified().ok())
            .and_then(|t| now.duration_since(t).ok()).is_some_and(|age| age >= STALE);
        if !old { continue; }
        let path = entry.path();
        let _ = if path.is_dir() { std::fs::remove_dir_all(&path) } else { std::fs::remove_file(&path) };
    }
}

/// `~/.local/share/applications/framefang.desktop` whose `Exec` is this
/// binary becomes `snapflare.desktop` with Snapflare's name and icon.
#[cfg(target_os = "linux")]
fn rename_applications_entry() {
    let Some(dirs) = directories::BaseDirs::new() else { return };
    let folder = dirs.data_dir().join("applications");
    let old = folder.join(brand::old::DESKTOP_FILE);
    let Ok(text) = std::fs::read_to_string(&old) else { return };
    let Ok(me) = crate::autostart::program() else { return };
    if crate::autostart::desktop_exec(&text).as_deref() != Some(me.as_path()) { return; }
    let renamed = rename_entry(&text);
    if std::fs::write(folder.join(brand::DESKTOP_FILE), renamed).is_ok() {
        let _ = std::fs::remove_file(&old);
    }
}

/// A desktop entry with Frame Fang's name swapped for Snapflare's. Its icon
/// stays as it was: a hand install has only the icon it put there.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn rename_entry(text: &str) -> String {
    text.lines().map(|l| {
        if l.trim().starts_with("Name=") { format!("Name={}", brand::NAME) } else { l.to_owned() }
    }).collect::<Vec<_>>().join("\n") + "\n"
}

/// macOS: Frame Fang's app bundle can go once Snapflare runs; said once.
#[cfg(target_os = "macos")]
pub fn tell_mac_about_frame_fang_app() {
    let app = Path::new("/Applications").join(brand::old::MAC_APP);
    if !app.exists() { return; }
    let Some(stamp) = brand::new_config_dir().map(|d| d.join("frame-fang-app.notified")) else { return };
    if stamp.exists() { return; }
    let _ = stamp.parent().map(std::fs::create_dir_all);
    let _ = std::fs::write(&stamp, b"told\n");
    let _ = crate::launch::toast("Snapflare replaces Frame Fang",
        "Frame Fang.app in Applications can go to the Trash; your settings now live in Snapflare.", false, "", None);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_old_update_downloads_are_removed() {
        let temp = std::env::temp_dir().join(format!("snapflare-leftovers-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp);
        std::fs::create_dir_all(temp.join("framefang-update-v1.7.1.extracted")).unwrap();
        for f in ["framefang-update-v1.7.1.msi", "snapflare-update-v2.exe", "keep.txt"] {
            std::fs::write(temp.join(f), b"x").unwrap();
        }
        // Today: nothing is old enough.
        sweep_update_downloads(&temp, SystemTime::now());
        assert!(temp.join("framefang-update-v1.7.1.msi").exists());
        // Two days on: the downloads and the unpacked folder go, the rest stays.
        sweep_update_downloads(&temp, SystemTime::now() + Duration::from_secs(2 * 24 * 3600));
        assert!(!temp.join("framefang-update-v1.7.1.msi").exists());
        assert!(!temp.join("snapflare-update-v2.exe").exists());
        assert!(!temp.join("framefang-update-v1.7.1.extracted").exists());
        assert!(temp.join("keep.txt").exists());
        let _ = std::fs::remove_dir_all(&temp);
    }

    #[test]
    fn a_renamed_applications_entry_keeps_everything_but_its_name() {
        let old = "[Desktop Entry]\nType=Application\nName=Frame Fang\nExec=/opt/ff/framefang\nIcon=framefang\nCategories=Graphics;\n";
        assert_eq!(rename_entry(old),
            "[Desktop Entry]\nType=Application\nName=Snapflare\nExec=/opt/ff/framefang\nIcon=framefang\nCategories=Graphics;\n");
    }
}
