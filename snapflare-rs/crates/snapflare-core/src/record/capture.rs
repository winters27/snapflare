//! Which screen a Windows recording reads, and how (the recording slice's
//! 4.2), with no OS: the displays as DXGI describes them, the capture each
//! area asks for, and the check that FFmpeg opened what was asked.
//!
//! - **One monitor** (or a region inside one) is `ddagrab` on that monitor's
//!   graphics card and output, at full frame rate for little CPU. Its
//!   texture is never turned, so a rotated monitor's region is turned into
//!   texture space here and its picture is turned upright in the graph.
//! - **All monitors** (or a region across several) is one `ddagrab` per
//!   output of one card, laid out where the desktop has them by `xstack`.
//! - **gdigrab** is the slower capture: the ladder's step down, and the first
//!   choice when the outputs span two cards, or sit on one of two identical
//!   cards (the identity line cannot tell those apart, so the wrong screen
//!   could be recorded and never caught).
//!
//! FFmpeg's `d3d11va` device falls back to the default card with no error
//! when the asked one fails, so a start counts as good only when its
//! verbose lines name the card, each output and each texture size this plan
//! expects ([`Identity::holds`]).

use crate::record::contract::CaptureKind;
use crate::region::CaptureRect;
use crate::settings::RecordArea;

/// How a display's picture is turned against its texture, as DXGI's
/// `DXGI_MODE_ROTATION` names it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Rotation {
    #[default]
    Rotate0,
    Rotate90,
    Rotate180,
    Rotate270,
}

impl Rotation {
    /// From `DXGI_MODE_ROTATION` (1 identity, 2, 3 and 4 the turns; 0, not
    /// specified, reads as none).
    pub fn from_dxgi(value: i32) -> Rotation {
        match value {
            2 => Rotation::Rotate90,
            3 => Rotation::Rotate180,
            4 => Rotation::Rotate270,
            _ => Rotation::Rotate0,
        }
    }

    /// Whether the desktop's width is the texture's height.
    pub fn swaps(self) -> bool { matches!(self, Rotation::Rotate90 | Rotation::Rotate270) }

    /// The `transpose` steps that turn the texture upright. Measured on
    /// Brandon's portrait DISPLAY2 (`DXGI_MODE_ROTATION_ROTATE270`):
    /// `cclock` matches a gdigrab still of the same rect.
    pub fn transposes(self) -> &'static [&'static str] {
        match self {
            Rotation::Rotate0 => &[],
            Rotation::Rotate90 => &["clock"],
            Rotation::Rotate180 => &["clock", "clock"],
            Rotation::Rotate270 => &["cclock"],
        }
    }

    /// A rect `(x, y, w, h)` in the upright picture of `size` (the desktop's
    /// view of the output) as the same pixels of the texture.
    pub fn to_texture(self, (x, y, w, h): (u32, u32, u32, u32), (uw, uh): (u32, u32)) -> (u32, u32, u32, u32) {
        match self {
            Rotation::Rotate0 => (x, y, w, h),
            // clock: upright (ux, uy) is texture (uy, H - 1 - ux), H = uw
            Rotation::Rotate90 => (y, uw.saturating_sub(x + w), h, w),
            Rotation::Rotate180 => (uw.saturating_sub(x + w), uh.saturating_sub(y + h), w, h),
            // cclock: upright (ux, uy) is texture (W - 1 - uy, ux), W = uh
            Rotation::Rotate270 => (uh.saturating_sub(y + h), x, h, w),
        }
    }
}

