//! The surfaces the approved boards name, each built from its CSS and kept
//! in a window's [`Cache`] by [`Key`]. Labels and icons are drawn live on
//! top; a sprite only ever holds a surface.

use std::sync::Arc;

use super::paint::{self, BoxSpec, Cache, Mask, Rgba, Sprite};
use super::{Look, Scheme};

/// A widget's pointer state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum State {
    Rest,
    Hover,
    Pressed,
    Disabled,
}

/// Everything that decides how a surface looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Key {
    /// A group's surface on the glass whose tint is `on` (the window's own: Settings, Welcome
    /// and the dialogs lie on [`Look::glass`], the tray on [`Look::menu_glass`]).
    Tile { w: i32, h: i32, on: u32 },
    Slab { w: i32, h: i32 },
    Ghost { w: i32, h: i32, state: State },
    White { w: i32, h: i32, state: State },
    Key { w: i32, h: i32, small: bool },
    Chip { w: i32, h: i32, picked: bool, state: State },
    /// A chip on a raised panel: the same, its idle and hovered fills a step lighter.
    PanelChip { w: i32, h: i32, picked: bool, state: State },
    SwitchTrack { on: bool },
    Knob { on: bool },
    Well { w: i32, h: i32 },
    /// A segmented control's recessed track.
    Track { w: i32, h: i32 },
    Segment { w: i32, h: i32 },
    Swatch { scheme: Scheme, picked: bool, hover: bool },
    FocusRing { w: i32, h: i32, r: i32 },
}

/// A sprite cache keyed by surface and look.
pub type Sprites = Cache<(Key, Look)>;

/// The surface for `key` in `look`, from the cache. Sizes below 1 px are
/// drawn at 1 px (a squeezed layout never makes a negative sprite).
pub fn sprite(cache: &mut Sprites, key: Key, look: Look) -> Arc<Sprite> {
    let key = sane(key);
    let k = cache.k();
    cache.get(&(key, look), || build(key, look, k))
}

fn sane(key: Key) -> Key {
    let d = |v: i32| v.clamp(1, 8192);
    match key {
        Key::Tile { w, h, on } => Key::Tile { w: d(w), h: d(h), on },
        Key::Slab { w, h } => Key::Slab { w: d(w), h: d(h) },
        Key::Ghost { w, h, state } => Key::Ghost { w: d(w), h: d(h), state },
        Key::White { w, h, state } => Key::White { w: d(w), h: d(h), state },
        Key::Key { w, h, small } => Key::Key { w: d(w), h: d(h), small },
        Key::Chip { w, h, picked, state } => Key::Chip { w: d(w), h: d(h), picked, state },
        Key::PanelChip { w, h, picked, state } => Key::PanelChip { w: d(w), h: d(h), picked, state },
        Key::Well { w, h } => Key::Well { w: d(w), h: d(h) },
        Key::Track { w, h } => Key::Track { w: d(w), h: d(h) },
        Key::Segment { w, h } => Key::Segment { w: d(w), h: d(h) },
        Key::FocusRing { w, h, r } => Key::FocusRing { w: d(w), h: d(h), r: r.clamp(0, 64) },
        k => k,
    }
}

fn w(a: f32) -> Rgba { Rgba::white(a) }
fn hex(c: u32) -> Rgba { Rgba::hex(c) }

/// A raised step as white laid over the glass: how much white lands the
/// glass's `tint` on `step`, so the step stays as see-through as the glass
/// and lets the window's light pass (Flashrail's `step`). `tint` is the
/// glass the step is drawn on: white over a lighter one lands lighter.
fn over_glass(tint: u32, step: u32) -> f32 {
    let (g, s) = ((tint & 0xFF) as f32, (step & 0xFF) as f32);
    ((s - g) / (255.0 - g)).clamp(0.0, 1.0)
}

