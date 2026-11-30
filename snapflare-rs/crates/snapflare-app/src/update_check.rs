//! Finding out about a newer Snapflare: GitHub's newest release, the file in
//! it for this machine and install, its checksum, and its notes as text.
//!
//! The lookup is an `UpdateCheck` job (`snapflare_workers::update`, with
//! `curl`, which every desktop OS we ship for has: macOS 10.15+, Windows 10
//! 1803+, any current Linux); what it found is judged here. The tray loop
//! owns the one lookup in flight; the Settings Updates page and the daily
//! check both ask it, and both read what it stores in `state.json`.
//!
//! How a newer release is offered depends on how this copy was installed
//! (`snapflare_core::install_channel`):
//!
//! - an install the app owns, with an asset it knows how to swap in (the
//!   MSI, the Windows portable exe, a Linux tarball, an AppImage): Update now
//!   downloads, checks and installs in place;
//! - an install it owns but can't swap (a Mac app bundle, say): Download
//!   opens the asset in the browser;
//! - an install a package manager owns: no download at all, but the exact
//!   upgrade command, which a button copies.

use std::time::Duration;

use snapflare_core::app_state::{KnownAsset, KnownRelease};
use snapflare_core::install_channel::InstallChannel;
pub(crate) use snapflare_platform::jobs::{GithubRelease, RawAsset};

/// Every release, for See all releases.
pub(crate) fn releases_page() -> String { format!("https://github.com/{}/releases", snapflare_core::brand::REPO) }

/// What one lookup found, ready to store and show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Found {
    pub release: KnownRelease,
    /// The file for this machine and install, if the release has one.
    pub asset: Option<KnownAsset>,
}

/// Why this copy can't update itself, when a package manager owns it: the
/// words the Updates page shows.
pub(crate) fn refusal(installed: InstallChannel) -> Option<String> {
    installed.is_package_managed().then(|| {
        let label = installed.label();
        format!("this Snapflare was installed as {} {label}; update it with that package manager instead.", article(label))
    })
}

/// "a" or "an" for a channel label, so the refusal reads naturally.
fn article(label: &str) -> &'static str {
    match label.chars().next() {
        Some(first) if "aeiouAEIOU".contains(first) => "an",
        _ => "a",
    }
}

/// The hash for `want_filename` in a `SHA256SUMS` file, in lowercase. Reads
/// the GNU `sha256sum` layout (`<hash>  <name>`, or `<hash> *<name>` in binary
/// mode) and also the BSD `shasum --tag` layout (`SHA256 (<name>) = <hash>`)
/// in case the release job ever switches. Blank lines, `#` comments, CRLF
/// endings and extra spaces are all fine. A line only counts if its hash is
/// 64 hex digits.
pub fn parse_sha256sums(text: &str, want_filename: &str) -> Option<String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .find_map(|line| {
            gnu_sums_entry(line)
                .into_iter()
                .chain(bsd_sums_entry(line))
                .find(|&(name, hash)| name == want_filename && is_sha256_hex(hash))
                .map(|(_, hash)| hash.to_ascii_lowercase())
        })
}

/// `(name, hash)` from a GNU line: the hash, whitespace, then the name with
/// an optional `*` in front.
fn gnu_sums_entry(line: &str) -> Option<(&str, &str)> {
    let (hash, rest) = line.split_once(char::is_whitespace)?;
    Some((rest.trim_start().trim_start_matches('*').trim(), hash))
}

/// `(name, hash)` from a BSD line, `SHA256 (<name>) = <hash>`.
fn bsd_sums_entry(line: &str) -> Option<(&str, &str)> {
    let (name, after) = line.strip_prefix("SHA256 (")?.split_once(')')?;
    let (_, hash) = after.split_once('=')?;
    Some((name, hash.trim()))
}

fn is_sha256_hex(candidate: &str) -> bool {
    candidate.len() == 64 && candidate.chars().all(|c| c.is_ascii_hexdigit())
}

/// `found_in`, refusing a release whose checksums don't list the file it
/// would offer (a sums file that lists it is the only way it installs).
/// `None`: a newer release whose `floor.json` could not be read, which is
/// not offered at this check and leaves what is known as it was.
pub(crate) fn checked(raw: GithubRelease, install: InstallChannel, os: &str, arch: &str) -> Result<Option<Found>, String> {
    if raw.floor_unread { return Ok(None); }
    let has_sums = raw.sums_url.is_some();
    let found = found_in(raw, install, os, arch);
    if let Some(a) = found.asset.as_ref().filter(|a| has_sums && a.sha256.is_none()) {
        return Err(format!("the release's checksums don't list {}", file_name_of(&a.url)));
    }
    Ok(Some(found))
}

