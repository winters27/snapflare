//! Spectral Monochrome's tokens: the one place every colour, radius and material strength of
//! Snapflare's look comes from, named as Flashrail names them so the two products share one
//! material spec (Brandon's brief, section 11).
//!
//! | Here | Flashrail (`crates/flashrail-native/src/ui/`) |
//! | --- | --- |
//! | [`CANVAS`] .. [`BUTTON_HOVER`], [`FRINGE`] | `theme.rs` `spectral_of` (`Spectral`'s fields) |
//! | [`TEXT`], [`TEXT_2`], [`DANGER`], [`DANGER_TEXT`] | `theme.rs` `spectral_colours_of` |
//! | [`Glass`], [`Light`], [`Material`], [`GLASS`], [`LIGHT`], [`material`] | `material.rs` |
//! | [`radius`] | `launcher.rs` `SPECTRAL_ROW_RADIUS`, `SPECTRAL_TILE_RADIUS`, `SPECTRAL_MENU_RADIUS`, `KEY_RADIUS` |
//!
//! Everything is monochrome until light touches it: the only colours here besides the
//! semantic ones are the fringe's, and they are drawn only where the light is brightest
//! ([`super::material::fringe`]).

/// The page under everything: Flashrail's `--canvas`.
pub const CANVAS: u32 = 0x09090B;
/// The window's surface where no glass shows: `--surface`.
pub const SURFACE: u32 = 0x111113;
/// A raised step (a group, a menu, a keycap's face): `--elevated`.
pub const ELEVATED: u32 = 0x19191C;
/// A selected or pressed control: `--selected-fill`.
pub const SELECTED: u32 = 0x242427;
/// The quiet ring around a surface: `--border`.
pub const BORDER: u32 = 0x2D2D31;
/// The lit top edge of a raised surface: `--edge-lit`.
pub const EDGE_LIT: u32 = 0x3A3A3F;
/// A section heading, a hint: `--text-3` / `heading`.
pub const HEADING: u32 = 0x909096;
/// A keycap's legend.
pub const LEGEND: u32 = 0xC4C4CA;
/// The light itself.
pub const LIGHT_WHITE: u32 = 0xFFFFFF;
/// A hovered button's fill.
pub const BUTTON_HOVER: u32 = 0x2A2A2E;
/// Primary words: `--text-1`.
pub const TEXT: u32 = 0xF2F2F4;
/// Secondary words: `--text-2`.
pub const TEXT_2: u32 = 0xA8A8AE;
/// Information words.
pub const INFO_TEXT: u32 = 0xD8D8DC;
/// Errors and destructive actions, and their words on dark.
pub const DANGER: u32 = 0xEF4444;
pub const DANGER_TEXT: u32 = 0xFCA5A5;

/// The fringe's colours: cyan, violet, magenta, amber, warm red. Only ever drawn as dispersion
/// at the edge of concentrated white light.
pub const FRINGE: [u32; 5] = [0x7FE7FF, 0xB79CFF, 0xFF7AD9, 0xFFC46B, 0xFF7A66];

/// Corners: a row (and the selected slab), a tile, a popover or menu, a key.
pub mod radius {
    pub const ROW: f32 = 6.0;
    pub const TILE: f32 = 6.0;
    pub const POPOVER: f32 = 10.0;
    pub const KEY: f32 = 4.0;
}

/// The smoked glass: its tint, and how opaque it lies over the system's acrylic sheet. What
/// shows of the desktop is the sheet at `1 - opacity`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glass {
    pub tint: u32,
    pub opacity: f32,
}

/// The upper light: how much white its spill lays at the bevel's head (`intensity`), where along
/// the top the head is (`position`, 0 the left edge, 1 the right), how far either side of it the
/// light reaches (`spread`) and how far down (`falloff`), in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    pub intensity: f32,
    pub position: f32,
    pub spread: f32,
    pub falloff: f32,
}

