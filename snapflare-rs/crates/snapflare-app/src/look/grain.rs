//! Spectral's grain, ported from Flashrail's `ui/grain.rs`: fine specks of light and shade only
//! where the light falls, each as likely and as strong as the light is there, so the grain is the
//! light's texture and the glass under it stays smooth (Brandon's brief, section 4).
//!
//! The specks are worked out once per window size, scale and material, from fixed hashes of
//! their device pixel, so every frame draws the same grain; nothing about them moves.

use super::material::Glow;
use super::spectral::Material;

/// One speck: its device pixel, its strength, and whether it is a speck of light or of shade.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Speck {
    pub x: u32,
    pub y: u32,
    pub alpha: f32,
    pub light: bool,
}

/// Below this share of the light's head nothing is grained.
pub const FLOOR: f32 = 0.08;

/// How many of the specks are light rather than shade: a lit exposure's grain is mostly bright.
pub const LIGHT_SHARE: f32 = 0.62;

/// Three numbers in 0 to 1 for the device pixel `x`, `y`: fixed, the same on every machine.
fn hashes(x: u32, y: u32) -> [f32; 3] {
    let mut state = (u64::from(x) << 32 | u64::from(y)) ^ 0x9e37_79b9_7f4a_7c15;
    let mut next = || {
        // splitmix64.
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^= z >> 31;
        (z >> 40) as f32 / (1u64 << 24) as f32
    };
    [next(), next(), next()]
}

/// The specks `glows` lay in the device pixels `rows` of a window `width` device pixels across
/// at `scale`: a pixel's share of the light's head (`peak`) is how likely it is to carry one
/// (at [`Material::grain_density`], more steeply than the light so the grain gathers where it is
/// concentrated) and how strong it is (to [`Material::grain_intensity`]); none under [`FLOOR`].
pub fn specks(glows: &[Glow], peak: f32, m: &Material, width: u32, rows: std::ops::Range<u32>, scale: f32) -> Vec<Speck> {
    let step = m.grain_scale.max(1.0).round() as u32;
    let mut out = Vec::new();
    if peak <= 0.0 || scale <= 0.0 || m.grain_density <= 0.0 {
        return out;
    }
    let middle = |at: u32| (at as f32 + 0.5 * step as f32) / scale;
    let columns: Vec<u32> = (0..width).step_by(step as usize).collect();
    let across: Vec<Vec<f32>> =
        glows.iter().map(|glow| columns.iter().map(|&x| glow.alpha * glow.across(middle(x))).collect()).collect();
    let brightest: Vec<f32> = across.iter().map(|a| a.iter().copied().fold(0.0, f32::max)).collect();
    for y in rows.step_by(step as usize) {
        let down: Vec<f32> = glows.iter().map(|glow| glow.down(middle(y))).collect();
        // A row no glow can light past the floor is passed over whole.
        let most: f32 = down.iter().zip(&brightest).map(|(d, b)| d * b).sum();
        if most < FLOOR * peak {
            continue;
        }
        for (column, &x) in columns.iter().enumerate() {
            let lit: f32 = down.iter().zip(&across).map(|(d, a)| d * a[column]).sum();
            out.extend(speck_at(x, y, lit / peak, m));
        }
    }
    out
}

/// The speck, if any, at the device pixel `x`, `y` where the light is `share` of its head: as
/// likely as [`Material::grain_density`] times the share to the 1.5, as strong as
/// [`Material::grain_intensity`] times the share; none under [`FLOOR`]. Any light that carries
/// Spectral's grain lays it with this (the window's spill, Welcome's frame light).
pub fn speck_at(x: u32, y: u32, share: f32, m: &Material) -> Option<Speck> {
    let share = share.min(1.0);
    if share < FLOOR {
        return None;
    }
    let [keep, strength, kind] = hashes(x, y);
    if keep >= m.grain_density * share.powf(1.5) {
        return None;
    }
    Some(Speck { x, y, alpha: m.grain_intensity * share * (0.4 + 0.6 * strength), light: kind < LIGHT_SHARE })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::look::material::{light_at, reflection, spill};
    use crate::look::spectral::MATERIAL;

    /// The grain lies only where the light falls and follows it: specks thick and strong under
    /// the bevel's head, thinning and fading as the light does, none where it is gone; mostly
    /// light, never stronger than the token, the same every time.
    #[test]
    fn the_grain_follows_the_light_and_is_gone_where_the_light_is() {
        let m = MATERIAL;
        let (width, height) = (750u32, 475u32);
        let top = spill(&m, width as f32);
        let peak = m.light.intensity;
        let specks = specks(&top, peak, &m, width, 0..height, 1.0);
        assert_eq!(specks, super::specks(&top, peak, &m, width, 0..height, 1.0));
        assert!(!specks.is_empty());
        for speck in &specks {
            let share = light_at(&top, speck.x as f32 + 0.5, speck.y as f32 + 0.5) / peak;
            assert!(share >= FLOOR, "a speck where the light is {share}: {speck:?}");
            assert!(speck.alpha <= m.grain_intensity * share.min(1.0) + 1e-6, "{speck:?}");
        }
        let head = (m.light.position * width as f32) as u32;
        let density = |x0: u32, y0: u32| {
            specks.iter().filter(|s| (x0..x0 + 40).contains(&s.x) && (y0..y0 + 40).contains(&s.y)).count() as f32 / 16.0
        };
        let (near, lower, far) = (density(head - 20, 0), density(head - 20, 40), density(0, 300));
        assert!(near > 2.0 * lower && lower > 0.0, "near {near}, lower {lower}");
        assert_eq!(far, 0.0, "grain on unlit glass");
        let light = specks.iter().filter(|s| s.light).count() as f32 / specks.len() as f32;
        assert!((0.5..0.75).contains(&light), "{light} of the specks are light");
        let bottom = reflection(&m, width as f32, height as f32);
        let low = super::specks(&bottom, peak, &m, width, 0..height, 1.0);
        assert!(low.len() * 4 < specks.len(), "{} against {}", low.len(), specks.len());
        assert!(low.iter().all(|s| s.y >= height - 60));
    }
}
