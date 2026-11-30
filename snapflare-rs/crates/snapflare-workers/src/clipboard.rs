//! Putting things on the system clipboard, and handing back a replaced
//! picture's memory.
//!
//! Both writes go through `arboard`, which already talks to each OS in its
//! own terms (OLE on Windows, X11 and Wayland selections on Linux, the
//! pasteboard on macOS).
//!
//! One Windows quirk needs handling here: a picture put on the clipboard is
//! kept in this process's memory, and when another program later replaces
//! the clipboard, Windows frees it only the next time this process touches
//! the clipboard (`snapflare_platform::clipboard` says when that is owed).
//! [`release`] touches it.

use std::borrow::Cow;

use image::{ImageBuffer, Rgba};
use snapflare_platform::clipboard as watch;
use snapflare_platform::{Error, Result};

/// Turn any `arboard` failure into the crate's clipboard error.
fn clipboard_err(e: arboard::Error) -> Error {
    Error::Clipboard(e.to_string())
}

/// A fresh handle to the clipboard. Opening one is cheap and some platforms
/// prefer short-lived handles, so it is never cached.
fn open() -> Result<arboard::Clipboard> {
    arboard::Clipboard::new().map_err(clipboard_err)
}

/// Place an RGBA bitmap on the clipboard as an image.
///
/// The pixel buffer is lent to `arboard` rather than copied; it does any
/// encoding the target platform wants on its side.
pub fn copy_image_png(bitmap: &ImageBuffer<Rgba<u8>, Vec<u8>>) -> Result<()> {
    let (w, h) = bitmap.dimensions();
    let image = arboard::ImageData { width: w as usize, height: h as usize, bytes: Cow::Borrowed(bitmap.as_raw()) };
    open()?.set_image(image).map_err(clipboard_err)?;
    watch::picture_put();
    Ok(())
}

/// Place plain text on the clipboard.
pub fn copy_text(text: &str) -> Result<()> {
    open()?.set_text(text.to_owned()).map_err(clipboard_err)?;
    // Putting anything there freed our last picture already.
    watch::other_put();
    Ok(())
}

/// Once something else has replaced a picture this process put on the
/// clipboard, open and close the clipboard once so Windows frees the
/// picture's memory here. The picture is forgotten only once the clipboard
/// opened, and only if no newer one of ours went there meanwhile; a failed
/// open (another app holds it) leaves the release owed for the next look.
pub fn release() {
    let Some(seen) = watch::release_owed() else { return };
    if touch() { watch::released(seen); }
}

/// Open and close the clipboard, changing nothing: Windows frees what it
/// was keeping here for a replaced clipboard. False when it would not open.
#[cfg(target_os = "windows")]
fn touch() -> bool {
    use windows::Win32::System::DataExchange::{CloseClipboard, OpenClipboard};
    unsafe {
        let opened = OpenClipboard(None).is_ok();
        if opened { let _ = CloseClipboard(); }
        opened
    }
}

#[cfg(not(target_os = "windows"))]
fn touch() -> bool { true }
