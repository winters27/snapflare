//! Spectral's optical material, ported line for line from Flashrail's `ui/material.rs` (same
//! shapes, same constants, same tests) so both products light their glass the same way:
//!
//! 1. **The native backdrop**: Windows' acrylic under the window ([`super::glass`]).
//! 2. **Smoked glass**: the window's own fill over it, smooth, with no grain.
//! 3. **Directional light**: soft white falling from the top bevel's head into the glass
//!    ([`spill`]), and a much weaker reflection rising from the bottom bevel ([`reflection`]).
//! 4. **Grain**: only where that light falls, as strong as the light is there ([`super::grain`]).
//! 5. **Bevel and refraction**: one lit run along each bevel, graphite to silver to white at its
//!    head ([`bevel`]), the white splitting into a small fringe at its brightest part ([`fringe`]).
//! 6. **The interface**: drawn over all of it, never under grain or light.
//!
//! Lengths are logical pixels unless named device pixels; alphas are white's.

pub use super::spectral::{Light, Material};

/// The standard normal's cumulative distribution, by a rational approximation of `erf`.
fn phi(x: f32) -> f32 {
    let z = x * std::f32::consts::FRAC_1_SQRT_2;
    let a = z.abs();
    let mut t = 1.0 + (0.278393 + (0.230389 + 0.078108 * (a * a)) * a) * a;
    t *= t;
    let erf = z.signum() * (1.0 - 1.0 / (t * t));
    0.5 + 0.5 * erf
}

/// One soft shape of light: a rectangle blurred by `sigma` and drawn in white at `alpha`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glow {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
    pub sigma: f32,
    pub alpha: f32,
}

impl Glow {
    /// How much white it lays at `x`, `y`: its alpha, by how much of it reaches `x` across and
    /// `y` down (a blurred rectangle is the product of the two).
    pub fn at(&self, x: f32, y: f32) -> f32 {
        self.alpha * self.across(x) * self.down(y)
    }

    /// The share of it that reaches the column `x`.
    pub fn across(&self, x: f32) -> f32 {
        let s = self.sigma.max(0.01);
        phi((x - self.left) / s) - phi((x - self.left - self.width) / s)
    }

    /// The share of it that reaches the row `y`.
    pub fn down(&self, y: f32) -> f32 {
        let s = self.sigma.max(0.01);
        phi((y - self.top) / s) - phi((y - self.top - self.height) / s)
    }
}

/// How much white `glows` lay together at `x`, `y`.
pub fn light_at(glows: &[Glow], x: f32, y: f32) -> f32 {
    glows.iter().map(|glow| glow.at(x, y)).sum()
}

/// The stacked shapes of a spill: each a half-width and a softness as shares of the light's
/// spread and falloff, and its share of the white at the head. The tight first one is the
/// concentrated light just under the head; the wider, softer ones are its broad fall.
const SPILL: [(f32, f32, f32); 3] = [(0.18, 0.16, 0.5), (0.45, 0.35, 0.25), (0.8, 0.55, 0.25)];

/// The shapes of a light whose head is at `head` across and `edge` down (the window's top or
/// bottom), falling `down` (1 into the window from the top, -1 up from the bottom), with
/// `intensity` white at the head.
fn glows(light: Light, intensity: f32, head: f32, edge: f32, down: f32) -> Vec<Glow> {
    SPILL
        .iter()
        .map(|&(half, soft, share)| {
            let sigma = light.falloff * soft;
            let width = 2.0 * light.spread * half;
            // Its foot one pixel inside the edge, the rest far beyond it, so only its soft fall
            // shows inside the window.
            let height = 4.0 * sigma + 40.0;
            let near = edge + down;
            let top = if down > 0.0 { near - height } else { near };
            let glow = Glow { left: head - width / 2.0, top, width, height, sigma, alpha: 1.0 };
            // Each its share of the white at the head.
            Glow { alpha: intensity * share / glow.at(head, edge).max(1e-4), ..glow }
        })
        .collect()
}

/// The upper light's spill in a window `width` across: soft white falling from the top bevel's
/// head into the glass, at the light's intensity there.
pub fn spill(m: &Material, width: f32) -> Vec<Glow> {
    let head = m.light.position * width;
    glows(m.light, m.light.intensity, head, 0.0, 1.0)
}

