//! The exclusion and the request channel (Windows).
//!
//! The exclusion is `LockFileEx` on byte 0 of `<state>\instance.lock`, opened
//! sharing reading and writing (never deletion), so a scanner opening the
//! file never reads as a running copy. The holder then makes the first
//! instance of a named pipe, `\\.\pipe\Snapflare-<name>` with a `<name>` of
//! 32 random hex digits drawn at each take, a DACL that admits only our own
//! account, a medium label (a launcher that isn't elevated reaches an
//! elevated holder) and remote clients refused, and writes the name into
//! `<state>\pipe-name` under a handle it keeps, sharing reading only. A name
//! drawn fresh is known to nobody before it exists, so another account
//! can't make it first.
//!
//! A later launch reads `pipe-name`, connects, writes one request frame and
//! reads one reply frame, each bounded. The holder's signals thread serves
//! the pipe with overlapped I/O on events in its wait ([`Channel`]), so it
//! never blocks on a slow client.

use std::io::Read as _;
use std::os::windows::fs::OpenOptionsExt as _;
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use snapflare_core::log;
use snapflare_core::run::{
    Answer, BuildStamp, LaunchReply, LaunchRequest, RequestKind, RunToken, REPLY_LIMIT, REQUEST_LIMIT,
};
use snapflare_platform::child_api::{HeldInstance, PipeListener, StateDir};
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    LocalFree, ERROR_IO_INCOMPLETE, ERROR_IO_PENDING, ERROR_LOCK_VIOLATION, ERROR_NO_DATA, ERROR_PIPE_BUSY,
    ERROR_PIPE_CONNECTED, GENERIC_READ, GENERIC_WRITE, HANDLE, HLOCAL, WAIT_OBJECT_0, WIN32_ERROR,
};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{GetTokenInformation, TokenUser, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FlushFileBuffers, LockFileEx, ReadFile, SetEndOfFile, WriteFile, FILE_ATTRIBUTE_NORMAL,
    FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_SHARE_MODE,
    FILE_SHARE_READ, FILE_SHARE_WRITE, LOCKFILE_EXCLUSIVE_LOCK, LOCKFILE_FAIL_IMMEDIATELY, OPEN_ALWAYS, OPEN_EXISTING,
    PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT,
};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientSessionId, SetNamedPipeHandleState, WaitNamedPipeW,
    PIPE_READMODE_MESSAGE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_MESSAGE,
};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, GetCurrentProcessId, OpenProcessToken, ResetEvent, WaitForSingleObject,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

use crate::state::{random_u64, wide};

/// The lock file in the state folder. Never written, never deleted.
const LOCK_FILE: &str = "instance.lock";
/// The file holding the channel's current name, written only by the holder.
const NAME_FILE: &str = "pipe-name";
/// Every channel name starts with this.
const PIPE_PREFIX: &str = r"\\.\pipe\Snapflare-";
/// The most pipe instances at once: the one waiting for a client and three
/// being served.
const INSTANCES: u32 = 4;
/// A launcher's turn between tries.
const TURN: Duration = Duration::from_millis(50);
/// A launcher's write of its request.
const WRITE_BOUND: Duration = Duration::from_secs(1);
/// A launcher's wait for the reply.
const REPLY_BOUND: Duration = Duration::from_secs(2);
/// The holder's read of a request and write of its reply, each.
const SERVE_BOUND: Duration = Duration::from_secs(1);
/// How long a launch with no answer at all keeps trying.
pub const LAUNCH_BUDGET: Duration = Duration::from_secs(10);
/// The same at sign-in, when the machine may be slow to settle.
pub const LOGIN_BUDGET: Duration = Duration::from_secs(60);
/// The longest a launch waits for a quitting holder to be gone.
pub const CLOSING_CAP: Duration = Duration::from_secs(60);

fn raw(h: &OwnedHandle) -> HANDLE { HANDLE(h.as_raw_handle()) }

