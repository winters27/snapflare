//! Real glass: the system's acrylic blur under a window (Windows 11 22H2 and later, with
//! Windows' transparency effects on), and the one pass that hands DWM a frame's alpha.
//!
//! softbuffer shows a frame by copying its 32-bit words to the window; in a window winit made
//! transparent (DWM blur-behind) DWM reads each word's top byte as premultiplied alpha, and the
//! transient system backdrop puts acrylic under it (Verified 2026-11-26, spikes 1 to 3: a
//! uniform 0.90 frame over colour stripes reads as the blurred stripes through smoked glass;
//! extending the frame instead also works but draws Windows' own caption buttons over the top
//! right). So a window is drawn as always, opaque `0x00RRGGBB`, and [`present`] lays the frame
//! at its glass opacity over the acrylic, brighter pixels more opaque (PLAN F4): the glass and
//! its graphite steps stay equally see-through, as Flashrail's steps are, while text, icons
//! and white controls take no colour from the desktop.
//!
//! For chrome over a frozen capture there is no window behind to blur: [`blur`] blurs the
//! capture's own pixels under it instead (PLAN D3).

use std::sync::atomic::{AtomicU8, Ordering};

/// Whether this Windows has system backdrops (build 22621 and later): 0 unread, 1 yes, 2 no.
static BACKDROPS: AtomicU8 = AtomicU8::new(0);

/// Whether this build of Windows can draw a system backdrop, read once.
fn has_backdrops() -> bool {
    #[cfg(windows)]
    {
        match BACKDROPS.load(Ordering::Relaxed) {
            1 => true,
            2 => false,
            _ => {
                let yes = crate::recording_indicator::windows_build_number() >= 22621;
                BACKDROPS.store(if yes { 1 } else { 2 }, Ordering::Relaxed);
                yes
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = &BACKDROPS;
        false
    }
}

/// Whether Windows draws acrylic behind a window right now: a build with system backdrops and
/// transparency effects on. Read at each present (one registry DWORD), so switching
/// transparency effects off (Energy Saver does) turns the glass opaque on the next frame
/// rather than leaving the desktop sharp behind it.
pub fn translucency_available() -> bool {
    #[cfg(windows)]
    { has_backdrops() && transparency_effects_on() }
    #[cfg(not(windows))]
    { has_backdrops() }
}

/// `HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize\EnableTransparency`:
/// on unless it says 0.
#[cfg(windows)]
fn transparency_effects_on() -> bool {
    use windows::core::w;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
    let mut value: u32 = 1;
    let mut size = std::mem::size_of::<u32>() as u32;
    // SAFETY: `value` and `size` outlive the call, and `size` is `value`'s.
    let read = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
                     w!("EnableTransparency"), RRF_RT_REG_DWORD, None, Some((&mut value as *mut u32).cast()), Some(&mut size))
    };
    read.is_err() || value != 0
}

/// `attrs` for a glass window: transparent (so DWM reads the frame's alpha) when Windows can
/// draw acrylic now, and made invisible: the opener cloaks it, shows it, draws its first frame
/// and uncloaks it, so the bare acrylic never shows. Returns whether it asked for glass; a
/// window made opaque presents opaque all along.
pub fn attrs(attrs: winit::window::WindowAttributes) -> (winit::window::WindowAttributes, bool) {
    let glass = translucency_available();
    (attrs.with_transparent(glass).with_visible(false), glass)
}

/// What Windows lays under a glass window's frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backdrop {
    /// The transient system backdrop (DWM's acrylic): a wide, smooth blur that evens out much
    /// of the desktop's brightness (at 0.90 the glass read nearly the same over white and black;
    /// at 0.82, 16 levels apart), and goes flat while the window is not active, as Windows'
    /// own acrylic does.
    System,
    /// The desktop blurred, and nothing more (the accent policy's blur-behind): a tighter blur
    /// whose brightness comes through whole (30 levels apart over white and black at 0.86) and
    /// stays while the window is not active. Measured live 2026-11-28; the window glass's
    /// backdrop.
    Blur,
}