/// A rectangle on the virtual desktop, in pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    pub fn right(&self) -> i32 { self.left.saturating_add_unsigned(self.width) }
    pub fn bottom(&self) -> i32 { self.top.saturating_add_unsigned(self.height) }

    pub fn contains(&self, (x, y): (i32, i32)) -> bool {
        x >= self.left && x < self.right() && y >= self.top && y < self.bottom()
    }

    /// Whether `other` covers at least one pixel of this one.
    pub fn overlaps(&self, other: &Rect) -> bool {
        self.left < other.right() && other.left < self.right() && self.top < other.bottom() && other.top < self.bottom()
    }

    /// Whether `other` lies wholly inside this one.
    pub fn holds(&self, other: &Rect) -> bool {
        other.left >= self.left && other.top >= self.top && other.right() <= self.right() && other.bottom() <= self.bottom()
    }

    fn of(r: &CaptureRect) -> Rect { Rect { left: r.x, top: r.y, width: r.width, height: r.height } }

    /// The box around `rects`.
    fn around<'a>(rects: impl IntoIterator<Item = &'a Rect>) -> Option<Rect> {
        let mut it = rects.into_iter();
        let first = *it.next()?;
        let (mut l, mut t, mut r, mut b) = (first.left, first.top, first.right(), first.bottom());
        for x in it {
            (l, t, r, b) = (l.min(x.left), t.min(x.top), r.max(x.right()), b.max(x.bottom()));
        }
        Some(Rect { left: l, top: t, width: r.abs_diff(l), height: b.abs_diff(t) })
    }
}

/// A graphics card, as `DXGI_ADAPTER_DESC1` names it. Its index is its
/// place in `DisplayMap::adapters` (`EnumAdapters1`'s order, which FFmpeg's
/// `d3d11va=dda:<n>` counts too).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Adapter {
    pub vendor: u32,
    pub device: u32,
    pub subsys: u32,
    pub revision: u32,
}

impl Adapter {
    /// Two cards the identity line cannot tell apart.
    fn same_kind(&self, other: &Adapter) -> bool {
        (self.vendor, self.device, self.subsys, self.revision) == (other.vendor, other.device, other.subsys, other.revision)
    }
}

/// A monitor on the desktop, as its card's `DXGI_OUTPUT_DESC1` describes it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Output {
    /// Its card's index.
    pub adapter: u32,
    /// Its index among its card's outputs: `ddagrab`'s `output_idx`.
    pub index: u32,
    /// `\\.\DISPLAYn`.
    pub device: String,
    /// `DesktopCoordinates`: where the desktop has it, turned as shown.
    pub desktop: Rect,
    pub rotation: Rotation,
    /// Its colour space is the HDR one (`G2084`).
    pub hdr: bool,
}

impl Output {
    /// The texture's size: the desktop's with 90 and 270 swapped back.
    fn texture(&self) -> (u32, u32) {
        let (w, h) = (self.desktop.width, self.desktop.height);
        if self.rotation.swaps() { (h, w) } else { (w, h) }
    }
}

/// Every card and every monitor on the desktop.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DisplayMap {
    pub adapters: Vec<Adapter>,
    pub outputs: Vec<Output>,
}

impl DisplayMap {
    /// Whether another card is the same kind as card `index`.
    fn has_twin(&self, index: u32) -> bool {
        let Some(card) = self.adapters.get(index as usize) else { return false };
        self.adapters.iter().enumerate().any(|(i, other)| i != index as usize && card.same_kind(other))
    }

    /// The monitor holding `at`; else the primary (the one at 0, 0); else
    /// the first.
    pub fn monitor_at(&self, at: (i32, i32)) -> Option<&Output> {
        self.outputs.iter().find(|o| o.desktop.contains(at))
            .or_else(|| self.outputs.iter().find(|o| o.desktop.contains((0, 0))))
            .or_else(|| self.outputs.first())
    }
}

/// What a recording asks to read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Target {
    /// A picked region.
    Region(CaptureRect),
    /// The monitor holding this point (the pointer's, or the tray rule's).
    Monitor { at: (i32, i32) },
    All,
}