fn build(key: Key, look: Look, k: f32) -> Sprite {
    use super::spectral::{self as sp, snap};
    let boxed = |w: f32, h: f32, r: f32, top: Rgba, bottom: Rgba| BoxSpec::new(w, h, r, top, bottom).at(k);
    match key {
        // A group's surface: a layer of denser smoked graphite (brief
        // 2026-11-28, section 7): white over the glass, a little brighter at
        // its top than its foot, in a thin ring that is quiet on its sides and
        // foot and catches a silver edge along its top. Smooth, no inner
        // shadow and no light of its own (the window's light passes under it).
        Key::Tile { w: bw, h: bh, on } => {
            let step = over_glass(on, if look.black() { look.elevated() } else { snap::GROUP });
            let (top, foot) = (w(step + snap::GROUP_LIFT), w((step - snap::GROUP_SINK).max(0.0)));
            let mut s = boxed(bw as f32, bh as f32, super::radius::TILE, top, foot);
            s.border = Some((w(snap::GROUP_RING.0), w(snap::GROUP_RING.1)));
            s.render()
        }
        // A hovered row is Flashrail's slab, flat.
        Key::Slab { w: bw, h: bh } => {
            boxed(bw as f32, bh as f32, super::radius::ROW, w(snap::ROW_HOVER), w(snap::ROW_HOVER)).render()
        }
        // A quiet button or dropdown: smooth graphite with a subtle edge, lit a
        // little along its top (brief, section 9), hovered a step lighter,
        // pressed a step down. Disabled, it sinks to the raised step with no
        // edge, so it reads as there but resting.
        Key::Ghost { w: bw, h: bh, state } => {
            let fill = match state {
                State::Hover => snap::INTERACTIVE_HOVER,
                State::Pressed => look.selected(),
                State::Rest => snap::INTERACTIVE,
                State::Disabled => look.elevated(),
            };
            let mut s = boxed(bw as f32, bh as f32, snap::radius::CONTROL, hex(fill), hex(fill));
            if state != State::Disabled { s.border = Some((w(snap::CONTROL_RING.0), w(snap::CONTROL_RING.1))); }
            s.render()
        }
        Key::White { w: bw, h: bh, state } => white(bw, bh, state, look.scheme, snap::radius::CONTROL, k),
        // Flashrail's quiet cap: a solid graphite face inside the border's
        // ring, lit along its top, no drop or gradient. Opaque (Tertiary):
        // it never takes the colour of what is behind the glass.
        Key::Key { w: bw, h: bh, .. } => {
            let face = hex(snap::KEY_FACE);
            let mut s = boxed(bw as f32, bh as f32, super::radius::KEY, face, face);
            s.border = Some((hex(look.border()), hex(sp::EDGE_LIT)));
            s.render()
        }
        // Idle chips are a solid graphite step; hover lifts the fill only; a
        // picked chip is a lighter grey in a fine white ring, unmistakable at
        // a glance; disabled, a picked chip keeps its fill at 60 % and an
        // unpicked one has none. All opaque and neutral (Tertiary).
        Key::Chip { w: bw, h: bh, picked, state } => chip(bw, bh, picked, state, (snap::CHIP_IDLE, snap::CHIP_HOVER), k),
        Key::PanelChip { w: bw, h: bh, picked, state } => chip(bw, bh, picked, state, (snap::PANEL_CHIP_IDLE, snap::PANEL_CHIP_HOVER), k),
        // On (Mono): an understated graphite track under the light knob, so
        // the knob, not the track, says on (brief 2026-11-28, section 9); an
        // accent keeps its own track. Off: a well of the canvas inside the
        // border's ring under a grey knob.
        Key::SwitchTrack { on } => {
            if on {
                let face = if look.scheme == Scheme::Mono { snap::SWITCH_ON } else { look.scheme.white_stops().0 };
                boxed(38.0, 22.0, 11.0, hex(face), hex(face)).render()
            } else {
                let well = if look.black() { 0x030304 } else { sp::CANVAS };
                let mut s = boxed(38.0, 22.0, 11.0, hex(well), hex(well));
                s.border = Some((hex(look.border()), hex(look.border())));
                s.render()
            }
        }
        // Flat: the primary ink on Mono's lit track (the surface on an
        // accent's), the heading's grey off.
        Key::Knob { on } => {
            let fill = match (on, look.scheme) { (true, Scheme::Mono) => sp::TEXT, (true, _) => sp::SURFACE, _ => sp::HEADING };
            // The track's device height less an equal inset above and below
            // ([`knob_place`]): 16 at 100 %, 23 at 150 % (5 px each side of 33).
            let side = knob_side(k) as f32 / k;
            boxed(side, side, side / 2.0, hex(fill), hex(fill)).render()
        }
        // An input: darker than its row, inside the border's ring.
        Key::Well { w: bw, h: bh } => {
            let well = if look.black() { 0x030304 } else { sp::CANVAS };
            let mut s = boxed(bw as f32, bh as f32, snap::radius::CONTROL, hex(well), hex(well));
            s.border = Some((hex(look.border()), hex(look.border())));
            s.render()
        }
        // A segmented control's track: the well recessed, a shade darker along
        // its foot and shadowed just inside its top (brief, section 8).
        Key::Track { w: bw, h: bh } => {
            let well = if look.black() { 0x030304 } else { sp::CANVAS };
            let mut s = boxed(bw as f32, bh as f32, snap::radius::CONTROL, hex(well), hex(well));
            let (side, top) = if look.black() { (look.border(), look.border()) } else { snap::TRACK_RING };
            s.border = Some((hex(side), hex(top)));
            let (down, blur, shade) = snap::TRACK_SHADOW;
            s.inset_shadow = Some((down, blur, Rgba::black(shade)));
            s.render()
        }
        // The picked segment: satin graphite, an even fall from its top to its
        // foot, with a fine edge lit along its top; concentric in its track.
        Key::Segment { w: bw, h: bh } => {
            let (top, foot) = snap::SEGMENT;
            let mut s = boxed(bw as f32, bh as f32, snap::radius::SEGMENT, hex(top), hex(foot));
            s.border = Some((w(snap::SEGMENT_RING.0), w(snap::SEGMENT_RING.1)));
            s.render()
        }
        Key::Swatch { scheme, picked, hover } => {
            let pad = 4;
            let size = 22 + 2 * pad as usize;
            let dot = Mask::rrect_at(k, size, size, (pad as f32, pad as f32, 22.0, 22.0), 11.0);
            let mut s = Sprite::new_like(&dot, pad, pad);
            // Mono's swatch is a flat light disc, like every accent's.
            let c = hex(scheme.accent());
            s.paint(&dot, &move |_, _| c);
            if picked || hover {
                let (gap, width, color) = if picked { (2.0, 1.5, hex(sp::TEXT)) } else { (2.0, 1.0, w(0.25)) };
                let o = pad as f32 - gap - width;
                let outer = Mask::rrect_at(k, size, size, (o, o, 22.0 + 2.0 * (gap + width), 22.0 + 2.0 * (gap + width)), 11.0 + gap + width);
                let inner = Mask::rrect_at(k, size, size, (o + width, o + width, 22.0 + 2.0 * gap, 22.0 + 2.0 * gap), 11.0 + gap);
                s.paint(&outer.minus(&inner), &move |_, _| color);
            }
            s
        }
        Key::FocusRing { w: bw, h: bh, r } => {
            let pad = 4;
            let (sw, sh) = (bw as usize + 2 * pad, bh as usize + 2 * pad);
            let o = pad as f32 - 3.0;
            // The ring a hairline wide, 2 px outside the control at any scale.
            let line = paint::hair(k) / k;
            let outer = Mask::rrect_at(k, sw, sh, (o, o, bw as f32 + 6.0, bh as f32 + 6.0), r as f32 + 3.0);
            let inner = Mask::rrect_at(k, sw, sh, (o + line, o + line, bw as f32 + 6.0 - 2.0 * line, bh as f32 + 6.0 - 2.0 * line), r as f32 + 3.0 - line);
            let mut s = Sprite::new_like(&outer, pad as i32, pad as i32);
            s.paint(&outer.minus(&inner), &|_, _| w(0.35));
            s
        }
    }
}

