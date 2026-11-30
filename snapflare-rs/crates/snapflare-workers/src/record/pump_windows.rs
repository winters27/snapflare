//! The `--audio-pump` child on Windows: one WASAPI source (a microphone or
//! what the speakers play, in loopback) sent to one FFmpeg input per part
//! over a named pipe.
//!
//! Four threads, each started once: the child's main thread reads the
//! session's requests from stdin; `pump-dev` reads the device, places its
//! packets on the part's base and writes the pipe, waking at least every
//! 20 ms so silence is zero-filled on time; `pump-open` opens the device
//! (`Activate`, `Initialize`, `GetService`), so a slow driver never stops
//! `pump-dev`'s wake; `pump-report` writes a `Tick` once a second for the
//! child's whole life. A device error ends only this child's stream (it
//! zero-fills and reopens), never Snapflare.

use std::collections::VecDeque;
use std::io::Write;
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use snapflare_core::record::contract::{
    Mic, MicList, PartEndWhy, PumpOpen, PumpOpenWhy, PumpReport, PumpRequest, PumpSource,
};
use snapflare_core::time::{filetime_to_ns, hns_to_ns};
use snapflare_platform::time::qpc_now;
use snapflare_platform::wake::{start_named, Body};
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    LocalFree, ERROR_BROKEN_PIPE, ERROR_IO_INCOMPLETE, ERROR_IO_PENDING, ERROR_NO_DATA,
    ERROR_PIPE_CONNECTED, FILETIME, HANDLE, HLOCAL, WAIT_OBJECT_0, WIN32_ERROR,
};
use windows::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::Storage::FileSystem::{WriteFile, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_OUTBOUND};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeClientProcessId, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows::Win32::System::Threading::{
    CreateEventW, GetProcessTimes, OpenProcess, QueryFullProcessImageNameW, ResetEvent, SetEvent,
    WaitForMultipleObjects, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

use super::pump_place::{Fit, Observed, PartClock};
use super::pump_queue::Queue;

/// What every part's pipe name starts with.
pub(crate) const PIPE_PREFIX: &str = r"\\.\pipe\snapflare-rec-";
/// The pipe's out-buffer.
const PIPE_BUFFER: u32 = 256 * 1024;
/// The most one write takes from the queue.
const WRITE_MAX: usize = 64 * 1024;
/// The device thread's longest sleep.
const WAKE_MS: u32 = 20;
/// A wake-to-wake gap past this is a stall.
const STALL_NS: i64 = 2_000_000_000;
/// A device open's bound, and the retry after a lost device.
const OPEN_BOUND_NS: i64 = 5_000_000_000;
const RETRY_NS: i64 = 2_000_000_000;
/// The device closes after this long with no part.
const IDLE_CLOSE_NS: i64 = 30_000_000_000;
/// The two open failures with their own advice: blocked by the privacy
/// settings, and no such device.
const E_ACCESSDENIED: i32 = 0x8007_0005_u32 as i32;
const E_NOTFOUND: i32 = 0x8007_0490_u32 as i32;

/// Exit codes: a first open failed (after `OpenFailed`), or a fatal end
/// (after `Fatal`).
pub(crate) const EXIT_OPEN_FAILED: i32 = 3;
pub(crate) const EXIT_FATAL: i32 = 4;

// ---- Small Win32 helpers -----------------------------------------------------

fn raw(h: &OwnedHandle) -> HANDLE { HANDLE(h.as_raw_handle()) }

fn own(h: HANDLE) -> OwnedHandle {
    // SAFETY: every caller passes a handle it just opened and owns.
    unsafe { OwnedHandle::from_raw_handle(h.0) }
}

fn is(e: &windows::core::Error, code: WIN32_ERROR) -> bool { e.code() == code.to_hresult() }

fn wide(text: &str) -> Vec<u16> { text.encode_utf16().chain([0]).collect() }

/// A manual-reset (`manual`) or auto-reset event.
fn event(manual: bool) -> std::io::Result<OwnedHandle> {
    unsafe { CreateEventW(None, manual, false, None) }.map(own).map_err(std::io::Error::other)
}

fn set(event: &OwnedHandle) { unsafe { let _ = SetEvent(raw(event)); } }

/// A process's creation time in ns since 1970, read through `handle`.
pub(crate) fn created_ns_of(handle: HANDLE) -> Option<i64> {
    let (mut created, mut exited, mut kernel, mut user) =
        (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
    unsafe { GetProcessTimes(handle, &mut created, &mut exited, &mut kernel, &mut user) }.ok()?;
    Some(filetime_to_ns((u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime)))
}

/// Process `pid`'s creation time and image, while it runs.
fn process_facts(pid: u32) -> Option<(i64, PathBuf)> {
    let h = own(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?);
    let created = created_ns_of(raw(&h))?;
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    let image = unsafe { QueryFullProcessImageNameW(raw(&h), PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len) }
        .map(|()| PathBuf::from(String::from_utf16_lossy(&buf[..len as usize])))
        .unwrap_or_default();
    Some((created, image))
}

// ---- One part's pipe -----------------------------------------------------------

/// What a look at the pipe found.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum PipeStep {
    /// Nothing in flight.
    Idle,
    /// The connect or a write is still in flight.
    Busy,
    /// A client connected: its pid.
    Connected(u32),
    /// A write finished with this many bytes.
    Wrote(u32),
    /// FFmpeg closed its end, or the pipe failed.
    Broken,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum InFlight {
    Connect,
    Write,
}

/// One part's pipe server: created by this child, outbound and overlapped,
/// byte mode, one instance (`FILE_FLAG_FIRST_PIPE_INSTANCE`, so a pipe of
/// that name made by anyone else first fails ours), no remote clients, and
/// a DACL for our own account only, never inherited.
pub(crate) struct PartPipe {
    pipe: OwnedHandle,
    event: OwnedHandle,
    /// Boxed: the kernel holds its address while an I/O is in flight.
    ov: Box<OVERLAPPED>,
    in_flight: Option<InFlight>,
    /// A connect that finished inside `ConnectNamedPipe` itself.
    connected_now: bool,
}

// SAFETY: the OVERLAPPED is boxed beside its pipe and event; nothing else
// points into a `PartPipe`, so moving it moves all of it.
unsafe impl Send for PartPipe {}

impl PartPipe {
    /// Makes the pipe `name` and starts waiting for its client.
    pub(crate) fn create(name: &str) -> windows::core::Result<PartPipe> {
        let sddl = wide(&format!("D:P(A;;GA;;;{})", crate::instance::user_sid()?));
        let mut sd = PSECURITY_DESCRIPTOR::default();
        unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(PCWSTR(sddl.as_ptr()), SDDL_REVISION_1, &mut sd, None) }?;
        let sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd.0,
            bInheritHandle: false.into(),
        };
        let full = wide(name);
        let pipe = unsafe {
            CreateNamedPipeW(PCWSTR(full.as_ptr()), PIPE_ACCESS_OUTBOUND | FILE_FLAG_OVERLAPPED | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS, 1, PIPE_BUFFER, 0, 0, Some(&sa))
        };
        let made = if pipe.is_invalid() { Err(windows::core::Error::from_thread()) } else { Ok(own(pipe)) };
        unsafe { let _ = LocalFree(Some(HLOCAL(sd.0))); }
        let pipe = made?;
        let event = own(unsafe { CreateEventW(None, true, false, None) }?);
        let ov = Box::new(OVERLAPPED { hEvent: raw(&event), ..Default::default() });
        let mut part = PartPipe { pipe, event, ov, in_flight: None, connected_now: false };
        part.reset();
        match unsafe { ConnectNamedPipe(raw(&part.pipe), Some(&mut *part.ov)) } {
            Ok(()) => part.connected_now = true,
            Err(e) if is(&e, ERROR_IO_PENDING) => part.in_flight = Some(InFlight::Connect),
            // FFmpeg opened the pipe before the connect: that is success.
            Err(e) if is(&e, ERROR_PIPE_CONNECTED) => part.connected_now = true,
            Err(e) => return Err(e),
        }
        Ok(part)
    }

    /// The server handle's value in this process.
    pub(crate) fn server(&self) -> u64 { self.pipe.as_raw_handle() as usize as u64 }

    /// The event to wait on while an I/O is in flight.
    fn waitable(&self) -> Option<HANDLE> { self.in_flight.map(|_| raw(&self.event)) }

    fn reset(&mut self) {
        unsafe { let _ = ResetEvent(raw(&self.event)); }
        *self.ov = OVERLAPPED { hEvent: raw(&self.event), ..Default::default() };
    }

    fn client_pid(&self) -> u32 {
        let mut pid = 0u32;
        unsafe { let _ = GetNamedPipeClientProcessId(raw(&self.pipe), &mut pid); }
        pid
    }

    /// How the connect or the write in flight stands.
    pub(crate) fn poll(&mut self) -> PipeStep {
        if std::mem::take(&mut self.connected_now) { return PipeStep::Connected(self.client_pid()); }
        let Some(what) = self.in_flight else { return PipeStep::Idle };
        let mut n = 0u32;
        match unsafe { GetOverlappedResult(raw(&self.pipe), &*self.ov, &mut n, false) } {
            Ok(()) => {
                self.in_flight = None;
                match what {
                    InFlight::Connect => PipeStep::Connected(self.client_pid()),
                    InFlight::Write => PipeStep::Wrote(n),
                }
            }
            Err(e) if is(&e, ERROR_IO_INCOMPLETE) => PipeStep::Busy,
            Err(_) => { self.in_flight = None; PipeStep::Broken }
        }
    }

    /// Starts writing `bytes`, which must stay where they are until a
    /// `poll` answers `Wrote` or `Broken`, or [`PartPipe::end`] returns.
    pub(crate) fn start_write(&mut self, bytes: &[u8]) -> PipeStep {
        self.reset();
        match unsafe { WriteFile(raw(&self.pipe), Some(bytes), None, Some(&mut *self.ov)) } {
            Ok(()) => { self.in_flight = Some(InFlight::Write); PipeStep::Busy }
            Err(e) if is(&e, ERROR_IO_PENDING) => { self.in_flight = Some(InFlight::Write); PipeStep::Busy }
            Err(e) if is(&e, ERROR_BROKEN_PIPE) || is(&e, ERROR_NO_DATA) => PipeStep::Broken,
            Err(_) => PipeStep::Broken,
        }
    }

    /// Refuses the connected client.
    fn refuse(&mut self) { unsafe { let _ = DisconnectNamedPipe(raw(&self.pipe)); } }

    /// Ends the I/O in flight: cancelled, then waited for, so the kernel is
    /// done with the OVERLAPPED and the write's bytes before either is
    /// freed. Answers the bytes a cancelled write still moved.
    pub(crate) fn end(&mut self) -> u32 {
        let mut n = 0u32;
        if self.in_flight.take().is_some() {
            unsafe {
                let _ = CancelIoEx(raw(&self.pipe), Some(&*self.ov));
                let _ = GetOverlappedResult(raw(&self.pipe), &*self.ov, &mut n, true);
            }
        }
        n
    }
}

