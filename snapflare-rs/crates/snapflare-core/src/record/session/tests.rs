use super::*;
use crate::record::contract::PartEndWhy;

const MS: i64 = 1_000_000;
const ENTRY: RecId = RecId(0xabc);

fn plan(sound: &[Source]) -> Plan {
    Plan {
        entry: ENTRY, fps: 30, sound: sound.to_vec(), capture: CaptureKind::Gdigrab, encoder: EncoderKind::Libx264,
        steps: vec![EncoderKind::H264Mf, EncoderKind::Libx264],
        volume: WorkVolume { folder: PathBuf::from(r"D:\Clips"), drive: "D:".into(), system: false },
        countdown: None, asked_at: 0,
    }
}

fn events(actions: &[SessionAction]) -> Vec<SessionEvent> {
    actions.iter().filter_map(|a| match a { SessionAction::Send(e) => Some(e.clone()), _ => None }).collect()
}

fn answer(actions: &[SessionAction]) -> Option<(Keep, SessionEvent)> {
    actions.iter().find_map(|a| match a { SessionAction::End { keep, answer } => Some((*keep, answer.clone())), _ => None })
}

fn tick(pumps: &[(Source, u64)]) -> Vec<(Source, PumpReport)> {
    pumps.iter().map(|&(s, beats)| (s, PumpReport::Tick { part: 1, attempt: 1, samples: 0, device_beats: beats })).collect()
}

/// A session launched with every pump open and plenty of room, its first
/// attempt spawned at `t = 0`.
fn launched(sound: &[Source]) -> SessionState {
    let mut s = SessionState::new(plan(sound));
    let pumps = sound.iter().map(|&src| (src, Ok(()))).collect();
    let got = s.step(0, SessionInput::Launched { pumps, free: Some(100 * GB) });
    assert!(matches!(got.last(), Some(SessionAction::Spawn { attempt: 1, .. })), "{got:?}");
    let pipes = sound.iter().map(|&src| (src, format!(r"\\.\pipe\snapflare-rec-{src:?}"))).collect();
    assert!(s.step(0, SessionInput::Spawned { pipes, expect: None }).is_empty());
    s
}

/// A session recording since `t = 1 s`.
fn recording(sound: &[Source]) -> SessionState {
    let mut s = launched(sound);
    s.step(500 * MS, SessionInput::Line("Input #0, gdigrab, from 'desktop':".into()));
    let got = s.step(S, SessionInput::Progress { frame: 1, dup: 0, drop: 0 });
    assert!(matches!(events(&got).as_slice(), [SessionEvent::Started { .. }]), "{got:?}");
    assert!(s.has_started());
    s
}

#[test]
fn a_start_reports_its_attempt_and_its_start_with_what_it_records() {
    let mut s = SessionState::new(plan(&[Source::Mic, Source::PcSound]));
    let got = s.step(0, SessionInput::Launched {
        pumps: vec![(Source::Mic, Ok(())), (Source::PcSound, Ok(()))], free: Some(100 * GB),
    });
    assert_eq!(got, [
        SessionAction::Send(SessionEvent::Phase { phase: StartPhase::Spawned { attempt: 1 }, entry: Some(ENTRY) }),
        SessionAction::Spawn { part: 1, attempt: 1, capture: CaptureKind::Gdigrab, encoder: EncoderKind::Libx264,
                               respawn: vec![], pumps: vec![Source::Mic, Source::PcSound], go: None },
    ]);
    s.step(0, SessionInput::Spawned { pipes: vec![], expect: None });
    // a progress block before any frame starts nothing
    assert!(s.step(MS, SessionInput::Progress { frame: 0, dup: 0, drop: 0 }).is_empty());
    let got = s.step(2 * MS, SessionInput::Progress { frame: 1, dup: 0, drop: 0 });
    assert_eq!(events(&got), [SessionEvent::Started {
        id: ENTRY, go: None, capture: CaptureKind::Gdigrab, encoder: EncoderKind::Libx264,
        sources: vec![Source::Screen, Source::Mic, Source::PcSound], dropped: vec![], late_by: None, silent_head: None,
    }]);
}

#[test]
fn a_start_with_no_count_is_late_only_past_its_normal_start_cost() {
    let late_at = |first: i64| {
        let mut s = launched(&[Source::Mic]);
        let got = s.step(first, SessionInput::Progress { frame: 1, dup: 0, drop: 0 });
        events(&got).into_iter().find_map(|e| match e { SessionEvent::Started { late_by, .. } => Some(late_by), _ => None })
            .expect("started")
    };
    // a slow monitor read made a 1.2 s start on Brandon's PC: that is not late
    assert_eq!(late_at(1_200 * MS), None);
    assert_eq!(late_at(LATE_UNCOUNTED_NS), None);
    assert_eq!(late_at(1_600 * MS), Some(Duration::from_millis(1_600)));
}

// ---- Stop, Cancel and Quit, answered from every stage --------------------------------------------------------

#[test]
fn every_command_before_go_cancels_with_its_own_reason_and_keeps_nothing() {
    for (cmd, reason) in [(SessionCmd::Stop, CancelReason::BeforeGo), (SessionCmd::Cancel, CancelReason::Asked),
                          (SessionCmd::Quit, CancelReason::QuitBeforeGo), (SessionCmd::QuitNow, CancelReason::QuitBeforeGo),
                          (SessionCmd::SessionEnd, CancelReason::QuitBeforeGo)] {
        // still launching: nothing runs yet
        let mut s = SessionState::new(plan(&[Source::Mic]));
        let got = s.step(0, SessionInput::Cmd(cmd));
        assert_eq!(got, [SessionAction::End { keep: Keep::Drop, answer: SessionEvent::Cancelled { reason } }], "{cmd:?}");
        assert!(s.is_over());
        assert!(s.step(MS, SessionInput::Launched { pumps: vec![], free: None }).is_empty(), "nothing after the end");
        // spawned, before its first frame: FFmpeg is killed first
        let mut s = launched(&[Source::Mic]);
        let got = s.step(MS, SessionInput::Cmd(cmd));
        assert_eq!(got, [SessionAction::Kill,
                         SessionAction::End { keep: Keep::Drop, answer: SessionEvent::Cancelled { reason } }], "{cmd:?}");
        assert!(s.step(2 * MS, SessionInput::Exited).is_empty());
    }
}

// ---- pause and resume ---------------------------------------------------------------------------------------

/// A session on `plan` recording since `t = 1 s`.
fn recording_on(plan: Plan) -> SessionState {
    let mut s = SessionState::new(plan);
    s.step(0, SessionInput::Launched { pumps: vec![], free: Some(100 * GB) });
    s.step(0, SessionInput::Spawned { pipes: vec![], expect: None });
    assert!(matches!(events(&s.step(S, SessionInput::Progress { frame: 1, dup: 0, drop: 0 })).as_slice(),
                     [SessionEvent::Started { .. }]));
    s
}

/// FFmpeg's end when Desktop Duplication lost the screen under the part.
fn lost(s: &mut SessionState, at: i64) -> Vec<SessionAction> {
    s.step(at, SessionInput::Line("[Parsed_ddagrab_0 @ 0000021c] AcquireNextFrame failed: 887a0026".into()));
    s.step(at, SessionInput::Exited)
}

/// The part `Spawn` asks for, if the actions hold one.
fn spawned(got: &[SessionAction]) -> Option<(u32, u8)> {
    got.iter().find_map(|a| match a { SessionAction::Spawn { part, attempt, .. } => Some((*part, *attempt)), _ => None })
}

/// The resume try's FFmpeg running: refused by the screen, or its first
/// frame.
fn refused(s: &mut SessionState, at: i64) -> Vec<SessionAction> {
    s.step(at, SessionInput::Spawned { pipes: vec![], expect: None });
    s.step(at, SessionInput::Line("[Parsed_ddagrab_0 @ 0000021c] Desktop duplication access denied".into()));
    s.step(at, SessionInput::Exited)
}

fn records(s: &mut SessionState, at: i64) -> Vec<SessionAction> {
    s.step(at, SessionInput::Spawned { pipes: vec![], expect: None });
    s.step(at, SessionInput::Progress { frame: 1, dup: 0, drop: 0 })
}

fn paused(reason: PauseReason, part: u32) -> SessionEvent { SessionEvent::Paused { reason, part } }