/// How often the daily check asks the wall clock whether a check is due
/// (Windows sets the signals thread's timer for `next_due` instead), and how
/// long it waits after the app starts before its first look.
#[cfg(not(target_os = "windows"))]
pub(crate) const POLL_EVERY: Duration = Duration::from_secs(60);
pub(crate) const FIRST_LOOK: Duration = Duration::from_secs(90);
/// A day between successful checks; six hours before a failed one is tried
/// again.
pub(crate) const DAY_SECS: u64 = 24 * 60 * 60;
pub(crate) const RETRY_SECS: u64 = 6 * 60 * 60;

/// Whether the daily check should run now: it is switched on; the last
/// successful check is missing, in the future (a clock set back), or a day
/// or more ago; and no attempt (an offline start, say) was made in the last
/// six hours. All in wall-clock seconds, so a PC that slept through the day
/// still checks on its next poll.
pub(crate) fn due(on: bool, last_ok: Option<u64>, last_attempt: Option<u64>, now: u64) -> bool {
    let old = |t: Option<u64>, span: u64| match t {
        None => true,
        Some(t) if t > now => true,
        Some(t) => now - t >= span,
    };
    on && old(last_ok, DAY_SECS) && old(last_attempt, RETRY_SECS)
}

/// When [`due`] next becomes true, in wall-clock seconds (`now` itself when
/// it already is), or `None` with checks off: the time the update timer is
/// set for.
pub(crate) fn next_due(on: bool, last_ok: Option<u64>, last_attempt: Option<u64>, now: u64) -> Option<u64> {
    let from = |t: Option<u64>, span: u64| match t {
        Some(t) if t <= now => t.saturating_add(span).max(now),
        _ => now,
    };
    on.then(|| from(last_ok, DAY_SECS).max(from(last_attempt, RETRY_SECS)))
}

/// Whether release `tag` is newer than the running build (core's, so the
/// update check's worker asks the same question before it reads a floor).
pub(crate) use snapflare_core::app_state::is_newer;

/// The status card's second line while Update now downloads (the title
/// already names the version), and how full the bar is (`None` while the
/// size is unknown).
pub(crate) fn update_progress(got: u64, total: Option<u64>) -> (String, Option<f32>) {
    let mb = |bytes: u64| bytes as f64 / 1_048_576.0;
    match total.filter(|t| *t > 0) {
        None => (format!("{:.1} MB", mb(got)), None),
        Some(all) => {
            let f = (got as f64 / all as f64).min(1.0);
            (format!("{:.1} of {:.1} MB  \u{00B7}  {}%", mb(got.min(all)), mb(all), (f * 100.0).floor()), Some(f as f32))
        }
    }
}

// ── The release, from GitHub ────────────────────────────────────────────────

/// What `raw` offers a machine running `os` on `arch` installed as `install`.
pub(crate) fn found_in(raw: GithubRelease, install: InstallChannel, os: &str, arch: &str) -> Found {
    let asset = pick_for(&raw.assets, install, os, arch).map(|url| {
        let sha256 = parse_sha256sums(&raw.sha256sums, file_name_of(&url));
        let size = raw.assets.iter().find(|a| a.browser_download_url == url).map(|a| a.size).filter(|&n| n > 0);
        KnownAsset { url, sha256, size, tag: raw.tag_name.clone() }
    });
    Found {
        release: KnownRelease {
            tag: raw.tag_name, date: date_of(&raw.published), notes: plain_text(&raw.body), windows_floor: raw.windows_floor,
        },
        asset,
    }
}

/// Whether a release whose `floor.json` names `floor` runs on Windows build
/// `this_build`. A release without one runs on `brand::WINDOWS_FLOOR`, the
/// floor of every release so far. A build that could not be read (0) is
/// taken as new enough: the installer's own check stays the backstop.
pub(crate) fn runs_here(floor: Option<u32>, this_build: u32) -> bool {
    this_build == 0 || floor.unwrap_or(snapflare_core::brand::WINDOWS_FLOOR) <= this_build
}

/// This PC's Windows build, read once (0 when it can't be read, and on other
/// systems, where no release names a floor).
pub(crate) fn this_windows_build() -> u32 {
    #[cfg(windows)]
    {
        static BUILD: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
        *BUILD.get_or_init(crate::recording_indicator::windows_build_number)
    }
    #[cfg(not(windows))]
    0
}

