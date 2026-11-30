#![allow(clippy::disallowed_methods, clippy::disallowed_types, clippy::disallowed_macros,
         reason = "BUILD: the build script runs in cargo, never in the app")]
/*!
Puts the FFmpeg this build ships beside the built `snapflare` executable and
stamps its size and SHA-256 into the binary, so the app runs that file and no
other (`snapflare_workers::ffmpeg::verify`).

Where the FFmpeg comes from, first match wins:

1. `SNAPFLARE_FFMPEG`, an explicit path. Release builds set it to the
   `ffmpeg-7.1.2` release's static `ffmpeg.exe`, which the MSI installs beside
   `snapflare.exe`.
2. `ffmpeg` (`ffmpeg.exe` on Windows) on the build machine's `PATH`, which is
   fine for local development.

The copy goes into `target/<profile>/`, beside the executable, and the stamp
into `OUT_DIR/ffmpeg_stamp.rs` (an `Option<FfmpegStamp>` expression), both
from the one copied file. With no FFmpeg at build time the stamp is `None`
and the app says the build has none; a copy changed by hand afterwards no
longer matches its stamp and reads as damaged.

With the `embed-ffmpeg` feature (the single-file portable exe) that same
file is also deflated into `OUT_DIR/ffmpeg.deflate`, which the binary
carries and unpacks on first need; such a build with no FFmpeg fails.
*/

use std::{
    env, fs,
    io::Read as _,
    path::{Path, PathBuf},
    time::SystemTime,
};

use sha2::{Digest as _, Sha256};

/// The ffmpeg file name on the machine running the build.
const FFMPEG_NAME: &str = if cfg!(target_os = "windows") { "ffmpeg.exe" } else { "ffmpeg" };

/// What makes cargo run this script again: a changed override (so a CI
/// switch takes effect), a changed `PATH` (the fallback's source), or an
/// edit to the script itself. The copied file and its source are added once
/// they are known.
const RERUN_WHEN: [&str; 3] =
    ["rerun-if-env-changed=SNAPFLARE_FFMPEG", "rerun-if-env-changed=PATH", "rerun-if-changed=build.rs"];

fn main() {
    for directive in RERUN_WHEN {
        println!("cargo:{directive}");
    }
    #[cfg(windows)]
    name_the_exe();
    let (copied, note) = bundle_ffmpeg();
    if let Some(note) = note {
        println!("cargo:warning={note}");
    }
    let stamp = match copied.as_deref().map(stamp_of) {
        Some(Ok(stamp)) => stamp,
        Some(Err(e)) => {
            println!("cargo:warning=Could not hash the bundled ffmpeg: {e}");
            "None".to_owned()
        }
        None => "None".to_owned(),
    };
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("cargo sets OUT_DIR"));
    if env::var_os("CARGO_FEATURE_EMBED_FFMPEG").is_some() {
        let (Some(file), true) = (copied.as_deref(), stamp != "None") else {
            panic!("embed-ffmpeg needs an FFmpeg at build time: set SNAPFLARE_FFMPEG to the one to ship");
        };
        deflate(file, &out_dir.join("ffmpeg.deflate")).expect("the bundled ffmpeg deflates into OUT_DIR");
    }
    fs::write(out_dir.join("ffmpeg_stamp.rs"), stamp).expect("OUT_DIR is writable");
}

/// The exe's own icon, name and version. Without them Task Manager and
/// Explorer show a blank icon and "snapflare.exe".
#[cfg(windows)]
fn name_the_exe() {
    const ICON: &str = "../../../icons/Snapflare.ico";
    println!("cargo:rerun-if-changed={ICON}");
    // The version comes from Cargo.toml.
    winresource::WindowsResource::new()
        .set_icon(ICON)
        .set("FileDescription", "Snapflare")
        .set("ProductName", "Snapflare")
        .set("CompanyName", "winters27")
        .set("InternalName", "snapflare")
        .set("OriginalFilename", "snapflare.exe")
        .compile()
        .expect("the exe's icon and name compile (rc.exe, from the Windows SDK)");
}

/// `file` deflated at the best level into `to`, for the portable exe.
fn deflate(file: &Path, to: &Path) -> std::io::Result<()> {
    use std::io::Write as _;
    let out = fs::File::create(to)?;
    let mut encoder = flate2::write::DeflateEncoder::new(std::io::BufWriter::new(out), flate2::Compression::best());
    std::io::copy(&mut fs::File::open(file)?, &mut encoder)?;
    encoder.finish()?.flush()
}