impl Target {
    /// A picked region wins; else the Capture area setting, a monitor with
    /// no point being the primary.
    pub fn of(area: RecordArea, region: Option<CaptureRect>, at: Option<(i32, i32)>) -> Target {
        match (region, area) {
            (Some(r), _) => Target::Region(r),
            (None, RecordArea::Monitor) => Target::Monitor { at: at.unwrap_or((0, 0)) },
            (None, RecordArea::All) => Target::All,
        }
    }
}

/// One `ddagrab` of a capture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DdaInput {
    /// `output_idx`.
    pub output: u32,
    pub rotation: Rotation,
    /// What `ddagrab` crops, in texture space (`offset_x`, `offset_y` and
    /// `video_size`); `None` for the whole output.
    pub grab: Option<(u32, u32, u32, u32)>,
    /// The texture size the identity `crop` reads: the grab's, or the whole
    /// output's.
    pub texture: (u32, u32),
    /// The output's size as the desktop sees it: what `ddagrab` says it
    /// opened.
    pub opened: (u32, u32),
    /// Its top left in the stack (the virtual desktop's corner at 0, 0).
    pub at: (u32, u32),
}

impl DdaInput {
    /// Its picture's size once turned upright.
    pub fn upright(&self) -> (u32, u32) {
        let (w, h) = self.texture;
        if self.rotation.swaps() { (h, w) } else { (w, h) }
    }
}

/// Where a recording's picture comes from.
#[derive(Clone, Debug, PartialEq)]
pub enum Capture {
    /// GDI capture of the virtual desktop (`desktop`, its size in pixels),
    /// or of `region` within it.
    Gdigrab { region: Option<CaptureRect>, desktop: (u32, u32) },
    /// Desktop Duplication on card `adapter` (whose vendor and device ids
    /// the identity line names): one input for a monitor, several laid out
    /// by `xstack`, then `crop` (x, y, w, h on the stack) for a region
    /// across monitors.
    Ddagrab { adapter: u32, ids: (u32, u32), inputs: Vec<DdaInput>, crop: Option<(u32, u32, u32, u32)> },
}

impl Capture {
    /// The captured picture's size.
    pub fn size(&self) -> (u32, u32) {
        match self {
            Capture::Gdigrab { region: Some(r), .. } => (r.width, r.height),
            Capture::Gdigrab { region: None, desktop } => *desktop,
            Capture::Ddagrab { crop: Some((_, _, w, h)), .. } => (*w, *h),
            Capture::Ddagrab { inputs, crop: None, .. } => match inputs.as_slice() {
                [one] => one.upright(),
                many => many.iter().fold((0, 0), |(w, h), i| {
                    let (iw, ih) = i.upright();
                    (w.max(i.at.0 + iw), h.max(i.at.1 + ih))
                }),
            },
        }
    }

    /// The inputs it adds to FFmpeg's list: ddagrab is a filter source and
    /// adds none, so the sound inputs number from 0.
    pub fn real_inputs(&self) -> usize {
        match self { Capture::Gdigrab { .. } => 1, Capture::Ddagrab { .. } => 0 }
    }

    /// The capture's kind for the session's ladder.
    pub fn kind(&self) -> CaptureKind {
        match self {
            Capture::Gdigrab { .. } => CaptureKind::Gdigrab,
            Capture::Ddagrab { inputs, .. } if inputs.len() > 1 => CaptureKind::DdagrabStack,
            Capture::Ddagrab { .. } => CaptureKind::Ddagrab,
        }
    }
}

/// Why the first rung is gdigrab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GdiWhy {
    /// No monitor was described.
    NoOutput,
    /// The monitors asked for sit on one of two identical cards.
    IdenticalCards,
    /// The monitors asked for are on more than one card.
    SpansCards,
}

/// The capture a recording starts with, and its step down.
#[derive(Clone, Debug, PartialEq)]
pub struct CapturePlan {
    /// The first rung's capture.
    pub first: Capture,
    /// The same pixels by gdigrab: the ladder's step down.
    pub gdi: Capture,
    /// Why `first` is gdigrab, when it is.
    pub why_gdi: Option<GdiWhy>,
    /// A monitor in the picture has HDR on.
    pub hdr: bool,
}

