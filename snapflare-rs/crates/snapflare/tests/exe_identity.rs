#![allow(clippy::disallowed_methods, clippy::disallowed_types, clippy::disallowed_macros,
         reason = "TESTS: an integration test, never part of the app")]
//! The built exe carries its own name and icon, which Task Manager and
//! Explorer show; without them it was "snapflare.exe" with a blank icon.
#![cfg(windows)]

fn exe() -> Vec<u8> { std::fs::read(env!("CARGO_BIN_EXE_snapflare")).expect("the built exe") }

fn utf16(s: &str) -> Vec<u8> { s.encode_utf16().flat_map(u16::to_le_bytes).collect() }

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> { hay.windows(needle.len()).position(|w| w == needle) }

#[test]
fn the_exe_names_itself_snapflare_with_its_version() {
    let exe = exe();
    for (key, value) in [("FileDescription", "Snapflare"), ("ProductName", "Snapflare"),
                         ("FileVersion", env!("CARGO_PKG_VERSION")), ("ProductVersion", env!("CARGO_PKG_VERSION"))] {
        let key_at = find(&exe, &utf16(&format!("{key}\0"))).unwrap_or_else(|| panic!("no {key}"));
        let after = &exe[key_at..(key_at + 200).min(exe.len())];
        assert!(find(after, &utf16(&format!("{value}\0"))).is_some(), "{key} is not {value}");
    }
}

#[test]
fn the_exe_carries_every_size_of_its_icon() {
    let exe = exe();
    let ico = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../icons/Snapflare.ico")).expect("the icon");
    let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
    assert!(count >= 10, "{count} sizes");
    let word = |at: usize| u32::from_le_bytes(ico[at..at + 4].try_into().unwrap()) as usize;
    for i in 0..count {
        let entry = 6 + 16 * i;
        let (size, at) = (word(entry + 8), word(entry + 12));
        assert!(find(&exe, &ico[at..at + size]).is_some(), "the icon's picture {i} is not in the exe");
    }
}
