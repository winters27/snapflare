//! The crash test's harness and its source tests against the crash model.
//!
//! The model (`tests/fixtures/V-crash-model.py`, committed as the plan's
//! checked copy) runs each (shape, mode) pair from one clean case: every
//! crash point of the first run, then for each, every crash point of the
//! next run. Each case is one fixture line, `shape|mode|plan|steps|sha256-16
//! of the trace`, and each pair one digest-table line, `shape|mode|runs|
//! sha256 of its fixture lines`. `crash-digests-windows-sample8.txt` is the
//! CI sample (`--os windows --sample 8 --digests`), every eighth point;
//! `crash-digests-windows-full.txt` is every point. The close's crash test
//! runs each kept pair through [`sweep`] on the fake volumes, hashes its own
//! lines and compares them with the table's line for that pair.

use std::path::Path;

use sha2::{Digest, Sha256};

use super::crash::Traced;
use super::shapes::{model_modes, LEFT_OUT_MODES, LEFT_OUT_SHAPES, SHAPES};
use super::Step;
use snapflare_core::run::{PlaceStep, NOT_ON_WINDOWS, RUN_ORDER};

const MODEL: &str = include_str!("../../../tests/fixtures/V-crash-model.py");
const SAMPLE8: &str = include_str!("../../../tests/fixtures/crash-digests-windows-sample8.txt");
const FULL: &str = include_str!("../../../tests/fixtures/crash-digests-windows-full.txt");
/// The model's fixture lines for two small pairs at every point.
const EXCERPT: &str = include_str!("../../../tests/fixtures/crash-fixture-excerpt.txt");
/// The model's `--trace` output for one case.
const TRACE: &str = include_str!("../../../tests/fixtures/crash-trace-excerpt.txt");

/// The stride of the CI sample.
pub(crate) const SAMPLE: usize = 8;

/// One case's crash plan: the step count each run is cut at, `None` for a
/// run that goes to its end.
pub(crate) type Plan = [Option<usize>];

fn hex(bytes: &[u8]) -> String { bytes.iter().map(|b| format!("{b:02x}")).collect() }

/// A traced step as the model's trace writes it.
pub(crate) fn word((step, role): &Traced) -> String {
    match role {
        Some(role) => format!("{}@{}", step.name(), role.word()),
        None => step.name().to_string(),
    }
}

/// The first 16 hex digits of the SHA-256 of the trace's words joined by
/// newlines.
pub(crate) fn trace_digest(words: &[String]) -> String { hex(&Sha256::digest(words.join("\n")))[..16].to_string() }

/// A plan as the model writes it: `None` or the count, joined by commas.
pub(crate) fn plan_text(plan: &Plan) -> String {
    plan.iter().map(|p| p.map_or_else(|| "None".to_string(), |n| n.to_string())).collect::<Vec<_>>().join(",")
}

/// One case's fixture line.
pub(crate) fn fixture_line(shape: &str, mode: &str, plan: &Plan, trace: &[Traced]) -> String {
    let words: Vec<String> = trace.iter().map(word).collect();
    format!("{shape}|{mode}|{}|{}|{}", plan_text(plan), words.len(), trace_digest(&words))
}

/// A pair's digest: the SHA-256 of its fixture lines joined by newlines.
pub(crate) fn pair_digest(lines: &[String]) -> String { hex(&Sha256::digest(lines.join("\n"))) }

/// Runs every case of one pair in the model's order, every `stride`-th
/// crash point: `one` runs a plan and answers the step count each run took
/// (a cut run's count is its cut point).
pub(crate) fn sweep(stride: usize, mut one: impl FnMut(&Plan) -> Vec<usize>) {
    let first = one(&[None]).first().copied().unwrap_or(0);
    for i in (0..first).step_by(stride) {
        one(&[Some(i)]);
        let next = one(&[Some(i), None]).get(1).copied().unwrap_or(0);
        for j in (0..next).step_by(stride) { one(&[Some(i), Some(j)]); }
    }
}

/// One digest-table line.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Pair<'a> {
    pub shape: &'a str,
    pub mode: &'a str,
    pub runs: usize,
    pub sha256: &'a str,
}

