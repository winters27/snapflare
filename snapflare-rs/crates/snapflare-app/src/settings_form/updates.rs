//! What the Updates page says: the facts line and its one status card, from
//! what the tray knows (the stored check, the run in progress, how this copy
//! was installed). Pure, so every state can be rendered and tested.

use snapflare_core::app_state::{KnownAsset, KnownRelease};
use snapflare_core::install_channel::{InstallChannel, UpdateAction};

use super::layout::UpdateBtn;
use crate::update_check::{asset_supports_self_install, is_newer, runs_here};

/// An update run, as the page shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RunShown {
    Downloading { tag: String, got: u64, total: Option<u64> },
    /// Ready, waiting for something to finish; Restart now is offered only
    /// when what it waits for may be closed (an editor, pinned pictures).
    Ready { tag: String, waiting_for: &'static str, can_restart: bool },
    Installing { tag: String },
    Failed { tag: String, why: String },
    /// In place, but the new build wouldn't start.
    Installed { tag: String },
}

/// Everything the page needs from the tray.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct UpdatesInfo {
    pub installed: &'static str,
    pub latest: Option<KnownRelease>,
    pub asset: Option<KnownAsset>,
    /// The last check that reached GitHub, Unix seconds.
    pub last_check: Option<u64>,
    pub now: u64,
    /// Why the last check failed, when it did.
    pub error: Option<String>,
    pub checking: bool,
    pub switch_on: bool,
    pub action: UpdateAction,
    pub install: InstallChannel,
    pub run: Option<RunShown>,
    /// An update handed off earlier that didn't install.
    pub not_installed: Option<String>,
    /// This PC's Windows build (0 when unknown, and on other systems).
    pub windows_build: u32,
}

impl UpdatesInfo {
    pub(crate) fn empty() -> UpdatesInfo {
        UpdatesInfo {
            installed: crate::SHOWN_VERSION, latest: None, asset: None, last_check: None, now: 0, error: None,
            checking: false, switch_on: true, action: UpdateAction::BrowserDownload, install: InstallChannel::Portable,
            run: None, not_installed: None, windows_build: 0,
        }
    }

    /// The newest release is newer than this build.
    pub(crate) fn newer(&self) -> Option<&KnownRelease> {
        self.latest.as_ref().filter(|r| is_newer(&r.tag, self.installed))
    }

    /// The newest release is newer and runs on this PC's Windows: the only
    /// one ever offered.
    pub(crate) fn offered(&self) -> Option<&KnownRelease> {
        self.newer().filter(|r| runs_here(r.windows_floor, self.windows_build))
    }

    /// The newest release is newer but needs a newer Windows than this PC
    /// has, so this version is the last for it.
    pub(crate) fn too_new_here(&self) -> Option<&KnownRelease> {
        self.newer().filter(|r| !runs_here(r.windows_floor, self.windows_build))
    }

    /// The release file applies to the newest release, and it runs here.
    pub(crate) fn asset_for_latest(&self) -> Option<&KnownAsset> {
        let tag = &self.offered()?.tag;
        self.asset.as_ref().filter(|a| &a.tag == tag)
    }

    /// Update now can install it here.
    pub(crate) fn installs_in_place(&self) -> bool {
        matches!(self.action, UpdateAction::SelfInstall)
            && self.asset_for_latest().is_some_and(|a| asset_supports_self_install(&a.url, self.install))
    }

    /// The tray row's text: "Update to 1.8.1" while there is something to
    /// press, "Updating to 1.8.1..." during a run, else `None`.
    pub(crate) fn tray_row(&self) -> Option<String> {
        if let Some(run) = &self.run {
            return match run {
                RunShown::Failed { .. } | RunShown::Installed { .. } => None,
                RunShown::Downloading { tag, .. } | RunShown::Ready { tag, .. } | RunShown::Installing { tag } =>
                    Some(format!("Updating to {}...", plain(tag))),
            };
        }
        let r = self.offered()?;
        let offered = self.asset_for_latest().is_some() || matches!(self.action, UpdateAction::Managed { command: Some(_), .. });
        (self.switch_on && offered).then(|| format!("Update to {}", plain(&r.tag)))
    }
}