/// The date part of an ISO-8601 time: `2026-05-17T18:22:11Z` is
/// `2026-05-17`. Empty when there is too little to be a date.
pub(crate) fn date_of(iso: &str) -> String {
    iso.get(..10).unwrap_or("").to_owned()
}

/// The Windows installer.
const MSI: &str = "Snapflare.msi";
/// The Windows portable build, the app itself.
const PORTABLE_EXE: &str = "Snapflare-portable.exe";

/// Each OS and architecture's release file (named as in
/// `.github/workflows/release.yml`), found anywhere in an asset's name,
/// case aside. Macs get the `.dmg`, which updates through the browser.
const PLATFORM_ASSETS: [(&str, &str, &str); 5] = [
    ("linux", "x86_64", "snapflare-linux-x86_64-portable.tar.gz"),
    ("linux", "aarch64", "snapflare-linux-arm64-portable.tar.gz"),
    ("macos", "aarch64", "snapflare-macos-arm64.dmg"),
    ("macos", "x86_64", "snapflare-macos-x64.dmg"),
    ("windows", "x86_64", "snapflare-windows-x86_64.zip"),
];

pub(crate) fn pick_for(assets: &[RawAsset], install: InstallChannel, os: &str, arch: &str) -> Option<String> {
    let url = |a: &RawAsset| a.browser_download_url.clone();
    // A running AppImage lives in a read-only mount, so only another
    // AppImage (for this architecture) can replace it. Without one, offer
    // nothing rather than a file that can't be installed.
    if install == InstallChannel::AppImage {
        let tokens = arch_tokens(arch);
        return assets.iter().find(|a| {
            let name = a.name.to_ascii_lowercase();
            name.ends_with(".appimage") && tokens.iter().any(|t| name.contains(t))
        }).map(url);
    }
    // On 64-bit Windows, exact names come first: the MSI for an MSI install
    // (msiexec upgrades it in place and keeps Add/Remove Programs right),
    // then the loose portable exe.
    let exact: &[&str] = match (os, arch) {
        ("windows", "x86_64") if install == InstallChannel::WindowsMsi => &[MSI, PORTABLE_EXE],
        ("windows", "x86_64") => &[PORTABLE_EXE],
        _ => &[],
    };
    if let Some(a) = exact.iter().find_map(|want| assets.iter().find(|a| a.name.eq_ignore_ascii_case(want))) {
        return Some(url(a));
    }
    let (_, _, needle) = PLATFORM_ASSETS.iter().find(|(o, a, _)| *o == os && *a == arch)?;
    assets.iter().find(|a| a.name.to_ascii_lowercase().contains(needle)).map(url)
}

/// How asset names spell an architecture, most specific first, so an ARM
/// machine never takes an x86_64 AppImage.
fn arch_tokens(arch: &str) -> &'static [&'static str] {
    match arch {
        "x86_64" => &["x86_64", "amd64", "x64"],
        "aarch64" => &["aarch64", "arm64"],
        _ => &[],
    }
}

/// The file name at the end of a download URL, without any query.
pub(crate) fn file_name_of(url: &str) -> &str {
    let last = url.rsplit('/').next().unwrap_or(url);
    last.split('?').next().unwrap_or(last)
}

/// Whether Snapflare knows how to install a file shaped like `url` over an
/// install of `install`. The install kind says whether it may be replaced at
/// all; this says whether it can be done with this file. When not (an MSI
/// install offered only a zip, say), the browser downloads it instead.
pub(crate) fn asset_supports_self_install(url: &str, install: InstallChannel) -> bool {
    let name = file_name_of(url).to_ascii_lowercase();
    let endings: &[&str] = match install {
        InstallChannel::WindowsMsi => &[".msi"],
        InstallChannel::AppImage => &[".appimage"],
        // The portable exe, or the zip older releases put it in.
        InstallChannel::WindowsPortable => &[".exe", ".zip"],
        // A loose binary from the tarball or install.sh: the one portable
        // layout whose swap is proven, and only on Linux.
        InstallChannel::Portable if cfg!(target_os = "linux") => &[".tar.gz", ".tgz"],
        _ => &[],
    };
    endings.iter().any(|e| name.ends_with(e))
}

