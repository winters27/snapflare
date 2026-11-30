//! Whether a picture of ours on the clipboard has been replaced.
//!
//! A picture put on the clipboard is kept in this process's memory, and
//! when another program later replaces the clipboard, Windows frees it only
//! the next time this process touches the clipboard. A tray app may not do
//! that for hours, so a tall scrolling capture stayed resident long after it
//! was gone from the clipboard (measured 2026-11-20: a 1000 x 9600 picture
//! held 37 MB until then). The loop reads [`release_owed`], which opens
//! nothing, and a `Copy(Release)` job hands the memory back
//! (`snapflare_workers::clipboard::release`).

use std::sync::atomic::{AtomicU32, Ordering};

/// The clipboard's change count right after this process last put a
/// picture there; 0 when there is none of ours to watch.
static OUR_PICTURE: AtomicU32 = AtomicU32::new(0);

/// A picture of ours just went on the clipboard.
pub fn picture_put() { OUR_PICTURE.store(change_count(), Ordering::Relaxed); }

/// Something else of ours went on the clipboard, which freed our last
/// picture already.
pub fn other_put() { OUR_PICTURE.store(0, Ordering::Relaxed); }

/// The change count our picture was put at, when something has replaced it
/// since and its memory is still ours to hand back.
pub fn release_owed() -> Option<u32> {
    let ours = OUR_PICTURE.load(Ordering::Relaxed);
    (ours != 0 && change_count() != ours).then_some(ours)
}

/// The release for the picture put at `seen` is done: forgotten, unless a
/// newer picture of ours went on the clipboard meanwhile.
pub fn released(seen: u32) -> bool {
    OUR_PICTURE.compare_exchange(seen, 0, Ordering::Relaxed, Ordering::Relaxed).is_ok()
}

/// Windows' clipboard change count, which goes up with every change and can
/// be read without opening the clipboard. A constant 1 elsewhere, so nothing
/// is ever watched there.
#[cfg(target_os = "windows")]
pub fn change_count() -> u32 {
    // 0 means no access to the clipboard; 1 then keeps the watch harmless.
    unsafe { windows::Win32::System::DataExchange::GetClipboardSequenceNumber() }.max(1)
}

#[cfg(not(target_os = "windows"))]
pub fn change_count() -> u32 { 1 }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_release_never_forgets_a_newer_picture() {
        // The release read the count, a copy stored a newer one, then the
        // release finished: the newer picture is still watched.
        OUR_PICTURE.store(5, Ordering::Relaxed);
        let seen = OUR_PICTURE.load(Ordering::Relaxed);
        OUR_PICTURE.store(9, Ordering::Relaxed);
        assert!(!released(seen));
        assert_eq!(OUR_PICTURE.load(Ordering::Relaxed), 9);
        assert!(released(9));
        assert_eq!(OUR_PICTURE.load(Ordering::Relaxed), 0);
    }
}