/// The corners a material draws with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Radii {
    pub row: f32,
    pub tile: f32,
    pub popover: f32,
    pub key: f32,
}

/// Every token of the material, one per thing a person might tune (Flashrail's `Material`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Material {
    pub glass: Glass,
    pub light: Light,
    /// The bottom bevel's reflection, as a share of the upper light.
    pub bottom_reflection: f32,
    /// A grain's side in device pixels, how strong a grain is where the light is strongest, and
    /// how many pixels there carry one.
    pub grain_scale: f32,
    pub grain_intensity: f32,
    pub grain_density: f32,
    /// The fringe's strongest colour, and how far it runs out from the white head either side.
    pub spectral_intensity: f32,
    pub spectral_spread: f32,
    /// The lit run's thickness, in device pixels.
    pub bevel_thickness: f32,
    /// The selected row: white laid over the glass, and its delicate edge.
    pub selected_opacity: f32,
    pub selected_edge: f32,
    pub radii: Radii,
}

/// Three strengths of the glass, lightest to darkest (Flashrail's `GLASS`).
pub const GLASS: [Glass; 3] = [
    Glass { tint: 0x111113, opacity: 0.86 },
    Glass { tint: 0x0e0e10, opacity: 0.90 },
    Glass { tint: 0x0b0b0d, opacity: 0.94 },
];

/// Three strengths of the upper light, softest and narrowest to brightest and broadest
/// (Flashrail's `LIGHT`).
pub const LIGHT: [Light; 3] = [
    Light { intensity: 0.07, position: 0.5, spread: 150.0, falloff: 110.0 },
    Light { intensity: 0.11, position: 0.5, spread: 200.0, falloff: 120.0 },
    Light { intensity: 0.17, position: 0.5, spread: 250.0, falloff: 135.0 },
];

/// The strengths Flashrail draws (Brandon's picks, D286 there): the middle glass, the brightest light.
pub const GLASS_PICK: usize = 1;
pub const LIGHT_PICK: usize = 2;

/// The material with the glass and the light at the strengths `glass` and `light` (0 to 2).
pub const fn material(glass: usize, light: usize) -> Material {
    Material {
        glass: GLASS[glass],
        light: LIGHT[light],
        bottom_reflection: 0.48,
        grain_scale: 1.0,
        grain_intensity: 0.07,
        grain_density: 0.24,
        spectral_intensity: 0.32,
        spectral_spread: 56.0,
        bevel_thickness: 1.0,
        selected_opacity: 0.075,
        selected_edge: 0.06,
        radii: Radii { row: radius::ROW, tile: radius::TILE, popover: radius::POPOVER, key: radius::KEY },
    }
}

/// Flashrail's material as drawn.
pub const MATERIAL: Material = material(GLASS_PICK, LIGHT_PICK);

/// Snapflare's own tokens: what Flashrail has no surface for yet (a capture overlay, a tray
/// menu window, a recording panel, an OLED background), each derived from Flashrail's palette
/// and pinned by its own test. When Flashrail grows one of these surfaces, its value moves into
/// the shared block above.
pub mod snap {
    use super::Glass;