fn own(h: HANDLE) -> OwnedHandle {
    // SAFETY: every caller passes a handle it just opened and owns.
    unsafe { OwnedHandle::from_raw_handle(h.0) }
}

fn is(e: &windows::core::Error, code: WIN32_ERROR) -> bool { e.code() == code.to_hresult() }

fn wide_str(text: &str) -> Vec<u16> { text.encode_utf16().chain([0]).collect() }

/// What a take of `instance.lock` found.
pub enum Took {
    /// The lock is ours and the channel made: keep it for the run.
    Holder(HeldInstance),
    /// Another copy holds it.
    Held,
    /// Nothing could be told (the file couldn't be opened, the channel
    /// couldn't be made); try again shortly.
    Busy { why: String },
}

/// One try at becoming the running copy.
pub fn take(dir: &StateDir) -> Took {
    let path = wide(&dir.path().join(LOCK_FILE));
    // Read access is all a byte-range lock needs; the file is never written.
    let opened = unsafe {
        CreateFileW(PCWSTR(path.as_ptr()), FILE_GENERIC_READ.0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_ALWAYS,
            FILE_ATTRIBUTE_NORMAL, None)
    };
    let lock = match opened {
        Ok(h) => own(h),
        Err(e) => return Took::Busy { why: format!("{LOCK_FILE}: {}", e.message()) },
    };
    let mut at_zero = OVERLAPPED::default();
    let locked = unsafe { LockFileEx(raw(&lock), LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY, None, 1, 0, &mut at_zero) };
    match locked {
        Ok(()) => {}
        Err(e) if is(&e, ERROR_LOCK_VIOLATION) => return Took::Held,
        Err(e) => return Took::Busy { why: format!("{LOCK_FILE}: {}", e.message()) },
    }
    let (pipe, name) = match first_instance() {
        Ok(made) => made,
        Err(why) => return Took::Busy { why },
    };
    match publish(dir, &name) {
        Ok(name_file) => Took::Holder(HeldInstance::from_parts(lock, name_file, PipeListener::from_parts(pipe, name))),
        Err(why) => Took::Busy { why },
    }
}

/// The channel's first instance under a fresh name. A name that exists
/// already (someone made it first) draws another, three times at most.
fn first_instance() -> Result<(OwnedHandle, String), String> {
    let mut why = String::new();
    for _ in 0..3 {
        let name = format!("{:016x}{:016x}", random_u64(), random_u64());
        match make_instance(&name, true) {
            Ok(pipe) => return Ok((pipe, name)),
            Err(e) => why = format!("the request channel: {}", e.message()),
        }
    }
    Err(why)
}

/// One pipe instance of `name`, its handle never inherited.
fn make_instance(name: &str, first: bool) -> windows::core::Result<OwnedHandle> {
    let sddl = wide_str(&format!("D:P(A;;GA;;;{})S:(ML;;NW;;;ME)", user_sid()?));
    let mut sd = PSECURITY_DESCRIPTOR::default();
    unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(PCWSTR(sddl.as_ptr()), SDDL_REVISION_1, &mut sd, None) }?;
    let sa = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: sd.0,
        bInheritHandle: false.into(),
    };
    let mut open = PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED;
    if first { open |= FILE_FLAG_FIRST_PIPE_INSTANCE; }
    let full = wide_str(&format!("{PIPE_PREFIX}{name}"));
    let pipe = unsafe {
        CreateNamedPipeW(PCWSTR(full.as_ptr()), open, PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_REJECT_REMOTE_CLIENTS,
            INSTANCES, REPLY_LIMIT as u32 * 4, REQUEST_LIMIT as u32, 0, Some(&sa))
    };
    let made = if pipe.is_invalid() { Err(windows::core::Error::from_thread()) } else { Ok(own(pipe)) };
    unsafe { let _ = LocalFree(Some(HLOCAL(sd.0))); }
    made
}