/// Put a window made by [`attrs`] on glass: a dark-mode frame and the transient (acrylic)
/// backdrop under it. Once, at open.
pub fn apply(window: &winit::window::Window) { apply_backdrop(window, Backdrop::System); }

/// Put a larger window (Settings, Welcome, a dialog) made by [`attrs`] on the window glass's
/// backdrop ([`super::spectral::snap::WINDOW_BACKDROP`]), when `glass` (what [`attrs`]
/// returned). Once, at open. Whether it is on glass now: a window made opaque, or one Windows
/// would leave on a bare transparent frame (the blur function missing), presents opaque.
pub fn apply_window(window: &winit::window::Window, glass: bool) -> bool {
    glass && apply_backdrop(window, super::spectral::snap::WINDOW_BACKDROP)
}

/// Put a window made by [`attrs`] on glass over `backdrop`, with a dark-mode frame. Once, at
/// open. Whether the backdrop was laid (the system one always is where [`attrs`] asked for
/// glass; the blur only where Windows has its function and took it).
#[cfg(windows)]
pub fn apply_backdrop(window: &winit::window::Window, backdrop: Backdrop) -> bool {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMSBT_NONE, DWMSBT_TRANSIENTWINDOW, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE,
    };
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let Ok(handle) = window.window_handle() else { return false };
    let RawWindowHandle::Win32(h) = handle.as_raw() else { return false };
    let hwnd = HWND(h.hwnd.get() as *mut core::ffi::c_void);
    let dark: u32 = 1;
    let kind = if backdrop == Backdrop::System { DWMSBT_TRANSIENTWINDOW } else { DWMSBT_NONE };
    // SAFETY: each pointer is to a local that outlives its call, with its own size.
    unsafe {
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, std::ptr::from_ref(&dark).cast(), 4);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, std::ptr::from_ref(&kind).cast(),
                                      std::mem::size_of_val(&kind) as u32);
    }
    backdrop == Backdrop::System || accent_blur(hwnd)
}

#[cfg(not(windows))]
pub fn apply_backdrop(_window: &winit::window::Window, _backdrop: Backdrop) -> bool { false }

/// The accent policy's blur-behind under `hwnd`: user32's `SetWindowCompositionAttribute`, which
/// Windows has kept since Windows 10 but never put in a header, so it is looked up by name.
/// Whether Windows took it: one without it would leave the window on the bare transparent
/// frame, the desktop sharp behind the glass.
#[cfg(windows)]
fn accent_blur(hwnd: windows::Win32::Foundation::HWND) -> bool {
    use windows::core::{s, w};
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};

    #[repr(C)]
    struct AccentPolicy { state: u32, flags: u32, gradient: u32, animation: u32 }
    #[repr(C)]
    struct Data { attribute: u32, data: *mut core::ffi::c_void, size: usize }
    type SetAttribute = unsafe extern "system" fn(windows::Win32::Foundation::HWND, *mut Data) -> i32;
    /// `ACCENT_ENABLE_BLURBEHIND`, and `WCA_ACCENT_POLICY`.
    const BLUR_BEHIND: u32 = 3;
    const ACCENT_POLICY: u32 = 19;

    // SAFETY: user32 is loaded in every GUI process; the symbol, if found, has the signature
    // above (it has been stable since Windows 10 1507), and both structs outlive the call.
    unsafe {
        let Ok(user32) = GetModuleHandleW(w!("user32.dll")) else { return false };
        let Some(f) = GetProcAddress(user32, s!("SetWindowCompositionAttribute")) else { return false };
        let set: SetAttribute = std::mem::transmute(f);
        let mut policy = AccentPolicy { state: BLUR_BEHIND, flags: 0, gradient: 0, animation: 0 };
        let mut data = Data { attribute: ACCENT_POLICY, data: std::ptr::from_mut(&mut policy).cast(), size: std::mem::size_of::<AccentPolicy>() };
        set(hwnd, &mut data) != 0
    }
}