/// The switch knob's inset in its 38 x 22 track, in device pixels at `k`.
fn knob_inset(k: f32) -> i32 { snapflare_core::dpi::to_device(3.0, k) }

/// The switch knob's side in device pixels at `k`: the track's height less
/// its inset on both sides, so it sits exactly centred down the track.
fn knob_side(k: f32) -> i32 { snapflare_core::dpi::to_device(22.0, k) - 2 * knob_inset(k) }

/// Where the knob goes in a switch's track, in device pixels from the
/// track's corner: the same inset from the end it rests at as above and
/// below it (at 100 %, 19 or 3 across and 3 down).
pub fn knob_place(on: bool, k: f32) -> (i32, i32) {
    let inset = knob_inset(k);
    (if on { snapflare_core::dpi::to_device(38.0, k) - inset - knob_side(k) } else { inset }, inset)
}

/// A chip `bw` by `bh`, with its idle and hovered fills `(idle, hover)`, made at `k`.
fn chip(bw: i32, bh: i32, picked: bool, state: State, (idle, hover): (u32, u32), k: f32) -> Sprite {
    use super::spectral::snap;
    let (bw, bh) = (bw as f32, bh as f32);
    if picked {
        let face = hex(snap::CHIP_PICKED);
        let mut s = BoxSpec::new(bw, bh, super::radius::KEY, face, face).at(k);
        s.border = Some((w(snap::CHIP_RING), w(snap::CHIP_RING)));
        let mut sprite = s.render();
        if state == State::Disabled { for p in sprite.px.iter_mut() { for v in p.iter_mut() { *v *= 0.6; } } }
        return sprite;
    }
    match state {
        State::Disabled => Sprite { k, ..Sprite::new(1, 1, 0, 0) },
        State::Hover => BoxSpec::new(bw, bh, super::radius::KEY, hex(hover), hex(hover)).at(k).render(),
        _ => BoxSpec::new(bw, bh, super::radius::KEY, hex(idle), hex(idle)).at(k).render(),
    }
}

/// The main button (Copy, Update now, Get started, the tool in hand): a
/// smooth, flat face in Spectral's primary ink (or the accent's), hovered to
/// full white, pressed down to the legend's grey; no grain, gradient or
/// shadow. A Mono face that can be used wears [`prism`]: a clean silver edge
/// that turns into the spectrum at the top right corner, where the spectrum
/// also fades into the face; an accent's face and a disabled one have none.
/// `r`: its corners.
fn white(bw: i32, bh: i32, state: State, scheme: Scheme, r: f32, k: f32) -> Sprite {
    let p = FRINGE_ROOM;
    let m = Mask::rrect_at(k, (bw + 2 * p) as usize, (bh + 2 * p) as usize, (p as f32, p as f32, bw as f32, bh as f32), r);
    let mut s = Sprite::new_like(&m, p, p);
    let lit = scheme == Scheme::Mono && state != State::Disabled;
    let (face, _) = scheme.white_stops();
    let fill = match (scheme, state) {
        (Scheme::Mono, State::Hover) => super::spectral::LIGHT_WHITE,
        (Scheme::Mono, State::Pressed) => super::spectral::LEGEND,
        (s, State::Hover) => super::lift_white(s.accent(), 0.35),
        (s, State::Pressed) => super::lift_white(s.accent(), 0.05),
        _ => face,
    };
    let c = hex(fill);
    s.paint(&m, &move |_, _| c);
    if lit { prism(&mut s, &m, bw, bh, r, true); }
    if state == State::Disabled {
        for p in s.px.iter_mut() { for v in p.iter_mut() { *v *= 0.4; } }
    }
    s
}

/// The main button's edge (Brandon 2026-11-29, picking "I bold edge" from the
/// outline renders): painted into `s` over and around the face `face` (its
/// mask, `bw` by `bh` at [`FRINGE_ROOM`], corners `r`, at the mask's scale).
/// From the top right corner the spectrum runs across the quarter turn (cyan
/// along the top into amber down the side), laid over the face strongest at
/// the corner and gone a little past its middle; around the face a clean
/// silver edge, two hairlines wide (`bold`, else one), turns into the same
/// spectrum toward the corner, so the outline is one line that changes
/// colour.
fn prism(s: &mut Sprite, face: &Mask, bw: i32, bh: i32, r: f32, bold: bool) {
    let k = face.k;
    let reach = prism_reach(bw, bh, k);
    s.paint(face, &|x, y| { let (c, f) = prism_at(bw, k, x, y, reach); Rgba::hexa(c, 0.55 * f) });
    prism_edge(s, face, bw, bh, r, if bold { 2.0 } else { 1.0 });
}