/// Our account's SID as text, read once from our own token.
pub(crate) fn user_sid() -> windows::core::Result<&'static str> {
    static SID: OnceLock<String> = OnceLock::new();
    if let Some(sid) = SID.get() { return Ok(sid); }
    let mut token = HANDLE::default();
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }?;
    let token = own(token);
    let mut len = 0u32;
    let _ = unsafe { GetTokenInformation(raw(&token), TokenUser, None, 0, &mut len) };
    // Aligned for TOKEN_USER's pointer.
    let mut buf = vec![0u64; (len as usize).div_ceil(8)];
    unsafe { GetTokenInformation(raw(&token), TokenUser, Some(buf.as_mut_ptr().cast()), len, &mut len) }?;
    // SAFETY: the buffer holds the TOKEN_USER just written into it.
    let user = unsafe { &*(buf.as_ptr() as *const TOKEN_USER) };
    let mut text = PWSTR::null();
    unsafe { ConvertSidToStringSidW(user.User.Sid, &mut text) }?;
    let sid = unsafe { text.to_string() }.unwrap_or_default();
    unsafe { let _ = LocalFree(Some(HLOCAL(text.0.cast()))); }
    Ok(SID.get_or_init(|| sid))
}

/// Writes `name` into `pipe-name` under a handle kept for the run, which
/// shares reading only: nobody replaces or deletes the name meanwhile.
fn publish(dir: &StateDir, name: &str) -> Result<OwnedHandle, String> {
    let path = wide(&dir.path().join(NAME_FILE));
    let why = |e: windows::core::Error| format!("{NAME_FILE}: {}", e.message());
    let file = unsafe {
        CreateFileW(PCWSTR(path.as_ptr()), FILE_GENERIC_WRITE.0, FILE_SHARE_READ, None, OPEN_ALWAYS,
            FILE_ATTRIBUTE_NORMAL, None)
    }.map_err(why)?;
    let file = own(file);
    let mut wrote = 0u32;
    unsafe { WriteFile(raw(&file), Some(name.as_bytes()), Some(&mut wrote), None) }.map_err(why)?;
    unsafe { SetEndOfFile(raw(&file)) }.map_err(why)?;
    unsafe { FlushFileBuffers(raw(&file)) }.map_err(why)?;
    Ok(file)
}

/// The channel's current name from `pipe-name`, when it holds one.
fn read_name(dir: &StateDir) -> Option<String> {
    let mut text = String::new();
    std::fs::OpenOptions::new().read(true).share_mode(7).open(dir.path().join(NAME_FILE)).ok()?
        .take(64).read_to_string(&mut text).ok()?;
    let name = text.trim();
    (name.len() == 32 && name.bytes().all(|b| b.is_ascii_hexdigit())).then(|| name.to_owned())
}

/// One request to the holder and its reply, each step bounded.
pub fn connect(dir: &StateDir, request: &LaunchRequest) -> Result<LaunchReply, String> {
    let name = read_name(dir).ok_or_else(|| "the running copy hasn't published its channel yet".to_owned())?;
    let full = wide_str(&format!("{PIPE_PREFIX}{name}"));
    let opened = unsafe {
        CreateFileW(PCWSTR(full.as_ptr()), GENERIC_READ.0 | GENERIC_WRITE.0, FILE_SHARE_MODE(0), None, OPEN_EXISTING,
            FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION, None)
    };
    let pipe = match opened {
        Ok(h) => own(h),
        Err(e) if is(&e, ERROR_PIPE_BUSY) => {
            // Every instance is serving someone: one comes free shortly.
            unsafe { let _ = WaitNamedPipeW(PCWSTR(full.as_ptr()), 100); }
            return Err("the running copy is busy".to_owned());
        }
        Err(e) => return Err(format!("the request channel: {}", e.message())),
    };
    unsafe { let _ = SetNamedPipeHandleState(raw(&pipe), Some(&PIPE_READMODE_MESSAGE), None, None); }
    let frame = request.to_frame().ok_or_else(|| "the request is too long".to_owned())?;
    bounded(&pipe, Io::Write(&frame), WRITE_BOUND)?;
    let mut buf = vec![0u8; REPLY_LIMIT + 1];
    let n = bounded(&pipe, Io::Read(&mut buf), REPLY_BOUND)?;
    LaunchReply::from_frame(&buf[..n]).ok_or_else(|| "the running copy's reply was broken".to_owned())
}