impl Drop for PartPipe {
    fn drop(&mut self) {
        // Never FlushFileBuffers: it waits for the reader.
        self.end();
    }
}

/// Whether the client `pid` is the FFmpeg the session spawned: its pid and
/// its creation time. Answers its image for `Connected`.
pub(crate) fn client_matches(pid: u32, want_pid: u32, want_created_ns: i64) -> Option<PathBuf> {
    if pid == 0 || pid != want_pid { return None; }
    let (created, image) = process_facts(pid)?;
    (created == want_created_ns).then_some(image)
}

// ---- The device -------------------------------------------------------------------

/// An open, running capture stream. COM objects of the multithreaded
/// apartment: made on `pump-open`, used and dropped on `pump-dev`, both MTA.
struct Stream {
    capture: wasapi::AudioCaptureClient,
    buffer_ready: wasapi::Handle,
    client: wasapi::AudioClient,
    _device: wasapi::Device,
}

// SAFETY: every object in it belongs to the MTA, which any MTA thread may
// call; the two threads that touch it both join the MTA first.
unsafe impl Send for Stream {}

impl Drop for Stream {
    fn drop(&mut self) {
        let _ = self.client.stop_stream();
    }
}

/// An open request to `pump-open`, numbered within the child.
struct OpenReq {
    n: u64,
    source: PumpSource,
    rate: u32,
    channels: u16,
    engine_ms: u32,
    /// Whether a chosen microphone that is not connected opens the default
    /// instead: only at the child's first open. A reopen after a loss waits
    /// for the chosen one to return, silence in between.
    fallback: bool,
}

/// The request for an open: a reopen of a mic takes the id it opened.
fn open_req(n: u64, open: &PumpOpen, device_id: Option<&String>, why: OpenWhy) -> OpenReq {
    let source = match (&open.source, device_id) {
        (PumpSource::Mic { .. }, Some(id)) => PumpSource::Mic { id: Some(id.clone()) },
        (source, _) => source.clone(),
    };
    OpenReq {
        n, source, rate: open.rate, channels: open.channels, engine_ms: open.engine_ms, fallback: why == OpenWhy::First,
    }
}

/// The device an open takes, from its source and whether the chosen id is
/// active now.
#[derive(Debug, PartialEq, Eq)]
enum Pick {
    DefaultRender,
    DefaultCapture,
    Id(String),
    /// The chosen microphone is not connected and this open waits for it.
    Missing,
}

fn pick(source: &PumpSource, fallback: bool, active: impl FnOnce(&str) -> bool) -> Pick {
    match source {
        PumpSource::System => Pick::DefaultRender,
        PumpSource::Mic { id: None } => Pick::DefaultCapture,
        PumpSource::Mic { id: Some(id) } if active(id) => Pick::Id(id.clone()),
        PumpSource::Mic { .. } if fallback => Pick::DefaultCapture,
        PumpSource::Mic { .. } => Pick::Missing,
    }
}

struct Opened {
    stream: Stream,
    device_id: String,
    name: String,
    buffer_frames: u32,
}

/// An open's failure: why, and the HRESULT.
#[derive(Clone, Copy, Debug)]
struct OpenErr(PumpOpenWhy, i32);

type OpenAnswer = (u64, Result<Opened, OpenErr>);

fn hresult_of(e: &wasapi::WasapiError) -> i32 {
    match e {
        wasapi::WasapiError::Windows(w) | wasapi::WasapiError::RegisterNotifications(w) => w.code().0,
        _ => 0,
    }
}

