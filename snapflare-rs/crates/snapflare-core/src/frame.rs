//! The frame Settings can add to every saved or copied screenshot, by its
//! sizes: a thin border, or a soft drop shadow on a transparent margin. The
//! pixels are drawn where a picture leaves the app (`snapflare_workers::frame`).

use crate::settings::OutputFrame;

/// Width of the border, in pixels.
pub const BORDER: u32 = 2;
/// The transparent margin around a shadowed picture.
pub const MARGIN: u32 = 24;

/// The size of a `dims` picture once framed in `style` for the clipboard,
/// known before the copy (the toast is sized and placed from it).
pub fn clipboard_size(dims: (u32, u32), style: OutputFrame) -> (u32, u32) {
    let grow = match style {
        OutputFrame::None => 0,
        OutputFrame::Border => 2 * BORDER,
        OutputFrame::Shadow => 2 * MARGIN,
    };
    (dims.0 + grow, dims.1 + grow)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_grows_the_picture_on_every_side() {
        for (style, want) in [(OutputFrame::None, (40, 30)), (OutputFrame::Border, (44, 34)), (OutputFrame::Shadow, (88, 78))] {
            assert_eq!(clipboard_size((40, 30), style), want, "{style:?}");
        }
    }
}
