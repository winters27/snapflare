//! The destination folder's volume: its kind by driver, its identity, its
//! limits, whether a client syncs it, the capability a probe rename finds,
//! and from those the work place every save and recording is written
//! through. Each read can wait on a network volume, so callers run it on a
//! bounded worker.

use std::fs::{File, OpenOptions};
use std::os::windows::fs::OpenOptionsExt as _;
use std::os::windows::io::AsRawHandle as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use snapflare_core::run::{
    DestKind, DestVolume, MoveAnswer, NetProtocol, PlaceCap, StagedWhy, VolumeId, VolumeReadError, WorkPlace,
};
use snapflare_platform::child_api::{ExitFlag, StateDir};
use windows::core::PCWSTR;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    FileRemoteProtocolInfo, GetDriveTypeW, GetFileInformationByHandleEx, GetFinalPathNameByHandleW,
    GetVolumeInformationByHandleW, GetVolumeNameForVolumeMountPointW, GetVolumePathNameW, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_READ_ATTRIBUTES, FILE_REMOTE_PROTOCOL_INFO, VOLUME_NAME_DOS,
};
use windows::Win32::System::IO::DeviceIoControl;

use super::cloud::{self, CloudSeen};
use super::rename::{rename_no_replace, MoveFrom};

/// `GetDriveTypeW`'s answers.
const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;
const DRIVE_REMOTE: u32 = 4;
const DRIVE_RAMDISK: u32 = 6;

/// The volume's disk extents, asked on its handle.
const IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS: u32 = 0x0056_0000;
const ERROR_MORE_DATA: u32 = 234;

/// `FILE_REMOTE_PROTOCOL_INFO.Protocol`'s network providers.
const WNNC_NET_SMB: u32 = 0x0002_0000;
const WNNC_NET_DAV: u32 = 0x002E_0000;
const WNNC_NET_MS_NFS: u32 = 0x0042_0000;

/// The file systems whose flush reaches the disk and whose no-replace
/// rename works: the one durable list.
const DURABLE: [&str; 5] = ["NTFS", "ReFS", "FAT", "FAT32", "exFAT"];

/// The largest file FAT and FAT32 hold.
const FAT_MAX_FILE: u64 = 4 * 1024 * 1024 * 1024 - 1;

/// The probe tries a fresh name this many times over `PROBE_SPAN`.
const PROBE_TRIES: u32 = 3;
const PROBE_SPAN: Duration = Duration::from_secs(2);

/// Every share mode.
const SHARE_ALL: u32 = 7;

/// What the volume's driver says, from which its kind is decided.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct KindFacts {
    /// Set when the redirector answers `FileRemoteProtocolInfo` or the
    /// drive is remote.
    pub remote: Option<RemoteFacts>,
    pub drive_type: u32,
    pub fs_name: String,
    pub extents: Extents,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct RemoteFacts {
    /// `FILE_REMOTE_PROTOCOL_INFO.Protocol`, when the redirector gave it.
    pub protocol: Option<u32>,
    /// The server the final path names (empty when it names none).
    pub server: String,
}

/// What `IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS` said on the volume's handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Extents {
    /// It answered, or answered that more extents follow.
    Disk,
    /// It answered an error: no disk under the volume.
    None,
    /// The volume could not be opened.
    OpenFailed,
}

/// The kind of a volume, by its driver, never by the file system name a
/// driver reports. Anything not positively Local, Network or Memory is
/// Virtual. Offline Files and WebDAV take the kind their redirector reports.
pub(super) fn kind_of(facts: &KindFacts) -> DestKind {
    if let Some(remote) = &facts.remote {
        let protocol = remote.protocol.and_then(|p| match p {
            WNNC_NET_SMB => Some(NetProtocol::Smb),
            WNNC_NET_DAV => Some(NetProtocol::WebDav),
            WNNC_NET_MS_NFS => Some(NetProtocol::Nfs),
            _ => None,
        });
        return match protocol {
            Some(protocol) if !remote.server.is_empty() && !this_machine(&remote.server) => DestKind::Network { protocol },
            _ => DestKind::Virtual,
        };
    }
    if facts.drive_type == DRIVE_RAMDISK { return DestKind::Memory; }
    if !matches!(facts.drive_type, DRIVE_FIXED | DRIVE_REMOVABLE) || facts.extents != Extents::Disk {
        return DestKind::Virtual;
    }
    if DURABLE.iter().any(|fs| fs.eq_ignore_ascii_case(&facts.fs_name)) { DestKind::Local } else { DestKind::Unlisted }
}