    /// The tray menu's glass opacity over the acrylic (Flashrail's middle strength); the larger
    /// windows take [`WINDOW_OPACITY`].
    pub const GLASS_OPACITY: f32 = 0.90;
    /// Secondary glass (the tray menu): graphite, the surface's tint.
    pub const SECONDARY: Glass = Glass { tint: 0x111113, opacity: GLASS_OPACITY };
    /// Glass over a frozen capture (the overlay's and the editor's panels): the window glass's
    /// tint at its opacity over the panel's own blur of the capture, so the panels are the same
    /// smoked graphite as Settings. Brandon 2026-11-28: at #111113 and 0.92 they read dark
    /// blue over a blue capture (measured 17, 19, 25 over a blue one against 21, 21, 23 over
    /// a grey), the capture's colour coming through whole.
    /// Brandon 2026-11-29: at the canvas tint (#09090B) the editor's tool menus read as pure
    /// black, "not oled friendly whatsoever": in the editor window, whose canvas is cut away,
    /// the glass is the tint itself, a hole in the screen. Now a graphite a visible step off
    /// black: #1E1E22 solid there; over a capture at 0.86, about #1A1A1D over black and
    /// #3D3D3F over white, so the picture still shows through.
    pub const OVERLAY_TINT: u32 = 0x1E1E22;
    pub const OVERLAY: Glass = Glass { tint: OVERLAY_TINT, opacity: 0.86 };
    /// How much of the capture's colour the overlay's glass keeps (its brightness comes
    /// through whole): enough to feel the picture, never enough to tint the graphite.
    pub const OVERLAY_CHROMA: f32 = 0.15;
    /// The Black background (for OLED): the densest glass, and its steps.
    pub const BLACK: Glass = Glass { tint: 0x060607, opacity: 0.96 };
    pub const BLACK_ELEVATED: u32 = 0x0e0e10;
    pub const BLACK_SELECTED: u32 = 0x19191c;
    pub const BLACK_BORDER: u32 = 0x232326;

    /// Words a step under `HEADING`: a hint, an idle step number, anything that cannot be used.
    pub const HINT: u32 = 0x84848a;
    pub const STEP_IDLE: u32 = 0x7a7a80;
    pub const DISABLED: u32 = 0x4a4a50;

    /// White laid over glass: the tool in hand, a hovered row or tool (Flashrail's selected
    /// opacity), a hovered page in a sidebar, a picked chip's ring.
    pub const TOOL_PICKED: f32 = 0.14;
    pub const ROW_HOVER: f32 = 0.075;
    pub const NAV_HOVER: f32 = 0.045;
    /// A hovered tool in the column: under the tool in hand's light face by far.
    pub const TOOL_HOVER: f32 = 0.06;
    pub const CHIP_RING: f32 = 0.10;
    /// Chips and keycaps, solid (Tertiary: they never take the desktop's colour through the
    /// glass): an idle chip, a hovered one a small step up, a picked one well clear of both
    /// (measured on live shots, 2026-11-26), and a keycap's face.
    pub const CHIP_IDLE: u32 = 0x1f1f22;
    pub const CHIP_HOVER: u32 = 0x28282c;
    /// The same chips on a raised panel (the tray's sections), each a step above the panel
    /// as the plain ones are above the glass.
    pub const PANEL_CHIP_IDLE: u32 = 0x252528;
    pub const PANEL_CHIP_HOVER: u32 = 0x2f2f33;
    pub const CHIP_PICKED: u32 = 0x46464a;
    pub const KEY_FACE: u32 = 0x232327;

    /// Secondary glass's top edge at its middle: the tray menu, then the overlay's bars.
    pub const MENU_EDGE: f32 = 0.10;
    pub const BAR_EDGE: f32 = 0.07;
    /// Windows 11's rounded corner (DWM), which no window line may run into.
    pub const DWM_CORNER: f32 = 8.0;

    /// A floating surface's shadow over a capture: black at this alpha, blurred, dropped.
    pub const DROP_ALPHA: f32 = 0.55;
    pub const DROP_BLUR: f32 = 50.0;
    pub const DROP_Y: i32 = 18;

    /// Recording: the semantic red (the dot, Stop), the pause mark (a heading's grey, well
    /// under the label's white), the sound line.
    pub const REC_RED: u32 = super::DANGER;
    pub const REC_PAUSED: u32 = super::HEADING;
    pub const REC_SOUND: u32 = super::TEXT_2;

    // Settings' refinement (Brandon's brief, 2026-11-28, section 12): each value the brief asks
    // to tune on its own, kept here so Flashrail's pinned tokens above stay as they are.

