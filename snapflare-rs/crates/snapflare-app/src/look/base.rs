//! The glass a window is drawn on: its fill, its light, the light's grain and the bevels, by
//! how expressive the surface may be (Brandon's brief, section 14). A window keeps one
//! [`LightField`] (worked out once per size and scale) and lays it under each frame it draws;
//! nothing here asks for a frame, so nothing is drawn at rest.

use snapflare_core::pixels::{mix, PixelWriter};

use super::grain::{self, Speck};
use super::material::{self, Glow, Run};
use super::spectral::{self, Light, Material};

/// How much of the signature a surface carries, most to least (brief, section 14).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Expression {
    /// Welcome: the brightest, broadest light, a full fringe, visible grain.
    Onboarding,
    /// Settings and the larger dialogs: Flashrail's light, a restrained fringe.
    Primary,
    /// Small dialogs: the same light, narrower, with no fringe.
    PrimarySmall,
    /// The tray menu: the same light a step below Settings (brief, section 14): smaller and
    /// held near the top, grain only inside it, a faint fringe at its head, a faint reflection
    /// along the foot. It is the one menu that stands for Snapflare on its own.
    Menu,
    /// Floating glass (tray menu, popovers, bars, the recording panel): no spill, grain or
    /// fringe; a fine neutral silver edge along the top only.
    Secondary,
    /// Inside a host (Flashrail) that owns the light: the glass alone.
    Hosted,
}

impl Expression {
    /// The material this expression lights a window `width` logical pixels across with: its
    /// light, and the fringe's and grain's strengths (0 for none).
    pub fn material(self, width: f32) -> (Material, f32) {
        let base = spectral::MATERIAL;
        match self {
            Expression::Onboarding => {
                let light = Light { intensity: 0.20, spread: 320.0f32.min(width * 0.4), falloff: 170.0, ..base.light };
                (Material { light, grain_intensity: spectral::snap::ONBOARDING_GRAIN,
                            grain_density: spectral::snap::ONBOARDING_GRAIN_DENSITY, ..base }, 1.0)
            }
            Expression::Primary => {
                // A weaker bottom reflection than the launcher's chin band: on a
                // tall window 0.48 read as a second light, not a reflection. The
                // light and its grain a step up from Flashrail's (brief 2026-11-28:
                // at 0.07 the grain was invisible live).
                use spectral::snap;
                let light = Light { intensity: snap::PRIMARY_LIGHT, falloff: 110.0, spread: 250.0f32.min(width * 0.34), ..base.light };
                (Material { light, bottom_reflection: snap::PRIMARY_REFLECTION, grain_intensity: snap::PRIMARY_GRAIN,
                            grain_density: snap::PRIMARY_GRAIN_DENSITY, ..base }, 0.7)
            }
            Expression::PrimarySmall => {
                let light = Light { intensity: 0.13, falloff: 80.0, spread: 180.0f32.min(width * 0.34), ..base.light };
                (Material { light, ..base }, 0.0)
            }
            Expression::Menu => {
                let light = Light { intensity: 0.16, falloff: 110.0, spread: 170.0f32.min(width * 0.48), ..base.light };
                (Material { light, bottom_reflection: 0.18, ..base }, 0.5)
            }
            Expression::Secondary | Expression::Hosted => (Material { grain_density: 0.0, ..base }, 0.0),
        }
    }

    /// Whether this expression draws the upper light and its grain at all.
    pub fn lit(self) -> bool {
        matches!(self, Expression::Onboarding | Expression::Primary | Expression::PrimarySmall | Expression::Menu)
    }
}

/// The Secondary edge: white at its middle, falling to its ends, on the row under DWM's ring.
pub const SECONDARY_EDGE: (f32, f32) = (spectral::snap::MENU_EDGE, 0.03);

/// Where the bevels' lit runs lie, in device rows in from the frame's top and its bottom:
/// the first rows DWM leaves visible inside its border on Snapflare's frameless windows.
/// Measured live 2026-11-26 (build 26300, Settings): winit's undecorated shadow moves the
/// client down a pixel, so DWM's ring sits just above client row 0 (the first visible row)
/// and the client's last row lies below the window.
/// > [!CORRECTION] 2026-11-28: live, the client's second-to-last row lies under DWM's bottom
/// > border too (the lower run did not show), so the bottom run is drawn a row further in.
pub const TOP_ROW: i32 = 0;
pub const BOTTOM_ROW: i32 = 2;

/// The top run's brightest white, as a share of full white.
const RUN_PEAK: f32 = 0.9;