/// A share served by this machine or its host: loopback, the session's
/// own computer, a remote desktop's drives, the VM tools' shares and WSL.
fn this_machine(server: &str) -> bool {
    let server = server.trim_matches(['[', ']']).to_ascii_lowercase();
    let own = std::env::var("COMPUTERNAME").map(|n| n.to_ascii_lowercase()).unwrap_or_default();
    matches!(server.as_str(), "localhost" | "127.0.0.1" | "::1" | "." | "?" | "tsclient" | "vmware-host" | "vboxsvr"
        | "vboxsrv" | "wsl$" | "wsl.localhost")
        || (!own.is_empty() && server == own)
}

/// The work place from the volume, its cloud client and its capability:
/// `InPlace` for a Local folder no client syncs whose probe rename worked
/// (and `Memory`); on a state folder that does not outlive a restart, an
/// Unlisted one too; `Staged` otherwise.
pub(super) fn decide(dest: DestVolume, cloud: Option<CloudSeen>, cap: PlaceCap, durable: bool, same_volume: bool) -> WorkPlace {
    let staged = |dest, why| WorkPlace::Staged { dest, why, cap, same_volume };
    match cloud {
        Some(CloudSeen::Synced { client, .. }) => return staged(dest, StagedWhy::Cloud { client }),
        Some(CloudSeen::Unreadable { client }) => return staged(dest, StagedWhy::ClientUnreadable { client }),
        None => {}
    }
    match dest.kind {
        DestKind::Memory => WorkPlace::InPlace { dest, cap },
        DestKind::Local if cap == PlaceCap::Rename => WorkPlace::InPlace { dest, cap },
        DestKind::Local => staged(dest, StagedWhy::NoRename),
        DestKind::Unlisted if !durable && cap == PlaceCap::Rename => WorkPlace::InPlace { dest, cap },
        DestKind::Unlisted => staged(dest, StagedWhy::Unlisted),
        DestKind::Network { .. } => staged(dest, StagedWhy::Network),
        DestKind::Virtual => staged(dest, StagedWhy::Virtual),
    }
}

/// The work place for the folder `dest`, which must exist. Cloud detection,
/// the kind, the identity, the largest file and the capability are all
/// decided here, so every caller shares one answer. Unbounded: a caller
/// runs it on a worker it can abandon, and its own bound answers
/// `VolumeReadError::TimedOut`.
pub fn work_place(dir: &StateDir, dest: &Path) -> Result<WorkPlace, VolumeReadError> {
    work_place_at(dir.path(), dir.durable(), dest)
}

/// `work_place` for the state folder at `state`, for a helper thread that
/// cannot borrow the `StateDir`.
pub(crate) fn work_place_at(state: &Path, durable: bool, dest: &Path) -> Result<WorkPlace, VolumeReadError> {
    let io = |e: std::io::Error| VolumeReadError::Io { why: e.to_string() };
    let dest = std::path::absolute(dest).map_err(io)?;
    let facts = read_volume(&dest).map_err(io)?;
    let kind = kind_of(&facts.kind);
    let max_file = matches!(facts.kind.fs_name.to_ascii_uppercase().as_str(), "FAT" | "FAT32").then_some(FAT_MAX_FILE);
    let volume = DestVolume { kind, id: facts.id, label: facts.label, rel: facts.rel, max_file, name_max: facts.name_max };
    let cloud = cloud::cloud_of(&dest);
    let cap = match (&volume.kind, &cloud) {
        (DestKind::Memory, _) => PlaceCap::Rename,
        // No probe runs inside a sync root, where its files would be
        // uploaded: a Local kind there renames by its kind, any other is
        // probed in the sync root's parent.
        (DestKind::Local, Some(_)) => PlaceCap::Rename,
        (_, Some(CloudSeen::Synced { root, .. })) => match root.parent() {
            Some(parent) => probe(parent).unwrap_or(PlaceCap::CreateCopy),
            None => PlaceCap::CreateCopy,
        },
        (_, Some(CloudSeen::Unreadable { .. })) => PlaceCap::CreateCopy,
        (_, None) => probe(&dest)?,
    };
    let same_volume = volume.id != VolumeId::Unknown
        && read_volume(state).is_ok_and(|state| state.id == volume.id);
    Ok(decide(volume, cloud, cap, durable, same_volume))
}

/// The identity of the volume the folder `folder` is on.
pub(crate) fn volume_id(folder: &Path) -> std::io::Result<VolumeId> { read_volume(folder).map(|facts| facts.id) }

/// What `read_volume` found.
struct VolumeFacts {
    kind: KindFacts,
    id: VolumeId,
    label: String,
    rel: PathBuf,
    name_max: u16,
}

