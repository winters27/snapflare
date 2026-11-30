/*!
Updating Snapflare in place: ask GitHub for the newest release, download a
release asset, check its SHA-256, put the new build where the running one
is, and restart.

Each step is a job of its own, so the event loop keeps going: `UpdateCheck`
asks GitHub, `UpdateDownload` prepares the build (its byte count kept where
the Updates page reads it), and `UpdateSwap` puts a prepared build in,
starts it, or takes it away.

How each install is replaced:

- **Linux and macOS.** POSIX allows renaming a new file over an executable
  that is running: the old process keeps its inode until it exits. So the new
  binary is renamed over the old one and started.
- **Windows.** A running `.exe` cannot be deleted or overwritten, but it can
  be renamed. The new build is first copied beside the running one as
  `<exe>.new` (the download may be on another drive, where a rename fails);
  then the running `snapflare.exe` becomes `snapflare.exe.old`, the `.new`
  file takes its name, the new build is started and this process exits. The
  next launch deletes the `.old` file once nothing holds it.
- **MSI installs** are handed to `msiexec`, so Windows Installer replaces the
  files and Add/Remove Programs shows the new version.
- **AppImages** are a single file that is the whole install. The file to
  replace is `$APPIMAGE`, not `current_exe()` (that points into the read-only
  FUSE mount, which goes away with this process).

What the downloaded asset can be:

- `.tar.gz` / `.tgz` (Linux and the macOS update payload): unpacked with the
  system `tar`, and the first file named `snapflare` inside is used.
- `.zip` (older Windows releases): unpacked with Windows' own `tar.exe` (or
  `unzip` elsewhere), and `snapflare.exe` inside is used.
- `.msi`: run, never unpacked.
- `.AppImage`: used as it is.
- Anything else, such as `Snapflare-portable.exe`: the download is the binary.

Package-managed installs (Snap, Flatpak, Homebrew, distro packages, Scoop) are
refused here even though the dialog already hides the button for them, so no
future caller can write into a tree a package manager owns.
`snapflare_core::install_channel` decides which installs those are.

The SHA-256 is checked on the downloaded file itself, before anything is
unpacked or installed, because the release's `SHA256SUMS` lists hashes of the
published files. A release with no `SHA256SUMS` can still be installed
without a hash, with a warning in the log; in practice the dialog always finds
one.
*/

use {
    sha2::{Digest as _, Sha256},
    snapflare_core::log,
    snapflare_platform::{
        child_api::CancelFlag,
        jobs::{
            DownloadEvent, Finish, GithubRelease, Handoff, ProgressGate, RawAsset, SwapWhat, Swapped, UpdateCheckJob,
            UpdateChecked, UpdateDownloadJob, UpdateSwapJob,
        },
        wake::WorkerToken,
    },
    std::{
        fmt::Write as _,
        io::Read as _,
        path::{Path, PathBuf},
        process::{Command, Output, Stdio},
        sync::atomic::{AtomicU64, Ordering},
        time::{Duration, Instant},
    },
};

// Set on the process the updater starts, so `main` waits for the
// single-instance lock to come free instead of treating the outgoing
// process as a second launch (and clears it).
use snapflare_core::brand::{RELAUNCH_ENV, USER_AGENT};

/// `CREATE_NO_WINDOW`: stops console programs (curl, cmd, tar) started from
/// this windowless tray app from flashing a console.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// The `UpdateCheck` job.
pub fn check(_t: &WorkerToken, job: UpdateCheckJob) {
    let _ = job.answer.send(UpdateChecked(ask_github()));
}

/// The `UpdateDownload` job: download, check and unpack the asset and copy
/// the new build beside the one it replaces. It never touches the running
/// build, starts nothing and never exits: `UpdateSwap` does the rest.
pub fn download_job(_t: &WorkerToken, job: UpdateDownloadJob) {
    let ready = prepare(&job);
    let _ = job.events.send(DownloadEvent::Done(ready));
}

/// The `UpdateSwap` job: one step with a prepared build.
pub fn swap(_t: &WorkerToken, job: UpdateSwapJob) {
    let answer = match job.what {
        SwapWhat::PutIn(handoff) => {
            let result = put_in(&handoff);
            Swapped::PutIn { handoff, result }
        }
        SwapWhat::Discard(handoff) => {
            discard(&handoff);
            Swapped::Discarded
        }
        SwapWhat::Finish { handoff, state_path, state } => {
            // The attempt is on disk before the new build can start and read it.
            if let Err(e) = crate::settings_file::save_state(&state, &state_path) { log!("snapflare: state.json: {e}"); }
            let finish = finish(&handoff);
            Swapped::Finished { handoff, finish }
        }
    };
    let _ = job.answer.send(answer);
}

// Asking GitHub

/// The newest release's API address.
fn latest_release_url() -> String { format!("https://api.github.com/repos/{}/releases/latest", snapflare_core::brand::REPO) }

/// curl's arguments for the release check. `-L` follows a redirect, so a
/// renamed repository keeps answering (the checks shipped before the rename
/// did not follow one, which is why the repository keeps its name).
fn release_check_args(url: &str) -> Vec<String> {
    ["-sSL", "-A", USER_AGENT, "--max-time", "8", "-H", "Accept: application/vnd.github+json", url]
        .iter().map(|s| s.to_string()).collect()
}

fn curl(args: &[&str]) -> std::io::Result<Output> {
    hide_console(Command::new("curl").args(args)).output()
}