#[test]
fn a_lock_ends_the_part_with_its_sound_and_the_unlock_starts_the_next() {
    let mut s = recording(&[Source::Mic]);
    assert_eq!(s.step(2 * S, SessionInput::Cmd(SessionCmd::Lock { locked: true })), [SessionAction::EndParts]);
    let ended = PumpReport::PartEnded { part: 1, attempt: 1, samples: 48_000, why: PartEndWhy::Asked };
    assert_eq!(s.step(2 * S + 10 * MS, SessionInput::Pump { source: Source::Mic, report: ended }),
               [SessionAction::EndInput { source: Source::Mic, disconnect: false }, SessionAction::AskToFinish]);
    assert_eq!(events(&s.step(2 * S + 200 * MS, SessionInput::Exited)), [paused(PauseReason::Locked, 1)]);
    assert!(s.is_paused() && !s.is_over());

    // locked all night: no retry, and none of it counts toward the end
    let mut s = recording(&[]);
    assert_eq!(s.step(2 * S, SessionInput::Cmd(SessionCmd::Lock { locked: true })), [SessionAction::AskToFinish]);
    assert_eq!(events(&s.step(3 * S, SessionInput::Exited)), [paused(PauseReason::Locked, 1)]);
    for t in 4..3600 {
        let got = s.step(t * S, SessionInput::Tick);
        assert!(spawned(&got).is_none() && answer(&got).is_none(), "{t}: {got:?}");
    }
    assert!(s.step(3600 * S, SessionInput::Cmd(SessionCmd::Lock { locked: false })).is_empty());
    assert_eq!(spawned(&s.step(3600 * S + 100 * MS, SessionInput::Tick)), Some((2, 1)), "the first retry step");
    assert_eq!(events(&records(&mut s, 3600 * S + 200 * MS)), [SessionEvent::Resumed { part: 2 }]);
    assert!(!s.is_paused());
    assert_eq!(s.recorded_parts(), 2);
}

#[test]
fn a_screen_back_at_the_first_retry_is_told_nothing() {
    let mut s = recording(&[]);
    assert!(events(&lost(&mut s, 5 * S)).is_empty());
    assert!(s.is_paused());
    assert_eq!(spawned(&s.step(5 * S + 100 * MS, SessionInput::Tick)), Some((2, 1)));
    assert!(events(&records(&mut s, 5 * S + 150 * MS)).is_empty(), "no Paused, so no Resumed");
    assert_eq!(s.recorded_parts(), 2);
}

#[test]
fn a_screen_that_stays_away_is_told_once_and_retried_on_its_steps_with_no_fallback() {
    let mut s = recording(&[]);
    lost(&mut s, 5 * S);
    let mut at = Vec::new();
    let mut seen = Vec::new();
    for t in (5_000..30_000).step_by(50) {
        let now = i64::from(t) * MS;
        let got = s.step(now, SessionInput::Tick);
        seen.extend(events(&got));
        if let Some((part, attempt)) = spawned(&got) {
            assert_eq!(part, 2, "a try that got no frame keeps its part number");
            at.push((t, attempt));
            let got = refused(&mut s, now + MS);
            assert!(events(&got).is_empty() && answer(&got).is_none(), "still paused: {got:?}");
        }
    }
    // the four steps from the loss, then every 10 s
    assert_eq!(at, [(5_100, 1), (5_300, 2), (6_000, 3), (8_000, 4), (18_000, 5), (28_000, 6)]);
    assert_eq!(seen, [paused(PauseReason::SourceLost, 1)], "told once, a second in, with no Fallback");
    // a display change is a trigger: the steps again from it
    s.step(29 * S, SessionInput::Cmd(SessionCmd::RetrySource));
    assert_eq!(spawned(&s.step(29 * S + 100 * MS, SessionInput::Tick)), Some((2, 7)));
    assert_eq!(events(&records(&mut s, 29 * S + 200 * MS)), [SessionEvent::Resumed { part: 2 }]);
}

#[test]
fn a_lock_that_takes_the_screen_first_is_told_as_the_lock() {
    let mut s = recording(&[]);
    lost(&mut s, 5 * S);
    assert_eq!(events(&s.step(5 * S + 50 * MS, SessionInput::Cmd(SessionCmd::Lock { locked: true }))),
               [paused(PauseReason::Locked, 1)]);
    let got: Vec<SessionAction> = (6..30).flat_map(|t| s.step(t * S, SessionInput::Tick)).collect();
    assert!(events(&got).is_empty() && spawned(&got).is_none(), "{got:?}");

    // the lock comes while a resume is being tried: it is killed, still paused
    let mut s = recording(&[]);
    lost(&mut s, 5 * S);
    assert!(spawned(&s.step(5 * S + 100 * MS, SessionInput::Tick)).is_some());
    s.step(5 * S + 110 * MS, SessionInput::Spawned { pipes: vec![], expect: None });
    assert_eq!(s.step(5 * S + 120 * MS, SessionInput::Cmd(SessionCmd::Lock { locked: true })),
               [SessionAction::Send(paused(PauseReason::Locked, 1)), SessionAction::Kill]);
    assert!(s.step(5 * S + 130 * MS, SessionInput::Exited).is_empty());
    assert!(s.is_paused());
    assert!(spawned(&s.step(9 * S, SessionInput::Tick)).is_none(), "locked");
}

#[test]
fn a_sleep_stops_ffmpeg_inside_its_bound_and_the_wake_starts_the_next_part() {
    // q at once, with the pumps' part ends
    let mut s = recording(&[Source::Mic]);
    assert_eq!(s.step(2 * S, SessionInput::Cmd(SessionCmd::Suspend)), [SessionAction::EndParts, SessionAction::AskToFinish]);

    let mut s = recording(&[]);
    assert_eq!(s.step(5 * S, SessionInput::Cmd(SessionCmd::Suspend)), [SessionAction::AskToFinish]);
    assert!(s.step(5 * S + SUSPEND_NS - MS, SessionInput::Tick).is_empty());
    assert_eq!(s.step(5 * S + SUSPEND_NS + MS, SessionInput::Tick), [SessionAction::Kill]);
    assert_eq!(events(&s.step(5 * S + SUSPEND_NS + 2 * MS, SessionInput::Exited)), [paused(PauseReason::Suspended, 1)]);
    assert!(spawned(&s.step(7 * S, SessionInput::Tick)).is_none(), "no retry steps before the wake");
    // asleep for an hour, then the wake
    assert!(s.step(3600 * S, SessionInput::Cmd(SessionCmd::RetrySource)).is_empty());
    assert_eq!(spawned(&s.step(3600 * S + 100 * MS, SessionInput::Tick)), Some((2, 1)));
    assert_eq!(events(&records(&mut s, 3600 * S + 200 * MS)), [SessionEvent::Resumed { part: 2 }]);

    // a lid closed: the lock, then the sleep, is one pause and one word
    let mut s = recording(&[]);
    s.step(5 * S, SessionInput::Cmd(SessionCmd::Lock { locked: true }));
    assert!(s.step(5 * S + 10 * MS, SessionInput::Cmd(SessionCmd::Suspend)).is_empty());
    assert_eq!(s.step(5 * S + 10 * MS + SUSPEND_NS + MS, SessionInput::Tick), [SessionAction::Kill], "the sleep's bound");
    assert_eq!(events(&s.step(6 * S + 20 * MS, SessionInput::Exited)), [paused(PauseReason::Locked, 1)]);
    assert!(s.step(6 * S + 30 * MS, SessionInput::Cmd(SessionCmd::Suspend)).is_empty());
}

#[test]
fn ten_minutes_paused_while_unlocked_ends_the_recording_with_its_parts_saved() {
    let mut s = recording(&[]);
    lost(&mut s, 5 * S);
    let mut ended = None;
    let mut t = 5;
    while ended.is_none() && t < 10_000 {
        t += 1;
        // locked from 100 s to 400 s, and asleep from 450 s to 3450 s: neither counts
        if t == 100 { s.step(t * S, SessionInput::Cmd(SessionCmd::Lock { locked: true })); }
        if t == 400 { s.step(t * S, SessionInput::Cmd(SessionCmd::Lock { locked: false })); }
        if (451..3450).contains(&t) { continue; }
        let got = s.step(t * S, SessionInput::Tick);
        if let Some(end) = answer(&got) { ended = Some((t, end)); }
        if spawned(&got).is_some() { refused(&mut s, t * S + MS); }
    }
    // 94 s before the lock, 51 s after it, then the rest after the wake
    assert_eq!(ended, Some((3450 + 455, (Keep::Finish, SessionEvent::Ended {
        job: FinishJob::Queue { entry: ENTRY }, split: false, why: EndWhy::PausedTooLong }))));

    // counted per pause: a part that recorded between two pauses starts it again
    let mut s = recording(&[]);
    lost(&mut s, 5 * S);
    for t in 6..500 {
        if spawned(&s.step(t * S, SessionInput::Tick)).is_some() { refused(&mut s, t * S + MS); }
    }
    s.step(500 * S, SessionInput::Cmd(SessionCmd::RetrySource));
    assert!(spawned(&s.step(500 * S + 100 * MS, SessionInput::Tick)).is_some());
    records(&mut s, 500 * S + 200 * MS);
    lost(&mut s, 501 * S);
    for t in 502..1000 {
        let got = s.step(t * S, SessionInput::Tick);
        assert!(answer(&got).is_none(), "{t}");
        if spawned(&got).is_some() { refused(&mut s, t * S + MS); }
    }
}

