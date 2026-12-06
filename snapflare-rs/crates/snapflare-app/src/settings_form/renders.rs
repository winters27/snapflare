//! Settings drawn offscreen: every page, every Updates state, listening and
//! open-list states, for the polish pass beside the Main board.
//! `cargo test -p snapflare-app --bin snapflare -- --ignored settings_renders`
//! writes `target/renders/settings-*.png`.

use snapflare_core::hotkeys::HotkeyAction;
use snapflare_core::pixels::Pixels;
use snapflare_core::AppSettings;

use super::layout::{Ctl, Drop, Facts, Hold, Page, Seg};
use super::updates::{self, UpdatesInfo};
use super::view::State;
use crate::look::widgets::Sprites;
use crate::rebind::Target;

fn facts() -> Facts { Facts { scroll: true, cursor: true, print_screen_card: true, system_line: false, windows: true, ..Facts::plain() } }

fn state(page: Page, s: AppSettings, info: UpdatesInfo) -> State {
    let mut st = State::new(s, page, facts(), info);
    st.system.page = crate::system_shortcuts::page().filter(|p| p.is_windows());
    st.system.switch_name = "Use the Print screen key to open screen capture".into();
    st.system.switch_page = "Settings > Accessibility > Keyboard";
    // The folders the Files page names, as the probe would find them, so
    // its folder rows show their path line.
    if page == Page::Files {
        st.folders.screenshots = r"C:\Users\someone\Pictures\Screenshots".into();
        st.folders.recordings = r"C:\Users\someone\Videos\Snapflare".into();
    }
    st.relayout();
    st
}

fn render(st: &State) -> Vec<u32> {
    let (w, h) = (super::layout::WIN_W as usize, st.height as usize);
    let mut buf = vec![0u32; w * h];
    let field = crate::look::base::LightField::new(w as u32, h as u32, 1.0, crate::look::base::Expression::Primary);
    let mut out = Pixels::new(&mut buf, w, h);
    super::paint::frame(&mut out, st, &mut Sprites::default(), &field);
    buf
}

/// `st` as the glass shows it over the acrylic sheet of a dark desktop (a preview of the live
/// window; the live one has the blurred desktop there).
fn shown(st: &State) -> Vec<u32> {
    let mut buf = render(st);
    let (controls, groups) = super::view::present_faces(st);
    let faces = crate::look::glass::Faces { opaque: &controls, dense: &groups };
    crate::look::glass::preview_faces(&mut buf, super::layout::WIN_W as usize, st.look().glass().opacity, 0x363636, faces);
    buf
}

fn save(buf: &[u32], w: usize, h: usize, name: &str) {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/renders");
    std::fs::create_dir_all(&dir).unwrap();
    let img = image::RgbImage::from_fn(w as u32, h as u32, |x, y| {
        let c = buf[y as usize * w + x as usize];
        image::Rgb([(c >> 16) as u8, (c >> 8) as u8, c as u8])
    });
    img.save(dir.join(name)).unwrap();
}

/// Every page, and the black background, pixel for pixel as before the
/// grain and the logos were built in (the system's own page left out, so
/// the picture does not depend on the machine, and Files left out, since
/// its name preview shows the clock).
#[test]
fn settings_keeps_its_golden_pixels() {
    let black = AppSettings { background: "Black".into(), ..Default::default() };
    let mut cases: Vec<(Page, AppSettings)> = Page::ALL.iter().filter(|p| **p != Page::Files)
        .map(|p| (*p, AppSettings::default())).collect();
    cases.push((Page::General, black));
    let got: Vec<u64> = cases.into_iter().map(|(p, s)| {
        let mut st = state(p, s, UpdatesInfo::empty());
        st.system.page = None;
        st.relayout();
        crate::look::fingerprint(&render(&st))
    }).collect();
    assert_eq!(got, [4114016483066270978u64, 6880760985875768801, 3419857922186260504, 12758830637597794531, 11871574099301406714, 13604546175744874094, 13286531818443002379],
               "Settings' pixels changed");
}