/// An even size, rounded down (4:2:0 needs it; never below 2).
fn even(v: u32) -> u32 { (v & !1).max(2) }

/// The plan for `target` on `map`; `desktop` is the virtual desktop's size
/// for gdigrab's whole-desktop read.
pub fn plan(map: &DisplayMap, target: Target, desktop: (u32, u32)) -> CapturePlan {
    let origin = Rect::around(map.outputs.iter().map(|o| &o.desktop)).map_or((0, 0), |r| (r.left, r.top));
    let gdi_rect = |r: Rect| CaptureRect {
        x: r.left, y: r.top, width: even(r.width), height: even(r.height), desktop_origin: origin, scale: 1.0,
    };
    // The outputs the picture covers, and the region in desktop pixels.
    let (outputs, region): (Vec<&Output>, Option<Rect>) = match target {
        Target::Region(r) => {
            let rect = Rect::of(&r);
            (map.outputs.iter().filter(|o| o.desktop.overlaps(&rect)).collect(), Some(rect))
        }
        Target::Monitor { at } => (map.monitor_at(at).into_iter().collect(), None),
        Target::All => (map.outputs.iter().collect(), None),
    };
    let gdi = match (target, outputs.as_slice()) {
        (Target::Region(r), _) => Capture::Gdigrab { region: Some(r), desktop },
        (Target::Monitor { .. }, [one]) => Capture::Gdigrab { region: Some(gdi_rect(one.desktop)), desktop },
        _ => Capture::Gdigrab { region: None, desktop },
    };
    let hdr = outputs.iter().any(|o| o.hdr);
    let gdi_only = |why| CapturePlan { first: gdi.clone(), gdi: gdi.clone(), why_gdi: Some(why), hdr };
    let Some(card) = outputs.first().map(|o| o.adapter) else { return gdi_only(GdiWhy::NoOutput) };
    if outputs.iter().any(|o| o.adapter != card) { return gdi_only(GdiWhy::SpansCards); }
    if map.has_twin(card) { return gdi_only(GdiWhy::IdenticalCards); }
    let ids = map.adapters.get(card as usize).map_or((0, 0), |a| (a.vendor, a.device));
    let first = match (outputs.as_slice(), region) {
        // A region inside one monitor: ddagrab crops it, in texture space.
        ([one], Some(r)) if one.desktop.holds(&r) => {
            let upright = (r.left.abs_diff(one.desktop.left), r.top.abs_diff(one.desktop.top), r.width, r.height);
            let grab = one.rotation.to_texture(upright, (one.desktop.width, one.desktop.height));
            Capture::Ddagrab { adapter: card, ids, crop: None, inputs: vec![DdaInput {
                output: one.index, rotation: one.rotation, grab: Some(grab), texture: (grab.2, grab.3),
                opened: (one.desktop.width, one.desktop.height), at: (0, 0),
            }] }
        }
        _ => {
            let Some(stack) = Rect::around(outputs.iter().map(|o| &o.desktop)) else { return gdi_only(GdiWhy::NoOutput) };
            let inputs = outputs.iter().map(|o| DdaInput {
                output: o.index, rotation: o.rotation, grab: None, texture: o.texture(),
                opened: (o.desktop.width, o.desktop.height),
                at: (o.desktop.left.abs_diff(stack.left), o.desktop.top.abs_diff(stack.top)),
            }).collect();
            let crop = region.map(|r| {
                // Kept inside the stack: a region may reach into a gap.
                let (x, y) = (r.left.max(stack.left).abs_diff(stack.left), r.top.max(stack.top).abs_diff(stack.top));
                (x, y, even(r.width.min(stack.width - x)), even(r.height.min(stack.height - y)))
            });
            Capture::Ddagrab { adapter: card, ids, inputs, crop }
        }
    };
    CapturePlan { first, gdi, why_gdi: None, hdr }
}