/// Release notes markdown as plain text: headings (`##` and `###`) become
/// `# ` lines the pane draws as headings, `- ` and `* ` bullets become `• `,
/// and the inline marks go (see [`plain_inline`]). Line breaks stay.
pub(crate) fn plain_text(md: &str) -> String {
    let mut text = String::with_capacity(md.len());
    for line in md.lines() {
        let line = line.trim_end_matches('\r');
        let line = match line.strip_prefix("### ").or_else(|| line.strip_prefix("## ")) {
            Some(heading) => format!("# {heading}"),
            None => line.to_owned(),
        };
        let body = line.trim_start();
        let line = match body.strip_prefix("- ").or_else(|| body.strip_prefix("* ")) {
            Some(item) => format!("{}\u{2022} {item}", " ".repeat(line.len() - body.len())),
            None => line,
        };
        text += &plain_inline(&line);
        text += "\n";
    }
    text
}

/// One line of markdown without its inline marks: every `*`, `_` and
/// backquote is dropped, and `[text](url)` reads `text (url)`.
pub(crate) fn plain_inline(s: &str) -> String {
    let flat: String = s.chars().filter(|c| !matches!(c, '*' | '_' | '`')).collect();
    let mut unlinked = String::with_capacity(flat.len());
    let mut rest = flat.as_str();
    while let Some(open) = rest.find('[') {
        unlinked += &rest[..open];
        rest = &rest[open + 1..];
        let link = rest.split_once(']')
            .and_then(|(text, after)| Some((text, after.strip_prefix('(')?.split_once(')')?)));
        match link {
            Some((text, (url, after))) => {
                unlinked += &format!("{text} ({url})");
                rest = after;
            }
            None => unlinked.push('['),
        }
    }
    unlinked + rest
}