#[test]
fn every_page_draws_inside_the_window() {
    for p in Page::ALL {
        let st = state(p, AppSettings::default(), UpdatesInfo::empty());
        let buf = render(&st);
        assert_eq!(buf.len(), 960 * st.height as usize);
        // Something was drawn below the strip on every page.
        assert!(buf[(st.layout.title_y as usize + 12) * 960..].iter().any(|&c| c > 0x808080), "{p:?} is blank");
    }
}

#[test]
fn the_update_cards_and_shortcut_messages_fit_their_slots() {
    use snapflare_core::text::ui;
    for (name, info) in updates::tests::every_state() {
        let st = state(Page::Updates, AppSettings::default(), info.clone());
        let buttons = super::paint::card_buttons(&st);
        let u = st.layout.updates.clone().unwrap();
        // Buttons stay on the card and clear of each other.
        for w in buttons.windows(2) { assert!(w[1].1 .0 + w[1].1 .2 + 8 <= w[0].1 .0, "{name}: buttons overlap"); }
        if let Some(last) = buttons.last() {
            assert!(last.1 .0 > u.card.0 + 200, "{name}: the buttons leave the text no room");
        }
        let c = updates::card(&info);
        assert!(!c.title.is_empty(), "{name}");
        // The title has the card's left room (a long reason is cut).
        let room = buttons.last().map_or(u.card.2 - 32, |(_, r, _)| r.0 - u.card.0 - 32);
        assert!(ui::width(&c.title, super::layout::label_style()) + 20.0 <= room as f32, "{name}: {}", c.title);
    }
    // The worst taken-chord message in the narrowest row's real slot: the
    // chord and "is already" always fit, so only the action's name is cut.
    let worst = snapflare_core::Hotkey {
        modifiers: snapflare_core::Modifiers::CONTROL | snapflare_core::Modifiers::SHIFT | snapflare_core::Modifiers::ALT | snapflare_core::Modifiers::SUPER,
        virtual_key: 0x2C,
    };
    let mut s = AppSettings::default();
    for a in HotkeyAction::ALL { s.set_hotkey_for(a, Some(worst)); }
    let st = state(Page::Shortcuts, s, UpdatesInfo::empty());
    let room = HotkeyAction::ALL.iter().map(|a| super::paint::shortcut_message_room(&st, *a)).fold(f32::MAX, f32::min);
    let msg = crate::rebind::taken_message(worst, HotkeyAction::CaptureLastRegion);
    let head = format!("{} is already ", crate::rebind::short_chord(worst));
    // The mark before a warning line takes 18 px of the room.
    let room = room - 18.0;
    assert!(ui::width(&head, super::layout::sub_style()) + 30.0 <= room, "{msg} in {room}");
    assert!(ui::fit_end(&msg, super::layout::sub_style(), room).starts_with(&head));
    // And the refusal always shows the whole chord and that it is taken.
    let refused = crate::rebind::refused_message(worst);
    let head = format!("{} is taken", crate::rebind::short_chord(worst));
    assert!(ui::fit_end(&refused, super::layout::sub_style(), room).starts_with(&head), "{refused} in {room}");
}

/// `st` drawn as the window draws it at `s`: its device frame, and the frame's
/// counts of sprites made for another scale and of logical read-backs.
fn render_at(st: &State, s: f32, cache: &mut Sprites) -> (Vec<u32>, usize, usize, (u64, u64)) {
    let d = |v: i32| snapflare_core::dpi::to_device(v as f32, s) as usize;
    let (w, h) = (d(super::layout::WIN_W), d(st.height));
    let mut buf = vec![0u32; w * h];
    let field = crate::look::base::LightField::new(w as u32, h as u32, s, crate::look::base::Expression::Primary);
    cache.set_scale(s);
    let mut dev = Pixels::new(&mut buf, w, h);
    let mut out = snapflare_core::pixels::Scaled::at(&mut dev, s, (0, 0), (super::layout::WIN_W, st.height));
    super::paint::frame(&mut out, st, cache, &field);
    let counts = out.counts();
    (buf, w, h, counts)
}