/// A tag without its `v`.
pub(crate) fn plain(tag: &str) -> &str { tag.trim().trim_start_matches(['v', 'V']) }

/// A reason as a sentence: capital first, one full stop.
pub(crate) fn sentence(why: &str) -> String {
    let t = why.trim().trim_end_matches('.');
    let mut c = t.chars();
    match c.next() {
        Some(f) => format!("{}{}.", f.to_uppercase(), c.as_str()),
        None => String::new(),
    }
}

/// How long ago `then` was, in words.
pub(crate) fn ago(then: u64, now: u64) -> String {
    let s = now.saturating_sub(then);
    match s {
        _ if then > now => "just now".to_owned(),
        0..=89 => "just now".to_owned(),
        90..=3599 => format!("{} minutes ago", (s + 30) / 60),
        3600..=5399 => "an hour ago".to_owned(),
        5400..=86_399 => format!("{} hours ago", (s + 1800) / 3600),
        86_400..=172_799 => "yesterday".to_owned(),
        _ => format!("{} days ago", s / 86_400),
    }
}

/// The facts line.
pub(crate) fn facts(info: &UpdatesInfo) -> String {
    let mut parts = vec![format!("Installed {}", info.installed)];
    if let Some(r) = &info.latest {
        parts.push(format!("Latest {}", plain(&r.tag)));
        if !r.date.is_empty() { parts.push(format!("Released {}", r.date)); }
    }
    parts.push(match info.last_check {
        Some(t) => format!("Checked {}", ago(t, info.now)),
        None => "Checked never".to_owned(),
    });
    parts.join("  \u{00B7}  ")
}

/// How a card's title reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tone { Plain, Good, Warn, Danger }

/// The status card.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Card {
    pub title: String,
    pub detail: String,
    pub tone: Tone,
    /// The main button first (drawn white), then quiet ones.
    pub buttons: Vec<UpdateBtn>,
    /// A progress bar: `Some(None)` for one with no known size.
    pub progress: Option<Option<f32>>,
}