/// One window's light, worked out for its size and scale: the spill's and reflection's shapes
/// as per-column and per-row tables (a blurred rectangle is its share across times its share
/// down), the bevel and fringe runs, and the grain's specks.
pub struct LightField {
    key: (u32, u32, u32, Expression),
    width: u32,
    height: u32,
    scale: f32,
    expression: Expression,
    /// Per glow (top spill first, then the bottom reflection): alpha times its share across each
    /// device column, and its share down each device row.
    across: Vec<Vec<f32>>,
    down: Vec<Vec<f32>>,
    /// The rows any glow lights past a level worth drawing (others are skipped whole).
    lit_rows: Vec<bool>,
    top_runs: Vec<Run>,
    bottom_runs: Vec<Run>,
    specks: Vec<Speck>,
    /// The lit run's thickness in device rows ([`Material::bevel_thickness`] at the scale).
    thick: i32,
}

/// Below this much white a pixel is left alone (under half a level).
const VISIBLE: f32 = 0.5 / 255.0;

impl LightField {
    /// The field for a window `width` by `height` device pixels at `scale`.
    pub fn new(width: u32, height: u32, scale: f32, expression: Expression) -> LightField {
        let scale = if scale > 0.0 { scale } else { 1.0 };
        let (lw, lh) = (width as f32 / scale, height as f32 / scale);
        let (m, fringe) = expression.material(lw);
        let mut glows: Vec<Glow> = Vec::new();
        let (mut top_runs, mut bottom_runs, mut specks) = (Vec::new(), Vec::new(), Vec::new());
        if expression.lit() {
            let top = material::spill(&m, lw);
            let bottom = material::reflection(&m, lw, lh);
            specks = grain::specks(&top, m.light.intensity, &m, width, 0..height, scale);
            specks.extend(grain::specks(&bottom, m.light.intensity, &m, width, 0..height, scale));
            glows.extend(top);
            glows.extend(bottom);
            // The run's white head held under full white, so it reads as light
            // on a bevel rather than a clipped dash.
            top_runs = material::bevel(&m, lw, 1.0).into_iter().map(|r| Run { from: r.from * RUN_PEAK, to: r.to * RUN_PEAK, ..r }).collect();
            top_runs.extend(material::fringe(&m, lw, fringe));
            // Settings' lower run has its own share, above its glow's, so the
            // reflection reads on the bevel while its spill stays weak.
            let lower = if expression == Expression::Primary { m.bottom_reflection * spectral::snap::LOWER_RUN } else { m.bottom_reflection };
            bottom_runs = material::bevel(&m, lw, lower);
            bottom_runs.extend(material::reflected_fringe(&m, lw, fringe));
        } else if expression == Expression::Secondary {
            // One quiet run along the top, brightest at the middle, gone
            // before DWM's rounded corners so nothing runs into their arcs.
            let (peak, end) = SECONDARY_EDGE;
            let (corner, half) = (spectral::snap::DWM_CORNER.min(lw / 4.0), lw / 2.0);
            top_runs = vec![
                Run { left: 0.0, width: corner, from: 0.0, to: end, colour: None, row: 0 },
                Run { left: corner, width: half - corner, from: end, to: peak, colour: None, row: 0 },
                Run { left: half, width: half - corner, from: peak, to: end, colour: None, row: 0 },
                Run { left: lw - corner, width: corner, from: end, to: 0.0, colour: None, row: 0 },
            ];
        }
        let middle = |at: u32| (at as f32 + 0.5) / scale;
        let across: Vec<Vec<f32>> = glows.iter().map(|g| (0..width).map(|x| g.alpha * g.across(middle(x))).collect()).collect();
        let down: Vec<Vec<f32>> = glows.iter().map(|g| (0..height).map(|y| g.down(middle(y))).collect()).collect();
        let brightest: Vec<f32> = across.iter().map(|a| a.iter().copied().fold(0.0, f32::max)).collect();
        let lit_rows = (0..height as usize)
            .map(|y| down.iter().zip(&brightest).map(|(d, b)| d[y] * b).sum::<f32>() >= VISIBLE)
            .collect();
        LightField {
            key: (width, height, scale.to_bits(), expression),
            width,
            height,
            scale,
            expression,
            across,
            down,
            lit_rows,
            top_runs,
            bottom_runs,
            specks,
            // Whole device rows rounded down, as every hairline (1 at 150 %,
            // where 2 read heavier than the cards' 1 px edges).
            thick: (m.bevel_thickness * scale).floor().max(1.0) as i32,
        }
    }

    /// Whether this field was made for `width` by `height` at `scale` and `expression`.
    pub fn fits(&self, width: u32, height: u32, scale: f32, expression: Expression) -> bool {
        self.key == (width, height, scale.to_bits(), expression)
    }