fn open_err(e: &wasapi::WasapiError) -> OpenErr {
    let hr = hresult_of(e);
    let why = match hr {
        E_ACCESSDENIED => PumpOpenWhy::Blocked,
        E_NOTFOUND => PumpOpenWhy::Missing,
        _ => PumpOpenWhy::Other,
    };
    OpenErr(why, hr)
}

/// Opens `source` for float capture at `rate` and `channels` (48 kHz
/// stereo), converted by the audio engine whatever the device's own rate,
/// event driven, and starts it. A chosen microphone that is not connected
/// records the default at the first open (as the Microphone row says) and
/// is `Missing` at a reopen, so the pump keeps writing silence and the
/// device-change event tries the same id again.
fn open_device(req: &OpenReq) -> Result<Opened, OpenErr> {
    let (rate, channels, engine_ms) = (req.rate, req.channels, req.engine_ms);
    let go = || -> Result<Option<Opened>, wasapi::WasapiError> {
        let devices = wasapi::DeviceEnumerator::new()?;
        let mut chosen = None;
        let picked = pick(&req.source, req.fallback, |id| match devices.get_device(id) {
            Ok(d) if matches!(d.get_state(), Ok(wasapi::DeviceState::Active)) => { chosen = Some(d); true }
            _ => false,
        });
        let device = match picked {
            Pick::DefaultRender => devices.get_default_device(wasapi::Direction::Render)?,
            Pick::DefaultCapture => {
                if matches!(req.source, PumpSource::Mic { id: Some(_) }) {
                    eprintln!("audio-pump: the chosen microphone is not connected; recording the default");
                }
                devices.get_default_device(wasapi::Direction::Capture)?
            }
            Pick::Id(_) => match chosen { Some(d) => d, None => return Ok(None) },
            Pick::Missing => return Ok(None),
        };
        let device_id = device.get_id()?;
        let name = device.get_friendlyname().unwrap_or_default();
        let mut client = device.get_iaudioclient()?;
        let format = wasapi::WaveFormat::new(32, 32, wasapi::SampleType::Float, rate as usize, usize::from(channels), None);
        let mode = wasapi::StreamMode::EventsShared { autoconvert: true, buffer_duration_hns: i64::from(engine_ms) * 10_000 };
        // Capture of a playback device is loopback.
        client.initialize_client(&format, wasapi::Direction::Capture, mode, None)?;
        let buffer_ready = client.set_get_eventhandle()?;
        let capture = client.get_audiocaptureclient()?;
        let buffer_frames = client.get_buffer_size()?;
        client.start_stream()?;
        Ok(Some(Opened { stream: Stream { capture, buffer_ready, client, _device: device }, device_id, name, buffer_frames }))
    };
    match go() {
        Ok(Some(opened)) => Ok(opened),
        Ok(None) => Err(OpenErr(PumpOpenWhy::Missing, E_NOTFOUND)),
        Err(e) => {
            let err = open_err(&e);
            eprintln!("audio-pump: open failed: {e}");
            Err(err)
        }
    }
}

/// `pump-open`: runs each open request and hands the answer to `pump-dev`
/// through `slot` and the change event.
fn opener(asks: mpsc::Receiver<OpenReq>, slot: Arc<Mutex<Option<OpenAnswer>>>, change: Arc<OwnedHandle>) {
    let _ = wasapi::initialize_mta().ok();
    while let Ok(req) = asks.recv() {
        let answer = open_device(&req);
        let stale = slot.lock().map(|mut s| s.replace((req.n, answer))).ok().flatten();
        drop(stale);
        set(&change);
    }
}

// ---- Reports ------------------------------------------------------------------------

/// The child's stdout: one JSON line per report, written whole under the
/// lock by whichever thread has one.
pub(crate) struct Out(Mutex<Box<dyn Write + Send>>);

impl Out {
    pub(crate) fn new(w: Box<dyn Write + Send>) -> Out { Out(Mutex::new(w)) }

    pub(crate) fn say(&self, report: &PumpReport) {
        let Ok(line) = serde_json::to_string(report) else { return };
        if let Ok(mut w) = self.0.lock() {
            let _ = writeln!(w, "{line}").and_then(|()| w.flush());
        }
    }
}

/// What `pump-report`'s ticks read: the current (or last) part, its
/// samples written so far, and the device thread's wakes.
#[derive(Default)]
struct Beat {
    part: AtomicU64,
    samples: AtomicU64,
    beats: AtomicU64,
}

impl Beat {
    fn set_part(&self, part: u32, attempt: u8) {
        self.part.store((u64::from(part) << 8) | u64::from(attempt), Ordering::Relaxed);
    }
    fn tick(&self) -> PumpReport {
        let p = self.part.load(Ordering::Relaxed);
        PumpReport::Tick {
            part: (p >> 8) as u32,
            attempt: (p & 0xff) as u8,
            samples: self.samples.load(Ordering::Relaxed),
            device_beats: self.beats.load(Ordering::Relaxed),
        }
    }
}

/// Ends the child after a fatal report.
fn fatal(out: &Out, why: &str) -> ! {
    eprintln!("audio-pump: {why}");
    out.say(&PumpReport::Fatal { why: why.to_owned() });
    std::process::exit(EXIT_FATAL)
}

// ---- The pump thread ------------------------------------------------------------------

/// A packet kept between parts with its place on the clock.
struct Held {
    seen: Observed,
    frames: u32,
    /// `None` for a packet the device marked silent.
    bytes: Option<Vec<u8>>,
    arrived_ns: i64,
}

/// The part being fed.
struct Part {
    part: u32,
    attempt: u8,
    base_ns: i64,
    clock: PartClock,
    queue: Queue,
    /// `None` before the pipe is made (a reopen first) or after a refusal.
    pipe: Option<PartPipe>,
    pipe_name: String,
    /// The session's `Client`.
    client: Option<(u32, i64)>,
    /// A connected client still waiting for `Client`.
    waiting_pid: Option<u32>,
    checked: bool,
    /// Frames written to the pipe.
    samples: u64,
    /// Real sound turned into zeros before the connect, and in the current
    /// run after it, in bytes; whether this wake turned any.
    head_zeros: u64,
    run_zeros: u64,
    zeroed_now: bool,
    /// When the session's `EndPart` came: what was queued by then is still
    /// written, then the part ends.
    ending: Option<i64>,
    /// What is still to be written of the stream's WAV header, which goes
    /// before any sound and is never counted as samples.
    wav_head: Vec<u8>,
    /// The write in flight is header bytes.
    head_in_flight: bool,
}

