//! Whether a folder is synced by a cloud or sync client: Windows' Cloud
//! Files sync roots (OneDrive, Dropbox and every client built on them),
//! OneDrive's and Dropbox's own registrations, Nextcloud's and ownCloud's
//! folder lists, and a Syncthing or Resilio marker in the folder or above.

use std::io;
use std::path::{Path, PathBuf};

use snapflare_core::run::CloudClient;
use windows::core::PCWSTR;
use windows::Win32::Storage::CloudFilters::{CfGetSyncRootInfoByPath, CF_SYNC_ROOT_INFO_PROVIDER, CF_SYNC_ROOT_PROVIDER_INFO};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
use windows::Win32::UI::Shell::{FOLDERID_LocalAppData, FOLDERID_RoamingAppData};

use super::reg::Key;

/// What cloud detection found for a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum CloudSeen {
    /// `client` syncs the folder; `root` is the top of what it syncs.
    Synced { client: CloudClient, root: PathBuf },
    /// A client's own list of folders exists but could not be read, so the
    /// folder may be one of them.
    Unreadable { client: CloudClient },
}

/// The roots the clients' own lists name, and the clients whose list
/// could not be read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct ClientRoots {
    pub roots: Vec<(PathBuf, CloudClient)>,
    pub unreadable: Vec<CloudClient>,
}

/// Cloud detection for `folder`, which exists.
pub(super) fn cloud_of(folder: &Path) -> Option<CloudSeen> {
    if let Some(seen) = sync_root(folder) { return Some(seen); }
    judge(folder, &client_roots(), marker(folder))
}

/// The answer from what was read: a sync root of the Cloud Files API comes
/// first (`cloud_of`), then a listed root or a marker that holds the
/// folder, then an unreadable list.
pub(super) fn judge(folder: &Path, clients: &ClientRoots, marker: Option<(PathBuf, CloudClient)>) -> Option<CloudSeen> {
    let listed = clients.roots.iter().find(|(root, _)| super::under_root(folder, root));
    if let Some((root, client)) = listed {
        return Some(CloudSeen::Synced { client: client.clone(), root: root.clone() });
    }
    if let Some((root, client)) = marker { return Some(CloudSeen::Synced { client, root }); }
    clients.unreadable.first().map(|client| CloudSeen::Unreadable { client: client.clone() })
}

/// Where Windows lists every sync root a Cloud Files provider registered:
/// one key per root, its folder under `UserSyncRoots` by user SID.
const SYNC_ROOT_MANAGER: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\SyncRootManager";

/// The folders of the sync roots Windows has registered.
fn registered_roots() -> Vec<PathBuf> {
    let Some(manager) = Key::open(HKEY_LOCAL_MACHINE, SYNC_ROOT_MANAGER) else { return Vec::new() };
    manager.subkeys().iter()
        .filter_map(|id| Key::open(HKEY_LOCAL_MACHINE, &format!(r"{SYNC_ROOT_MANAGER}\{id}\UserSyncRoots")))
        .flat_map(|users| users.value_names().into_iter().filter_map(move |sid| users.string(&sid)))
        .filter(|folder| !folder.is_empty())
        .map(PathBuf::from)
        .collect()
}

/// The innermost of `roots` that holds `folder`.
fn root_of(folder: &Path, roots: Vec<PathBuf>) -> Option<PathBuf> {
    roots.into_iter().filter(|root| super::under_root(folder, root)).max_by_key(|root| root.as_os_str().len())
}

/// The Cloud Files sync root holding `folder`, with its provider's name.
///
/// The Cloud Files API is asked only about a folder inside a registered
/// root: asked about any other folder, `CfGetSyncRootInfoByPath` (and
/// `ByHandle`) fails and leaves a handle to this process open, one per
/// call, and every recording start asks (Windows 11 build 26300, measured
/// 2026-11-28: 10 calls, 10 handles; none on a real sync root).
fn sync_root(folder: &Path) -> Option<CloudSeen> {
    let root = root_of(folder, registered_roots())?;
    let wide = super::wide(folder);
    let mut info = CF_SYNC_ROOT_PROVIDER_INFO::default();
    // SAFETY: the buffer is the class's own struct, of the size given.
    unsafe {
        CfGetSyncRootInfoByPath(PCWSTR(wide.as_ptr()), CF_SYNC_ROOT_INFO_PROVIDER, (&mut info as *mut CF_SYNC_ROOT_PROVIDER_INFO).cast(),
            std::mem::size_of::<CF_SYNC_ROOT_PROVIDER_INFO>() as u32, None)
    }
    .ok()?;
    let end = info.ProviderName.iter().position(|&c| c == 0).unwrap_or(info.ProviderName.len());
    let name = String::from_utf16_lossy(&info.ProviderName[..end]);
    let client = CloudClient(if name.is_empty() { "a cloud sync app".to_owned() } else { name });
    Some(CloudSeen::Synced { client, root })
}

