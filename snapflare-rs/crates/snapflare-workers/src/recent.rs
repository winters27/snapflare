//! Recent captures: the last [`KEEP`] pictures that left Snapflare (copied,
//! saved or pinned, copy-only included), unframed, as PNGs with small
//! thumbnails in the app's cache folder (`brand::Paths::recent`), for the
//! tray's RECENT list.
//!
//! The `recent` thread owns the folder and does every write, clear and load
//! in the order asked, so a Clear can never be undone by a write still queued
//! before it, and nothing writes from two threads at once. A second output
//! of one capture session (copied, then saved) replaces that session's item
//! instead of adding another. The thread ends once the loop's sender is gone
//! and every command before that is done.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::time::{SystemTime, UNIX_EPOCH};

use image::RgbaImage;
use snapflare_platform::jobs::{RecentCmd, RecentEntry, RecentReply, RECENT_KEEP as KEEP, RECENT_THUMB as THUMB};
use snapflare_platform::wake::WakingSender;

/// The `recent` thread's body: loads what is kept (or, with keeping off,
/// deletes it), says the list, then runs each command in turn.
pub fn run(dir: PathBuf, enabled: bool, cmds: Receiver<RecentCmd>, out: WakingSender<RecentReply>) {
    Worker::new(dir, enabled, out).run(cmds);
}

struct Worker {
    dir: PathBuf,
    enabled: bool,
    out: WakingSender<RecentReply>,
    /// Newest first.
    entries: Vec<RecentEntry>,
    /// Which item each capture session kept.
    sessions: HashMap<u64, String>,
    last_ms: u64,
    n: u64,
}

impl Worker {
    fn new(dir: PathBuf, enabled: bool, out: WakingSender<RecentReply>) -> Worker {
        let mut w = Worker { dir, enabled, out, entries: Vec::new(), sessions: HashMap::new(), last_ms: 0, n: 0 };
        if enabled { w.entries = load_entries(&w.dir); w.prune(); } else { clear_dir(&w.dir); }
        w.last_ms = w.entries.first().map_or(0, |e| e.ms);
        w.changed();
        w
    }

    fn run(mut self, cmds: Receiver<RecentCmd>) {
        for cmd in cmds {
            match cmd {
                RecentCmd::Write { session, img } => if self.enabled { self.write(session, &img); },
                RecentCmd::Clear => self.clear(),
                RecentCmd::Load { id, edit } => {
                    let img = self.entries.iter().any(|e| e.id == id)
                        .then(|| image::open(self.dir.join(format!("{id}.png"))).ok().map(|i| i.to_rgba8()))
                        .flatten();
                    let _ = self.out.send(match img {
                        Some(img) => RecentReply::Loaded { img, edit },
                        None => RecentReply::Gone,
                    });
                }
                RecentCmd::Enable(on) => {
                    if self.enabled && !on { self.clear(); }
                    self.enabled = on;
                }
            }
        }
    }

    fn write(&mut self, session: u64, img: &RgbaImage) {
        if img.width() == 0 || img.height() == 0 { return; }
        // The same session's earlier picture gives way to this one.
        if let Some(old) = self.sessions.remove(&session) { self.remove(&old); }
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
        let ms = now.max(self.last_ms + 1);
        self.last_ms = ms;
        self.n += 1;
        let id = format!("{ms:013}-{}-{}", std::process::id(), self.n);
        let _ = std::fs::create_dir_all(&self.dir);
        let thumb = thumbnail(img);
        let ok = write_atomic(&self.dir, &format!("{id}.png"), img)
            && write_atomic(&self.dir, &format!("{id}.thumb.png"), &thumb);
        if !ok { self.remove_files(&id); return; }
        self.sessions.insert(session, id.clone());
        self.entries.insert(0, RecentEntry { id, ms, size: img.dimensions(), thumb });
        self.prune();
        self.changed();
    }

    fn remove(&mut self, id: &str) {
        self.entries.retain(|e| e.id != id);
        self.remove_files(id);
    }

    fn remove_files(&self, id: &str) {
        let _ = std::fs::remove_file(self.dir.join(format!("{id}.png")));
        let _ = std::fs::remove_file(self.dir.join(format!("{id}.thumb.png")));
    }

    fn prune(&mut self) {
        while self.entries.len() > KEEP {
            if let Some(e) = self.entries.pop() { self.remove_files(&e.id); }
        }
        let kept: Vec<String> = self.entries.iter().map(|e| e.id.clone()).collect();
        self.sessions.retain(|_, id| kept.contains(id));
    }