/// Ask GitHub for the newest release, then (best effort) its checksums. The
/// error is the reason to show after "Couldn't reach GitHub: ".
fn ask_github() -> Result<GithubRelease, String> {
    let args = release_check_args(&latest_release_url());
    let reply = curl(&args.iter().map(String::as_str).collect::<Vec<_>>())
        .map_err(|e| format!("couldn't run curl ({e})"))?;
    if !reply.status.success() {
        let why = String::from_utf8_lossy(&reply.stderr).trim().trim_start_matches("curl: ").to_owned();
        return Err(if why.is_empty() { format!("curl stopped ({})", reply.status) } else { why });
    }
    let mut release = parse_release(&String::from_utf8_lossy(&reply.stdout))?;
    // A release that publishes checksums is only offered with them: a
    // failed fetch fails the check, never installs unchecked. (Releases
    // from before SHA256SUMS have no sums file at all.)
    if let Some(url) = &release.sums_url {
        let sums = curl(&["-fsSL", "-A", USER_AGENT, "--max-time", "8", url])
            .map_err(|e| format!("couldn't run curl ({e})"))?;
        if !sums.status.success() {
            return Err("the release's checksums couldn't be fetched".to_owned());
        }
        release.sha256sums = String::from_utf8_lossy(&sums.stdout).into_owned();
    }
    // The oldest Windows the release runs on, read only for a release that
    // could be offered. One whose floor can't be read is not offered at this
    // check (a release is never offered to a PC it may not run on), and
    // nothing is shown for it: the next check reads it again.
    if wants_floor(&release, env!("CARGO_PKG_VERSION")) {
        let url = release.floor_url.clone().unwrap_or_default();
        let read = curl(&["-fsSL", "-A", USER_AGENT, "--max-time", "8", &url]).ok()
            .filter(|floor| floor.status.success())
            .and_then(|floor| parse_floor(&String::from_utf8_lossy(&floor.stdout)));
        match read {
            Some(build) => release.windows_floor = Some(build),
            None => {
                log!("self-updater: {} couldn't be read, so {} is not offered this time", url, release.tag_name);
                release.floor_unread = true;
            }
        }
    }
    Ok(release)
}

/// Whether the check reads `release`'s `floor.json`: it has one and is newer
/// than `running`.
fn wants_floor(release: &GithubRelease, running: &str) -> bool {
    release.floor_url.is_some() && snapflare_core::app_state::is_newer(&release.tag_name, running)
}

/// The build number in a release's `floor.json`, `{"windows_build": 17763}`;
/// `None` for anything else.
fn parse_floor(json: &str) -> Option<u32> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    v.get("windows_build")?.as_u64().and_then(|b| u32::try_from(b).ok()).filter(|&b| b > 0)
}

/// The fields Snapflare uses from GitHub's release JSON.
fn parse_release(json: &str) -> Result<GithubRelease, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|_| "GitHub's answer wasn't readable".to_owned())?;
    if let Some(msg) = v.get("message").and_then(|m| m.as_str()).filter(|_| v.get("tag_name").is_none()) {
        return Err(format!("GitHub said \"{msg}\""));
    }
    let text = |obj: &serde_json::Value, key: &str| obj.get(key).and_then(|x| x.as_str()).unwrap_or("").to_owned();
    let tag_name = v.get("tag_name").and_then(|x| x.as_str()).ok_or("GitHub's answer had no tag_name")?.to_owned();
    let mut assets = Vec::new();
    let (mut sums_url, mut floor_url) = (None, None);
    for a in v.get("assets").and_then(|x| x.as_array()).into_iter().flatten() {
        let (name, url) = (text(a, "name"), text(a, "browser_download_url"));
        if name.is_empty() || url.is_empty() { continue; }
        if name.eq_ignore_ascii_case("SHA256SUMS") { sums_url = Some(url.clone()); }
        if name.eq_ignore_ascii_case(snapflare_core::brand::FLOOR_ASSET) { floor_url = Some(url.clone()); }
        let size = a.get("size").and_then(|x| x.as_u64()).unwrap_or(0);
        assets.push(RawAsset { name, browser_download_url: url, size });
    }
    Ok(GithubRelease {
        tag_name,
        body: text(&v, "body"),
        // Set on drafts too, so it is the date to show.
        published: text(&v, "published_at"),
        assets,
        sums_url,
        sha256sums: String::new(),
        floor_url,
        windows_floor: None,
        floor_unread: false,
    })
}

// Preparing the build

fn prepare(job: &UpdateDownloadJob) -> Result<Handoff, String> {
    let url = job.url.as_str();
    let asset = temp_path_for_url(url);
    download(url, &asset, job.total, &job.got, &job.stop, &job.events)?;
    if let Some(hash) = job.sha256.as_deref() {
        verify_sha256(&asset, hash)?;
    } else {
        log!("self-updater: no SHA-256 was given for {}; installing it unchecked", asset.display());
    }

    match AssetKind::of(url) {
        AssetKind::Msi => Ok(Handoff::Msi { msi: asset }),
        AssetKind::AppImage => {
            let image = job.appimage.clone()
                .ok_or("an AppImage update was picked, but this run has no $APPIMAGE (it is not an AppImage)")?;
            allow_execute(&asset)?;
            let beside = place_beside(&asset, &image)?;
            Ok(Handoff::Swap { beside, target: image, appimage: true })
        }
        AssetKind::Binary => {
            let new_build = extract_binary(&asset)?;
            allow_execute(&new_build)?;
            let running = std::env::current_exe().map_err(|e| format!("couldn't find the running executable: {e}"))?;
            let beside = place_beside(&new_build, &running)?;
            Ok(Handoff::Swap { beside, target: running, appimage: false })
        }
    }
}

/// Once nothing is busy and `state.json` says what is being installed: put
/// the new build in place and start it (or start the installer). It never
/// exits; on [`Finish::Started`] the loop does.
fn finish(handoff: &Handoff) -> Finish {
    match handoff {
        Handoff::Msi { msi } => match start_msi(msi) {
            Ok(()) => Finish::Started,
            Err(why) => Finish::Failed { why, intact: true },
        },
        Handoff::Swap { beside, target, .. } => {
            if let Err(why) = swap_in(beside, target) { return Finish::Failed { why, intact: target.exists() }; }
            match start(target) {
                Ok(()) => Finish::Started,
                Err(e) => Finish::Installed(e),
            }
        }
        Handoff::InPlace { program } => match start(program) {
            Ok(()) => Finish::Started,
            Err(e) => Finish::Installed(e),
        },
    }
}

/// Put a prepared build in place without starting it (the stranded retry,
/// and Quit with the running build stranded aside).
pub fn put_in(handoff: &Handoff) -> Result<(), String> {
    match handoff {
        Handoff::Msi { .. } | Handoff::InPlace { .. } => Ok(()),
        Handoff::Swap { beside, target, .. } => swap_in(beside, target),
    }
}

