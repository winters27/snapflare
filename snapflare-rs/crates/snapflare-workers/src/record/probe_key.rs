//! What the encoder probe's key reads of this machine before any probe,
//! from the registry, loading no module (4.4): every display adapter's
//! `MatchingDeviceId`, `DriverVersion` and `DriverDate`; every H.264
//! encoder MFT Windows lists (its CLSID, name, flags and its DLL's path,
//! size and modified time, which a driver install changes); and the
//! `HardwareMFT` switches. And the size class: the largest monitor, or the
//! whole desktop for All monitors.

use std::path::PathBuf;

use snapflare_core::settings::RecordArea;
use windows::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

use crate::state::reg::Key;

/// The display adapter class's key; each four-digit subkey is an adapter.
const DISPLAY: &str = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
/// The video encoder category's MFTs, each a CLSID subkey with no braces.
const ENCODERS: &str = r"SOFTWARE\Classes\MediaFoundation\Transforms\Categories\f79eac7d-e545-4387-bdee-d647d7bde42a";
const TRANSFORMS: &str = r"SOFTWARE\Classes\MediaFoundation\Transforms";
const HARDWARE_MFT: &str = r"SOFTWARE\Microsoft\Windows Media Foundation\HardwareMFT";
/// `MFVideoFormat_H264` as `OutputTypes` stores it (a GUID's bytes).
const H264: [u8; 16] = [0x48, 0x32, 0x36, 0x34, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71];

/// The machine's graphics side as the key holds it, and the adapters'
/// vendors (the candidates follow them).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Hardware {
    pub text: String,
    pub vendors: Vec<u32>,
}

/// The vendor id in a `MatchingDeviceId` (`pci\ven_10de&dev_2208...`).
fn vendor_of(id: &str) -> Option<u32> {
    let lower = id.to_ascii_lowercase();
    let at = lower.find("ven_")? + 4;
    u32::from_str_radix(lower.get(at..at + 4)?, 16).ok()
}

/// Whether an `OutputTypes` value (major type and subtype GUID pairs)
/// holds the H.264 subtype.
fn outputs_h264(bytes: &[u8]) -> bool { bytes.chunks_exact(16).any(|g| g == H264) }

/// An `InprocServer32` path: a bare file name is in `%SystemRoot%\System32`
/// (the read has expanded `REG_EXPAND_SZ` already).
fn dll_path(value: &str) -> PathBuf {
    let path = PathBuf::from(value.trim().trim_matches('"'));
    if path.components().count() > 1 { return path; }
    let root = std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
    root.join("System32").join(path)
}

/// The registry's adapters, encoders and switches.
pub(crate) fn read() -> Hardware {
    let mut hw = Hardware::default();
    if let Some(class) = Key::open(HKEY_LOCAL_MACHINE, DISPLAY) {
        for sub in class.subkeys().into_iter().filter(|s| s.len() == 4 && s.bytes().all(|b| b.is_ascii_digit())) {
            let Some(adapter) = Key::open(HKEY_LOCAL_MACHINE, &format!(r"{DISPLAY}\{sub}")) else { continue };
            let id = adapter.string("MatchingDeviceId").unwrap_or_default();
            hw.text.push_str(&format!("adapter {id} {} {}\n", adapter.string("DriverVersion").unwrap_or_default(),
                                      adapter.string("DriverDate").unwrap_or_default()));
            if let Some(vendor) = vendor_of(&id) { hw.vendors.push(vendor); }
        }
    }
    for (root, name) in [(HKEY_LOCAL_MACHINE, "HKLM"), (HKEY_CURRENT_USER, "HKCU")] {
        read_encoders(root, name, &mut hw.text);
    }
    if let Some(switches) = Key::open(HKEY_LOCAL_MACHINE, HARDWARE_MFT) {
        for name in switches.value_names() {
            let (kind, bytes) = switches.raw(&name).unwrap_or_default();
            let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
            hw.text.push_str(&format!("hardware-mft {name} {kind} {hex}\n"));
        }
    }
    hw
}