/// The roots OneDrive, Dropbox, Nextcloud and ownCloud list.
fn client_roots() -> ClientRoots {
    let mut found = ClientRoots::default();
    if let Some(accounts) = Key::open(HKEY_CURRENT_USER, r"Software\Microsoft\OneDrive\Accounts") {
        for account in accounts.subkeys() {
            let folder = Key::open(HKEY_CURRENT_USER, &format!(r"Software\Microsoft\OneDrive\Accounts\{account}"))
                .and_then(|key| key.string("UserFolder"));
            if let Some(folder) = folder.filter(|f| !f.is_empty()) {
                found.roots.push((PathBuf::from(folder), CloudClient("OneDrive".to_owned())));
            }
        }
    }
    let roaming = super::known_folder(&FOLDERID_RoamingAppData).ok();
    let local = super::known_folder(&FOLDERID_LocalAppData).ok();
    let dropbox = CloudClient("Dropbox".to_owned());
    for base in [&roaming, &local].into_iter().flatten() {
        match read_list(&base.join("Dropbox").join("info.json")) {
            Ok(Some(text)) => match dropbox_roots(&text) {
                Some(roots) => found.roots.extend(roots.into_iter().map(|r| (r, dropbox.clone()))),
                None => found.unreadable.push(dropbox.clone()),
            },
            Ok(None) => {}
            Err(_) => found.unreadable.push(dropbox.clone()),
        }
    }
    if let Some(roaming) = &roaming {
        for (folder, file, name) in [("Nextcloud", "nextcloud.cfg", "Nextcloud"), ("ownCloud", "owncloud.cfg", "ownCloud")] {
            let client = CloudClient(name.to_owned());
            match read_list(&roaming.join(folder).join(file)) {
                Ok(Some(text)) => found.roots.extend(cfg_roots(&text).into_iter().map(|r| (r, client.clone()))),
                Ok(None) => {}
                Err(_) => found.unreadable.push(client),
            }
        }
    }
    found
}

