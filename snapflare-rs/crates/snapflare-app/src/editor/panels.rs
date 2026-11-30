//! The two panels beside a selection: the tool column (the session's tools in
//! their groups, then the ink slot, Undo and Redo) and the action bar under
//! it (Pin, Save, Record, Copy, Close, as the session allows). Their layout,
//! hit-testing and the tips their buttons show (board: Editor).
//!
//! The column stands to the right of the selection, bottom-aligned with it,
//! and moves to the left when the screen ends; the row hangs under the
//! selection, right-aligned, and moves above it when the screen ends. Both
//! stay on the selection's own monitor.

use snapflare_core::text::ui::{self, Style, Weight};
use snapflare_core::tool::Tool;

use super::geometry::{rect_contains, Rect4};

/// A panel button's side (36 until 1.7.1; Brandon wanted them smaller).
pub(super) const PANEL_BTN: i32 = 30;
/// Between neighbouring column buttons.
pub(super) const PANEL_GAP: i32 = 1;
/// Between the column's glass edge and its buttons.
pub(super) const PANEL_PAD: i32 = 6;
/// Between the action bar's glass edge and its buttons.
pub(super) const ACTION_PAD: i32 = 5;
/// Between neighbouring action buttons.
const ACTION_GAP: i32 = 2;
/// The action bar's separator before Close, centred by ink: 16 px from the
/// button before it to the 1 px line, then 2 px to Close's box, whose X ink
/// starts 14 px in, so the line has 16 px of air on both sides.
const SEP_BEFORE: i32 = 16;
const SEP_AFTER: i32 = 2;
/// Between the selection and a panel (the board's 14 px; the frame takes
/// one of them).
pub(super) const PANEL_OFFSET: i32 = 14;
/// The panels' corner radius; the flyout's pointer keeps clear of it.
pub(super) const PANEL_RADIUS: i32 = 10;
/// What a separator adds to the column past the usual gap: 5 px, the 1 px
/// line, 5 px and a second gap.
const SEP_ROOM: i32 = 5 + 1 + 5 + PANEL_GAP;

/// A button in the tool column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ToolSlot { Tool(Tool), Ink, Undo, Redo }

/// A column: `tools` in order, then the ink slot, Undo and Redo.
const fn column<const N: usize>(tools: &[Tool]) -> [ToolSlot; N] {
    assert!(tools.len() + 3 == N, "a column is its tools plus the ink slot, Undo and Redo");
    let mut slots = [ToolSlot::Redo; N];
    let mut i = 0;
    while i < tools.len() {
        slots[i] = ToolSlot::Tool(tools[i]);
        i += 1;
    }
    slots[i] = ToolSlot::Ink;
    slots[i + 1] = ToolSlot::Undo;
    slots
}

/// The column's groups, each closed by a fading separator: drawing,
/// marking, effects, then the foot (ink, Undo, Redo).
fn group(slot: ToolSlot) -> u8 {
    match slot {
        ToolSlot::Tool(Tool::Pen | Tool::Line | Tool::Arrow | Tool::Rectangle | Tool::Ellipse) => 0,
        ToolSlot::Tool(Tool::Marker | Tool::Highlight | Tool::Text | Tool::Step) => 1,
        ToolSlot::Tool(Tool::Pixelate | Tool::Spotlight | Tool::Magnify | Tool::Crop) => 2,
        ToolSlot::Ink | ToolSlot::Undo | ToolSlot::Redo => 3,
    }
}

/// How many separators come before slot `i`.
fn seps_before(slots: &[ToolSlot], i: usize) -> i32 {
    (1..=i.min(slots.len().saturating_sub(1))).filter(|&j| group(slots[j]) != group(slots[j - 1])).count() as i32
}

/// The editor window's column: every tool, Crop included.
pub(super) const EDITOR_SLOTS: [ToolSlot; 16] = column(&[
    Tool::Pen, Tool::Line, Tool::Arrow, Tool::Rectangle, Tool::Ellipse, Tool::Marker,
    Tool::Highlight, Tool::Text, Tool::Step, Tool::Pixelate, Tool::Spotlight, Tool::Magnify, Tool::Crop,
]);