    /// The brief's base glass tint (Flashrail's canvas) and its secondary one (an open list).
    pub const BASE_TINT: u32 = super::CANVAS;
    pub const SECONDARY_TINT: u32 = 0x141416;
    /// The larger windows' glass opacity over their backdrop (Settings, Welcome and the
    /// dialogs), apart from the tray's [`GLASS_OPACITY`]. Measured live 2026-11-28 on Settings
    /// over a half-white, half-black desktop: on the system backdrop 0.90 left the glass 9
    /// levels apart over the halves (flat charcoal), 0.82 16 levels and 0.76 22 (the white side
    /// turning grey), and every one went flat while the window was not active; on the plain
    /// blur 0.88 is 26 levels apart (#232325 over white, #09090B over black) and stays glass
    /// when the window is not active.
    pub const WINDOW_OPACITY: f32 = 0.88;
    /// The window glass (Primary: Settings, Welcome, the dialogs): the base tint at the
    /// windows' own opacity.
    pub const WINDOW_GLASS: Glass = Glass { tint: BASE_TINT, opacity: WINDOW_OPACITY };
    /// What Windows lays under the window glass: the plain blur, so the desktop's brightness
    /// comes through and the glass never turns flat charcoal when another window is active.
    pub const WINDOW_BACKDROP: crate::look::glass::Backdrop = crate::look::glass::Backdrop::Blur;
    /// How strongly a group's face presents over the backdrop: denser than the glass, so the
    /// desktop shows through it a step less, never opaque.
    pub const GROUP_OPACITY: f32 = 0.94;

    /// A group's surface (the brief's elevated surface), lifted a little at its top and
    /// sunk a little at its foot (white over the glass, added to and taken from its step), and
    /// its ring: quiet sides and foot, a silver top edge.
    pub const GROUP: u32 = 0x1D1D20;
    pub const GROUP_LIFT: f32 = 0.012;
    pub const GROUP_SINK: f32 = 0.004;
    pub const GROUP_RING: (f32, f32) = (0.045, 0.11);

    /// A control's face (a dropdown, a quiet button), hovered, and its ring (sides, top).
    pub const INTERACTIVE: u32 = 0x29292D;
    pub const INTERACTIVE_HOVER: u32 = 0x323236;
    pub const CONTROL_RING: (f32, f32) = (0.04, 0.09);
    /// The words on a control that cannot be used now: a step under [`HINT`], clear of the
    /// face (about 3.2:1 on [`super::ELEVATED`]).
    pub const DISABLED_TEXT: u32 = 0x68686E;

    /// A segmented control's recessed track: its ring (sides, top) and the shadow inside its
    /// top edge (down, blur, black's alpha); the picked segment's satin face, top to bottom,
    /// and its ring (sides, top).
    pub const TRACK_RING: (u32, u32) = (super::BORDER, 0x1E1E21);
    pub const TRACK_SHADOW: (i32, f32, f32) = (1, 2.0, 0.45);
    pub const SEGMENT: (u32, u32) = (0x404045, 0x36363B);
    pub const SEGMENT_RING: (f32, f32) = (0.05, 0.16);

    /// A switch that is on: a mid graphite track under the light knob (Mono); an accent keeps
    /// its own track.
    pub const SWITCH_ON: u32 = 0x56565C;

    /// The picked page in the sidebar: white over the glass, top to bottom, and the top of its
    /// ring (its sides are Flashrail's selected edge); a hovered page is flat [`NAV_HOVER`].
    pub const NAV_PICKED: (f32, f32) = (0.085, 0.065);
    pub const NAV_PICKED_TOP: f32 = 0.09;

    /// An open list (Secondary smoked glass): how far it blurs what is under it, its tint's
    /// strength over that, its ring (sides, top) and its shadow (down, blur, black's alpha).
    pub const POPOVER_BLUR: f32 = 12.0;
    pub const POPOVER_TINT: f32 = 0.92;
    pub const POPOVER_RING: (f32, f32) = (0.07, 0.12);
    pub const POPOVER_SHADOW: (i32, f32, f32) = (12, 24.0, 0.40);

