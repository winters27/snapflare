//! What the tray loop asks of the desktop itself: toasts, closing the shell's
//! own popups, opening links, and reading whether a key is held.

use std::sync::OnceLock;

use snapflare_core::log;
use snapflare_platform::jobs::{Launch, LaunchFailed, LaunchJob, OnFail};
use snapflare_platform::wake::{Entry, WakingSender};

use crate::wake::{LoopPool, WorkerKind};

/// Where launches go: the loop's pool, the `Launch` worker and the channel
/// a failed launch answers on. Process-wide, so a notice sent from any
/// thread is still a `Launch` job of the loop's pool.
struct Launcher {
    pool: LoopPool,
    entry: Entry<LaunchJob>,
    failed: WakingSender<LaunchFailed>,
}

static LAUNCHER: OnceLock<Launcher> = OnceLock::new();

/// Makes launches go to `entry` in this thread's pool, failures to `failed`.
/// Called once, on the loop's thread, as soon as its pool exists.
pub(super) fn install_launcher(entry: Entry<LaunchJob>, failed: WakingSender<LaunchFailed>) {
    let Some(pool) = crate::wake::loop_pool() else { return };
    let _ = LAUNCHER.set(Launcher { pool, entry, failed });
}

/// Starts a `Launch` job; `on_fail` says what the loop does if it fails.
pub(super) fn launch(what: Launch, on_fail: OnFail) {
    match LAUNCHER.get() {
        Some(l) => l.launch(what, on_fail),
        None => log!("snapflare: nothing can be launched yet, so {what:?} was dropped"),
    }
}

impl Launcher {
    fn launch(&self, what: Launch, on_fail: OnFail) {
        let failed = self.failed.clone();
        let fail = on_fail.clone();
        let job = LaunchJob { what, on_fail, failed: self.failed.clone() };
        let _ = self.pool.start_job(WorkerKind::Launch, self.entry, job, move |why| {
            let _ = failed.send(LaunchFailed { on_fail: fail, why });
        });
    }
}

/// The soak build's notice: no toast, a line in the run log.
#[cfg(feature = "soak")]
pub(crate) fn notify(title: &str, body: &str, _urgent: bool) {
    crate::probe::line(format!("notify: {title}: {body}"));
}

/// The soak build's saved notice: the same line.
#[cfg(feature = "soak")]
pub(crate) fn notify_saved(title: &str, body: &str, urgent: bool, _saved: &std::path::Path) {
    notify(title, body, urgent);
}

/// Show a desktop toast through whatever the OS offers, on a `Launch` job.
/// Best effort: a missing helper means no toast, logged. `urgent` keeps it
/// up for 5 s instead of 3 s where the OS lets us choose.
#[cfg(not(feature = "soak"))]
pub(crate) fn notify(title: &str, body: &str, urgent: bool) { send_toast(title, body, urgent, None) }

/// A notice about a file just saved. On Windows a click on it shows the
/// file in File Explorer, and its buttons open it or show it.
#[cfg(not(feature = "soak"))]
pub(crate) fn notify_saved(title: &str, body: &str, urgent: bool, saved: &std::path::Path) {
    send_toast(title, body, urgent, Some(saved.to_path_buf()))
}

#[cfg(not(feature = "soak"))]
fn send_toast(title: &str, body: &str, urgent: bool, saved: Option<std::path::PathBuf>) {
    #[cfg(target_os = "windows")]
    let app_id = crate::toast_identity::app_id();
    #[cfg(not(target_os = "windows"))]
    let app_id = "";
    launch(Launch::Toast { title: title.to_owned(), body: body.to_owned(), urgent, app_id, saved }, OnFail::Log);
}

/// Where a saved file went, in plain words: "Saved to Videos as
/// clip.gif", the folder by its own name rather than its whole path.
pub(crate) fn saved_to_words(path: &std::path::Path) -> String {
    let name = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
    match path.parent().filter(|p| !p.as_os_str().is_empty()) {
        Some(folder) => {
            let folder = folder.file_name().map_or_else(|| folder.display().to_string(), |n| n.to_string_lossy().into_owned());
            format!("Saved to {folder} as {name}")
        }
        None => format!("Saved as {name}"),
    }
}

/// Windows: close the tray's open popup menu and the hidden-icons flyout right
/// now, so the screen we are about to freeze does not have them in it. The
/// caller then waits a moment for the menu's fade to finish painting.
#[cfg(target_os = "windows")]
pub(super) fn dismiss_tray_flyouts() {
    use windows::core::w;
    use windows::Win32::UI::WindowsAndMessaging::{EndMenu, FindWindowW, ShowWindow, SW_HIDE};
    unsafe {
        // The tray menu is a popup menu of this thread once its click arrives.
        let _ = EndMenu();
        // Someone who reached our icon through the chevron has the overflow
        // flyout open; it stays until it is told to go. Absent is fine.
        let flyout = FindWindowW(w!("NotifyIconOverflowWindow"), None)
            .ok()
            .filter(|hwnd| !hwnd.is_invalid());
        if let Some(hwnd) = flyout {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }
}

/// The programs behind Windows' shell popups: Start, search, the notification
/// center and quick settings. Lowercase file names.
#[cfg(target_os = "windows")]
const SHELL_POPUP_HOSTS: [&str; 5] = [
    "startmenuexperiencehost.exe", "searchhost.exe", "searchapp.exe",
    "shellexperiencehost.exe", "shellhost.exe",
];

/// Whether a (lowercase) executable file name is one of the shell's popup hosts.
#[cfg(target_os = "windows")]
fn is_shell_popup_host(file: &str) -> bool {
    SHELL_POPUP_HOSTS.contains(&file)
}

/// The lowercase file name of the program that owns the foreground window.
#[cfg(target_os = "windows")]
fn foreground_program() -> Option<String> {
    use windows::core::PWSTR;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    unsafe {
        let window = GetForegroundWindow();
        if window.is_invalid() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(window, Some(&mut pid));
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 260];
        let mut len = buf.len() as u32;
        let asked = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(process);
        asked.ok()?;
        let full = String::from_utf16_lossy(&buf[..len as usize]);
        Some(full.rsplit('\\').next().unwrap_or("").to_ascii_lowercase())
    }
}