/// The bottom bevel's reflection in a window `width` by `height`: the upper light's shapes,
/// narrower and shorter, rising from the bottom edge at [`Material::bottom_reflection`] of its
/// white.
pub fn reflection(m: &Material, width: f32, height: f32) -> Vec<Glow> {
    let light = Light { spread: m.light.spread * 0.75, falloff: m.light.falloff * 0.22, ..m.light };
    let head = m.light.position * width;
    glows(light, m.light.intensity * m.bottom_reflection, head, height, -1.0)
}

/// A horizontal run of light along a bevel: from `left`, `width` across, white falling from
/// `from` to `to` (alphas), or a colour of the fringe's (`colour`, an index into
/// [`super::spectral::FRINGE`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Run {
    pub left: f32,
    pub width: f32,
    pub from: f32,
    pub to: f32,
    pub colour: Option<usize>,
    /// Which pixel row of the bevel, in device pixels inward from the window's edge: 0 the lit
    /// run, 1 and 2 the fringe's rows under it.
    pub row: u32,
}

/// The lit run's stops either side of its head, as shares of the light's spread, and its white
/// there as a share of its peak: white at the head, silver, then graphite into the ring.
const BEVEL: [(f32, f32); 4] = [(0.0, 1.0), (0.14, 0.92), (0.42, 0.38), (1.0, 0.0)];

/// How white the run is at its head for a light of `intensity`: full from the middle strength.
fn bevel_peak(intensity: f32) -> f32 {
    (0.55 + 5.0 * intensity).min(1.0)
}

/// The runs between `stops` (offsets from the head and their alphas) mirrored either side of
/// `head`, at `peak`, cut to the window's `width`.
fn mirrored(stops: &[(f32, f32)], head: f32, spread: f32, peak: f32, width: f32) -> Vec<Run> {
    let mut runs = Vec::new();
    for pair in stops.windows(2) {
        let ((near, near_alpha), (far, far_alpha)) = (pair[0], pair[1]);
        for side in [-1.0f32, 1.0] {
            let (a, b) = (head + side * near * spread, head + side * far * spread);
            let (left, right, from, to) = if side < 0.0 { (b, a, far_alpha, near_alpha) } else { (a, b, near_alpha, far_alpha) };
            if let Some(run) = cut(left, right, from * peak, to * peak, width) {
                runs.push(run);
            }
        }
    }
    runs
}

/// A run from `left` to `right` falling from `from` to `to`, cut to the window's `width` with
/// its alphas taken where it is cut; none if nothing of it is inside.
fn cut(left: f32, right: f32, from: f32, to: f32, width: f32) -> Option<Run> {
    let (l, r) = (left.max(0.0), right.min(width));
    if r - l < 0.5 {
        return None;
    }
    let along = |x: f32| from + (to - from) * (x - left) / (right - left);
    Some(Run { left: l, width: r - l, from: along(l), to: along(r), colour: None, row: 0 })
}

/// How long the bottom run is, as a share of the top's.
const REFLECTED_SPREAD: f32 = 0.7;

/// The upper bevel's lit run (`share` 1) or the bottom's reflection of it (`share` the
/// reflection's), in a window `width` across.
pub fn bevel(m: &Material, width: f32, share: f32) -> Vec<Run> {
    let spread = m.light.spread * if share < 1.0 { REFLECTED_SPREAD } else { 1.0 };
    mirrored(&BEVEL, m.light.position * width, spread, bevel_peak(m.light.intensity) * share, width)
}

/// The fringe's colours on each side of the head, nearest row first: cyan and violet out to the
/// left, amber and magenta to the right.
const FRINGE: [(usize, usize, u32, f32); 2] = [(0, 3, 1, 1.0), (1, 2, 2, 0.6)];

/// The white under the head in the fringe's first row, as a share of the run's peak: above the
/// fringe's strongest colour, so white stays the dominant light where it splits.
const CORE_WHITE: f32 = 0.4;