/// Quit with a stranded update whose new build won't go in: move the
/// running build back from `<exe>.old`, so the next start finds a Snapflare.
/// `Err` says where a copy still is, when that fails too.
pub fn put_back(handoff: &Handoff) -> Result<(), String> {
    let Handoff::Swap { beside, target, .. } = handoff else { return Ok(()) };
    put_back_paths(beside, target)
}

fn put_back_paths(beside: &Path, target: &Path) -> Result<(), String> {
    if target.exists() { return Ok(()); }
    let aside = aside_path(target);
    std::fs::rename(&aside, target).map_err(|e| {
        // Name only copies that are really there.
        let copies: Vec<String> = [beside, aside.as_path()].iter().filter(|p| p.exists()).map(|p| p.display().to_string()).collect();
        match copies.as_slice() {
            [] => format!("Snapflare couldn't be put back ({e}) and no copy is left at {}. Download it again from GitHub.", target.display()),
            [one] => format!("Snapflare couldn't be put back ({e}). Copy {one} to {} to start it again.", target.display()),
            many => format!("Snapflare couldn't be put back ({e}). Copy {} to {} to start it again.", many.join(" or "), target.display()),
        }
    })
}

/// A prepared build that is not going to be used (the person quit, or a
/// newer run replaced it): take its `.new` copy away.
pub fn discard(handoff: &Handoff) {
    if let Handoff::Swap { beside, .. } = handoff { std::fs::remove_file(beside).ok(); }
}

/// How an asset gets installed, judged from the file name in its URL.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum AssetKind {
    /// Run through msiexec.
    Msi,
    /// Renamed over `$APPIMAGE`.
    AppImage,
    /// An archive to unpack, or the binary itself.
    Binary,
}

impl AssetKind {
    fn of(url: &str) -> Self {
        let name = asset_file_name(url).to_ascii_lowercase();
        if name.ends_with(".msi") {
            AssetKind::Msi
        } else if name.ends_with(".appimage") {
            AssetKind::AppImage
        } else {
            AssetKind::Binary
        }
    }
}

/// The last path segment of `url`, without any query string.
fn asset_file_name(url: &str) -> &str {
    let segment = url.rsplit_once('/').map_or(url, |(_, last)| last);
    segment.split_once('?').map_or(segment, |(name, _)| name)
}

// Downloading

/// Where `url` is downloaded to. The name depends only on the URL, so a
/// retry overwrites a half-finished earlier attempt instead of piling up
/// files.
fn temp_path_for_url(url: &str) -> PathBuf {
    let digest = to_hex(&Sha256::digest(url.as_bytes()));
    // 16 hex digits (64 bits) is far more than enough to keep URLs apart.
    let tag = &digest[..16];
    std::env::temp_dir().join(format!("snapflare-update-{tag}{}", download_suffix(url)))
}

/// The extension to give the downloaded file. It decides how
/// `extract_binary` treats the file later, so it must stay in step with that.
fn download_suffix(url: &str) -> &'static str {
    let name = asset_file_name(url);
    // Archive extensions are matched as published (lowercase).
    if let Some(archive) = ARCHIVE_SUFFIXES.into_iter().find(|ext| name.ends_with(ext)) {
        return archive;
    }
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".msi") {
        ".msi"
    } else if lower.ends_with(".exe") {
        // The portable Windows build is published as the exe itself.
        ".exe"
    } else if lower.ends_with(".appimage") {
        // The file becomes the installed AppImage, and some desktop
        // integrations go by the extension.
        ".AppImage"
    } else {
        ".bin"
    }
}

const TARBALL_SUFFIXES: [&str; 2] = [".tar.gz", ".tgz"];
const ARCHIVE_SUFFIXES: [&str; 3] = [TARBALL_SUFFIXES[0], TARBALL_SUFFIXES[1], ".zip"];

/// How often a download's size is looked at while curl runs.
const DOWNLOAD_LOOK: Duration = Duration::from_millis(100);

/// Fetch `url` into `dest` with `curl`, like the rest of the app does, rather
/// than carrying an HTTP client. `-f` turns HTTP errors into a failure, `-L`
/// follows GitHub's redirect to its CDN, `-sS` keeps curl quiet except for
/// errors. While it runs the file's size goes into `got`, and to the loop as
/// `Progress` whenever [`ProgressGate`] lets it through; `stop` kills curl.
fn download(url: &str, dest: &Path, total: Option<u64>, got: &AtomicU64, stop: &CancelFlag,
            events: &snapflare_platform::wake::WakingSender<DownloadEvent>) -> Result<(), String> {
    // A partial file from an earlier failed try must not survive. It may not
    // exist, which is fine.
    std::fs::remove_file(dest).ok();
    got.store(0, Ordering::Relaxed);

    let mut curl = Command::new("curl");
    curl.args(["-fsSL", "-A", USER_AGENT, "--retry", "2", "--retry-delay", "1", "-o"])
        .arg(dest)
        .arg(url)
        .stdin(Stdio::null());
    let mut child = hide_console(&mut curl).spawn().map_err(|e| format!("couldn't start curl for downloading {url}: {e}"))?;
    let mut gate = ProgressGate::default();
    let exit = loop {
        if stop.is_cancelled() {
            let _ = child.kill();
            let _ = child.wait();
            return Err("cancelled".to_owned());
        }
        let size = std::fs::metadata(dest).map_or(0, |m| m.len());
        got.store(size, Ordering::Relaxed);
        if gate.due(Instant::now(), size, total) { let _ = events.send(DownloadEvent::Progress(size)); }
        match child.try_wait() {
            Ok(Some(exit)) => break exit,
            Ok(None) => std::thread::sleep(DOWNLOAD_LOOK),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("curl failed while downloading {url}: {e}"));
            }
        }
    };
    if !exit.success() { return Err(format!("curl failed ({exit}) while downloading {url}")); }

    let size = std::fs::metadata(dest)
        .map_err(|e| format!("the download finished but {} can't be read: {e}", dest.display()))?.len();
    got.store(size, Ordering::Relaxed);
    let _ = events.send(DownloadEvent::Progress(size));
    Ok(())
}

/// Stop `cmd` from opening a console window on Windows (a no-op elsewhere).
/// Every helper program the updater starts goes through this.
fn hide_console(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(cmd, CREATE_NO_WINDOW);
    cmd
}