/// Wrap `text` into lines no wider than `max_px` as `width` measures them.
/// Each line break in `text` ends a line, blank lines stay as empty ones so
/// paragraphs keep apart, a `# ` heading keeps its marker on every piece, and
/// a word too long for a line gets one to itself.
pub(crate) fn wrap_notes(text: &str, max_px: f32, width: &dyn Fn(&str) -> f32) -> Vec<String> {
    let mut lines = Vec::new();
    for source in text.lines() {
        if source.trim().is_empty() {
            lines.push(String::new());
            continue;
        }
        let (marker, words) = match source.strip_prefix("# ") {
            Some(rest) => ("# ", rest),
            None => ("", source),
        };
        let mut line = String::new();
        let mut started = false;
        for word in words.split(' ') {
            if word.is_empty() {
                if started { line.push(' '); }
                continue;
            }
            if !started {
                line.push_str(word);
                started = true;
                continue;
            }
            let probe = format!("{line} {word}");
            if width(&probe) <= max_px {
                line = probe;
            } else {
                lines.push(format!("{marker}{line}"));
                line = word.to_owned();
            }
        }
        if started { lines.push(format!("{marker}{line}")); }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_release_is_on_the_repository_page() {
        assert_eq!(releases_page(), "https://github.com/winters27/snapflare/releases");
    }

    const LINUX_HASH: &str = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08";
    const WINDOWS_HASH: &str = "7777777777777777777777777777777777777777777777777777777777777777";

    #[test]
    fn sums_gnu_layout_finds_each_file() {
        let mac_hash = "ab".repeat(32);
        let sums = format!(
            "{LINUX_HASH}  Snapflare-linux-x86_64-portable.tar.gz\n\
             {WINDOWS_HASH}  Snapflare-portable.exe\n\
             {mac_hash}  Snapflare-macos-arm64.dmg\n"
        );
        assert_eq!(parse_sha256sums(&sums, "Snapflare-linux-x86_64-portable.tar.gz").as_deref(), Some(LINUX_HASH));
        assert_eq!(parse_sha256sums(&sums, "Snapflare-portable.exe").as_deref(), Some(WINDOWS_HASH));
        assert_eq!(parse_sha256sums(&sums, "Snapflare.msi"), None);
    }

    #[test]
    fn sums_accept_crlf_and_the_binary_mode_star() {
        let hash = "0f1e2d3c".repeat(8);
        let sums = format!("{hash} *Snapflare.msi\r\n");
        assert_eq!(parse_sha256sums(&sums, "Snapflare.msi"), Some(hash));
    }

    #[test]
    fn sums_bsd_layout_is_lowercased() {
        let sums = format!("SHA256 (Snapflare-portable.exe) = {}\n", "BEEF".repeat(16));
        assert_eq!(parse_sha256sums(&sums, "Snapflare-portable.exe"), Some("beef".repeat(16)));
        assert_eq!(parse_sha256sums(&sums, "Snapflare.msi"), None);
    }

    #[test]
    fn sums_skip_comments_and_blank_lines() {
        let hash = "fedcba98".repeat(8);
        let sums = format!("# release v1.6.2\n\n \t \n{hash}  Snapflare.msi\n");
        assert_eq!(parse_sha256sums(&sums, "Snapflare.msi"), Some(hash));
    }

    #[test]
    fn sums_ignore_hashes_of_the_wrong_length_or_alphabet() {
        assert_eq!(parse_sha256sums("cafe  Snapflare.msi\n", "Snapflare.msi"), None);
        let not_hex = "z".repeat(64);
        assert_eq!(parse_sha256sums(&format!("{not_hex}  Snapflare.msi\n"), "Snapflare.msi"), None);
        // A bad line for the same name does not hide a good one later.
        let sums = format!("cafe  Snapflare.msi\n{LINUX_HASH}  Snapflare.msi\n");
        assert_eq!(parse_sha256sums(&sums, "Snapflare.msi").as_deref(), Some(LINUX_HASH));
    }

    #[test]
    fn sums_need_an_exact_name_match() {
        let sums = format!("{LINUX_HASH}  Snapflare.msi\n");
        assert_eq!(parse_sha256sums(&sums, "Snapflare"), None);
        assert_eq!(parse_sha256sums(&sums, "Snapflare.MSI"), None);
    }

    #[test]
    fn refusal_uses_the_right_article() {
        assert_eq!(article("AppImage"), "an");
        assert_eq!(article("Homebrew cask"), "a");
        assert_eq!(article("system package"), "a");
        assert_eq!(article(""), "a");
    }

    fn asset(name: &str) -> RawAsset {
        RawAsset { name: name.to_owned(), browser_download_url: format!("https://dl.example/{name}"), size: 0 }
    }

    /// Every file a full release carries.
    fn full_release() -> Vec<RawAsset> {
        [
            "Snapflare.msi", "Snapflare-portable.exe",
            "Snapflare-macos-arm64.dmg", "Snapflare-macos-x64.dmg",
            "Snapflare-linux-x86_64.AppImage", "Snapflare-linux-aarch64.AppImage",
            "Snapflare-linux-x86_64-portable.tar.gz", "Snapflare-linux-arm64-portable.tar.gz",
            "SHA256SUMS",
        ].into_iter().map(asset).collect()
    }

    fn picked(assets: &[RawAsset], channel: InstallChannel, os: &str, arch: &str) -> Option<String> {
        pick_for(assets, channel, os, arch).map(|u| file_name_of(&u).to_owned())
    }

    #[test]
    fn newer_means_a_higher_core_version_and_never_a_pre_release_of_it() {
        // The `same_version` cases: equal however the tag is written.
        for (tag, version) in [("v1.3.0", "1.3.0"), ("1.3", "1.3.0"), (" V2 ", "2.0.0"), ("v0", "0.0.0")] {
            assert!(!is_newer(tag, version), "{tag} vs {version}");
        }
        assert!(is_newer("v1.3.1", "1.3.0"));
        assert!(is_newer("v1.30", "1.3.0"));
        assert!(is_newer("v2", "1.9.9"));
        assert!(is_newer("v1.8.0", "1.7.1"));
        assert!(!is_newer("v1.7.0", "1.7.1"), "an older release is not an update");
        assert!(!is_newer("v1.3.0-beta", "1.3.0"), "a pre-release of the running version");
        assert!(!is_newer("v1.4.0-rc.1", "1.4.0"));
        assert!(is_newer("v1.4.0-rc.1", "1.3.9"), "a pre-release of a later version is later");
        assert!(is_newer("v1.4.0+build.7", "1.3.0"));
        assert!(!is_newer("v1.4.0+build.7", "1.4.0"), "build metadata is not a version");
        for junk in ["nightly", "", "v", "1..2", "1.2.3.4", "v1.x"] {
            assert!(!is_newer(junk, "0.0.1"), "{junk:?} is never newer");
        }
    }

    /// A release runs here when its floor is at or below this PC's build; a
    /// release with no floor.json runs on 1809 and up.
    #[test]
    fn a_release_runs_here_only_at_or_above_its_floor() {
        assert!(runs_here(None, 17763), "no floor.json: 1809");
        assert!(!runs_here(None, 17134), "1803 is below every release");
        assert!(runs_here(Some(19045), 19045));
        assert!(runs_here(Some(19045), 26100));
        assert!(!runs_here(Some(19045), 19044), "one build below");
        assert!(!runs_here(Some(22000), 19045), "Windows 11 only, on Windows 10");
        assert!(runs_here(Some(22000), 0), "an unreadable build is not refused");
    }

    #[test]
    fn the_daily_check_is_due_once_a_day_by_the_wall_clock() {
        let now = 1_800_000_000;
        assert!(!due(false, None, None, now), "off means never");
        assert!(due(true, None, None, now), "never checked");
        assert!(!due(true, Some(now - 3600), Some(now - 3600), now));
        assert!(due(true, Some(now - DAY_SECS), Some(now - DAY_SECS), now), "exactly a day");
        assert!(due(true, Some(now - 3 * DAY_SECS), Some(now - 3 * DAY_SECS), now), "a PC that slept through the day");
        assert!(due(true, Some(now + 600), None, now), "a clock set back");
        // An offline start: the attempt failed an hour ago, the last success
        // was two days ago. Retried six hours after the attempt, not before.
        assert!(!due(true, Some(now - 2 * DAY_SECS), Some(now - 3600), now));
        assert!(due(true, Some(now - 2 * DAY_SECS), Some(now - RETRY_SECS), now));
    }

    /// `next_due` and `due` agree on every case of `due`'s test: due now
    /// exactly when the next due time is now, and due at that time when it
    /// is later.
    #[test]
    fn the_timer_time_agrees_with_due() {
        let now = 1_800_000_000;
        let cases = [
            (false, None, None),
            (true, None, None),
            (true, Some(now - 3600), Some(now - 3600)),
            (true, Some(now - DAY_SECS), Some(now - DAY_SECS)),
            (true, Some(now - 3 * DAY_SECS), Some(now - 3 * DAY_SECS)),
            (true, Some(now + 600), None),
            (true, Some(now - 2 * DAY_SECS), Some(now - 3600)),
            (true, Some(now - 2 * DAY_SECS), Some(now - RETRY_SECS)),
        ];
        for (on, ok, attempt) in cases {
            let next = next_due(on, ok, attempt, now);
            assert_eq!(due(on, ok, attempt, now), next == Some(now), "{on} {ok:?} {attempt:?}");
            if let Some(at) = next {
                assert!(at >= now);
                assert!(due(on, ok, attempt, at), "due at its time: {ok:?} {attempt:?}");
                if at > now { assert!(!due(on, ok, attempt, at - 1), "not a second before: {ok:?} {attempt:?}"); }
            } else {
                assert!(!on);
            }
        }
    }

    #[test]
    fn progress_counts_megabytes() {
        let mb = 1 << 20;
        assert_eq!(update_progress(3 * mb, Some(9 * mb)), ("3.0 of 9.0 MB  \u{00B7}  33%".to_owned(), Some(1.0 / 3.0)));
        assert_eq!(update_progress(9 * mb, Some(9 * mb)).1, Some(1.0));
        assert_eq!(update_progress(2 * mb, None), ("2.0 MB".to_owned(), None));
    }

    #[test]
    fn every_platform_takes_its_own_file_from_a_full_release() {
        let all = full_release();
        let cases = [
            (InstallChannel::WindowsMsi, "windows", "x86_64", Some("Snapflare.msi")),
            (InstallChannel::WindowsPortable, "windows", "x86_64", Some("Snapflare-portable.exe")),
            (InstallChannel::Scoop, "windows", "x86_64", Some("Snapflare-portable.exe")),
            (InstallChannel::MacAppBundle, "macos", "aarch64", Some("Snapflare-macos-arm64.dmg")),
            (InstallChannel::HomebrewCask, "macos", "x86_64", Some("Snapflare-macos-x64.dmg")),
            (InstallChannel::Portable, "linux", "x86_64", Some("Snapflare-linux-x86_64-portable.tar.gz")),
            (InstallChannel::Portable, "linux", "aarch64", Some("Snapflare-linux-arm64-portable.tar.gz")),
            (InstallChannel::AppImage, "linux", "x86_64", Some("Snapflare-linux-x86_64.AppImage")),
            (InstallChannel::AppImage, "linux", "aarch64", Some("Snapflare-linux-aarch64.AppImage")),
            (InstallChannel::WindowsPortable, "windows", "aarch64", None),
            (InstallChannel::Portable, "freebsd", "x86_64", None),
        ];
        for (channel, os, arch, want) in cases {
            assert_eq!(picked(&all, channel, os, arch).as_deref(), want, "{channel:?} on {os}/{arch}");
        }
    }

    #[test]
    fn windows_falls_back_from_the_msi_to_the_portable_exe_then_the_old_zip() {
        let no_msi = vec![asset("Snapflare-portable.exe"), asset("snapflare-windows-x86_64.zip")];
        assert_eq!(picked(&no_msi, InstallChannel::WindowsMsi, "windows", "x86_64").as_deref(), Some("Snapflare-portable.exe"));
        let old = vec![asset("Snapflare-windows-x86_64.zip")];
        assert_eq!(picked(&old, InstallChannel::WindowsMsi, "windows", "x86_64").as_deref(), Some("Snapflare-windows-x86_64.zip"));
        let lookalike = vec![asset("SNAPFLARE.MSI"), asset("Snapflare.msi.sig")];
        assert_eq!(picked(&lookalike, InstallChannel::WindowsMsi, "windows", "x86_64").as_deref(), Some("SNAPFLARE.MSI"));
    }

    #[test]
    fn an_appimage_is_only_ever_offered_an_appimage_for_its_architecture() {
        let mixed = vec![asset("snapflare-linux-x86_64.tar.gz"), asset("snapflare-x86_64.AppImage"), asset("SHA256SUMS")];
        assert_eq!(picked(&mixed, InstallChannel::AppImage, "linux", "x86_64").as_deref(), Some("snapflare-x86_64.AppImage"));
        assert_eq!(picked(&mixed, InstallChannel::AppImage, "linux", "aarch64"), None);
        let none = vec![asset("snapflare-linux-x86_64.tar.gz"), asset("Snapflare.msi")];
        assert_eq!(picked(&none, InstallChannel::AppImage, "linux", "x86_64"), None);
        assert_eq!(picked(&mixed, InstallChannel::AppImage, "linux", "riscv64"), None);
    }

    #[test]
    fn installing_in_place_depends_on_the_file_as_well_as_the_install() {
        let msi = "https://dl.example/Snapflare.msi";
        let zip = "https://dl.example/snapflare-windows-x86_64.zip";
        let exe = "https://dl.example/Snapflare-portable.exe";
        let tarball = "https://dl.example/snapflare-linux-x86_64.tar.gz";
        assert!(asset_supports_self_install(msi, InstallChannel::WindowsMsi));
        assert!(!asset_supports_self_install(zip, InstallChannel::WindowsMsi));
        assert!(asset_supports_self_install(zip, InstallChannel::WindowsPortable));
        assert!(asset_supports_self_install(exe, InstallChannel::WindowsPortable));
        assert!(asset_supports_self_install("https://dl.example/snapflare-x86_64.AppImage?t=1", InstallChannel::AppImage));
        assert!(!asset_supports_self_install(tarball, InstallChannel::AppImage));
        assert_eq!(asset_supports_self_install(tarball, InstallChannel::Portable), cfg!(target_os = "linux"));
        for channel in [
            InstallChannel::Snap, InstallChannel::Flatpak, InstallChannel::HomebrewCask,
            InstallChannel::HomebrewFormula, InstallChannel::LinuxSystemPackage, InstallChannel::Scoop,
            InstallChannel::MacAppBundle,
        ] {
            for url in [msi, zip, exe, tarball] {
                assert!(!asset_supports_self_install(url, channel), "{channel:?} must not self-install {url}");
            }
        }
    }

    #[test]
    fn a_file_name_drops_the_path_and_the_query() {
        assert_eq!(file_name_of("https://x/releases/download/v1/Snapflare.msi?sig=abc"), "Snapflare.msi");
        assert_eq!(file_name_of("Snapflare.msi"), "Snapflare.msi");
        assert_eq!(file_name_of("https://x/dir/"), "");
    }

    #[test]
    fn the_release_date_is_the_first_ten_characters() {
        assert_eq!(date_of("2026-05-17T18:22:11Z"), "2026-05-17");
        assert_eq!(date_of("2026-05"), "");
        assert_eq!(date_of(""), "");
        assert_eq!(date_of("2026-05-1\u{e9}T"), "");
    }

    #[test]
    fn a_generated_release_body_reads_as_plain_text() {
        let body = [
            "## What's new",
            "* fix(docs): drop stale icon.svg by @someone in https://github.com/winters27/snapflare/pull/37",
            "",
            "**Full Changelog**: https://github.com/winters27/snapflare/compare/v0.3.6...v0.3.7",
        ].join("\n");
        let out = plain_text(&body);
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines[0], "# What's new");
        assert!(lines[1].starts_with("\u{2022} fix(docs)"), "{out:?}");
        assert_eq!(lines[2], "");
        assert!(lines[3].starts_with("Full Changelog: "), "{out:?}");
    }

    #[test]
    fn bullets_keep_their_indent_and_headings_their_marker() {
        let out = plain_text("### Fixed\n  - nested `code`\r\n#### deep\n-not a bullet");
        assert_eq!(out, "# Fixed\n  \u{2022} nested code\n#### deep\n-not a bullet\n");
    }

    #[test]
    fn links_read_as_text_then_url() {
        assert_eq!(plain_inline("see [the release](https://github.com/a/b/releases) now"),
                   "see the release (https://github.com/a/b/releases) now");
        assert_eq!(plain_inline("[x] done, [y](no close"), "[x] done, [y](no close");
        assert_eq!(plain_inline("a [b] (c) [d](e)"), "a [b] (c) d (e)");
        assert_eq!(plain_inline("snake_case and **bold**"), "snakecase and bold");
    }

    #[test]
    fn notes_wrap_to_the_pane_and_keep_paragraphs_apart() {
        let w = |s: &str| s.chars().count() as f32;
        let lines = wrap_notes("aaaa bbbb cccc\n\n# head ing more\nwordthatistoolong x", 9.0, &w);
        // A heading is measured without its marker (it isn't drawn).
        assert_eq!(lines, ["aaaa bbbb", "cccc", "", "# head ing", "# more", "wordthatistoolong", "x"]);
        assert_eq!(wrap_notes("a  b", 500.0, &w), ["a  b"]);
        assert!(wrap_notes("", 100.0, &w).is_empty());
    }

    #[test]
    fn a_release_finds_its_file_hash_and_size() {
        let hash = "ab".repeat(32);
        let mut assets = full_release();
        for a in &mut assets { a.size = 1234; }
        let raw = GithubRelease {
            tag_name: "v0.0.1".into(),
            body: "## Notes\n- one".into(),
            published: "2020-01-02T00:00:00Z".into(),
            assets,
            sums_url: None,
            sha256sums: format!("{hash}  Snapflare-linux-x86_64-portable.tar.gz\n"),
            floor_url: Some("https://dl.example/floor.json".into()),
            windows_floor: Some(19045),
            floor_unread: false,
        };
        let found = found_in(raw, InstallChannel::Portable, "linux", "x86_64");
        assert_eq!(found.release.windows_floor, Some(19045), "the floor is kept with the release");
        assert_eq!(found.release.date, "2020-01-02");
        assert_eq!(found.release.notes, "# Notes\n\u{2022} one\n");
        let a = found.asset.expect("the tarball");
        assert_eq!(file_name_of(&a.url), "Snapflare-linux-x86_64-portable.tar.gz");
        assert_eq!(a.sha256.as_deref(), Some(hash.as_str()));
        assert_eq!(a.size, Some(1234));
        assert_eq!(a.tag, "v0.0.1");
    }

    #[test]
    fn checksums_that_skip_the_file_refuse_the_release() {
        let raw = |sums: &str, url: Option<&str>| GithubRelease {
            tag_name: "v9.0.0".into(), body: String::new(), published: String::new(), assets: full_release(),
            sums_url: url.map(str::to_owned), sha256sums: sums.into(), floor_url: None, windows_floor: None,
            floor_unread: false,
        };
        let hash = "cd".repeat(32);
        let listed = format!("{hash}  Snapflare-linux-x86_64-portable.tar.gz\n");
        assert!(checked(raw(&listed, Some("https://dl/SHA256SUMS")), InstallChannel::Portable, "linux", "x86_64").is_ok());
        let other = format!("{hash}  Snapflare.msi\n");
        let err = checked(raw(&other, Some("https://dl/SHA256SUMS")), InstallChannel::Portable, "linux", "x86_64").unwrap_err();
        assert_eq!(err, "the release's checksums don't list Snapflare-linux-x86_64-portable.tar.gz");
        // A release from before checksums still offers its file.
        assert!(checked(raw("", None), InstallChannel::Portable, "linux", "x86_64").unwrap().unwrap().asset.is_some());
        // A newer release whose floor.json couldn't be read: not offered
        // this time, and no error to show.
        let unread = GithubRelease { floor_unread: true, ..raw(&listed, Some("https://dl/SHA256SUMS")) };
        assert_eq!(checked(unread, InstallChannel::Portable, "linux", "x86_64"), Ok(None));
    }
}
