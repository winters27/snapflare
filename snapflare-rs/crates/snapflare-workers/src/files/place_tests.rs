use std::cell::Cell;
use std::io::Write as _;
use std::panic::{catch_unwind, AssertUnwindSafe};

use snapflare_core::run::{
    DestVolume, NetProtocol, ReplaceConfirmed, RunToken, FORM_CREATE_COPY, FORM_RENAME, FORM_RENAME_THEN_COPY,
    OTHER_POINTS, RESTART_POINTS,
};
use snapflare_platform::wake::{start_named, Body};

use super::*;
use crate::files::fail;
use crate::state::StateSub;

thread_local! {
    /// The test's volume answers every no-replace rename Unsupported.
    static RENAMES_REFUSED: Cell<bool> = const { Cell::new(false) };
}

pub(super) fn rename_refused() -> bool { RENAMES_REFUSED.with(Cell::get) }

const TOKEN: RunToken = RunToken::from_raw(0xc3);

/// Runs `body` on a worker thread, as every placement runs.
fn worker(body: impl FnOnce() + Send + 'static) {
    let (tx, rx) = std::sync::mpsc::channel();
    start_named("work-test", Body::new(move |_| {
        fail::reset();
        let _ = tx.send(catch_unwind(AssertUnwindSafe(body)));
    })).unwrap();
    if let Err(panic) = rx.recv_timeout(Duration::from_secs(300)).expect("the test body ended") {
        std::panic::resume_unwind(panic);
    }
}

struct Bed {
    root: PathBuf,
    dir: StateDir,
    dest: PathBuf,
    volume: DestVolume,
    made: Cell<u32>,
}