/// The volume `folder` is on, read through the folder's own handle.
fn read_volume(folder: &Path) -> std::io::Result<VolumeFacts> {
    let wide = super::wide(folder);
    let mut root_buf = vec![0u16; 1024];
    // SAFETY: the name is NUL-ended and the buffer is ours.
    unsafe { GetVolumePathNameW(PCWSTR(wide.as_ptr()), &mut root_buf) }.map_err(|e| super::os_error(&e))?;
    let root = from_wide(&root_buf);
    let handle: File = OpenOptions::new().access_mode(FILE_READ_ATTRIBUTES.0).share_mode(SHARE_ALL)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0).open(folder)?;
    let raw = HANDLE(handle.as_raw_handle());

    let mut remote_info = FILE_REMOTE_PROTOCOL_INFO::default();
    // SAFETY: the buffer is the class's own struct, of the size given.
    let protocol = unsafe {
        GetFileInformationByHandleEx(raw, FileRemoteProtocolInfo, (&mut remote_info as *mut FILE_REMOTE_PROTOCOL_INFO).cast(),
            std::mem::size_of::<FILE_REMOTE_PROTOCOL_INFO>() as u32)
    }
    .ok()
    .map(|()| remote_info.Protocol);
    let root_w = super::wide(&root);
    // SAFETY: the root is NUL-ended.
    let drive_type = unsafe { GetDriveTypeW(PCWSTR(root_w.as_ptr())) };

    let (mut label_buf, mut fs_buf) = (vec![0u16; 261], vec![0u16; 261]);
    let (mut serial, mut max_component) = (0u32, 255u32);
    // SAFETY: the buffers and numbers are ours, their sizes the slices'.
    let named = unsafe {
        GetVolumeInformationByHandleW(raw, Some(&mut label_buf), Some(&mut serial as *mut u32),
            Some(&mut max_component as *mut u32), None, Some(&mut fs_buf))
    };
    let (label, fs_name) = if named.is_ok() { (from_wide_str(&label_buf), from_wide_str(&fs_buf)) } else { Default::default() };

    let (server, share) = if protocol.is_some() || drive_type == DRIVE_REMOTE { unc_parts(&final_path(raw)) } else { Default::default() };
    let remote = (protocol.is_some() || drive_type == DRIVE_REMOTE).then(|| RemoteFacts { protocol, server: server.clone() });

    let mut guid_buf = vec![0u16; 64];
    // SAFETY: the root is NUL-ended and the buffer is ours.
    let guid = unsafe { GetVolumeNameForVolumeMountPointW(PCWSTR(root_w.as_ptr()), &mut guid_buf) }.ok()
        .map(|()| from_wide_str(&guid_buf));
    let extents = match (&remote, &guid) {
        (None, Some(guid)) => disk_extents(guid),
        _ => Extents::OpenFailed,
    };

    let id = match (&remote, guid) {
        (Some(_), _) if !server.is_empty() => VolumeId::Share { server: server.clone(), share: share.clone(), serial: Some(serial) },
        (None, Some(guid_path)) => VolumeId::Windows { guid_path, serial },
        _ => VolumeId::Unknown,
    };
    let root_text = root.to_string_lossy().trim_end_matches('\\').to_owned();
    let label = if remote.is_some() && !server.is_empty() {
        format!(r"\\{server}\{share}")
    } else if label.is_empty() {
        root_text
    } else {
        format!("{label} ({root_text})")
    };
    let skip = root.components().count();
    let rel: PathBuf = folder.components().skip(skip).collect();
    Ok(VolumeFacts {
        kind: KindFacts { remote, drive_type, fs_name, extents },
        id,
        label,
        rel,
        name_max: max_component.min(255) as u16,
    })
}

/// Whether the volume `guid` (`\\?\Volume{...}\`) has disk extents: its
/// handle opened with no access, which needs no elevation.
fn disk_extents(guid: &str) -> Extents {
    let Ok(volume) = OpenOptions::new().access_mode(0).share_mode(SHARE_ALL).open(guid.trim_end_matches('\\')) else {
        return Extents::OpenFailed;
    };
    let mut out = [0u64; 8];
    let mut returned = 0u32;
    // SAFETY: the out buffer is ours, of the size given; no input buffer.
    let asked = unsafe {
        DeviceIoControl(HANDLE(volume.as_raw_handle()), IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS, None, 0,
            Some(out.as_mut_ptr().cast()), std::mem::size_of_val(&out) as u32, Some(&mut returned as *mut u32), None)
    };
    match asked {
        Ok(()) => Extents::Disk,
        Err(e) if super::win32_code(&e) == ERROR_MORE_DATA => Extents::Disk,
        Err(_) => Extents::None,
    }
}

