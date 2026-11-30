//! What a click on a "saved" toast does (Windows).
//!
//! A toast from an app with no package and no COM server cannot call the app
//! back, so a click on one sent the plain way did nothing. Protocol
//! activation needs neither: the toast's click and its buttons are links in
//! Snapflare's own `snapflare:` scheme, Windows opens the link, and the
//! scheme's command (registered at every start, `HKCU\Software\Classes`)
//! starts this image as a `--toast-action <link>` child. The child shows the
//! file in File Explorer or opens it, and ends; the running app never hears
//! of it. Windows only (lib.rs).

use std::path::{Path, PathBuf};

use snapflare_core::brand;

/// What a toast's link asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastAction {
    /// The file, opened with its default app.
    Open,
    /// File Explorer, with the file selected.
    Show,
}

impl ToastAction {
    fn word(self) -> &'static str {
        match self { ToastAction::Open => "open", ToastAction::Show => "show" }
    }
}

/// The link for `action` on `file`: `snapflare:show?<the path, percent-encoded>`.
pub fn link(action: ToastAction, file: &Path) -> String {
    format!("{}:{}?{}", brand::URI_SCHEME, action.word(), encode(&file.to_string_lossy()))
}

/// What a link asks for, or `None` when it is not one of ours or names no
/// full path. A slash the shell may add after the word or at the end is
/// ignored.
pub fn parse(link: &str) -> Option<(ToastAction, PathBuf)> {
    let (scheme, rest) = link.split_once(':')?;
    if !scheme.eq_ignore_ascii_case(brand::URI_SCHEME) { return None; }
    let (word, path) = rest.split_once('?')?;
    let action = match word.trim_matches('/').to_ascii_lowercase().as_str() {
        "open" => ToastAction::Open,
        "show" => ToastAction::Show,
        _ => return None,
    };
    let path = PathBuf::from(decode(path.trim_end_matches('/'))?);
    path.is_absolute().then_some((action, path))
}

/// Whether Open may open `file`: only the kinds Snapflare saves. Any web
/// page can hand Windows a `snapflare:` link, so Open never starts a
/// program or a script.
pub fn may_open(file: &Path) -> bool {
    let ext = file.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
    matches!(ext.as_deref(), Some("png" | "jpg" | "jpeg" | "gif" | "mp4" | "mkv"))
}

/// Every byte but letters, digits and `-._~` as `%XX`.
fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 3);
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// `%XX` back to its byte; `None` for a broken escape or text that is not
/// UTF-8.
fn decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Text safe inside an XML element or a double-quoted attribute.
fn xml(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
    out
}

/// The toast: Windows' plain two-line layout (`ToastText02`, the one that
/// always displayed for our identity, launch.rs), and for a saved file a
/// click that shows it in its folder plus the Open and Show in folder
/// buttons.
pub fn toast_xml(title: &str, body: &str, saved: Option<&Path>) -> String {
    let texts = format!(
        r#"<visual><binding template="ToastText02"><text id="1">{}</text><text id="2">{}</text></binding></visual>"#,
        xml(title), xml(body),
    );
    let Some(file) = saved else { return format!("<toast>{texts}</toast>") };
    let show = xml(&link(ToastAction::Show, file));
    let open = xml(&link(ToastAction::Open, file));
    format!(
        concat!(
            r#"<toast launch="{show}" activationType="protocol">{texts}<actions>"#,
            r#"<action content="Open" activationType="protocol" arguments="{open}"/>"#,
            r#"<action content="Show in folder" activationType="protocol" arguments="{show}"/>"#,
            "</actions></toast>",
        ),
        show = show, open = open, texts = texts,
    )
}

/// `--toast-action` exit codes: the link did not parse (or Open was asked
/// of a kind it never opens), or Windows refused.
const BAD_LINK: i32 = 2;
const REFUSED: i32 = 1;