/// A digest table's header and pairs, in order.
pub(crate) fn table(text: &str) -> (&str, Vec<Pair<'_>>) {
    let mut lines = text.lines();
    let header = lines.next().expect("a header");
    let pairs = lines.filter(|l| !l.is_empty()).map(|l| {
        let mut f = l.rsplitn(4, '|');
        let sha256 = f.next().expect("sha256");
        let runs = f.next().expect("runs").parse().expect("a run count");
        let mode = f.next().expect("mode");
        Pair { shape: f.next().expect("shape"), mode, runs, sha256 }
    }).collect();
    (header, pairs)
}

/// The quoted names that open each line of the model's Python block that
/// starts `start`, up to its closing line.
fn model_block(start: &str, close: &str) -> Vec<String> {
    let model = MODEL.replace("\r\n", "\n");
    let at = model.find(start).unwrap_or_else(|| panic!("{start} in the model"));
    let body = &model[at + start.len()..];
    let end = body.find(close).unwrap_or_else(|| panic!("{start}'s end in the model"));
    body[..end].lines().filter_map(|l| {
        let l = l.trim_start().trim_start_matches('{');
        let rest = l.strip_prefix('"')?;
        Some(rest[..rest.find('"')?].to_string())
    }).collect()
}

#[test]
fn step_is_run_order_less_not_on_windows() {
    let names: Vec<&str> = Step::ALL.iter().map(|s| s.name()).collect();
    let windows: Vec<&str> = RUN_ORDER.iter().copied().filter(|s| !NOT_ON_WINDOWS.contains(s)).collect();
    assert_eq!(names, windows);
}

#[test]
fn step_is_the_models_steps_less_its_windows_unreached() {
    let steps = model_block("\nSTEPS = [\n", "\n]\n");
    let unreached = model_block("\nWIN_UNREACHED = {", "}\n");
    assert_eq!(steps, RUN_ORDER, "the model's STEPS is RUN_ORDER");
    let mut not_on = NOT_ON_WINDOWS.to_vec();
    not_on.sort_unstable();
    let mut model_not_on: Vec<&str> = unreached.iter().map(String::as_str).collect();
    model_not_on.sort_unstable();
    assert_eq!(model_not_on, not_on, "the model's WIN_UNREACHED is NOT_ON_WINDOWS");
    let names: Vec<&str> = Step::ALL.iter().map(|s| s.name()).collect();
    let windows: Vec<&str> = steps.iter().map(String::as_str).filter(|s| !unreached.iter().any(|u| u == s)).collect();
    assert_eq!(names, windows);
}

#[test]
fn every_windows_placement_step_is_a_step() {
    for place in PlaceStep::ALL {
        assert_eq!(Step::of_place(*place).map(Step::name), Some(place.name()), "{place:?}");
    }
}

#[test]
fn a_case_line_hashes_its_trace_as_the_model_does() {
    // the model's --trace output: a header ending in the digest, the words, then the checks
    let mut lines = TRACE.lines();
    let header = lines.next().expect("a header");
    let want = header.rsplit(" | ").next().expect("a digest");
    let words: Vec<String> = lines.next().expect("the words").split(' ').map(str::to_string).collect();
    assert_eq!(trace_digest(&words), want);
    let traced: Vec<Traced> = words.iter().map(|w| {
        let (name, role) = w.split_once('@').map_or((w.as_str(), None), |(n, r)| (n, Some(r)));
        let step = *Step::ALL.iter().find(|s| s.name() == name).unwrap_or_else(|| panic!("{name}"));
        let role = role.map(|r| *ROLES.iter().find(|x| x.word() == r).unwrap_or_else(|| panic!("{r}")));
        (step, role)
    }).collect();
    let mut head = header.split(" | ");
    let (shape, mode) = (head.next().unwrap(), head.next().unwrap());
    let line = fixture_line(shape, mode, &[None], &traced);
    assert_eq!(line, format!("{shape}|{mode}|None|{}|{want}", words.len()));
    assert!(EXCERPT.lines().any(|l| l == line), "the trace's line is the excerpt's");
}

const ROLES: &[super::Role] = &[super::Role::Final, super::Role::Fin, super::Role::Gif, super::Role::Rec,
    super::Role::Role, super::Role::Place, super::Role::Held, super::Role::Hold, super::Role::Old,
    super::Role::CopyBack];

