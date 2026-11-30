//! File dialogs and message boxes. On Windows each runs in a
//! `--file-dialog` child, so the shell's picker code (and the modules it
//! loads, which stay loaded) never enter our process: the `Dialog` job
//! starts the child, writes its one request line and reads its one answer
//! line. Elsewhere the job runs the dialog itself.

use std::path::PathBuf;

use serde_json::{json, Value};
use snapflare_core::log;
use snapflare_platform::child_api::KillSlot;
use snapflare_platform::jobs::{DialogAnswer, DialogAsk, DialogEvent, DialogJob};
use snapflare_platform::wake::WorkerToken;

/// What a dialog that ended with no answer says.
pub const CLOSED: &str = "The file dialog closed unexpectedly";

/// The `Dialog` job: says which child it started, then how the dialog
/// ended.
pub fn run(_t: &WorkerToken, job: DialogJob) {
    let events = job.events;
    let answer = ask(&job.ask, &job.stop, |pid| { let _ = events.send(DialogEvent::Spawned { pid }); });
    let _ = events.send(DialogEvent::Done(answer));
}

/// Shows `what` and waits for the person. `spawned` hears the child's pid
/// (Windows) before the request goes to it.
pub fn ask(what: &DialogAsk, stop: &KillSlot, spawned: impl FnOnce(u32)) -> DialogAnswer {
    #[cfg(windows)]
    return in_child(what, stop, spawned);
    #[cfg(not(windows))]
    {
        let _ = (stop, spawned);
        answer_here(what)
    }
}

#[cfg(windows)]
fn in_child(what: &DialogAsk, stop: &KillSlot, spawned: impl FnOnce(u32)) -> DialogAnswer {
    use std::io::{BufRead, Write};
    use std::process::Stdio;
    let mut cmd = crate::children::mode_command("--file-dialog");
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped());
    let mut child = match crate::children::spawn_child(&mut cmd, stop) {
        Ok(c) => c,
        Err(_) if stop.was_killed() => return DialogAnswer::Cancelled,
        Err(e) => {
            log!("snapflare: the file dialog didn't start: {e}");
            return DialogAnswer::Failed(CLOSED.to_owned());
        }
    };
    // The right to come to the front is ours while the asking window is in
    // front; the child gets it before it can show anything.
    // SAFETY: a plain Win32 call.
    unsafe { let _ = windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(child.id()); }
    spawned(child.id());
    // The child reads its request and then only its dialog: stdin closes here.
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(format!("{}\n", request_line(what)).as_bytes());
    }
    let mut line = String::new();
    if let Some(out) = child.stdout.take() {
        let _ = std::io::BufReader::new(out).read_line(&mut line);
    }
    let _ = child.wait();
    match parse_answer(&line) {
        Some(answer) => answer,
        None if stop.was_killed() => DialogAnswer::Cancelled,
        None => {
            log!("snapflare: the file dialog ended with no answer");
            DialogAnswer::Failed(CLOSED.to_owned())
        }
    }
}

/// `--file-dialog`: reads one request line, shows it, writes one answer
/// line. Its exit code.
pub fn child_mode() -> i32 {
    use std::io::Write;
    let mut line = String::new();
    if std::io::stdin().read_line(&mut line).is_err() { return 1; }
    let Some(what) = parse_request(&line) else { return 1 };
    let answer = if crate::children::faking() {
        match fake(&what) { Some(a) => a, None => return 3 }
    } else {
        answer_here(&what)
    };
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{}", answer_line(&answer));
    let _ = out.flush();
    0
}

/// Tests (debug builds with `SNAPFLARE_TEST_FAKE` set): a title of
/// `fake:exit` ends with no answer, `fake:hang` waits a minute, anything
/// else answers at once without showing a thing.
fn fake(what: &DialogAsk) -> Option<DialogAnswer> {
    let title = match what {
        DialogAsk::Open { title, .. } | DialogAsk::Save { title, .. } | DialogAsk::Folder { title, .. }
        | DialogAsk::Message { title, .. } => title.as_str(),
    };
    match title {
        "fake:exit" => None,
        "fake:hang" => {
            std::thread::sleep(std::time::Duration::from_secs(60));
            None
        }
        _ => Some(match what {
            DialogAsk::Message { .. } => DialogAnswer::Button("ok".into()),
            DialogAsk::Folder { start, .. } => DialogAnswer::Picked(vec![start.clone()]),
            DialogAsk::Open { start, .. } | DialogAsk::Save { start, .. } => DialogAnswer::Picked(vec![start.join(title)]),
        }),
    }
}

/// The dialog, shown on this thread, and how it ended.
fn answer_here(what: &DialogAsk) -> DialogAnswer {
    let picker = |title: &str, start: &PathBuf, filters: &[(String, Vec<String>)]| {
        let mut d = rfd::FileDialog::new().set_title(title).set_directory(start);
        for (name, exts) in filters { d = d.add_filter(name, exts); }
        d
    };
    let picked = |p: Option<PathBuf>| p.map_or(DialogAnswer::Cancelled, |p| DialogAnswer::Picked(vec![p]));
    match what {
        DialogAsk::Open { title, start, filters } => picked(picker(title, start, filters).pick_file()),
        DialogAsk::Save { title, start, file_name, filters } => {
            picked(picker(title, start, filters).set_file_name(file_name).save_file())
        }
        DialogAsk::Folder { title, start } => picked(picker(title, start, &[]).pick_folder()),
        DialogAsk::Message { title, body, error } => {
            message_box(title, body, *error);
            DialogAnswer::Button("ok".into())
        }
    }
}