/// Every state the polish pass looks at, named.
fn all_states() -> Vec<(String, State)> {
    let base = AppSettings::default();
    let mut all: Vec<(String, State)> = Vec::new();
    for p in Page::ALL {
        all.push((p.name().to_lowercase(), state(p, base.clone(), UpdatesInfo::empty())));
    }
    let mut pink = base.clone();
    pink.theme = "Pink".into();
    all.push(("general-pink".into(), state(Page::General, pink, UpdatesInfo::empty())));
    let mut black = base.clone();
    black.background = "Black".into();
    all.push(("general-black".into(), state(Page::General, black, UpdatesInfo::empty())));
    for (name, info) in updates::tests::every_state() {
        all.push((format!("updates-{name}"), state(Page::Updates, base.clone(), info)));
    }
    let mut st = state(Page::Shortcuts, base.clone(), UpdatesInfo::empty());
    st.listening = Some(Target::Shortcut(HotkeyAction::CaptureText));
    st.listen_message = Some(crate::rebind::taken_message(snapflare_core::Hotkey { modifiers: snapflare_core::Modifiers::empty(), virtual_key: 0x2C }, HotkeyAction::Capture));
    st.portal = true;
    st.refused = vec![HotkeyAction::CaptureQr];
    st.relayout();
    all.push(("shortcuts-listening".into(), st));
    let mut st = state(Page::General, base.clone(), UpdatesInfo::empty());
    st.open_drop = Some((Drop::AfterCapture, 1));
    st.listening = Some(Target::Hold(Hold::Capture));
    st.relayout();
    all.push(("general-open-list".into(), st));
    let mut st = state(Page::Capture, base.clone(), UpdatesInfo::empty());
    st.focus = Some(Ctl::Seg(Seg::Frame, 0));
    st.focus_visible = true;
    st.hover = Some(Ctl::Seg(Seg::QrLinks, 1));
    all.push(("capture-focus".into(), st));
    for (name, st) in recording_states(&base) { all.push((format!("recording-{name}"), st)); }
    all
}

/// Every state at 150 % (Brandon's) and 175 % (a fraction that rounds both
/// ways): everything is made at the window's scale (no sprite made for
/// another) and nothing blends through logical blocks (which would flatten
/// the text under it); the frame is covered to its last row and column; and a
/// scrolled page still never shows over the strip.
#[test]
fn every_state_draws_at_every_scale() {
    let states = all_states();
    for s in [1.5f32, 1.75] {
        // One cache per scale, as a window keeps one.
        let mut cache = Sprites::default();
        for (name, st) in &states {
            let (buf, w, h, counts) = render_at(st, s, &mut cache);
            assert_eq!(counts, (0, 0), "{name} at {s}: (sprites made for another scale, logical read-backs)");
            assert!(buf[(h - 1) * w..].iter().any(|&c| c != 0) && (0..h).all(|y| buf[y * w + w - 1] != 0), "{name} at {s}: an edge is bare");
            if st.page_scroll > 0 {
                let (bare, ..) = render_at(&state(Page::About, st.draft.clone(), UpdatesInfo::empty()), s, &mut cache);
                let y = snapflare_core::dpi::to_device(30.0, s) as usize;
                let x0 = snapflare_core::dpi::to_device(super::layout::MAIN_X as f32, s) as usize;
                assert!((x0..x0 + 500).all(|x| buf[y * w + x] == bare[y * w + x]), "{name} at {s}: the page shows over the strip");
            }
        }
    }
}