/// Run a helper program (curl, tar, unzip) to the end without a console
/// window. `doing` says what it was for, for the error message.
fn run_tool(cmd: &mut Command, doing: &str) -> Result<(), String> {
    let tool = Path::new(cmd.get_program()).display().to_string();
    match hide_console(cmd).status() {
        Ok(exit) if exit.success() => Ok(()),
        Ok(exit) => Err(format!("{tool} failed ({exit}) while {doing}")),
        Err(e) => Err(format!("couldn't start {tool} for {doing}: {e}")),
    }
}

// Unpacking

/// The new Snapflare binary inside `download`. Archives are unpacked into a
/// folder beside the download and searched; any other file is taken to be the
/// binary itself (the portable exe, or an asset shape we do not know yet).
fn extract_binary(download: &Path) -> Result<PathBuf, String> {
    let name = download.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let windows_zip = name.ends_with(".zip") && cfg!(windows);
    let folder = if TARBALL_SUFFIXES.iter().any(|ext| name.ends_with(ext)) {
        let folder = fresh_unpack_folder(download)?;
        let mut tar = Command::new("tar");
        tar.arg("-xzf").arg(download).arg("-C").arg(&folder);
        run_tool(&mut tar, &format!("unpacking {}", download.display()))?;
        folder
    } else if name.ends_with(".zip") {
        let folder = fresh_unpack_folder(download)?;
        unzip(download, &folder)?;
        folder
    } else {
        return Ok(download.to_path_buf());
    };
    find_binary(&folder, windows_zip).ok_or_else(|| format!("{} has no Snapflare in it", download.display()))
}

/// The app binary in an unpacked archive: `snapflare` (`.exe` for a Windows
/// zip).
fn find_binary(folder: &Path, exe: bool) -> Option<PathBuf> {
    let ext = if exe { ".exe" } else { "" };
    find_named(folder, &format!("{}{ext}", snapflare_core::brand::BIN))
}

/// `<download stem>.extracted` next to the download, emptied first so the
/// search afterwards cannot find a binary left by an earlier attempt.
fn fresh_unpack_folder(download: &Path) -> Result<PathBuf, String> {
    let folder = unpack_folder_for(download);
    std::fs::remove_dir_all(&folder).ok();
    std::fs::create_dir_all(&folder)
        .map_err(|e| format!("couldn't create the folder {} to unpack into: {e}", folder.display()))?;
    Ok(folder)
}

fn unpack_folder_for(download: &Path) -> PathBuf {
    let stem = download.file_stem().and_then(|s| s.to_str()).unwrap_or("snapflare-update");
    download.with_file_name(format!("{stem}.extracted"))
}

#[cfg(windows)]
fn unzip(archive: &Path, into: &Path) -> Result<(), String> {
    unzip_windows(archive, into)
}

#[cfg(not(windows))]
fn unzip(archive: &Path, into: &Path) -> Result<(), String> {
    let mut unzip = Command::new("unzip");
    unzip.arg("-o").arg(archive).arg("-d").arg(into);
    run_tool(&mut unzip, &format!("unpacking {}", archive.display()))
}

/// Unpack a zip on Windows with the `tar.exe` in System32 (there since
/// Windows 10 1803, and it reads zips), without a console window.
///
/// PowerShell's Expand-Archive is not used because it can fail silently:
/// started from a PowerShell 7 terminal, Windows PowerShell 5.1 inherits 7's
/// module path, loads 7's Expand-Archive, fails inside it and still exits 0,
/// so the download looked empty ("no ffmpeg.exe in it"). Found 2026-11-13.
#[cfg(windows)]
fn unzip_windows(zip: &Path, to: &Path) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| format!("couldn't create {}: {e}", to.display()))?;
    // By full path, so some other tar earlier on PATH is never picked up.
    let windows_dir = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    let mut tar = Command::new(Path::new(&windows_dir).join("System32").join("tar.exe"));
    tar.arg("-xf").arg(zip).arg("-C").arg(to);
    run_tool(&mut tar, &format!("unpacking {}", zip.display()))
}

/// The first file called `want` under `root`, searching depth first in
/// directory order. Release archives hold a handful of files, so a plain
/// recursive walk is plenty.
fn find_named(root: &Path, want: &str) -> Option<PathBuf> {
    std::fs::read_dir(root).ok()?.flatten().find_map(|entry| {
        let candidate = entry.path();
        if candidate.is_dir() {
            return find_named(&candidate, want);
        }
        let matches = candidate.is_file() && candidate.file_name().is_some_and(|name| name == want);
        matches.then_some(candidate)
    })
}

// Checking the download

/// Hash `path` with SHA-256 and compare it with `expected_hex`, ignoring
/// case and surrounding whitespace in the expected value.
fn verify_sha256(path: &Path, expected_hex: &str) -> Result<(), String> {
    let shown = path.display();
    let mut file = std::fs::File::open(path).map_err(|e| format!("couldn't open {shown} to check its hash: {e}"))?;
    let mut digest = Sha256::default();
    let mut chunk = vec![0u8; 64 * 1024];
    while let filled @ 1.. = file.read(&mut chunk).map_err(|e| format!("couldn't read {shown} while hashing it: {e}"))? {
        digest.update(&chunk[..filled]);
    }

    let actual = to_hex(&digest.finalize());
    let expected = expected_hex.trim().to_ascii_lowercase();
    if actual == expected {
        Ok(())
    } else {
        Err(format!("{shown} is damaged or not the published file: its SHA-256 is {actual}, but the release lists {expected}"))
    }
}

/// Lowercase hex, two digits per byte.
fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::with_capacity(bytes.len() * 2), |mut hex, byte| {
        let _ = write!(hex, "{byte:02x}");
        hex
    })
}

// Putting the new build in place

/// Make `file` executable (`rwxr-xr-x`) on Unix. Windows decides what can run
/// from the extension and the PE header, not a permission bit, so there it
/// does nothing.
fn allow_execute(file: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mut mode = std::fs::metadata(file)
            .map(|meta| meta.permissions())
            .map_err(|e| format!("couldn't read the permissions of {}: {e}", file.display()))?;
        mode.set_mode(0o755);
        std::fs::set_permissions(file, mode).map_err(|e| format!("couldn't mark {} executable: {e}", file.display()))?;
    }
    #[cfg(not(unix))]
    let _ = file;
    Ok(())
}