/// The status card for `info`.
pub(crate) fn card(info: &UpdatesInfo) -> Card {
    let c = |title: String, detail: String, tone: Tone, buttons: Vec<UpdateBtn>| Card { title, detail, tone, buttons, progress: None };
    if let Some(run) = &info.run {
        return match run {
            RunShown::Downloading { tag, got, total } => {
                let (line, done) = crate::update_check::update_progress(*got, *total);
                Card { title: format!("Downloading Snapflare {}", plain(tag)), detail: line, tone: Tone::Plain, buttons: vec![], progress: Some(done) }
            }
            RunShown::Ready { tag, waiting_for, can_restart } => c(format!("Snapflare {} is ready", plain(tag)),
                format!("It restarts when {waiting_for}."), Tone::Good,
                if *can_restart { vec![UpdateBtn::RestartNow] } else { vec![] }),
            RunShown::Installing { tag } => c(format!("Installing Snapflare {}", plain(tag)),
                "Snapflare restarts by itself.".to_owned(), Tone::Plain, vec![]),
            RunShown::Failed { tag, why } => c(format!("The update to {} didn't finish", plain(tag)),
                sentence(why), Tone::Danger, vec![UpdateBtn::TryAgain, UpdateBtn::SeeReleases]),
            RunShown::Installed { tag } => c(format!("Snapflare {} is installed", plain(tag)),
                "Restart to use it.".to_owned(), Tone::Good, vec![UpdateBtn::Restart]),
        };
    }
    if info.checking {
        return c("Checking GitHub...".to_owned(), "Looking for a newer Snapflare.".to_owned(), Tone::Plain, vec![]);
    }
    if let Some(tag) = &info.not_installed {
        return c(format!("The update to {} didn't install", plain(tag)),
            "Try again, or get it from the releases page.".to_owned(), Tone::Danger, main_for(info, true));
    }
    if let Some(why) = &info.error {
        // The reason alone: the facts line already names the latest known.
        return c("Couldn't reach GitHub".to_owned(), sentence(why), Tone::Warn, {
            let mut b = main_for(info, false);
            b.push(UpdateBtn::CheckNow);
            b
        });
    }
    if let Some(r) = info.too_new_here() {
        // Never offered here: the release says so plainly instead.
        let floor = r.windows_floor.unwrap_or(snapflare_core::brand::WINDOWS_FLOOR);
        return c(format!("Snapflare {} is the last version for this PC", info.installed),
            format!("Snapflare {} needs a newer Windows (build {floor} or later).", plain(&r.tag)), Tone::Plain,
            vec![UpdateBtn::CheckNow]);
    }
    if let Some(r) = info.offered() {
        let tag = plain(&r.tag).to_owned();
        let (detail, mut buttons) = match &info.action {
            UpdateAction::Managed { hint, command: Some(_) } => (format!("{hint} Copy the command and run it."), vec![UpdateBtn::CopyCommand]),
            UpdateAction::Managed { hint, command: None } => (hint.to_string(), vec![UpdateBtn::SeeReleases]),
            _ if info.asset_for_latest().is_none() => ("There is no file for this computer in it yet.".to_owned(), vec![UpdateBtn::SeeReleases]),
            _ if info.installs_in_place() => ("Update now downloads it, checks it and restarts Snapflare.".to_owned(), vec![UpdateBtn::UpdateNow]),
            _ => ("Download opens the file for this computer in your browser.".to_owned(), vec![UpdateBtn::Download]),
        };
        buttons.push(UpdateBtn::CheckNow);
        return c(format!("Snapflare {tag} is out"), detail, Tone::Good, buttons);
    }
    if info.latest.is_some() {
        let detail = if info.switch_on { "Snapflare looks again once a day." } else { "Daily checks are off. Check now looks once." };
        return c("Snapflare is up to date".to_owned(), detail.to_owned(), Tone::Plain, vec![UpdateBtn::CheckNow]);
    }
    let detail = if info.switch_on { "The first check runs a minute after Snapflare starts." } else { "Daily checks are off. Check now looks once." };
    c("Not checked yet".to_owned(), detail.to_owned(), Tone::Plain, vec![UpdateBtn::CheckNow])
}