/// The white head splitting at its brightest part: under the run's white core, a short cyan run
/// out to the left and an amber one to the right, and under those violet and magenta at a little
/// more than half their strength. At `strength` of [`Material::spectral_intensity`], in a window
/// `width` across.
pub fn fringe(m: &Material, width: f32, strength: f32) -> Vec<Run> {
    let head = m.light.position * width;
    let core = BEVEL[1].0 * m.light.spread;
    let reach = m.spectral_spread;
    let k = m.spectral_intensity * strength;
    let mut runs = Vec::new();
    // White under the head itself, so the colours split from white at its edges rather than
    // leaving a dark notch between them.
    let white = CORE_WHITE * bevel_peak(m.light.intensity) * strength;
    for (left, right, from, to) in [(head - core - reach / 3.0, head, 0.0, white), (head, head + core + reach / 3.0, white, 0.0)] {
        if let Some(mut run) = cut(left, right, from, to, width) {
            run.row = 1;
            runs.push(run);
        }
    }
    for (left_colour, right_colour, row, share) in FRINGE {
        let out = if row == 1 { 0.0 } else { 0.25 * reach };
        let alpha = k * share;
        for (side, colour) in [(-1.0f32, left_colour), (1.0, right_colour)] {
            // Out from the core: rising over the spread, then into the core over a third of it.
            let inner = head + side * (core + out);
            let outer = inner + side * reach;
            let into = inner - side * reach / 3.0;
            for (a, b, from, to) in [(outer, inner, 0.0, alpha), (inner, into, alpha, 0.0)] {
                let (left, right, from, to) = if a < b { (a, b, from, to) } else { (b, a, to, from) };
                if let Some(mut run) = cut(left, right, from, to, width) {
                    run.colour = Some(colour);
                    run.row = row;
                    runs.push(run);
                }
            }
        }
    }
    runs
}

/// The bottom bevel's reflection of the fringe: the same white and colours in the same rows
/// (counted up from the bottom run), at [`Material::bottom_reflection`] of the top's strength.
pub fn reflected_fringe(m: &Material, width: f32, strength: f32) -> Vec<Run> {
    let lower = Material { light: Light { spread: m.light.spread * REFLECTED_SPREAD, ..m.light }, ..*m };
    fringe(&lower, width, strength * m.bottom_reflection)
}