/// Windows: if the Start menu (or search, the notification center, quick
/// settings) has the keyboard, press Esc to close it. These draw in a layer
/// above every always-on-top window, so the capture screen would open
/// underneath them. Called once the screen is frozen, so they are already in
/// the picture. Nothing is ever sent to any other window.
#[cfg(target_os = "windows")]
pub(super) fn dismiss_shell_popups() {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VK_ESCAPE,
    };
    let Some(program) = foreground_program() else { return };
    if !is_shell_popup_host(&program) {
        return;
    }
    let press = |flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VK_ESCAPE, wScan: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
    };
    let esc_down_up = [press(Default::default()), press(KEYEVENTF_KEYUP)];
    unsafe {
        SendInput(&esc_down_up, std::mem::size_of::<INPUT>() as i32);
    }
}

/// Open a link, file or folder the way a double-click would, on a `Launch`
/// job. A failure is logged; the callers that offer something instead pass
/// their own `OnFail` to `launch`.
pub(super) fn open_url(url: &str) { launch(Launch::Open { target: url.to_owned() }, OnFail::Log) }

/// The system's own shortcuts page. Where it is a page the shell opens, that
/// is a `Launch` job and a failure answers through `on_fail`; so is a Linux
/// desktop's settings program.
pub(super) fn open_system_page(page: crate::system_shortcuts::Page, on_fail: OnFail) -> Result<(), String> {
    match page.uri().map(|target| Launch::Open { target }).or_else(|| page.program()) {
        Some(what) => { launch(what, on_fail); Ok(()) }
        None => Err("this page cannot be opened".into()),
    }
}

/// Whether `key` is held right now, anywhere on the desktop. Only Windows can
/// be asked; elsewhere the capture overlay reads it as the drag is let go.
pub(super) fn switch_key_down(key: snapflare_core::settings::SwitchKey) -> bool {
    #[cfg(windows)]
    {
        use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
        // The top bit says the key is down at this instant.
        let state = unsafe { GetAsyncKeyState(key.vk() as i32) } as u16;
        state & 0x8000 != 0
    }
    #[cfg(not(windows))]
    {
        let _ = key;
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use snapflare_platform::wake::{waking_channel, Waker, WorkerToken};

    fn never_runs(_t: &WorkerToken, _job: LaunchJob) { panic!("a refused launch never runs"); }

    #[test]
    fn a_launch_that_cannot_start_answers_its_own_failure() {
        let waker = Waker::new();
        crate::wake::install_pool(&waker);
        crate::wake::refuse_every_start();
        let (failed, answers) = waking_channel(&waker);
        let launcher = Launcher { pool: crate::wake::loop_pool().unwrap(), entry: Entry::new(never_runs), failed };
        launcher.launch(Launch::Open { target: "https://example.com".into() }, OnFail::CopyLink("the link".into()));
        let answer = answers.try_recv().expect("the failed start answers");
        assert_eq!(answer.on_fail, OnFail::CopyLink("the link".into()));
        assert!(!answer.why.is_empty());
    }

    #[test]
    fn a_copied_pill_sits_under_the_picture_and_on_its_screen() {
        let screen = snapflare_core::virtual_desktop::MonitorRect { x: 0, y: 0, width: 1920, height: 1080 };
        let (x, y) = crate::editor::toast_spot((100, 100, 400, 300), screen, (180, 32), 1.0);
        assert_eq!((x, y), (100 + (400 - 180) / 2, 100 + 300 + 12));
        // With no room underneath it rides up over the picture, still on screen.
        let (_, y) = crate::editor::toast_spot((100, 900, 400, 170), screen, (180, 32), 1.0);
        assert!(y + 32 <= 1080 - 12 && y < 900 + 170);
    }

    #[cfg(windows)]
    #[test]
    fn a_saved_file_is_named_with_its_folder_in_plain_words() {
        use std::path::Path;
        assert_eq!(saved_to_words(Path::new(r"C:\Users\someone\Videos\2026-11-28 10-03-20.gif")),
                   "Saved to Videos as 2026-11-28 10-03-20.gif");
        assert_eq!(saved_to_words(Path::new(r"C:\Users\someone\OneDrive\Pictures\Screenshots\shot.png")),
                   "Saved to Screenshots as shot.png");
        assert_eq!(saved_to_words(Path::new(r"D:\shot.png")), r"Saved to D:\ as shot.png", "a drive's root by its letter");
        assert_eq!(saved_to_words(Path::new("shot.png")), "Saved as shot.png");
    }

    #[cfg(windows)]
    #[test]
    fn only_the_shell_popup_hosts_are_closed_with_esc() {
        assert!(super::is_shell_popup_host("startmenuexperiencehost.exe"));
        assert!(super::is_shell_popup_host("shellhost.exe"));
        assert!(!super::is_shell_popup_host("notepad.exe"));
        assert!(!super::is_shell_popup_host(""));
    }

    #[cfg(not(windows))]
    #[test]
    fn the_switch_key_is_never_reported_held_off_windows() {
        assert!(!super::switch_key_down(snapflare_core::settings::SwitchKey::Shift));
    }
}