#[test]
#[ignore]
fn settings_renders() {
    let base = AppSettings::default();
    for (name, st) in all_states() {
        save(&shown(&st), 960, st.height as usize, &format!("settings-{name}.png"));
        // At Brandon's two scales, for the polish pass.
        for s in [1.5f32, 2.0] {
            let (mut buf, w, h, _) = render_at(&st, s, &mut Sprites::default());
            let (controls, groups) = super::view::present_faces(&st);
            let faces = crate::look::glass::Faces { opaque: &controls, dense: &groups };
            crate::look::glass::preview_faces_at(&mut buf, w, st.look().glass().opacity, 0x363636, faces, s);
            save(&buf, w, h, &format!("settings-{name}@{}.png", (s * 100.0) as u32));
        }
    }
    // Shortcuts: listening with a refusal left in another row.
    let mut st = state(Page::Shortcuts, base.clone(), UpdatesInfo::empty());
    st.listening = Some(Target::Shortcut(HotkeyAction::CaptureText));
    st.listen_message = Some(crate::rebind::taken_message(snapflare_core::Hotkey { modifiers: snapflare_core::Modifiers::empty(), virtual_key: 0x2C }, HotkeyAction::Capture));
    st.left = Some((Target::Shortcut(HotkeyAction::CaptureQr), crate::rebind::refused_message(snapflare_core::Hotkey {
        modifiers: snapflare_core::Modifiers::CONTROL | snapflare_core::Modifiers::SHIFT | snapflare_core::Modifiers::ALT | snapflare_core::Modifiers::SUPER,
        virtual_key: 0x2C })));
    st.portal = true;
    st.refused = vec![HotkeyAction::CaptureQr];
    st.relayout();
    save(&shown(&st), 960, st.height as usize, "settings-shortcuts-listening-left.png");
    // Files with held copies waiting for a pick.
    use snapflare_core::run::{HeldNotice, WallTime};
    let mut st = state(Page::Files, base.clone(), UpdatesInfo::empty());
    st.held = vec![
        HeldNotice::Gone { nonce: 1, name: "Snapflare 2026-11-27 at 21.14.03.mp4".into(), drive: "NAS (\\\\nas\\clips)".into() },
        HeldNotice::NotWhole { nonce: 2, name: "demo.mkv".into(), drive: "OneDrive".into(), copy: true },
        HeldNotice::Unseen { drive: "E:".into(), bytes: 3 << 30, since: WallTime(0) },
    ];
    st.hover = Some(Ctl::Held(0, super::layout::HeldPick::PutBack));
    st.relayout();
    save(&shown(&st), 960, st.height as usize, "settings-files-held.png");
    // Files with copies kept until a restart on two drives, with and
    // without Fast Startup, and a told copy above them.
    use super::view::KeptRow;
    let kept = vec![KeptRow { drive: r"\\nas\clips".into(), files: 3, bytes: 1_400 << 20 },
                    KeptRow { drive: "E:".into(), files: 1, bytes: 220 << 20 }];
    for (name, fast) in [("settings-files-kept.png", false), ("settings-files-kept-fast-startup.png", true)] {
        let mut st = state(Page::Files, base.clone(), UpdatesInfo::empty());
        st.held = vec![HeldNotice::Gone { nonce: 1, name: "demo.mkv".into(), drive: r"\\nas\clips".into() }];
        (st.kept, st.fast_startup) = (kept.clone(), fast);
        st.hover = Some(Ctl::Kept(0));
        st.relayout();
        save(&shown(&st), 960, st.height as usize, name);
    }
}

/// A probe summary: the best encoder, and what the last recording saw.
fn summary(best: Option<snapflare_core::record::contract::EncoderKind>, hdr: bool) -> snapflare_core::record::contract::ProbeResult {
    snapflare_core::record::contract::ProbeResult::Summary {
        per_kind: Vec::new(), best, boxes: Vec::new(), cooldown_until: None, failures_in_a_row: 0, backoff_until: None,
        unsure_in_a_row: 0, last_run: None, hdr_seen: Some(hdr), identical_cards: Some(false), fallback: None,
    }
}

