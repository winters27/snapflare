//! The cards and monitors as DXGI describes them, read where a recording
//! maps its capture (on its session's thread, never at a Settings open):
//! each card's vendor, device, subsystem and revision, and each monitor's
//! output index, place on the desktop, rotation and colour space.
//!
//! The order is `EnumAdapters1`'s and `EnumOutputs`', the same FFmpeg's
//! `d3d11va=dda:<n>` and `ddagrab`'s `output_idx` count; a per-app GPU
//! preference could still order FFmpeg's cards differently, which the
//! session's identity check catches.

use snapflare_core::log;
use snapflare_core::record::capture::{Adapter, DisplayMap, Output, Rect, Rotation};
use windows::core::Interface;
use windows::Win32::Graphics::Dxgi::Common::DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, IDXGIOutput, IDXGIOutput6};

/// The desktop's cards and monitors; empty when DXGI can't be read, which
/// records with gdigrab.
pub(crate) fn read() -> DisplayMap {
    match read_dxgi() {
        Ok(map) => map,
        Err(e) => {
            log!("snapflare: the monitors couldn't be read for the capture: {e}");
            DisplayMap::default()
        }
    }
}

fn read_dxgi() -> windows::core::Result<DisplayMap> {
    // SAFETY: COM calls on interfaces this function holds; each answer is
    // copied out before the interface is let go.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
        let mut map = DisplayMap::default();
        // Both lists end at DXGI_ERROR_NOT_FOUND.
        let mut a = 0;
        while let Ok(adapter) = factory.EnumAdapters1(a) {
            let desc = adapter.GetDesc1()?;
            map.adapters.push(Adapter { vendor: desc.VendorId, device: desc.DeviceId, subsys: desc.SubSysId,
                                        revision: desc.Revision });
            let mut o = 0;
            while let Ok(output) = adapter.EnumOutputs(o) {
                if let Some(found) = describe(&output, a, o) { map.outputs.push(found); }
                o += 1;
            }
            a += 1;
        }
        Ok(map)
    }
}

/// One output on the desktop, its colour space from `IDXGIOutput6` where
/// the system has it (Windows 10 1703 and later); an output not on the
/// desktop is left out, its index still counted.
///
/// # Safety
/// `output` is a live interface.
unsafe fn describe(output: &IDXGIOutput, adapter: u32, index: u32) -> Option<Output> {
    let (name, rect, attached, rotation, hdr) = match output.cast::<IDXGIOutput6>().and_then(|o6| o6.GetDesc1()) {
        Ok(d) => (d.DeviceName, d.DesktopCoordinates, d.AttachedToDesktop.as_bool(), d.Rotation.0,
                  d.ColorSpace == DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020),
        Err(_) => {
            let d = output.GetDesc().ok()?;
            (d.DeviceName, d.DesktopCoordinates, d.AttachedToDesktop.as_bool(), d.Rotation.0, false)
        }
    };
    if !attached { return None; }
    let end = name.iter().position(|&c| c == 0).unwrap_or(name.len());
    Some(Output {
        adapter, index, device: String::from_utf16_lossy(&name[..end]), rotation: Rotation::from_dxgi(rotation), hdr,
        desktop: Rect { left: rect.left, top: rect.top, width: rect.right.abs_diff(rect.left),
                        height: rect.bottom.abs_diff(rect.top) },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Opt-in: this PC's map, printed (the probe's record of each monitor's
    /// rotation and colour space).
    #[test]
    #[ignore = "reads this PC's displays"]
    fn this_pcs_displays_are_mapped() {
        let map = read();
        println!("{map:#?}");
        assert!(!map.outputs.is_empty());
    }
}