/// A pixel's alpha at the glass's `a` (0 to 255): the glass and its dark steps at `a`, brighter
/// pixels (words, icons, white controls) rising to opaque by the secondary words' grey, so only
/// the glass carries the desktop and no word takes its colour.
#[inline]
fn alpha_of(c: u32, a: u32) -> u32 {
    let m = ((c >> 16) & 0xFF).max((c >> 8) & 0xFF).max(c & 0xFF);
    let t = m.saturating_sub(0x40).min(0x50);
    a + ((255 - a) * t + 0x28) / 0x50
}

/// A control's face that presents fully opaque (Tertiary, smooth and neutral: it never takes
/// the desktop's colour): its rectangle (`x`, `y`, width, height) and corner radius, so only
/// the face as drawn is marked, never the glass in its corners.
pub type Opaque = (i32, i32, i32, i32, f32);

/// Mark the pixels of `buf` (`width` words a row) inside each rounded face of `faces` as at
/// least `alpha` (0 to 255) opaque: their top byte raised to it (the frame's top byte is 0
/// wherever it was drawn).
fn mark(buf: &mut [u32], width: usize, faces: &[Opaque], alpha: u32) {
    if width == 0 { return; }
    let h = (buf.len() / width) as i32;
    for &(x, y, w, hh, r) in faces {
        let r = r.min(w as f32 / 2.0).min(hh as f32 / 2.0).max(0.0);
        let (fx0, fy0, fx1, fy1) = (x as f32, y as f32, (x + w) as f32, (y + hh) as f32);
        for row in y.max(0)..(y + hh).min(h) {
            let start = row as usize * width;
            for col in x.max(0)..(x + w).min(width as i32) {
                // The pixel's middle inside the rounded face.
                let (px, py) = (col as f32 + 0.5, row as f32 + 0.5);
                let (cx, cy) = (px.clamp(fx0 + r, fx1 - r), py.clamp(fy0 + r, fy1 - r));
                if (px - cx).powi(2) + (py - cy).powi(2) <= r * r {
                    let p = &mut buf[start + col as usize];
                    if *p >> 24 < alpha { *p = (*p & 0x00FF_FFFF) | alpha << 24; }
                }
            }
        }
    }
}

/// The faces a frame presents denser than its glass: `opaque` ones whole (a control's face),
/// and `dense` ones at [`super::spectral::snap::GROUP_OPACITY`] (a Settings group: denser
/// smoked glass that still lets a little of the desktop through).
#[derive(Clone, Copy, Default)]
pub struct Faces<'a> {
    pub opaque: &'a [Opaque],
    pub dense: &'a [Opaque],
}