fn bed(tag: &str) -> Bed {
    let root = std::env::temp_dir().join(format!("snapflare-place-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let dest = root.join("dest");
    std::fs::create_dir_all(&dest).unwrap();
    let dir = state::at(&root.join("state")).unwrap();
    let volume = state::work_place(&dir, &dest).unwrap().dest().clone();
    Bed { root, dir, dest, volume, made: Cell::new(0) }
}

impl Bed {
    /// A finished local file in the state folder.
    fn local(&self, bytes: &[u8]) -> OwnPath {
        self.made.set(self.made.get() + 1);
        let src = state::own(&self.dir, TOKEN, StateSub::SaveWork, &format!("{}.mp4", self.made.get())).unwrap();
        std::fs::create_dir_all(src.path().parent().unwrap()).unwrap();
        std::fs::write(src.path(), bytes).unwrap();
        src
    }

    fn target(&self, name: &str, kind: DestKind, cap: PlaceCap, same_volume: bool) -> StagedTarget {
        StagedTarget {
            final_path: self.dest.join(name),
            dest: DestVolume { kind, ..self.volume.clone() },
            cap,
            same_volume,
            item: 7,
        }
    }

    fn place(&self, src: &OwnPath, target: &StagedTarget, log: &mut MemoryLog) -> PlaceAnswer {
        place_staged(&self.dir, &ExitFlag::new(), src, target, log, &mut Sha256Judge, None)
    }

    /// Our own tokened names left on the destination.
    fn leftovers(&self) -> Vec<String> {
        std::fs::read_dir(&self.dest).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.contains(".snapflare-")).collect()
    }

    fn finish(self) {
        drop(self.dir);
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn network() -> DestKind { DestKind::Network { protocol: NetProtocol::Smb } }

fn bytes(seed: u8, len: usize) -> Vec<u8> { (0..len).map(|i| (i as u8).wrapping_mul(seed).wrapping_add(seed)).collect() }

/// Whether `trace` walks `form`: each step at its next place in the form,
/// off its main point only where `OTHER_POINTS` allows the step after it,
/// and a new attempt only where `RESTART_POINTS` allows it.
fn walks(trace: &[PlaceStep], form: &[&str]) -> Result<(), String> {
    let mut at = 0;
    for (i, step) in trace.iter().enumerate() {
        let name = step.name();
        let next = trace.get(i + 1).map_or("<end>", |s| s.name());
        if OTHER_POINTS.iter().any(|(s, before)| *s == name && before.contains(&next)) { continue; }
        if let Some(pos) = form[at..].iter().position(|f| *f == name) {
            at += pos + 1;
            continue;
        }
        let prev = i.checked_sub(1).map_or("", |p| trace[p].name());
        if RESTART_POINTS.iter().any(|(s, after)| *s == name && after.contains(&prev)) {
            at = form.iter().position(|f| *f == name).unwrap() + 1;
            continue;
        }
        return Err(format!("{name} at {i} in {:?}", trace.iter().map(|s| s.name()).collect::<Vec<_>>()));
    }
    Ok(())
}

#[test]
fn each_form_places_the_file_and_walks_its_steps_in_order() {
    worker(|| {
        let bed = bed("forms");
        // The final's name, its volume, the capability, the same volume,
        // whether renames are refused, and the form it must walk.
        type Case = (&'static str, DestKind, PlaceCap, bool, bool, &'static [&'static str]);
        let cases: [Case; 5] = [
            ("rename.mp4", network(), PlaceCap::Rename, false, false, FORM_RENAME),
            ("copy.mp4", network(), PlaceCap::CreateCopy, false, false, FORM_CREATE_COPY),
            ("switch.mp4", network(), PlaceCap::Rename, false, true, FORM_RENAME_THEN_COPY),
            ("same.mp4", DestKind::Local, PlaceCap::Rename, true, false, FORM_RENAME),
            ("local.mp4", DestKind::Local, PlaceCap::CreateCopy, false, false, FORM_CREATE_COPY),
        ];
        for (name, kind, cap, same_volume, refused, form) in cases {
            let data = bytes(name.len() as u8, 3 * READ_CHUNK + 17);
            let src = bed.local(&data);
            let target = bed.target(name, kind.clone(), cap, same_volume);
            let mut log = MemoryLog::default();
            RENAMES_REFUSED.with(|r| r.set(refused));
            fail::take_trace();
            let answer = bed.place(&src, &target, &mut log);
            RENAMES_REFUSED.with(|r| r.set(false));
            assert_eq!(answer, PlaceAnswer::Placed { path: target.final_path.clone(), held: false }, "{name}");
            assert_eq!(std::fs::read(&target.final_path).unwrap(), data, "{name}");
            let trace = fail::take_trace();
            walks(&trace, form).unwrap_or_else(|e| panic!("{name}: {e}"));
            let st = log.state();
            assert!(st.verified && st.placed.is_some(), "{name}");
            let read_back = trace.contains(&PlaceStep::ReadBack);
            assert_eq!(read_back, kind != DestKind::Local, "{name}: only a checked kind reads back");
            assert_eq!(src.path().exists(), !same_volume, "{name}: the caller deletes the local file");
            assert!(bed.leftovers().is_empty(), "{name}: {:?}", bed.leftovers());
        }
        bed.finish();
    });
}

#[test]
fn a_taken_final_holding_the_same_bytes_is_adopted() {
    worker(|| {
        let bed = bed("adopt");
        let data = bytes(3, 5000);
        let src = bed.local(&data);
        let target = bed.target("a.mp4", network(), PlaceCap::Rename, false);
        std::fs::write(&target.final_path, &data).unwrap();
        let mut log = MemoryLog::default();
        fail::take_trace();
        assert_eq!(bed.place(&src, &target, &mut log), PlaceAnswer::Placed { path: target.final_path.clone(), held: false });
        let trace = fail::take_trace();
        walks(&trace, FORM_RENAME).unwrap();
        let after_place = &trace[trace.iter().position(|s| *s == PlaceStep::PlaceTarget).unwrap() + 1..];
        assert_eq!(&after_place[..3], [PlaceStep::CheckTarget, PlaceStep::WritePlaceRecord, PlaceStep::DeleteTarget]);
        assert!(bed.leftovers().is_empty(), "our target went: {:?}", bed.leftovers());
        assert_eq!(log.state().placed.unwrap().sha256, log.state().named.unwrap().sha256);
        bed.finish();
    });
}

#[test]
fn a_taken_final_holding_other_bytes_takes_the_next_free_name_and_reuses_the_target() {
    worker(|| {
        let bed = bed("taken");
        let data = bytes(5, 7000);
        let src = bed.local(&data);
        let mut target = bed.target("a.mp4", network(), PlaceCap::Rename, false);
        std::fs::write(&target.final_path, b"somebody else's").unwrap();
        let mut log = MemoryLog::default();
        let PlaceAnswer::Taken { target: kept, taken } = bed.place(&src, &target, &mut log) else { panic!("taken") };
        assert_eq!(taken, target.final_path);
        assert_eq!(std::fs::read(&kept).unwrap(), data, "the flushed target is kept");
        target.final_path = next_free_name(&target.final_path);
        assert_eq!(target.final_path, bed.dest.join("a (2).mp4"));
        fail::take_trace();
        assert_eq!(bed.place(&src, &target, &mut log), PlaceAnswer::Placed { path: target.final_path.clone(), held: false });
        let trace = fail::take_trace();
        assert_eq!(trace[0], PlaceStep::RecordRenaming, "no second copy: {trace:?}");
        assert_eq!(std::fs::read(&target.final_path).unwrap(), data);
        assert_eq!(std::fs::read(bed.dest.join("a.mp4")).unwrap(), b"somebody else's");
        assert!(bed.leftovers().is_empty());
        bed.finish();
    });
}

#[test]
fn a_read_back_that_sees_altered_bytes_fails_and_the_local_file_stays() {
    worker(|| {
        let bed = bed("altered");
        let data = bytes(7, 2 * READ_CHUNK);
        let src = bed.local(&data);
        let target = bed.target("a.mp4", network(), PlaceCap::Rename, false);
        let final_path = target.final_path.clone();
        // The drive keeps other bytes than it was sent, under the same
        // length and time.
        fail::seam(move |step| {
            if step == PlaceStep::ReadBack {
                let mut kept = std::fs::read(&final_path).unwrap();
                kept[READ_CHUNK + 3] ^= 0xFF;
                let file = std::fs::OpenOptions::new().write(true).open(&final_path).unwrap();
                let modified = file.metadata().unwrap().modified().unwrap();
                (&file).write_all(&kept).unwrap();
                file.set_modified(modified).unwrap();
            }
        });
        let mut log = MemoryLog::default();
        fail::take_trace();
        let answer = bed.place(&src, &target, &mut log);
        let trace = fail::take_trace();
        fail::reset();
        assert_eq!(answer, PlaceAnswer::NotConfirmed { folder: bed.dest.clone() });
        assert_eq!(trace.iter().filter(|s| **s == PlaceStep::ReadBack).count(), 2, "{trace:?}");
        walks(&trace, FORM_RENAME).unwrap();
        let st = log.state();
        assert_eq!(st.read_back_failed, 2, "one re-place, then NotConfirmed");
        assert!(!st.verified);
        assert_eq!(std::fs::read(src.path()).unwrap(), data, "the local file is kept whole");
        assert!(bed.leftovers().is_empty(), "the set-aside final went: {:?}", bed.leftovers());

        // Try again: the read is whole now, so it is verified.
        log.try_again().unwrap();
        assert_eq!(bed.place(&src, &target, &mut log), PlaceAnswer::Placed { path: target.final_path.clone(), held: false });
        assert_eq!(std::fs::read(&target.final_path).unwrap(), data);
        bed.finish();
    });
}

#[test]
fn an_unlisted_volume_holds_the_local_copy_after_an_equal_read_back() {
    worker(|| {
        let bed = bed("hold");
        let data = bytes(9, 4321);
        let src = bed.local(&data);
        let target = bed.target("a.mp4", DestKind::Unlisted, PlaceCap::Rename, false);
        let mut log = MemoryLog::default();
        assert_eq!(bed.place(&src, &target, &mut log), PlaceAnswer::Placed { path: target.final_path.clone(), held: true });
        assert!(!src.path().exists(), "the local copy moved into held/");
        let nonce = log.state().holding.unwrap();
        let held = state::held_file(&bed.dir, nonce).unwrap();
        assert_eq!(std::fs::read(held).unwrap(), data);
        let (_, record) = state::held_records(&bed.dir).into_iter().find(|(_, r)| r.nonce == nonce).unwrap();
        assert_eq!((record.state, record.why, record.copy), (HeldState::Held, HeldWhy::Unlisted, true));
        bed.finish();
    });
}

#[test]
fn a_record_that_fails_to_write_stops_before_its_step() {
    worker(|| {
        let bed = bed("unwritable");
        let src = bed.local(b"bytes");
        let target = bed.target("a.mp4", network(), PlaceCap::Rename, false);
        let mut log = MemoryLog { refuse: Some("named"), ..MemoryLog::default() };
        assert_eq!(bed.place(&src, &target, &mut log), PlaceAnswer::Stopped { why: StopWhy::StateUnwritable });
        assert_eq!(std::fs::read_dir(&bed.dest).unwrap().count(), 0, "nothing written on the destination");
        let mut log = MemoryLog { refuse: Some("renaming"), ..MemoryLog::default() };
        assert_eq!(bed.place(&src, &target, &mut log), PlaceAnswer::Stopped { why: StopWhy::StateUnwritable });
        assert!(!target.final_path.exists(), "the place never ran");
        log.refuse = None;
        assert_eq!(bed.place(&src, &target, &mut log), PlaceAnswer::Placed { path: target.final_path.clone(), held: false });
        assert!(bed.leftovers().is_empty(), "the earlier target went: {:?}", bed.leftovers());
        bed.finish();
    });
}

#[test]
fn a_confirmed_replace_replaces_only_the_file_the_person_confirmed() {
    worker(|| {
        let bed = bed("replace");
        let data = bytes(11, 3000);
        let src = bed.local(&data);
        let target = bed.target("a.mp4", network(), PlaceCap::Rename, false);
        std::fs::write(&target.final_path, b"the old picture").unwrap();
        let confirmed = state::identity_of(&std::fs::File::open(&target.final_path).unwrap()).unwrap();
        let exit = ExitFlag::new();
        let mut log = MemoryLog::default();
        let replace = Some(Replace::Person(ReplaceConfirmed { identity: Some(confirmed) }));
        let answer = place_staged(&bed.dir, &exit, &src, &target, &mut log, &mut Sha256Judge, replace);
        assert_eq!(answer, PlaceAnswer::Placed { path: target.final_path.clone(), held: false });
        assert_eq!(std::fs::read(&target.final_path).unwrap(), data);
        assert!(bed.leftovers().is_empty(), "the set-aside went: {:?}", bed.leftovers());

        // Changed after the dialog read it: the next name, nothing replaced.
        let src = bed.local(&data);
        std::fs::write(&target.final_path, b"edited since").unwrap();
        let mut log = MemoryLog::default();
        let replace = Some(Replace::Person(ReplaceConfirmed { identity: Some(confirmed) }));
        let answer = place_staged(&bed.dir, &exit, &src, &target, &mut log, &mut Sha256Judge, replace);
        assert!(matches!(answer, PlaceAnswer::Taken { .. }), "{answer:?}");
        assert_eq!(std::fs::read(&target.final_path).unwrap(), b"edited since");
        bed.finish();
    });
}

/// Places one file with a cut the `nth` time `step` is reached, then calls
/// again (a caller's next name after a `Taken`) until it is placed.
fn cut_and_resume(bed: &Bed, name: &str, kind: &DestKind, cap: PlaceCap, same_volume: bool, step: PlaceStep, nth: usize) {
    let data = bytes(step as u8 + 1, READ_CHUNK + 999);
    let src = bed.local(&data);
    let mut target = bed.target(name, kind.clone(), cap, same_volume);
    let mut log = MemoryLog::default();
    fail::cut_at(step, nth);
    let cut = catch_unwind(AssertUnwindSafe(|| bed.place(&src, &target, &mut log)));
    let cut = cut.expect_err("the cut was reached");
    assert!(cut.downcast_ref::<fail::Cut>().is_some(), "{step:?}: a real failure");
    let mut placed = None;
    for _ in 0..4 {
        match bed.place(&src, &target, &mut log) {
            PlaceAnswer::Placed { path, held } => { placed = Some((path, held)); break; }
            PlaceAnswer::Taken { .. } => target.final_path = next_free_name(&target.final_path),
            other => panic!("{name} cut at {step:?} {nth}: {other:?}"),
        }
    }
    let (path, held) = placed.unwrap_or_else(|| panic!("{name} cut at {step:?}: never placed"));
    assert_eq!(std::fs::read(&path).unwrap(), data, "{name} cut at {step:?}: one whole final");
    assert!(bed.leftovers().is_empty(), "{name} cut at {step:?}: {:?}", bed.leftovers());
    if held {
        let nonce = log.state().holding.unwrap();
        assert_eq!(std::fs::read(state::held_file(&bed.dir, nonce).unwrap()).unwrap(), data, "{name} cut at {step:?}");
    } else if !same_volume {
        assert_eq!(std::fs::read(src.path()).unwrap(), data, "{name} cut at {step:?}: the local file kept");
    }
}

#[test]
fn a_cut_at_any_step_resumes_to_one_whole_final_and_loses_nothing() {
    worker(|| {
        let bed = bed("cuts");
        let forms = [
            ("rename", network(), PlaceCap::Rename, false, false),
            ("copy", network(), PlaceCap::CreateCopy, false, false),
            ("switch", network(), PlaceCap::Rename, false, true),
            ("same", DestKind::Local, PlaceCap::Rename, true, false),
            ("hold", DestKind::Unlisted, PlaceCap::Rename, false, false),
        ];
        for (form, kind, cap, same_volume, refused) in forms {
            RENAMES_REFUSED.with(|r| r.set(refused));
            // A clean run's steps are the cut points.
            let src = bed.local(&bytes(1, READ_CHUNK + 999));
            let target = bed.target(&format!("{form}-clean.mp4"), kind.clone(), cap, same_volume);
            fail::take_trace();
            assert!(matches!(bed.place(&src, &target, &mut MemoryLog::default()), PlaceAnswer::Placed { .. }), "{form}");
            let trace = fail::take_trace();
            for (i, step) in trace.iter().enumerate() {
                let nth = trace[..i].iter().filter(|s| *s == step).count();
                cut_and_resume(&bed, &format!("{form}-{i}.mp4"), &kind, cap, same_volume, *step, nth);
            }
            RENAMES_REFUSED.with(|r| r.set(false));
        }
        bed.finish();
    });
}