/// Copy `new_build` beside `target` as `<target>.new`, executable. The
/// download sits in the temp folder (a tmpfs, or another drive on Windows),
/// where a rename into place would fail with EXDEV or ERROR_NOT_SAME_DEVICE;
/// beside the target, the moves at hand-off stay on one volume. A copy cut
/// short (a full disk) is removed.
fn place_beside(new_build: &Path, target: &Path) -> Result<PathBuf, String> {
    let beside = with_suffix(target, ".new");
    std::fs::copy(new_build, &beside).map_err(|e| {
        std::fs::remove_file(&beside).ok();
        format!("couldn't copy {} next to {} as {}: {e}", new_build.display(), target.display(), beside.display())
    })?;
    allow_execute(&beside).inspect_err(|_| { std::fs::remove_file(&beside).ok(); })?;
    Ok(beside)
}

/// POSIX: rename `<target>.new` over `target` in one step (allowed while it
/// runs: the old process keeps its inode until it exits).
#[cfg(not(windows))]
fn swap_in(beside: &Path, target: &Path) -> Result<(), String> {
    std::fs::rename(beside, target).map_err(|e| {
        std::fs::remove_file(beside).ok();
        format!("couldn't move {} into place as {}: {e}", beside.display(), target.display())
    })
}

/// Windows: move the running exe aside to `<exe>.old` (allowed even while
/// it runs), then `.new` into its place. If the last move fails the first is
/// undone, as far as possible, so the person is not left without a
/// Snapflare. The `.old` file is deleted on the next launch by
/// [`cleanup_stale_old_binary`].
#[cfg(windows)]
fn swap_in(beside: &Path, target: &Path) -> Result<(), String> {
    swap_moves(beside, target, &move_over)
}

/// [`swap_in`]'s Windows steps with the move given, so a test can stand in a
/// move that refuses to cross folders.
#[cfg_attr(not(windows), allow(dead_code))]
fn swap_moves(beside: &Path, target: &Path, move_file: &dyn Fn(&Path, &Path) -> Result<(), String>) -> Result<(), String> {
    let aside = aside_path(target);
    // The target is missing (an earlier try left it moved aside and not
    // put back, or it vanished): only `.new` has to go in, and `.new` is
    // never removed while the target is missing.
    if !target.exists() {
        return move_file(beside, target);
    }
    if let Err(e) = move_file(target, &aside) {
        std::fs::remove_file(beside).ok();
        return Err(e);
    }
    move_file(beside, target).inspect_err(|_| {
        // Only once the running build is back may the new one go: if the
        // undo failed too, `.new` is the only Snapflare left there.
        if move_file(&aside, target).is_ok() { std::fs::remove_file(beside).ok(); }
    })
}

/// `<exe>.old`, beside the exe so the move stays on one volume (where
/// `MoveFileExW` is atomic).
#[cfg_attr(not(windows), allow(dead_code))]
fn aside_path(exe: &Path) -> PathBuf { with_suffix(exe, ".old") }

#[cfg_attr(not(windows), allow(dead_code))]
fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}

#[cfg(windows)]
fn move_over(from: &Path, to: &Path) -> Result<(), String> {
    use {
        std::os::windows::ffi::OsStrExt as _,
        windows::{core::PCWSTR, Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_REPLACE_EXISTING}},
    };

    let wide = |p: &Path| -> Vec<u16> { p.as_os_str().encode_wide().chain([0]).collect() };
    let (source, dest) = (wide(from), wide(to));
    // SAFETY: both buffers are NUL-terminated UTF-16 and outlive the call.
    let moved = unsafe { MoveFileExW(PCWSTR(source.as_ptr()), PCWSTR(dest.as_ptr()), MOVEFILE_REPLACE_EXISTING) };
    moved.map_err(|e| format!("couldn't move {} to {}: {e}", from.display(), to.display()))
}

/// At startup: after a Windows update the previous build was left as
/// `<exe>.old`, and now that its process has exited it can be deleted. If it
/// is somehow still locked it stays for the next launch to try again. Linux
/// and macOS leave nothing behind.
pub fn cleanup_stale_old_binary() {
    #[cfg(windows)]
    if let Ok(exe) = std::env::current_exe() {
        std::fs::remove_file(aside_path(&exe)).ok();
    }
}

/// With the single-instance lock held: a build prepared beside this one by
/// a run that never handed off (a crash, the PC turned off). Never before
/// the lock, when it may be a running copy's ready update.
pub fn remove_unused_prepared_build() {
    // `$APPIMAGE` names the file an AppImage run started from.
    let appimage = std::env::var_os("APPIMAGE").filter(|v| !v.is_empty()).map(PathBuf::from);
    let target = appimage.or_else(|| std::env::current_exe().ok());
    if let Some(t) = target { std::fs::remove_file(with_suffix(&t, ".new")).ok(); }
}

// Restarting

/// Start `binary` (the freshly installed build, or this one again after a
/// spawn that failed), so it can take over the tray. On Unix a spawned child
/// is already independent enough, and Rust does not wait for it on drop; on
/// Windows the tray app has no console for the child to inherit. The child
/// starts while this process still holds the single-instance lock, so
/// [`RELAUNCH_ENV`] tells it to wait for the handover rather than quit as a
/// duplicate.
fn start(binary: &Path) -> Result<(), String> {
    Command::new(binary).env(RELAUNCH_ENV, "1").spawn().map(|_| ())
        .map_err(|e| format!("couldn't start {} ({e})", binary.display()))
}

/// Start the downloaded MSI.
///
/// It runs `/passive`: no wizard and no "ready to install?" question, since
/// the person already chose to update, just Windows Installer's progress bar
/// (and one elevation prompt, as the MSI installs to Program Files). The
/// MSI's MajorUpgrade replaces the old version and keeps Add/Remove Programs
/// correct, which swapping the exe by hand would not. A hidden cmd waits for
/// the installer and then starts Snapflare again whether the install went
/// ahead or was declined. The caller exits at once so the installer can
/// replace its exe.
#[cfg(windows)]
fn start_msi(msi: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt as _;

    let exe = std::env::current_exe().map_err(|e| format!("couldn't find the running executable: {e}"))?;
    let mut runner = Command::new("cmd");
    runner.raw_arg(msi_update_command(msi, &exe)).env(RELAUNCH_ENV, "1").creation_flags(CREATE_NO_WINDOW);
    runner.spawn().map(|_| ()).map_err(|e| format!("couldn't start the Windows installer: {e}"))
}