/// A capture edited in place on the frozen desktop: no Crop, since the
/// selection's own handles crop.
const PICKER_SLOTS: [ToolSlot; 15] = column(&[
    Tool::Pen, Tool::Line, Tool::Arrow, Tool::Rectangle, Tool::Ellipse, Tool::Marker,
    Tool::Highlight, Tool::Text, Tool::Step, Tool::Pixelate, Tool::Spotlight, Tool::Magnify,
]);

/// A video frame: only what draws on top of the clip. Spotlight and
/// Magnify would freeze the clip where they dim or enlarge it, Crop can't
/// change a fixed frame, and Highlight reads its words once while a clip
/// moves on.
const VIDEO_SLOTS: [ToolSlot; 12] = column(&[
    Tool::Pen, Tool::Line, Tool::Arrow, Tool::Rectangle, Tool::Ellipse, Tool::Marker,
    Tool::Text, Tool::Step, Tool::Pixelate,
]);

/// Which column a session shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ToolSet {
    /// The frozen desktop, edited in place.
    Picker,
    /// A picture in its own editor window.
    Editor,
    /// A video frame.
    Video,
}

impl ToolSet {
    pub fn slots(self) -> &'static [ToolSlot] {
        match self {
            ToolSet::Picker => &PICKER_SLOTS,
            ToolSet::Editor => &EDITOR_SLOTS,
            ToolSet::Video => &VIDEO_SLOTS,
        }
    }

    /// Whether `t` is in this session's column, so its key works too.
    pub fn has(self, t: Tool) -> bool { self.slots().contains(&ToolSlot::Tool(t)) }
}

/// How many of `slots` are tools; the foot follows them.
pub(super) fn tool_count(slots: &[ToolSlot]) -> usize {
    slots.iter().filter(|s| matches!(s, ToolSlot::Tool(_))).count()
}

/// A button in the action bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Action { Pin, Copy, Save, Record, Close }

/// A capture: the region can be pinned, saved, handed straight to the
/// recorder (the rectangle is already picked, so no second drag) or copied.
pub(super) const CAPTURE_ACTIONS: [Action; 5] = [Action::Pin, Action::Save, Action::Record, Action::Copy, Action::Close];
/// A locked picture (the editor window, a video frame): recording a still
/// or a frame of a recording means nothing, so Record is left out rather
/// than left dead.
pub(super) const LOCKED_ACTIONS: [Action; 4] = [Action::Pin, Action::Save, Action::Copy, Action::Close];
/// Picking a region to record: the rectangle is all the session makes.
pub(super) const RECORD_ACTIONS: [Action; 2] = [Action::Record, Action::Close];

/// What an action button says beside its icon; Close is its icon alone.
pub(super) fn action_label(a: Action) -> Option<&'static str> {
    match a {
        Action::Pin => Some("Pin"),
        Action::Save => Some("Save"),
        Action::Record => Some("Record"),
        Action::Copy => Some("Copy"),
        Action::Close => None,
    }
}

/// The bar's one white button: Copy, or Record where there is no Copy.
pub(super) fn primary_action(actions: &[Action]) -> Option<Action> {
    [Action::Copy, Action::Record].into_iter().find(|a| actions.contains(a))
}

/// An action label's type: 12.5/500, the white button's 600.
pub(super) fn action_style(primary: bool) -> Style {
    Style::new(12.5, if primary { Weight::SemiBold } else { Weight::Medium })
}

/// An action button's icon box sits this far in from its left.
pub(super) fn action_icon_x(a: Action) -> i32 { if action_label(a).is_some() { 12 } else { 11 } }

/// Where an action's label starts, from its icon slot: 22 px (the 15 px slot
/// and 7 px); Pin 2 px closer, as its map pin draws narrower than the others
/// and its word would otherwise stand off.
pub(super) fn action_label_x(a: Action) -> i32 { if a == Action::Pin { 20 } else { 22 } }