/// Microphones as the list mode names them, long and similar ones among them.
fn mics(n: usize) -> snapflare_core::record::contract::MicList {
    use snapflare_core::record::contract::{Mic, MicList};
    let names = ["Microphone (Realtek(R) Audio)", "Headset Microphone (HyperX Cloud Alpha Wireless USB Audio Device) Left",
                 "Headset Microphone (HyperX Cloud Alpha Wireless USB Audio Device) Right", "Desk mic", "Webcam (C920)",
                 "Line In (Focusrite Scarlett 2i2 USB)", "Stereo Mix", "Wave Link MicrophoneFX", "Studio", "Virtual Cable"];
    MicList::Mics {
        devices: (0..n).map(|i| Mic { id: format!("{{{i}}}"), name: names[i % names.len()].into(), is_default: i == 0 }).collect(),
        default_id: Some("{0}".into()),
    }
}

/// The Recording page in every state the polish pass looks at.
fn recording_states(base: &AppSettings) -> Vec<(&'static str, State)> {
    use snapflare_core::record::contract::EncoderKind;
    let at = |s: AppSettings, f: &dyn Fn(&mut State)| {
        let mut st = state(Page::Recording, s, UpdatesInfo::empty());
        st.rec = super::view::RecordingShown { summary: Some(summary(Some(EncoderKind::H264Nvenc), false)), mics: Some(mics(4)),
                                               ..Default::default() };
        f(&mut st);
        st.relayout();
        st
    };
    let mut gif = base.clone();
    gif.set_record_format(snapflare_core::settings::RecordFormat::Gif);
    let mut both = base.clone();
    both.record_sound = "Both".into();
    let mut missing = both.clone();
    missing.record_mic_id = "{gone}".into();
    missing.record_mic_name = "Headset Microphone (HyperX Cloud Alpha Wireless USB Audio Device) Left".into();
    let bottom = |st: &mut State| { st.more_open = true; st.relayout(); st.page_scroll = 10_000; };
    vec![
        ("closed", at(base.clone(), &|_| {})),
        ("closed-both", at(both.clone(), &|_| {})),
        ("closed-gif", at(gif.clone(), &|_| {})),
        ("mic-missing", at(missing, &|_| {})),
        ("looking", at(base.clone(), &|st| { st.rec.mics = None; st.rec.listing_mics = true; })),
        ("recording", at(base.clone(), &|st| st.rec.recording = true)),
        ("hover-more", at(base.clone(), &|st| st.hover = Some(Ctl::More))),
        ("open-top", at(both.clone(), &|st| st.more_open = true)),
        ("open-mid", at(both.clone(), &|st| { st.more_open = true; st.page_scroll = 220; })),
        ("open-bottom", at(both.clone(), &bottom)),
        ("open-gif-bottom", at(gif, &bottom)),
        ("open-probe-failed", at(base.clone(), &|st| { st.rec.summary = Some(summary(None, true)); bottom(st); st.page_scroll = 260; })),
        ("open-checking", at(base.clone(), &|st| { st.rec.probing = true; bottom(st); st.page_scroll = 260; })),
        ("open-focus", at(base.clone(), &|st| { bottom(st); st.focus = Some(Ctl::Seg(Seg::Encoder, 1)); st.focus_visible = true; st.bar_hover = true; })),
        ("mic-list", at(both, &|st| { st.rec.mics = Some(mics(10)); st.open_drop = Some((Drop::Mic, 2)); st.drop_top = 0; })),
    ]
}

/// The Recording page: every closed state is the same height and draws
/// inside the window, and an open, scrolled page draws nothing over the
/// strip.
#[test]
fn the_recording_page_draws_every_state_inside_its_viewport() {
    for (name, st) in recording_states(&AppSettings::default()) {
        assert_eq!(st.height, state(Page::General, AppSettings::default(), UpdatesInfo::empty()).height, "{name}");
        let buf = render(&st);
        assert_eq!(buf.len(), 960 * st.height as usize, "{name}");
        if st.page_scroll > 0 {
            // The strip's row under the title is the glass alone: the
            // scrolled page never shows through it.
            let bare = render(&state(Page::About, st.draft.clone(), UpdatesInfo::empty()));
            let y = 30usize;
            for x in super::layout::MAIN_X as usize..800 {
                assert_eq!(buf[y * 960 + x], bare[y * 960 + x], "{name}: the page shows at ({x}, {y})");
            }
        }
    }
}
