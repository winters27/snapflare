//! What the app remembers on its own, apart from the settings the user
//! picks: kept in `state.json` beside `settings.json`, written only by the
//! tray, and never part of Import, Export or the reset marks. The file is
//! read and written by the workers (`snapflare_workers::settings_file`).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppState {
    /// The rectangle the last capture took, in virtual-desktop device pixels
    /// `[x, y, w, h]`, for "Capture last region".
    #[serde(rename = "LastRegion", default, skip_serializing_if = "Option::is_none")]
    pub last_region: Option<[i32; 4]>,
    /// When the last update check that reached GitHub ended, in Unix
    /// seconds. The daily check counts its day from this.
    #[serde(rename = "LastUpdateCheck", default, skip_serializing_if = "Option::is_none")]
    pub last_update_check: Option<u64>,
    /// When the last update check ended, reached or not.
    #[serde(rename = "LastUpdateAttempt", default, skip_serializing_if = "Option::is_none")]
    pub last_update_attempt: Option<u64>,
    /// Why the last check didn't reach GitHub; cleared by one that did.
    #[serde(rename = "LastUpdateError", default, skip_serializing_if = "Option::is_none")]
    pub last_update_error: Option<String>,
    /// GitHub's newest release, as the last successful check found it.
    #[serde(rename = "LatestKnown", default, skip_serializing_if = "Option::is_none")]
    pub latest_known: Option<KnownRelease>,
    /// The file in that release for this machine and install (cleared when
    /// a check finds another tag without one).
    #[serde(rename = "LatestAsset", default, skip_serializing_if = "Option::is_none")]
    pub latest_asset: Option<KnownAsset>,
    /// An update handed off to the new build. The next start that is still
    /// older than its tag says it didn't install; any start clears it.
    #[serde(rename = "UpdateAttempt", default, skip_serializing_if = "Option::is_none")]
    pub update_attempt: Option<UpdateAttempt>,
}

/// A release, as much of it as Snapflare keeps.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnownRelease {
    #[serde(rename = "Tag")]
    pub tag: String,
    /// `YYYY-MM-DD`, or empty.
    #[serde(rename = "Date", default)]
    pub date: String,
    /// The notes as plain text (`update_check::plain_text`).
    #[serde(rename = "Notes", default)]
    pub notes: String,
    /// The oldest Windows build it runs on, from its `floor.json`; `None`
    /// for a release without one, which runs on `brand::WINDOWS_FLOOR`.
    #[serde(rename = "WindowsFloor", default, skip_serializing_if = "Option::is_none")]
    pub windows_floor: Option<u32>,
}

/// Whether release `tag` is newer than `version` (the running build). A
/// leading `v` goes, anything from `-` or `+` on is cut, and each side is
/// padded to three numeric parts. A pre-release is never newer than its own
/// core version, and a tag that isn't numbers is never newer.
pub fn is_newer(tag: &str, version: &str) -> bool {
    // A pre-release of the running version has the same core, so it is not
    // greater; one of a later version is.
    let (Some((t, _)), Some((v, _))) = (core_of(tag), core_of(version)) else { return false };
    t > v
}

/// `tag` as three numbers, and whether it carried a pre-release part.
fn core_of(tag: &str) -> Option<([u64; 3], bool)> {
    let s = tag.trim();
    let s = s.strip_prefix(['v', 'V']).unwrap_or(s);
    let cut = s.find(['-', '+']).unwrap_or(s.len());
    let pre = s[cut..].starts_with('-');
    let parts: Vec<&str> = s[..cut].split('.').collect();
    if parts.is_empty() || parts.len() > 3 { return None; }
    let mut out = [0u64; 3];
    for (i, p) in parts.iter().enumerate() {
        if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) { return None; }
        out[i] = p.parse().ok()?;
    }
    Some((out, pre))
}

/// A release file for this machine.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnownAsset {
    #[serde(rename = "Url")]
    pub url: String,
    #[serde(rename = "Sha256", default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    #[serde(rename = "Size", default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    /// The release it belongs to.
    #[serde(rename = "Tag")]
    pub tag: String,
}

/// An update this copy handed off to.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateAttempt {
    #[serde(rename = "Tag")]
    pub tag: String,
    /// How it was installed: `msi`, `swap` or `appimage`.
    #[serde(rename = "Kind")]
    pub kind: String,
    /// When, in Unix seconds.
    #[serde(rename = "At")]
    pub at: u64,
}

impl AppState {
    /// The state as `state.json` holds it. Anything unreadable or out of
    /// range reads as nothing remembered.
    pub fn from_json(text: &str) -> AppState {
        let mut s: AppState = serde_json::from_str(text).unwrap_or_default();
        s.last_region = s.last_region.filter(|r| valid_rect(*r));
        s
    }
}

/// Now, in Unix seconds (0 before 1970).
pub fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// A rectangle a capture could have taken: positive size, and no edge past
/// what `i32` math can reach.
pub fn valid_rect(r: [i32; 4]) -> bool {
    let [x, y, w, h] = r;
    w > 0 && h > 0 && w <= 1 << 16 && h <= 1 << 16 && x.checked_add(w).is_some() && y.checked_add(h).is_some()
        && x.abs() < 1 << 20 && y.abs() < 1 << 20
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_fang_1_7_1_state_file_keeps_its_last_region() {
        // As Frame Fang 1.7.1 wrote it (serde_json pretty).
        let text = "{\n  \"LastRegion\": [\n    -1920,\n    0,\n    800,\n    600\n  ]\n}";
        assert_eq!(AppState::from_json(text).last_region, Some([-1920, 0, 800, 600]));
    }

    #[test]
    fn nonsense_reads_as_nothing_remembered() {
        assert_eq!(AppState::from_json("{\"LastRegion\":[0,0,2147483647,1]}").last_region, None,
                   "a size i32 math overflows on is dropped");
        assert_eq!(AppState::from_json("{\"LastRegion\":[0,0,0,10]}").last_region, None);
        assert_eq!(AppState::from_json("not json"), AppState::default());
    }
}