/// An action button's width: 12 px, the 15 px icon, 7 px, the label, 12 px;
/// Close is its icon with 9 px each side.
fn action_w(a: Action, primary: bool) -> i32 {
    match action_label(a) {
        Some(label) => 12 + action_label_x(a) + ui::width(label, action_style(primary)).ceil() as i32 + 12,
        // Close: its smaller icon with the bar's end air (17 px to ink on both
        // ends of the bar).
        None => 11 + 15 + 11,
    }
}

/// The tool column's outer width and height.
pub(super) fn tool_panel_dims(slots: &[ToolSlot]) -> (i32, i32) {
    let n = slots.len() as i32;
    let buttons = n * PANEL_BTN + (n - 1) * PANEL_GAP + seps_before(slots, slots.len() - 1) * SEP_ROOM;
    (PANEL_BTN + 2 * PANEL_PAD, buttons + 2 * PANEL_PAD)
}

/// Every action button's rectangle for a bar whose top left is `origin`.
/// Close stands past a separator.
pub(super) fn action_rects(origin: (i32, i32), actions: &[Action]) -> Vec<Rect4> {
    let primary = primary_action(actions);
    let mut x = origin.0 + ACTION_PAD;
    let mut out = Vec::with_capacity(actions.len());
    for (i, &a) in actions.iter().enumerate() {
        if i > 0 { x += if a == Action::Close { SEP_BEFORE + 1 + SEP_AFTER } else { ACTION_GAP }; }
        let w = action_w(a, primary == Some(a));
        out.push((x, origin.1 + ACTION_PAD, w, PANEL_BTN));
        x += w;
    }
    out
}

/// Where the separator before Close runs: its x, for a bar at `origin`.
pub(super) fn action_sep_x(origin: (i32, i32), actions: &[Action]) -> Option<i32> {
    let i = actions.iter().position(|&a| a == Action::Close).filter(|&i| i > 0)?;
    let before = action_rects(origin, actions)[i - 1];
    Some(before.0 + before.2 + SEP_BEFORE)
}

/// The action bar's outer width and height.
pub(super) fn action_panel_dims(actions: &[Action]) -> (i32, i32) {
    let last = action_rects((0, 0), actions).last().map_or(ACTION_PAD, |r| r.0 + r.2);
    (last + ACTION_PAD, PANEL_BTN + 2 * ACTION_PAD)
}

/// The tool column's top left for a selection `sel` on the monitor
/// `bounds`. Right of the selection unless that runs off the monitor, then
/// left of it. Its foot is level with the selection's, beside the action
/// row, so on a short capture the column grows upward instead of hanging
/// far below; a monitor's edges hold it on screen. Clamping to the monitor
/// rather than the whole frame is what keeps it from drifting onto the
/// screen next door instead of flipping sides.
pub(super) fn tool_panel_origin(slots: &[ToolSlot], bounds: Rect4, sel: Rect4) -> (i32, i32) {
    let (bx, by, bw, bh) = bounds;
    let (w, h) = tool_panel_dims(slots);
    let right = sel.0 + sel.2 + PANEL_OFFSET;
    let mut x = if right + w > bx + bw { sel.0 - w - PANEL_OFFSET } else { right };
    // Its foot on the selection's frame line, one pixel outside the picture.
    let y = (sel.1 + sel.3 - h + 1).min(by + bh - h).max(by);
    // A short selection at the monitor's top: held on screen, the column
    // runs past the selection's foot into the action row's band. On the
    // left it then stands clear of the widest row, which right-aligns with
    // the selection and reaches past a narrow one's left edge.
    if x < sel.0 && y + h > sel.1 + sel.3 + PANEL_OFFSET {
        let row_left = sel.0 + sel.2 + 1 - action_panel_dims(&CAPTURE_ACTIONS).0;
        x = x.min(row_left - PANEL_OFFSET - w);
    }
    (x.max(bx), y)
}

/// The action row's top left: under the selection, right-aligned with it;
/// above it when the monitor ends below, left-aligned when the row would
/// run off the monitor's left.
pub(super) fn action_panel_origin(bounds: Rect4, sel: Rect4, actions: &[Action]) -> (i32, i32) {
    let (bx, by, _, bh) = bounds;
    let (w, h) = action_panel_dims(actions);
    let under = sel.1 + sel.3 + PANEL_OFFSET;
    let y = if under + h > by + bh { sel.1 - h - PANEL_OFFSET } else { under };
    // Its right edge on the frame line (one pixel outside the picture), or
    // its left edge on the left one.
    let x = if sel.0 + sel.2 - w < bx { sel.0 - 1 } else { sel.0 + sel.2 + 1 - w };
    (x.max(bx), y.max(by))
}

