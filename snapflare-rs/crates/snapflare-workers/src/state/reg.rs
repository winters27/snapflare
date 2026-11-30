//! The few registry reads Snapflare makes: Controlled folder access's
//! policy and folders, the sync clients' folders, and the encoder probe's
//! key (the display adapters, the H.264 encoder MFTs and their switches).

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegEnumValueW, RegGetValueW, RegOpenKeyExW, HKEY, KEY_READ, REG_VALUE_TYPE, RRF_RT_ANY,
    RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
};

/// An open registry key, closed on drop.
pub(crate) struct Key(HKEY);

fn wide(text: &str) -> Vec<u16> { text.encode_utf16().chain([0]).collect() }

impl Key {
    /// `root\sub` opened for reading, or `None`.
    pub(crate) fn open(root: HKEY, sub: &str) -> Option<Key> {
        let sub = wide(sub);
        let mut key = HKEY::default();
        // SAFETY: the name is NUL-ended and `key` is ours to fill.
        let opened = unsafe { RegOpenKeyExW(root, PCWSTR(sub.as_ptr()), None, KEY_READ, &mut key) };
        (opened == ERROR_SUCCESS).then_some(Key(key))
    }

    /// A DWORD value, or `None` when absent or of another type.
    pub(crate) fn dword(&self, name: &str) -> Option<u32> {
        let name = wide(name);
        let (mut value, mut len) = (0u32, 4u32);
        // SAFETY: the buffer is a u32 and `len` says so.
        let read = unsafe {
            RegGetValueW(self.0, PCWSTR::null(), PCWSTR(name.as_ptr()), RRF_RT_REG_DWORD, None,
                Some((&mut value as *mut u32).cast()), Some(&mut len as *mut u32))
        };
        (read == ERROR_SUCCESS).then_some(value)
    }

    /// A string value (a `REG_EXPAND_SZ` expanded), or `None` when absent
    /// or of another type; `""` names the key's default value.
    pub(crate) fn string(&self, name: &str) -> Option<String> {
        let name = wide(name);
        let mut buf = vec![0u16; 1024];
        let mut len = (buf.len() * 2) as u32;
        // SAFETY: the buffer holds `len` bytes.
        let read = unsafe {
            RegGetValueW(self.0, PCWSTR::null(), PCWSTR(name.as_ptr()), RRF_RT_REG_SZ, None,
                Some(buf.as_mut_ptr().cast()), Some(&mut len as *mut u32))
        };
        if read != ERROR_SUCCESS { return None; }
        let units = (len as usize / 2).min(buf.len());
        let text = &buf[..units];
        let end = text.iter().position(|&c| c == 0).unwrap_or(text.len());
        Some(String::from_utf16_lossy(&text[..end]))
    }

    /// Any value's type and bytes, as stored (a `REG_EXPAND_SZ` is left
    /// unexpanded), or `None` when absent.
    pub(crate) fn raw(&self, name: &str) -> Option<(u32, Vec<u8>)> {
        let name = wide(name);
        let mut len = 0u32;
        // SAFETY: a size query first, then a read into a buffer of that size.
        unsafe {
            let flags = RRF_RT_ANY | windows::Win32::System::Registry::RRF_NOEXPAND;
            if RegGetValueW(self.0, PCWSTR::null(), PCWSTR(name.as_ptr()), flags, None, None, Some(&mut len as *mut u32))
                != ERROR_SUCCESS {
                return None;
            }
            let mut buf = vec![0u8; len as usize];
            let mut kind = REG_VALUE_TYPE::default();
            let read = RegGetValueW(self.0, PCWSTR::null(), PCWSTR(name.as_ptr()), flags, Some(&mut kind as *mut REG_VALUE_TYPE),
                Some(buf.as_mut_ptr().cast()), Some(&mut len as *mut u32));
            if read != ERROR_SUCCESS { return None; }
            buf.truncate(len as usize);
            Some((kind.0, buf))
        }
    }

    /// The names of the key's subkeys.
    pub(crate) fn subkeys(&self) -> Vec<String> {
        let mut names = Vec::new();
        for index in 0.. {
            let mut buf = [0u16; 256];
            let mut len = buf.len() as u32;
            // SAFETY: the buffer holds `len` characters.
            let read = unsafe {
                RegEnumKeyExW(self.0, index, Some(PWSTR(buf.as_mut_ptr())), &mut len, None, None, None, None)
            };
            if read != ERROR_SUCCESS { break; }
            names.push(String::from_utf16_lossy(&buf[..len as usize]));
        }
        names
    }

    /// The names of the key's values.
    pub(crate) fn value_names(&self) -> Vec<String> {
        let mut names = Vec::new();
        for index in 0.. {
            let mut buf = [0u16; 1024];
            let mut len = buf.len() as u32;
            // SAFETY: the buffer holds `len` characters; no data is read.
            let read = unsafe {
                RegEnumValueW(self.0, index, Some(PWSTR(buf.as_mut_ptr())), &mut len, None, None, None, None)
            };
            if read != ERROR_SUCCESS { break; }
            names.push(String::from_utf16_lossy(&buf[..len as usize]));
        }
        names
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: the key is ours and closed only here.
        unsafe { let _ = RegCloseKey(self.0); }
    }
}