/// `--toast-action <link>`: Show starts File Explorer with the file
/// selected, Open opens it the way a double-click would. Its exit code.
pub fn child_mode(arg: Option<std::ffi::OsString>) -> i32 {
    use std::os::windows::process::CommandExt;
    use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY};
    let Some((action, file)) = arg.as_ref().and_then(|a| a.to_str()).and_then(parse) else { return BAD_LINK };
    if action == ToastAction::Open && !may_open(&file) { return BAD_LINK; }
    // Tests: the link is read, nothing opens.
    if crate::children::faking() { return 0; }
    // The click gave this child the foreground; what it starts may take it,
    // so the window comes up in front rather than behind.
    // SAFETY: a plain Win32 call with no pointers.
    let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    match action {
        // Explorer reads `/select,"<path>"` its own way, so the argument goes
        // as written, never re-quoted. A Windows path holds no `"`. A file
        // deleted or moved since its notice would make Explorer fall back to
        // the Desktop, so its folder opens instead (seen 2026-11-28).
        ToastAction::Show => {
            let shown = if file.exists() {
                format!("/select,\"{}\"", file.display())
            } else if let Some(folder) = file.parent().filter(|f| f.is_dir()) {
                format!("\"{}\"", folder.display())
            } else {
                return 0;
            };
            std::process::Command::new("explorer.exe").raw_arg(shown).spawn().map_or(REFUSED, |_| 0)
        }
        ToastAction::Open => {
            if crate::launch::shell_execute("open", &file.to_string_lossy()) > 32 { 0 } else { REFUSED }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_round_trips_a_path_with_spaces_and_letters_beyond_ascii() {
        let file = Path::new(r"C:\Users\someone\Videos\2026-11-28 10-03-20 café & co.gif");
        for action in [ToastAction::Open, ToastAction::Show] {
            let l = link(action, file);
            assert!(l.starts_with(&format!("snapflare:{}?C%3A%5CUsers", action.word())), "{l}");
            assert!(!l.contains(' ') && !l.contains('\\') && !l.contains('&'), "{l}");
            assert_eq!(parse(&l), Some((action, file.to_path_buf())));
        }
    }

    #[test]
    fn a_link_the_shell_reshaped_still_parses() {
        let file = PathBuf::from(r"C:\v\a b.mp4");
        assert_eq!(parse("SNAPFLARE:Show?C%3A%5Cv%5Ca%20b.mp4/"), Some((ToastAction::Show, file.clone())));
        assert_eq!(parse("snapflare://open/?C%3A%5Cv%5Ca%20b.mp4"), Some((ToastAction::Open, file.clone())));
        assert_eq!(parse(r"snapflare:show?C:\v\a b.mp4"), Some((ToastAction::Show, file)), "already decoded");
    }

    #[test]
    fn anything_else_is_not_a_link_of_ours() {
        for bad in ["", "snapflare:", "snapflare:show", "snapflare:delete?C%3A%5Cx.png", "https:show?C%3A%5Cx.png",
                    "snapflare:show?relative%5Cx.png", "snapflare:show?C%3A%5Cx%2", "snapflare:show?%FF%FE"] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn open_only_opens_the_kinds_snapflare_saves() {
        for ok in ["a.png", "a.JPG", "a.jpeg", "a.gif", "a.mp4", "a.MKV"] { assert!(may_open(Path::new(ok)), "{ok}"); }
        for no in ["a.exe", "a.bat", "a.cmd", "a.lnk", "a.url", "a.ps1", "a.png.exe", "a"] {
            assert!(!may_open(Path::new(no)), "{no}");
        }
    }

    #[test]
    fn a_saved_toast_clicks_through_to_its_folder_and_has_open_and_show_buttons() {
        let file = Path::new(r"C:\Users\someone\Videos\take 1.gif");
        let x = toast_xml("Snapflare: GIF saved", "Saved to Videos as take 1.gif", Some(file));
        let show = link(ToastAction::Show, file);
        let open = link(ToastAction::Open, file);
        assert!(x.starts_with(&format!(r#"<toast launch="{show}" activationType="protocol">"#)), "{x}");
        assert!(x.contains(r#"<binding template="ToastText02"><text id="1">Snapflare: GIF saved</text><text id="2">Saved to Videos as take 1.gif</text></binding>"#), "{x}");
        assert!(x.contains(&format!(r#"<action content="Open" activationType="protocol" arguments="{open}"/>"#)), "{x}");
        assert!(x.contains(&format!(r#"<action content="Show in folder" activationType="protocol" arguments="{show}"/>"#)), "{x}");
        assert!(x.ends_with("</actions></toast>"), "{x}");
        assert_eq!(x.matches("<action ").count(), 2);
    }

    #[test]
    fn a_plain_toast_has_no_click_and_its_text_is_escaped() {
        let x = toast_xml("Tom's <title>", "a & \"b\"", None);
        assert_eq!(x, concat!(
            r#"<toast><visual><binding template="ToastText02"><text id="1">Tom&apos;s &lt;title&gt;</text>"#,
            r#"<text id="2">a &amp; &quot;b&quot;</text></binding></visual></toast>"#,
        ));
        assert!(!x.contains('\''), "the XML goes inside a single-quoted PowerShell string");
    }
}