/// The `i`th button of a column whose top left is `origin`; each group
/// starts one separator further down.
pub(super) fn slot_rect(slots: &[ToolSlot], origin: (i32, i32), i: usize) -> Rect4 {
    let y = origin.1 + PANEL_PAD + i as i32 * (PANEL_BTN + PANEL_GAP) + seps_before(slots, i) * SEP_ROOM;
    (origin.0 + PANEL_PAD, y, PANEL_BTN, PANEL_BTN)
}

/// The rows of the column's separators, between its groups, 6 px under the
/// button above (the gap and the separator's 5 px).
pub(super) fn separator_ys(slots: &[ToolSlot], origin: (i32, i32)) -> Vec<i32> {
    (1..slots.len())
        .filter(|&j| group(slots[j]) != group(slots[j - 1]))
        .map(|j| { let above = slot_rect(slots, origin, j - 1); above.1 + above.3 + PANEL_GAP + 5 })
        .collect()
}

/// The `i`th button of an action bar whose top left is `origin`.
pub(super) fn action_rect(origin: (i32, i32), actions: &[Action], i: usize) -> Rect4 {
    action_rects(origin, actions)[i]
}

/// The panel button under the pointer, which draws lit up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PanelHot {
    /// The `n`th button of the tool column.
    Slot(usize),
    /// The `n`th button of the action row.
    Action(usize),
}

/// The column button under `p`, with its index.
pub(super) fn slot_at(slots: &[ToolSlot], origin: (i32, i32), p: (i32, i32)) -> Option<(usize, ToolSlot)> {
    (0..slots.len()).find(|&i| rect_contains(slot_rect(slots, origin, i), p)).map(|i| (i, slots[i]))
}

/// The action button under `p`, with its index.
pub(super) fn action_at(origin: (i32, i32), p: (i32, i32), actions: &[Action]) -> Option<(usize, Action)> {
    action_rects(origin, actions).into_iter().position(|r| rect_contains(r, p)).map(|i| (i, actions[i]))
}

/// What a column button's tip says. A `[Key]` is drawn as a key.
pub(super) fn slot_tip(slot: ToolSlot) -> &'static str {
    let t = match slot {
        ToolSlot::Ink => return "Color and size",
        ToolSlot::Undo => return "Undo [Ctrl]+[Z]",
        ToolSlot::Redo => return "Redo [Ctrl]+[Y]",
        ToolSlot::Tool(t) => t,
    };
    match t {
        Tool::Pen => "Pen [P]",
        Tool::Line => "Line [L]",
        Tool::Arrow => "Arrow [A]",
        Tool::Rectangle => "Rectangle [R]",
        Tool::Ellipse => "Ellipse [E]",
        Tool::Marker => "Marker [M]",
        Tool::Highlight => "Highlight [H]",
        Tool::Text => "Text [T]",
        Tool::Step => "Step [N]",
        Tool::Pixelate => "Pixelate [B]",
        Tool::Spotlight => "Spotlight [F]",
        Tool::Magnify => "Magnify [Z]",
        Tool::Crop => "Crop [C]",
    }
}

/// What an action button's tip says. A video's Save burns the clip, which
/// has no Save As; in record mode Enter is what Record does.
pub(super) fn action_tip(a: Action, video: bool, record: bool) -> &'static str {
    match a {
        Action::Pin => "Pin over the screen",
        Action::Copy => "Copy [Ctrl]+[C]  // hold [Shift] to copy its text",
        Action::Save if video => "Save [Ctrl]+[S]",
        Action::Save => "Save [Ctrl]+[S]  // hold [Shift] to Save as",
        Action::Record if record => "Record [Enter]",
        Action::Record => "Record this region",
        Action::Close => "Close [Esc]",
    }
}

/// Between a tip and the panel it belongs to.
pub(super) const TOOLTIP_GAP: i32 = 6;