/// A client's list file: `None` when it is not there.
fn read_list(path: &Path) -> io::Result<Option<String>> {
    match std::fs::read(path) {
        Ok(bytes) => String::from_utf8(bytes).map(Some).map_err(io::Error::other),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// The `path` of each account in Dropbox's `info.json`, or `None` when it
/// does not parse.
pub(super) fn dropbox_roots(text: &str) -> Option<Vec<PathBuf>> {
    let accounts = serde_json::from_str::<serde_json::Value>(text).ok()?;
    let accounts = accounts.as_object()?;
    Some(accounts.values().filter_map(|a| a.get("path")?.as_str()).map(PathBuf::from).collect())
}

/// The `localPath` of each folder in a Nextcloud or ownCloud `.cfg`.
pub(super) fn cfg_roots(text: &str) -> Vec<PathBuf> {
    text.lines()
        .filter_map(|line| line.split_once('='))
        .filter(|(key, value)| key.trim().ends_with("localPath") && !value.trim().is_empty())
        .map(|(_, value)| PathBuf::from(value.trim()))
        .collect()
}

/// A Syncthing `.stfolder` or Resilio `.sync` in `folder` or above it.
fn marker(folder: &Path) -> Option<(PathBuf, CloudClient)> {
    folder.ancestors().find_map(|at| {
        let client = if at.join(".stfolder").exists() {
            "Syncthing"
        } else if at.join(".sync").is_dir() {
            "Resilio Sync"
        } else {
            return None;
        };
        Some((at.to_owned(), CloudClient(client.to_owned())))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client(name: &str) -> CloudClient { CloudClient(name.to_owned()) }

    #[test]
    fn a_folder_inside_a_listed_root_is_synced_by_that_client() {
        let clients = ClientRoots {
            roots: vec![(PathBuf::from(r"C:\Users\me\OneDrive"), client("OneDrive"))],
            unreadable: Vec::new(),
        };
        let seen = judge(Path::new(r"c:\users\ME\OneDrive\Pictures\Screenshots"), &clients, None);
        assert_eq!(seen, Some(CloudSeen::Synced { client: client("OneDrive"), root: PathBuf::from(r"C:\Users\me\OneDrive") }));
        assert_eq!(judge(Path::new(r"C:\Users\me\OneDriveOld\Pictures"), &clients, None), None, "a sibling with the root's prefix");
        assert_eq!(judge(Path::new(r"C:\Users\me\Pictures"), &clients, None), None);
    }

    #[test]
    fn a_marker_or_an_unreadable_list_decide_what_the_roots_do_not() {
        let mut clients = ClientRoots::default();
        let marker = (PathBuf::from(r"D:\Sync"), client("Syncthing"));
        assert!(matches!(judge(Path::new(r"D:\Sync\shots"), &clients, Some(marker)), Some(CloudSeen::Synced { .. })));
        clients.unreadable.push(client("Nextcloud"));
        assert_eq!(judge(Path::new(r"D:\shots"), &clients, None), Some(CloudSeen::Unreadable { client: client("Nextcloud") }));
    }

    #[test]
    fn the_clients_list_files_are_read_as_they_write_them() {
        let info = r#"{"personal": {"path": "C:\\Users\\me\\Dropbox", "host": 1}, "business": {"path": "C:\\Users\\me\\Dropbox (Work)"}}"#;
        let mut roots = dropbox_roots(info).unwrap();
        roots.sort();
        assert_eq!(roots, [PathBuf::from(r"C:\Users\me\Dropbox"), PathBuf::from(r"C:\Users\me\Dropbox (Work)")]);
        assert_eq!(dropbox_roots("{ broken"), None);
        let cfg = "[General]\nlaunchOnSystemStartup=true\n\n[Accounts]\n0\\Folders\\1\\localPath=C:/Users/me/Nextcloud/\n0\\Folders\\1\\paused=false\n";
        assert_eq!(cfg_roots(cfg), [PathBuf::from("C:/Users/me/Nextcloud/")]);
        assert!(super::super::under_root(Path::new(r"C:\Users\me\Nextcloud\Shots"), &cfg_roots(cfg)[0]));
    }

    #[test]
    fn the_innermost_registered_root_holds_a_folder() {
        let roots = || vec![PathBuf::from(r"C:\Users\me\Drive"), PathBuf::from(r"C:\Users\me\Drive\Team"),
                            PathBuf::from(r"C:\Users\me\Other")];
        assert_eq!(root_of(Path::new(r"c:\users\ME\Drive\Team\Shots"), roots()), Some(PathBuf::from(r"C:\Users\me\Drive\Team")));
        assert_eq!(root_of(Path::new(r"C:\Users\me\Drive\Shots"), roots()), Some(PathBuf::from(r"C:\Users\me\Drive")));
        assert_eq!(root_of(Path::new(r"C:\Users\me\Drivers"), roots()), None, "a name that only starts the same");
        assert_eq!(root_of(Path::new(r"C:\Users\me\Pictures"), roots()), None);
    }

    /// The handles this process holds to itself.
    fn self_handles() -> usize {
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::Threading::GetProcessId;
        let me = std::process::id();
        // SAFETY: GetProcessId only reads a handle value; any other value fails.
        (1..0x4000usize).filter(|v| unsafe { GetProcessId(HANDLE((v * 4) as *mut _)) } == me).count()
    }

    /// Asked about a folder in no sync root, the Cloud Files API leaves a
    /// handle to this process open per call; detection never asks it then
    /// (measured live: one handle per recording start, 309 to 326 over a
    /// soak's 17 recordings).
    #[test]
    fn detection_outside_every_sync_root_leaves_no_handle_to_this_process() {
        let folder = std::env::temp_dir();
        if root_of(&folder, registered_roots()).is_some() { return println!("skipped: the temp folder is synced"); }
        let before = self_handles();
        for _ in 0..10 { let _ = cloud_of(&folder); }
        assert_eq!(self_handles(), before);
    }
}