impl<'a> Faces<'a> {
    /// Only opaque faces.
    pub fn opaque(opaque: &'a [Opaque]) -> Faces<'a> { Faces { opaque, dense: &[] } }
}

/// The frame `buf` (`0x00RRGGBB`, drawn opaque, `width` words a row) as DWM takes it:
/// premultiplied at `opacity` (brighter pixels and the `faces` denser) when `glass` is on and
/// Windows draws acrylic now, else opaque. The last step before softbuffer's `present`; the
/// next frame is drawn over all of it again.
pub fn present(buf: &mut [u32], width: usize, opacity: f32, glass: bool, faces: Faces) {
    present_at(buf, width, opacity, glass, faces, 1.0);
}

/// [`present`] for a frame drawn at `scale`: `faces` are logical, laid on the device frame's
/// blocks.
pub fn present_at(buf: &mut [u32], width: usize, opacity: f32, glass: bool, faces: Faces, scale: f32) {
    if !glass || opacity >= 1.0 || !translucency_available() {
        for p in buf.iter_mut() { *p |= 0xFF00_0000; }
        return;
    }
    let device = |list: &[Opaque]| -> Vec<Opaque> {
        list.iter().map(|&(x, y, w, h, r)| {
            let d = snapflare_core::dpi::to_device_box((x, y, w, h), scale);
            (d.0, d.1, d.2, d.3, r * scale)
        }).collect()
    };
    let (dense_faces, opaque_faces) = (device(faces.dense), device(faces.opaque));
    // Mark the faces first (the dense ones, then the opaque over them), so the pass below
    // leaves the opaque whole and lays the dense at least at their opacity.
    let dense = (super::spectral::snap::GROUP_OPACITY.clamp(0.0, 1.0) * 255.0).round() as u32;
    mark(buf, width, &dense_faces, dense.min(0xFE));
    mark(buf, width, &opaque_faces, 0xFF);
    premultiply(buf, opacity);
}

/// Every pixel premultiplied at the glass's opacity (brighter ones more opaque, a marked one at
/// least at its mark), except those marked opaque (top byte 0xFF), which stay as they are.
fn premultiply(buf: &mut [u32], opacity: f32) {
    let a = (opacity.clamp(0.0, 1.0) * 255.0).round() as u32;
    for p in buf.iter_mut() {
        if *p >> 24 == 0xFF { continue; }
        let c = *p & 0x00FF_FFFF;
        let k = alpha_of(c, a).max(*p >> 24);
        let ch = |s: u32| ((((c >> s) & 0xFF) * k + 127) / 255) << s;
        *p = (k << 24) | ch(16) | ch(8) | ch(0);
    }
}

/// For previews and tests: `buf` as DWM would show it at `opacity` over a flat backdrop of
/// `sheet` (the acrylic reads about `0x363636` over a black desktop, `0x929292` over white).
#[cfg(test)]
pub(crate) fn preview_over(buf: &mut [u32], opacity: f32, sheet: u32) {
    preview_faces(buf, 1, opacity, sheet, Faces::default());
}

/// [`preview_faces`] for a frame drawn at `scale` (its faces logical).
#[cfg(test)]
pub(crate) fn preview_faces_at(buf: &mut [u32], width: usize, opacity: f32, sheet: u32, faces: Faces, scale: f32) {
    let device = |list: &[Opaque]| -> Vec<Opaque> {
        list.iter().map(|&(x, y, w, h, r)| { let d = snapflare_core::dpi::to_device_box((x, y, w, h), scale); (d.0, d.1, d.2, d.3, r * scale) }).collect()
    };
    let (dense, opaque) = (device(faces.dense), device(faces.opaque));
    preview_faces(buf, width, opacity, sheet, Faces { opaque: &opaque, dense: &dense });
}

/// [`preview_over`] with `faces` presented denser, as [`present`] lays them (`width` words a row).
#[cfg(test)]
pub(crate) fn preview_faces(buf: &mut [u32], width: usize, opacity: f32, sheet: u32, faces: Faces) {
    let dense = (super::spectral::snap::GROUP_OPACITY.clamp(0.0, 1.0) * 255.0).round() as u32;
    mark(buf, width, faces.dense, dense.min(0xFE));
    mark(buf, width, faces.opaque, 0xFF);
    premultiply(buf, opacity);
    for p in buf.iter_mut() {
        let (c, k) = (*p, *p >> 24);
        let ch = |s: u32| ((((c >> s) & 0xFF) + (((sheet >> s) & 0xFF) * (255 - k) + 127) / 255).min(255)) << s;
        *p = ch(16) | ch(8) | ch(0);
    }
}

/// Floating smoked glass (Secondary: the editor's panels, Settings' open list) laid into `out`
/// over `r`: through `face` (an `r`-sized sprite whose alpha is the panel's shape), what lies
/// under it in the frame blurred by `sigma` when `blur`, `chroma` of its colour kept (1 for
/// all of it; its brightness always comes through whole), with `tint` laid over that at
/// `strength`; solid `tint` without the blur. Over a pixel the frame cuts away (a keyed frame)
/// it is binary, as [`super::paint::blit`] keeps it: half covered or more takes the glass whole.
/// Every write goes through `out`, so a keyed frame keeps its rule.
#[allow(clippy::too_many_arguments)]
pub fn smoke(out: &mut dyn snapflare_core::pixels::PixelWriter, r: (i32, i32, i32, i32), face: &super::paint::Sprite,
             tint: u32, strength: f32, sigma: f32, blur: bool, chroma: f32) {
    // Through a scaled frame: `r` is logical and `face` made at the frame's scale; the glass
    // is laid on the device frame, blurring it as far in device pixels.
    if face.k != out.scale() { out.mismatch(); }
    let drawn = snapflare_core::pixels::on_device(out, |dev, s, o| {
        let at = (o.0 + snapflare_core::dpi::to_device(r.0 as f32, s), o.1 + snapflare_core::dpi::to_device(r.1 as f32, s));
        smoke_px(dev, (at.0, at.1, face.w as i32, face.h as i32), face, tint, strength, sigma * s, blur, chroma);
    });
    if drawn.is_none() { smoke_px(out, r, face, tint, strength, sigma, blur, chroma); }
}

#[allow(clippy::too_many_arguments)]
fn smoke_px(out: &mut dyn snapflare_core::pixels::PixelWriter, r: (i32, i32, i32, i32), face: &super::paint::Sprite,
            tint: u32, strength: f32, sigma: f32, blur: bool, chroma: f32) {
    use snapflare_core::pixels::mix;
    let (w, h) = (face.w as i32, face.h as i32);
    if w <= 0 || h <= 0 { return; }
    let live = blur && out.cut_out().is_none();
    let mut behind = if live { blur_frame(out, (r.0, r.1, w, h), sigma) } else { Vec::new() };
    if chroma < 1.0 {
        // Toward its own grey (Rec. 709 weights), keeping `chroma` of the colour.
        let keep = (chroma.clamp(0.0, 1.0) * 255.0).round() as u32;
        for p in &mut behind {
            let (r8, g8, b8) = ((*p >> 16) & 0xFF, (*p >> 8) & 0xFF, *p & 0xFF);
            let grey = (r8 * 54 + g8 * 183 + b8 * 18 + 127) / 255;
            *p = mix(grey * 0x01_01_01, *p, keep);
        }
    }
    let k = (strength.clamp(0.0, 1.0) * 255.0).round() as u32;
    let (fw, fh) = out.size();
    let cut = out.cut_out();
    for y in 0..h {
        let ty = r.1 + y;
        if ty < 0 || ty >= fh { continue; }
        for x in 0..w {
            let tx = r.0 + x;
            let i = (y * w + x) as usize;
            let a = face.at(i)[3];
            if tx < 0 || tx >= fw || a <= 0.002 { continue; }
            let c = if live { mix(behind[i], tint, k) } else { tint };
            let under = out.read(tx, ty);
            let v = if cut == Some(under) {
                if a < 0.5 { continue; }
                c
            } else if a >= 0.998 { c } else { mix(under, c, (a * 255.0).round() as u32) };
            out.put(tx, ty, v);
        }
    }
}

/// How much the overlay's glass reduces what it blurs: 4 x 4 frame pixels a sample.
pub const BLUR_STEP: i32 = 4;

/// What lies under `rect` in `out`, blurred by about `sigma` device pixels, as a `rect`-sized
/// picture: the frame is averaged in [`BLUR_STEP`]-square cells on a grid tied to the frame
/// (so a panel that moves does not shimmer), the cells blurred, and scaled back up
/// bilinearly. Reads `out` only.
pub fn blur_frame(out: &dyn snapflare_core::pixels::PixelWriter, rect: (i32, i32, i32, i32), sigma: f32) -> Vec<u32> {
    let (fw, fh) = out.size();
    let (rw, rh) = (rect.2.max(0), rect.3.max(0));
    if rw == 0 || rh == 0 || fw == 0 || fh == 0 { return Vec::new(); }
    let s = BLUR_STEP;
    let small_sigma = (sigma / s as f32).max(0.5);
    let r = ((small_sigma * small_sigma * 4.0 + 1.0).sqrt() * 0.5).round().max(1.0) as i32;
    // The cells under the rect, plus the blur's reach and one for the bilinear step.
    let margin = 3 * r + 1;
    let (cx0, cy0) = (rect.0.div_euclid(s) - margin, rect.1.div_euclid(s) - margin);
    let (cx1, cy1) = ((rect.0 + rw - 1).div_euclid(s) + margin + 1, (rect.1 + rh - 1).div_euclid(s) + margin + 1);
    let (cw, ch) = ((cx1 - cx0) as usize, (cy1 - cy0) as usize);
    let mut planes = [vec![0f32; cw * ch], vec![0f32; cw * ch], vec![0f32; cw * ch]];
    for cy in 0..ch {
        for cx in 0..cw {
            let (x0, y0) = ((cx0 + cx as i32) * s, (cy0 + cy as i32) * s);
            let mut sum = [0u32; 3];
            for y in 0..s { for x in 0..s {
                let c = out.read((x0 + x).clamp(0, fw - 1), (y0 + y).clamp(0, fh - 1));
                sum[0] += (c >> 16) & 0xFF; sum[1] += (c >> 8) & 0xFF; sum[2] += c & 0xFF;
            } }
            let n = (s * s) as f32;
            for k in 0..3 { planes[k][cy * cw + cx] = sum[k] as f32 / n; }
        }
    }
    let mut line = Vec::new();
    for plane in planes.iter_mut() {
        for _ in 0..3 {
            box_pass(plane, cw, ch, r, true, &mut line);
            box_pass(plane, cw, ch, r, false, &mut line);
        }
    }
    let mut picture = vec![0u32; (rw * rh) as usize];
    for y in 0..rh {
        // The cell grid's coordinates of this pixel's middle (cell middles sit at s/2).
        let gy = ((rect.1 + y) as f32 + 0.5) / s as f32 - 0.5 - cy0 as f32;
        let (y0, ty) = (gy.floor().max(0.0) as usize, gy - gy.floor());
        let y1 = (y0 + 1).min(ch - 1);
        for x in 0..rw {
            let gx = ((rect.0 + x) as f32 + 0.5) / s as f32 - 0.5 - cx0 as f32;
            let (x0, tx) = (gx.floor().max(0.0) as usize, gx - gx.floor());
            let x1 = (x0 + 1).min(cw - 1);
            let at = |p: &Vec<f32>| {
                let top = p[y0 * cw + x0] * (1.0 - tx) + p[y0 * cw + x1] * tx;
                let bottom = p[y1 * cw + x0] * (1.0 - tx) + p[y1 * cw + x1] * tx;
                (top * (1.0 - ty) + bottom * ty).round().clamp(0.0, 255.0) as u32
            };
            picture[(y * rw + x) as usize] = at(&planes[0]) << 16 | at(&planes[1]) << 8 | at(&planes[2]);
        }
    }
    picture
}

/// One running-sum box pass of half-width `r` along rows or columns, edges clamped.
fn box_pass(p: &mut [f32], w: usize, h: usize, r: i32, horizontal: bool, line: &mut Vec<f32>) {
    let (n, lines) = if horizontal { (w, h) } else { (h, w) };
    let at = |l: usize, i: usize| if horizontal { l * w + i } else { i * w + l };
    let k = (2 * r + 1) as f32;
    for l in 0..lines {
        line.clear();
        line.extend((0..n).map(|i| p[at(l, i)]));
        let get = |i: i32| line[i.clamp(0, n as i32 - 1) as usize];
        let mut sum: f32 = (-r..=r).map(get).sum();
        for i in 0..n as i32 {
            p[at(l, i as usize)] = sum / k;
            sum += get(i + r + 1) - get(i - r);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The glass and its dark steps lie at the glass's opacity, premultiplied; white text and
    /// controls are opaque (no colour from the desktop); a frame without glass is opaque and
    /// its colours untouched.
    #[test]
    fn present_lays_the_glass_at_its_opacity_and_keeps_bright_ink_opaque() {
        let frame = [0x00F2F2F4u32, 0x000E0E10, 0x00191C19, 0x00000000, 0x00808080];
        let mut live = frame;
        premultiply(&mut live, 0.90);
        // 0.90 of 255 rounds to alpha 230 (0xE6); each channel scaled by it, rounded.
        assert_eq!(&live[..4], &[0xFFF2F2F4, 0xE60D0D0E, 0xE6171917, 0xE6000000]);
        // Between them: a mid grey is part way, and never less opaque than the glass.
        let a = live[4] >> 24;
        assert!(a > 0xE6 && a < 0xFF, "{a:#x}");
        let mut off = frame;
        present(&mut off, 5, 0.90, false, Faces::default());
        assert_eq!(off, frame.map(|c| c | 0xFF00_0000));
        // The secondary words' grey is opaque, so it never takes the desktop's colour.
        let mut words = [crate::look::spectral::TEXT_2];
        premultiply(&mut words, 0.90);
        assert_eq!(words[0] >> 24, 0xFF);
    }

    /// A control's face presents fully opaque with its own colour, the glass beside it at the
    /// glass's opacity.
    #[test]
    fn an_opaque_face_stays_whole_and_its_corners_stay_glass() {
        let (w, h) = (40usize, 24usize);
        let mut buf = vec![0x000E0E10u32; w * h];
        for y in 2..22 { for x in 2..38 { buf[y * w + x] = 0x00242427; } }
        // A switch-like pill: 36 x 20 at (2, 2), radius 10.
        mark(&mut buf, w, &[(2, 2, 36, 20, 10.0)], 0xFF);
        premultiply(&mut buf, 0.90);
        assert_eq!(buf[12 * w + 20], 0xFF242427, "the face's middle");
        assert_eq!(buf[12 * w + 2], 0xFF242427, "its round end's middle");
        assert_eq!(buf[2 * w + 2] >> 24, 0xE6, "the corner outside the pill stays glass");
        assert_eq!(buf[0] >> 24, 0xE6, "the glass around it");
    }

    /// A dense face (a Settings group) presents at its own opacity, above the glass's and under
    /// opaque, its colour premultiplied at it; bright words on it still go opaque.
    #[test]
    fn a_dense_face_lies_between_the_glass_and_opaque() {
        let (w, h) = (20usize, 10usize);
        let mut buf = vec![0x000E0E10u32; w * h];
        buf[5 * w + 10] = crate::look::spectral::TEXT;
        mark(&mut buf, w, &[(4, 2, 12, 6, 2.0)], 0xF0);
        premultiply(&mut buf, 0.82);
        let glass = (0.82f32 * 255.0).round() as u32;
        assert_eq!(buf[0] >> 24, glass, "the glass around it");
        assert_eq!(buf[4 * w + 8] >> 24, 0xF0, "the face");
        assert_eq!(buf[4 * w + 8] & 0xFF, (0x10 * 0xF0 + 127) / 255, "premultiplied at its opacity");
        assert_eq!(buf[5 * w + 10] >> 24, 0xFF, "words on it");
    }

    /// The frame blur keeps a flat field exactly flat (so glass over it is exactly the tint
    /// over that field), softens a hard edge into a gradual one with no step, and reads the same
    /// whether the panel sits on the cell grid or off it (no shimmer as it moves).
    #[test]
    fn the_frame_blur_is_flat_on_flat_soft_on_an_edge_and_still_as_it_moves() {
        let (w, h) = (256usize, 128usize);
        let mut flat = vec![0x00405060u32; w * h];
        let f = snapflare_core::pixels::Pixels::new(&mut flat, w, h);
        assert!(blur_frame(&f, (40, 30, 90, 50), 12.0).iter().all(|&c| c == 0x00405060));
        let mut edge: Vec<u32> = (0..w * h).map(|i| if i % w < 128 { 0x00FFFFFF } else { 0 }).collect();
        let e = snapflare_core::pixels::Pixels::new(&mut edge, w, h);
        let out = blur_frame(&e, (64, 40, 128, 20), 12.0);
        let row: Vec<i32> = (0..128).map(|x| (out[10 * 128 + x] & 0xFF) as i32).collect();
        assert!(row[0] > 200 && row[127] < 55, "{} {}", row[0], row[127]);
        assert!(row.windows(2).all(|p| p[1] <= p[0] && p[0] - p[1] <= 12), "a step in the blur: {row:?}");
        // The same frame pixel blurs to the same colour from two panels a few pixels apart.
        let a = blur_frame(&e, (100, 40, 40, 10), 12.0);
        let b = blur_frame(&e, (103, 41, 40, 10), 12.0);
        for (x, y) in [(110, 45), (120, 48), (135, 46)] {
            assert_eq!(a[((y - 40) * 40 + x - 100) as usize], b[((y - 41) * 40 + x - 103) as usize], "({x}, {y})");
        }
    }
}