    /// Settings' light (Primary): stronger than Flashrail's launcher, so its grain shows at
    /// the head and is gone a little more than its falloff down.
    pub const PRIMARY_LIGHT: f32 = 0.20;
    pub const PRIMARY_GRAIN: f32 = 0.16;
    pub const PRIMARY_GRAIN_DENSITY: f32 = 0.34;
    /// The main (white) button's prismatic edge: its strongest colour along the lit top, how
    /// far its cool and warm bands are moved apart (each this far, opposite ways), and how far
    /// past the outline they reach, in pixels.
    pub const WHITE_FRINGE: (f32, f32, f32) = (0.55, 0.6, 1.2);
    /// Welcome's grain (Onboarding: the window's light and the pictured selection's light): a
    /// dense, fine grain clearly visible throughout the light, after Brandon's banner (2026-11-28:
    /// at 0.085 and 0.28 it read as smooth at 1x, its spread about 1 level in the frame's haze
    /// and 3 under the window's head).
    pub const ONBOARDING_GRAIN: f32 = 0.16;
    pub const ONBOARDING_GRAIN_DENSITY: f32 = 0.9;
    /// Settings' lower bevel: the reflection's glow (a share of the upper light), and its lit
    /// run's white as a multiple of that share, so the run shows while the glow stays weak.
    pub const PRIMARY_REFLECTION: f32 = 0.24;
    pub const LOWER_RUN: f32 = 1.5;

    /// Corners every control draws with: a dropdown, a quiet button, the main button and a
    /// well; a segment, concentric inside its track.
    pub mod radius {
        pub const CONTROL: f32 = 6.0;
        pub const SEGMENT: f32 = 3.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Snapflare's own tokens have no colour cast and keep their order.
    #[test]
    fn snapflares_own_tokens_stay_monochrome_and_in_order() {
        let lum = |c: u32| ((c >> 16) & 0xFF) + ((c >> 8) & 0xFF) + (c & 0xFF);
        let chroma = |c: u32| {
            let ch = [(c >> 16) & 0xFF, (c >> 8) & 0xFF, c & 0xFF];
            ch.iter().max().unwrap() - ch.iter().min().unwrap()
        };
        for c in [snap::HINT, snap::STEP_IDLE, snap::DISABLED, snap::BLACK_ELEVATED, snap::BLACK_SELECTED, snap::BLACK_BORDER,
                  snap::WINDOW_GLASS.tint, snap::SECONDARY.tint, snap::OVERLAY.tint, snap::BLACK.tint] {
            assert!(chroma(c) <= 6, "{c:06x} has a colour cast");
        }
        // Words: heading over hint over an idle step over disabled.
        assert!(lum(HEADING) > lum(snap::HINT) && lum(snap::HINT) > lum(snap::STEP_IDLE) && lum(snap::STEP_IDLE) > lum(snap::DISABLED));
        // Black's steps: glass under elevated under selected, the border above them.
        assert!(lum(snap::BLACK.tint) < lum(snap::BLACK_ELEVATED) && lum(snap::BLACK_ELEVATED) < lum(snap::BLACK_SELECTED));
        assert!(snap::NAV_HOVER < snap::ROW_HOVER && snap::ROW_HOVER < snap::TOOL_PICKED);
        assert!(snap::BAR_EDGE < snap::MENU_EDGE);
        assert_eq!(snap::REC_RED, DANGER);
        // Settings' refinement: neutral, and each surface a step above the one it sits on:
        // the glass, a group, a control, its hover, the picked segment; the on track between
        // the off well and the knob; disabled words between the old disabled grey and a hint.
        for c in [snap::BASE_TINT, snap::SECONDARY_TINT, snap::GROUP, snap::INTERACTIVE, snap::INTERACTIVE_HOVER,
                  snap::DISABLED_TEXT, snap::TRACK_RING.1, snap::SEGMENT.0, snap::SEGMENT.1, snap::SWITCH_ON] {
            assert!(chroma(c) <= 6, "{c:06x} has a colour cast");
        }
        assert!(lum(snap::BASE_TINT) < lum(snap::SECONDARY_TINT) && lum(snap::SECONDARY_TINT) < lum(snap::GROUP));
        assert!(lum(snap::GROUP) < lum(snap::INTERACTIVE) && lum(snap::INTERACTIVE) < lum(snap::INTERACTIVE_HOVER));
        assert!(lum(snap::INTERACTIVE_HOVER) < lum(snap::SEGMENT.1) && lum(snap::SEGMENT.1) < lum(snap::SEGMENT.0));
        assert!(lum(CANVAS) < lum(snap::SWITCH_ON) && lum(snap::SWITCH_ON) < lum(TEXT));
        assert!(lum(snap::DISABLED) < lum(snap::DISABLED_TEXT) && lum(snap::DISABLED_TEXT) < lum(snap::HINT));
        assert!(snap::WINDOW_GLASS.opacity < snap::GROUP_OPACITY && snap::GROUP_OPACITY < 1.0);
        assert!(snap::GROUP_RING.0 < snap::GROUP_RING.1 && snap::CONTROL_RING.0 < snap::CONTROL_RING.1);
        assert!(snap::NAV_HOVER < snap::NAV_PICKED.1 && snap::NAV_PICKED.1 < snap::NAV_PICKED.0);
        assert!(snap::radius::SEGMENT < snap::radius::CONTROL);
    }