/// A run's alpha at the column `x` (logical), zero outside it.
pub fn run_at(run: &Run, x: f32) -> f32 {
    if x < run.left || x > run.left + run.width || run.width <= 0.0 {
        return 0.0;
    }
    run.from + (run.to - run.from) * (x - run.left) / run.width
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::look::spectral::MATERIAL;

    /// The spill lays the light's intensity at the bevel's head and falls away from it: down
    /// into the glass, and either side along the top. The bottom's reflection is the weaker one.
    #[test]
    fn the_light_falls_from_the_bevels_head_and_its_reflection_is_weaker() {
        let m = MATERIAL;
        let (width, height) = (750.0, 475.0);
        let top = spill(&m, width);
        let head = m.light.position * width;
        let at_head = light_at(&top, head, 0.0);
        assert!((at_head - m.light.intensity).abs() < 1e-3, "{at_head} at the head");
        let down: Vec<f32> = [0.0, 20.0, 60.0, 120.0, 240.0].iter().map(|y| light_at(&top, head, *y)).collect();
        assert!(down.windows(2).all(|w| w[1] < w[0]), "not falling down: {down:?}");
        assert!(down[4] < 0.002, "still lit two falloffs down: {down:?}");
        let across: Vec<f32> = [0.0, 60.0, 150.0, 300.0].iter().map(|dx| light_at(&top, head + dx, 0.0)).collect();
        assert!(across.windows(2).all(|w| w[1] < w[0]), "not falling across: {across:?}");
        assert!(across[3] < 0.15 * at_head, "lit past its spread: {across:?}");
        let symmetric = light_at(&top, head - 90.0, 30.0) - light_at(&top, head + 90.0, 30.0);
        assert!(symmetric.abs() < 1e-5);
        let bottom = reflection(&m, width, height);
        let foot = light_at(&bottom, head, height);
        assert!((foot - m.light.intensity * m.bottom_reflection).abs() < 1e-3, "{foot}");
        assert!(foot >= 0.45 * at_head && foot <= 0.5 * at_head, "{foot} against {at_head}");
        assert!(light_at(&bottom, head, height - 40.0) < 0.1 * foot, "reflection reaches far up");
        assert!(light_at(&top, head, height) < 1e-4, "the upper light reaches the bottom");
    }

    /// The lit run is white at its head, silver, then graphite to nothing at its spread's ends,
    /// cut to the window and joined without a step; the bottom's is shorter and weaker.
    #[test]
    fn the_bevel_runs_graphite_to_silver_to_white_at_its_head() {
        let m = MATERIAL;
        let width = 750.0;
        let mut runs = bevel(&m, width, 1.0);
        runs.sort_by(|a, b| a.left.total_cmp(&b.left));
        for pair in runs.windows(2) {
            assert!((pair[0].left + pair[0].width - pair[1].left).abs() < 1e-3, "{pair:?}");
            assert!((pair[0].to - pair[1].from).abs() < 1e-4, "a step in the run: {pair:?}");
        }
        let head = m.light.position * width;
        let (start, end) = (runs.first().expect("a run"), runs.last().expect("a run"));
        assert!((start.left - (head - m.light.spread)).abs() < 1e-3);
        assert!(start.from == 0.0 && end.to == 0.0, "the run ends lit");
        let peak = runs.iter().map(|r| r.from.max(r.to)).fold(0.0, f32::max);
        assert_eq!(peak, bevel_peak(m.light.intensity));
        assert!(runs.iter().all(|r| r.colour.is_none() && r.row == 0));
        let lower = bevel(&m, width, m.bottom_reflection);
        let lower_peak = lower.iter().map(|r| r.from.max(r.to)).fold(0.0, f32::max);
        assert!((lower_peak - peak * m.bottom_reflection).abs() < 1e-4);
        let edge = Material { light: Light { position: 0.05, ..m.light }, ..m };
        assert!(bevel(&edge, width, 1.0).iter().all(|r| r.left >= 0.0));
    }

    /// The fringe is small and only at the head: four colours in the rows under the run, its
    /// strongest colour the token's, far under the white; white under the head itself.
    #[test]
    fn the_fringe_lies_only_at_the_heads_brightest_part() {
        let m = MATERIAL;
        let width = 750.0;
        let runs = fringe(&m, width, 1.0);
        let head = m.light.position * width;
        let core = BEVEL[1].0 * m.light.spread;
        let reach = core + 0.25 * m.spectral_spread + m.spectral_spread;
        for run in &runs {
            assert!((1..=2).contains(&run.row), "{run:?}");
            assert!(run.left >= head - reach - 1e-3 && run.left + run.width <= head + reach + 1e-3);
        }
        let coloured: Vec<&Run> = runs.iter().filter(|r| r.colour.is_some()).collect();
        let mut colours: Vec<usize> = coloured.iter().filter_map(|r| r.colour).collect();
        colours.sort();
        colours.dedup();
        assert_eq!(colours, [0, 1, 2, 3], "cyan, violet, magenta and amber");
        let strongest = coloured.iter().map(|r| r.from.max(r.to)).fold(0.0, f32::max);
        assert!((strongest - m.spectral_intensity).abs() < 1e-5, "{strongest}");
        assert!(strongest < 0.5 * bevel_peak(m.light.intensity), "the colour outshines the white");
        let white_at = |x: f32| {
            runs.iter().filter(|r| r.colour.is_none() && r.row == 1).map(|r| run_at(r, x)).fold(0.0, f32::max)
        };
        assert!(white_at(head) >= strongest, "a dark notch under the head: {}", white_at(head));
        let lit: f32 = coloured.iter().map(|r| r.width).sum::<f32>() / 2.0;
        assert!(lit < 0.25 * width, "the fringe runs {lit} px of the top");
        assert!(fringe(&m, width, 0.0).iter().all(|r| r.from == 0.0 && r.to == 0.0));
    }

    /// The bottom bevel reflects the same spectral light, much weaker, inside its shorter run.
    #[test]
    fn the_bottom_bevel_reflects_the_same_spectral_light_much_weaker() {
        let m = MATERIAL;
        let width = 750.0;
        let (top, bottom) = (fringe(&m, width, 1.0), reflected_fringe(&m, width, 1.0));
        let strongest = |runs: &[Run]| runs.iter().filter(|r| r.colour.is_some()).map(|r| r.from.max(r.to)).fold(0.0, f32::max);
        assert!((strongest(&bottom) / strongest(&top) - m.bottom_reflection).abs() < 1e-4);
        let run = bevel(&m, width, m.bottom_reflection);
        let (start, end) = (run.iter().map(|r| r.left).fold(width, f32::min), run.iter().map(|r| r.left + r.width).fold(0.0, f32::max));
        assert!(bottom.iter().all(|r| r.left >= start - 1e-3 && r.left + r.width <= end + 1e-3));
    }

    /// Away from the light the glass is the glass: nothing of the upper light reaches the left
    /// side or anywhere a little more than twice its falloff down.
    #[test]
    fn the_glass_away_from_the_light_takes_none_of_it() {
        let top = spill(&MATERIAL, 750.0);
        for (x, y) in [(40.0, 160.0), (40.0, 400.0), (375.0, 300.0), (720.0, 200.0)] {
            assert!(light_at(&top, x, y) < 1.0 / 255.0, "the light lays {} at ({x}, {y})", light_at(&top, x, y));
        }
    }
}
