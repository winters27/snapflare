//! The machine-local state folder (Windows): `%LOCALAPPDATA%\Snapflare`,
//! which folder redirection never moves and roaming profiles never copy, so
//! every launch on this machine and account finds the same one. Only the
//! running copy (the holder of its `instance.lock`) writes in it, so each
//! file in it has one writer:
//!
//! * `instance.lock`, never written: its byte-range lock is the
//!   single-instance exclusion (`instance::take`);
//! * `pipe-name`, the request channel's current name, written by the holder;
//! * `state.json`, what Snapflare remembers between runs (the last region,
//!   recent update attempts).
//!
//! Without a usable state folder Snapflare does not start.
//!
//! The placement's primitives live here too: the no-replace rename
//! (`rename`), a file's identity (`identity`), the destination volume's
//! work place (`volume`, `cloud`), and the held copies and place records
//! (`held`): `held/<A>.<nonce>.{json,<ext>}` and `places/<A>.<nonce>.json`.

mod cloud;
mod held;
mod identity;
pub(crate) mod reg;
mod rename;
mod volume;

pub use held::{
    boot_read, drop_held, held_bytes, hold_placed, later_cold_boot, mark_held, release_held, repeat_deletes,
    told_again, write_place_record,
};
pub(crate) use held::{delete_by_handle, held_file, held_records, is_dataless, rewrite_record};
#[cfg(test)]
pub(crate) use held::record_path;
pub use identity::identity_of;
pub(crate) use rename::create_denied;
pub use rename::{
    delete_pending, note_deleted, rename_after_delete, rename_no_replace, settle_after_delete, MoveFrom,
};
pub(crate) use volume::{volume_id, work_place_at};
pub use volume::work_place;

use std::os::windows::ffi::OsStrExt as _;
use std::os::windows::io::{FromRawHandle as _, OwnedHandle};
use std::path::{Path, PathBuf};