    /// The bytes it keeps (for the window's resource count).
    pub fn bytes(&self) -> usize {
        let tables: usize = self.across.iter().chain(&self.down).map(|t| t.len() * 4).sum();
        tables + self.lit_rows.len() + (self.top_runs.len() + self.bottom_runs.len()) * std::mem::size_of::<Run>()
            + self.specks.len() * std::mem::size_of::<Speck>()
    }

    /// How much of the spill and reflection's white lies at the device pixel `x`, `y`.
    pub fn light_at(&self, x: usize, y: usize) -> f32 {
        if y >= self.lit_rows.len() || !self.lit_rows[y] || x >= self.width as usize {
            return 0.0;
        }
        self.across.iter().zip(&self.down).map(|(a, d)| a[x] * d[y]).sum()
    }

    /// The glass, smooth (no grain): `tint` everywhere, the light laid over it.
    fn smooth(&self, out: &mut dyn PixelWriter, tint: u32, rect: (i32, i32, i32, i32)) {
        let (fw, fh) = out.size();
        let (x0, y0) = (rect.0.max(0), rect.1.max(0));
        let (x1, y1) = ((rect.0 + rect.2).min(fw), (rect.1 + rect.3).min(fh));
        for y in y0..y1 {
            out.fill_run(x0, x1, y, tint);
            if !self.lit_rows.get(y as usize).copied().unwrap_or(false) {
                continue;
            }
            for x in x0..x1 {
                let a = self.light_at(x as usize, y as usize);
                if a >= VISIBLE {
                    out.put(x, y, mix(tint, 0xFFFFFF, (a * 255.0).round() as u32));
                }
            }
        }
    }

    /// The whole base of a frame: the glass in `tint`, its light, the light's grain and the
    /// bevels' runs and fringe.
    pub fn draw(&self, out: &mut dyn PixelWriter, tint: u32) {
        // The field is worked out in device pixels: through a scaled frame it
        // is laid on the device frame under it.
        let drawn = snapflare_core::pixels::on_device(out, |dev, s, origin| {
            debug_assert!(origin == (0, 0) && (s - self.scale).abs() < 1e-6, "a light field laid on a frame of another scale");
            self.draw_px(dev, tint);
        });
        if drawn.is_none() { self.draw_px(out, tint); }
    }

    fn draw_px(&self, out: &mut dyn PixelWriter, tint: u32) {
        let (fw, fh) = out.size();
        self.smooth(out, tint, (0, 0, fw, fh));
        for s in &self.specks {
            let (x, y) = (s.x as i32, s.y as i32);
            if x >= fw || y >= fh { continue; }
            let under = out.read(x, y);
            let k = (s.alpha * 255.0).round() as u32;
            out.put(x, y, mix(under, if s.light { 0xFFFFFF } else { 0x000000 }, k));
        }
        self.runs(out);
    }

    /// The smooth glass (light, no grain) under `rect`, for a surface that must stay grain-free
    /// (a Settings group) to be laid on.
    pub fn draw_smooth(&self, out: &mut dyn PixelWriter, tint: u32, rect: (i32, i32, i32, i32)) {
        let drawn = snapflare_core::pixels::on_device(out, |dev, s, o| {
            let r = snapflare_core::dpi::to_device_box(rect, s);
            self.smooth(dev, tint, (r.0 + o.0, r.1 + o.1, r.2, r.3));
        });
        if drawn.is_none() { self.smooth(out, tint, rect); }
    }

    /// The bevels' runs, each from the first device row inside the window's visible edge
    /// ([`TOP_ROW`], [`BOTTOM_ROW`] counted in from the frame's top and bottom), the lit run
    /// [`Material::bevel_thickness`] rows thick; the fringe's rows lie inward of it.
    fn runs(&self, out: &mut dyn PixelWriter) {
        let (fw, fh) = out.size();
        for (runs, top) in [(&self.top_runs, true), (&self.bottom_runs, false)] {
            for run in runs.iter() {
                let edge = if top { TOP_ROW } else { BOTTOM_ROW };
                let (first, rows) = if run.row == 0 { (edge, self.thick) } else { (edge + self.thick - 1 + run.row as i32, 1) };
                let colour = run.colour.map_or(0xFFFFFF, |c| spectral::FRINGE[c]);
                let (l, r) = ((run.left * self.scale).floor() as i32, ((run.left + run.width) * self.scale).ceil() as i32);
                for inward in first..first + rows {
                    let y = if top { inward } else { fh - 1 - inward };
                    if y < 0 || y >= fh { continue; }
                    for x in l.max(0)..r.min(fw) {
                        // A pixel whose middle is at a run's right end belongs to the next run
                        // only, so where two runs meet the joint is not lit twice (a bright dot).
                        let middle = (x as f32 + 0.5) / self.scale;
                        if middle >= run.left + run.width { continue; }
                        let a = material::run_at(run, middle);
                        if a < VISIBLE { continue; }
                        let under = out.read(x, y);
                        out.put(x, y, mix(under, colour, (a * 255.0).round() as u32));
                    }
                }
            }
        }
    }