#[test]
fn stop_quit_and_quit_now_while_paused_end_at_once() {
    for (cmd, want) in [(SessionCmd::Stop, Some((Keep::Finish, EndWhy::Asked))),
                        (SessionCmd::Cancel, Some((Keep::Finish, EndWhy::Asked))),
                        (SessionCmd::Quit, Some((Keep::Finish, EndWhy::Quit))),
                        (SessionCmd::QuitNow, Some((Keep::Interrupted, EndWhy::Quit)))] {
        let mut s = recording(&[]);
        lost(&mut s, 5 * S);
        let got = s.step(6 * S, SessionInput::Cmd(cmd));
        assert_eq!(answer(&got).map(|(k, e)| match e { SessionEvent::Ended { why, .. } => (k, why), _ => panic!("{e:?}") }),
                   want, "{cmd:?}");
        assert_eq!(s.recorded_parts(), 1);
    }
    // during a resume being tried, it is killed first
    let mut s = recording(&[]);
    lost(&mut s, 5 * S);
    assert!(spawned(&s.step(5 * S + 100 * MS, SessionInput::Tick)).is_some());
    let got = s.step(5 * S + 120 * MS, SessionInput::Cmd(SessionCmd::Stop));
    assert_eq!(got.first(), Some(&SessionAction::Kill));
    assert!(matches!(answer(&got), Some((Keep::Finish, SessionEvent::Ended { why: EndWhy::Asked, .. }))));
    assert_eq!(s.recorded_parts(), 1, "the try that got no frame is no part");
    // and a Stop while the part ends for a lock is the recording's stop
    let mut s = recording(&[]);
    s.step(5 * S, SessionInput::Cmd(SessionCmd::Lock { locked: true }));
    s.step(5 * S + MS, SessionInput::Cmd(SessionCmd::Stop));
    assert!(matches!(answer(&s.step(6 * S, SessionInput::Exited)), Some((_, SessionEvent::Ended { why: EndWhy::Asked, .. }))));
}

#[test]
fn a_resume_whose_encoder_fails_steps_down_the_ladder_on_the_same_part() {
    let mut s = recording_on(Plan { encoder: EncoderKind::H264Mf, steps: Vec::new(), ..plan(&[]) });
    lost(&mut s, 5 * S);
    assert_eq!(spawned(&s.step(5 * S + 100 * MS, SessionInput::Tick)), Some((2, 1)));
    s.step(5 * S + 110 * MS, SessionInput::Spawned { pipes: vec![], expect: None });
    let got = failed(&mut s, 5 * S + 120 * MS, &["[h264_mf @ 1] MFT_MESSAGE_NOTIFY_BEGIN_STREAMING failed"]);
    assert_eq!(events(&got), [SessionEvent::Fallback { why: FallbackWhy::Encoder, capture: CaptureKind::Gdigrab,
                                                       encoder: EncoderKind::Libx264, go: None }]);
    assert!(matches!(got.last(), Some(SessionAction::Spawn { part: 2, attempt: 2, encoder: EncoderKind::Libx264, .. })));
    // the processor's own failure there ends the recording, its part saved
    s.step(5 * S + 130 * MS, SessionInput::Spawned { pipes: vec![], expect: None });
    let got = failed(&mut s, 5 * S + 140 * MS, &["Error while opening encoder for output stream #0:0"]);
    assert!(matches!(answer(&got), Some((Keep::Finish, SessionEvent::Ended { why: EndWhy::EncoderDied, .. }))), "{got:?}");
}

#[test]
fn an_encoder_that_dies_under_the_lock_is_a_pause_and_a_plain_death_still_ends() {
    let mut s = recording(&[]);
    s.step(2 * S, SessionInput::Cmd(SessionCmd::Lock { locked: false }));
    assert!(matches!(answer(&s.step(3 * S, SessionInput::Exited)), Some((_, SessionEvent::Ended { why: EndWhy::EncoderDied, .. }))));
    // the session's own lock state, whatever FFmpeg said
    let mut s = recording(&[]);
    s.step(2 * S, SessionInput::Line("Conversion failed!".into()));
    let mut s2 = s.clone();
    s2.locked = true;
    assert_eq!(events(&s2.step(3 * S, SessionInput::Exited)), [paused(PauseReason::Locked, 1)]);
    assert!(answer(&s.step(3 * S, SessionInput::Exited)).is_some());
    assert!(source_lost(&["[gdigrab @ 1] Failed to capture image (error 5)".into()]));
    assert!(!source_lost(&["Input #0, gdigrab, from 'desktop':".into()]));
}

#[test]
fn a_recording_ends_saved_at_its_sixty_fourth_part() {
    let mut s = recording(&[]);
    let mut t = 2 * S;
    for part in 2..=MAX_PARTS {
        lost(&mut s, t);
        assert_eq!(spawned(&s.step(t + 100 * MS, SessionInput::Tick)), Some((part, 1)));
        records(&mut s, t + 200 * MS);
        t += S;
    }
    assert_eq!(s.recorded_parts(), MAX_PARTS);
    let got = lost(&mut s, t);
    assert!(matches!(answer(&got), Some((Keep::Finish, SessionEvent::Ended { why: EndWhy::PausedTooLong, .. }))), "{got:?}");
}

#[test]
fn a_clock_step_under_gdigrab_starts_a_new_part_at_once_with_no_word() {
    let mut s = recording(&[]);
    assert_eq!(s.step(5 * S, SessionInput::Cmd(SessionCmd::ClockStep)), [SessionAction::AskToFinish]);
    assert!(s.step(5 * S + 100 * MS, SessionInput::Exited).is_empty());
    assert_eq!(spawned(&s.step(5 * S + 101 * MS, SessionInput::Tick)), Some((2, 1)));
    assert!(events(&records(&mut s, 5 * S + 200 * MS)).is_empty());
    // ddagrab keeps its own clock from its first frame
    let mut s = recording_on(Plan { capture: CaptureKind::Ddagrab, ..plan(&[]) });
    assert!(s.step(5 * S, SessionInput::Cmd(SessionCmd::ClockStep)).is_empty());
}

#[test]
fn a_pause_holds_no_sound_change_and_a_lock_before_the_first_frame_changes_nothing() {
    let mut s = recording(&[Source::Mic]);
    assert_eq!(lost(&mut s, 2 * S), [SessionAction::EndParts]);
    let got = s.step(2 * S + MS, SessionInput::Pump { source: Source::Mic, report: PumpReport::Overflow { part: 1, attempt: 1, ms: 250 } });
    assert!(events(&got).is_empty(), "{got:?}");
    // (the start's own bounds and ladder deal with a lock during it)
    let mut s = launched(&[]);
    for cmd in [SessionCmd::Lock { locked: true }, SessionCmd::Suspend, SessionCmd::RetrySource, SessionCmd::ClockStep,
                SessionCmd::Resume { latch_seq: 1 }] {
        assert!(s.step(MS, SessionInput::Cmd(cmd)).is_empty(), "{cmd:?}");
    }
    assert!(!s.is_over());
    // the Linux latch's Resume means nothing on Windows
    let mut s = recording(&[]);
    lost(&mut s, 2 * S);
    assert!(s.step(2 * S + MS, SessionInput::Cmd(SessionCmd::Resume { latch_seq: 0 })).is_empty());
}

#[test]
fn every_pause_reason_has_its_one_toast() {
    assert_eq!(pause_words(PauseReason::Locked), "Paused: the screen was locked");
    assert_eq!(pause_words(PauseReason::LockSignal { latch_seq: 3 }), pause_words(PauseReason::Locked));
    assert_eq!(pause_words(PauseReason::SourceLost), "Paused: the screen went away");
    assert_eq!(pause_words(PauseReason::Suspended), "Paused: the computer went to sleep");
}

#[test]
fn stop_ends_the_pumps_parts_first_so_their_sound_reaches_ffmpeg_before_q() {
    let mut s = recording(&[Source::Mic, Source::PcSound]);
    assert_eq!(s.step(5 * S, SessionInput::Cmd(SessionCmd::Stop)), [SessionAction::EndParts]);
    // a second Stop while ending is the same stop
    assert!(s.step(5 * S + MS, SessionInput::Cmd(SessionCmd::Stop)).is_empty());
    let ended = |part| PumpReport::PartEnded { part, attempt: 1, samples: 48_000, why: PartEndWhy::Asked };
    assert_eq!(s.step(5 * S + 10 * MS, SessionInput::Pump { source: Source::Mic, report: ended(1) }),
               [SessionAction::EndInput { source: Source::Mic, disconnect: false }]);
    assert_eq!(s.step(5 * S + 20 * MS, SessionInput::Pump { source: Source::PcSound, report: ended(1) }),
               [SessionAction::EndInput { source: Source::PcSound, disconnect: false }, SessionAction::AskToFinish]);
    let got = s.step(6 * S, SessionInput::Exited);
    assert_eq!(answer(&got), Some((Keep::Finish, SessionEvent::Ended {
        job: FinishJob::Queue { entry: ENTRY }, split: false, why: EndWhy::Asked,
    })));
    assert!(s.is_over());
}

#[test]
fn a_pump_that_never_ends_its_part_holds_q_back_one_second_at_most() {
    let mut s = recording(&[Source::Mic]);
    assert_eq!(s.step(5 * S, SessionInput::Cmd(SessionCmd::Stop)), [SessionAction::EndParts]);
    assert!(!s.step(5 * S + 900 * MS, SessionInput::Tick).contains(&SessionAction::AskToFinish));
    assert!(s.step(6 * S + MS, SessionInput::Tick).contains(&SessionAction::AskToFinish));
}