enum Io<'a> {
    Read(&'a mut [u8]),
    Write(&'a [u8]),
}

/// One overlapped read or write on `pipe`, given up after `bound`. A late
/// one is cancelled and its end waited for, so the buffer is never written
/// after this returns.
fn bounded(pipe: &OwnedHandle, io: Io<'_>, bound: Duration) -> Result<usize, String> {
    let event = unsafe { CreateEventW(None, true, false, None) }.map_err(|e| e.message())?;
    let event = own(event);
    let mut ov = OVERLAPPED { hEvent: raw(&event), ..Default::default() };
    let started = match io {
        Io::Read(buf) => unsafe { ReadFile(raw(pipe), Some(buf), None, Some(&mut ov)) },
        Io::Write(buf) => unsafe { WriteFile(raw(pipe), Some(buf), None, Some(&mut ov)) },
    };
    match started {
        Ok(()) => {}
        Err(e) if is(&e, ERROR_IO_PENDING) => {}
        Err(e) => return Err(format!("the request channel: {}", e.message())),
    }
    let mut n = 0u32;
    let ms = bound.as_millis().min(u128::from(u32::MAX - 1)) as u32;
    if unsafe { WaitForSingleObject(raw(&event), ms) } != WAIT_OBJECT_0 {
        unsafe {
            let _ = CancelIoEx(raw(pipe), Some(&ov));
            let _ = GetOverlappedResult(raw(pipe), &ov, &mut n, true);
        }
        return Err("the running copy didn't answer in time".to_owned());
    }
    unsafe { GetOverlappedResult(raw(pipe), &ov, &mut n, false) }
        .map_err(|e| format!("the request channel: {}", e.message()))?;
    Ok(n as usize)
}

/// How a launch ended.
pub enum Launched {
    /// This launch holds the lock now. `met` says it met a running copy
    /// first (one that ended before it answered).
    Holder { held: HeldInstance, met: bool },
    /// The running copy answered.
    Answered(LaunchReply),
    /// A copy holds the lock but never answered within the budget.
    NotAnswering,
    /// Neither the lock nor a running copy could be told within the budget.
    Unreachable { why: String },
}

/// Takes the lock, or hands `request` to the copy that holds it. For the
/// first `hold_off` (an update's relaunch, whose old copy is on its way out)
/// only the lock is tried; then, for up to `budget`, every 50 ms: the lock,
/// and while it is held the channel, until one lands. A holder answering
/// `Closing` is quitting: the budget starts again at each such answer, for
/// at most [`CLOSING_CAP`] from the first, so the take lands once it is gone.
pub fn launch(dir: &StateDir, request: &LaunchRequest, budget: Duration, hold_off: Duration) -> Launched {
    let start = Instant::now();
    let mut quiet_since = start;
    let mut closing: Option<Instant> = None;
    let mut met = false;
    let mut why = String::new();
    loop {
        match take(dir) {
            Took::Holder(held) => return Launched::Holder { held, met },
            Took::Busy { why: w } => why = w,
            Took::Held if start.elapsed() < hold_off => {}
            Took::Held => {
                met = true;
                match connect(dir, request) {
                    Ok(reply) if reply.answer == Answer::Closing => {
                        why = "the running copy is quitting".to_owned();
                        if closing.get_or_insert_with(Instant::now).elapsed() < CLOSING_CAP { quiet_since = Instant::now(); }
                    }
                    Ok(reply) => return Launched::Answered(reply),
                    Err(w) => why = w,
                }
            }
        }
        if start.elapsed() >= hold_off + budget && quiet_since.elapsed() >= budget {
            log!("instance: no answer within the launch's budget ({why})");
            return if met { Launched::NotAnswering } else { Launched::Unreachable { why } };
        }
        std::thread::sleep(TURN);
    }
}

/// The holder's side of the channel, run on the signals thread: every pipe
/// instance's step is overlapped with an event the thread waits on, and
/// [`Channel::turn`] moves each as far as it goes without waiting.
pub struct Channel {
    name: String,
    /// The instance waiting for its client.
    listener: Option<Op>,
    /// The instances being served.
    conns: Vec<Op>,
    me: RunToken,
    build: BuildStamp,
    session: u32,
    /// The loop is quitting for good: every request is answered `Closing`
    /// and none reaches it.
    closing: bool,
}

/// What one instance is doing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Stage {
    Connecting,
    Reading,
    Writing,
    /// The reply is written; waiting for the client to close after reading
    /// it (closing first could drop the reply).
    Draining,
}