use snapflare_core::brand;
use snapflare_core::run::{NameError, NoState, OwnPath, RunToken};
use snapflare_platform::child_api::StateDir;
use windows::core::PCWSTR;
use windows::Win32::Security::Cryptography::{BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_LIST_DIRECTORY, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{FOLDERID_LocalAppData, SHGetKnownFolderPath, KNOWN_FOLDER_FLAG};

/// This machine's state folder, made when absent and held open.
pub fn resolve() -> Result<StateDir, NoState> {
    let local = local_app_data().map_err(|why| NoState::Unavailable { folder: PathBuf::from(r"%LOCALAPPDATA%"), why })?;
    at(&local.join(brand::LOCAL_FOLDER))
}

/// The state folder at `path`, made when absent and held open: for the
/// tests, and the one `resolve` picks.
pub fn at(path: &Path) -> Result<StateDir, NoState> {
    let unavailable = |why: String| NoState::Unavailable { folder: path.to_owned(), why };
    std::fs::create_dir_all(path).map_err(|e| unavailable(e.to_string()))?;
    let wide = wide(path);
    // Reading and writing in it are shared, deleting or moving it never.
    let handle = unsafe {
        CreateFileW(PCWSTR(wide.as_ptr()), FILE_LIST_DIRECTORY.0, FILE_SHARE_READ | FILE_SHARE_WRITE, None,
            OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, None)
    }.map_err(|e| unavailable(e.message()))?;
    // SAFETY: the handle was just opened and is owned only here.
    let dir = unsafe { OwnedHandle::from_raw_handle(handle.0) };
    Ok(StateDir::from_parts(path.to_owned(), dir, true))
}

/// A new run's name, from the system's random source.
pub fn draw_token() -> RunToken { RunToken::from_raw(random_u64()) }

/// The owner this process writes destination probes and place records
/// under: drawn once.
pub(crate) fn run_owner() -> RunToken {
    static OWNER: std::sync::OnceLock<RunToken> = std::sync::OnceLock::new();
    *OWNER.get_or_init(draw_token)
}

/// 64 bits from the system's random source.
pub(crate) fn random_u64() -> u64 {
    let mut bytes = [0u8; 8];
    // The system-preferred generator takes no algorithm handle and cannot
    // fail for a buffer this size.
    let _ = unsafe { BCryptGenRandom(None, &mut bytes, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    u64::from_le_bytes(bytes)
}

/// `path` as a NUL-ended wide string.
pub(crate) fn wide(path: &Path) -> Vec<u16> { path.as_os_str().encode_wide().chain([0]).collect() }

/// The Win32 error code inside a Windows API error (its HRESULT's low
/// word when it came from a Win32 code).
pub(crate) fn win32_code(e: &windows::core::Error) -> u32 {
    let hr = e.code().0 as u32;
    if hr & 0xFFFF_0000 == 0x8007_0000 { hr & 0xFFFF } else { hr }
}

/// A Windows API error as the `io::Error` of its Win32 code.
pub(crate) fn os_error(e: &windows::core::Error) -> std::io::Error {
    std::io::Error::from_raw_os_error(win32_code(e) as i32)
}

/// The state folder's subfolders, one per kind of state file.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StateSub {
    Live,
    Journal,
    Probe,
    App,
    Parts,
    RecWork,
    GifWork,
    SaveWork,
    Notices,
    Ffmpeg,
    Places,
    Limits,
    Held,
}

impl StateSub {
    /// The subfolder's name.
    pub fn folder(self) -> &'static str {
        match self {
            StateSub::Live => "live",
            StateSub::Journal => "journal",
            StateSub::Probe => "probe",
            StateSub::App => "app",
            StateSub::Parts => "parts",
            StateSub::RecWork => "rec-work",
            StateSub::GifWork => "gif-work",
            StateSub::SaveWork => "save-work",
            StateSub::Notices => "notices",
            StateSub::Ffmpeg => "ffmpeg",
            StateSub::Places => "places",
            StateSub::Limits => "limits",
            StateSub::Held => "held",
        }
    }
}

/// The longest file name, in UTF-16 units, any volume we keep state on
/// takes.
const NAME_MAX: usize = 255;

/// `<state>/<sub>/<token>.<rest>`: a state file written by the run `token`,
/// in the one name grammar `<owner>.<rest>`. `rest` is one name (no folder),
/// so every state file says which run wrote it.
pub fn own(dir: &StateDir, token: RunToken, sub: StateSub, rest: &str) -> Result<OwnPath, NameError> {
    if rest.is_empty() { return Err(NameError::Empty); }
    let refused = |c: char| c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*');
    if rest.chars().any(refused) || rest.ends_with(['.', ' ']) { return Err(NameError::BadChar); }
    let name = format!("{token}.{rest}");
    if name.encode_utf16().count() > NAME_MAX { return Err(NameError::TooLong); }
    Ok(OwnPath::from_parts(dir.path().join(sub.folder()).join(name), token))
}

/// `FOLDERID_LocalAppData` from the shell, never from the environment.
pub(crate) fn local_app_data() -> Result<PathBuf, String> { known_folder(&FOLDERID_LocalAppData) }

/// A known folder's path from the shell.
pub(crate) fn known_folder(id: &windows::core::GUID) -> Result<PathBuf, String> {
    let raw = unsafe { SHGetKnownFolderPath(id, KNOWN_FOLDER_FLAG(0), None) }
        .map_err(|e| e.message())?;
    let path = unsafe { raw.to_string() }.map_err(|e| e.to_string());
    unsafe { CoTaskMemFree(Some(raw.0 as *const _)) };
    path.map(PathBuf::from)
}

/// `path` with `\\?\` (and `\\?\UNC\`) taken off, `/` read as `\`, no
/// trailing separator, and lowercase, so two spellings of one folder
/// compare equal.
pub(crate) fn plain(path: &Path) -> String {
    let text = path.to_string_lossy().replace('/', "\\");
    let text = match text.strip_prefix(r"\\?\UNC\") {
        Some(rest) => format!(r"\\{rest}"),
        None => text.strip_prefix(r"\\?\").map(str::to_owned).unwrap_or(text),
    };
    text.trim_end_matches('\\').to_lowercase()
}

/// Whether `folder` is `root` or inside it, compared case-insensitively.
pub(crate) fn under_root(folder: &Path, root: &Path) -> bool {
    let (folder, root) = (plain(folder), plain(root));
    !root.is_empty() && (folder == root || folder.strip_prefix(&root).is_some_and(|rest| rest.starts_with('\\')))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings_file;

    #[test]
    fn state_json_round_trips_in_the_state_folder() {
        let root = std::env::temp_dir().join(format!("snapflare-state-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dir = at(&root.join("Snapflare")).unwrap();
        let state = snapflare_core::app_state::AppState {
            last_region: Some([-1920, 0, 800, 600]),
            ..Default::default()
        };
        // Start-up names it there (`paths.state`).
        let file = dir.path().join("state.json");
        settings_file::save_state(&state, &file).unwrap();
        assert_eq!(settings_file::load_state(&file), state);
        // Held open: the folder can't be deleted under the run.
        assert!(std::fs::remove_dir_all(&root).is_err());
        drop(dir);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn own_names_say_their_writer_and_refuse_a_folder() {
        let root = std::env::temp_dir().join(format!("snapflare-own-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dir = at(&root).unwrap();
        let token = RunToken::from_raw(0xab);
        let path = own(&dir, token, StateSub::Held, "77.png").unwrap();
        assert_eq!(path.path(), root.join("held").join("00000000000000ab.77.png"));
        assert_eq!(path.owner(), token);
        assert_eq!(own(&dir, token, StateSub::Held, ""), Err(NameError::Empty));
        for bad in [r"..\x", "a/b", "a:b", "trailing.", "trailing "] {
            assert_eq!(own(&dir, token, StateSub::Held, bad), Err(NameError::BadChar), "{bad}");
        }
        assert_eq!(own(&dir, token, StateSub::Held, &"n".repeat(250)), Err(NameError::TooLong));
        drop(dir);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn local_app_data_comes_from_the_shell_and_tokens_differ() {
        // Read only: nothing is made there.
        let local = local_app_data().unwrap();
        assert!(local.is_absolute() && local.is_dir(), "{}", local.display());
        assert_ne!(draw_token(), draw_token());
    }
}