#[test]
fn a_silent_recording_sends_q_at_once_and_an_encoder_that_never_ends_is_killed_at_the_bound() {
    let mut s = recording(&[]);
    assert_eq!(s.step(5 * S, SessionInput::Cmd(SessionCmd::Stop)), [SessionAction::AskToFinish]);
    assert!(!s.step(5 * S + STOP_NS - MS, SessionInput::Tick).contains(&SessionAction::Kill));
    assert_eq!(s.step(5 * S + STOP_NS + MS, SessionInput::Tick), [SessionAction::Kill]);
    // killed, its file still goes to the finish
    let got = s.step(5 * S + STOP_NS + 2 * MS, SessionInput::Exited);
    assert_eq!(answer(&got).map(|(k, _)| k), Some(Keep::Finish));
}

#[test]
fn quit_after_go_stops_as_stop_does_and_answers_quit() {
    let mut s = recording(&[]);
    assert_eq!(s.step(2 * S, SessionInput::Cmd(SessionCmd::Quit)), [SessionAction::AskToFinish]);
    let got = s.step(3 * S, SessionInput::Exited);
    assert_eq!(answer(&got), Some((Keep::Finish, SessionEvent::Ended {
        job: FinishJob::Queue { entry: ENTRY }, split: false, why: EndWhy::Quit,
    })));
    // and a Quit during a Stop already under way makes it Quit's
    let mut s = recording(&[]);
    s.step(2 * S, SessionInput::Cmd(SessionCmd::Stop));
    assert!(s.step(2 * S + MS, SessionInput::Cmd(SessionCmd::Quit)).is_empty());
    let got = s.step(3 * S, SessionInput::Exited);
    assert!(matches!(answer(&got), Some((_, SessionEvent::Ended { why: EndWhy::Quit, .. }))));
}

#[test]
fn quit_now_from_every_stage_after_go_kills_and_keeps_the_entry() {
    let kept = Some((Keep::Interrupted, SessionEvent::Ended { job: FinishJob::Kept { entry: ENTRY }, split: false, why: EndWhy::Quit }));
    for stage in 0..3 {
        let mut s = recording(&[Source::Mic]);
        if stage >= 1 { s.step(2 * S, SessionInput::Cmd(SessionCmd::Stop)); }
        if stage >= 2 { s.step(4 * S, SessionInput::Tick); }
        let got = s.step(5 * S, SessionInput::Cmd(SessionCmd::QuitNow));
        assert_eq!(got.first(), Some(&SessionAction::Kill), "stage {stage}");
        assert_eq!(answer(&got), kept, "stage {stage}");
    }
}

#[test]
fn the_session_end_asks_ffmpeg_to_finish_and_keeps_the_part_at_its_short_bound() {
    let mut s = recording(&[]);
    assert_eq!(s.step(2 * S, SessionInput::Cmd(SessionCmd::SessionEnd)), [SessionAction::AskToFinish]);
    assert!(s.step(2 * S + SESSION_END_NS - MS, SessionInput::Tick).is_empty());
    assert_eq!(s.step(2 * S + SESSION_END_NS + MS, SessionInput::Tick), [SessionAction::Kill]);
    let got = s.step(2 * S + SESSION_END_NS + 2 * MS, SessionInput::Exited);
    assert_eq!(answer(&got).map(|(k, e)| (k, matches!(e, SessionEvent::Ended { job: FinishJob::Kept { .. }, .. }))),
               Some((Keep::Interrupted, true)));
}

#[test]
fn an_encoder_that_dies_mid_recording_ends_it_and_its_file_is_finished() {
    let mut s = recording(&[]);
    let got = s.step(9 * S, SessionInput::Exited);
    assert_eq!(answer(&got), Some((Keep::Finish, SessionEvent::Ended {
        job: FinishJob::Queue { entry: ENTRY }, split: false, why: EndWhy::EncoderDied,
    })));
}

// ---- start failures -------------------------------------------------------------------------------------------

fn failed(s: &mut SessionState, at: i64, lines: &[&str]) -> Vec<SessionAction> {
    for l in lines { s.step(at, SessionInput::Line((*l).into())); }
    s.step(at, SessionInput::Exited)
}

#[test]
fn failures_sort_by_their_lines() {
    let sort = |l: &str| sort_failure(&[l.to_owned()]);
    assert_eq!(sort(r"C:\Clips\a.mkv: No space left on device"), FailClass::Output);
    assert_eq!(sort("[out#0/matroska] Error opening output C:\\x.mkv: Permission denied"), FailClass::Output);
    assert_eq!(sort(r"\\.\pipe\snapflare-rec-0123: No such file or directory"), FailClass::InputOpen);
    assert_eq!(sort("[vost#0:0/h264_nvenc] Error while opening encoder - maybe incorrect parameters"), FailClass::Encoder);
    assert_eq!(sort("[gdigrab @ 0000] Failed to capture image (error 6)"), FailClass::Capture);
    assert_eq!(sort("Conversion failed!"), FailClass::Unknown);
}

#[test]
fn an_output_failure_ends_at_once_naming_the_folder() {
    let mut s = launched(&[]);
    let got = failed(&mut s, S, &["Error opening output D:\\Clips\\a.mkv: Permission denied"]);
    let Some((Keep::Drop, SessionEvent::Failed { why, last_words })) = answer(&got) else { panic!("{got:?}") };
    assert_eq!(why, FailWhy::Output { folder: PathBuf::from(r"D:\Clips") });
    assert_eq!(last_words[0], r"Can't record: Snapflare can't write to D:\Clips");
    assert!(last_words[1].contains("Permission denied"), "FFmpeg's own line follows");
}

#[test]
fn the_last_rung_ends_with_its_words_and_ffmpegs_last_lines() {
    for (line, why, lead) in [
        ("[vost#0:0/libx264] Error while opening encoder", FailWhy::Encoder, words_v::V_ENCODER_FAILED),
        ("[gdigrab @ 01] Failed to capture image", FailWhy::Capture, words_v::V_CAPTURE_FAILED),
        ("Conversion failed!", FailWhy::Unknown, words_v::V_START_FAILED),
    ] {
        let mut s = launched(&[]);
        let got = failed(&mut s, S, &["frame=    0 fps=0.0", line]);
        assert_eq!(answer(&got), Some((Keep::Drop, SessionEvent::Failed { why, last_words: vec![lead.into(), line.into()] })));
    }
}

#[test]
fn a_vendor_encoder_steps_down_the_ladder_to_the_cpu_then_fails() {
    let mut s = SessionState::new(Plan { encoder: EncoderKind::H264Nvenc, capture: CaptureKind::Ddagrab, ..plan(&[]) });
    s.step(0, SessionInput::Launched { pumps: vec![], free: None });
    let got = failed(&mut s, S, &["[h264_nvenc] OpenEncodeSessionEx failed"]);
    assert_eq!(events(&got)[0], SessionEvent::Fallback { why: FallbackWhy::Encoder, capture: CaptureKind::Ddagrab,
                                                        encoder: EncoderKind::H264Mf, go: None });
    assert!(matches!(got.last(), Some(SessionAction::Spawn { attempt: 2, encoder: EncoderKind::H264Mf, .. })));
    assert_eq!(fallback_words(FallbackWhy::Encoder, EncoderKind::H264Mf), None);
    let got = failed(&mut s, 2 * S, &["[h264_mf] MFT could not be opened"]);
    assert!(matches!(got.last(), Some(SessionAction::Spawn { attempt: 3, encoder: EncoderKind::Libx264,
                                                             capture: CaptureKind::Ddagrab, .. })));
    assert_eq!(fallback_words(FallbackWhy::Encoder, EncoderKind::Libx264), Some("Recording with the CPU"));
    // ddagrab fails: gdigrab, the encoder kept
    let got = failed(&mut s, 3 * S, &["[ddagrab] AcquireNextFrame failed"]);
    assert!(matches!(got.last(), Some(SessionAction::Spawn { attempt: 4, capture: CaptureKind::Gdigrab, .. })));
    assert_eq!(fallback_words(FallbackWhy::Capture, EncoderKind::Libx264), Some("Recording with the slower capture"));
    // four attempts are all a start gets
    let got = failed(&mut s, 4 * S, &["Conversion failed!"]);
    assert!(matches!(answer(&got), Some((Keep::Drop, SessionEvent::Failed { why: FailWhy::AttemptsUsed, .. }))));
}