/// One pipe instance and its one overlapped step.
struct Op {
    pipe: OwnedHandle,
    event: OwnedHandle,
    /// Boxed: the kernel writes it until the step ends, wherever the `Op`
    /// moves meanwhile.
    ov: Box<OVERLAPPED>,
    buf: Vec<u8>,
    stage: Stage,
    deadline: Option<Instant>,
    /// A step started and not yet seen to end.
    pending: bool,
    /// The step ended as it started (a client already connected).
    done_now: bool,
}

// SAFETY: the OVERLAPPED's event is our own handle, owned by the `Op`
// beside it; nothing else points into an `Op`, so moving it to the thread
// that serves the channel moves all of it.
unsafe impl Send for Op {}

impl Op {
    fn new(pipe: OwnedHandle) -> windows::core::Result<Op> {
        let event = own(unsafe { CreateEventW(None, true, false, None) }?);
        let ov = Box::new(OVERLAPPED { hEvent: raw(&event), ..Default::default() });
        Ok(Op { pipe, event, ov, buf: Vec::new(), stage: Stage::Connecting, deadline: None, pending: false, done_now: false })
    }

    /// Starts waiting for a client.
    fn connect(pipe: OwnedHandle) -> windows::core::Result<Op> {
        let mut op = Op::new(pipe)?;
        op.reset();
        match unsafe { ConnectNamedPipe(raw(&op.pipe), Some(&mut *op.ov)) } {
            Ok(()) => op.done_now = true,
            Err(e) if is(&e, ERROR_IO_PENDING) => op.pending = true,
            // A client came between the instance's make and this call, or
            // came, wrote and closed: its request is still there to read.
            Err(e) if is(&e, ERROR_PIPE_CONNECTED) || is(&e, ERROR_NO_DATA) => op.done_now = true,
            Err(e) => return Err(e),
        }
        Ok(op)
    }

    fn reset(&mut self) {
        unsafe { let _ = ResetEvent(raw(&self.event)); }
        *self.ov = OVERLAPPED { hEvent: raw(&self.event), ..Default::default() };
    }

    /// Starts a read (of the request, or of the client's close) or the
    /// reply's write, bounded by `SERVE_BOUND`.
    fn start(&mut self, stage: Stage) -> bool {
        self.reset();
        self.stage = stage;
        self.deadline = Some(Instant::now() + SERVE_BOUND);
        let started = match stage {
            Stage::Writing => unsafe { WriteFile(raw(&self.pipe), Some(self.buf.as_slice()), None, Some(&mut *self.ov)) },
            _ => unsafe { ReadFile(raw(&self.pipe), Some(self.buf.as_mut_slice()), None, Some(&mut *self.ov)) },
        };
        match started {
            Ok(()) => { self.pending = true; true }
            Err(e) if is(&e, ERROR_IO_PENDING) => { self.pending = true; true }
            Err(_) => false,
        }
    }