/// Only Windows has MSI installs; reaching this elsewhere means the asset
/// picker chose the wrong file.
#[cfg(not(windows))]
fn start_msi(_msi: &Path) -> Result<(), String> {
    Err("an MSI update was picked, but MSI installers only run on Windows".to_owned())
}

/// The arguments for the hidden cmd: install `msi` with only a progress bar,
/// wait for it, then start `exe`. With `/s`, cmd strips only the outermost
/// pair of quotes after `/c`, so the quoted paths inside survive.
#[cfg_attr(not(windows), allow(dead_code))]
fn msi_update_command(msi: &Path, exe: &Path) -> String {
    format!(
        r#"/s /c "start "" /wait msiexec /i "{}" /passive /norestart & start "" "{}"""#,
        msi.display(),
        exe.display()
    )
}

#[cfg(test)]
mod checks {
    use super::{
        asset_file_name, download_suffix, extract_binary, find_binary, find_named, latest_release_url,
        msi_update_command, parse_release, place_beside, release_check_args, swap_moves, temp_path_for_url, to_hex,
        unpack_folder_for, verify_sha256, AssetKind, Path, PathBuf, Sha256,
    };
    use sha2::Digest as _;

    const LINUX_HASH: &str = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08";
    const WINDOWS_HASH: &str = "7777777777777777777777777777777777777777777777777777777777777777";

