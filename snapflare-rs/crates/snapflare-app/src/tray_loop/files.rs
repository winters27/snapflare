//! What the names of captures are built from. A `Save` job writes the
//! pictures (`snapflare_workers::save`), and a `VideoOpen` finds the newest
//! recording (`snapflare_workers::video`).

use chrono::Local;
use snapflare_core::file_name::NameFacts;
use snapflare_platform::windows_list::OnScreenWindow;
use image::RgbaImage;

/// Whether the point lies inside the `(x, y, w, h)` rectangle.
fn rect_holds(rect: (i32, i32, i32, i32), x: i32, y: i32) -> bool {
    let (left, top, w, h) = rect;
    x >= left && x < left + w && y >= top && y < top + h
}

/// The app and window title for a region of the screen (virtual-screen
/// pixels): the frontmost window under the region's middle, or two empty
/// strings over the bare desktop. A region more than half again the window's
/// area spans more than that one app, so it names none.
pub(super) fn facts_at(windows: &[OnScreenWindow], region: (i32, i32, i32, i32)) -> (String, String) {
    let (w, h) = (region.2 as i64, region.3 as i64);
    let middle = (region.0 + region.2 / 2, region.1 + region.3 / 2);
    let under = windows.iter().find(|win| rect_holds(win.rect, middle.0, middle.1));
    match under {
        Some(win) if w * h * 2 <= win.rect.2 as i64 * win.rect.3 as i64 * 3 => {
            (win.app.clone(), win.title.clone())
        }
        _ => (String::new(), String::new()),
    }
}

/// What the name of a screenshot is built from, as of now.
pub(super) fn name_facts(bmp: &RgbaImage) -> NameFacts {
    NameFacts::at(Local::now(), bmp.width(), bmp.height())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(rect: (i32, i32, i32, i32), title: &str) -> OnScreenWindow {
        OnScreenWindow { rect, title: title.into(), pid: 0, app: String::new(), hwnd: 0 }
    }

    #[test]
    fn a_region_is_named_for_the_window_under_it_but_a_screen_is_not() {
        let windows = vec![window((100, 100, 800, 600), "Notes"), window((0, 0, 1920, 1080), "Back")];
        assert_eq!(facts_at(&windows, (200, 200, 300, 200)).1, "Notes", "frontmost window under the middle");
        assert_eq!(facts_at(&windows, (1500, 900, 100, 100)).1, "Back");
        assert_eq!(facts_at(&windows, (-500, -500, 50, 50)), (String::new(), String::new()), "over nothing");
        // Centred in "Back" but half again its size: no one window's.
        assert_eq!(facts_at(&windows, (0, 0, 3600, 1000)).1, "", "much bigger than the window");
        assert_eq!(facts_at(&windows, (0, 0, 1900, 1000)).1, "Back");
    }

    #[test]
    fn a_rectangle_holds_its_top_left_but_not_its_far_edge() {
        assert!(rect_holds((10, 10, 5, 5), 10, 10));
        assert!(rect_holds((10, 10, 5, 5), 14, 14));
        assert!(!rect_holds((10, 10, 5, 5), 15, 10));
        assert!(!rect_holds((10, 10, 5, 5), 10, 15));
        assert!(!rect_holds((10, 10, 5, 5), 9, 12));
    }
}