    /// The step's end, when it has ended: the bytes moved, or its error.
    fn poll(&mut self) -> Option<Result<usize, WIN32_ERROR>> {
        if std::mem::take(&mut self.done_now) { return Some(Ok(0)); }
        if !self.pending { return None; }
        let mut n = 0u32;
        match unsafe { GetOverlappedResult(raw(&self.pipe), &*self.ov, &mut n, false) } {
            Ok(()) => { self.pending = false; Some(Ok(n as usize)) }
            Err(e) if is(&e, ERROR_IO_INCOMPLETE) => None,
            Err(e) => { self.pending = false; Some(Err(WIN32_ERROR::from_error(&e).unwrap_or_default())) }
        }
    }
}

impl Drop for Op {
    fn drop(&mut self) {
        if self.pending {
            // The kernel must be done with the buffer and OVERLAPPED first.
            let mut n = 0u32;
            unsafe {
                let _ = CancelIoEx(raw(&self.pipe), Some(&*self.ov));
                let _ = GetOverlappedResult(raw(&self.pipe), &*self.ov, &mut n, true);
            }
        }
    }
}

impl Channel {
    /// Serves `listener` as run `me` of this build.
    pub fn new(listener: PipeListener, me: RunToken) -> Channel {
        let (pipe, name) = listener.into_parts();
        let mut session = 0u32;
        unsafe { let _ = ProcessIdToSessionId(GetCurrentProcessId(), &mut session); }
        let listener = Op::connect(pipe).map_err(|e| log!("instance: the request channel isn't listening ({e})")).ok();
        Channel { name, listener, conns: Vec::new(), me, build: BuildStamp::this(), session, closing: false }
    }

    /// From now on every request is answered `Closing`.
    pub fn set_closing(&mut self) { self.closing = true; }

    /// The events to wait on for this channel.
    pub fn events(&self) -> Vec<HANDLE> {
        self.listener.iter().chain(&self.conns).map(|op| raw(&op.event)).collect()
    }

    /// How long the wait may last before [`Channel::turn`] must run: until
    /// the nearest step's deadline, or `None` with none running.
    pub fn timeout(&self) -> Option<Duration> {
        let now = Instant::now();
        let soon = self.listener.iter().chain(&self.conns).any(|op| op.done_now).then_some(Duration::ZERO);
        soon.or_else(|| self.conns.iter().filter_map(|op| op.deadline).min().map(|d| d.saturating_duration_since(now)))
    }

    /// Moves every instance on as far as it goes without waiting. `act` gets
    /// each request the loop must see; its reply has said `Done`.
    pub fn turn(&mut self, act: &mut dyn FnMut(RequestKind)) {
        if self.listener.is_none() { self.listen(); }
        if let Some(Some(result)) = self.listener.as_mut().map(Op::poll) {
            let op = self.listener.take();
            // The next instance comes first, so the name never lapses.
            self.listen();
            match (op, result) {
                (Some(mut op), Ok(_)) => {
                    op.buf = vec![0; REQUEST_LIMIT + 1];
                    if op.start(Stage::Reading) { self.conns.push(op); }
                }
                (_, Err(e)) => log!("instance: a connection failed ({e:?})"),
                (None, _) => {}
            }
        }
        let now = Instant::now();
        let mut kept = Vec::with_capacity(self.conns.len());
        for mut op in std::mem::take(&mut self.conns) {
            let keep = match op.poll() {
                None => op.deadline.is_none_or(|d| now < d),
                Some(Err(_)) => false,
                Some(Ok(n)) => match op.stage {
                    Stage::Reading => {
                        let reply = self.answer(&op, n, act);
                        match reply.and_then(|r| r.to_frame()) {
                            Some(frame) => { op.buf = frame; op.start(Stage::Writing) }
                            None => false,
                        }
                    }
                    Stage::Writing => { op.buf = vec![0; 1]; op.start(Stage::Draining) }
                    Stage::Draining | Stage::Connecting => false,
                },
            };
            if keep { kept.push(op); }
        }
        self.conns = kept;
    }

    /// A new instance waiting for its client, unless all are in use.
    fn listen(&mut self) {
        if self.conns.len() as u32 + 1 > INSTANCES { return; }
        self.listener = make_instance(&self.name, false).and_then(Op::connect)
            .map_err(|e| log!("instance: no new channel instance ({e})"))
            .ok();
    }