#[test]
fn the_sweep_runs_the_models_cases_in_its_order() {
    let (_, full) = table(FULL);
    let (_, sample) = table(SAMPLE8);
    let mut pairs: Vec<(&str, &str)> = Vec::new();
    for line in EXCERPT.lines().filter(|l| !l.starts_with('#')) {
        let mut f = line.split('|');
        let key = (f.next().unwrap(), f.next().unwrap());
        if !pairs.contains(&key) { pairs.push(key); }
    }
    assert_eq!(pairs.len(), 2);
    for (shape, mode) in pairs {
        let prefix = format!("{shape}|{mode}|");
        let cases: Vec<(&str, &str)> = EXCERPT.lines().filter_map(|l| l.strip_prefix(&prefix))
            .map(|rest| (&rest[..rest.find('|').unwrap()], rest)).collect();
        let line_of = |plan: &str| cases.iter().find(|(p, _)| *p == plan).map(|(_, r)| format!("{prefix}{r}"));
        let after = |head: &str| cases.iter().filter(|(p, _)| p.strip_prefix(head).is_some_and(|t| t.parse::<usize>().is_ok())).count();
        for (stride, want) in [(1, &full), (SAMPLE, &sample)] {
            let mut lines = Vec::new();
            sweep(stride, |plan| {
                let text = plan_text(plan);
                lines.push(line_of(&text).unwrap_or_else(|| panic!("{prefix}{text} in the excerpt")));
                match plan {
                    [None] => vec![after("")],
                    [Some(i), None] => vec![*i, after(&format!("{i},"))],
                    _ => Vec::new(),
                }
            });
            let pair = want.iter().find(|p| p.shape == shape && p.mode == mode).expect("the pair in the table");
            assert_eq!((lines.len(), pair_digest(&lines).as_str()), (pair.runs, pair.sha256), "{prefix} at {stride}");
        }
    }
}

