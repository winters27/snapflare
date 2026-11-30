//! Launches: notifications and shell opens. Each starts a child or asks the
//! shell, and returns as soon as that is under way; what it opens outlives
//! Snapflare.

use std::process::{Command, Stdio};

use snapflare_core::log;
use snapflare_platform::jobs::{Launch, LaunchFailed, LaunchJob};
use snapflare_platform::wake::WorkerToken;

/// The `Launch` job: starts what it was asked to, and answers only when
/// that failed.
pub fn run(_t: &WorkerToken, job: LaunchJob) {
    let started = match &job.what {
        Launch::Toast { title, body, urgent, app_id, saved } => toast(title, body, *urgent, app_id, saved.as_deref()),
        Launch::Open { target } => open(target),
        Launch::Program { cmd, args } => Command::new(cmd)
            .args(*args)
            .spawn()
            .map(drop)
            .map_err(|e| format!("Couldn't open {cmd}: {e}")),
    };
    if let Err(why) = started {
        log!("snapflare: {why}");
        let _ = job.failed.send(LaunchFailed { on_fail: job.on_fail, why });
    }
}

/// `CREATE_NO_WINDOW`: keeps Windows from flashing a console for every child
/// process this app starts.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Stop `cmd` from opening a console window. A no-op away from Windows.
fn no_console_window(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// A command whose output is thrown away, for fire-and-forget helpers.
fn silent(program: &str) -> Command {
    let mut cmd = Command::new(program);
    cmd.stdout(Stdio::null()).stderr(Stdio::null());
    no_console_window(&mut cmd);
    cmd
}

/// Show a desktop toast through whatever the OS offers (`notify-send`,
/// `osascript`, a Windows toast through PowerShell). `urgent` keeps it up
/// for 5 s instead of 3 s where the OS lets us choose; `app_id` is the
/// identity a Windows toast goes out under. A Windows toast about a `saved`
/// file shows it in its folder when clicked and has Open and Show in folder
/// buttons (toast_action.rs).
pub fn toast(title: &str, body: &str, urgent: bool, app_id: &str, saved: Option<&std::path::Path>) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    let mut cmd = {
        let _ = (app_id, saved);
        let ms = if urgent { "5000" } else { "3000" };
        let mut cmd = silent("notify-send");
        cmd.args(["-a", "Snapflare", "-t", ms, title, body]);
        cmd
    };
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let _ = (urgent, app_id, saved);
        let quote = |text: &str| text.replace('"', "\\\"");
        let script = format!("display notification \"{}\" with title \"{}\"", quote(body), quote(title));
        let mut cmd = silent("osascript");
        cmd.args(["-e", &script]);
        cmd
    };
    #[cfg(target_os = "windows")]
    let mut cmd = {
        // The plain two-line template, through Windows PowerShell. Tried
        // 2026-11-20: the newer generic layout (the one that can carry a
        // logo) never displayed for this identity, sent this way or from the
        // process itself, while this one always did. Its XML is written
        // whole (toast_action.rs) so a saved file's toast can carry its
        // click and buttons.
        let _ = urgent;
        let mut cmd = silent("powershell");
        cmd.args(["-NoProfile", "-Command", &toast_script(title, body, app_id, saved)]);
        cmd
    };
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        let _ = (title, body, urgent, app_id, saved);
        return Ok(());
    }
    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
    cmd.spawn().map(drop).map_err(|e| format!("couldn't show a notification ({e})"))
}

/// The Windows PowerShell script that shows a toast: its XML loaded into
/// a WinRT XML document, shown under `app_id`.
#[cfg(target_os = "windows")]
fn toast_script(title: &str, body: &str, app_id: &str, saved: Option<&std::path::Path>) -> String {
    let quote = |text: &str| text.replace('\'', "''");
    let xml = crate::toast_action::toast_xml(title, body, saved);
    [
        "[Windows.UI.Notifications.ToastNotificationManager,Windows.UI.Notifications,ContentType=WindowsRuntime] | Out-Null;".to_owned(),
        "[Windows.Data.Xml.Dom.XmlDocument,Windows.Data.Xml.Dom.XmlDocument,ContentType=WindowsRuntime] | Out-Null;".to_owned(),
        "$x = New-Object Windows.Data.Xml.Dom.XmlDocument;".to_owned(),
        format!("$x.LoadXml('{}');", quote(&xml)),
        format!("[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier('{}').Show((New-Object Windows.UI.Notifications.ToastNotification $x));", quote(app_id)),
    ]
    .join(" ")
}

/// How long a `--shell-open` child waits on the shell before it ends itself.
pub const SHELL_OPEN_BOUND: std::time::Duration = std::time::Duration::from_secs(30);

/// A `--shell-open` child's exit codes: its argument did not parse, or the
/// shell had not answered by its bound. A refusal is `SHELL_REFUSED` plus
/// ShellExecute's own code.
const SHELL_BAD_ARG: i32 = 2;
const SHELL_TIMED_OUT: i32 = 3;
const SHELL_REFUSED: i32 = 1000;