/// The header of an endless float WAV stream at `rate` with frames of
/// `frame` bytes (4 per channel): FFmpeg reads the pipe as `-f wav` in
/// packets of at most 4096 bytes (about 11 ms of 48 kHz stereo float),
/// where the raw `f32le` demuxer made 85 ms ones. A packet is stamped
/// with its first sample but complete only at its last, so FFmpeg's
/// scheduler saw the sound trail the picture past its 100 ms and held the
/// picture's graph back; ddagrab's late frames came out repeated.
pub(crate) fn wav_head(rate: u32, frame: usize) -> Vec<u8> {
    let channels = u16::try_from(frame / 4).unwrap_or(2);
    let align = channels * 4;
    let mut h = Vec::with_capacity(44);
    h.extend_from_slice(b"RIFF");
    h.extend_from_slice(&u32::MAX.to_le_bytes());
    h.extend_from_slice(b"WAVEfmt ");
    h.extend_from_slice(&16u32.to_le_bytes());
    h.extend_from_slice(&3u16.to_le_bytes()); // WAVE_FORMAT_IEEE_FLOAT
    h.extend_from_slice(&channels.to_le_bytes());
    h.extend_from_slice(&rate.to_le_bytes());
    h.extend_from_slice(&(rate * u32::from(align)).to_le_bytes());
    h.extend_from_slice(&align.to_le_bytes());
    h.extend_from_slice(&32u16.to_le_bytes());
    h.extend_from_slice(b"data");
    h.extend_from_slice(&u32::MAX.to_le_bytes());
    h
}

/// How long an ending part may take to write what it holds.
const END_DRAIN_NS: i64 = 500_000_000;

impl Part {
    fn at_ms(&self, now_ns: i64) -> u64 { ((now_ns - self.base_ns).max(0) / 1_000_000) as u64 }
}

/// Bytes to ms at 48 kHz stereo float.
fn bytes_ms(bytes: u64, frame: u64, rate: u32) -> u32 { (bytes / frame * 1000 / u64::from(rate.max(1))) as u32 }

#[derive(Clone, Copy, PartialEq, Eq)]
enum OpenWhy {
    /// The child's first open: a failure ends it.
    First,
    /// The reopen at a part after the idle close: a failure ends it.
    AfterIdle,
    /// After a lost device, or to follow a new default: a failure retries.
    Again,
}

struct Dev {
    open: PumpOpen,
    out: Arc<Out>,
    beat: Arc<Beat>,
    asks: mpsc::Receiver<PumpRequest>,
    opens: mpsc::Sender<OpenReq>,
    answer: Arc<Mutex<Option<OpenAnswer>>>,
    cancel: Arc<OwnedHandle>,
    change: Arc<OwnedHandle>,
    default_changed: Arc<AtomicBool>,
    frame: usize,
    stream: Option<Stream>,
    /// The device's id once opened; the mic keeps it (only system sound
    /// follows the default).
    device_id: Option<String>,
    /// The open request in flight: its number, when it went, and why.
    opening: Option<(u64, i64, OpenWhy)>,
    next_open: u64,
    lost: bool,
    retry_at: Option<i64>,
    idle_since: Option<i64>,
    closed: bool,
    fit: Fit,
    held: VecDeque<Held>,
    held_frames: u64,
    part: Option<Part>,
    read_buf: Vec<u8>,
}

impl Dev {
    fn say(&self, report: PumpReport) { self.out.say(&report); }

    fn ask_open(&mut self, why: OpenWhy, now: i64) {
        if self.opening.is_some() { return; }
        self.next_open += 1;
        let _ = self.opens.send(open_req(self.next_open, &self.open, self.device_id.as_ref(), why));
        self.opening = Some((self.next_open, now, why));
    }

    /// Closes the part's pipe and stops the device before a fatal report.
    fn wreck(&mut self, why: &str) -> ! {
        if let Some(part) = self.part.as_mut() { part.pipe = None; }
        // Its drop stops the stream before the client is released.
        self.stream = None;
        fatal(&self.out, why)
    }

    /// Takes `pump-open`'s answer, if the current request has one.
    fn take_answer(&mut self, now: i64) {
        let Some(answer) = self.answer.lock().ok().and_then(|mut s| s.take()) else { return };
        let (n, result) = answer;
        let Some((want, _, why)) = self.opening else { return };
        // A late answer to an older request is released at once.
        if n != want { return; }
        self.opening = None;
        match result {
            Ok(opened) => {
                self.device_id = Some(opened.device_id.clone());
                self.say(PumpReport::Opened { device_id: opened.device_id, name: opened.name, buffer_frames: opened.buffer_frames });
                self.stream = Some(opened.stream);
                self.fit.break_run();
                self.closed = false;
                if self.lost {
                    self.lost = false;
                    if let Some(p) = &self.part {
                        self.say(PumpReport::DeviceBack { part: p.part, attempt: p.attempt, at_ms: p.at_ms(now) });
                    }
                }
                if why == OpenWhy::First { self.idle_since = Some(now); }
                if why == OpenWhy::AfterIdle { self.make_pipe(); }
            }
            Err(OpenErr(reason, hresult)) => match why {
                OpenWhy::First | OpenWhy::AfterIdle => {
                    self.say(PumpReport::OpenFailed { why: reason, hresult });
                    std::process::exit(EXIT_OPEN_FAILED);
                }
                OpenWhy::Again => self.retry_at = Some(now + RETRY_NS),
            },
        }
    }

    /// The stream failed: release it, keep zero-filling, and reopen on the
    /// device-change event or a 2 s retry.
    fn lose(&mut self, now: i64, what: &str) {
        eprintln!("audio-pump: the device stopped: {what}");
        self.stream = None;
        self.fit.break_run();
        if !self.lost {
            self.lost = true;
            if let Some(p) = &self.part {
                self.say(PumpReport::DeviceLost { part: p.part, attempt: p.attempt, at_ms: p.at_ms(now) });
            }
        }
        self.retry_at = Some(now + RETRY_NS);
    }

    /// Reads every packet the device has.
    fn drain(&mut self, now: i64) {
        loop {
            let Some(stream) = self.stream.as_ref() else { return };
            let size = match stream.capture.get_next_packet_size() {
                Ok(Some(0)) | Ok(None) => return,
                Ok(Some(n)) => n as usize,
                Err(e) => return self.lose(now, &e.to_string()),
            };
            self.read_buf.resize(size * self.frame, 0);
            let (frames, info) = match stream.capture.read_from_device(&mut self.read_buf) {
                Ok(read) => read,
                Err(e) => return self.lose(now, &e.to_string()),
            };
            if frames == 0 { return; }
            let bytes = &self.read_buf[..frames as usize * self.frame];
            let seen = self.fit.observe(hns_to_ns(info.timestamp), info.index, info.flags.data_discontinuity,
                info.flags.timestamp_error);
            let kept = (!info.flags.silent).then(|| bytes.to_vec());
            // (an ending part takes nothing captured after its EndPart)
            if self.part.as_ref().is_some_and(|p| p.ending.is_none()) {
                self.place(seen, frames, kept, now);
            } else {
                self.hold(Held { seen, frames, bytes: kept, arrived_ns: now });
            }
        }
    }

    /// Between parts the newest 2 s are kept, with their places.
    fn hold(&mut self, packet: Held) {
        self.held_frames += u64::from(packet.frames);
        self.held.push_back(packet);
        let keep = u64::from(self.open.queue_ms) * u64::from(self.open.rate) / 1000;
        while self.held_frames > keep {
            let Some(old) = self.held.pop_front() else { break };
            self.held_frames -= u64::from(old.frames);
        }
    }