    /// Every shared token equals Flashrail's as of crates/flashrail-native/src/ui at `6929c052`.
    /// The values are copied, so this pins Snapflare's side only: a later change in Flashrail is
    /// not seen here and is re-checked when Snapflare is ported into Flashrail.
    #[test]
    fn the_tokens_are_flashrails() {
        assert_eq!(
            [CANVAS, SURFACE, ELEVATED, SELECTED, BORDER, EDGE_LIT, HEADING, LEGEND, LIGHT_WHITE, BUTTON_HOVER],
            [0x09090b, 0x111113, 0x19191c, 0x242427, 0x2d2d31, 0x3a3a3f, 0x909096, 0xc4c4ca, 0xffffff, 0x2a2a2e]
        );
        assert_eq!([TEXT, TEXT_2, INFO_TEXT, DANGER, DANGER_TEXT], [0xf2f2f4, 0xa8a8ae, 0xd8d8dc, 0xef4444, 0xfca5a5]);
        assert_eq!(FRINGE, [0x7fe7ff, 0xb79cff, 0xff7ad9, 0xffc46b, 0xff7a66]);
        assert_eq!([radius::ROW, radius::TILE, radius::POPOVER, radius::KEY], [6.0, 6.0, 10.0, 4.0]);
        assert_eq!(GLASS.map(|g| (g.tint, g.opacity)), [(0x111113, 0.86), (0x0e0e10, 0.90), (0x0b0b0d, 0.94)]);
        assert_eq!(
            LIGHT.map(|l| (l.intensity, l.position, l.spread, l.falloff)),
            [(0.07, 0.5, 150.0, 110.0), (0.11, 0.5, 200.0, 120.0), (0.17, 0.5, 250.0, 135.0)]
        );
        let m = MATERIAL;
        assert_eq!((m.glass, m.light), (GLASS[1], LIGHT[2]));
        assert_eq!(
            [m.bottom_reflection, m.grain_scale, m.grain_intensity, m.grain_density, m.spectral_intensity,
             m.spectral_spread, m.bevel_thickness, m.selected_opacity, m.selected_edge],
            [0.48, 1.0, 0.07, 0.24, 0.32, 56.0, 1.0, 0.075, 0.06]
        );
    }
}
