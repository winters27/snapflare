//! TEXT and QR modes: what reading a picked region found, and what is
//! copied and said about it. The reading itself is a `Read` job's
//! (`snapflare_workers::read`): TEXT with the system's OCR, QR with `rqrr`.

/// A word read: its text, where it is in the picture's own pixels (x, y,
/// width, height), and its line (lines numbered in reading order).
#[derive(Debug, Clone, PartialEq)]
pub struct WordBox {
    pub text: String,
    pub rect: (f32, f32, f32, f32),
    pub line: usize,
}

/// What to read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadKind { Text, Qr }

/// What was read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadAnswer {
    /// The text, one line per line.
    Text(String),
    /// Each QR code's contents.
    Qr(Vec<String>),
    /// Nothing to read there.
    Nothing,
    /// The system couldn't read: the message says why, and how to fix it.
    Failed(String),
}

/// What one QR code holds, as far as what to do with it goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QrContent {
    /// A web page: `http` or `https` only, the one kind that may be opened.
    Link { url: String, host: String },
    /// A Wi-Fi network's name and password (the password is what is copied).
    Wifi { ssid: String, password: String },
    /// An email address, from a `mailto:` code.
    Email(String),
    /// A phone number, from a `tel:` code.
    Phone(String),
    /// Anything else, as it is.
    Text(String),
}

impl QrContent {
    /// Sort what a QR code says.
    pub fn of(raw: &str) -> QrContent {
        let t = raw.trim();
        let lower = t.to_ascii_lowercase();
        if let Some(host) = web_host(t) {
            return QrContent::Link { url: t.to_owned(), host };
        }
        if lower.starts_with("wifi:") {
            let fields = wifi_fields(&t[5..]);
            let get = |k: &str| fields.iter().find(|(key, _)| key.eq_ignore_ascii_case(k)).map(|(_, v)| v.clone());
            if let Some(ssid) = get("S") {
                return QrContent::Wifi { ssid, password: get("P").unwrap_or_default() };
            }
        }
        if lower.starts_with("mailto:") {
            let addr = t[7..].split('?').next().unwrap_or("").trim();
            if !addr.is_empty() { return QrContent::Email(addr.to_owned()); }
        }
        if lower.starts_with("tel:") {
            let num = t[4..].trim();
            if !num.is_empty() { return QrContent::Phone(num.to_owned()); }
        }
        QrContent::Text(raw.to_owned())
    }

    /// What goes on the clipboard for it.
    pub fn clipboard_text(&self) -> String {
        match self {
            QrContent::Link { url, .. } => url.clone(),
            // An open network has no password: its name is what is useful.
            QrContent::Wifi { ssid, password } if password.is_empty() => ssid.clone(),
            QrContent::Wifi { password, .. } => password.clone(),
            QrContent::Email(a) | QrContent::Phone(a) | QrContent::Text(a) => a.clone(),
        }
    }

    /// The pill once it is copied.
    pub fn copied_notice(&self) -> String {
        match self {
            QrContent::Link { host, .. } => format!("Copied link to {}", for_pill(host)),
            QrContent::Wifi { ssid, password } if password.is_empty() =>
                format!("Copied Wi-Fi name {}", for_pill(ssid)),
            QrContent::Wifi { ssid, .. } => format!("Copied Wi-Fi password for {}", for_pill(ssid)),
            QrContent::Email(_) => "Copied email address".to_owned(),
            QrContent::Phone(_) => "Copied phone number".to_owned(),
            QrContent::Text(_) => "Copied QR code text".to_owned(),
        }
    }
}

/// The host of an `http` or `https` link with nothing odd in it (no spaces
/// or control characters), lowercased, without a login or port.
fn web_host(t: &str) -> Option<String> {
    let lower = t.to_ascii_lowercase();
    let rest = ["https://", "http://"].iter().find_map(|p| lower.strip_prefix(p))?;
    if t.chars().any(|c| c.is_whitespace() || c.is_control()) { return None; }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = authority.rsplit('@').next().unwrap_or("");
    let host = match host.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or(""),
        None => host.split(':').next().unwrap_or(""),
    };
    (!host.is_empty()).then(|| host.to_owned())
}

/// A Wi-Fi code's `K:value;` fields, with `\;` `\,` `\:` `\\` `\"` unescaped.
fn wifi_fields(body: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut field = String::new();
    let mut chars = body.chars();
    let mut push = |f: &mut String| {
        if let Some((k, v)) = f.split_once(':') {
            let v = v.strip_prefix('"').and_then(|v| v.strip_suffix('"')).unwrap_or(v);
            out.push((k.to_owned(), v.to_owned()));
        }
        f.clear();
    };
    while let Some(c) = chars.next() {
        match c {
            // An escaped character: keep it, marked so `:` inside a value
            // does not split the key.
            '\\' => if let Some(n) = chars.next() { field.push(if n == ':' { '\u{1}' } else { n }); },
            ';' => push(&mut field),
            _ => field.push(c),
        }
    }
    push(&mut field);
    out.into_iter().map(|(k, v)| (k, v.replace('\u{1}', ":"))).collect()
}

/// A name for the pill: its font has ASCII only, and the pill one line.
fn for_pill(s: &str) -> String {
    const MAX: usize = 28;
    let ascii: String = s.chars().map(|c| if (' '..='~').contains(&c) { c } else { '?' }).collect();
    if ascii.chars().count() <= MAX { return ascii; }
    let cut: String = ascii.chars().take(MAX - 3).collect();
    format!("{cut}...")
}