/// What a ddagrab start's verbose lines must say: the card's vendor and
/// device ids, and per input the output `ddagrab` opened with its size, and
/// the texture size its identity `crop` read. Instance names are FFmpeg's
/// own (`Parsed_<filter>_<n>`, counted over the whole graph).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    pub ids: (u32, u32),
    pub inputs: Vec<IdentityInput>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdentityInput {
    /// `Parsed_ddagrab_<a>`.
    pub ddagrab: String,
    pub output: u32,
    pub opened: (u32, u32),
    /// `Parsed_crop_<b>`.
    pub crop: String,
    pub texture: (u32, u32),
}

/// The text of a line logged by `instance`, if it is one.
fn by<'a>(line: &'a str, instance: &str) -> Option<&'a str> {
    let rest = line.trim_start().strip_prefix('[')?.strip_prefix(instance)?.strip_prefix(" @ ")?;
    Some(rest.split_once("] ")?.1)
}

impl Identity {
    /// Whether the line is one the check reads.
    pub fn concerns(&self, line: &str) -> bool {
        line.contains("Using device ")
            || self.inputs.iter().any(|i| by(line, &i.ddagrab).is_some() || by(line, &i.crop).is_some())
    }

    /// Whether FFmpeg opened what was asked: the device line names the
    /// card (a missing line fails: the silent fallback prints none), each
    /// `ddagrab` opened its output at the desktop's size, and each identity
    /// `crop`'s `w:W h:H sar:` line (never its `TB:` twin) reads the texture
    /// size expected.
    pub fn holds(&self, lines: &[String]) -> bool {
        // (matched by its text: the prefix differs per build)
        let device = format!("using device {:04x}:{:04x}", self.ids.0, self.ids.1);
        if !lines.iter().any(|l| l.to_ascii_lowercase().contains(&device)) { return false; }
        self.inputs.iter().all(|i| {
            let opened = format!("Opened dxgi output {} with dimensions {}x{}", i.output, i.opened.0, i.opened.1);
            let crop = format!("w:{} h:{} sar:", i.texture.0, i.texture.1);
            lines.iter().any(|l| by(l, &i.ddagrab).is_some_and(|t| t.trim_end() == opened))
                && lines.iter().filter_map(|l| by(l, &i.crop)).find(|t| t.starts_with("w:")).is_some_and(|t| t.starts_with(&crop))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NVIDIA: Adapter = Adapter { vendor: 0x10de, device: 0x2208, subsys: 0x1, revision: 0xa1 };

    fn output(adapter: u32, index: u32, desktop: (i32, i32, u32, u32), rotation: Rotation) -> Output {
        Output { adapter, index, device: format!(r"\\.\DISPLAY{}", index + 1), rotation, hdr: false,
                 desktop: Rect { left: desktop.0, top: desktop.1, width: desktop.2, height: desktop.3 } }
    }

    /// Brandon's desktop: a 2560 x 1440 primary and the portrait DISPLAY2 up
    /// and to its left.
    fn brandons() -> DisplayMap {
        DisplayMap {
            adapters: vec![NVIDIA, Adapter { vendor: 0x1414, device: 0x8c, ..Adapter::default() }],
            outputs: vec![output(0, 0, (0, 0, 2560, 1440), Rotation::Rotate0),
                          output(0, 1, (-1080, -801, 1080, 1920), Rotation::Rotate270)],
        }
    }

    fn region(x: i32, y: i32, width: u32, height: u32) -> CaptureRect {
        CaptureRect { x, y, width, height, desktop_origin: (-1080, -801), scale: 1.0 }
    }

    const DESKTOP: (u32, u32) = (3640, 2241);

    /// A crop or a grab: x, y, w, h.
    type Area = Option<(u32, u32, u32, u32)>;

    fn dda(p: &CapturePlan) -> (u32, &[DdaInput], Area) {
        match &p.first {
            Capture::Ddagrab { adapter, inputs, crop, ids } => {
                assert_eq!(*ids, (0x10de, 0x2208));
                (*adapter, inputs, *crop)
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_monitor_is_the_one_under_the_point_or_the_primary() {
        let map = brandons();
        let p = plan(&map, Target::Monitor { at: (-500, 100) }, DESKTOP);
        let (_, inputs, crop) = dda(&p);
        assert_eq!((inputs.len(), inputs[0].output, crop), (1, 1, None));
        assert_eq!((inputs[0].texture, inputs[0].opened, inputs[0].upright()), ((1920, 1080), (1080, 1920), (1080, 1920)));
        assert_eq!(p.gdi, Capture::Gdigrab { region: Some(CaptureRect { x: -1080, y: -801, width: 1080, height: 1920,
                                                                       desktop_origin: (-1080, -801), scale: 1.0 }),
                                             desktop: DESKTOP });
        assert_eq!(p.first.kind(), CaptureKind::Ddagrab);
        // off every monitor: the primary
        let p = plan(&map, Target::Monitor { at: (9000, 9000) }, DESKTOP);
        assert_eq!(dda(&p).1[0].output, 0);
        assert_eq!(p.first.size(), (2560, 1440));
    }

    #[test]
    fn all_monitors_stack_from_the_desktops_corner() {
        let p = plan(&brandons(), Target::All, DESKTOP);
        let (adapter, inputs, crop) = dda(&p);
        assert_eq!((adapter, crop, p.first.kind()), (0, None, CaptureKind::DdagrabStack));
        // the primary starts at (1080, 801) in the full-desktop frame
        assert_eq!((inputs[0].at, inputs[1].at), ((1080, 801), (0, 0)));
        assert_eq!(p.first.size(), (3640, 2241));
        assert_eq!(p.gdi, Capture::Gdigrab { region: None, desktop: DESKTOP });
        // one monitor only: a single ddagrab
        let one = DisplayMap { outputs: vec![output(0, 0, (0, 0, 1920, 1080), Rotation::Rotate0)], ..brandons() };
        assert_eq!(plan(&one, Target::All, (1920, 1080)).first.kind(), CaptureKind::Ddagrab);
    }

    #[test]
    fn a_region_inside_a_monitor_is_grabbed_in_texture_space() {
        let map = brandons();
        // on the primary: as it is, from the monitor's corner
        let p = plan(&map, Target::Region(region(100, 200, 640, 480)), DESKTOP);
        assert_eq!(dda(&p).1[0].grab, Some((100, 200, 640, 480)));
        assert_eq!(p.first.size(), (640, 480));
        assert_eq!(p.gdi, Capture::Gdigrab { region: Some(region(100, 200, 640, 480)), desktop: DESKTOP });
        // on the portrait monitor, 100 across and 300 down from its corner
        let p = plan(&map, Target::Region(region(-980, -501, 400, 200)), DESKTOP);
        let input = &dda(&p).1[0];
        assert_eq!((input.output, input.grab, input.texture), (1, Some((1420, 100, 200, 400)), (200, 400)));
        assert_eq!(input.upright(), (400, 200));
    }

    #[test]
    fn every_rotation_maps_a_rect_into_its_texture() {
        // a 1080 x 1920 upright picture, the rect at (100, 300), 400 x 200
        let (rect, size) = ((100, 300, 400, 200), (1080, 1920));
        assert_eq!(Rotation::Rotate0.to_texture(rect, size), rect);
        assert_eq!(Rotation::Rotate90.to_texture(rect, size), (300, 580, 200, 400));
        assert_eq!(Rotation::Rotate180.to_texture(rect, size), (580, 1420, 400, 200));
        assert_eq!(Rotation::Rotate270.to_texture(rect, size), (1420, 100, 200, 400));
        assert_eq!((Rotation::from_dxgi(1), Rotation::from_dxgi(2), Rotation::from_dxgi(3), Rotation::from_dxgi(4)),
                   (Rotation::Rotate0, Rotation::Rotate90, Rotation::Rotate180, Rotation::Rotate270));
        assert_eq!(Rotation::Rotate180.transposes(), ["clock", "clock"]);
    }

    #[test]
    fn a_region_across_monitors_stacks_them_and_crops() {
        let p = plan(&brandons(), Target::Region(region(-200, 0, 600, 400)), DESKTOP);
        let (_, inputs, crop) = dda(&p);
        assert_eq!((inputs.len(), crop), (2, Some((880, 801, 600, 400))));
        assert_eq!(p.first.size(), (600, 400));
    }

    #[test]
    fn identical_cards_and_spanning_cards_record_with_gdigrab() {
        let mut twins = brandons();
        twins.adapters.push(NVIDIA);
        let p = plan(&twins, Target::Monitor { at: (5, 5) }, DESKTOP);
        assert_eq!((p.first.kind(), p.why_gdi), (CaptureKind::Gdigrab, Some(GdiWhy::IdenticalCards)));
        assert_eq!(p.first, p.gdi);
        // a different revision is told apart
        twins.adapters[2].revision = 0xa2;
        assert_eq!(plan(&twins, Target::Monitor { at: (5, 5) }, DESKTOP).why_gdi, None);
        let mut spans = brandons();
        spans.outputs[1].adapter = 1;
        let p = plan(&spans, Target::All, DESKTOP);
        assert_eq!((p.first, p.why_gdi), (Capture::Gdigrab { region: None, desktop: DESKTOP }, Some(GdiWhy::SpansCards)));
        // but one monitor of the two is still ddagrab
        assert_eq!(plan(&spans, Target::Monitor { at: (5, 5) }, DESKTOP).why_gdi, None);
        let none = plan(&DisplayMap::default(), Target::Monitor { at: (0, 0) }, DESKTOP);
        assert_eq!((none.first.kind(), none.why_gdi), (CaptureKind::Gdigrab, Some(GdiWhy::NoOutput)));
    }

    #[test]
    fn hdr_is_seen_only_on_the_monitors_recorded() {
        let mut map = brandons();
        map.outputs[1].hdr = true;
        assert!(!plan(&map, Target::Monitor { at: (5, 5) }, DESKTOP).hdr);
        assert!(plan(&map, Target::Monitor { at: (-5, 5) }, DESKTOP).hdr);
        assert!(plan(&map, Target::All, DESKTOP).hdr);
    }

    #[test]
    fn the_target_follows_the_region_then_the_area() {
        let r = region(0, 0, 64, 64);
        assert_eq!(Target::of(RecordArea::All, Some(r), Some((1, 2))), Target::Region(r));
        assert_eq!(Target::of(RecordArea::Monitor, None, Some((1, 2))), Target::Monitor { at: (1, 2) });
        assert_eq!(Target::of(RecordArea::Monitor, None, None), Target::Monitor { at: (0, 0) });
        assert_eq!(Target::of(RecordArea::All, None, Some((1, 2))), Target::All);
    }

    /// An input's output index, opened size and texture size.
    type Seen = (u32, (u32, u32), (u32, u32));

    fn identity(inputs: &[Seen]) -> Identity {
        Identity {
            ids: (0x10de, 0x2208),
            inputs: inputs.iter().enumerate().map(|(i, &(output, opened, texture))| IdentityInput {
                ddagrab: format!("Parsed_ddagrab_{}", i * 6), output, opened,
                crop: format!("Parsed_crop_{}", i * 6 + 3), texture,
            }).collect(),
        }
    }

    fn lines(text: &str) -> Vec<String> { text.lines().map(str::to_owned).collect() }

    /// The lines our 7.1.2 printed for portrait DISPLAY2 (section 2).
    const ROTATED: &str = "[AVHWDeviceContext @ 000002154dcbe500] Using device 10de:2208 (NVIDIA GeForce RTX 3080 Ti).
[Parsed_ddagrab_0 @ 00000215902ea4c0] Using provided hw_device_ctx
[Parsed_ddagrab_0 @ 00000215902ea4c0] Opened dxgi output 1 with dimensions 1080x1920
[Parsed_ddagrab_0 @ 00000215902ea4c0] Probed 8 bit RGB frame format
[Parsed_crop_3 @ 00000215902e2480] w:1920 h:1080 sar:1/1 -> w:1920 h:1080 sar:1/1
[Parsed_crop_3 @ 00000215902e2480] TB:0.000001 FRAME_RATE:30.000000 SAMPLE_RATE:nan
[Parsed_transpose_5 @ 00000215902e2900] w:1920 h:1080 dir:2 -> w:1080 h:1920 rotation:counterclockwise vflip:0";

    #[test]
    fn the_identity_lines_pass_only_when_card_output_and_texture_match() {
        let rotated = identity(&[(1, (1080, 1920), (1920, 1080))]);
        assert!(rotated.holds(&lines(ROTATED)));
        // the TB: twin before the w: line is ignored
        let twin_first = ROTATED.replace("[Parsed_crop_3 @ 00000215902e2480] w:1920", "[Parsed_crop_3 @ 0] TB:0.000001 FRAME_RATE:30\n[Parsed_crop_3 @ 00000215902e2480] w:1920");
        assert!(rotated.holds(&lines(&twin_first)));
        // the silent fallback prints no device line
        assert!(!rotated.holds(&lines(&ROTATED.replace("Using device", "Selecting d3d11va adapter 5"))));
        // another card
        assert!(!rotated.holds(&lines(&ROTATED.replace("10de:2208", "1002:73bf"))));
        // the wrong output, or the wrong size
        assert!(!rotated.holds(&lines(&ROTATED.replace("output 1 with", "output 0 with"))));
        assert!(!rotated.holds(&lines(&ROTATED.replace("w:1920 h:1080 sar", "w:2560 h:1440 sar"))));
        // no w: line at all
        let no_size: String = ROTATED.lines().filter(|l| !l.contains("] w:1920")).collect::<Vec<_>>().join("\n");
        assert!(!rotated.holds(&lines(&no_size)));
        // a crop numbered 31 is not crop 3
        assert!(!rotated.holds(&lines(&ROTATED.replace("Parsed_crop_3 @", "Parsed_crop_31 @"))));
        assert!(rotated.concerns("[Parsed_crop_3 @ 0] TB:1") && !rotated.concerns("[Parsed_crop_31 @ 0] w:1"));
    }

    #[test]
    fn two_inputs_are_each_checked_by_their_own_instances() {
        let two = identity(&[(0, (2560, 1440), (2560, 1440)), (1, (1080, 1920), (1920, 1080))]);
        let good = "[D3D11VA @ 0] Using device 10de:2208 (NVIDIA)
[Parsed_ddagrab_0 @ 1] Opened dxgi output 0 with dimensions 2560x1440
[Parsed_crop_3 @ 2] w:2560 h:1440 sar:1/1 -> w:2560 h:1440 sar:1/1
[Parsed_ddagrab_6 @ 3] Opened dxgi output 1 with dimensions 1080x1920
[Parsed_crop_9 @ 4] w:1920 h:1080 sar:1/1 -> w:1920 h:1080 sar:1/1";
        assert!(two.holds(&lines(good)));
        let swapped = good.replace("Parsed_ddagrab_0 @ 1] Opened dxgi output 0", "Parsed_ddagrab_0 @ 1] Opened dxgi output 1");
        assert!(!two.holds(&lines(&swapped)));
    }
}
