//! The frozen screen, dimmed outside what is picked: 55 % of each channel.

/// A channel (0 to 255) dimmed: `c * 55 / 100`, as a multiply and a shift.
#[inline]
pub const fn dim(c: u32) -> u32 { (c * 36_045) >> 16 }

/// `r`, `g`, `b` dimmed, as a frame's `0RGB` word.
#[inline]
pub const fn dim_word(r: u32, g: u32, b: u32) -> u32 { dim(r) << 16 | dim(g) << 8 | dim(b) }

/// The RGBA8 pixels `rgba` dimmed into `out`, one word each.
pub fn dim_row(out: &mut [u32], rgba: &[u8]) {
    for (d, p) in out.iter_mut().zip(rgba.chunks_exact(4)) {
        *d = dim_word(u32::from(p[0]), u32::from(p[1]), u32::from(p[2]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_channel_value_is_fifty_five_percent_rounded_down() {
        for c in 0..=255u32 { assert_eq!(dim(c), c * 55 / 100, "{c}"); }
        assert_eq!(dim_word(255, 100, 1), 140 << 16 | 55 << 8);
    }
}