/// Do the copy. Returns the copy beside the binary (when there is one) and
/// the note to show in the build output, if any.
fn bundle_ffmpeg() -> (Option<PathBuf>, Option<String>) {
    let Some(source) = ffmpeg_source() else {
        return (None, Some(
            "ffmpeg not found at build time, so this build has none and cannot record or convert. \
             Set SNAPFLARE_FFMPEG=/path/to/ffmpeg (preferably static) to bundle one."
                .to_owned(),
        ));
    };
    if !source.is_file() {
        return (None, Some(format!("SNAPFLARE_FFMPEG points at a non-file: {}", source.display())));
    }
    println!("cargo:rerun-if-changed={}", source.display());
    let Some(profile_dir) = profile_dir() else {
        return (None, Some(
            "Could not locate cargo target/<profile>/ to bundle ffmpeg into. Skipping bundle.".to_owned(),
        ));
    };

    let dest = profile_dir.join(FFMPEG_NAME);
    println!("cargo:rerun-if-changed={}", dest.display());
    // Leave an up-to-date copy alone so incremental builds stay quiet.
    if dest.is_file() && !copy_is_stale(&source, &dest) {
        return (Some(dest), None);
    }
    if let Err(e) = fs::copy(&source, &dest) {
        return (None, Some(format!("Failed to copy ffmpeg {} -> {}: {e}", source.display(), dest.display())));
    }
    mark_executable(&dest);
    let note = format!("Bundled ffmpeg: {} -> {}", source.display(), dest.display());
    (Some(dest), Some(note))
}

/// The stamp expression for `file`: its size and SHA-256.
fn stamp_of(file: &Path) -> std::io::Result<String> {
    let mut reader = fs::File::open(file)?;
    let mut hasher = Sha256::new();
    let mut size = 0u64;
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 { break; }
        hasher.update(&buf[..n]);
        size += n as u64;
    }
    let bytes: Vec<String> = hasher.finalize().iter().map(|b| format!("0x{b:02x}")).collect();
    Ok(format!(
        "Some(snapflare_platform::child_api::FfmpegStamp {{ size: {size}, sha256: [{}] }})",
        bytes.join(", ")
    ))
}

/// Give the copy `rwxr-xr-x` on Unix; a failure here only shows up later as
/// an ffmpeg that will not start, so it is not worth failing the build over.
/// Windows needs nothing.
fn mark_executable(file: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(file, fs::Permissions::from_mode(0o755)).ok();
    }
    #[cfg(not(unix))]
    let _ = file;
}

/// `SNAPFLARE_FFMPEG` if it is set (checked by the caller, since it may name
/// something that is not a file), otherwise the first ffmpeg on `PATH`.
fn ffmpeg_source() -> Option<PathBuf> {
    if let Ok(explicit) = env::var("SNAPFLARE_FFMPEG") {
        return Some(PathBuf::from(explicit));
    }
    let separator = if cfg!(target_os = "windows") { ';' } else { ':' };
    env::var("PATH")
        .ok()?
        .split(separator)
        .map(|dir| Path::new(dir).join(FFMPEG_NAME))
        .find(|candidate| candidate.is_file())
}

/// `target/<profile>/`, the folder above `build`. Cargo gives build scripts
/// an `OUT_DIR` of `target/<profile>/build/<package>-<hash>/out`, and newer
/// ones (seen on 1.100) `target/<profile>/build/<package>/<hash>/out`, so the
/// levels are not counted.
fn profile_dir() -> Option<PathBuf> {
    let out_dir = PathBuf::from(env::var("OUT_DIR").ok()?);
    let build = out_dir.ancestors().find(|dir| dir.file_name().is_some_and(|name| name == "build"))?;
    let profile = build.parent()?;
    profile.is_dir().then(|| profile.to_path_buf())
}

/// True unless both files have readable times and sizes, `source` is no
/// newer and both are the same size.
fn copy_is_stale(source: &Path, dest: &Path) -> bool {
    match (facts(source), facts(dest)) {
        (Some((src, src_len)), Some((dst, dst_len))) => src > dst || src_len != dst_len,
        _ => true,
    }
}

fn facts(path: &Path) -> Option<(SystemTime, u64)> {
    let meta = fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}