    /// Puts one packet into the part's queue at its place.
    fn place(&mut self, seen: Observed, frames: u32, bytes: Option<Vec<u8>>, now: i64) {
        let frame = self.frame;
        let Some(part) = self.part.as_mut() else { return };
        let placed = part.clock.place(seen, frames, now);
        if placed.skip >= frames { return; }
        part.queue.push_zeros(placed.zeros * frame as u64);
        let kept = (frames - placed.skip) as usize;
        let zeroed = match bytes {
            None => { part.queue.push_zeros((kept as u64 + u64::from(placed.repeat)) * frame as u64); 0 }
            Some(mut bytes) => {
                bytes.drain(..placed.skip as usize * frame);
                for _ in 0..placed.repeat {
                    let last = bytes[bytes.len() - frame..].to_vec();
                    bytes.extend_from_slice(&last);
                }
                part.queue.push_real(bytes)
            }
        };
        if zeroed == 0 { return; }
        if part.checked {
            part.run_zeros += zeroed;
            part.zeroed_now = true;
        } else {
            part.head_zeros += zeroed;
        }
    }

    /// The session's request.
    fn request(&mut self, req: PumpRequest, now: i64) {
        match req {
            PumpRequest::Part { part, attempt, base_ns, pipe } => {
                if self.part.is_some() { self.end_part(PartEndWhy::Asked); }
                let cap = (u64::from(self.open.queue_ms) * u64::from(self.open.rate) / 1000) as usize * self.frame;
                self.part = Some(Part {
                    part, attempt, base_ns, clock: PartClock::new(base_ns, self.open.rate), queue: Queue::new(cap),
                    pipe: None, pipe_name: pipe, client: None, waiting_pid: None, checked: false, samples: 0,
                    head_zeros: 0, run_zeros: 0, zeroed_now: false, ending: None,
                    wav_head: wav_head(self.open.rate, self.frame), head_in_flight: false,
                });
                self.beat.set_part(part, attempt);
                self.beat.samples.store(0, Ordering::Relaxed);
                self.idle_since = None;
                for held in std::mem::take(&mut self.held) {
                    self.place(held.seen, held.frames, held.bytes, held.arrived_ns);
                }
                self.held_frames = 0;
                if self.closed {
                    // The device closed while idle: reopen it first.
                    self.ask_open(OpenWhy::AfterIdle, now);
                } else {
                    self.make_pipe();
                }
            }
            PumpRequest::Client { part, attempt, pid, created_ns } => {
                if let Some(p) = self.part.as_mut().filter(|p| (p.part, p.attempt) == (part, attempt)) {
                    p.client = Some((pid, created_ns));
                }
            }
            // The session sends this before FFmpeg's `q`: what the device has
            // given by now is placed and written first, so the part's sound
            // runs to the stop.
            PumpRequest::EndPart { part, attempt } => {
                if self.part.as_ref().is_some_and(|p| (p.part, p.attempt) == (part, attempt) && p.ending.is_none()) {
                    self.drain(now);
                    let frame = self.frame as u64;
                    if let Some(p) = self.part.as_mut() {
                        let owed = p.clock.schedule(now);
                        p.queue.push_zeros(owed * frame);
                        p.ending = Some(now);
                    }
                }
            }
        }
    }

    fn make_pipe(&mut self) {
        let Some(p) = self.part.as_mut() else { return };
        if !p.pipe_name.starts_with(PIPE_PREFIX) {
            eprintln!("audio-pump: refused a pipe name outside {PIPE_PREFIX}");
            return;
        }
        match PartPipe::create(&p.pipe_name) {
            Ok(pipe) => {
                let server = Some(pipe.server());
                p.pipe = Some(pipe);
                let (part, attempt) = (p.part, p.attempt);
                self.say(PumpReport::PipeReady { part, attempt, server });
            }
            // The session's bound for `PipeReady` ends the part.
            Err(e) => eprintln!("audio-pump: the part's pipe could not be made: {}", e.message()),
        }
    }

    /// Ends the part: the write in flight cancelled and waited for, the
    /// server closed, and then `PartEnded`.
    fn end_part(&mut self, why: PartEndWhy) {
        let Some(mut p) = self.part.take() else { return };
        if let Some(mut pipe) = p.pipe.take() {
            let moved = pipe.end();
            if moved > 0 && !p.head_in_flight {
                p.queue.consume(u64::from(moved));
                p.samples += u64::from(moved) / self.frame as u64;
            }
            drop(pipe);
        }
        self.beat.samples.store(p.samples, Ordering::Relaxed);
        self.say(PumpReport::PartEnded { part: p.part, attempt: p.attempt, samples: p.samples, why });
        // The device stays open and its fit goes on; the 2 s ring refills.
        self.idle_since = Some(qpc_now());
    }

    /// Moves the part's pipe on as far as it goes without waiting.
    fn pump_pipe(&mut self) {
        let frame = self.frame as u64;
        let rate = self.open.rate;
        loop {
            let Some(p) = self.part.as_mut() else { return };
            let Some(pipe) = p.pipe.as_mut() else { return };
            let step = pipe.poll();
            match step {
                PipeStep::Busy => return,
                PipeStep::Connected(pid) => p.waiting_pid = Some(pid),
                PipeStep::Wrote(n) if p.head_in_flight => {
                    p.head_in_flight = false;
                    p.wav_head.drain(..(n as usize).min(p.wav_head.len()));
                }
                PipeStep::Wrote(n) => {
                    p.queue.set_in_flight(false);
                    p.queue.consume(u64::from(n));
                    p.samples += u64::from(n) / frame;
                    self.beat.samples.store(p.samples, Ordering::Relaxed);
                }
                PipeStep::Broken => {
                    p.queue.set_in_flight(false);
                    return self.end_part(PartEndWhy::BrokenPipe);
                }
                PipeStep::Idle => {
                    if !p.checked {
                        let (Some(pid), Some((want, created))) = (p.waiting_pid, p.client) else { return };
                        let (part, attempt) = (p.part, p.attempt);
                        match client_matches(pid, want, created) {
                            Some(client_image) => {
                                p.checked = true;
                                let head = std::mem::take(&mut p.head_zeros);
                                self.say(PumpReport::Connected { part, attempt, client_image });
                                if head > 0 {
                                    let ms = bytes_ms(head, frame, rate);
                                    eprintln!("audio-pump: FFmpeg was slow to read; {} s of sound replaced by silence", ms / 1000);
                                    self.say(PumpReport::SilentHead { part, attempt, ms });
                                }
                            }
                            None => {
                                eprintln!("audio-pump: refused pipe client {pid}");
                                if let Some(mut pipe) = p.pipe.take() { pipe.refuse(); }
                                self.say(PumpReport::Refused { part, attempt, client_pid: pid });
                                return;
                            }
                        }
                        continue;
                    }
                    // The WAV header first, from the part's own buffer, which
                    // stays put while the write is in flight.
                    if !p.wav_head.is_empty() {
                        let started = pipe.start_write(&p.wav_head);
                        if started == PipeStep::Broken { return self.end_part(PartEndWhy::BrokenPipe); }
                        p.head_in_flight = true;
                        return;
                    }
                    // A real chunk's own bytes, or the shared zero buffer.
                    let Some(head) = p.queue.head(WRITE_MAX) else { return };
                    let started = pipe.start_write(head.bytes());
                    if started == PipeStep::Broken { return self.end_part(PartEndWhy::BrokenPipe); }
                    p.queue.set_in_flight(true);
                    return;
                }
            }
        }
    }