/// How far from the top right corner the prism's spectrum reaches over a
/// `bw` by `bh` face, in the mask's pixels at `k`.
fn prism_reach(bw: i32, bh: i32, k: f32) -> f32 { (bh as f32 * k * 1.1).min(bw as f32 * k * 0.7).max(1.0) }

/// The prism's colour at the mask pixel `(x, y)` of a face `bw` wide at
/// [`FRINGE_ROOM`]: the spectrum across the quarter turn about the top right
/// corner, and how strongly it shows there (gone at `reach`).
fn prism_at(bw: i32, k: f32, x: usize, y: usize, reach: f32) -> (u32, f32) {
    let pk = FRINGE_ROOM as f32 * k;
    let (qx, qy) = (pk + bw as f32 * k, pk);
    let (dx, dy) = (qx - (x as f32 + 0.5), (y as f32 + 0.5) - qy);
    let t = dy.max(0.0).atan2(dx.max(0.0)) / std::f32::consts::FRAC_PI_2;
    let fade = (1.0 - (dx * dx + dy * dy).sqrt() / reach).clamp(0.0, 1.0);
    (spectrum_loop(0.05 + 0.7 * t), fade * fade)
}

/// [`prism`]'s clean silver edge alone, `hairs` hairlines wide, turning
/// spectral toward the top right corner.
fn prism_edge(s: &mut Sprite, face: &Mask, bw: i32, bh: i32, r: f32, hairs: f32) {
    const SILVER: u32 = 0xC4C4CA;
    let k = face.k;
    let (pk, bwk, bhk) = (FRINGE_ROOM as f32 * k, bw as f32 * k, bh as f32 * k);
    let reach = prism_reach(bw, bh, k) * 2.2;
    let width = paint::hair(k) * hairs;
    let mut ring = Mask::rrect(s.w, s.h, (pk - width, pk - width, bwk + 2.0 * width, bhk + 2.0 * width), r * k + width);
    ring.k = k;
    let ring = ring.minus(face);
    s.paint(&ring, &|x, y| {
        let (c, f) = prism_at(bw, k, x, y, reach);
        Rgba::hex(snapflare_core::pixels::mix(SILVER, c, (f.sqrt() * 255.0).round() as u32))
    });
}

/// The value a slider shows above its thumb while it is dragged (Brandon
/// 2026-11-29, slider B): a graphite pill `bw` by `bh` (the overlay glass's
/// own colour, nearly opaque so it reads over any picture) in the white
/// buttons' silver edge turning spectral at its top right corner. Its box's
/// top left is [`FRINGE_ROOM`] in.
pub(crate) fn value_bubble(bw: i32, bh: i32, k: f32) -> Sprite {
    let p = FRINGE_ROOM;
    let r = bh as f32 / 2.0;
    let m = Mask::rrect_at(k, (bw + 2 * p) as usize, (bh + 2 * p) as usize, (p as f32, p as f32, bw as f32, bh as f32), r);
    let mut s = Sprite::new_like(&m, p, p);
    let face = Rgba::hexa(super::spectral::snap::OVERLAY_TINT, 0.94);
    s.paint(&m, &move |_, _| face);
    prism_edge(&mut s, &m, bw, bh, r, 1.5);
    s
}

/// The spectrum (Spectral's fringe stops, in a loop) at `t` in 0..1.
pub(crate) fn spectrum_loop(t: f32) -> u32 {
    use super::spectral::FRINGE;
    let n = FRINGE.len() as f32;
    let at = t.rem_euclid(1.0) * n;
    let i = at.floor() as usize % FRINGE.len();
    snapflare_core::pixels::mix(FRINGE[i], FRINGE[(i + 1) % FRINGE.len()], ((at - at.floor()) * 255.0).round() as u32)
}

/// Room around the main button's face for its edge, in pixels.
const FRINGE_ROOM: i32 = 3;

/// The main button's prismatic edge (Brandon 2026-11-28: the rainbow fringe on
/// the white buttons), painted into `s` around the face `face` (its mask,
/// `bw` by `bh` at [`FRINGE_ROOM`], corners `r`): a cool band (cyan into
/// violet, left to right) and a warm one (magenta into amber) hugging the
/// outline just outside it, each the outline grown by the reach and moved
/// by the shift, the cool one up and left, the warm one down and right, so
/// each side shows the split in its own order, as white light refracts at a
/// glass edge. Strongest along the lit top, falling away down the sides to
/// nothing at the foot; never on the face.
/// (Replaced on the buttons by [`prism`] 2026-11-29; kept for the outline
/// renders' "today" row.)
#[cfg(test)]
fn fringe(s: &mut Sprite, face: &Mask, bw: i32, bh: i32, r: f32) {
    use super::spectral::{snap, FRINGE};
    use snapflare_core::pixels::mix;
    let (peak, shift, reach) = snap::WHITE_FRINGE;
    // Worked in the sprite's device pixels: the face, the reach and the shift
    // all `k` times their logical size.
    let k = face.k;
    let p = FRINGE_ROOM as f32 * k;
    let (bwk, bhk) = (bw as f32 * k, bh as f32 * k);
    let (reach, shift) = (reach * k, shift * k);
    let band = |d: f32| {
        let mut m = Mask::rrect(s.w, s.h, (p - reach + d, p - reach + d, bwk + 2.0 * reach, bhk + 2.0 * reach), r * k + reach);
        m.k = k;
        m.minus(face)
    };
    let (cool, warm) = (band(-shift), band(shift));
    let across = move |x: usize| (((x as f32 + 0.5 - p) / bwk.max(1.0)).clamp(0.0, 1.0) * 255.0).round() as u32;
    let fall = move |y: usize| peak * (1.0 - ((y as f32 + 0.5 - p) / bhk.max(1.0)).clamp(0.0, 1.0)).powi(2);
    s.paint(&cool, &|x, y| Rgba::hexa(mix(FRINGE[0], FRINGE[1], across(x)), fall(y)));
    s.paint(&warm, &|x, y| Rgba::hexa(mix(FRINGE[2], FRINGE[3], across(x)), fall(y)));
}