    /// The reply to the request read into `op`, and the request handed to
    /// `act` when it is one the loop acts on. A broken frame gets none.
    fn answer(&self, op: &Op, n: usize, act: &mut dyn FnMut(RequestKind)) -> Option<LaunchReply> {
        let reply = |answer| LaunchReply { answer, holder: self.me, holder_build: self.build.clone() };
        let request = match LaunchRequest::from_frame(&op.buf[..n.min(op.buf.len())]) {
            None => { log!("instance: a broken request ({n} bytes), closed unanswered"); return None; }
            Some(Err(version)) => {
                log!("instance: a request of protocol {version}, refused");
                return Some(reply(Answer::RefusedBuild));
            }
            Some(Ok(request)) => request,
        };
        let mut session = self.session;
        unsafe { let _ = GetNamedPipeClientSessionId(raw(&op.pipe), &mut session); }
        // A mark is for the resource probe of whichever copy runs, so it
        // skips the build and session checks.
        let mark = matches!(request.kind, RequestKind::Mark { .. });
        let answer = if self.closing {
            Answer::Closing
        } else if request.build != self.build && !mark {
            Answer::RefusedBuild
        } else if session != self.session && !mark {
            Answer::OtherSession
        } else {
            act(request.kind.clone());
            Answer::Done
        };
        log!("instance: launch {} asked for {:?}: {answer:?}", request.from, request.kind);
        Some(reply(answer))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state;
    use std::io::BufRead as _;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};
    use windows::Win32::System::Threading::WaitForMultipleObjects;

    /// The state folder a child test process uses, set by its parent.
    const CHILD_DIR: &str = "SNAPFLARE_INSTANCE_TEST_DIR";

    /// A fresh state folder under the temp folder, removed at the end.
    struct TempState(PathBuf);