    /// One wake's work after the wait.
    fn turn(&mut self, now: i64, changed: bool) {
        while let Ok(req) = self.asks.try_recv() { self.request(req, now); }
        self.take_answer(now);
        if let Some((_, sent, _)) = self.opening {
            if now - sent > OPEN_BOUND_NS { self.wreck("pump-open stuck"); }
        }
        // System sound follows the default playback device: the old stream
        // goes as a lost one, zeros cover the switch, and the new opens.
        if matches!(self.open.source, PumpSource::System) && !self.closed && self.opening.is_none()
            && self.default_changed.swap(false, Ordering::Relaxed) {
            self.lose(now, "the default playback device changed");
            self.retry_at = None;
            self.ask_open(OpenWhy::Again, now);
        }
        self.drain(now);
        // A lost device reopens at a device change, or every 2 s.
        if self.lost && self.opening.is_none() && (changed || self.retry_at.is_some_and(|at| now >= at)) {
            self.retry_at = None;
            self.ask_open(OpenWhy::Again, now);
        }
        if self.part.is_none() && !self.closed && self.opening.is_none()
            && self.idle_since.is_some_and(|at| now - at > IDLE_CLOSE_NS) {
            self.stream = None;
            self.closed = true;
            self.lost = false;
            self.retry_at = None;
            self.held.clear();
            self.held_frames = 0;
            self.fit.break_run();
            self.say(PumpReport::DeviceClosed);
        }
        let frame = self.frame as u64;
        if let Some(p) = self.part.as_mut().filter(|p| p.ending.is_none()) {
            let owed = p.clock.schedule(now);
            p.queue.push_zeros(owed * frame);
        }
        self.pump_pipe();
        // An ending part ends once what it held is written, or at its bound.
        if self.part.as_ref().and_then(|p| p.ending.map(|at| (at, p))).is_some_and(|(at, p)| {
            p.queue.drained() || p.pipe.is_none() || now - at > END_DRAIN_NS
        }) {
            self.end_part(PartEndWhy::Asked);
        }
        // One report per overflow run, once a wake turns no more sound.
        let rate = self.open.rate;
        if let Some(p) = self.part.as_mut() {
            if std::mem::take(&mut p.zeroed_now) {
                // The run goes on.
            } else if p.run_zeros > 0 {
                let ms = bytes_ms(std::mem::take(&mut p.run_zeros), frame, rate);
                let (part, attempt) = (p.part, p.attempt);
                eprintln!("audio-pump: FFmpeg was slow to read; {} ms of sound replaced by silence", ms);
                self.say(PumpReport::Overflow { part, attempt, ms });
            }
        }
    }

    /// The thread's loop, until stdin's end sets the cancel event.
    fn run(&mut self) {
        let mut last_wake = qpc_now();
        self.ask_open(OpenWhy::First, last_wake);
        loop {
            let mut handles = vec![raw(&self.cancel), raw(&self.change)];
            if let Some(h) = self.part.as_ref().and_then(|p| p.pipe.as_ref()).and_then(PartPipe::waitable) { handles.push(h); }
            if let Some(s) = &self.stream { handles.push(s.buffer_ready.as_handle()); }
            let woke = unsafe { WaitForMultipleObjects(&handles, false, WAKE_MS) };
            let now = qpc_now();
            self.beat.beats.fetch_add(1, Ordering::Relaxed);
            if now - last_wake > STALL_NS {
                if let Some(p) = &self.part {
                    self.say(PumpReport::Stall { part: p.part, attempt: p.attempt, start_ns: last_wake, end_ns: now });
                }
            }
            last_wake = now;
            if woke == WAIT_OBJECT_0 { break; }
            self.turn(now, woke.0 == WAIT_OBJECT_0.0 + 1);
        }
        // Stop: the write in flight ended before the pipe and its buffer go.
        if let Some(mut p) = self.part.take() { if let Some(mut pipe) = p.pipe.take() { pipe.end(); } }
        self.stream = None;
    }
}

// ---- The child's entry ----------------------------------------------------------------

/// Registers for device notifications: a new default playback device, or a
/// device coming or changing state, sets the change event.
fn watch_devices(change: &Arc<OwnedHandle>, default_changed: &Arc<AtomicBool>) -> Option<wasapi::DeviceEventRegistration> {
    let mut calls = wasapi::DeviceEventCallbacks::new();
    let raw_change = change.as_raw_handle() as usize;
    // These run on Windows' own threads, across the FFI boundary: they only
    // set a flag and the event, and catch a panic.
    let poke = move || { unsafe { let _ = SetEvent(HANDLE(raw_change as *mut _)); } };
    let flag = Arc::clone(default_changed);
    calls.set_default_device_callback(move |dir, role, _id| {
        let _ = std::panic::catch_unwind(|| {
            if matches!(dir, wasapi::Direction::Render) && matches!(role, wasapi::Role::Console) {
                flag.store(true, Ordering::Relaxed);
            }
            poke();
        });
    });
    calls.set_device_state_callback(move |_id, _state| { let _ = std::panic::catch_unwind(poke); });
    calls.set_device_added_callback(move |_id| { let _ = std::panic::catch_unwind(poke); });
    // The caller keeps `change` open for longer than the registration.
    wasapi::DeviceEnumerator::new().ok()?.register_notification_callback(calls).ok()
}

/// `--audio-pump {"open":..}`: runs until stdin's end. `lines` is the rest
/// of stdin after the build line.
pub(crate) fn run_open(open: PumpOpen, lines: impl Iterator<Item = std::io::Result<String>>) -> i32 {
    let out = Arc::new(Out::new(Box::new(std::io::stdout())));
    let (Ok(cancel), Ok(change)) = (event(true), event(false)) else { fatal(&out, "no events") };
    let (cancel, change) = (Arc::new(cancel), Arc::new(change));
    let beat = Arc::new(Beat::default());

    {
        let (said, beat) = (Arc::clone(&out), Arc::clone(&beat));
        let ticks = Body::new(move |_| loop {
            std::thread::sleep(Duration::from_secs(1));
            said.say(&beat.tick());
        });
        if start_named("pump-report", ticks).is_err() { fatal(&out, "pump-report did not start") }
    }

    let (opens, open_asks) = mpsc::channel();
    let answer = Arc::new(Mutex::new(None));
    {
        let (answer, change) = (Arc::clone(&answer), Arc::clone(&change));
        if start_named("pump-open", Body::new(move |_| opener(open_asks, answer, change))).is_err() {
            fatal(&out, "pump-open did not start")
        }
    }

    let (asks_tx, asks) = mpsc::channel();
    let (done_tx, done) = mpsc::channel::<()>();
    {
        let default_changed = Arc::new(AtomicBool::new(false));
        let (frame, fit) = (usize::from(open.channels.max(1)) * 4, Fit::new(open.rate));
        let mut dev = Dev {
            frame, fit, open, out: Arc::clone(&out), beat, asks, opens, answer, cancel: Arc::clone(&cancel), change,
            default_changed, stream: None, device_id: None, opening: None, next_open: 0, lost: false, retry_at: None,
            idle_since: None, closed: false, held: VecDeque::new(), held_frames: 0, part: None, read_buf: Vec::new(),
        };
        let body = Body::new(move |_| {
            let _ = wasapi::initialize_mta().ok();
            let _watch = watch_devices(&dev.change, &dev.default_changed);
            dev.run();
            let _ = done_tx.send(());
        });
        if start_named("pump-dev", body).is_err() { fatal(&out, "pump-dev did not start") }
    }

    for line in lines {
        let Ok(line) = line else { break };
        match serde_json::from_str::<PumpRequest>(line.trim()) {
            Ok(req) => { let _ = asks_tx.send(req); }
            Err(e) => eprintln!("audio-pump: a request it cannot read: {e}"),
        }
    }
    // Stdin's end is the stop.
    set(&cancel);
    if done.recv_timeout(Duration::from_secs(1)).is_err() {
        eprintln!("audio-pump: the device thread did not stop within 1 s");
    }
    0
}