/// Outline styles for the white buttons, rendered side by side for Brandon
/// to pick from (2026-11-29: "a sleeker rainbow type outline thing for the
/// white buttons"); the buttons keep [`fringe`] until one is chosen.
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outline {
    /// Today's split bands.
    Split,
    /// A crisp hairline ring, the spectrum running once round it.
    Ring,
    /// The same ring lit along the top, fading out down the sides.
    LitTop,
    /// A ring a step wider with a soft glow of the spectrum outside it.
    Halo,
    /// The ring two hairlines wide, at full strength.
    Bold,
    /// The spectrum in the face's top right corner, fading into the white
    /// (Brandon: "to right corner of buttons, fading into the white").
    Corner,
    /// The corner's sheen with the edge lit there too, both fading away
    /// from it along the top and down the side.
    CornerRing,
    /// The corner's sheen inside a clean border all round that turns into
    /// the spectrum at the corner (Brandon: "a nice clean border that
    /// becomes rainbow"), a hairline wide or (`true`) two.
    CleanEdge(bool),
}

/// The main button's face, `bw` by `bh` at `k`, in `outline` instead of the
/// split fringe (Mono, at rest), for the outline renders.
#[cfg(test)]
pub(crate) fn white_with(bw: i32, bh: i32, k: f32, outline: Outline) -> Sprite {
    use super::spectral::snap;
    let p = FRINGE_ROOM;
    let r = snap::radius::CONTROL;
    let m = Mask::rrect_at(k, (bw + 2 * p) as usize, (bh + 2 * p) as usize, (p as f32, p as f32, bw as f32, bh as f32), r);
    let mut s = Sprite::new_like(&m, p, p);
    let (pk, bwk, bhk) = (p as f32 * k, bw as f32 * k, bh as f32 * k);
    let (cx, cy) = (pk + bwk / 2.0, pk + bhk / 2.0);
    // Round the outline: the angle about the middle on the box squared up.
    let round = move |x: usize, y: usize| {
        let (dx, dy) = ((x as f32 + 0.5 - cx) / bwk.max(1.0), (y as f32 + 0.5 - cy) / bhk.max(1.0));
        (dy.atan2(dx) / std::f32::consts::TAU + 0.625).rem_euclid(1.0)
    };
    let (sw, sh) = (s.w, s.h);
    let ring = |width: f32| {
        let mut g = Mask::rrect(sw, sh, (pk - width, pk - width, bwk + 2.0 * width, bhk + 2.0 * width), r * k + width);
        g.k = k;
        g.minus(&m)
    };
    let line = paint::hair(k);
    match outline {
        Outline::Split => fringe(&mut s, &m, bw, bh, r),
        Outline::Ring => { let g = ring(line); s.paint(&g, &|x, y| Rgba::hexa(spectrum_loop(round(x, y)), 0.9)); }
        Outline::Bold => { let g = ring(2.0 * line); s.paint(&g, &|x, y| Rgba::hexa(spectrum_loop(round(x, y)), 1.0)); }
        Outline::Corner | Outline::CornerRing | Outline::CleanEdge(_) => {}
        Outline::LitTop => {
            let g = ring(line);
            let fall = move |y: usize| (1.0 - ((y as f32 + 0.5 - pk) / (bhk * 0.75).max(1.0)).clamp(0.0, 1.0)).powf(1.5);
            s.paint(&g, &|x, y| Rgba::hexa(spectrum_loop((x as f32 + 0.5 - pk) / bwk.max(1.0) * 0.8), 0.95 * fall(y)));
        }
        Outline::Halo => {
            let glow = ring(2.5 * k).blurred(1.5 * k);
            s.paint(&glow, &|x, y| Rgba::hexa(spectrum_loop(round(x, y)), 0.35));
            let g = ring(line);
            s.paint(&g, &|x, y| Rgba::hexa(spectrum_loop(round(x, y)), 0.85));
        }
    }
    let c = hex(Scheme::Mono.white_stops().0);
    s.paint(&m, &move |_, _| c);
    if let Outline::CleanEdge(bold) = outline { prism(&mut s, &m, bw, bh, r, bold); }
    if matches!(outline, Outline::Corner | Outline::CornerRing) {
        // From the top right corner: the spectrum across the quarter turn
        // (cyan along the top into amber down the side), strongest at the
        // corner and gone a little past the middle of the face.
        let (qx, qy) = (pk + bwk, pk);
        let reach = (bhk * 1.1).min(bwk * 0.7).max(1.0);
        let at = move |x: usize, y: usize, reach: f32| {
            let (dx, dy) = (qx - (x as f32 + 0.5), (y as f32 + 0.5) - qy);
            let t = dy.max(0.0).atan2(dx.max(0.0)) / std::f32::consts::FRAC_PI_2;
            let fade = (1.0 - (dx * dx + dy * dy).sqrt() / reach).clamp(0.0, 1.0);
            (spectrum_loop(0.05 + 0.7 * t), fade * fade)
        };
        s.paint(&m, &|x, y| { let (c, f) = at(x, y, reach); Rgba::hexa(c, 0.55 * f) });
        if outline == Outline::CornerRing {
            let g = ring(2.0 * line);
            s.paint(&g, &|x, y| { let (c, f) = at(x, y, reach * 1.8); Rgba::hexa(c, f.sqrt()) });
        }
    }
    s
}