/// The H.264 encoder MFTs registered under `root`.
fn read_encoders(root: HKEY, root_name: &str, text: &mut String) {
    let Some(category) = Key::open(root, ENCODERS) else { return };
    for clsid in category.subkeys() {
        let Some(info) = Key::open(root, &format!(r"{TRANSFORMS}\{clsid}")) else { continue };
        if !info.raw("OutputTypes").is_some_and(|(_, bytes)| outputs_h264(&bytes)) { continue; }
        let dll = Key::open(root, &format!(r"SOFTWARE\Classes\CLSID\{{{clsid}}}\InprocServer32"))
            .and_then(|k| k.string("")).map(|v| dll_path(&v));
        let file = dll.as_ref().and_then(|p| std::fs::metadata(p).ok()).map(|m| {
            let at = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
            format!("{} {at}", m.len())
        });
        text.push_str(&format!("mft {root_name} {} {} {} {} {}\n", clsid.to_ascii_lowercase(),
                               info.string("").unwrap_or_default(), info.dword("MFTFlags").unwrap_or(0),
                               dll.map_or_else(String::new, |p| p.display().to_string()), file.unwrap_or_default()));
    }
}

/// The size class for `area`: the virtual desktop for All monitors, else
/// the largest monitor (by pixels).
pub(crate) fn size_class(area: RecordArea) -> (u32, u32) {
    match area {
        RecordArea::All => crate::record::session_kids::virtual_desktop(),
        RecordArea::Monitor => largest_monitor().unwrap_or_else(crate::record::session_kids::virtual_desktop),
    }
}

/// The largest monitor's size, as Windows places it on the desktop.
fn largest_monitor() -> Option<(u32, u32)> {
    use windows::core::BOOL;
    use windows::Win32::Foundation::{LPARAM, RECT};
    use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO};
    /// A panic stops here, the walk ended: an unwind through `extern
    /// "system"` would abort the process.
    unsafe extern "system" fn each(monitor: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            // SAFETY: `data` is the Vec below, alive for the whole enumeration.
            let sizes = unsafe { &mut *(data.0 as *mut Vec<(u32, u32)>) };
            let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            // SAFETY: `info` is ours, its size set.
            if unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
                let r = info.rcMonitor;
                sizes.push((r.right.abs_diff(r.left), r.bottom.abs_diff(r.top)));
            }
            BOOL(1)
        })).unwrap_or(BOOL(0))
    }
    let mut sizes: Vec<(u32, u32)> = Vec::new();
    // SAFETY: the callback reads only the Vec it is handed.
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut sizes as *mut Vec<(u32, u32)> as isize)) };
    sizes.into_iter().max_by_key(|&(w, h)| u64::from(w) * u64::from(h))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_readers_take_what_the_registry_holds() {
        assert_eq!(vendor_of(r"pci\ven_10de&dev_2208&subsys_38801462"), Some(0x10de));
        assert_eq!(vendor_of(r"PCI\VEN_8086&DEV_A780"), Some(0x8086));
        assert_eq!(vendor_of("root\\basicdisplay"), None);
        // OutputTypes of Brandon's Windows H.264 MFT, and of NVIDIA's HEVC one
        let h264 = hex("7669647300001000800000AA00389B714832363400001000800000AA00389B71");
        let hevc = hex("7669647300001000800000AA00389B714845564300001000800000AA00389B71");
        assert!(outputs_h264(&h264) && !outputs_h264(&hevc));
        assert_eq!(dll_path("mfh264enc.dll").file_name().unwrap(), "mfh264enc.dll");
        assert!(dll_path("mfh264enc.dll").ends_with(r"System32\mfh264enc.dll"));
        assert_eq!(dll_path(r"C:\Windows\System32\x.dll"), PathBuf::from(r"C:\Windows\System32\x.dll"));
    }

    fn hex(text: &str) -> Vec<u8> {
        (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap()).collect()
    }

    /// This machine's key reads an adapter (a server without Media
    /// Foundation lists no encoder MFT, so none is asserted).
    #[test]
    fn this_machine_has_an_adapter() {
        let hw = read();
        assert!(hw.text.lines().any(|l| l.starts_with("adapter ")), "{}", hw.text);
        println!("{}", hw.text);
        let (w, h) = size_class(RecordArea::Monitor);
        assert!(w > 0 && h > 0);
    }
}