#[test]
fn an_encoder_failure_steps_only_to_proven_encoders() {
    // Media Foundation not proven here: the vendor encoder steps to the CPU
    let mut s = SessionState::new(Plan { encoder: EncoderKind::H264Nvenc, capture: CaptureKind::Ddagrab,
                                         steps: vec![EncoderKind::Libx264], ..plan(&[]) });
    s.step(0, SessionInput::Launched { pumps: vec![], free: None });
    let got = failed(&mut s, S, &["[h264_nvenc] OpenEncodeSessionEx failed"]);
    assert_eq!(events(&got)[0], SessionEvent::Fallback { why: FallbackWhy::Encoder, capture: CaptureKind::Ddagrab,
                                                        encoder: EncoderKind::Libx264, go: None });
    // with no steps at all the processor is still there
    assert_eq!(next_rung(FailClass::Encoder, (CaptureKind::Ddagrab, EncoderKind::H264Mf), &[]),
               Some((CaptureKind::Ddagrab, EncoderKind::Libx264, FallbackWhy::Encoder)));
    assert_eq!(next_rung(FailClass::Encoder, (CaptureKind::Gdigrab, EncoderKind::Libx264), &[EncoderKind::Libx264]), None);
}

#[test]
fn an_unknown_failure_goes_to_the_cpu_with_gdigrab_once() {
    let mut s = SessionState::new(Plan { encoder: EncoderKind::H264Amf, capture: CaptureKind::DdagrabStack, ..plan(&[]) });
    s.step(0, SessionInput::Launched { pumps: vec![], free: None });
    let got = failed(&mut s, S, &["Conversion failed!"]);
    assert!(matches!(got.last(), Some(SessionAction::Spawn { attempt: 2, capture: CaptureKind::Gdigrab,
                                                             encoder: EncoderKind::Libx264, .. })));
    assert!(matches!(answer(&failed(&mut s, 2 * S, &["Conversion failed!"])),
                     Some((_, SessionEvent::Failed { why: FailWhy::Unknown, .. }))));
}

fn primary_identity() -> crate::record::capture::Identity {
    crate::record::capture::Identity {
        ids: (0x10de, 0x2208),
        inputs: vec![crate::record::capture::IdentityInput {
            ddagrab: "Parsed_ddagrab_0".into(), output: 0, opened: (2560, 1440), crop: "Parsed_crop_3".into(),
            texture: (2560, 1440),
        }],
    }
}

const PRIMARY_LINES: [&str; 3] = ["[AVHWDeviceContext @ 01] Using device 10de:2208 (NVIDIA GeForce RTX 3080 Ti).",
                                  "[Parsed_ddagrab_0 @ 02] Opened dxgi output 0 with dimensions 2560x1440",
                                  "[Parsed_crop_3 @ 03] w:2560 h:1440 sar:1/1 -> w:2560 h:1440 sar:1/1"];

#[test]
fn a_ddagrab_start_counts_only_once_its_lines_name_the_screen_asked_for() {
    let mut s = SessionState::new(Plan { capture: CaptureKind::Ddagrab, ..plan(&[]) });
    s.step(0, SessionInput::Launched { pumps: vec![], free: None });
    s.step(0, SessionInput::Spawned { pipes: vec![], expect: Some(primary_identity()) });
    for (i, line) in PRIMARY_LINES.iter().enumerate() {
        s.step(i as i64 * MS, SessionInput::Line((*line).into()));
    }
    let got = s.step(S, SessionInput::Progress { frame: 1, dup: 0, drop: 0 });
    assert!(matches!(events(&got).as_slice(), [SessionEvent::Started { capture: CaptureKind::Ddagrab, .. }]), "{got:?}");
}

#[test]
fn a_ddagrab_that_opened_another_screen_steps_to_gdigrab() {
    // the device fell back to another card silently: no device line
    for wrong in [&PRIMARY_LINES[1..], &[PRIMARY_LINES[0], "[Parsed_ddagrab_0 @ 02] Opened dxgi output 1 with dimensions 1080x1920",
                                         PRIMARY_LINES[2]][..]] {
        let mut s = SessionState::new(Plan { capture: CaptureKind::Ddagrab, ..plan(&[]) });
        s.step(0, SessionInput::Launched { pumps: vec![], free: None });
        s.step(0, SessionInput::Spawned { pipes: vec![], expect: Some(primary_identity()) });
        for line in wrong { s.step(MS, SessionInput::Line((*line).into())); }
        let got = s.step(S, SessionInput::Progress { frame: 1, dup: 0, drop: 0 });
        assert_eq!(got, [SessionAction::Kill]);
        // a later block before the kill's exit starts nothing
        assert!(s.step(S + MS, SessionInput::Progress { frame: 9, dup: 0, drop: 0 }).is_empty());
        let got = s.step(S + 2 * MS, SessionInput::Exited);
        assert_eq!(events(&got)[0], SessionEvent::Fallback { why: FallbackWhy::IdentityMismatch, capture: CaptureKind::Gdigrab,
                                                            encoder: EncoderKind::Libx264, go: None });
        assert!(matches!(got.last(), Some(SessionAction::Spawn { attempt: 2, capture: CaptureKind::Gdigrab, .. })));
        assert_eq!(fallback_words(FallbackWhy::IdentityMismatch, EncoderKind::Libx264), Some("Recording with the slower capture"));
        // gdigrab has no identity to check
        s.step(S, SessionInput::Spawned { pipes: vec![], expect: None });
        let got = s.step(2 * S, SessionInput::Progress { frame: 1, dup: 0, drop: 0 });
        assert!(matches!(events(&got).as_slice(), [SessionEvent::Started { capture: CaptureKind::Gdigrab, .. }]), "{got:?}");
    }
}

#[test]
fn a_start_with_no_first_line_or_no_first_frame_by_its_bound_is_a_capture_failure() {
    let mut s = launched(&[]);
    assert!(s.step(FIRST_LINE_NS - MS, SessionInput::Tick).is_empty(), "a slow first-run FFmpeg is waited for");
    assert_eq!(s.step(FIRST_LINE_NS + MS, SessionInput::Tick), [SessionAction::Kill]);
    let got = s.step(FIRST_LINE_NS + 2 * MS, SessionInput::Exited);
    assert!(matches!(answer(&got), Some((_, SessionEvent::Failed { why: FailWhy::Capture, .. }))));

    let mut s = launched(&[]);
    s.step(14 * S, SessionInput::Line("Input #0, gdigrab".into()));
    assert!(s.step(14 * S + FIRST_FRAME_NS - MS, SessionInput::Tick).is_empty());
    assert_eq!(s.step(14 * S + FIRST_FRAME_NS + MS, SessionInput::Tick), [SessionAction::Kill]);
}

#[test]
fn a_refused_pipe_gets_fresh_names_once_then_its_source_is_dropped_and_named() {
    let mut s = launched(&[Source::Mic, Source::PcSound]);
    let pipe = r"\\.\pipe\snapflare-rec-Mic: No such file or directory";
    let got = failed(&mut s, S, &[pipe]);
    assert!(events(&got).iter().all(|e| !matches!(e, SessionEvent::Fallback { .. })), "the same rung");
    assert!(matches!(got.last(), Some(SessionAction::Spawn { attempt: 2, pumps, .. }) if pumps.len() == 2));
    s.step(S, SessionInput::Spawned { pipes: vec![(Source::Mic, r"\\.\pipe\snapflare-rec-Mic".into()),
                                                  (Source::PcSound, r"\\.\pipe\snapflare-rec-Pc".into())],
                                      expect: None });
    let got = failed(&mut s, 2 * S, &[pipe]);
    assert!(matches!(got.last(), Some(SessionAction::Spawn { attempt: 3, pumps, .. }) if pumps == &[Source::PcSound]));
    let got = s.step(3 * S, SessionInput::Progress { frame: 1, dup: 0, drop: 0 });
    assert!(matches!(&events(&got)[0], SessionEvent::Started { sources, dropped, .. }
                     if sources == &[Source::Screen, Source::PcSound] && dropped == &[(Source::Mic, DropReason::PipeRefused)]));
}

#[test]
fn a_pump_of_another_build_asks_for_a_restart() {
    let mut s = SessionState::new(plan(&[Source::Mic]));
    let got = s.step(0, SessionInput::Launched { pumps: vec![(Source::Mic, Err(PumpFail::OtherBuild))], free: None });
    assert_eq!(answer(&got), Some((Keep::Drop, SessionEvent::Failed {
        why: FailWhy::RestartForUpdate, last_words: vec!["Restart Snapflare to finish the update".into()],
    })));
}

#[test]
fn ffmpeg_that_cannot_start_is_an_unknown_failure_with_its_reason() {
    let mut s = launched(&[]);
    let got = s.step(MS, SessionInput::SpawnFailed { why: "ffmpeg couldn't start: access denied".into() });
    assert_eq!(answer(&got), Some((Keep::Drop, SessionEvent::Failed {
        why: FailWhy::Unknown, last_words: vec![words_v::V_START_FAILED.into(), "ffmpeg couldn't start: access denied".into()],
    })));
}