/// How strongly a control that does not apply now is drawn.
pub const DIM: f32 = 0.45;

/// A segmented control's words.
pub fn segment_style() -> snapflare_core::text::ui::Style {
    snapflare_core::text::ui::Style::new(12.5, snapflare_core::text::ui::Weight::Medium)
}

/// A segmented control for `words`, right-aligned to `right` and centered
/// on `mid`: its 34 px well, then each 26 px segment, sized to its word,
/// 4 px inside the well. As `(x, y, w, h)`.
#[allow(clippy::type_complexity)]
pub fn segment_rects(words: &[&str], right: i32, mid: i32) -> ((i32, i32, i32, i32), Vec<(i32, i32, i32, i32)>) {
    let widths: Vec<i32> = words.iter().map(|w| snapflare_core::text::ui::width(w, segment_style()).ceil() as i32 + 28).collect();
    let well_w = widths.iter().sum::<i32>() + 8;
    let well = (right - well_w, mid - 17, well_w, 34);
    let mut x = well.0 + 4;
    let segs = widths.iter().map(|w| { let r = (x, well.1 + 4, *w, 26); x += w; r }).collect();
    (well, segs)
}

/// A segmented control (Settings' and the Convert dialogs'), laid out as
/// [`segment_rects`]: the well, the picked segment's face, and each word,
/// in the primary ink when picked or hovered and the idle nav ink
/// otherwise. `off`: it does not apply now, so it keeps its choice
/// readable a step down. Returns the segments.
#[allow(clippy::too_many_arguments)]
pub fn segmented(
    out: &mut dyn snapflare_core::pixels::PixelWriter,
    cache: &mut Sprites,
    look: Look,
    right: i32,
    mid: i32,
    words: &[&str],
    picked: usize,
    hover: Option<usize>,
    off: bool,
) -> Vec<(i32, i32, i32, i32)> {
    use snapflare_core::text::ui::{self, Curve};
    use super::text;
    let fade = if off { DIM } else { 1.0 };
    let (well, segs) = segment_rects(words, right, mid);
    paint::blit(out, &sprite(cache, Key::Track { w: well.2, h: 34 }, look), well.0, well.1, fade);
    for (i, (r, word)) in segs.iter().zip(words).enumerate() {
        let is_picked = i == picked;
        if is_picked { paint::blit(out, &sprite(cache, Key::Segment { w: r.2, h: r.3 }, look), r.0, r.1, fade); }
        let color = if off && is_picked { text::HINT } else if off { text::DISABLED }
            else if is_picked || hover == Some(i) { text::PRIMARY } else { text::NAV_IDLE };
        let style = segment_style();
        let w = ui::width(word, style);
        let top = r.1 + ((r.3 as f32 - ui::line_height(style)) / 2.0).round() as i32;
        ui::draw_top(out, r.0 as f32 + ((r.2 as f32 - w) / 2.0).round(), top, word, style, color, Curve::Light);
    }
    segs
}


#[cfg(test)]
mod tests {
    use super::*;

