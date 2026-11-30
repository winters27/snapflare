//! The pipe owner of one request-reply child mode (`ChildPipe`, and
//! `OcrPipe` for the `--ocr` child): a helper thread that owns the child's
//! stdin and stdout for the child's life, writes each request it is handed
//! and reads its answer. The asker waits for the answer with a bound and
//! past it kills the child through its `KillSlot`, which ends the helper's
//! blocked write or read with a broken pipe.

use std::io::{self, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use snapflare_core::record::seam::WorkKind;
use snapflare_platform::child_api::KillSlot;
use snapflare_platform::wake::{Body, WorkerToken};

/// Writes one request on the child's stdin.
pub(crate) type Writer<Q> = fn(&mut ChildStdin, Q) -> io::Result<()>;
/// Reads one answer from the child's stdout.
pub(crate) type Reader<A> = fn(&mut BufReader<ChildStdout>) -> io::Result<A>;

type Turn<Q, A> = (Q, mpsc::Sender<io::Result<A>>);

/// The child stopped answering (it crashed, its pipe broke, or it ran past
/// the bound) and it was killed.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Broke;

/// A child mode with its pipe owner running. Its last drop kills a child
/// still running (the slot's job closes).
pub(crate) struct PipedChild<Q, A> {
    turns: Option<mpsc::Sender<Turn<Q, A>>>,
    slot: KillSlot,
    ended: mpsc::Receiver<()>,
    pipe_ended: bool,
    child: Child,
}

impl<Q: Send + 'static, A: Send + 'static> PipedChild<Q, A> {
    /// Starts child mode `mode` in our jobs and its pipe owner, a helper of
    /// `kind`.
    pub(crate) fn start(t: &WorkerToken, kind: WorkKind, mode: &str, write: Writer<Q>, read: Reader<A>)
        -> io::Result<Self> {
        let mut cmd = crate::children::mode_command(mode);
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped());
        let slot = KillSlot::new();
        let mut child = crate::children::spawn_child(&mut cmd, &slot)?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            slot.kill_all();
            let _ = child.wait();
            return Err(io::Error::other("the child has no pipes"));
        };
        let (turns, asked) = mpsc::channel::<Turn<Q, A>>();
        let (end, ended) = mpsc::channel();
        let body = Body::new(move |_| pump(stdin, stdout, asked, write, read));
        let on_end = Body::new(move |_| { let _ = end.send(()); });
        if let Err(e) = crate::helpers::spawn().spawn(t, kind, body, on_end) {
            slot.kill_all();
            let _ = child.wait();
            return Err(io::Error::other(format!("its pipe thread didn't start ({e:?})")));
        }
        Ok(PipedChild { turns: Some(turns), slot, ended, pipe_ended: false, child })
    }

    /// One request and its answer within `bound`; past it, or when the child
    /// broke, the child is killed.
    pub(crate) fn ask(&self, q: Q, bound: Duration) -> Result<A, Broke> {
        let (reply, got) = mpsc::channel();
        let sent = self.turns.as_ref().is_some_and(|t| t.send((q, reply)).is_ok());
        let answer = if sent { got.recv_timeout(bound).ok().and_then(Result::ok) } else { None };
        answer.ok_or_else(|| {
            self.slot.kill_all();
            Broke
        })
    }

    /// Whether the pipe owner has ended, waiting up to `bound` for it (after
    /// a kill its blocked read ends at once).
    pub(crate) fn wait_pipe_end(&mut self, bound: Duration) -> bool {
        if !self.pipe_ended {
            self.pipe_ended = !matches!(self.ended.recv_timeout(bound), Err(RecvTimeoutError::Timeout));
        }
        self.pipe_ended
    }

    /// The child's process id.
    pub(crate) fn pid(&self) -> u32 { self.child.id() }

    /// The end: stdin closes (the child ends at its end of file), and the
    /// pipe owner and the child are waited for up to `bound` each; a child
    /// still running then is killed.
    pub(crate) fn end(mut self, bound: Duration) {
        self.turns = None;
        let _ = self.wait_pipe_end(bound);
        let until = Instant::now() + bound;
        while Instant::now() < until {
            if self.child.try_wait().ok().flatten().is_some() { return; }
            std::thread::sleep(Duration::from_millis(10));
        }
        self.slot.kill_all();
    }
}

/// The pipe owner's life: each request written and its answer read, until
/// the requests' sender is gone (stdin then closes) or a pipe breaks.
fn pump<Q, A>(mut stdin: ChildStdin, stdout: ChildStdout, asked: mpsc::Receiver<Turn<Q, A>>, write: Writer<Q>,
              read: Reader<A>) {
    let mut out = BufReader::new(stdout);
    for (q, reply) in asked {
        let got = write(&mut stdin, q).and_then(|()| stdin.flush()).and_then(|()| read(&mut out));
        let broke = got.is_err();
        let _ = reply.send(got);
        if broke { return; }
    }
}

/// One JSON line, for the line-based child modes.
pub(crate) fn write_line(stdin: &mut ChildStdin, line: String) -> io::Result<()> {
    stdin.write_all(line.as_bytes())?;
    stdin.write_all(b"\n")
}

/// One answer line; the end of the pipe is an error.
pub(crate) fn read_line(out: &mut BufReader<ChildStdout>) -> io::Result<String> {
    let mut line = String::new();
    match io::BufRead::read_line(out, &mut line)? {
        0 => Err(io::ErrorKind::UnexpectedEof.into()),
        _ => Ok(line),
    }
}