impl ReadAnswer {
    /// What goes on the clipboard, if anything.
    pub fn clipboard_text(&self) -> Option<String> {
        match self {
            ReadAnswer::Text(t) => Some(t.clone()),
            ReadAnswer::Qr(codes) if codes.len() == 1 => Some(QrContent::of(&codes[0]).clipboard_text()),
            ReadAnswer::Qr(codes) => Some(codes.join("\n")),
            _ => None,
        }
    }

    /// The link to open instead of copying, when links open
    /// (`open_links`): one code, a web link.
    pub fn link_to_open(&self, open_links: bool) -> Option<(String, String)> {
        let ReadAnswer::Qr(codes) = self else { return None };
        if !open_links || codes.len() != 1 { return None; }
        match QrContent::of(&codes[0]) {
            QrContent::Link { url, host } => Some((url, host)),
            _ => None,
        }
    }

    /// The pill shown after a copy: what was copied, in a few words.
    pub fn notice(&self, kind: ReadKind) -> String {
        match (self, kind) {
            (ReadAnswer::Text(t), _) => match t.lines().count() {
                1 => "Copied 1 line of text".to_owned(),
                n => format!("Copied {n} lines of text"),
            },
            (ReadAnswer::Qr(c), _) if c.len() > 1 => format!("Copied {} QR codes", c.len()),
            (ReadAnswer::Qr(c), _) => QrContent::of(&c[0]).copied_notice(),
            (ReadAnswer::Nothing, ReadKind::Text) => "No text found there".to_owned(),
            (ReadAnswer::Nothing, ReadKind::Qr) => "No QR code found there".to_owned(),
            (ReadAnswer::Failed(_), _) => "Couldn't read it".to_owned(),
        }
    }
}

/// The pill once a QR link has been opened.
pub fn opened_notice(host: &str) -> String {
    format!("Opened {}", for_pill(host))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notices_say_what_was_copied() {
        assert_eq!(ReadAnswer::Text("a\nb".into()).notice(ReadKind::Text), "Copied 2 lines of text");
        assert_eq!(ReadAnswer::Text("a".into()).notice(ReadKind::Text), "Copied 1 line of text");
        assert_eq!(ReadAnswer::Qr(vec!["x".into()]).notice(ReadKind::Qr), "Copied QR code text");
        assert_eq!(ReadAnswer::Nothing.notice(ReadKind::Qr), "No QR code found there");
        assert_eq!(ReadAnswer::Nothing.clipboard_text(), None);
        assert_eq!(ReadAnswer::Qr(vec!["a".into(), "b".into()]).clipboard_text().as_deref(), Some("a\nb"));
    }

    #[test]
    fn a_qr_code_says_what_it_held() {
        let one = |s: &str| ReadAnswer::Qr(vec![s.to_owned()]);
        let link = one("https://user@GitHub.com:443/winters27/snapflare?x=1");
        assert_eq!(link.notice(ReadKind::Qr), "Copied link to github.com");
        assert_eq!(link.clipboard_text().as_deref(), Some("https://user@GitHub.com:443/winters27/snapflare?x=1"));
        let wifi = one(r#"WIFI:T:WPA;S:Home\;Net;P:"pa\:ss";;"#);
        assert_eq!(wifi.notice(ReadKind::Qr), "Copied Wi-Fi password for Home;Net");
        assert_eq!(wifi.clipboard_text().as_deref(), Some("pa:ss"));
        let open_wifi = one("WIFI:S:Cafe;T:nopass;;");
        assert_eq!(open_wifi.notice(ReadKind::Qr), "Copied Wi-Fi name Cafe");
        assert_eq!(open_wifi.clipboard_text().as_deref(), Some("Cafe"));
        let mail = one("mailto:hi@example.com?subject=Yo");
        assert_eq!((mail.notice(ReadKind::Qr).as_str(), mail.clipboard_text().as_deref()),
                   ("Copied email address", Some("hi@example.com")));
        let tel = one("TEL:+1 555 0100");
        assert_eq!((tel.notice(ReadKind::Qr).as_str(), tel.clipboard_text().as_deref()),
                   ("Copied phone number", Some("+1 555 0100")));
        // A long or non-ASCII name stays one line in the pill's font.
        let long = one("https://a-really-very-long-subdomain.example-domain.com/");
        assert_eq!(long.notice(ReadKind::Qr), "Copied link to a-really-very-long-subdom...");
    }

    #[test]
    fn only_a_lone_web_link_is_ever_opened() {
        let one = |s: &str| ReadAnswer::Qr(vec![s.to_owned()]);
        let link = one("https://example.com/a");
        assert_eq!(link.link_to_open(true), Some(("https://example.com/a".to_owned(), "example.com".to_owned())));
        assert_eq!(link.link_to_open(false), None, "the setting says copy");
        // Nothing that isn't a plain web page: other schemes, odd characters.
        for s in ["javascript:alert(1)", "file:///C:/Windows/notepad.exe", "ms-settings:display",
                  "https://exa mple.com", "https://", "ftp://example.com", "mailto:a@b.c"] {
            assert_eq!(one(s).link_to_open(true), None, "{s}");
        }
        // Two codes: copied together, not opened.
        assert_eq!(ReadAnswer::Qr(vec!["https://a.com".into(), "https://b.com".into()]).link_to_open(true), None);
        assert_eq!(ReadAnswer::Text("https://a.com".into()).link_to_open(true), None, "TEXT only copies");
        assert_eq!(opened_notice("example.com"), "Opened example.com");
    }
}