    fn rel_lum(r: f32, g: f32, b: f32) -> f32 {
        let f = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b)
    }

    #[test]
    fn label_text_on_every_white_button_reads_at_4_5_to_1() {
        for scheme in Scheme::ALL {
            let ink = super::super::Look { scheme, background: super::super::Background::Soft }.scheme.on_white();
            let ink_l = rel_lum(((ink >> 16) & 0xFF) as f32 / 255.0, ((ink >> 8) & 0xFF) as f32 / 255.0, (ink & 0xFF) as f32 / 255.0);
            // The boards' white buttons at their sizes, each label's own box
            // (centered, 16 px in, cap height around the middle).
            for (label, bh) in [("Update now", 32), ("Copy", 34), ("Get started", 40), ("Next", 40)] {
                let style = snapflare_core::text::ui::Style::new(13.0, snapflare_core::text::ui::Weight::SemiBold);
                let tw = snapflare_core::text::ui::width(label, style).ceil() as usize;
                let bw = tw as i32 + 32;
                for state in [State::Rest, State::Hover, State::Pressed] {
                    let s = white(bw, bh, state, scheme, 7.0, 1.0);
                    let mut lums: Vec<f32> = Vec::new();
                    let mid = bh as usize / 2;
                    for y in mid - 5..mid + 5 { for x in 16..16 + tw {
                        let [r, g, b, a] = s.px[y * s.w + x];
                        lums.push(rel_lum(r / a.max(1e-6), g / a.max(1e-6), b / a.max(1e-6)));
                    } }
                    lums.sort_by(|a, b| a.partial_cmp(b).unwrap());
                    let p1 = lums[lums.len() / 100];
                    let ratio = (p1 + 0.05) / (ink_l + 0.05);
                    assert!(ratio >= 4.5, "{scheme:?} {label} {state:?}: darkest 1 % only {ratio:.2}:1");
                }
            }
            // And the fill alone, grain aside: its darkest stop.
            let (_, bottom) = scheme.white_stops();
            let f = |c: u32, s: u32| ((c >> s) & 0xFF) as f32 / 255.0;
            let l = rel_lum(f(bottom, 16), f(bottom, 8), f(bottom, 0));
            assert!((l + 0.05) / (ink_l + 0.05) >= 4.5, "{scheme:?}: the fill itself");
        }
    }

    /// The middle pixel's colour of a sprite (straight, 0 to 255 per channel), and its
    /// brightness as the sum of the three.
    fn middle(s: &Sprite) -> ([f32; 3], f32) {
        let [r, g, b, a] = s.px[(s.oy as usize + 3) * s.w + s.ox as usize + 3];
        let c = [r / a.max(1e-6) * 255.0, g / a.max(1e-6) * 255.0, b / a.max(1e-6) * 255.0];
        (c, (c[0] + c[1] + c[2]) * a)
    }

    /// A picked chip is unmistakable: the step from rest to hover is under half the step from
    /// hover to picked, and while disabled a picked chip stays brighter than an unpicked one.
    #[test]
    fn a_picked_chip_stands_well_clear_of_a_hovered_one() {
        let look = super::super::Look::EDITOR;
        let chip = |picked, state| build(Key::Chip { w: 60, h: 24, picked, state }, look, 1.0);
        let (rest, hover, picked) = (middle(&chip(false, State::Rest)).1, middle(&chip(false, State::Hover)).1, middle(&chip(true, State::Rest)).1);
        assert!(rest < hover && hover < picked);
        assert!(2.0 * (hover - rest) < picked - hover, "rest {rest}, hover {hover}, picked {picked}");
        // On a raised panel: each idle and hovered fill a step above the plain one, the same
        // picked chip, and still well clear of hover.
        let panel = |picked, state| build(Key::PanelChip { w: 60, h: 24, picked, state }, look, 1.0);
        let (p_rest, p_hover) = (middle(&panel(false, State::Rest)).1, middle(&panel(false, State::Hover)).1);
        assert!(p_rest > rest && p_hover > hover && p_rest < p_hover);
        assert_eq!(middle(&panel(true, State::Rest)).1, picked);
        assert!(2.0 * (p_hover - p_rest) < picked - p_hover, "panel rest {p_rest}, hover {p_hover}, picked {picked}");
        // A disabled unpicked chip draws nothing (a 1 px empty sprite).
        let unpicked = chip(false, State::Disabled);
        let unpicked = if unpicked.w < 8 { 0.0 } else { middle(&unpicked).1 };
        assert!(middle(&chip(true, State::Disabled)).1 > unpicked + 30.0);
    }

    /// The selected and primary surfaces are smooth and neutral: inside the picked chip, the
    /// main button, an on-switch, a keycap's face and the picked segment every row is one
    /// colour, and down the face it changes at most as an even fall from top to foot (the
    /// segment's satin), never as grain or sheen; no colour cast.
    #[test]
    fn selected_and_primary_surfaces_are_smooth_and_neutral() {
        let look = super::super::Look::EDITOR;
        for key in [Key::Chip { w: 60, h: 24, picked: true, state: State::Rest }, Key::White { w: 90, h: 34, state: State::Rest },
                    Key::SwitchTrack { on: true }, Key::Key { w: 40, h: 20, small: true }, Key::Segment { w: 60, h: 24 }] {
            let s = build(key, look, 1.0);
            let (ox, oy) = (s.ox as usize, s.oy as usize);
            // The white button's top right corner carries the spectrum's sheen
            // (`prism`); the face is judged left of it.
            let right = if matches!(key, Key::White { .. }) { s.w / 3 } else { s.w - ox - 6 };
            let rows: Vec<Vec<[f32; 4]>> = (oy + 4..s.h - oy - 4).map(|y| (ox + 6..right).map(|x| s.px[y * s.w + x]).collect()).collect();
            assert!(!rows.is_empty() && !rows[0].is_empty(), "{key:?}");
            assert!(rows.iter().all(|row| row.iter().all(|p| p == &row[0])), "{key:?} is not smooth along a row");
            let fall: Vec<f32> = rows.iter().map(|row| row[0][0] + row[0][1] + row[0][2]).collect();
            assert!(fall.windows(2).all(|p| p[1] <= p[0] + 1e-6 && p[0] - p[1] <= 3.0 * 2.0 / 255.0), "{key:?} is not an even fall: {fall:?}");
            let (c, _) = middle(&s);
            let chroma = c.iter().copied().fold(0.0, f32::max) - c.iter().copied().fold(255.0, f32::min);
            assert!(chroma <= 6.0, "{key:?} has a colour cast {c:?}");
        }
    }

    /// A switch reads on or off at a glance: on, the knob is the brightest thing in it and the
    /// track a quiet graphite well clear of the off well; the knob changes too.
    #[test]
    fn a_switch_is_on_or_off_at_a_glance() {
        let look = super::super::Look::EDITOR;
        // The colour at the face's centre (a round track's corner pixel lies on its ring).
        let lum = |k: Key| {
            let s = build(k, look, 1.0);
            let [r, g, b, _] = s.px[(s.h / 2) * s.w + s.w / 2];
            (r + g + b) * 255.0
        };
        let (on, off) = (lum(Key::SwitchTrack { on: true }), lum(Key::SwitchTrack { on: false }));
        let (knob_on, knob_off) = (lum(Key::Knob { on: true }), lum(Key::Knob { on: false }));
        assert!(on > off + 120.0, "tracks {on} and {off}");
        assert!(knob_on > on + 300.0, "the knob {knob_on} does not stand off its track {on}");
        assert!(knob_on > knob_off + 150.0, "knobs {knob_on} and {knob_off}");
    }

    /// The knob sits with the same inset above, below and at the end it rests
    /// at, in whole device pixels, at every scale.
    #[test]
    fn the_knob_is_centred_in_its_track_at_every_scale() {
        for k in [1.0f32, 1.25, 1.5, 1.75, 2.0] {
            let track = (snapflare_core::dpi::to_device(38.0, k), snapflare_core::dpi::to_device(22.0, k));
            let side = knob_side(k);
            for on in [true, false] {
                let (x, y) = knob_place(on, k);
                assert_eq!(y, track.1 - y - side, "{k}: above and below");
                let end = if on { track.0 - x - side } else { x };
                assert_eq!(end, y, "{k}: at its end as above it");
            }
            assert_eq!(build(Key::Knob { on: true }, Look::EDITOR, k).w as i32, side, "{k}: the sprite is that size");
        }
        assert_eq!((knob_side(1.0), knob_place(true, 1.0), knob_place(false, 1.0)), (16, (19, 3), (3, 3)), "100 % as before");
    }

    #[test]
    fn the_same_surface_comes_from_the_cache() {
        let mut c = Sprites::default();
        let look = Look::EDITOR;
        for _ in 0..5 { sprite(&mut c, Key::Ghost { w: 80, h: 30, state: State::Hover }, look); }
        sprite(&mut c, Key::Ghost { w: 80, h: 30, state: State::Rest }, look);
        assert_eq!(c.inserts, 2, "one per end state, none per frame");
    }

    /// The main button's edge (Brandon's pick, 2026-11-29): a clean silver line all round,
    /// two pixels wide at 100 %, that turns into the spectrum at the top right corner, where
    /// the spectrum also fades into the face; the face's left half is untouched white, nothing
    /// lies past the line, and an accent's or a disabled button has no edge at all.
    #[test]
    fn the_main_buttons_edge_is_clean_silver_turning_spectral_at_the_corner() {
        let at = |s: &Sprite, x: i32, y: i32| {
            let [r, g, b, a] = s.at(((y + s.oy) * s.w as i32 + x + s.ox) as usize);
            (r, g, b, a)
        };
        let (bw, bh) = (120, 34);
        let s = white(bw, bh, State::Rest, Scheme::Mono, 6.0, 1.0);
        let face = at(&s, bw / 4, bh / 2);
        assert!(face.3 > 0.999 && (face.0 - face.2).abs() < 0.02, "the face {face:?}");
        // Silver (opaque, neutral, a step under the face) on the left side and along the foot.
        for (x, y) in [(-1, bh / 2), (-2, bh / 2), (bw / 4, bh), (bw / 4, bh + 1)] {
            let p = at(&s, x, y);
            assert!(p.3 > 0.99 && (p.0 - p.2).abs() < 0.03 && p.0 < face.0 - 0.1, "silver at ({x}, {y}): {p:?}");
        }
        assert!(at(&s, -3, bh / 2).3 < 0.01 && at(&s, bw / 4, -3).3 < 0.01, "nothing past the line");
        // Coloured at the top right: the line and the face by the corner carry a hue.
        let hue = |p: (f32, f32, f32, f32)| p.0.max(p.1).max(p.2) - p.0.min(p.1).min(p.2);
        assert!(hue(at(&s, bw - 4, -1)) > 0.2, "the line at the corner {:?}", at(&s, bw - 4, -1));
        assert!(hue(at(&s, bw - 4, 3)) > 0.1, "the sheen inside the corner {:?}", at(&s, bw - 4, 3));
        assert!(hue(at(&s, -1, bh / 2)) < 0.03, "the far side stays silver");
        for plain in [white(bw, bh, State::Disabled, Scheme::Mono, 6.0, 1.0), white(bw, bh, State::Rest, Scheme::Pink, 6.0, 1.0)] {
            assert!(at(&plain, bw / 2, -1).3 < 0.001, "an edge on a disabled or accent button");
        }
    }

    /// A group lands on the group step over the glass it lies on, whichever that is: the
    /// window glass or the tray's lighter graphite, its middle within two levels of it (a
    /// level for the blue-led step, one for the half of the lift that reaches the middle).
    /// Worked out against the old Primary tint (#0E0E10) for every window, as it was before
    /// 2026-11-28, it read 3 levels dark on the window glass and 5 light on the tray's.
    #[test]
    fn a_group_lands_on_its_step_over_its_own_glass() {
        use super::super::spectral::snap;
        let look = Look::EDITOR;
        for tint in [look.glass().tint, look.menu_glass().tint] {
            let (w, h) = (120usize, 60usize);
            let mut buf = vec![tint; w * h];
            let s = build(Key::Tile { w: w as i32, h: h as i32, on: tint }, look, 1.0);
            paint::blit(&mut snapflare_core::pixels::Pixels::new(&mut buf, w, h), &s, 0, 0, 1.0);
            let mid = buf[(h / 2) * w + w / 2];
            for sh in [16, 8, 0] {
                let (got, want) = ((mid >> sh) & 0xFF, (snap::GROUP >> sh) & 0xFF);
                assert!(got.abs_diff(want) <= 2, "on {tint:06X}: {mid:06X}, not {:06X}", snap::GROUP);
            }
        }
    }
}