/// Open a link, file, folder or settings page the way a double-click would.
///
/// Windows goes through ShellExecute, never `cmd /c start`: starting cmd from
/// a tray app flashes a console window on every click. It runs in a
/// `--shell-open` child, so the shell's modules never load into our
/// process; the child joins none of our jobs, so what it opens outlives us,
/// and its exit code says whether the shell took it.
pub fn open(target: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        let arg = serde_json::json!({ "verb": "open", "target": target, "bound_ms": SHELL_OPEN_BOUND.as_millis() as u64 });
        let mut cmd = crate::children::mode_command("--shell-open");
        cmd.arg(arg.to_string());
        let status = cmd.spawn().and_then(|mut child| child.wait()).map_err(|e| format!("couldn't open {target}: {e}"))?;
        match status.code() {
            Some(0) => Ok(()),
            Some(code) if code >= SHELL_REFUSED => {
                Err(format!("couldn't open {target}: ShellExecute returned {}", code - SHELL_REFUSED))
            }
            _ => Err(format!("couldn't open {target}: the shell didn't answer")),
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let opener = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
        Command::new(opener).arg(target).spawn().map(drop).map_err(|e| format!("couldn't open {target}: {e}"))
    }
}

/// `--shell-open <json>`: one `ShellExecuteW` of the argument's verb and
/// target, then the exit. It ends itself at the argument's bound whatever
/// the shell is doing. Its exit code.
#[cfg(target_os = "windows")]
pub fn shell_open_mode(arg: Option<std::ffi::OsString>) -> i32 {
    let parsed = arg.as_ref().and_then(|a| a.to_str()).and_then(|a| serde_json::from_str::<serde_json::Value>(a).ok());
    let Some(v) = parsed else { return SHELL_BAD_ARG };
    let Some(target) = v.get("target").and_then(|t| t.as_str()).map(str::to_owned) else { return SHELL_BAD_ARG };
    let verb = v.get("verb").and_then(|t| t.as_str()).unwrap_or("open").to_owned();
    let bound = v.get("bound_ms").and_then(|b| b.as_u64()).map_or(SHELL_OPEN_BOUND, std::time::Duration::from_millis);
    std::thread::spawn(move || {
        std::thread::sleep(bound);
        std::process::exit(SHELL_TIMED_OUT);
    });
    // Tests: `fake:hang` never answers, any other target opens nothing.
    if crate::children::faking() {
        if target == "fake:hang" { std::thread::sleep(std::time::Duration::from_secs(600)); }
        return 0;
    }
    let code = shell_execute(&verb, &target);
    if code > 32 { 0 } else { SHELL_REFUSED + code as i32 }
}

/// One `ShellExecuteW` of `verb` on `target`, from a child mode: its code,
/// where anything above 32 means the shell launched it.
#[cfg(target_os = "windows")]
pub(crate) fn shell_execute(verb: &str, target: &str) -> isize {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    // SAFETY: plain Win32 calls; both strings live through the call. The
    // shell asks for an apartment-threaded COM.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let (verb, target) = (HSTRING::from(verb), HSTRING::from(target));
        ShellExecuteW(None, PCWSTR(verb.as_ptr()), PCWSTR(target.as_ptr()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL).0
            as isize
    }
}

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use super::*;

    /// The toast's script, through the same command line, up to the toast
    /// Windows would show and no further: Windows' own XML reader takes the
    /// XML, and the notification it makes carries the click and both buttons.
    #[test]
    fn windows_reads_a_saved_toast_through_the_command_line() {
        let file = std::path::Path::new(r"C:\Users\me\Videos\Tom's clip & co.gif");
        let body = "Saved to Videos as Tom's clip & co.gif.\n\nTo draw on it, pick \"Annotate last recording\" in the tray menu.";
        let script = toast_script("Snapflare: GIF saved", body, "winters27.Snapflare", Some(file));
        let show = "[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier('winters27.Snapflare').Show(";
        assert_eq!(script.matches(show).count(), 1, "{script}");
        let check = format!(
            "$ErrorActionPreference = 'Stop'; {}; $c = $n.Content; \
             if ($c.GetElementsByTagName('action').Count -ne 2) {{ exit 4 }}; \
             $c.DocumentElement.GetAttribute('launch') + '|' + $c.GetElementsByTagName('text').Item(1).InnerText",
            script.replace(show, "$n = (").trim_end_matches(';'),
        );
        let out = Command::new("powershell").args(["-NoProfile", "-Command", &check]).stdin(Stdio::null()).output().unwrap();
        assert_eq!(out.status.code(), Some(0), "{}", String::from_utf8_lossy(&out.stderr));
        let said = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
        let link = crate::toast_action::link(crate::toast_action::ToastAction::Show, file);
        assert_eq!(said.trim_end(), format!("{link}|{body}"));
    }
}