    fn clear(&mut self) {
        self.entries.clear();
        self.sessions.clear();
        clear_dir(&self.dir);
        self.changed();
    }

    fn changed(&self) { let _ = self.out.send(RecentReply::Changed(self.entries.clone())); }
}

/// The picture shrunk to fit [`THUMB`], its shape kept.
fn thumbnail(img: &RgbaImage) -> RgbaImage {
    let (tw, th) = fitted(img.dimensions());
    image::imageops::thumbnail(img, tw, th)
}

/// A `(w, h)` picture's thumbnail size: fitted inside [`THUMB`], never enlarged.
fn fitted((w, h): (u32, u32)) -> (u32, u32) {
    let k = (THUMB.0 as f32 / w.max(1) as f32).min(THUMB.1 as f32 / h.max(1) as f32).min(1.0);
    (((w as f32 * k).round() as u32).max(1), ((h as f32 * k).round() as u32).max(1))
}

/// Write `img` as `name` in `dir` under a work name first, so a quit
/// mid-write never leaves half a file under the real name.
fn write_atomic(dir: &Path, name: &str, img: &RgbaImage) -> bool {
    let tmp = dir.join(format!(".tmp-{name}"));
    let ok = img.save_with_format(&tmp, image::ImageFormat::Png).is_ok()
        && std::fs::rename(&tmp, dir.join(name)).is_ok();
    if !ok { let _ = std::fs::remove_file(&tmp); }
    ok
}

/// The kept captures in `dir`, newest first: every `<id>.png` with its
/// thumbnail, the thumbnail made again if it is missing. Work files a quit
/// left behind are deleted.
fn load_entries(dir: &Path) -> Vec<RecentEntry> {
    let Ok(read) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut out = Vec::new();
    for f in read.flatten() {
        let name = f.file_name().to_string_lossy().into_owned();
        // Work files: this worker's `.tmp-<name>`, and the start-up copy's
        // `.<name>.tmp-<pid>-<n>` (atomic_file) left by a crash.
        if name.starts_with(".tmp-") || (name.starts_with('.') && name.contains(".tmp-")) {
            let _ = std::fs::remove_file(f.path());
            continue;
        }
        let Some(id) = name.strip_suffix(".png").filter(|s| !s.ends_with(".thumb")) else { continue };
        let Some(ms) = id.split('-').next().and_then(|m| m.parse::<u64>().ok()) else { continue };
        let Ok(size) = image::image_dimensions(f.path()) else { continue };
        // A thumbnail kept from before they were made at twice the size (or
        // missing) is made again from the picture, and kept.
        let wanted = fitted(size);
        let kept = image::open(dir.join(format!("{id}.thumb.png"))).map(|i| i.to_rgba8()).ok().filter(|t| t.dimensions() == wanted);
        let thumb = match kept {
            Some(t) => Ok(t),
            None => image::open(f.path()).map(|i| {
                let t = thumbnail(&i.to_rgba8());
                write_atomic(dir, &format!("{id}.thumb.png"), &t);
                t
            }),
        };
        let Ok(thumb) = thumb else { continue };
        out.push(RecentEntry { id: id.to_owned(), ms, size, thumb });
    }
    out.sort_by(|a, b| b.id.cmp(&a.id));
    out
}