/// A message with an OK button, shown on this thread until it is closed.
pub fn message_box(title: &str, body: &str, error: bool) {
    #[cfg(windows)]
    {
        use windows::core::HSTRING;
        use windows::Win32::UI::WindowsAndMessaging::{
            MessageBoxW, MB_ICONERROR, MB_ICONINFORMATION, MB_OK, MB_SETFOREGROUND,
        };
        let icon = if error { MB_ICONERROR } else { MB_ICONINFORMATION };
        // SAFETY: both strings live through the call.
        unsafe { MessageBoxW(None, &HSTRING::from(body), &HSTRING::from(title), MB_OK | icon | MB_SETFOREGROUND); }
    }
    #[cfg(not(windows))]
    {
        let level = if error { rfd::MessageLevel::Error } else { rfd::MessageLevel::Info };
        rfd::MessageDialog::new().set_level(level).set_title(title).set_description(body).show();
    }
}

fn path_text(p: &std::path::Path) -> String { p.to_string_lossy().into_owned() }

/// `what` as the child's request line.
pub fn request_line(what: &DialogAsk) -> String {
    let filters = |f: &[(String, Vec<String>)]| -> Value { f.iter().map(|(n, e)| json!([n, e])).collect() };
    let v = match what {
        DialogAsk::Open { title, start, filters: f } => {
            json!({ "kind": "open", "title": title, "start": path_text(start), "filters": filters(f), "owner": null })
        }
        DialogAsk::Save { title, start, file_name, filters: f } => json!({
            "kind": "save", "title": title, "start": path_text(start), "file_name": file_name,
            "filters": filters(f), "owner": null,
        }),
        DialogAsk::Folder { title, start } => {
            json!({ "kind": "folder", "title": title, "start": path_text(start), "owner": null })
        }
        DialogAsk::Message { title, body, error } => json!({ "kind": "message", "title": title, "body": body, "error": error }),
    };
    v.to_string()
}

/// A request line read back.
pub fn parse_request(line: &str) -> Option<DialogAsk> {
    let v: Value = serde_json::from_str(line.trim()).ok()?;
    let text = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_owned);
    let start = || text("start").map(PathBuf::from).unwrap_or_default();
    let filters = || -> Vec<(String, Vec<String>)> {
        v.get("filters").and_then(Value::as_array).map(|all| all.iter().filter_map(|f| {
            let name = f.get(0)?.as_str()?.to_owned();
            let exts = f.get(1)?.as_array()?.iter().filter_map(|e| e.as_str().map(str::to_owned)).collect();
            Some((name, exts))
        }).collect()).unwrap_or_default()
    };
    let title = text("title").unwrap_or_default();
    Some(match text("kind")?.as_str() {
        "open" => DialogAsk::Open { title, start: start(), filters: filters() },
        "save" => DialogAsk::Save { title, start: start(), file_name: text("file_name").unwrap_or_default(), filters: filters() },
        "folder" => DialogAsk::Folder { title, start: start() },
        "message" => DialogAsk::Message {
            title, body: text("body").unwrap_or_default(), error: v.get("error").and_then(Value::as_bool).unwrap_or(false),
        },
        _ => return None,
    })
}

/// `answer` as the child's answer line.
pub fn answer_line(answer: &DialogAnswer) -> String {
    match answer {
        DialogAnswer::Picked(paths) => json!({ "picked": paths.iter().map(|p| path_text(p)).collect::<Vec<_>>() }),
        DialogAnswer::Cancelled => json!({ "cancelled": true }),
        DialogAnswer::Button(b) => json!({ "button": b }),
        DialogAnswer::Failed(why) => json!({ "failed": why }),
    }
    .to_string()
}

/// An answer line read back; `None` for anything else (no answer at all).
pub fn parse_answer(line: &str) -> Option<DialogAnswer> {
    let v: Value = serde_json::from_str(line.trim()).ok()?;
    if let Some(paths) = v.get("picked").and_then(Value::as_array) {
        return Some(DialogAnswer::Picked(paths.iter().filter_map(|p| p.as_str().map(PathBuf::from)).collect()));
    }
    if v.get("cancelled").is_some() { return Some(DialogAnswer::Cancelled); }
    if let Some(b) = v.get("button").and_then(Value::as_str) { return Some(DialogAnswer::Button(b.to_owned())); }
    v.get("failed").and_then(Value::as_str).map(|w| DialogAnswer::Failed(w.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_and_answers_read_back_as_written() {
        let asks = [
            DialogAsk::Open { title: "Choose".into(), start: "C:\\Pictures".into(), filters: vec![("Images".into(), vec!["png".into(), "jpg".into()])] },
            DialogAsk::Save { title: "Save as".into(), start: "C:\\x".into(), file_name: "a b.png".into(), filters: vec![] },
            DialogAsk::Folder { title: "Folder".into(), start: "D:\\".into() },
            DialogAsk::Message { title: "Oops".into(), body: "line one\nline \"two\"".into(), error: true },
        ];
        for a in asks {
            let line = request_line(&a);
            assert!(!line.contains('\n'), "one line: {line}");
            assert_eq!(parse_request(&line), Some(a));
        }
        for a in [DialogAnswer::Picked(vec!["C:\\a.png".into()]), DialogAnswer::Cancelled, DialogAnswer::Button("ok".into()),
                  DialogAnswer::Failed("no".into())] {
            assert_eq!(parse_answer(&answer_line(&a)), Some(a));
        }
        assert_eq!(parse_answer(""), None, "no line is no answer");
    }
}