    impl TempState {
        fn new(tag: &str) -> TempState {
            let root = std::env::temp_dir().join(format!("snapflare-instance-test-{}-{tag}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            TempState(root)
        }
    }

    impl Drop for TempState {
        fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
    }

    /// This test binary run again as a child for test `name`, in `dir`.
    fn child(name: &str, dir: &Path) -> Command {
        let mut c = Command::new(std::env::current_exe().unwrap());
        c.args(["--exact", name, "--nocapture", "--test-threads=1"]).env(CHILD_DIR, dir).stdout(Stdio::piped());
        c
    }

    fn request(kind: RequestKind) -> LaunchRequest {
        LaunchRequest { kind, build: BuildStamp::this(), from: RunToken::from_raw(2) }
    }

    /// Serves `channel` for one turn after any of its events, or 50 ms.
    fn serve_once(channel: &mut Channel, asked: &mut Vec<RequestKind>) {
        let events = channel.events();
        if events.is_empty() { std::thread::sleep(Duration::from_millis(50)); } else {
            unsafe { WaitForMultipleObjects(&events, false, 50) };
        }
        channel.turn(&mut |k| asked.push(k));
    }

    #[test]
    fn a_second_take_from_a_child_is_refused_and_its_request_is_answered() {
        if let Some(dir) = std::env::var_os(CHILD_DIR) {
            // The child: a later launch in the same state folder.
            let dir = state::at(Path::new(&dir)).unwrap();
            println!("take: {}", if matches!(take(&dir), Took::Held) { "held" } else { "not held" });
            match launch(&dir, &request(RequestKind::Settings), Duration::from_secs(10), Duration::ZERO) {
                Launched::Answered(reply) => println!("answer: {:?} from {}", reply.answer, reply.holder),
                _ => println!("answer: none"),
            }
            return;
        }
        let temp = TempState::new("request");
        let dir = state::at(&temp.0).unwrap();
        let Took::Holder(mut held) = take(&dir) else { panic!("the first take holds") };
        assert!(matches!(take(&dir), Took::Held), "a second take in this process is refused too");
        let mut channel = Channel::new(held.take_listener().unwrap(), RunToken::from_raw(1));
        let mut later = child("instance::channel::tests::a_second_take_from_a_child_is_refused_and_its_request_is_answered", &temp.0)
            .spawn().unwrap();
        let mut asked = Vec::new();
        let give_up = Instant::now() + Duration::from_secs(30);
        while later.try_wait().unwrap().is_none() {
            assert!(Instant::now() < give_up, "the child never ended");
            serve_once(&mut channel, &mut asked);
        }
        let out = later.wait_with_output().unwrap();
        let out = String::from_utf8_lossy(&out.stdout);
        assert!(out.contains("take: held"), "{out}");
        assert!(out.contains("answer: Done from 0000000000000001"), "{out}");
        assert_eq!(asked, vec![RequestKind::Settings]);
    }

    #[test]
    fn another_build_is_refused_and_not_acted_on() {
        let temp = TempState::new("build");
        let dir = state::at(&temp.0).unwrap();
        let Took::Holder(mut held) = take(&dir) else { panic!() };
        let mut channel = Channel::new(held.take_listener().unwrap(), RunToken::from_raw(1));
        let mut other = request(RequestKind::Capture);
        other.build.version = "0.0.1".into();
        let path = dir.path().to_owned();
        let launcher = std::thread::spawn(move || {
            let dir = state::at(&path).unwrap();
            connect(&dir, &other).map(|r| r.answer)
        });
        let mut asked = Vec::new();
        while !launcher.is_finished() { serve_once(&mut channel, &mut asked); }
        assert_eq!(launcher.join().unwrap(), Ok(Answer::RefusedBuild));
        assert!(asked.is_empty());
    }

    /// A launch while the holder quits is answered `Closing` and reaches
    /// nothing.
    #[test]
    fn a_launch_during_quit_is_answered_closing_and_not_acted_on() {
        let temp = TempState::new("closing");
        let dir = state::at(&temp.0).unwrap();
        let Took::Holder(mut held) = take(&dir) else { panic!() };
        let mut channel = Channel::new(held.take_listener().unwrap(), RunToken::from_raw(1));
        channel.set_closing();
        let path = dir.path().to_owned();
        let launcher = std::thread::spawn(move || {
            let dir = state::at(&path).unwrap();
            connect(&dir, &request(RequestKind::Capture)).map(|r| r.answer)
        });
        let mut asked = Vec::new();
        while !launcher.is_finished() { serve_once(&mut channel, &mut asked); }
        assert_eq!(launcher.join().unwrap(), Ok(Answer::Closing));
        assert!(asked.is_empty());
    }

    #[test]
    fn the_holders_death_frees_the_lock() {
        if let Some(dir) = std::env::var_os(CHILD_DIR) {
            // The child: the running copy, until it is killed.
            let dir = state::at(Path::new(&dir)).unwrap();
            let Took::Holder(_held) = take(&dir) else { println!("not held"); return };
            println!("held");
            std::thread::sleep(Duration::from_secs(60));
            return;
        }
        let temp = TempState::new("death");
        let mut holder = child("instance::channel::tests::the_holders_death_frees_the_lock", &temp.0).spawn().unwrap();
        // libtest's own lines come first, and its test line runs into the
        // child's word, "held".
        let mut out = std::io::BufReader::new(holder.stdout.take().unwrap());
        loop {
            let mut line = String::new();
            assert!(out.read_line(&mut line).unwrap() > 0, "the child ended without holding the lock");
            assert!(!line.contains("not held"), "the child couldn't take the lock");
            if line.trim_end().ends_with("held") { break; }
        }
        let dir = state::at(&temp.0).unwrap();
        assert!(matches!(take(&dir), Took::Held), "the child holds it");
        holder.kill().unwrap();
        holder.wait().unwrap();
        assert!(matches!(take(&dir), Took::Holder(_)), "the next take after the kill wins at once");
    }
}