/// Delete everything Snapflare keeps in `dir` (and only that).
fn clear_dir(dir: &Path) {
    let Ok(read) = std::fs::read_dir(dir) else { return };
    for f in read.flatten() {
        let name = f.file_name().to_string_lossy().into_owned();
        if name.ends_with(".png") { let _ = std::fs::remove_file(f.path()); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use snapflare_platform::wake::{start_named, waking_channel, Body, WakingReceiver, Waker};
    use std::sync::mpsc::{channel, Sender};
    use std::time::{Duration, Instant};

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("sf-recent-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn pic(w: u32, h: u32, v: u8) -> RgbaImage { RgbaImage::from_pixel(w, h, image::Rgba([v, v, v, 255])) }

    /// The thread on `dir`, its command sender, its replies, and its end.
    struct Running {
        cmds: Sender<RecentCmd>,
        replies: WakingReceiver<RecentReply>,
        ended: std::sync::mpsc::Receiver<()>,
    }

    fn start(dir: &Path, enabled: bool) -> Running {
        let (cmds, rx) = channel();
        let (out, replies) = waking_channel(&Waker::new());
        let (done, ended) = channel();
        let dir = dir.to_path_buf();
        start_named("recent", Body::new(move |_| { run(dir, enabled, rx, out); let _ = done.send(()); })).unwrap();
        Running { cmds, replies, ended }
    }

    impl Running {
        fn record(&self, session: u64, img: RgbaImage) { let _ = self.cmds.send(RecentCmd::Write { session, img }); }

        /// Drops the sender and waits for the thread to finish what it had.
        fn shutdown(self) {
            drop(self.cmds);
            let _ = self.ended.recv_timeout(Duration::from_secs(5));
        }
    }

    /// Wait (up to 5 s) for the list the worker reports to be `done`, and
    /// return it as it last was.
    fn wait_for(r: &Running, done: impl Fn(&[RecentEntry]) -> bool) -> Vec<RecentEntry> {
        let until = Instant::now() + Duration::from_secs(5);
        let mut last = Vec::new();
        while Instant::now() < until {
            for reply in r.replies.try_iter() { if let RecentReply::Changed(l) = reply { last = l; } }
            if done(&last) { return last; }
            std::thread::sleep(Duration::from_millis(10));
        }
        last
    }

    fn settle(r: &Running, n: usize) -> Vec<RecentEntry> { wait_for(r, |l| l.len() == n) }

    #[test]
    fn keeps_the_newest_ten_and_one_item_per_session() {
        let d = temp_dir("keep");
        let r = start(&d, true);
        for i in 0..12 { r.record(i, pic(40 + i as u32, 30, i as u8)); }
        // Every write done: the last one is newest.
        let list = wait_for(&r, |l| l.first().is_some_and(|e| e.size == (51, 30)));
        assert_eq!(list.len(), KEEP);
        assert_eq!(list[0].size, (51, 30), "newest first");
        assert_eq!(list[KEEP - 1].size, (42, 30), "the two oldest went");
        // Copied, then saved: one item, the later picture.
        r.record(11, pic(200, 100, 9));
        let list = wait_for(&r, |l| l.first().is_some_and(|e| e.size == (200, 100)));
        assert_eq!(list[0].size, (200, 100));
        assert_eq!(list.iter().filter(|e| e.size == (51, 30)).count(), 0, "replaced, not added");
        let files = std::fs::read_dir(&d).unwrap().count();
        assert_eq!(files, 2 * KEEP, "a picture and a thumbnail each, nothing else");
        // Read back, after a restart too.
        r.shutdown();
        let r = start(&d, true);
        let again = settle(&r, KEEP);
        assert_eq!(again.iter().map(|e| e.id.clone()).collect::<Vec<_>>(),
                   list.iter().map(|e| e.id.clone()).collect::<Vec<_>>());
        assert!(again[0].thumb.width() <= THUMB.0 && again[0].thumb.height() <= THUMB.1);
        let _ = r.cmds.send(RecentCmd::Load { id: again[0].id.clone(), edit: true });
        let _ = r.cmds.send(RecentCmd::Load { id: "nope".into(), edit: false });
        let until = Instant::now() + Duration::from_secs(5);
        let (mut loaded, mut gone) = (None, false);
        while Instant::now() < until && (loaded.is_none() || !gone) {
            for reply in r.replies.try_iter() {
                match reply {
                    RecentReply::Loaded { img, edit } => loaded = Some((img.dimensions(), edit)),
                    RecentReply::Gone => gone = true,
                    RecentReply::Changed(_) => {}
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(loaded, Some(((200, 100), true)));
        assert!(gone);
        r.shutdown();
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn turning_it_off_clears_and_stops_keeping() {
        let d = temp_dir("off");
        let r = start(&d, true);
        r.record(1, pic(10, 10, 1));
        r.record(2, pic(10, 10, 2));
        settle(&r, 2);
        let _ = r.cmds.send(RecentCmd::Enable(false));
        r.record(3, pic(10, 10, 3));
        assert!(settle(&r, 0).is_empty());
        r.shutdown();
        assert_eq!(std::fs::read_dir(&d).map(|i| i.count()).unwrap_or(0), 0, "nothing left on disk");
        // Off at start: left-over pictures are deleted.
        std::fs::create_dir_all(&d).unwrap();
        pic(5, 5, 1).save(d.join("0000000000001-1-1.png")).unwrap();
        let r = start(&d, false);
        settle(&r, 0);
        r.shutdown();
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_thumbnail_fits_its_box_and_keeps_its_shape() {
        // Twice the 96 x 60 box the tray draws them in.
        assert_eq!(thumbnail(&pic(1920, 1080, 0)).dimensions(), (192, 108));
        assert_eq!(thumbnail(&pic(300, 900, 0)).dimensions(), (40, 120));
        assert_eq!(thumbnail(&pic(40, 20, 0)).dimensions(), (40, 20), "never enlarged");
    }
}
