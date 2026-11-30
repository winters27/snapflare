//! The watch on `settings.json`'s folder: an overlapped
//! `ReadDirectoryChangesW` whose event is in the signals thread's wait, and a
//! 250 ms debounce timer re-armed by each change of that one file, so a save
//! that truncates and then writes is read once, whole. Our own state lives
//! in the state folder, so the only other writes here are rare.

use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};
use std::path::Path;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{ERROR_IO_INCOMPLETE, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, ReadDirectoryChangesW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OVERLAPPED, FILE_LIST_DIRECTORY,
    FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE, FILE_NOTIFY_INFORMATION,
    FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::Threading::{CreateEventW, CreateWaitableTimerW, ResetEvent, SetWaitableTimer};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

/// How long after the last change the file is read.
const DEBOUNCE_100NS: i64 = 250 * 10_000;

fn raw(h: &OwnedHandle) -> HANDLE { HANDLE(h.as_raw_handle()) }

fn own(h: HANDLE) -> OwnedHandle {
    // SAFETY: every caller passes a handle it just opened and owns.
    unsafe { OwnedHandle::from_raw_handle(h.0) }
}

pub(super) struct SettingsWatch {
    dir: OwnedHandle,
    change: OwnedHandle,
    debounce: OwnedHandle,
    /// Boxed with the buffer: the kernel writes both until the read ends.
    ov: Box<OVERLAPPED>,
    buf: Vec<u32>,
    name: String,
}

impl SettingsWatch {
    /// Watches the folder `settings` is in for changes to it.
    pub(super) fn start(settings: &Path) -> Result<SettingsWatch, String> {
        let folder = settings.parent().ok_or("no folder")?;
        let name = settings.file_name().ok_or("no file name")?.to_string_lossy().into_owned();
        let wide: Vec<u16> = crate::state::wide(folder);
        let dir = unsafe {
            CreateFileW(PCWSTR(wide.as_ptr()), FILE_LIST_DIRECTORY.0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED, None)
        }.map_err(|e| e.message())?;
        let dir = own(dir);
        let change = own(unsafe { CreateEventW(None, true, false, None) }.map_err(|e| e.message())?);
        let debounce = own(unsafe { CreateWaitableTimerW(None, false, None) }.map_err(|e| e.message())?);
        let ov = Box::new(OVERLAPPED { hEvent: raw(&change), ..Default::default() });
        let mut watch = SettingsWatch { dir, change, debounce, ov, buf: vec![0; 2048], name };
        watch.arm()?;
        Ok(watch)
    }

    /// The change event and the debounce timer, in that order.
    pub(super) fn events(&self) -> [HANDLE; 2] { [raw(&self.change), raw(&self.debounce)] }

    fn arm(&mut self) -> Result<(), String> {
        unsafe { let _ = ResetEvent(raw(&self.change)); }
        *self.ov = OVERLAPPED { hEvent: raw(&self.change), ..Default::default() };
        let filter = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_SIZE;
        unsafe {
            ReadDirectoryChangesW(raw(&self.dir), self.buf.as_mut_ptr().cast(), (self.buf.len() * 4) as u32, false, filter,
                None, Some(&mut *self.ov), None)
        }.map_err(|e| e.message())
    }

    /// Takes in what changed, if the read ended: a change of the settings
    /// file (or more changes than the buffer held) re-arms the debounce.
    /// An error ends the watch.
    pub(super) fn turn(&mut self) -> Result<(), String> {
        let mut n = 0u32;
        match unsafe { GetOverlappedResult(raw(&self.dir), &*self.ov, &mut n, false) } {
            Ok(()) => {}
            Err(e) if e.code() == ERROR_IO_INCOMPLETE.to_hresult() => return Ok(()),
            Err(e) => return Err(e.message()),
        }
        if n == 0 || self.names().any(|changed| changed.eq_ignore_ascii_case(&self.name)) {
            let due = -DEBOUNCE_100NS;
            unsafe { SetWaitableTimer(raw(&self.debounce), &due, 0, None, None, false) }.map_err(|e| e.message())?;
        }
        self.arm()
    }

    /// The file names in the buffer's records.
    fn names(&self) -> impl Iterator<Item = String> + '_ {
        let bytes = self.buf.as_ptr().cast::<u8>();
        let len = self.buf.len() * 4;
        let mut at = Some(0usize);
        std::iter::from_fn(move || {
            let offset = at?;
            if offset + std::mem::size_of::<FILE_NOTIFY_INFORMATION>() > len { return None; }
            // SAFETY: records are DWORD-aligned inside the buffer, and each
            // name lies inside it, as the kernel wrote them.
            let record = unsafe { &*(bytes.add(offset) as *const FILE_NOTIFY_INFORMATION) };
            let chars = record.FileNameLength as usize / 2;
            let name = unsafe { std::slice::from_raw_parts(record.FileName.as_ptr(), chars) };
            at = (record.NextEntryOffset != 0).then(|| offset + record.NextEntryOffset as usize);
            Some(String::from_utf16_lossy(name))
        })
    }
}

impl Drop for SettingsWatch {
    fn drop(&mut self) {
        let mut n = 0u32;
        unsafe {
            let _ = CancelIoEx(raw(&self.dir), Some(&*self.ov));
            let _ = GetOverlappedResult(raw(&self.dir), &*self.ov, &mut n, true);
        }
    }
}