/// The main button for a newer release, when there is one to offer.
fn main_for(info: &UpdatesInfo, always: bool) -> Vec<UpdateBtn> {
    if info.offered().is_none() { return if always { vec![UpdateBtn::SeeReleases] } else { vec![] }; }
    match &info.action {
        UpdateAction::Managed { command: Some(_), .. } => vec![UpdateBtn::CopyCommand],
        UpdateAction::Managed { .. } => vec![UpdateBtn::SeeReleases],
        _ if info.installs_in_place() => vec![UpdateBtn::UpdateNow, UpdateBtn::SeeReleases],
        _ if info.asset_for_latest().is_some() => vec![UpdateBtn::Download],
        _ => vec![UpdateBtn::SeeReleases],
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn every_state() -> Vec<(&'static str, UpdatesInfo)> {
        let base = UpdatesInfo { installed: "1.8.0", now: 1_800_000_000, action: UpdateAction::SelfInstall, install: InstallChannel::WindowsMsi, ..UpdatesInfo::empty() };
        let rel = |tag: &str| Some(KnownRelease { tag: tag.into(), date: "2026-12-01".into(), notes: "# New\n\u{2022} Faster\n".into(), windows_floor: None });
        let asset = |tag: &str| Some(KnownAsset { url: "https://dl.example/Snapflare.msi".into(), sha256: None, size: Some(9 << 20), tag: tag.into() });
        let newer = UpdatesInfo { latest: rel("v1.8.1"), asset: asset("v1.8.1"), last_check: Some(1_800_000_000 - 7200), ..base.clone() };
        vec![
            ("never-checked", base.clone()),
            ("checking", UpdatesInfo { checking: true, ..base.clone() }),
            ("up-to-date", UpdatesInfo { latest: rel("v1.8.0"), last_check: Some(1_800_000_000 - 60), ..base.clone() }),
            ("newer-self-install", newer.clone()),
            ("newer-browser", UpdatesInfo { action: UpdateAction::BrowserDownload, install: InstallChannel::MacAppBundle, ..newer.clone() }),
            ("newer-managed-command", UpdatesInfo { action: UpdateAction::Managed { hint: "Installed with Scoop.", command: Some("scoop update snapflare".into()) }, ..newer.clone() }),
            ("newer-managed-no-command", UpdatesInfo { action: UpdateAction::Managed { hint: "Your package manager updates it.", command: None }, ..newer.clone() }),
            ("no-asset-here", UpdatesInfo { asset: None, ..newer.clone() }),
            ("check-failed", UpdatesInfo { error: Some("Could not resolve host: api.github.com".into()), ..newer.clone() }),
            ("switch-off", UpdatesInfo { switch_on: false, latest: rel("v1.8.0"), last_check: Some(1_800_000_000 - 4 * 86_400), ..base.clone() }),
            ("downloading", UpdatesInfo { run: Some(RunShown::Downloading { tag: "v1.8.1".into(), got: 3 << 20, total: Some(9 << 20) }), ..newer.clone() }),
            ("installing", UpdatesInfo { run: Some(RunShown::Installing { tag: "v1.8.1".into() }), ..newer.clone() }),
            ("install-failed", UpdatesInfo { run: Some(RunShown::Failed { tag: "v1.8.1".into(), why: "the download's SHA-256 doesn't match the release".into() }), ..newer.clone() }),
            ("busy", UpdatesInfo { run: Some(RunShown::Ready { tag: "v1.8.1".into(), waiting_for: "you finish the recording", can_restart: false }), ..newer.clone() }),
            ("ready-editor", UpdatesInfo { run: Some(RunShown::Ready { tag: "v1.8.1".into(), waiting_for: "you close the editor", can_restart: true }), ..newer.clone() }),
            ("restart-needed", UpdatesInfo { run: Some(RunShown::Installed { tag: "v1.8.1".into() }), ..newer.clone() }),
            ("didnt-install", UpdatesInfo { not_installed: Some("v1.8.1".into()), ..newer.clone() }),
            ("last-for-this-pc", UpdatesInfo {
                latest: rel("v1.8.1").map(|r| KnownRelease { windows_floor: Some(19045), ..r }), windows_build: 17763, ..newer
            }),
        ]
    }

    /// A newer release whose floor is above this PC's Windows is never
    /// offered: no file, no tray row, and a card that says this version is
    /// the last here. At or above the floor it is offered as any other.
    #[test]
    fn a_release_above_this_pcs_windows_is_never_offered() {
        let states = every_state();
        let last = states.iter().find(|(k, _)| *k == "last-for-this-pc").unwrap().1.clone();
        assert!(last.asset_for_latest().is_none() && !last.installs_in_place());
        assert_eq!(last.tray_row(), None);
        let c = card(&last);
        assert_eq!(c.title, "Snapflare 1.8.0 is the last version for this PC");
        assert_eq!(c.detail, "Snapflare 1.8.1 needs a newer Windows (build 19045 or later).");
        assert_eq!(c.buttons, [UpdateBtn::CheckNow], "nothing to install");
        let failed = UpdatesInfo { not_installed: Some("v1.8.1".into()), ..last.clone() };
        assert_eq!(card(&failed).buttons, [UpdateBtn::SeeReleases], "never Update now");
        let managed = UpdatesInfo { action: UpdateAction::Managed { hint: "Installed with Scoop.", command: Some("scoop update snapflare".into()) }, ..last.clone() };
        assert_eq!(managed.tray_row(), None, "not even a package manager's command");
        let new_enough = UpdatesInfo { windows_build: 19045, ..last };
        assert!(new_enough.asset_for_latest().is_some());
        assert_eq!(card(&new_enough).buttons, [UpdateBtn::UpdateNow, UpdateBtn::CheckNow]);
        assert_eq!(new_enough.tray_row().as_deref(), Some("Update to 1.8.1"));
    }

    #[test]
    fn every_state_has_its_own_card_and_the_right_main_button() {
        let cards: Vec<(&str, Card)> = every_state().into_iter().map(|(n, i)| (n, card(&i))).collect();
        let get = |n: &str| cards.iter().find(|(k, _)| *k == n).unwrap().1.clone();
        assert_eq!(get("never-checked").buttons, [UpdateBtn::CheckNow]);
        assert!(get("checking").buttons.is_empty());
        assert_eq!(get("up-to-date").title, "Snapflare is up to date");
        assert_eq!(get("newer-self-install").buttons, [UpdateBtn::UpdateNow, UpdateBtn::CheckNow]);
        assert_eq!(get("newer-browser").buttons, [UpdateBtn::Download, UpdateBtn::CheckNow]);
        assert_eq!(get("newer-managed-command").buttons, [UpdateBtn::CopyCommand, UpdateBtn::CheckNow]);
        assert_eq!(get("newer-managed-no-command").buttons, [UpdateBtn::SeeReleases, UpdateBtn::CheckNow]);
        assert_eq!(get("no-asset-here").buttons, [UpdateBtn::SeeReleases, UpdateBtn::CheckNow]);
        let failed = get("check-failed");
        assert_eq!(failed.title, "Couldn't reach GitHub");
        assert_eq!(failed.detail, "Could not resolve host: api.github.com.", "the reason alone");
        assert!(get("install-failed").detail.starts_with("The download's"), "a sentence");
        assert!(failed.buttons.ends_with(&[UpdateBtn::CheckNow]));
        assert!(get("switch-off").detail.starts_with("Daily checks are off"));
        let dl = get("downloading");
        assert!(dl.buttons.is_empty() && dl.progress.is_some(), "no main button while downloading");
        assert!(get("installing").buttons.is_empty());
        assert_eq!(get("install-failed").buttons[0], UpdateBtn::TryAgain);
        assert!(get("busy").buttons.is_empty(), "a recording is never stopped by Restart now");
        assert_eq!(get("ready-editor").buttons, [UpdateBtn::RestartNow], "an editor can be closed (it asks first)");
        assert_eq!(get("restart-needed").buttons, [UpdateBtn::Restart]);
        assert_eq!(get("didnt-install").title, "The update to 1.8.1 didn't install");
        // No two states read the same.
        for (i, (a, ca)) in cards.iter().enumerate() {
            for (b, cb) in &cards[i + 1..] {
                if a != b && ca.title == cb.title && ca.detail == cb.detail && ca.buttons == cb.buttons {
                    panic!("{a} and {b} show the same card");
                }
            }
        }
    }

    #[test]
    fn the_tray_row_offers_an_update_only_when_it_can_be_had() {
        let states = every_state();
        let get = |n: &str| states.iter().find(|(k, _)| *k == n).unwrap().1.clone();
        assert_eq!(get("newer-self-install").tray_row().as_deref(), Some("Update to 1.8.1"));
        assert_eq!(get("newer-managed-command").tray_row().as_deref(), Some("Update to 1.8.1"));
        assert_eq!(get("no-asset-here").tray_row(), None, "nothing to press");
        assert_eq!(get("up-to-date").tray_row(), None);
        assert_eq!(get("downloading").tray_row().as_deref(), Some("Updating to 1.8.1..."));
        let off = UpdatesInfo { switch_on: false, ..get("newer-self-install") };
        assert_eq!(off.tray_row(), None, "only when the switch is on");
    }

    #[test]
    fn the_facts_line_counts_time_in_words() {
        let states = every_state();
        let f = facts(&states.iter().find(|(k, _)| *k == "newer-self-install").unwrap().1);
        assert_eq!(f, "Installed 1.8.0  \u{00B7}  Latest 1.8.1  \u{00B7}  Released 2026-12-01  \u{00B7}  Checked 2 hours ago");
        assert_eq!(facts(&UpdatesInfo { installed: "1.8.0", ..UpdatesInfo::empty() }), "Installed 1.8.0  \u{00B7}  Checked never");
        assert_eq!(ago(100, 130), "just now");
        assert_eq!(ago(0, 600), "10 minutes ago");
        assert_eq!(ago(0, 86_400 + 5), "yesterday");
        assert_eq!(ago(0, 3 * 86_400), "3 days ago");
        assert_eq!(ago(500, 100), "just now", "a clock set back");
    }
}