#[test]
fn the_tables_hold_every_kept_pair_and_name_the_left_out_ones() {
    let (head8, sample) = table(SAMPLE8);
    let (head_full, full) = table(FULL);
    assert!(head8.contains("os windows, sample 8"), "{head8}");
    assert!(head_full.contains("os windows, sample 1"), "{head_full}");
    let keys = |t: &[Pair<'_>]| t.iter().map(|p| (p.shape.to_string(), p.mode.to_string())).collect::<Vec<_>>();
    assert_eq!(keys(&sample), keys(&full), "the two tables hold the same pairs");
    // the table's shapes in order are the kept shapes and the left-out ones, nothing else
    let mut shapes: Vec<&str> = Vec::new();
    for p in &sample {
        if shapes.last() != Some(&p.shape) { shapes.push(p.shape); }
    }
    let kept: Vec<&str> = shapes.iter().copied().filter(|s| !LEFT_OUT_SHAPES.iter().any(|(n, _)| n == s)).collect();
    assert_eq!(kept, SHAPES.iter().map(|s| s.name).collect::<Vec<_>>());
    for (name, _) in LEFT_OUT_SHAPES { assert!(shapes.contains(name), "{name} is the model's"); }
    // each kept shape's modes are the model's, and the kept ones are those not left out
    for shape in SHAPES {
        let modes: Vec<&str> = sample.iter().filter(|p| p.shape == shape.name).map(|p| p.mode).collect();
        assert_eq!(modes, model_modes(shape), "{}", shape.name);
        let run: Vec<&str> = shape.modes().iter().map(|m| m.name()).collect();
        let kept: Vec<&str> = modes.iter().copied().filter(|m| !LEFT_OUT_MODES.iter().any(|(n, _)| n == m)).collect();
        assert_eq!(run, kept, "{}", shape.name);
    }
    for (mode, _) in LEFT_OUT_MODES { assert!(sample.iter().any(|p| p.mode == *mode), "{mode} is the model's"); }
}


/// Runs one case of the close on the fake volumes: its first run is
/// `drive::Close`, each later run the next start's recovery.
fn run_case(shape: &'static super::shapes::Shape, mode: super::shapes::Mode, plan: &Plan) -> super::case::Ran {
    super::case::run_case(shape, mode, plan)
}

/// The kept shapes the case harness runs so far: the InPlace ones, less
/// those whose machinery is still to come.
fn harnessed(shape: &super::shapes::Shape) -> bool {
    !shape.staged && shape.quits.is_empty() && !shape.removable && !shape.fat
}

/// Sweeps every kept pair `pick` takes against the sample table; answers
/// the pairs whose lines differ, each with its first problem. With
/// `SNAPFLARE_GATE_DUMP` set to a folder, each pair's lines are written
/// there, to set beside the model's `--fixture` output.
fn sweep_pairs(pick: impl Fn(&super::shapes::Shape) -> bool) -> (Vec<String>, std::collections::BTreeSet<&'static str>) {
    let (_, sample) = table(SAMPLE8);
    let only = std::env::var("SNAPFLARE_GATE_SHAPE").ok();
    let dump = std::env::var("SNAPFLARE_GATE_DUMP").ok();
    let mut reached = std::collections::BTreeSet::new();
    let mut bad = Vec::new();
    for shape in SHAPES.iter().filter(|s| pick(s)) {
        if only.as_deref().is_some_and(|o| !shape.name.contains(o)) { continue; }
        for mode in shape.modes() {
            let mut lines = Vec::new();
            let mut problem = None;
            sweep(SAMPLE, |plan| {
                let case = run_case(shape, mode, plan);
                if problem.is_none() {
                    if let Some(p) = case.problems.first() { problem = Some(format!("{}: {p}", plan_text(plan))); }
                }
                reached.extend(case.trace.iter().map(|(s, _)| s.name()));
                lines.push(fixture_line(shape.name, mode.name(), plan, &case.trace));
                case.steps
            });
            if let Some(dir) = &dump {
                let name: String = format!("{}|{}", shape.name, mode.name()).chars()
                    .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
                let _ = std::fs::write(Path::new(dir).join(format!("{name}.txt")), lines.join("\n"));
            }
            let pair = sample.iter().find(|p| p.shape == shape.name && p.mode == mode.name()).expect("in the table");
            if (lines.len(), pair_digest(&lines)) != (pair.runs, pair.sha256.to_string()) || problem.is_some() {
                bad.push(format!("{} | {} | {} of {} runs{}", shape.name, mode.name(), lines.len(), pair.runs,
                                 problem.map(|p| format!(" | {p}")).unwrap_or_default()));
            }
        }
    }
    (bad, reached)
}

/// One case's trace, as the model's `--trace` prints it: set
/// `SNAPFLARE_GATE_TRACE` to `<shape name>|<mode>|<plan>` (the plan as
/// `3,n`).
#[test]
#[ignore = "a diagnostic, run by hand"]
fn trace_one_case() {
    let Ok(want) = std::env::var("SNAPFLARE_GATE_TRACE") else { return };
    let mut f = want.split('|');
    let (name, mode, plan) = (f.next().unwrap(), f.next().unwrap(), f.next().unwrap());
    let shape = SHAPES.iter().find(|s| s.name == name).expect("a kept shape");
    let mode = shape.modes().into_iter().find(|m| m.name() == mode).expect("its mode");
    let plan: Vec<Option<usize>> = plan.split(',').map(|p| p.parse().ok()).collect();
    let case = run_case(shape, mode, &plan);
    let words: Vec<String> = case.trace.iter().map(word).collect();
    println!("{} | {} | {:?} | steps per run {:?} | {}", shape.name, mode.name(), plan, case.steps, trace_digest(&words));
    println!("{}", words.join(" "));
    println!("problems: {:?}", case.problems);
}

/// Why a kept shape is not swept trace-exact here, or `None` for one that
/// is.
fn not_traced(shape: &super::shapes::Shape) -> Option<&'static str> {
    if harnessed(shape) { return None; }
    Some(if shape.staged {
        "outcome-tested against M's placement, not trace-exact (coordinator 2026-11-27): \
         live::every_cut_of_a_staged_close_ends_placed_once_or_kept"
    } else if shape.removable {
        "the drive pulled mid-step (every later step meeting it gone, the cut attempt given back): still to come"
    } else {
        "a FAT stick's content identity and its pending delete: still to come"
    })
}

/// Every kept shape: the harnessed ones swept at the CI sample, each pair's
/// lines equal to the committed digest table's; every other one named with
/// its reason.
#[test]
fn every_step_of_every_kept_pair_crashes_on_the_fake() {
    for shape in SHAPES {
        if let Some(why) = not_traced(shape) { println!("{}: {why}", shape.name); }
    }
    let (bad, reached) = sweep_pairs(harnessed);
    assert!(bad.is_empty(), "{} pairs differ from the model:\n{}", bad.len(), bad.join("\n"));
    assert!(reached.iter().all(|r| Step::ALL.iter().any(|s| s.name() == *r)));
    let traced = SHAPES.iter().filter(|s| not_traced(s).is_none()).count();
    assert!(traced >= 30, "{traced}");
}