/// The handle's final path (`\\?\UNC\server\share\...` on a share, mapped
/// drives included), or empty.
fn final_path(handle: HANDLE) -> String {
    let mut buf = vec![0u16; 32768];
    // SAFETY: the buffer is ours, of the size given.
    let len = unsafe { GetFinalPathNameByHandleW(handle, &mut buf, VOLUME_NAME_DOS) } as usize;
    if len == 0 || len > buf.len() { return String::new(); }
    String::from_utf16_lossy(&buf[..len])
}

/// The server and share a UNC path names.
pub(super) fn unc_parts(path: &str) -> (String, String) {
    let rest = match path.strip_prefix(r"\\?\UNC\") {
        Some(rest) => rest,
        None if path.starts_with(r"\\?\") || path.starts_with(r"\\.\") => "",
        None => path.strip_prefix(r"\\").unwrap_or(""),
    };
    let mut parts = rest.split('\\');
    let server = parts.next().unwrap_or("").to_owned();
    let share = parts.next().unwrap_or("").to_owned();
    (server, share)
}

fn from_wide(buf: &[u16]) -> PathBuf { PathBuf::from(from_wide_str(buf)) }

fn from_wide_str(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// The capability a probe rename finds in `folder`: a tokened 0-byte part
/// renamed with no replace onto its free done name, then deleted. Only
/// Moved (Rename) and Unsupported (CreateCopy, as Windows has no
/// link-then-unlink) count; any other answer tries a fresh name, and after
/// three the folder reads as unreadable.
fn probe(folder: &Path) -> Result<PlaceCap, VolumeReadError> {
    let exit = ExitFlag::new();
    let mut last = MoveAnswer::Stopped;
    for round in 0..PROBE_TRIES {
        if round > 0 { std::thread::sleep(PROBE_SPAN / PROBE_TRIES); }
        let stem = format!(".snapflare-probe.{}-{:016x}", super::run_owner(), super::random_u64());
        let part = folder.join(format!("{stem}.snapflare-probe-part"));
        let done = folder.join(format!("{stem}.snapflare-probe-done"));
        OpenOptions::new().write(true).create_new(true).open(&part)
            .map_err(|e| VolumeReadError::Io { why: e.to_string() })?;
        let answer = rename_no_replace(&exit, MoveFrom::Path(&part), &done);
        let _ = std::fs::remove_file(if answer == MoveAnswer::Moved { &done } else { &part });
        match answer {
            MoveAnswer::Moved => return Ok(PlaceCap::Rename),
            MoveAnswer::Unsupported => return Ok(PlaceCap::CreateCopy),
            other => last = other,
        }
    }
    Err(VolumeReadError::Io { why: format!("the probe rename answered {last:?}") })
}

#[cfg(test)]
mod tests {
    use super::*;
    use snapflare_core::run::CloudClient;

    fn local_disk() -> KindFacts {
        KindFacts { remote: None, drive_type: DRIVE_FIXED, fs_name: "NTFS".into(), extents: Extents::Disk }
    }

    fn share(protocol: Option<u32>, server: &str) -> KindFacts {
        KindFacts {
            remote: Some(RemoteFacts { protocol, server: server.into() }),
            drive_type: DRIVE_REMOTE,
            fs_name: "NTFS".into(),
            extents: Extents::OpenFailed,
        }
    }

    #[test]
    fn kinds_come_from_the_driver_not_the_file_system_name() {
        assert_eq!(kind_of(&local_disk()), DestKind::Local);
        let stick = KindFacts { drive_type: DRIVE_REMOVABLE, fs_name: "exFAT".into(), ..local_disk() };
        assert_eq!(kind_of(&stick), DestKind::Local);
        assert_eq!(kind_of(&share(Some(WNNC_NET_SMB), "nas")), DestKind::Network { protocol: NetProtocol::Smb });
        assert_eq!(kind_of(&share(Some(WNNC_NET_DAV), "dav.example.com")), DestKind::Network { protocol: NetProtocol::WebDav });
        assert_eq!(kind_of(&share(Some(WNNC_NET_SMB), "localhost")), DestKind::Virtual, "a loopback share");
        assert_eq!(kind_of(&share(Some(WNNC_NET_SMB), "tsclient")), DestKind::Virtual, "a remote desktop's drive");
        assert_eq!(kind_of(&share(None, "nas")), DestKind::Virtual, "remote with no listed protocol");
        assert_eq!(kind_of(&share(Some(0x0048_0000), "nas")), DestKind::Virtual, "an unlisted provider");
        // pCloud's drive reads exFAT, removable, not remote, with no extents.
        let pcloud = KindFacts { drive_type: DRIVE_REMOVABLE, fs_name: "exFAT".into(), extents: Extents::None, ..local_disk() };
        assert_eq!(kind_of(&pcloud), DestKind::Virtual);
        let udf = KindFacts { fs_name: "UDF".into(), ..local_disk() };
        assert_eq!(kind_of(&udf), DestKind::Unlisted);
        assert_eq!(kind_of(&KindFacts { drive_type: DRIVE_RAMDISK, ..local_disk() }), DestKind::Memory);
        assert_eq!(kind_of(&KindFacts { extents: Extents::OpenFailed, ..local_disk() }), DestKind::Virtual);
    }

    fn volume(kind: DestKind) -> DestVolume {
        DestVolume { kind, id: VolumeId::Unknown, label: "C:".into(), rel: PathBuf::from("shots"), max_file: None, name_max: 255 }
    }

    #[test]
    fn only_an_unsynced_local_folder_that_renames_is_in_place() {
        let client = CloudClient("OneDrive".into());
        let synced = Some(CloudSeen::Synced { client: client.clone(), root: PathBuf::from(r"C:\Users\me\OneDrive") });
        assert!(matches!(decide(volume(DestKind::Local), None, PlaceCap::Rename, true, true), WorkPlace::InPlace { .. }));
        assert!(matches!(decide(volume(DestKind::Local), synced, PlaceCap::Rename, true, true),
            WorkPlace::Staged { why: StagedWhy::Cloud { client: c }, cap: PlaceCap::Rename, .. } if c == client));
        assert!(matches!(decide(volume(DestKind::Local), None, PlaceCap::CreateCopy, true, true),
            WorkPlace::Staged { why: StagedWhy::NoRename, .. }));
        assert!(matches!(decide(volume(DestKind::Network { protocol: NetProtocol::Smb }), None, PlaceCap::Rename, true, false),
            WorkPlace::Staged { why: StagedWhy::Network, same_volume: false, .. }));
        assert!(matches!(decide(volume(DestKind::Virtual), None, PlaceCap::Rename, true, false),
            WorkPlace::Staged { why: StagedWhy::Virtual, .. }));
        assert!(matches!(decide(volume(DestKind::Unlisted), None, PlaceCap::Rename, true, true),
            WorkPlace::Staged { why: StagedWhy::Unlisted, .. }));
        assert!(matches!(decide(volume(DestKind::Unlisted), None, PlaceCap::Rename, false, true), WorkPlace::InPlace { .. }),
            "a boot-only state folder writes Unlisted in place");
        assert!(matches!(decide(volume(DestKind::Memory), None, PlaceCap::Rename, true, true), WorkPlace::InPlace { .. }));
        let unreadable = Some(CloudSeen::Unreadable { client: CloudClient("Dropbox".into()) });
        assert!(matches!(decide(volume(DestKind::Local), unreadable, PlaceCap::Rename, true, true),
            WorkPlace::Staged { why: StagedWhy::ClientUnreadable { .. }, .. }));
    }

    #[test]
    fn a_unc_path_names_its_server_and_share() {
        assert_eq!(unc_parts(r"\\?\UNC\nas\photos\shots"), ("nas".into(), "photos".into()));
        assert_eq!(unc_parts(r"\\nas\photos"), ("nas".into(), "photos".into()));
        assert_eq!(unc_parts(r"\\?\C:\Users"), (String::new(), String::new()));
    }

    #[test]
    fn the_temp_folder_on_c_is_local_and_in_place_and_the_probe_leaves_nothing() {
        let root = std::env::temp_dir().join(format!("snapflare-workplace-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dest = root.join("shots");
        std::fs::create_dir_all(&dest).unwrap();
        let dir = super::super::at(&root.join("state")).unwrap();
        let place = work_place(&dir, &dest).unwrap();
        let WorkPlace::InPlace { dest: volume, cap: PlaceCap::Rename } = &place else { panic!("{place:?}") };
        assert_eq!(volume.kind, DestKind::Local);
        assert!(matches!(volume.id, VolumeId::Windows { .. }), "{:?}", volume.id);
        assert!(volume.rel.ends_with("shots"), "{}", volume.rel.display());
        assert_eq!(std::fs::read_dir(&dest).unwrap().count(), 0, "the probe's files are gone");
        assert!(matches!(work_place(&dir, &root.join("absent")), Err(VolumeReadError::Io { .. })));
        drop(dir);
        let _ = std::fs::remove_dir_all(&root);
    }
}