/// `--audio-pump {"list":"mics"}`: the capture endpoints, read with the
/// enumerator by index.
pub(crate) fn list_mics() -> MicList {
    let go = || -> Result<MicList, wasapi::WasapiError> {
        let _ = wasapi::initialize_mta().ok();
        let devices = wasapi::DeviceEnumerator::new()?;
        let default_id = devices.get_default_device(wasapi::Direction::Capture).and_then(|d| d.get_id()).ok();
        let all = devices.get_device_collection(wasapi::Direction::Capture)?;
        let mut list = Vec::new();
        for i in 0..all.get_nbr_devices()? {
            let device = all.get_device_at_index(i)?;
            let id = device.get_id()?;
            let name = device.get_friendlyname().unwrap_or_else(|_| id.clone());
            list.push(Mic { is_default: default_id.as_deref() == Some(id.as_str()), id, name });
        }
        Ok(MicList::Mics { devices: list, default_id })
    };
    go().unwrap_or_else(|e| MicList::Failed { why: e.to_string() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::pump_queue::Head;
    use std::fs::OpenOptions;
    use std::io::Read;
    use std::time::Instant;

    fn fresh_name() -> String { format!("{PIPE_PREFIX}test-{:016x}{:016x}", crate::state::random_u64(), crate::state::random_u64()) }

    /// Polls until the pipe says something other than `Busy`.
    fn settle(pipe: &mut PartPipe, bound: Duration) -> PipeStep {
        let end = Instant::now() + bound;
        loop {
            let step = pipe.poll();
            if step != PipeStep::Busy || Instant::now() > end { return step; }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn own_created_ns() -> i64 {
        created_ns_of(unsafe { windows::Win32::System::Threading::GetCurrentProcess() }).unwrap()
    }

    #[test]
    fn ffmpeg_dying_before_the_open_never_hangs_the_end() {
        let name = fresh_name();
        let mut pipe = PartPipe::create(&name).unwrap();
        assert_eq!(pipe.poll(), PipeStep::Busy, "waiting for a client");
        let started = Instant::now();
        assert_eq!(pipe.end(), 0);
        drop(pipe);
        assert!(started.elapsed() < Duration::from_secs(1), "the cancel returned at once");
    }

    #[test]
    fn ffmpeg_connecting_first_is_a_connect() {
        let name = fresh_name();
        // Made by hand without the connect, so the client comes first.
        let pipe = PartPipe::create(&name).unwrap();
        let _reader = OpenOptions::new().read(true).open(&name).unwrap();
        let mut pipe = pipe;
        assert_eq!(settle(&mut pipe, Duration::from_secs(2)), PipeStep::Connected(std::process::id()));

        // And the case where the client is there before ConnectNamedPipe.
        let name = fresh_name();
        let full = wide(&name);
        let sa_pipe = unsafe {
            CreateNamedPipeW(PCWSTR(full.as_ptr()), PIPE_ACCESS_OUTBOUND | FILE_FLAG_OVERLAPPED,
                PIPE_TYPE_BYTE | PIPE_WAIT, 1, PIPE_BUFFER, 0, 0, None)
        };
        let server = own(sa_pipe);
        let _early = OpenOptions::new().read(true).open(&name).unwrap();
        let ev = event(true).unwrap();
        let mut ov = OVERLAPPED { hEvent: raw(&ev), ..Default::default() };
        let got = unsafe { ConnectNamedPipe(raw(&server), Some(&mut ov)) };
        assert!(got.is_err_and(|e| is(&e, ERROR_PIPE_CONNECTED)), "ERROR_PIPE_CONNECTED, read as success by create()");
    }

    #[test]
    fn a_foreign_client_and_a_second_instance_are_refused() {
        let name = fresh_name();
        let mut pipe = PartPipe::create(&name).unwrap();
        // A second server of the same name fails: one instance, ours first.
        let full = wide(&name);
        let second = unsafe {
            CreateNamedPipeW(PCWSTR(full.as_ptr()), PIPE_ACCESS_OUTBOUND | FILE_FLAG_OVERLAPPED,
                PIPE_TYPE_BYTE | PIPE_WAIT, 1, PIPE_BUFFER, 0, 0, None)
        };
        assert!(second.is_invalid(), "a second instance was made");
        assert!(PartPipe::create(&name).is_err(), "and ours refuses a name that exists");

        // This test process connects; the session named another pid.
        let _reader = OpenOptions::new().read(true).open(&name).unwrap();
        let PipeStep::Connected(pid) = settle(&mut pipe, Duration::from_secs(2)) else { panic!("no connect") };
        assert_eq!(pid, std::process::id());
        assert!(client_matches(pid, pid + 4, own_created_ns()).is_none(), "another pid");
        assert!(client_matches(pid, pid, own_created_ns() + 1).is_none(), "a reused pid: another creation time");
        let image = client_matches(pid, pid, own_created_ns()).expect("the spawned process itself");
        assert!(image.is_absolute(), "{image:?}");
    }

    #[test]
    fn a_pending_write_frees_nothing_before_it_is_waited_for() {
        let name = fresh_name();
        let mut pipe = PartPipe::create(&name).unwrap();
        let mut reader = OpenOptions::new().read(true).open(&name).unwrap();
        assert!(matches!(settle(&mut pipe, Duration::from_secs(2)), PipeStep::Connected(_)));
        // More than the pipe holds, so the write stays in flight.
        let mut q = Queue::new(1 << 22);
        q.push_real(vec![7u8; 1 << 20]);
        let Some(Head::Real(bytes)) = q.head(1 << 20) else { panic!() };
        let len = bytes.len();
        assert_eq!(pipe.start_write(bytes), PipeStep::Busy);
        q.set_in_flight(true);
        assert_eq!(pipe.poll(), PipeStep::Busy, "a reader that reads nothing keeps it in flight");
        // Overflow cannot touch the chunk the write owns.
        let mut small = Queue::new(8);
        small.push_real(vec![1; 8]);
        small.set_in_flight(true);
        assert_eq!(small.push_real(vec![2; 8]), 8, "the one behind it went instead");
        // The end waits for the kernel before the bytes go.
        let mut first = [0u8; 4096];
        reader.read_exact(&mut first).unwrap();
        let moved = pipe.end();
        assert!(pipe.in_flight.is_none());
        assert!(moved as usize <= len);
        drop(pipe);
        drop(q);
    }

    #[test]
    fn the_wav_header_describes_an_endless_48_khz_stereo_float_stream() {
        let h = wav_head(48_000, 8);
        assert_eq!(h.len(), 44);
        let u16_at = |i: usize| u16::from_le_bytes([h[i], h[i + 1]]);
        let u32_at = |i: usize| u32::from_le_bytes([h[i], h[i + 1], h[i + 2], h[i + 3]]);
        assert_eq!((&h[0..4], &h[8..16], &h[36..40]), (&b"RIFF"[..], &b"WAVEfmt "[..], &b"data"[..]));
        assert_eq!((u32_at(4), u32_at(16), u32_at(40)), (u32::MAX, 16, u32::MAX), "no length: it streams");
        assert_eq!((u16_at(20), u16_at(22), u32_at(24)), (3, 2, 48_000), "IEEE float, 2 channels");
        assert_eq!((u32_at(28), u16_at(32), u16_at(34)), (384_000, 8, 32), "bytes a second, frame, bits");
    }

    #[test]
    fn written_bytes_reach_the_reader_in_order() {
        let name = fresh_name();
        let mut pipe = PartPipe::create(&name).unwrap();
        let mut reader = OpenOptions::new().read(true).open(&name).unwrap();
        assert!(matches!(settle(&mut pipe, Duration::from_secs(2)), PipeStep::Connected(_)));
        let mut q = Queue::new(1 << 20);
        q.push_zeros(16);
        q.push_real((0u8..64).collect());
        let mut sent = 0;
        while let Some(head) = q.head(WRITE_MAX) {
            let bytes = head.bytes().to_vec();
            assert_eq!(pipe.start_write(&bytes), PipeStep::Busy);
            let PipeStep::Wrote(n) = settle(&mut pipe, Duration::from_secs(2)) else { panic!() };
            q.consume(u64::from(n));
            sent += n;
        }
        assert_eq!(sent, 80);
        let mut got = vec![0u8; 80];
        reader.read_exact(&mut got).unwrap();
        assert!(got[..16].iter().all(|&b| b == 0));
        assert_eq!(&got[16..], (0u8..64).collect::<Vec<_>>().as_slice());
        // The reader gone: the next write breaks, which ends the part.
        drop(reader);
        let broke = match pipe.start_write(&[1; 8]) {
            PipeStep::Broken => true,
            _ => settle(&mut pipe, Duration::from_secs(2)) == PipeStep::Broken,
        };
        assert!(broke);
    }

    #[test]
    fn a_tick_carries_the_part_and_the_beats() {
        let beat = Beat::default();
        beat.set_part(2, 3);
        beat.samples.store(96_000, Ordering::Relaxed);
        beat.beats.fetch_add(50, Ordering::Relaxed);
        assert_eq!(beat.tick(), PumpReport::Tick { part: 2, attempt: 3, samples: 96_000, device_beats: 50 });
    }

    /// 4.6: a chosen mic lost mid-recording is reopened only by its own id;
    /// while it is away the open is `Missing` (silence goes on), never the
    /// default. Only the child's first open takes the default for it.
    #[test]
    fn a_lost_chosen_device_reopens_only_by_its_own_id() {
        let open = PumpOpen {
            source: PumpSource::Mic { id: Some("chosen".into()) }, rate: 48_000, channels: 2, queue_ms: 2000, engine_ms: 200,
        };
        let first = open_req(1, &open, None, OpenWhy::First);
        assert!(first.fallback);
        assert_eq!(pick(&first.source, first.fallback, |_| false), Pick::DefaultCapture);
        // Opened on the chosen mic, then lost: every reopen asks for that id.
        let chosen = "chosen".to_owned();
        let again = open_req(2, &open, Some(&chosen), OpenWhy::Again);
        assert!(!again.fallback);
        assert_eq!(again.source, PumpSource::Mic { id: Some("chosen".into()) });
        let mut asked = None;
        assert_eq!(pick(&again.source, again.fallback, |id| { asked = Some(id.to_owned()); false }), Pick::Missing);
        assert_eq!(asked.as_deref(), Some("chosen"));
        assert_eq!(pick(&again.source, again.fallback, |_| true), Pick::Id("chosen".into()));
        assert!(!open_req(3, &open, Some(&chosen), OpenWhy::AfterIdle).fallback);
        // The default mic and system sound never wait.
        let default = PumpSource::Mic { id: None };
        assert_eq!(pick(&default, false, |_| unreachable!()), Pick::DefaultCapture);
        assert_eq!(pick(&PumpSource::System, false, |_| unreachable!()), Pick::DefaultRender);
    }

    /// Opt-in: our own FFmpeg (the dev build's bundled copy, a build with
    /// no `tcp`) reads 2 s of float stereo from a part's pipe and counts
    /// every sample.
    #[test]
    #[ignore = "runs the local FFmpeg"]
    fn our_ffmpeg_reads_every_sample_from_the_pipe() {
        let ffmpeg = crate::ffmpeg::dev_copy();
        let name = fresh_name();
        let mut pipe = PartPipe::create(&name).unwrap();
        let mut child = std::process::Command::new(ffmpeg.path())
            .args(["-nostdin", "-hide_banner", "-v", "error", "-f", "f32le", "-ar", "48000", "-ac", "2", "-i", &name,
                "-f", "s16le", "-"])
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let created = created_ns_of(HANDLE(child.as_raw_handle())).unwrap();
        let PipeStep::Connected(pid) = settle(&mut pipe, Duration::from_secs(10)) else { panic!("FFmpeg never opened it") };
        assert!(client_matches(pid, child.id(), created).is_some(), "FFmpeg is the spawned process");
        let mut stdout = child.stdout.take().unwrap();
        let counting = std::thread::spawn(move || {
            let mut all = Vec::new();
            stdout.read_to_end(&mut all).unwrap();
            all.len()
        });
        let frames = 96_000usize;
        let mut q = Queue::new(1 << 22);
        q.push_zeros(8 * 1000);
        q.push_real(vec![0x3c; (frames - 1000) * 8]);
        while let Some(head) = q.head(WRITE_MAX) {
            let bytes = head.bytes().to_vec();
            assert_eq!(pipe.start_write(&bytes), PipeStep::Busy);
            let PipeStep::Wrote(n) = settle(&mut pipe, Duration::from_secs(10)) else { panic!() };
            q.consume(u64::from(n));
        }
        drop(pipe);
        let out = counting.join().unwrap();
        assert!(child.wait().unwrap().success());
        assert_eq!(out, frames * 2 * 2, "every frame, as two s16 samples");
    }

    /// Opt-in: the real system sound device opens through the pump's open,
    /// and a second of packets comes off it.
    #[test]
    #[ignore = "opens the default playback device in loopback"]
    fn the_system_sound_device_opens_and_reads() {
        let _ = wasapi::initialize_mta().ok();
        let open = PumpOpen { source: PumpSource::System, rate: 48_000, channels: 2, queue_ms: 2000, engine_ms: 200 };
        let opened = open_device(&open_req(1, &open, None, OpenWhy::First)).map_err(|e| format!("{e:?}")).unwrap();
        assert!(opened.buffer_frames > 0);
        let end = Instant::now() + Duration::from_secs(1);
        let mut buf = Vec::new();
        while Instant::now() < end {
            let _ = opened.stream.buffer_ready.wait_for_event(20);
            while let Ok(Some(n)) = opened.stream.capture.get_next_packet_size() {
                if n == 0 { break; }
                buf.resize(n as usize * 8, 0);
                opened.stream.capture.read_from_device(&mut buf).unwrap();
            }
        }
        let list = list_mics();
        assert!(matches!(list, MicList::Mics { .. }), "{list:?}");
    }
}