/// A tip's size for `label`: glass, 30 px tall.
pub(super) fn tooltip_size(label: &str) -> (i32, i32) { super::glass::tooltip_size(label) }

/// Where a column button's tip goes: level with the button and clear of
/// the whole column, on its right, or on its left when the right has no
/// room (and the right again when neither does).
///
/// The side is chosen once for the whole column, by `widest` (its longest
/// tip), so every tip opens the same way. Chosen per tip, the one long tip
/// (Highlight's) was the only one to flip in over the picture when the
/// column stood near the screen's edge (zoox 2026-11-20).
pub(super) fn tool_tip_spot(button: Rect4, panel: Rect4, label: &str, widest: i32, bounds: Rect4) -> (i32, i32) {
    let (w, h) = tooltip_size(label);
    let (bx, by, bw, bh) = bounds;
    let y = (button.1 + button.3 / 2 - h / 2).clamp(by + 4, (by + bh - h - 4).max(by + 4));
    let right = panel.0 + panel.2 + TOOLTIP_GAP;
    let fits_right = right + widest.max(w) <= bx + bw - 4;
    let fits_left = panel.0 - TOOLTIP_GAP - widest.max(w) >= bx + 4;
    let x = if !fits_right && fits_left { panel.0 - TOOLTIP_GAP - w } else { right };
    (x, y)
}

/// The longest tip in a column of `slots`, which picks the side all of
/// them open on.
pub(super) fn widest_slot_tip(slots: &[ToolSlot]) -> i32 {
    slots.iter().map(|&s| tooltip_size(slot_tip(s)).0).max().unwrap_or(0)
}