#[test]
fn a_start_below_the_floor_is_refused_with_the_volumes_words() {
    let mut s = SessionState::new(plan(&[]));
    let got = s.step(0, SessionInput::Launched { pumps: vec![], free: Some(OTHER_FLOOR - 1) });
    assert_eq!(answer(&got), Some((Keep::Drop, SessionEvent::Failed {
        why: FailWhy::NoRoom { folder: PathBuf::from(r"D:\Clips"), needed: OTHER_FLOOR, free: OTHER_FLOOR - 1, held: vec![] },
        last_words: vec!["Not recording: D: is full".into()],
    })));
    let system = WorkVolume { folder: PathBuf::from(r"C:\Users\a\Videos"), drive: "C:".into(), system: true };
    let mut s = SessionState::new(Plan { volume: system, ..plan(&[]) });
    let got = s.step(0, SessionInput::Launched { pumps: vec![], free: Some(SYSTEM_FLOOR - 1) });
    assert!(matches!(answer(&got), Some((_, SessionEvent::Failed { last_words, .. }))
                     if last_words == ["Not recording: less than 2 GB free on C:"]));
    // 1 GB on a second disk records; an unreadable free space records too
    let mut s = SessionState::new(plan(&[]));
    assert!(answer(&s.step(0, SessionInput::Launched { pumps: vec![], free: Some(GB) })).is_none());
    let mut s = SessionState::new(plan(&[]));
    assert!(answer(&s.step(0, SessionInput::Launched { pumps: vec![], free: None })).is_none());
}

// ---- the microphone dropped ---------------------------------------------------------------------------------

#[test]
fn a_microphone_that_will_not_open_is_dropped_and_the_recording_goes_on() {
    let mut s = SessionState::new(plan(&[Source::Mic, Source::PcSound]));
    let got = s.step(0, SessionInput::Launched {
        pumps: vec![(Source::Mic, Err(PumpFail::Drop(DropReason::Blocked))), (Source::PcSound, Ok(()))], free: None,
    });
    assert!(matches!(got.last(), Some(SessionAction::Spawn { pumps, .. }) if pumps == &[Source::PcSound]));
    s.step(0, SessionInput::Spawned { pipes: vec![], expect: None });
    let got = s.step(S, SessionInput::Progress { frame: 1, dup: 0, drop: 0 });
    assert!(matches!(&events(&got)[0], SessionEvent::Started { sources, dropped, .. }
                     if sources == &[Source::Screen, Source::PcSound] && dropped == &[(Source::Mic, DropReason::Blocked)]));
    assert!(drop_words(Source::Mic, DropReason::Blocked).contains("Privacy & Security"));
    assert!(drop_words(Source::Mic, DropReason::Missing).contains("none was found"));
    assert_eq!(drop_words(Source::PcSound, DropReason::OpenFailed), "Recording without the PC sound: it couldn't be opened.");
    assert_eq!(drop_reason(PumpOpenWhy::Other), DropReason::OpenFailed);
}

// ---- the pumps' hang, death and respawn ----------------------------------------------------------------------

#[test]
fn a_pump_with_no_tick_for_three_seconds_is_killed_and_its_input_ended_at_once() {
    let mut s = recording(&[Source::Mic, Source::PcSound]);
    for t in 1..=4 {
        for (source, report) in tick(&[(Source::PcSound, t)]) { s.step(t as i64 * S, SessionInput::Pump { source, report }); }
        let got = s.step(t as i64 * S, SessionInput::Tick);
        if t < 4 { assert!(!got.iter().any(|a| matches!(a, SessionAction::KillPump(_))), "{t}: {got:?}"); continue; }
        // the mic's last tick was at its launch: 4 s ago
        let pos = got.iter().position(|a| *a == SessionAction::KillPump(Source::Mic)).expect("killed");
        assert_eq!(got[pos + 1], SessionAction::EndInput { source: Source::Mic, disconnect: true });
        assert_eq!(events(&got), [SessionEvent::SoundChanged { recorded: vec![Source::PcSound], silenced: None }]);
    }
    assert_eq!(s.live_pumps(), [Source::PcSound]);
}

#[test]
fn an_open_device_whose_beats_stop_is_hung_though_its_ticks_go_on_and_a_closed_one_is_not() {
    let mut s = recording(&[Source::Mic]);
    let mut killed_at = None;
    for t in 1..=5 {
        // ticks every second, the beat stuck at 7
        let got = s.step(t * S, SessionInput::Pump { source: Source::Mic, report: tick(&[(Source::Mic, 7)])[0].1.clone() });
        assert!(got.is_empty());
        if s.step(t * S, SessionInput::Tick).contains(&SessionAction::KillPump(Source::Mic)) { killed_at = Some(t); break; }
    }
    assert_eq!(killed_at, Some(5), "the first look past 3 s after the last advance (at 1 s)");

    // the device closed while idle: ticks alone are proof of life
    let mut s = recording(&[Source::Mic]);
    s.step(S, SessionInput::Pump { source: Source::Mic, report: PumpReport::DeviceClosed });
    for t in 2..=20 {
        s.step(t * S, SessionInput::Pump { source: Source::Mic, report: tick(&[(Source::Mic, 7)])[0].1.clone() });
        assert!(!s.step(t * S, SessionInput::Tick).contains(&SessionAction::KillPump(Source::Mic)), "{t}");
    }
    // and re-armed at its next open
    s.step(21 * S, SessionInput::Pump { source: Source::Mic, report: PumpReport::Opened {
        device_id: "m".into(), name: "Mic".into(), buffer_frames: 960 } });
    for t in 21..=24 { assert!(!s.step(t * S, SessionInput::Tick).contains(&SessionAction::KillPump(Source::Mic)), "{t}"); }
    s.step(24 * S + 500 * MS, SessionInput::Pump { source: Source::Mic, report: tick(&[(Source::Mic, 7)])[0].1.clone() });
    assert!(s.step(24 * S + 500 * MS, SessionInput::Tick).contains(&SessionAction::KillPump(Source::Mic)));
}

#[test]
fn a_sleep_between_two_wakes_is_never_read_as_a_hang() {
    let mut s = recording(&[Source::Mic]);
    s.step(2 * S, SessionInput::Tick);
    // the machine slept 60 s: the window restarts at the wake
    assert!(!s.step(62 * S, SessionInput::Tick).contains(&SessionAction::KillPump(Source::Mic)));
    s.step(63 * S, SessionInput::Pump { source: Source::Mic, report: tick(&[(Source::Mic, 9)])[0].1.clone() });
    for t in 63..=66 { assert!(!s.step(t * S, SessionInput::Tick).contains(&SessionAction::KillPump(Source::Mic)), "{t}"); }
    assert!(s.step(66 * S + MS, SessionInput::Tick).contains(&SessionAction::KillPump(Source::Mic)));
}

#[test]
fn a_dead_pump_is_started_again_at_the_next_part_and_its_second_death_drops_it() {
    let mut s = launched(&[Source::Mic]);
    // it exits before the first frame: the attempt goes on without it
    assert_eq!(s.step(MS, SessionInput::PumpGone { source: Source::Mic }),
               [SessionAction::EndInput { source: Source::Mic, disconnect: false }]);
    assert!(s.live_pumps().is_empty());
    // the attempt fails: the next one starts it again
    let got = failed(&mut s, S, &["Conversion failed!"]);
    assert!(matches!(answer(&got), Some((_, SessionEvent::Failed { .. }))), "gdigrab and the CPU are the last rung");

    let mut s = SessionState::new(Plan { capture: CaptureKind::Ddagrab, ..plan(&[Source::Mic]) });
    s.step(0, SessionInput::Launched { pumps: vec![(Source::Mic, Ok(()))], free: None });
    s.step(MS, SessionInput::PumpGone { source: Source::Mic });
    let got = failed(&mut s, S, &["[ddagrab] AcquireNextFrame failed"]);
    assert!(matches!(got.last(), Some(SessionAction::Spawn { attempt: 2, respawn, pumps, .. })
                     if respawn == &[Source::Mic] && pumps == &[Source::Mic]));
    // its respawn fails: that is its second death, and it is gone
    assert!(s.step(S, SessionInput::PumpFailed { source: Source::Mic, fail: PumpFail::Drop(DropReason::OpenFailed) }).is_empty());
    s.step(S, SessionInput::Spawned { pipes: vec![], expect: None });
    let got = s.step(2 * S, SessionInput::Progress { frame: 1, dup: 0, drop: 0 });
    assert!(matches!(&events(&got)[0], SessionEvent::Started { sources, dropped, .. }
                     if sources == &[Source::Screen] && dropped == &[(Source::Mic, DropReason::PumpFailed)]));
}

#[test]
fn a_pump_that_dies_twice_after_go_sends_its_change_then_its_drop() {
    let mut s = recording(&[Source::Mic, Source::PcSound]);
    let got = s.step(5 * S, SessionInput::PumpGone { source: Source::PcSound });
    assert_eq!(events(&got), [SessionEvent::SoundChanged { recorded: vec![Source::Mic], silenced: None }]);
    // a part's respawn (pause and resume's next part) runs as an attempt
    // does: the respawn's own failure is the second death
    let mut s2 = recording(&[Source::Mic]);
    s2.step(5 * S, SessionInput::Pump { source: Source::Mic, report: PumpReport::Fatal { why: "pump-open stuck".into() } });
    assert_eq!(s2.live_pumps(), Vec::<Source>::new());
    assert!(s2.step(5 * S + 500 * MS, SessionInput::Tick).iter().all(|a| !matches!(a, SessionAction::KillPump(_))));
    assert_eq!(s2.step(6 * S + MS, SessionInput::Tick), [SessionAction::KillPump(Source::Mic)], "1 s after Fatal");
    // its exit after the kill counts no second death
    assert!(s2.step(6 * S + 2 * MS, SessionInput::PumpGone { source: Source::Mic }).is_empty());
}