    /// A folder of our own under the temp dir, removed when dropped.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir()
                .join(format!("snapflare-self-updater-test-{tag}-{}", std::process::id()));
            std::fs::remove_dir_all(&dir).ok();
            std::fs::create_dir_all(&dir).unwrap();
            Scratch(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).ok();
        }
    }

    #[test]
    fn msi_command_line_is_exact() {
        let line = msi_update_command(Path::new(r"D:\tmp\next.msi"), Path::new(r"D:\apps\snapflare.exe"));
        assert_eq!(
            line,
            r#"/s /c "start "" /wait msiexec /i "D:\tmp\next.msi" /passive /norestart & start "" "D:\apps\snapflare.exe"""#
        );
    }

    #[test]
    fn msi_update_installs_quietly_then_reopens_snapflare() {
        let msi = r"C:\Users\Jo Doe\AppData\Local\Temp\snapflare-update-ab12.msi";
        let exe = r"C:\Program Files\Snapflare\snapflare.exe";
        let line = msi_update_command(Path::new(msi), Path::new(exe));
        assert!(line.starts_with("/s /c \"") && line.ends_with("\"\""), "{line}");
        assert!(line.contains(&format!(r#"start "" /wait msiexec /i "{msi}""#)), "{line}");
        assert!(line.contains("/passive /norestart"), "{line}");
        // Reopens even when the user declined the elevation prompt.
        assert!(line.contains(&format!(r#"& start "" "{exe}""#)), "{line}");
    }

    #[test]
    fn the_release_check_follows_redirects_to_the_repository() {
        let url = latest_release_url();
        assert_eq!(url, "https://api.github.com/repos/winters27/snapflare/releases/latest");
        let args = release_check_args(&url);
        assert!(args.iter().any(|a| a.starts_with('-') && !a.starts_with("--") && a.contains('L')),
                "-L so a renamed repository's redirect is followed: {args:?}");
        assert_eq!(args.last().map(String::as_str), Some(url.as_str()));
    }

    #[test]
    fn release_json_gives_the_tag_notes_assets_and_sums_file() {
        let raw = parse_release(r#"{
            "tag_name": "v9.9.9", "body": "**hi**", "published_at": "2026-11-01T10:00:00Z",
            "assets": [
                {"name": "Snapflare.msi", "browser_download_url": "https://dl.example/Snapflare.msi", "size": 4096},
                {"name": "sha256sums", "browser_download_url": "https://dl.example/SHA256SUMS", "size": 300},
                {"name": "", "browser_download_url": "https://dl.example/nameless", "size": 1},
                {"name": "no-url"}
            ]
        }"#).unwrap();
        assert_eq!(raw.tag_name, "v9.9.9");
        assert_eq!(raw.body, "**hi**");
        assert_eq!(raw.assets.len(), 2, "assets without a name or URL are skipped");
        assert_eq!(raw.sums_url.as_deref(), Some("https://dl.example/SHA256SUMS"));
        assert!(parse_release("{}").err().is_some_and(|e| e.contains("tag_name")));
        assert!(parse_release("<html>").is_err());
        assert_eq!(parse_release(r#"{"message":"API rate limit exceeded"}"#).err().as_deref(),
                   Some("GitHub said \"API rate limit exceeded\""));
        assert_eq!(raw.floor_url, None, "no floor.json: the release runs on the floor");
    }

    /// A release's floor.json is found by name, and only a positive build
    /// number in it counts; anything else is unreadable (the check fails).
    #[test]
    fn a_releases_floor_is_its_floor_json_build() {
        use super::parse_floor;
        let raw = parse_release(r#"{"tag_name": "v2.0.0", "assets": [
            {"name": "Floor.JSON", "browser_download_url": "https://dl.example/floor.json", "size": 25}
        ]}"#).unwrap();
        assert_eq!(raw.floor_url.as_deref(), Some("https://dl.example/floor.json"));
        assert_eq!((raw.windows_floor, raw.floor_unread), (None, false), "read only once it is fetched");
        // Fetched only for a release that could be offered.
        use super::wants_floor;
        assert!(wants_floor(&raw, "1.9.0"));
        assert!(!wants_floor(&raw, "2.0.0"), "the running version: never offered, never read");
        assert!(!wants_floor(&raw, "2.1.0"));
        assert!(!wants_floor(&super::GithubRelease { floor_url: None, ..raw }, "1.0.0"), "no floor.json");
        assert_eq!(parse_floor(r#"{"windows_build": 17763}"#), Some(17763));
        assert_eq!(parse_floor("{\"windows_build\":19045}\n"), Some(19045));
        for junk in ["", "{}", r#"{"windows_build": "19045"}"#, r#"{"windows_build": 0}"#, r#"{"windows_build": -1}"#,
                     r#"{"windows_build": 99999999999}"#, "<html>Not Found</html>"] {
            assert_eq!(parse_floor(junk), None, "{junk:?}");
        }
    }

    #[test]
    fn hex_is_lowercase_two_digits_per_byte() {
        assert_eq!(to_hex(&[0x01, 0xAB, 0xFF]), "01abff");
        assert_eq!(to_hex(&[0x7F]), "7f");
        assert!(to_hex(&[]).is_empty());
    }

    #[test]
    fn download_suffix_follows_the_asset_name() {
        let cases = [
            ("https://dl.example/Snapflare-linux-x86_64-portable.tar.gz", ".tar.gz"),
            ("https://dl.example/snapflare-windows-x86_64.zip?sig=9", ".zip"),
            // The macOS update payload is a tarball too, so it gets unpacked.
            ("https://dl.example/snapflare-macos-x86_64-update.tar.gz", ".tar.gz"),
            ("https://dl.example/snapflare-arm64.tgz", ".tgz"),
            ("https://dl.example/Snapflare.msi", ".msi"),
            ("https://dl.example/SNAPFLARE.Msi", ".msi"),
            ("https://dl.example/Snapflare-portable.exe", ".exe"),
            ("https://dl.example/Snapflare-portable.Exe?t=2", ".exe"),
            // Anything unknown is an opaque blob.
            ("https://dl.example/snapflare-macos-x86_64", ".bin"),
            // Archive extensions are case-sensitive, unlike the others.
            ("https://dl.example/snapflare.TGZ", ".bin"),
        ];
        for (url, suffix) in cases {
            assert_eq!(download_suffix(url), suffix, "{url}");
        }
    }

    #[test]
    fn appimage_assets_keep_their_extension_and_are_recognised() {
        assert_eq!(download_suffix("https://dl.example/Snapflare-linux-x86_64.AppImage"), ".AppImage");
        let kinds = [
            ("https://github.com/o/r/releases/download/v1.6.2/Snapflare-linux-x86_64.AppImage", AssetKind::AppImage),
            ("https://dl.example/snapflare.APPIMAGE?sig=1", AssetKind::AppImage),
            ("https://dl.example/Snapflare-linux-x86_64-portable.tar.gz", AssetKind::Binary),
            ("https://dl.example/Snapflare.msi", AssetKind::Msi),
        ];
        for (url, kind) in kinds {
            assert_eq!(AssetKind::of(url), kind, "{url}");
        }
    }

    #[test]
    fn msi_assets_are_recognised_by_name() {
        for url in [
            "https://github.com/o/r/releases/download/v1.6.2/Snapflare.msi",
            "https://dl.example/Snapflare.Msi",
            "https://dl.example/snapflare.msi?sig=7",
        ] {
            assert_eq!(AssetKind::of(url), AssetKind::Msi, "{url}");
        }
        for url in [
            "https://dl.example/snapflare-windows-x86_64.zip",
            "https://dl.example/Snapflare-linux-x86_64-portable.tar.gz",
            "https://dl.example/snapflare-macos-x86_64-update.tar.gz",
            "https://dl.example/Snapflare-portable.exe",
        ] {
            assert_eq!(AssetKind::of(url), AssetKind::Binary, "{url}");
        }
    }

    #[test]
    fn asset_file_name_drops_path_and_query() {
        assert_eq!(asset_file_name("https://h/p/q/Snapflare.msi?a=1&b=2"), "Snapflare.msi");
        assert_eq!(asset_file_name("Snapflare.msi"), "Snapflare.msi");
        assert_eq!(asset_file_name("https://h/p/"), "");
    }

    #[test]
    fn temp_path_is_stable_per_url_and_keeps_the_suffix() {
        let url = "https://dl.example/v1.6.2/Snapflare-portable.exe";
        let path = temp_path_for_url(url);
        assert_eq!(path, temp_path_for_url(url));
        assert_ne!(path, temp_path_for_url("https://dl.example/v1.6.3/Snapflare-portable.exe"));
        assert_eq!(path.parent(), Some(std::env::temp_dir().as_path()));

        let name = path.file_name().unwrap().to_str().unwrap();
        let tag = name.strip_prefix("snapflare-update-").unwrap().strip_suffix(".exe").unwrap();
        assert_eq!(tag.len(), 16);
        assert_eq!(tag, &to_hex(&Sha256::digest(url.as_bytes()))[..16]);
    }

    #[test]
    fn unpack_folder_sits_beside_the_download() {
        let download = Path::new("/var/tmp/snapflare-update-ffee.tgz");
        assert_eq!(unpack_folder_for(download), Path::new("/var/tmp/snapflare-update-ffee.extracted"));
    }

    #[test]
    fn unknown_shapes_are_the_binary_itself() {
        for blob in ["/var/tmp/snapflare-update-ffee.exe", "/var/tmp/snapflare-update-ffee.bin"] {
            assert_eq!(extract_binary(Path::new(blob)), Ok(PathBuf::from(blob)));
        }
    }

    #[test]
    fn find_named_searches_subfolders_for_a_file() {
        let scratch = Scratch::new("find");
        let deep = scratch.0.join("release").join("usr").join("bin");
        std::fs::create_dir_all(&deep).unwrap();
        // A folder with the wanted name is not a match.
        std::fs::create_dir_all(scratch.0.join("share").join("snapflare")).unwrap();
        std::fs::write(deep.join("snapflare"), b"elf").unwrap();
        std::fs::write(scratch.0.join("LICENSE"), b"text").unwrap();

        assert_eq!(find_named(&scratch.0, "snapflare"), Some(deep.join("snapflare")));
        assert_eq!(find_named(&scratch.0, "snapflare.exe"), None);
        assert_eq!(find_named(&scratch.0.join("absent"), "snapflare"), None);
    }

    #[test]
    fn archives_hold_snapflares_binary() {
        let scratch = Scratch::new("archives");
        let tar = scratch.0.join("tar");
        std::fs::create_dir_all(tar.join("snapflare")).unwrap();
        std::fs::write(tar.join("snapflare").join("snapflare"), b"elf").unwrap();
        assert_eq!(find_binary(&tar, false), Some(tar.join("snapflare").join("snapflare")));
        let zip = scratch.0.join("zip");
        std::fs::create_dir_all(&zip).unwrap();
        std::fs::write(zip.join("snapflare.exe"), b"pe").unwrap();
        assert_eq!(find_binary(&zip, true), Some(zip.join("snapflare.exe")));
        assert_eq!(find_binary(&scratch.0.join("absent"), true), None);
    }

    #[test]
    fn the_portable_swap_never_moves_across_folders() {
        let scratch = Scratch::new("swap");
        let (temp, home) = (scratch.0.join("temp"), scratch.0.join("home"));
        std::fs::create_dir_all(&temp).unwrap();
        std::fs::create_dir_all(&home).unwrap();
        let download = temp.join("snapflare-update-1.exe");
        let target = home.join("Snapflare-portable.exe");
        std::fs::write(&download, b"new").unwrap();
        std::fs::write(&target, b"old").unwrap();
        // A move that, like MoveFileExW between drives, refuses to leave its
        // folder (ERROR_NOT_SAME_DEVICE).
        let same_folder_only = |from: &Path, to: &Path| -> Result<(), String> {
            if from.parent() != to.parent() { return Err("ERROR_NOT_SAME_DEVICE (17)".into()); }
            std::fs::rename(from, to).map_err(|e| e.to_string())
        };
        let beside = place_beside(&download, &target).unwrap();
        assert_eq!(beside, home.join("Snapflare-portable.exe.new"), "copied beside the target, on its volume");
        assert_eq!(std::fs::read(&target).unwrap(), b"old", "preparing never touches the running build");
        assert_eq!(swap_moves(&beside, &target, &same_folder_only), Ok(()));
        assert_eq!(std::fs::read(&target).unwrap(), b"new");
        assert_eq!(std::fs::read(home.join("Snapflare-portable.exe.old")).unwrap(), b"old");
        assert!(!home.join("Snapflare-portable.exe.new").exists());
        // A failure halfway puts the running build back and leaves no .new.
        std::fs::write(&download, b"newer").unwrap();
        let refuse_last = |from: &Path, to: &Path| -> Result<(), String> {
            if from.to_string_lossy().ends_with(".new") { return Err("locked".into()); }
            std::fs::rename(from, to).map_err(|e| e.to_string())
        };
        let beside = place_beside(&download, &target).unwrap();
        assert!(swap_moves(&beside, &target, &refuse_last).is_err());
        assert_eq!(std::fs::read(&target).unwrap(), b"new");
        assert!(!home.join("Snapflare-portable.exe.new").exists());
        // Both moves refused after the first went through: the target is
        // gone and `.new` stays, the only copy there.
        std::fs::write(&download, b"newest").unwrap();
        let beside = place_beside(&download, &target).unwrap();
        let only_first = std::cell::Cell::new(0);
        let stuck = |from: &Path, to: &Path| -> Result<(), String> {
            only_first.set(only_first.get() + 1);
            if only_first.get() > 1 { return Err("locked".into()); }
            std::fs::rename(from, to).map_err(|e| e.to_string())
        };
        assert!(swap_moves(&beside, &target, &stuck).is_err());
        assert!(!target.exists() && beside.exists(), ".new is kept while the target is missing");
        // A later try puts `.new` in without touching `.old`.
        assert_eq!(swap_moves(&beside, &target, &same_folder_only), Ok(()));
        assert_eq!(std::fs::read(&target).unwrap(), b"newest");
        // Neither the target nor `.old` is there: `.new`, the only copy, goes
        // in rather than being removed.
        std::fs::remove_file(home.join("Snapflare-portable.exe.old")).unwrap();
        std::fs::remove_file(&target).unwrap();
        std::fs::write(&download, b"last").unwrap();
        let beside = place_beside(&download, &target).unwrap();
        assert_eq!(swap_moves(&beside, &target, &same_folder_only), Ok(()));
        assert_eq!(std::fs::read(&target).unwrap(), b"last");
    }

    #[test]
    fn quit_puts_the_running_build_back_or_says_where_a_copy_is() {
        use super::put_back_paths;
        let scratch = Scratch::new("putback");
        let target = scratch.0.join("Snapflare.exe");
        let (beside, aside) = (scratch.0.join("Snapflare.exe.new"), scratch.0.join("Snapflare.exe.old"));
        // Target there: nothing to do.
        std::fs::write(&target, b"x").unwrap();
        assert_eq!(put_back_paths(&beside, &target), Ok(()));
        // Moved aside: it goes back.
        std::fs::rename(&target, &aside).unwrap();
        assert_eq!(put_back_paths(&beside, &target), Ok(()));
        assert_eq!(std::fs::read(&target).unwrap(), b"x");
        // Gone with only `.new` left: the message names `.new`, not a missing `.old`.
        std::fs::remove_file(&target).unwrap();
        std::fs::write(&beside, b"n").unwrap();
        let why = put_back_paths(&beside, &target).unwrap_err();
        assert!(why.contains("Snapflare.exe.new") && !why.contains("Snapflare.exe.old"), "{why}");
        // No copy at all: it says so.
        std::fs::remove_file(&beside).unwrap();
        assert!(put_back_paths(&beside, &target).unwrap_err().contains("no copy is left"));
    }

    #[test]
    fn verify_sha256_accepts_the_right_hash_in_any_case() {
        let scratch = Scratch::new("verify");
        let file = scratch.0.join("download.bin");
        std::fs::write(&file, b"test").unwrap();
        // SHA-256("test"), a well-known value.
        assert_eq!(verify_sha256(&file, LINUX_HASH), Ok(()));
        assert_eq!(verify_sha256(&file, &format!("\t{}  ", LINUX_HASH.to_uppercase())), Ok(()));

        let wrong = verify_sha256(&file, WINDOWS_HASH).unwrap_err();
        assert!(wrong.contains(&format!("its SHA-256 is {LINUX_HASH}")), "{wrong}");
        assert!(wrong.ends_with(&format!("the release lists {WINDOWS_HASH}")), "{wrong}");

        let missing = verify_sha256(&scratch.0.join("gone.bin"), LINUX_HASH).unwrap_err();
        assert!(missing.starts_with("couldn't open ") && missing.contains("to check its hash"), "{missing}");
    }
}