/// Where an action button's tip goes: centered on the button, just under
/// the whole row, or just over it when the screen ends below (Brandon
/// 2026-11-20: tips at the pointer covered the buttons, so "underneath it
/// and not overlapping it").
pub(super) fn action_tip_spot(button: Rect4, panel: Rect4, label: &str, bounds: Rect4) -> (i32, i32) {
    let (w, h) = tooltip_size(label);
    let (bx, by, bw, bh) = bounds;
    let x = (button.0 + button.2 / 2 - w / 2).clamp(bx + 4, (bx + bw - w - 4).max(bx + 4));
    let under = panel.1 + panel.3 + TOOLTIP_GAP;
    let over = panel.1 - TOOLTIP_GAP - h;
    let y = if under + h <= by + bh {
        under
    } else if over >= by {
        over
    } else {
        under.min(by + bh - h)
    };
    (x, y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_session_shows_its_tools_with_the_ink_slot_undo_and_redo_last() {
        for set in [ToolSet::Picker, ToolSet::Editor, ToolSet::Video] {
            let slots = set.slots();
            let tools = tool_count(slots);
            assert_eq!(&slots[tools..], &[ToolSlot::Ink, ToolSlot::Undo, ToolSlot::Redo], "{set:?}");
            // Every button's middle hit-tests back to it.
            for i in 0..slots.len() {
                let (x, y, w, h) = slot_rect(slots, (0, 0), i);
                assert_eq!(slot_at(slots, (0, 0), (x + w / 2, y + h / 2)).map(|(j, _)| j), Some(i));
            }
            // A separator closes each group, in the gap before the next one,
            // the last before the ink slot.
            let lines = separator_ys(slots, (0, 0));
            assert_eq!(lines.len(), 3, "{set:?}");
            let ink = slot_rect(slots, (0, 0), tools);
            let last_tool = slot_rect(slots, (0, 0), tools - 1);
            let line = *lines.last().unwrap();
            assert!(line >= last_tool.1 + last_tool.3 && line < ink.1, "{set:?}");
            assert_eq!(ink.1 - (last_tool.1 + last_tool.3), 13, "1 + 5 + 1 + 5 + 1 between the groups");
        }
        // The board's sizes: 6 px of glass, 30 px buttons 1 px apart.
        assert_eq!(tool_panel_dims(&EDITOR_SLOTS), (42, 543));
        assert_eq!(tool_panel_dims(ToolSet::Picker.slots()), (42, 512));
        assert_eq!(tool_panel_dims(ToolSet::Video.slots()), (42, 419));
        assert_eq!(slot_rect(&EDITOR_SLOTS, (0, 0), 1), (6, 37, 30, 30));
        // Pen to Ellipse, then Marker after the first separator.
        assert_eq!(slot_rect(&EDITOR_SLOTS, (0, 0), 5).1, 6 + 5 * 31 + 12);
        assert!(ToolSet::Editor.has(Tool::Crop) && !ToolSet::Picker.has(Tool::Crop));
        for t in [Tool::Spotlight, Tool::Magnify, Tool::Crop, Tool::Highlight] {
            assert!(!ToolSet::Video.has(t), "{t:?}");
        }
        assert_eq!(tool_count(&EDITOR_SLOTS), Tool::ALL.len());
    }

    #[test]
    fn every_tool_tip_names_the_key_that_picks_it() {
        for t in Tool::ALL {
            let tip = slot_tip(ToolSlot::Tool(t));
            let key = tip.rsplit('[').next().and_then(|k| k.chars().next()).unwrap();
            assert_eq!(Tool::from_key(key), Some(t), "{tip}");
        }
    }

    #[test]
    fn the_action_row_hangs_under_the_selection_and_flips_at_the_foot() {
        let screen = (0, 0, 1920, 1080);
        let (w, h) = action_panel_dims(&CAPTURE_ACTIONS);
        assert_eq!(action_panel_origin(screen, (200, 100, 600, 400), &CAPTURE_ACTIONS), (801 - w, 514));
        assert_eq!(action_panel_origin(screen, (200, 600, 600, 470), &CAPTURE_ACTIONS).1, 600 - h - PANEL_OFFSET);
        // Narrower than the row: it starts at the selection's left instead.
        assert_eq!(action_panel_origin(screen, (10, 100, 20, 20), &CAPTURE_ACTIONS).0, 9);
        for i in 0..CAPTURE_ACTIONS.len() {
            let (x, y, ..) = action_rect((0, 0), &CAPTURE_ACTIONS, i);
            assert_eq!(action_at((0, 0), (x + 1, y + 1), &CAPTURE_ACTIONS), Some((i, CAPTURE_ACTIONS[i])));
        }
    }

    #[test]
    fn a_column_held_at_the_top_stands_clear_of_the_action_row() {
        // Short and narrow at the monitor's top right: the column flips left,
        // is held at the top and runs past the selection's foot.
        let screen = (0, 0, 1920, 1080);
        let sel = (1800, 20, 100, 60);
        let (cw, ch) = tool_panel_dims(&EDITOR_SLOTS);
        let (cx, cy) = tool_panel_origin(&EDITOR_SLOTS, screen, sel);
        assert_eq!(cy, 0);
        assert!(cy + ch > sel.1 + sel.3 + PANEL_OFFSET, "the case under test");
        for actions in [&CAPTURE_ACTIONS[..], &LOCKED_ACTIONS[..]] {
            let (rx, ry) = action_panel_origin(screen, sel, actions);
            let (rw, rh) = action_panel_dims(actions);
            let apart = cx + cw <= rx || rx + rw <= cx || cy + ch <= ry || ry + rh <= cy;
            assert!(apart, "column ({cx}, {cy}) meets the row ({rx}, {ry})");
        }
        // A tall selection keeps its column beside it, foot on the frame line.
        let tall = (1800, 100, 100, 700);
        let (tx, ty) = tool_panel_origin(&EDITOR_SLOTS, screen, tall);
        assert_eq!((tx, ty + ch), (1800 - cw - PANEL_OFFSET, 801));
    }

    #[test]
    fn the_action_bar_reads_pin_save_record_copy_then_close_past_a_separator() {
        assert_eq!(CAPTURE_ACTIONS, [Action::Pin, Action::Save, Action::Record, Action::Copy, Action::Close]);
        assert_eq!(primary_action(&CAPTURE_ACTIONS), Some(Action::Copy));
        assert_eq!(primary_action(&RECORD_ACTIONS), Some(Action::Record));
        let rects = action_rects((0, 0), &LOCKED_ACTIONS);
        // 5 px of glass, 30 px tall buttons, 2 px apart.
        assert_eq!((rects[0].0, rects[0].1, rects[0].3), (5, 5, 30));
        assert_eq!(rects[1].0, rects[0].0 + rects[0].2 + 2);
        // Close: its icon alone, 37 px, after 16 px, the line and 2 px.
        let (copy, close) = (rects[2], rects[3]);
        assert_eq!(close.2, 37);
        assert_eq!(close.0, copy.0 + copy.2 + 16 + 1 + 2);
        assert_eq!(action_sep_x((0, 0), &LOCKED_ACTIONS), Some(copy.0 + copy.2 + 16));
        assert_eq!(action_panel_dims(&LOCKED_ACTIONS), (close.0 + close.2 + 5, 40));
        // Labeled buttons: 12 + 15 + 7 + the label + 12.
        assert!(rects[0].2 > 46 && rects[0].2 < 70, "{rects:?}");
    }

    #[test]
    fn tips_sit_clear_of_their_panel_wherever_it_is() {
        let overlap = |a: Rect4, b: Rect4| a.0 < b.0 + b.2 && b.0 < a.0 + a.2 && a.1 < b.1 + b.3 && b.1 < a.1 + a.3;
        let screen = (0, 0, 1920, 1080);
        let label = action_tip(Action::Copy, false, false);
        let (w, h) = tooltip_size(label);
        let (row_w, row_h) = action_panel_dims(&CAPTURE_ACTIONS);
        for row_y in [900, 2, 1080 - row_h] {
            let row = (800, row_y, row_w, row_h);
            for i in 0..CAPTURE_ACTIONS.len() {
                let button = action_rect((row.0, row.1), &CAPTURE_ACTIONS, i);
                let (x, y) = action_tip_spot(button, row, label, screen);
                assert!(!overlap((x, y, w, h), row), "row at {row_y}, button {i}");
                assert!((x + w / 2 - (button.0 + button.2 / 2)).abs() <= 1, "centered on button {i}");
                if row_y + row_h + TOOLTIP_GAP + h <= 1080 {
                    assert_eq!(y, row_y + row_h + TOOLTIP_GAP, "just under the row");
                } else {
                    assert_eq!(y + h + TOOLTIP_GAP, row_y, "just over it at the screen's foot");
                }
                assert!(x >= 0 && y >= 0 && x + w <= 1920 && y + h <= 1080);
            }
        }
        // Against the right edge the column's tip goes to its left.
        let label = slot_tip(ToolSlot::Tool(Tool::Rectangle));
        let (w, h) = tooltip_size(label);
        for column_x in [100, 1920 - 42] {
            let column = (column_x, 300, 42, 500);
            let (x, y) = tool_tip_spot((column_x + 6, 400, PANEL_BTN, PANEL_BTN), column, label, w, screen);
            assert!(!overlap((x, y, w, h), column), "column at {column_x}");
            assert_eq!(y + h / 2, 400 + PANEL_BTN / 2, "level with its button");
        }
    }

    /// A column with just room on its right for the short tips but not the
    /// longest: every tip still opens the same way, never one alone over
    /// the picture.
    #[test]
    fn every_tip_in_a_column_opens_on_the_same_side() {
        let screen = (0, 0, 1920, 1080);
        let widest = widest_slot_tip(&EDITOR_SLOTS);
        let shortest = EDITOR_SLOTS.iter().map(|&s| tooltip_size(slot_tip(s)).0).min().unwrap();
        assert!(widest > shortest);
        // Right of the column there is room for all but the widest.
        let column_x = 1920 - 4 - TOOLTIP_GAP - widest - 42 + 1;
        let column = (column_x, 300, 42, 500);
        let sides: Vec<bool> = EDITOR_SLOTS.iter().map(|&s| {
            let (x, _) = tool_tip_spot((column_x + 6, 400, PANEL_BTN, PANEL_BTN), column, slot_tip(s), widest, screen);
            x > column_x
        }).collect();
        assert!(sides.iter().all(|&right| right == sides[0]), "one side for the whole column: {sides:?}");
        assert!(!sides[0], "and here it is the left, where the widest fits");
    }
}