#[test]
fn fatal_ends_the_input_with_a_disconnect_and_a_second_death_is_a_source_dropped() {
    let mut s = recording(&[Source::Mic]);
    let got = s.step(5 * S, SessionInput::Pump { source: Source::Mic, report: PumpReport::Fatal { why: "x".into() } });
    assert_eq!(got[0], SessionAction::EndInput { source: Source::Mic, disconnect: true });
    // the pump is started again for the next part, which dies too
    let mut s = recording(&[Source::Mic]);
    s.pumps[0].deaths = 1;
    let got = s.step(5 * S, SessionInput::PumpGone { source: Source::Mic });
    assert_eq!(events(&got), [SessionEvent::SourceDropped { source: Source::Mic, why: DropReason::PumpFailed }]);
}

#[test]
fn a_lost_device_and_an_overflow_are_sound_changes() {
    let mut s = recording(&[Source::Mic, Source::PcSound]);
    let got = s.step(2 * S, SessionInput::Pump { source: Source::Mic, report: PumpReport::DeviceLost { part: 1, attempt: 1, at_ms: 900 } });
    assert_eq!(events(&got), [SessionEvent::SoundChanged { recorded: vec![Source::PcSound], silenced: None }]);
    let got = s.step(3 * S, SessionInput::Pump { source: Source::Mic, report: PumpReport::DeviceBack { part: 1, attempt: 1, at_ms: 1900 } });
    assert_eq!(events(&got), [SessionEvent::SoundChanged { recorded: vec![Source::Mic, Source::PcSound], silenced: None }]);
    let got = s.step(4 * S, SessionInput::Pump { source: Source::PcSound, report: PumpReport::Overflow { part: 1, attempt: 1, ms: 250 } });
    assert_eq!(events(&got), [SessionEvent::SoundChanged { recorded: vec![Source::Mic, Source::PcSound],
                                                          silenced: Some((Source::PcSound, Duration::from_millis(250))) }]);
}

#[test]
fn a_silent_head_before_the_start_is_named_in_started() {
    let mut s = launched(&[Source::Mic]);
    s.step(MS, SessionInput::Pump { source: Source::Mic, report: PumpReport::SilentHead { part: 1, attempt: 1, ms: 8000 } });
    let got = s.step(S, SessionInput::Progress { frame: 1, dup: 0, drop: 0 });
    assert!(matches!(&events(&got)[0], SessionEvent::Started { silent_head: Some(d), .. } if *d == Duration::from_secs(8)));
}

// ---- overload ------------------------------------------------------------------------------------------------

fn feed(s: &mut SessionState, from: i64, to: i64, per_s: u64) -> Vec<SessionEvent> {
    let mut seen = Vec::new();
    let mut t = from;
    while t <= to {
        let n = (t - from) as u64 * per_s / (250 * MS) as u64 / 4;
        seen.extend(events(&s.step(t, SessionInput::Progress { frame: 100, dup: n, drop: 0 })));
        t += 250 * MS;
    }
    seen
}

#[test]
fn a_steady_recording_is_never_overloaded() {
    let mut s = recording(&[]);
    assert!(feed(&mut s, S, 60 * S, 1).is_empty(), "1 repeat a second is within 15 %");
}

#[test]
fn rising_repeats_or_drops_send_one_overloaded_notice() {
    let mut s = recording(&[]);
    // 30 fps: 15 % of 150 frames is 22 in five seconds
    let seen = feed(&mut s, 5 * S, 30 * S, 10);
    assert_eq!(seen, [SessionEvent::Overloaded { monitor: None }], "one per recording");
    let mut s = recording(&[]);
    let mut seen = Vec::new();
    for (i, t) in (5..20).enumerate() {
        seen.extend(events(&s.step(t * S, SessionInput::Progress { frame: 100, dup: 0, drop: i as u64 * 10 })));
    }
    assert_eq!(seen.len(), 1);
}

#[test]
fn the_first_three_seconds_of_a_part_are_not_counted() {
    let mut s = recording(&[]);
    // a burst of 100 repeats inside the first 3 s, flat after
    assert!(events(&s.step(2 * S, SessionInput::Progress { frame: 30, dup: 100, drop: 0 })).is_empty());
    for t in 4..20 {
        assert!(events(&s.step(t * S, SessionInput::Progress { frame: 30, dup: 100, drop: 0 })).is_empty(), "{t}");
    }
}

// ---- the disk ------------------------------------------------------------------------------------------------

#[test]
fn the_disk_is_read_every_two_seconds_while_recording() {
    let mut s = recording(&[]);
    assert_eq!(s.step(2 * S, SessionInput::Tick), [SessionAction::ReadDisk]);
    assert!(s.step(3 * S, SessionInput::Tick).is_empty());
    assert_eq!(s.step(4 * S, SessionInput::Tick), [SessionAction::ReadDisk]);
}

#[test]
fn a_filling_disk_warns_once_then_stops_cleanly_at_the_floor() {
    let mut s = recording(&[]);
    // 10 MB a second: 600 MB the next minute
    let mb = 1u64 << 20;
    let mut seen = Vec::new();
    let mut stopped = None;
    for t in 2..600 {
        let written = (t as u64 - 1) * 10 * mb;
        let free = 4 * GB - written;
        let got = s.step(t * S, SessionInput::Disk { free: Some(free), written });
        seen.extend(events(&got));
        if got.contains(&SessionAction::AskToFinish) { stopped = Some((t, free)); break; }
    }
    assert!(matches!(seen.as_slice(), [SessionEvent::DiskLow { .. }]), "{seen:?}");
    let SessionEvent::DiskLow { free, needed, .. } = seen[0] else { unreachable!() };
    assert!(free < needed && needed > OTHER_FLOOR + GB, "{free} {needed}");
    let (_, free) = stopped.expect("stopped at the floor");
    assert!(free <= OTHER_FLOOR);
    let got = s.step(300 * S, SessionInput::Exited);
    assert!(matches!(answer(&got), Some((Keep::Finish, SessionEvent::Ended { why: EndWhy::DiskStop, .. }))));
}

#[test]
fn an_unreadable_free_space_changes_nothing() {
    let mut s = recording(&[]);
    assert!(s.step(2 * S, SessionInput::Disk { free: None, written: 1 << 40 }).is_empty());
}

// ---- the countdown -------------------------------------------------------------------------------------------

fn counted(secs: u64) -> Plan { Plan { countdown: Some(Duration::from_secs(secs)), ..plan(&[]) } }

/// The go `Spawn` asks for, if the actions hold one.
fn go_of(got: &[SessionAction]) -> Option<Option<Duration>> {
    got.iter().find_map(|a| match a { SessionAction::Spawn { go, .. } => Some(*go), _ => None })
}

/// A 3 s count launched at 100 ms, its frames flowing from 400 ms.
fn counting() -> SessionState {
    let mut s = SessionState::new(counted(3));
    let got = s.step(100 * MS, SessionInput::Launched { pumps: vec![], free: Some(100 * GB) });
    assert_eq!(go_of(&got), Some(Some(Duration::from_secs(3))), "the forced key at the whole count");
    s.step(100 * MS, SessionInput::Spawned { pipes: vec![], expect: None });
    let got = s.step(400 * MS, SessionInput::Progress { frame: 1, dup: 0, drop: 0 });
    assert_eq!(events(&got), [SessionEvent::Phase { phase: StartPhase::Counting, entry: Some(ENTRY) }]);
    assert!(!s.has_started());
    s
}

fn started_go(got: &[SessionAction]) -> Option<(Option<Duration>, Option<Duration>)> {
    events(got).into_iter().find_map(|e| match e { SessionEvent::Started { go, late_by, .. } => Some((go, late_by)), _ => None })
}

#[test]
fn a_counted_recording_records_from_the_press_and_starts_at_its_go() {
    let mut s = counting();
    assert!(events(&s.step(S, SessionInput::Tick)).is_empty());
    assert!(events(&s.step(3 * S, SessionInput::Progress { frame: 78, dup: 0, drop: 0 })).is_empty(), "go is 3.1 s");
    let got = s.step(3 * S + 100 * MS, SessionInput::Tick);
    assert_eq!(started_go(&got), Some((Some(Duration::from_secs(3)), None)));
    assert!(s.has_started() && s.recorded_parts() == 1);
    // with no count the first frame starts it, and no go is asked for
    let mut s = SessionState::new(Plan { countdown: Some(Duration::ZERO), ..plan(&[]) });
    assert_eq!(go_of(&s.step(0, SessionInput::Launched { pumps: vec![], free: Some(100 * GB) })), Some(None));
    s.step(0, SessionInput::Spawned { pipes: vec![], expect: None });
    assert_eq!(started_go(&s.step(300 * MS, SessionInput::Progress { frame: 1, dup: 0, drop: 0 })), Some((None, None)));
}