    pub fn expression(&self) -> Expression { self.expression }
    pub fn size(&self) -> (u32, u32) { (self.width, self.height) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use snapflare_core::pixels::Pixels;

    fn frame(e: Expression, w: usize, h: usize) -> Vec<u32> {
        let field = LightField::new(w as u32, h as u32, 1.0, e);
        let mut buf = vec![0u32; w * h];
        field.draw(&mut Pixels::new(&mut buf, w, h), 0x0E0E10);
        buf
    }

    /// Primary glass is lit at the top's middle, grained there, and smooth away from the light;
    /// Secondary glass carries no spill or grain at all, only its edge.
    #[test]
    fn the_light_and_its_grain_stay_at_the_top_and_secondary_glass_has_neither() {
        let (w, h) = (960usize, 660usize);
        let p = frame(Expression::Primary, w, h);
        let lum = |c: u32| ((c >> 16) & 0xFF) + ((c >> 8) & 0xFF) + (c & 0xFF);
        assert!(lum(p[20 * w + w / 2]) > lum(0x0E0E10) + 15, "no light under the head");
        // Far from the light every pixel is the glass itself.
        for y in 330..h - 60 { for x in (0..w).step_by(7) { assert_eq!(p[y * w + x], 0x0E0E10, "({x}, {y})"); } }
        // Grain: neighbours in the lit band differ somewhere; never far down.
        let row = 30 * w;
        assert!((w / 2 - 60..w / 2 + 60).any(|x| p[row + x] != p[row + x + 1]), "no grain in the light");
        let s = frame(Expression::Secondary, 300, 200);
        for y in 1 + TOP_ROW as usize..200 { for x in 0..300 { assert_eq!(s[y * 300 + x], 0x0E0E10, "secondary lit at ({x}, {y})"); } }
        assert!(lum(s[TOP_ROW as usize * 300 + 150]) > lum(0x0E0E10), "no secondary edge");
        let hosted = frame(Expression::Hosted, 300, 200);
        assert!(hosted.iter().all(|&c| c == 0x0E0E10), "the host owns the light");
    }

    /// The tray menu carries the light a step below Settings: lit and grained under its head,
    /// dimmer than Primary there, and smooth glass from the middle of the menu down.
    #[test]
    fn the_tray_menu_is_lit_a_step_below_settings() {
        let (w, h) = (340usize, 615usize);
        let lum = |c: u32| ((c >> 16) & 0xFF) + ((c >> 8) & 0xFF) + (c & 0xFF);
        let m = frame(Expression::Menu, w, h);
        let p = frame(Expression::Primary, w, h);
        let head = |b: &[u32]| (10..30).map(|y| lum(b[y * w + w / 2])).sum::<u32>();
        assert!(head(&m) > 20 * (lum(0x0E0E10) + 6), "no light under the menu's head");
        assert!(head(&m) < head(&p), "the menu is lit as brightly as Settings");
        let row = 20 * w;
        assert!((w / 2 - 40..w / 2 + 40).any(|x| m[row + x] != m[row + x + 1]), "no grain in the menu's light");
        for y in 250..h - 80 { for x in (0..w).step_by(5) { assert_eq!(m[y * w + x], 0x0E0E10, "lit at ({x}, {y})"); } }
    }

    /// The smooth glass under a group has the light but none of its grain: along a row it changes
    /// only as gently as the light does.
    #[test]
    fn a_group_laid_on_smooth_glass_carries_no_grain() {
        let (w, h) = (960usize, 400usize);
        let field = LightField::new(w as u32, h as u32, 1.0, Expression::Primary);
        let mut buf = vec![0u32; w * h];
        let mut out = Pixels::new(&mut buf, w, h);
        field.draw(&mut out, 0x0E0E10);
        field.draw_smooth(&mut out, 0x0E0E10, (240, 20, 480, 60));
        for y in 20..80 {
            let row: Vec<i32> = (240..720).map(|x| (buf[y * w + x] & 0xFF) as i32).collect();
            assert!(row.windows(2).all(|p| (p[0] - p[1]).abs() <= 1), "grain in the group at row {y}");
        }
    }
}