#[test]
fn every_end_before_go_cancels_and_keeps_nothing() {
    for (cmd, reason) in [(SessionCmd::Stop, CancelReason::BeforeGo), (SessionCmd::Cancel, CancelReason::Asked),
                          (SessionCmd::Quit, CancelReason::QuitBeforeGo), (SessionCmd::QuitNow, CancelReason::QuitBeforeGo),
                          (SessionCmd::SessionEnd, CancelReason::QuitBeforeGo)] {
        let mut s = counting();
        let got = s.step(2 * S, SessionInput::Cmd(cmd));
        assert_eq!(got, [SessionAction::Kill,
                         SessionAction::End { keep: Keep::Drop, answer: SessionEvent::Cancelled { reason } }], "{cmd:?}");
        // and from a pause before go
        let mut s = counting();
        s.step(2 * S, SessionInput::Cmd(SessionCmd::Lock { locked: true }));
        s.step(2 * S, SessionInput::Exited);
        let got = s.step(3 * S, SessionInput::Cmd(cmd));
        assert_eq!(got, [SessionAction::End { keep: Keep::Drop, answer: SessionEvent::Cancelled { reason } }], "{cmd:?}");
    }
    // FFmpeg dying on its own before go fails the start, keeping nothing
    let mut s = SessionState::new(Plan { capture: CaptureKind::Gdigrab, ..counted(3) });
    s.step(0, SessionInput::Launched { pumps: vec![], free: Some(100 * GB) });
    s.step(0, SessionInput::Spawned { pipes: vec![], expect: None });
    s.step(300 * MS, SessionInput::Progress { frame: 1, dup: 0, drop: 0 });
    s.step(S, SessionInput::Line("[gdigrab @ 01] Invalid argument".into()));
    let got = s.step(S, SessionInput::Exited);
    assert!(matches!(answer(&got), Some((Keep::Drop, SessionEvent::Failed { why: FailWhy::Capture, .. }))), "{got:?}");
}

#[test]
fn a_lock_during_the_count_pauses_before_go_and_the_next_part_counts_again() {
    let mut s = counting();
    assert_eq!(s.step(2 * S + 900 * MS, SessionInput::Cmd(SessionCmd::Lock { locked: true })), [SessionAction::Kill]);
    // told at once, so the loop's start check lets the pause be
    assert_eq!(events(&s.step(2 * S + 900 * MS, SessionInput::Exited)), [paused(PauseReason::Locked, 1)]);
    assert!(s.is_paused() && !s.has_started());
    assert!(spawned(&s.step(10 * S, SessionInput::Tick)).is_none(), "locked");
    s.step(60 * S, SessionInput::Cmd(SessionCmd::Lock { locked: false }));
    let got = s.step(60 * S + 100 * MS, SessionInput::Tick);
    assert_eq!(spawned(&got), Some((1, 2)), "the same part, tried again");
    assert_eq!(go_of(&got), Some(Some(Duration::from_secs(3))), "the whole count again");
    assert_eq!(events(&got), [SessionEvent::Phase { phase: StartPhase::Spawned { attempt: 1 }, entry: Some(ENTRY) }]);
    s.step(60 * S + 100 * MS, SessionInput::Spawned { pipes: vec![], expect: None });
    assert_eq!(events(&s.step(60 * S + 300 * MS, SessionInput::Progress { frame: 1, dup: 0, drop: 0 })),
               [SessionEvent::Phase { phase: StartPhase::Counting, entry: Some(ENTRY) }]);
    assert!(started_go(&s.step(63 * S, SessionInput::Tick)).is_none());
    assert_eq!(started_go(&s.step(63 * S + 100 * MS, SessionInput::Tick)), Some((Some(Duration::from_secs(3)), None)));
    assert_eq!(s.recorded_parts(), 1, "the part before go was no part");
}

#[test]
fn a_screen_lost_during_the_count_tries_again_and_a_screen_away_ten_minutes_keeps_nothing() {
    let mut s = counting();
    assert!(events(&lost(&mut s, 1500 * MS)).is_empty(), "a source loss is told only after a second");
    assert!(s.is_paused());
    let got = s.step(1600 * MS, SessionInput::Tick);
    assert_eq!((spawned(&got), go_of(&got)), (Some((1, 2)), Some(Some(Duration::from_secs(3)))));
    // it never comes back
    let mut s = counting();
    lost(&mut s, 1500 * MS);
    let mut end = None;
    for t in (1_550..700_000).step_by(50) {
        let now = i64::from(t) * MS;
        let got = s.step(now, SessionInput::Tick);
        if spawned(&got).is_some() { refused(&mut s, now + MS); }
        if let Some(a) = answer(&got) { end = Some((t, a)); break; }
    }
    let (t, (keep, answer)) = end.expect("it ends");
    assert!((600_000..601_600).contains(&t), "{t}");
    assert_eq!((keep, answer), (Keep::Drop, SessionEvent::Cancelled { reason: CancelReason::BeforeGo }));
}

#[test]
fn a_fallback_during_the_count_moves_go_to_what_is_left_of_it_and_a_late_start_says_so() {
    let mut s = SessionState::new(Plan { encoder: EncoderKind::H264Mf, steps: vec![EncoderKind::Libx264], ..counted(3) });
    s.step(0, SessionInput::Launched { pumps: vec![], free: Some(100 * GB) });
    s.step(0, SessionInput::Spawned { pipes: vec![], expect: None });
    // frames for a while, then the encoder dies at 1 s: 2 s of the count left
    s.step(300 * MS, SessionInput::Progress { frame: 1, dup: 0, drop: 0 });
    s.step(S, SessionInput::Line("[h264_mf @ 01] Error while opening encoder".into()));
    let got = s.step(S, SessionInput::Exited);
    assert!(events(&got).contains(&SessionEvent::Fallback { why: FallbackWhy::Encoder, capture: CaptureKind::Gdigrab,
                                                           encoder: EncoderKind::Libx264, go: Some(Duration::from_secs(2)) }));
    assert_eq!(go_of(&got), Some(Some(Duration::from_secs(2))));
    s.step(S, SessionInput::Spawned { pipes: vec![], expect: None });
    s.step(S + 200 * MS, SessionInput::Progress { frame: 1, dup: 0, drop: 0 });
    assert_eq!(started_go(&s.step(3 * S, SessionInput::Tick)), Some((Some(Duration::from_secs(2)), None)), "on time");

    // an attempt that never got a frame until 2.9 s: at least 1.5 s for the next
    let mut s = SessionState::new(Plan { encoder: EncoderKind::H264Mf, steps: vec![EncoderKind::Libx264], ..counted(3) });
    s.step(0, SessionInput::Launched { pumps: vec![], free: Some(100 * GB) });
    s.step(0, SessionInput::Spawned { pipes: vec![], expect: None });
    s.step(2900 * MS, SessionInput::Line("[h264_mf @ 01] Error while opening encoder".into()));
    let got = s.step(2900 * MS, SessionInput::Exited);
    assert_eq!(go_of(&got), Some(Some(Duration::from_millis(1500))));
    s.step(2900 * MS, SessionInput::Spawned { pipes: vec![], expect: None });
    s.step(3200 * MS, SessionInput::Progress { frame: 1, dup: 0, drop: 0 });
    assert_eq!(started_go(&s.step(4400 * MS, SessionInput::Tick)),
               Some((Some(Duration::from_millis(1500)), Some(Duration::from_millis(1400)))), "1.4 s after the count's end");
}

#[test]
fn a_start_with_no_count_is_late_when_its_first_frame_comes_over_a_second_after_the_press() {
    for (first, late) in [(900 * MS, None), (S, None), (2500 * MS, Some(Duration::from_millis(2500)))] {
        let mut s = SessionState::new(Plan { asked_at: 0, ..plan(&[]) });
        s.step(0, SessionInput::Launched { pumps: vec![], free: Some(100 * GB) });
        s.step(0, SessionInput::Spawned { pipes: vec![], expect: None });
        assert_eq!(started_go(&s.step(first, SessionInput::Progress { frame: 1, dup: 0, drop: 0 })), Some((None, late)));
    }
}

#[test]
fn a_go_on_the_grid_names_the_same_frame_in_whole_microseconds() {
    use crate::record::timeline::go_frame;
    assert_eq!(go_on_grid(Duration::from_secs(3), 30), Duration::from_secs(3));
    let g = go_on_grid(Duration::from_micros(3_008_300), 60);
    assert_eq!(g, Duration::from_nanos(3_016_666_666));
    for fps in [10, 15, 30, 60] {
        for ns in (1_500_000_000u64..1_600_000_000).step_by(1_234_567) {
            let g = go_on_grid(Duration::from_nanos(ns), fps);
            let micros = Duration::from_micros(u64::try_from(g.as_micros()).unwrap());
            assert_eq!(go_frame(micros, fps), go_frame(Duration::from_nanos(ns), fps), "{ns} at {fps}");
        }
    }
}
