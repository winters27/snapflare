#!/usr/bin/env python3
"""V-crash-model.py: the canonical step machine of a Snapflare recording's close and recovery (slice V, v25).

v25 (the strip fold, PLAN 3.9 X11l, decision 109; Brandon 2026-11-26 "Strip them", STRIP-DECISIONS.md S1 and S2,
under his real-world risk rule): S1, the destination claim is gone, on every kind: no claim steps, no beat, no
claim_own or claim_watch, no ListedClaim, no Claimed or AnotherCopy park, no Save anyway, no dup-create mode, and the
claim's fixes (CLAIM, CLAIM_RESUME, CLAIM_REREAD, CLAIM_STALE, CLAIM_SETTLE, BEAT_FLUSH, CLAIM_DEL_OWN, BEAT_OWN_FIRST,
CLAIM_KEEP, CLAIM_LIST, CLAIM_PASS, GONE_LISTED, OWN_BEAT_LIST, LOST_HANDLE_JUDGE) and checks (P22, P26, P28, P31) are
RETIRED. Two copies of one recording placing at once fall back to the ordinary placement rules: the target's exclusive
create, the no-replace rename onto the final, Taken and the judge (Same adopts, Different takes the next free name).
The clone shapes stay; P11 now allows a part placed twice when the two files are two copies' placements (a duplicate at
the next free name: "name (2)"), so a clone shape fails only on a loss, a wrong delete or a missed placement; a part one
machine placed twice still fails. S1f (a beat's failed reply) is removed with the beat; S53, S53c and S53s keep their
dying and sleeping clones without Save anyway. A CreateCopy resume rewrites a final ours by same_file from the start
through its checked handle on every kind (the rule that stood off the claim). S2, Put it back always places the held
copy at the next free name and touches nothing at the final's name: Replace::OwnTorn and its five fixes (OWN_TORN_KIND,
_ID, _CTIME, _TIME, _CONTENT) are RETIRED and the Replace::OwnTorn.id identity use is gone; the Put it back shapes stay
(S39, S39f, S39e, S39t, S39k, S41p, S41u, S41c), each now proving that nothing at the final's name is touched. A
copy that stopped for good mid-placement (S24x, S47x, S53c: a dying VM clone) leaves its own files, named by its own
journal: P2, P25 and P3 skip them, as P4 and P13 did. On a clone shape a copy of the recording either copy left on the
destination beside the placed one is that duplicate too (P2, P25, P3 and P6 skip it; S49 at sample 4: a server cut
put the clone's set-aside final back torn), and the redo after our adopt of a final the other copy then replaced may
scan once more (P7; S49d at sample 4). STEPS is CONTRACT.md's v25 RUN_ORDER (96 names); 124 shapes (111
on Windows), 91 fixes.

v24 (round 23, Windows first; ROUND23-DECISIONS K3, K4): K3: a failed beat write stops the call, as PLAN says
(PlaceAnswer::Stopped with StopWhy::ClaimIo): the beat meets a lost handle as Run.advance does (claim_own dropped,
LostHandle raised, the job parked FolderMissing uncounted), where v19 to v23 wrote nothing and went on; the Windows
digest table is regenerated (70 of its 1,523 pairs change, all server, server-inode and server-live), and
OWN_BEAT_LIST is a named second guard (its only case, S4 server-live [18, 0], came from the silent beat). K4: a
`[<kind>, release]` line starts at ReleaseReadBack (v23's "or is DropHeldRecord alone" dropped). 125 shapes (112 on
Windows), 110 fixes (unchanged).

v23 (round 22, Windows first; ROUND22-DECISIONS J2 to J7, J9): J2: the scheduled record pass is the fix CLAIM_PASS (one
pass per volume at the latest due time of its waiting claims; it queues again only for a claim it read whose beat
changed; a pass that could not read queues nothing; removed: the claim waits for the next start). J3: the CreateCopy
half of TARGET_REREAD and the second RecordTargetId are retired on Windows (under the claim a CreateCopy final is never
continued, Z63; OTHER_POINTS lost its RecordTargetId row); TARGET_REREAD is the Rename half, and the second guards are
measured in pairs (PAIRS). J4: release lines are `[<kind>, release]`, a person's Delete copy line `[<kind>, person]`
(exempt); MUST_PRECEDE means the step right before, gains DeleteHeld after ReleaseReadBack on release lines of every
kind, takes its leftover exception from the latest RecordPlaced with no RecordNamed after it, and `--orders` exits 1 on
any `MustPrecede:` line. J5: ReplaceConfirmed.identity and StagedState.old_aside are `unchanged` uses; a tokened name
is deleted by name whatever its identity reads (LIST_PLACED's entry included, its same_file call gone); `Use:` lines
come from the ident_cmp call sites read from the source by AST. J6: Replace::OwnTorn's halves are five fixes
(OWN_TORN_KIND, _ID, _CTIME, _TIME, _CONTENT; the content half: not longer than the held copy, each block it has ours
or zeros), with a shape for each (S41p clicks Put it back on S41r's FAT slot behind Samba; S41u an Unlisted index that
is not a real id; S41c an Unlisted volume with no creation time; S39k the person's edit that keeps the modified time).
J7: S41f (S41r's slot file with its own later modified time) is in the Windows profile, and EQUAL_ONLY's removed form is
v21's rule (the same file by id and creation time, and a strictly later modified time). J9: a Held record whose held
file is gone still reads its final back (equal: dropped; else told with no copy). Two model finds: a claim release
that reads our claim gone lists it anyway (GONE_LISTED: Gone is maybe gone; S24L server [24, 16], once J2's requeue let
the clone's third pass delete our crashed run's claim and a server cut undid that delete), and our nonce with a beat
claim_own does not hold is listed, never NotOurs (OWN_BEAT_LIST: S4 server-live [18, 0], a Z58 resume whose own beat
met a live server cut's lost handle). 125 shapes (112 on Windows), 110 fixes.

v22 (round 21, Windows first; ROUND21-DECISIONS H1 to H3, H6, H8): the held copy is released only on an equal
read-back (EQUAL_ONLY, CONTRACT.md's HeldRecord final form; H2): there is no no-byte branch, held_same_file is gone,
and HELD_LATER, SAME_ID and RELEASE_ID are withdrawn by EQUAL_ONLY (WIN_RETIRED), so EQUAL_ONLY's removal alone shows
the rollback's P30. H1: Put it back never deletes the person's file: Replace::OwnTorn only on Local or Unlisted, with a
real file id and a creation time on both sides, same_file, and the final's modified time not later than placed_mtime
(OWN_TORN; removed: W111's same_file alone); every other case places the held copy at the next free name; the v21
`maker` oracle is dropped, and S39e and S39t click Put it back (P8, P19 guard it). H6: a Held record whose held file is
gone is dropped with no read-back and no notice, and the hold's resume with neither the local nor the held file
rewrites its record `copy: false` (HELD_NO_COPY; P32 a held notice that says a copy was kept with none); held/ is
synced after DropHeldRecord and after drop_held (the model's record drop is durable at once); S41r's "replaced"
adversary acts only while the record's held file exists. H3: the extra record pass in the run is the scheduled
PartSweep pass at the claim's first sighting plus CLAIM_STALE. H8: target_id re-read after SyncTarget is journaled
with RecordRenaming and the `renaming` resume compares it by same_file; a CreateCopy final's identity is journaled again
after its first CopyData (TARGET_REREAD; the cost case is now modelled: S23w and S35w, a Samba share whose creation time
moves at the first write); on Network same_file needs a creation time on both sides (NET_CREATED; S35v, a vfat stick
behind Samba that reuses a freed index; same_file takes the destination kind, CONTRACT.md's `on`); DELETE_SETTLE covers
only names in StateDir.deleted (this run's deletes within DELETE_RECENT), and a restart ends every pending answer; claim_own is dropped at a lost handle (StateDir's comment names it);
`--orders` also traces each held shape's restart-mode clean run (the release as its own line), labels each sequence
with its destination kind, checks MUST_PRECEDE (WritePlaceRecord right before each listed delete on Network, Virtual
and Unlisted), and prints `Use:` lines from the tagged comparison call sites (IDENTITY_CALLS) beside IDENTITY_USES.

v21 (round 20, Windows first; ROUND20-DECISIONS F1 to F4, F8): (v22: the no-byte branch below is withdrawn by
EQUAL_ONLY, H2; the held copy goes only on an equal read-back) the held release followed CONTRACT v21's rule (F1):
released with no byte check only as the person's edit, held_same_file (the file id and the creation time on
both sides and equal: SAME_ID and FULL_IDENT's halves) and a modified time strictly later than placed_mtime
(HELD_LATER); every other case by its bytes. Its adversaries: a power cut rolls a held final back (length less one,
the modified time back to the create's, the id and creation time kept), every held shape; S39f's cut frees our undone
target's id and another computer's file at the final name takes it; S39t, a new file at a name takes the leaver's
creation time (NTFS tunnelling); S41r, a FAT stick behind Samba, another computer's file in our held final's freed
slot with its id and times; S39e, the person's own edit (the no-byte branch reached); P30 fails a release that deletes
a verified recording's only copy. HELD_FORGE (a diagnostic, never the profile) gives S41r's slot file its own later
modified time: no identity rule tells that from the person's edit. F2: FileIdentity's two predicates, same_file and
unchanged (IDENTITY_USES), with SAME_FILE (removed: E1's every-field form everywhere); Placed.id re-read after
SyncTarget (`ident_now`), LIST_PLACED's entry and the W78 judge by same_file; target_id with the creation time too
(TARGET_CREATED, this fold's find: by the file id alone, F2's same_file_by_id, S39f replaced another computer's file,
P8). F3: FAT32 and exFAT answer the Ex disposition with 87 and DeleteChecked falls back to class 4 (DISP_FALLBACK);
DELETE_SETTLE's bounded backoff over a create or rename onto a name we just deleted or renamed away (Samba over a LAN,
FAT's pending delete: two answers each), replacing CREATE_RETRY (retired); P29 judges the outcome (a needless next
name, the base name free at the end). F4: claim_own lives as long as the claim (CLAIM_KEEP: no drop at a person
park) and keeps every beat from the last one read back; a release with our nonce and no claim_own entry lists a
ListedClaim and goes on, and RepeatDeletes deletes it once claim_watch saw its beat unchanged for CLAIM_STALE across
passes (CLAIM_LIST; a second pass in the run); the person's Try again, Discard and Save to another folder on a
NotConfirmed park in the same run (S45t, S45d, S45s) and Discard a week later (S45w); P31 fails a claim of ours left
on a reachable destination once no live entry names it. F8: `--orders` prints every distinct clean sequence of one
placement, every PlaceStep from RecordClaiming to RepeatDeletes, classified by the capability journaled at
RecordRenaming, then `Shape: Record: field, ...` from the keys the clean runs wrote (CONTRACT_SHAPES' values are
those keys, or (None, a reason)); OTHER_POINTS and RESTART_POINTS mirror CONTRACT.md's tables. Two model finds: a
replacing placement after a same-run read-back failure skipped its own post-place sync (keyed by the name alone), and a
loser that adopted the holder's final never released its own empty claim (P31, S49d).

v20 (round 19, Windows first; ROUND19-DECISIONS E1 to E10): on Windows SHARE_CLAIM is retired (WIN_RETIRED, E6: 0 of
65,154 without it) and ClaimShared is WIN_UNREACHED (CONTRACT.md's NOT_ON_WINDOWS); N10w is frozen (not a Windows
shape); a Windows run whose trace takes a WIN_UNREACHED step fails (P27). E1's identity: a listed final and a held
final carry (length, modified time, creation time where the volume gives one, the file id where it gives one), and
every comparison compares each field present on both sides (FULL_IDENT; removed: the id alone, CONTRACT v19's form); a
listed final whose id the volume never gave is left alone and counts as gone; the adversary "the volume hands a freed
id to the next create" runs on S53c (now a Samba share over ext4: inode ids, stable, reused) and S39f. E2: no settle
read on Virtual (one client, Z64). E3: a claim is deleted (DeleteClaim, RepeatDeletes) only while its body shows our
nonce and a beat in this life's claim_own, or after a restart once that beat stayed unchanged for CLAIM_STALE
(CLAIM_DEL_OWN). E10: a beat is recorded in claim_own before its write (BEAT_OWN_FIRST; a fail point inside the beat,
S1f: the write lands, the reply fails; P28 an AnotherCopy told for a beat this life wrote); DeleteChecked answers busy
(32 on its DELETE open) and the caller parks PlacementBusy uncounted, never the next name with a stray placeholder
(CHECKED_BUSY, N13); W83's Windows shape is N7w (an InPlace part gone between the hold's close and KeepMove's DELETE
open). The coordinator's Samba probe (SPIKE-r19-samba.md, Verified 2026-11-25): a CREATE_NEW right after our own
delete of that name answers 80 now and then on Samba; the model's S53c answers so once per name, and one retry
(CREATE_RETRY) clears it (P29: a create counted a name taken that no file held). CONTRACT_SHAPES exports the record
fields per journal and place record; `--orders` prints each capability form's observed step sequence from clean runs.

v19 (round 18, Windows first; ROUND18-DECISIONS D1 to D20): `--os windows` is the Windows build's profile (D8): a
final-name delete is DeleteChecked, the checked handle delete in one step (no del name, CheckDel, UnlinkDel or
sweep), no LinkUnlink, no link-only volume, no Direct entry, no Linux-only shape, Rename Unsupported falls to
CreateCopy, a CreateCopy's target goes by DeleteTarget; its steps never reached are WIN_UNREACHED (CONTRACT.md's
NOT_ON_WINDOWS); `--os all` is the v18 profile the frozen Linux and macOS slice keeps, with the OS-neutral v19 rules
(DeleteChecked, WINDOWS_ONLY, unreached there). STEPS equals CONTRACT.md's RUN_ORDER (107 names). New crash points:
RecordPlaced reads the place's answer at its write (a server cut between the rename's answer and RecordPlaced; RP_FIX),
and the claim's create is CreateClaim, WriteClaimBody, FlushClaim and SettleClaim. New adversaries: two winners of
a non-atomic claim create (the `dup-create` mode); on a Windows share a claim body this client wrote and has not
flushed is invisible to the other client (its write cache, MS-SMB2 3.3.1.4); a server cut, or a VM's long sleep,
ends every handle of the live client, whose next share step fails into FolderMissing uncounted (V round 18 Minor 5,
D5); a dead client's durable handle answering 32 for a few pushes (S54). New fixes: CLAIM_SETTLE (D6's settle read),
BEAT_FLUSH (every beat flushed, the coordinator's correction (a)), DEL_IDENTITY and RELEASE_ID (D7), LOST_HANDLE_JUDGE
(V round 18 Minor 8). D4's one rule for an empty body (foreign until unchanged for CLAIM_STALE, then a copy that
journaled `claiming` for it deletes it). STEPS is the run order (D16: DeleteOld after RecordPlaced). On Windows
BUSY_CLAIM is retired (WIN_RETIRED), six fixes do not apply (WIN_NA) and NONCE is KEPT. New shapes S53c,
S53s, S39f, S35u, N10w, S54, S24L. New checks: P24 (liveness: no machine-side park left at the end with its cause
gone; a protocol dead end), P25 (P2 once every entry closed: a leftover no record names), P26 (AnotherCopy told
while the holder still beats). The committed fixture is the digest table (`--digests FILE`: one SHA-256 per
(shape, mode)), its CI form a fixed sample (`--sample K`); the full fixture and run stay local.

v18 (PLAN 3.9 X11e, decision 102; Brandon: Keep until restart on Unlisted; V round 17; MV and M round 17's V side):
STEPS holds CONTRACT.md's PlaceStep names in its order (contract-check.py --only steps). On a Network or Virtual
destination one destination claim per placement comes before any form (RecordClaiming, CreateClaim, RecordClaimed;
CLAIM): `<final>.<item>.claim` here, its body the nonce, the holder's run and machine and a beat it rewrites while its
call runs; a create this life asked for that answers "exists" is a loss, parked Claimed (ParkClaimed) and retried at
three beats, each retry trying the create and judging the holder's final (a loser's adopt reads back and never
claims); a resume finding its own nonce waits CLAIM_STALE for a beat it did not write, writes and flushes its own,
reads it back (CLAIM_RESUME); the holder reads the claim again before CreateTarget, PlaceTarget, SetAsideOld and
DeleteOld (CLAIM_REREAD); an unchanged beat parks AnotherCopy with the host (CLAIM_STALE); Save anyway (DeleteStaleClaim,
RecordSaveAnyway); DeleteClaim after RecordVerified and when a piece closes. Time is the other machine's steps: a wait
lets it run now (`others`). TAKEN_WAIT, other_target and the creation-time tie-break are RETIRED. On Unlisted and after
an unproven read-back (S41) the local file is held (HOLD): RecordHolding, WriteHeldRecord, HoldLocal, SyncHeld, then
RecordVerified (HOLD_FIRST) and MarkHeld; the held-release pass at each start reads the final back on a later boot only
(RELEASE_BOOT: ReleaseReadBack, DeleteHeld, DropHeldRecord or MarkTold); the person's Put it back and Delete copy act
on a told copy. RecordPlaced takes the final from the place's result (RP_FIX); the read-back judges what its own open
sees (READBACK_ID); SyncLinked between link and unlink (SYNC_LINKED); a second link or LinkUnlink's target is a
listed leftover (LINK_LEFTOVER); before `verified` a gone or changed final parks ChangedBeforeCheck (CHANGED_PARK); a
read error is no answer (READ_ERR); RecordReadBackFailed and the person's Try again (RecordTryAgain); a raw end names
the placed path (KEEP_PLACED_NAME); an adopt across forms needs the sound too (RAW_ADOPT_SOUND, ParkSoundDiffers: each
part's sound is an origin `a<k>`); a whole copy-back with its part back is deleted (COPYBACK_WHOLE); on Unlisted the
PlaceRecord lists the target renamed onto the final (LIST_PLACED). Modes: `server-live` (the last crash point of a plan
cuts the Network server while our run goes on) and `restart` (each crash point is a clean restart on a later boot,
on the held shapes). New checks: P21's Unlisted clause, P22 (no entry left parked Claimed), P23 (a failed read-back
only after a read that finished unequal), P12 on the unfinished-copy words for a whole rec-work copy. drive_lost
excuses Virtual only.

v17 (PLAN 3.9 X11d, decision 101; Brandon 2026-11-23 "no backups"; V round 16; MV round 16): backups are gone. On
a Network, Virtual or Unlisted destination, after `placed` and its post-place sync, the final is read back by a
fresh (on Windows uncached) open and its length and SHA-256 compared with `placed`'s (ReadBack); equal journals
`verified` (RecordVerified) before any local file is deleted (DeleteSource, then V's write (2) for the piece's parts);
not equal places once more from a fresh nonce, and a second failure parks NotConfirmed with the local copy kept
(ParkNotConfirmed). After `verified` the final is the person's: nothing of ours touches it (the person's move, delete
and edit stay adversaries, S26 to S28). The names a placement deleted on such a destination live in a PlaceRecord
(WritePlaceRecord), repeated by name at each start until a pass a commit wait later finds them all gone
(RepeatDeletes; PLACE_RECORD). Gone with backups: KeepBackup, WriteBackupRecord, CheckBackup, NoticeBackup,
RecordBackupChecked, DeleteBackup, DropBackupRecord, BACKUP, NO_WRITEBACK, CHECK_FIRST, TOLD_KEEP, S29, S36, P18.
V round 16: another copy's nonce target never takes a stem (STEM_PLACE_FREE) and carries its entry id
(`<own>-<item>-<nonce>`); a taken final of our length but other bytes, or another copy's target of this entry, waits
at most three times (TAKEN_WAIT); a raw end adopts another copy's finished file (RAW_ADOPT) and a finish adopts
another copy's raw parts by ending the piece raw too (FORM_ADOPT), so P11 has no exemption at all; the VM clone runs
at 1:1, 1:2 and 2:1 speeds and dies mid-run (S24, S24h, S24d, S24x); a FAT placeholder's nonce bytes are unsynced
until SyncPlaceholder and a cut tears them, and the journaled nonce stays the identity (FAT_NONCE_SYNC); the copy-back
is split as built (RecordCopyBackName, CopyBack twice, SyncCopyBack, PlaceCopyBack, RecordCopyBack; COPYBACK_NAME)
and an InPlace part a sync client deleted is copied back into rec-work, its entry then Staged (INPLACE_HOLD, S37);
SetAsideOld's Busy parks (SETASIDE_ANSWER); a preallocating copy (S38); a server whose flush commits only that file
(the `server-inode` mode, Samba on btrfs). New checks: P21 the last local copy of any frames deleted only once a
verified final holds them; P20 covers deletes too.

v16 (PLAN 3.9 X11c, decision 100; V round 15; MV round 15): the Staged final step is M's one contract,
`files::place_staged`, with V's journal as its `PlaceLog`. Every attempt names a fresh nonce target
(`<final>.<own>-<nonce>.snapflare-place-part`) in `named` before its create (RecordNamed, NONCE), journals its id
(RecordTargetId), copies from the local file, flushes it by the destination's kind (SyncTarget, SYNC_KIND: Local
the file then the folder, Network the file only, Virtual and Unlisted the file and syncfs, which prove nothing),
journals `renaming` (RecordRenaming) and places by the journaled capability (PlaceTarget: the no-replace rename,
else `link` then `unlink` of the target (UnlinkTarget), else an exclusive create of the final and a copy into it;
a runtime Unsupported moves down the chain, CAP_CHAIN), journals `placed` (RecordPlaced), runs the post-place sync
(PostPlaceSync; on Network the final re-opened, checked and flushed, POST_FLUSH), then keeps the local file as a
dated backup on a Network, Virtual or Unlisted destination (KeepBackup, WriteBackupRecord, BACKUP) or deletes it on
a Local one (DeleteSource), and V's write (1) is `backup_kept`. A cloud folder on the work file's own volume gets one
no-replace rename of the work file. The crash rules read the last record: `renaming` with the target gone owns the
final by its id, else by length and SHA-256 (SHA_OWN); `placed` with the final gone and the target back means a cut
undid the rename (UNDONE_PLACE); a CreateCopy final is ours only by its recorded id (CC_OWN). Each attempt finds the
destination by its journaled identity (DEST_ID). A taken final whose bytes (or, from another build, packets) equal
the local file is adopted as placed (ADOPT_TAKEN, V round 15 M11). The backup check runs at each start
(CheckBackup, RecordBackupChecked, NoticeBackup) and the person's move, delete and edit are adversaries; nothing is
ever written from a backup without the person's click (NO_WRITEBACK); a backup is deleted at its life's end only
after a check found its final whole (CHECK_FIRST), and one whose final was found absent or torn stays until the
person decides (TOLD_KEEP) (DeleteBackup, DropBackupRecord). Built-in FAT and exFAT are Local and InPlace, so final
names there are ours by content, not by ids a remount renumbers (FAT_KEY, this fold's find), and a FAT32 piece over
`max_file` is split, never retried (RecordSplit, SPLIT). The del-rename's check is its own crash point (CheckDel);
a mismatch is renamed back and its folder synced at once (DEL_BACK_SYNC), and the job start's sweep renames a del
file that is not ours back (DEL_SWEEP_BACK, V round 15 M2). A Staged part missing by name while the run lives is
copied back from its held descriptor (CopyBack, RecordCopyBack, HOLD_PARTS, interface M20). Gone, each "removed by
v16 X11c (A)": RecordCopying, ClearTargetId, RecordCopied, RecordHeldBoot and the six KeepCopy steps (one
place_staged for every finished file), TARGET, SOURCE_HEAD and KEEP_SOURCE (RETIRED below). Modes: the crash, eight
power cuts keeping each subset of kinds, three that keep an ordered prefix or the newest only (V round 15 M2), and
`server` (a Network server losing power) on Network shapes. rec-work is per machine (W/ and X/), the finish's bytes
vary across builds (V round 15 M5), and a VM clone may run beside us on a Staged share (V round 15 M11).

v15 (PLAN 3.9 X11b, decision 99; Brandon's O11; V round 14; MV round 14): Snapflare runs only its own bundled FFmpeg,
so Legacy and its fragmented work file go (RecordFragEnd, KeepTruncate, TRUNCATE, both Legacy shapes); work files
live only on a proven-durable local volume with a no-replace rename, so a destination is either `InPlace` (parts
beside the final file, as v14) or `Staged` (parts in the local work folder W/, the finished file placed on the
destination by M's final step, `files::place_staged`: a tokened target, its identity, the copy, the syncs, then a
no-replace rename, or on a copy-only destination `create_new` of the final name). No composite or copy volume ever
holds a part, so v14's in-place copy path and its room deletes go (RecordRoomDeletes, RoomDelete), the placeholder's
nonce goes (CONTENT_ID retired; a Staged destination gets no placeholder), and the two-machine shapes shrink to the
ones that stay. New: the move answers Moved, Taken, Busy or SourceGone (MOVE_ANSWER, V round 14 C1) with name races
and busy moves inside the step; creates undone by a power cut until their folder is synced (SYNC_CREATE, M1); every
subset of kinds kept by a power cut (the power-* modes, M2) and the folder synced between link and unlink
(LINK_SYNC); a staged target on a composite destination judged by its journaled head (SOURCE_HEAD, M3); a block
copy of the state folder recovering after us (EVER_BYTES, M4); the del-rename before a final-name delete
(DEL_RENAME, M11); a busy claim parked (BUSY_CLAIM, Minor 7); the local source kept until a later boot finds the
placed file whole on a destination outside the proven-durable list (KEEP_SOURCE, found by this fold, M6's sibling).
The v14 text below stays where it still holds; RETIRED at the end of the fix list says what went and why.

RECORDING-SLICE.md 4.5 points here instead of restating these rules. The build's Rust enum
`snapflare_workers::record::close::Step` has exactly one variant per name in STEPS, in the same order, and a
source test compares the two lists one for one. The build's Rust test runs every shape below in every mode it runs
here on a fake file system, crashes before every `Step` (every point, not a sample: single crashes, then every
second crash of the next run), asserts the same properties as `check()`, and asserts trace equivalence: the step
sequence of each (shape, mode, crash plan) hashes to the line this model writes with `--fixture`.

Standard library only. Run with `python -I V-crash-model.py`:

    python -I V-crash-model.py                     the design as written; exits 1 on any violation or unreached step
    python -I V-crash-model.py --without KEEP_ALL  one fix removed (any name in FIXES, or A+B); prints what comes back
    python -I V-crash-model.py --sweep             as written, then every fix removed alone, then the pairs in PAIRS
    python -I V-crash-model.py --removals          every fix removed alone on the shapes GUARDS names for it (v16;
                                                   with --no-written, without the as-written run first;
                                                   v18: --from NAME resumes it from that fix)
    python -I V-crash-model.py --v13-checks ...    v13's weaker checks (P1 by piece, P2 by path, no P14), to compare
    python -I V-crash-model.py --fixture FILE      also writes the trace fixture the Rust test asserts
    python -I V-crash-model.py --jobs N            worker processes (default: the CPU count less 4)
    python -I V-crash-model.py --shapes 3,7        a diagnostic run over those shapes only
    python -I V-crash-model.py --aux               only the three small models of the out-of-scope list (AUX)
    python -I V-crash-model.py --os windows        v19: the Windows profile (default `all`, the frozen v18 forms)
    python -I V-crash-model.py --digests FILE      v19: the committed digest table, one SHA-256 per (shape, mode)
    python -I V-crash-model.py --sample K          v19: every K-th crash point only (CI's fixed sample per mode)
    python -I V-crash-model.py --orders            v20 (E5): each capability form's observed step sequence from
                                                   clean runs, one line per form (`form: Step, Step, ...`); v21
                                                   (F8): every distinct clean sequence of one placement, then the
                                                   `Shape: Record: field, ...` lines
    python -I V-crash-model.py --help              this text

What a run is: the recordings named in run A's journal at the end of their sessions; run A's finish jobs drive
them; a crash stops the process before a chosen step (the step does not happen); the next run (B, C, ...) starts,
judges each journal file's owner by its run lock (`read_live`), claims a dead run's file, merges by `rev`, deletes
the claimed file, then recovers each entry (its start counted, its shared-folder files claimed by rename) and
drives it; parked entries are pushed again (FinishRetry) until they clear or stay parked. Single crash: before every
step of run A. Double crash: before every step of run A, then before every step of run B. Every journal write, file
step and send is its own named step. Modes: "crash" (the process dies) and eight power modes (every crash is a power
cut, which tears file data not yet synced; of the creates, deletes, renames and links, ours or another program's, not
yet made durable by their folder's sync, and the state folder's renames and deletes not covered by a later journal
write's folder sync, the mode keeps one subset of kinds and undoes the rest: "power" keeps none, "power-d" deletes,
"power-c" creates, "power-m" renames and links, "power-dc", "power-dm", "power-cm", "power-dcm" all names; V round
14 M2; v16, V round 15 M2: "power-first" keeps only the oldest pending operation of each volume, "power-prefix" all
but the newest, "power-last" only the newest, since a journaled file system keeps an ordered prefix; "server" is a
process crash with the Network destination's server losing power at the same instant, which undoes the server's
operations after its last acknowledged file flush and tears its unflushed data; after the last run a power or server
mode case is cut once more and recovered once more). Then one more start "a week later" (no crash) runs the backup
check with the backups' life ended. (v17: that last start runs the PlaceRecord pass a commit wait later; "server-inode"
is the server mode whose flush commits only the flushed file's own operations, on the same Network shapes.)

Volumes (per shape, X11c (1)): an `InPlace` destination is a `Local` volume with a no-replace rename (`link` moves by
`link` then `unlink`, two calls with a crash point between: ecryptfs; `fat`: built-in FAT or exFAT, whose ids a
rename or a remount renumbers and whose files over `max_file` the format refuses); a `Staged` shape keeps every work
file in its machine's own rec-work (W/ on this machine, X/ on a clone; backups in B/ and Y/) and its destination has
a kind (`Network`: SMB, NFS, 9P, WebDAV, its operations the server's, our power cut undoing none of them; `Virtual`:
FUSE of every kind; `Unlisted`: a kernel type off the list; both with syncs that prove nothing; `Local` with `cloud`:
a synced folder, `same_volume` when it sits on the work file's own volume) and a capability (`Rename`, `LinkUnlink`,
`CreateCopy`; `unsup` lists the ones that answer Unsupported at run time); `dcomp` says its ids change at every
rename and every restart; `birth` says whether creation times exist.

Other shapes add: a survivor (a child of the dead run still writing, holding its run lock); names taken at our
crashes (a removable drive visiting another computer) and inside one of our steps (another program, the person, a
cloud client syncing a file down; MOVE_ANSWER); busy moves (an indexer or antivirus holding the file); a block copy
of the state folder and a copied state folder recovering after us; planted state files (a set-aside file, a dead
run's temp, a newer version's journal); a record press before recovery's merge; the recordings volume away at a
restart; a removable drive unplugged during a step and plugged back at the next push; our own Quit now;
deterministic crashes at one step ("poison": a crash in each piece, at every send, at every judge).

The checks (`check()`): P1 no part's frames lost (per part, by origin and generation); P2 every file we made named
by path and identity; P3 no partial final file but one named damaged or left; P4 every entry cleared or parked with
a reason, at the end of every clean run; P5 the answer delivered at least once, every repeat recovered; P6 the
answer equal to what was placed; P7 each piece ends as its shape says unless real crashes spent its attempts, and a
piece that crashed us twice is never scanned again; P8 nothing another maker made touched; P10 our own press never
takes a dead entry's stem; P11 no part placed twice; P12 a notice only when true, a set-aside file never claimed;
P13 no dead run's state file left; P14 never the best copy of a part's frames deleted (checked at each delete); P15
a tombstone only after three starts with no progress, never after the final answer; P16 (v15, MV round 14 Minor 4)
`left` names files only in a `Saved` answer. v16: P17 no entry parked for ever on a sync its volume cannot do (a
present destination at the end); P18 a backup notice only for a change Snapflare did not make (the person's, or a
volume whose syncs prove nothing losing data), at most once per final; P19 nothing written to, or re-created at, a
final the person moved, deleted or edited; P20 nothing written onto a volume other than the journaled one. v17:
P18 retired with the backups (no backup notice exists); P20 also covers deletes (V round 16 Minor 14); P21 no
local file deleted while it is the last local copy of some frames on a Network, Virtual or Unlisted destination
unless a final whose `verified` is journaled holds them (X11d (B)); P11 has no exemption (V round 16 M1, M2).

Limits (what the model takes as given): a journal write is atomic and durable (X8b's `write_atomic`: temp, sync,
rename, folder sync); a content digest identifies content exactly (a SHA-256 the bytes, the six-field scan the
packets); the run lock reads `Held` exactly while its run or a recorded child lives (X11a (4); the exact judge is M's
`state::judge_owner`, X11b (5), spike M8); a power cut affects only the machine that lost power; one destination and
one work folder per entry; a Network server commits every operation before an acknowledged file flush (a journaled
file system behind the share; spike R9 (g)'s row "the server commits the rename on the flushed final"), or (the
`server-inode` mode, v17, V round 16 Minor 11: Samba on btrfs) at least that file's own data and names, the other
deletes then repeated from the PlaceRecord; a server or a drive commits a delete within SERVER_COMMIT_WAIT, which the
model stands for by a pass in a later run (v17, (5) Z30); after `verified` a Virtual (v18: Virtual only) destination's
own later loss (its cache torn by a power cut, an upload that never finishes) is the drive's by Brandon's (B) and is
excused by P1, P2, P3 and P6 (`drive_lost`), and a NAS whose file system does not commit the rename with the flushed
file is R9 (g)'s row, the same decision; a `Memory` destination keeps nothing across a power cut by its nature, so
the InPlace shapes stand for it in crash mode only; room is modelled only by the free-space end. v17 removes v16's
two P11 exemptions (the server-cut clone duplicate and the clone's other form, V round 16 M1, M2): no limit excuses a
duplicate. What stays prose: the Windows read-only hold's share modes (V round 16 M4; the vanish and copy-back shapes
prove what a hold that is closed or absent leaves), the start's `work_place` timeout (it parks FolderMissing exactly as
S12's offline share), the re-take's `renameat` of old parts (a rename inside rec-work the claim rules already cover)
and FAT's 16-byte nonce as one unit of size (its content identity is modelled exactly). v15 drops v14's "recordings-folder creates are
durable" (M1: a create is undone until its folder is synced). v18: the drive's own loss after `verified` is excused
on Virtual only (P1, P2, P3, P6, P14, P21; one list), Unlisted holds its local copy; a Network server's cut may come
while our run lives (server-live); the claim's exclusive create is exact for every client of a Network share, and
the clones run only there: two sync clients of one cloud account on a Virtual folder (9.2 O15) have no exclusive
create across them, which RECORDING-SLICE section 8 names and no check excuses; the beat clock is the other
machine's steps; the person's Put it back is M's Files job, run here with no crash point of its own (its ledger
entry is M's); the Windows safety copy before an InPlace part's rename (V round 17 Minor 11) is prose (two calls of
one step with the hold's share modes, R9 (r)); a process waiting on a claim retries up to 32 pushes in one run (W68:
it lives and retries in the real app; the concurrent clone has one run in the model). The out-of-scope list (AUX below) holds what is not
in this machine, each with its own small model, run by `--aux` and by every sweep.
v19 corrects two v18 limits (V round 18 Minors 2, 11): the claim's exclusive create is NOT taken as exact (the
coordinator measured a server giving two winners in 38 of 200 rounds): the `dup-create` mode lets a second create win
while the first holder has not beaten, and the settle read and Z59's re-read separate them; and the beat is flushed
(correction (a)), while under the Windows profile a body a client has not flushed stays in that client's cache, so the
two machines no longer read one shared body. What stays prose: the redirector's metadata caches (V round 18 Minor 7:
every decision on a Network destination comes from a fresh handle; the model has no path query to cache), the claim
body's size and its 4096-byte uncached read (D1; the model's body has no length), the Controlled folder access and
Windows error 5 split (D12; M's MoveAnswer map), Offline Files and WebDAV read as Virtual (D13), the claim skipped on a
known cloud client's Virtual drive (D14; the model's Virtual shapes are FUSE and WinFsp drives), and the Windows hold's
share modes (R9 (r)) with W48's safety copy (its claim-rename half retired with SHARE_CLAIM's case on Windows).
v21's limits (prose, each with its reason): placed_mtime's precision (FAT keeps write times to 2 s; the model's times
are exact, and the release reads placed_mtime from the equal read-back's own handle after its close, M9's row); a
share whose creation time moves at the first write (Samba without DOS attributes) is not modelled, so TARGET_CREATED's
cost there (a needless next name after a crash mid-copy) is prose; the Ex rename class's fallback on FAT (the model's
MovePart answers through MOVE_ANSWER) and a tokened name's own handle delete on FAT (the model deletes it by name) are
DISP_FALLBACK's prose siblings; Save to another folder's new placement is one move into the person's other folder O/,
no crash point (that folder's place_staged is the ordinary one); a record pass's "CLAIM_STALE apart" is the run's time
between two passes (others(c, CLAIM_WAIT)), the release itself never waits. v22: that time is the scheduled pass of
H3 (the first sighting plus CLAIM_STALE, coalesced per volume); a share whose creation time moves at the first write
is now modelled (S23w, S35w); P32 (v22, H6) no held notice says a copy was kept while no held file exists; Put it
back's next free name is M's Files job with no claim, so it takes the stem series' next free stem (v21's model died
there on a Network final with KeyError 'cur', V round 21's probe; no v22 shape clicks Put it back on Network).
"""

import hashlib
import os
import sys

# ---------------------------------------------------------------------------------------------------------------
# The step list. One name per step kind, in the protocol's order. `record::close::Step` mirrors it.
# ---------------------------------------------------------------------------------------------------------------

STEPS = [
    # X11a (7): the claim of a dead run's state files (recovery, duty 10a)
    "ClaimJournal",         # rename journal/<A>.json to journal/<this>~<A>.json, no replace
    "MergeJournal",         # this run's journal written whole and synced, entries merged by highest rev
    "DeleteClaimed",        # the claimed file deleted; only after this does anything act on its entries
    "ClaimTemp",            # a Dead owner's journal/<A>.json.tmp claimed by rename
    "DeleteTemp",           # and deleted unread
    # each entry's recovery start
    "CountRecoveryStart",   # journal: recovery_starts + 1 (not while interrupted or killed; not once final_answer is set)
    "ClaimShared",          # file: one shared-folder file of a dead run claimed by its no-replace rename
    "RecordLeftAlone",      # journal: final_answer LeftAlone { files } (a clone's claim, a copied folder, 3 starts)
    "ParkFolderMissing",    # journal: parked FolderMissing (the destination is not the journaled one, or offline)
    # every job start
    "DeleteWorkDeleted",    # a work_deleted file still on disk, deleted by identity
    "RetryUndeleted",       # one undeleted item's delete retried by identity
    "ParkBusy",             # journal: parked PlacementBusy (a held name, or a move or claim that answered Busy)
    "SyncDeletes",          # file: the folder synced before a write that drops or moves past a deleted file's name
    "RecordCopyBackName",   # journal (v17): a fresh copy-back name with the part's length and SHA-256 (hashed from the
                            #   held descriptor), before its create; InPlace (INPLACE_HOLD): the entry becomes Staged
    "CopyBack",             # file: create_new of the copy-back name, then one run of blocks from the held descriptor
                            #   (two per copy in the model; HOLD_PARTS)
    "SyncCopyBack",         # file (v17): the copy and the rec-work folder synced
    "PlaceCopyBack",        # file (v17): the copy renamed onto the part's own name, no replace
    "RecordCopyBack",       # journal: the copied-back part's new identity (an unequal copy found at a restart: named
                            #   as an unfinished copy, never used as the part)
    # one attempt of a piece
    "ClearGifReady",        # journal: a crashed GIF hand-off cleared in the write that lists what it deletes
    "DeleteRoleFile",       # file: an earlier attempt's role file (cut, join, loudness copy, concat list) deleted
    "CountAttempt",         # journal: finish_attempts + 1 (an interrupted attempt is redone under its own number)
    "ScanParts",            # child: the piece's parts scanned (no file step)
    "PieceStart",           # journal: the part, role and placeholder names, piece_stem { stem, claimed_at, hold }
    "CreatePlaceholder",    # file: the tokened placeholder, create_new (v15: InPlace only; v16 FAT: its 16 nonce bytes,
                            #   v17: unsynced until SyncPlaceholder, torn by a cut like any data)
    "SyncPlaceholder",      # file (v17, FAT and exFAT, V round 16 M3): the nonce bytes written through the tokened name
                            #   (again on a resume) and the file and its folder flushed
    "RecordPlaceholderId",  # journal: the placeholder's identity
    "PlacePlaceholder",     # file: the tokened placeholder renamed onto its final name, no replace
    "RecordFreshStem",      # journal: a fresh stem after the final name was taken; the old placeholder listed
    "DeletePart",           # file: this piece's finish part deleted by identity (stale, failed, or linked twice)
    "CreatePart",           # file: the finish part <final>.<token>.snapflare-fin-part, create_new
    "RecordPartId",         # journal: the part's identity
    "CreateRoleFile",       # file: the attempt's role files, create_new
    "RecordGifReady",       # journal: gif_ready (the Remux job hands the entry to the Gif job)
    "RunGif",               # child: the GIF's two runs write the GIF part
    "RecordGifFailed",      # journal: gif_failed (the MP4 keep follows)
    "RunFinish",            # child: the finish writes the finish part
    "RecordSplit",          # journal: a piece over the destination's max_file split into pieces under it (SPLIT)
    "RecordInterrupted",    # journal: interrupted, before our own stop (Quit now, session end)
    "RecordFailure",        # journal: the failure's write (part fields cleared, refused deletes into undeleted)
    "SyncPart",             # file: sync_all of the checked part, and (SYNC_CREATE, v15) its folder
    "RecordPlacing",        # journal: final_path, final_id, phase Placing
    # the placement ladder (InPlace)
    "DeletePlaceholder",    # file: our placeholder at final_path renamed to its del name, no replace (DEL_RENAME)
    "CheckDel",             # file: the del name's identity checked; a mismatch renamed back, its folder synced at once
    "UnlinkDel",            # file: the checked del name unlinked
    "DeleteChecked",        # file (v19, D8, CONTRACT.md WINDOWS_ONLY): Windows' one-step delete of a final name by
                            #   identity (open with DELETE, the identity checked on the handle, the disposition set)
    "MovePart",             # file: the no-replace move onto final_path: Moved | Taken | Busy | SourceGone
    "UnlinkOld",            # file: a link-only volume's second call, the old name unlinked (V round 13 Minor 6)
    "SyncFolder",           # file: a folder sync (after a move, and between a link and its unlink: LINK_SYNC)
    "ReturnToRemux",        # journal: phase Remuxing for this piece (the checked part is gone, its parts are not)
    # the final step of every Staged finished file: M's files::place_staged (X11c (2)), V's journal its PlaceLog
    # (v25, X11l: the destination claim's six steps that came first here are gone with the claim)
    "RecordNamed",          # journal (named): phase Copying { target <final>.<own>-<nonce>.place-part, final, len,
                            #   sha256, nonce }, the older targets kept by name; a fresh nonce every attempt
    "DeleteTarget",         # file: an older nonce target of this entry deleted by name (ours by name, never content)
    "CreateTarget",         # file: the nonce target, create_new (Windows sharing none, held through the place)
    "RecordTargetId",       # journal (target_id): the target's id (CreateCopy: the final's, once made)
    "CopyData",             # file: one run of blocks copied from the local file (two per copy in the model)
    "SyncTarget",           # file: the target flushed by the destination's kind (Local: and its folder)
    "CheckTarget",          # child: a target or a taken final read against named's length and SHA-256
    "RecordRenaming",       # journal (renaming): { to, cap } before the place (a Taken's next name, an Unsupported's
                            #   next capability, a Save As replace's set-aside name)
    "SetAsideOld",          # file: a Save As replace: our placed final renamed to its old-part name, checked
                            #   (v17: Busy parks PlacementBusy, SourceGone reads the records again; SETASIDE_ANSWER)
    "RecordOldKept",        # journal (v17, M's PlaceLog::old_kept): a Taken after the set-aside of the person's file
                            #   (M's Save As only; V's own replace deletes its old-part, so V's shapes never reach it)
    "PlaceTarget",          # file: the place by cap: Rename (no-replace rename), LinkUnlink (link), CreateCopy (an
                            #   exclusive create of the final): Moved | Taken | Busy | SourceGone | Unsupported
    "SyncLinked",           # file (v18, X11e (5) Z95): LinkUnlink: the final reopened by name, checked to be the
                            #   target's file and flushed before the unlink; a final gone there is linked again
    "UnlinkTarget",         # file: LinkUnlink's target unlinked by name after the link (CreateCopy: deleted; v19, D18:
                            #   cfg(not(windows)); the Windows profile deletes a CreateCopy's target by DeleteTarget)
    "RecordPlaced",         # journal (placed): Placed { path, mtime, len, sha256, id } (v18 Z81: the hash the final
                            #   must hold, the identity from the place's own result), before the post-place sync; v19
                            #   (D8): its crash point sits between the place's answer and the identity it journals
    "DeleteOld",            # file: a Save As replace's old-part deleted by name once the new final is placed (it runs
                            #   after RecordPlaced and before the post-place sync, which commits it; V round 17 Minor 3;
                            #   v19, D16: STEPS is the run order, so it is listed after RecordPlaced)
    "WritePlaceRecord",     # file (v17, X11d (5) Z30): Network, Virtual, Unlisted: places/<own>.<nonce>.json naming the
                            #   older targets and old-part this placement deleted (write_atomic)
    "PostPlaceSync",        # file: Local the folder; Network the final re-opened, length and head checked, flushed;
                            #   Virtual and Unlisted syncfs
    "ReadBack",             # child (v17, X11d (B)): Network, Virtual, Unlisted: the final opened afresh (Windows
                            #   uncached) and read whole; its length and SHA-256 compared with `placed`'s (v18: the
                            #   identity its own open sees; a read error is no answer, FolderMissing uncounted)
    "RecordReadBackFailed", # journal (v18, PlaceLog::read_back_failed(count)): a read that finished unequal; at 1 the
                            #   call places once more, at 2 it parks NotConfirmed and later calls only read back
    "RecordHolding",        # journal (v18, X11e (B) Z66, PlaceLog::holding): Unlisted or an unproven read: a fresh
                            #   hold nonce, written only after an equal read-back
    "WriteHeldRecord",      # file (v18): held/<own>.<nonce>.json, HeldRecord { state: Holding }, write_atomic
    "HoldLocal",            # file (v18): the local file renamed with no replace to held/<own>.<nonce>.<ext>
    "SyncHeld",             # file (v18): the work folder and held/ synced
    "RecordVerified",       # journal (v17, PlaceLog::verified): the read-back equal, before any local delete
    "MarkHeld",             # file (v18): the HeldRecord rewritten state: Held
    "ParkNotConfirmed",     # journal (v17): a second unequal read-back parks NotConfirmed, the local copy kept
    "RecordTryAgain",       # journal (v18, Z82, PlaceLog::try_again): the person's Try again, the count back to 1
    # (v25, X11l: DeleteClaim and V's ParkClaimed, ParkAnotherCopy, DeleteStaleClaim and RecordSaveAnyway are gone)
    "ParkChangedBeforeCheck",  # journal (v18, Z85): before `verified` the final went with no target back, or changed
                            #   after `placed`: parked ChangedBeforeCheck, the local copy kept, never re-placed
    "ParkSoundDiffers",     # journal (v18, V round 17 M7, question 7): another copy's finished file has this piece's
                            #   video but not its sound: parked for the person (Keep both, Use the other copy)
    "DeleteSource",         # file: the local file deleted (state::remove): Local after its post-place sync; v17:
                            #   Network, Virtual and Unlisted only after `verified`; v18: never a held one
    # end states (Keeping): one Move (Staged: one place_staged Copy) per covered part with bytes
    "RecordKeeping",        # journal: phase Keeping { steps, next, out }, every kept name claimed in this write
    "KeepMove",             # file: a Move step: Moved | Taken | Busy | SourceGone
    "KeepFreshTo",          # journal: a fresh `to` for a Move step whose name another file took
    "KeepDelete",           # file: a Delete step
    "KeepNext",             # journal: Keeping.next past a done step, with that step's outcome (a Copy's backup_kept)
    # the close of a piece (V117's writes (1), (2), (3))
    "RecordRenamed",        # journal (1): phase Renamed and one SavedPiece per kept file appended
    "RecordWorkDeleted",    # journal (2): covered parts, role files (and a placeholder to drop) listed
    "DeleteWork",           # file: one listed file deleted by identity
    "ClosePiece",           # journal (3): piece + 1, phase Remuxing, fields cleared, attempts 0, redo_vanished 0;
                            #   the last one also journals final_answer (V round 12 M1)
    # the final answer
    "SendAnswer",           # send: the journaled final answer (recovered: true unless this job wrote it)
    "RecordDelivered",      # journal: delivered, or the clear when nothing is left to delete
    "ClearEntry",           # journal: the clear of a delivered entry once undeleted and work_deleted are done
    # the held-release Files job at each start (v18, X11e (B) Z69: on a BootRead other than placed_boot)
    "ReleaseReadBack",      # child: a Held record's final read back by the uncached route
    "DeleteHeld",           # file: equal (or the person's later edit): the held file deleted, then its record
    "DropHeldRecord",       # file: the HeldRecord deleted
    "MarkTold",             # file: gone or not whole: the record turns Told before the notice (Put it back, Delete copy)
    # the place-record pass at each start (v17, X11d (5) Z30; in PartSweep after its resumes)
    "RepeatDeletes",        # file: a PlaceRecord's names deleted again by name; the record rewritten, or dropped by a
                            #   pass a commit wait after its last delete that found every name gone
]

# Steps that exist only in a removed-fix form of the protocol, never in the design as written.
OLD_STEPS = {"SendNotice", "SetAside"}
# v17: steps of M's PlaceStep that V's own placements never take (the source test still lists them one for one)
M_ONLY_STEPS = {"RecordOldKept": "M's Save As onto the person's file: a Taken after the set-aside keeps the person's "
                                 "old file; V's own replace (FRESH_REPLACE) deletes its own old-part after the new "
                                 "final is verified"}

# v20 (E5, MV round 19 Major 3): the record shapes this model proves, as CONTRACT.md names their fields: record ->
# {contract field: the model's key for it}. The contract check compares these field names with CONTRACT.md's
# declarations; a change here is a contract change. v21 (F7, F8; round 20 interface Major 2): each value is the key
# the model's writers write (a dotted path inside a record, `[i]` a position of the identity tuple), and `--orders`
# prints `Shape: Record: field, ...` from the keys the clean runs really wrote; a field the model holds no key for
# maps to (None, its reason). v20's "ren.aside" named no written key (the model writes "ren.old").
CONTRACT_SHAPES = {
    # the journal's PlaceLog state per placement (V's journal entry's `copying`, or a raw Copy step's record)
    # (v25, X11l: StagedState's claim and claimed, ClaimRecord, PlaceRecord.claims, ListedClaim, ClaimOwn and
    # ClaimBody are gone with the destination claim)
    "StagedState": {"named": "nonce", "target_id": "tidf",
                    "renaming": "ren", "placed": "placed", "old_aside": "ren.old",
                    "old_kept": (None, "M's Save As only (M_ONLY_STEPS): V's own replace deletes its old-part"),
                    "read_back_failed": "rb", "holding": "holding", "verified": "verified"},
    "Named": {"target": "target", "final_path": "final", "len": "len", "sha256": "sha", "nonce": "nonce"},
    "Placed": {"path": "path", "mtime": "mtime", "len": "len", "sha256": "sha", "id": "fid"},
    # the place record (places/<own>.<nonce>.json)
    "PlaceRecord": {"dest": (None, "one destination volume per shape (DEST_ID judges another under the path)"),
                    "folder_rel": (None, "one destination folder per shape"), "deleted": "deleted",
                    "written": "last", "boot": "boot", "clean_passes": "clean"},
    "Deleted": {"path": "deleted", "id": "ids"},
    "FileIdentity": {"file": "[3]", "volume": (None, "one volume per destination"), "len": "[0]",
                     "modified": "[1]", "created": "[2]"},
    # the held record (held/<A>.<nonce>.json)
    "HeldRecord": {"nonce": "nonce", "why": "why", "final_path": "final",
                   "dest": (None, "one destination volume per shape"), "rel": "file", "len": "len", "sha256": "sha",
                   "placed_boot": "boot", "state": "state",
                   "unseen_boots": (None, "HELD_UNSEEN's count is M's start pass; the model releases or tells"),
                   "last_seen": (None, "as unseen_boots"), "copy": "file"},
}

# v21 (F2, CONTRACT.md's IDENTITY_USES): which FileIdentity predicate each record's comparison uses; the model's
# same_file, unchanged and held_same_file are those predicates. StagedState.target_id: CONTRACT.md's F2 row says
# same_file_by_id; this model compares it by same_file with the creation time (TARGET_CREATED, this fold's find on
# S39f: the file id alone acted on another computer's file that took our undone target's freed id), taken by the M
# fold (X11h's Z202). ReplaceConfirmed.identity is M's Save As (V's shapes never reach it). v22 (H2): the
# held_same_file row is gone with the no-byte branch (EQUAL_ONLY); HeldRecord.final_id is read only by Put it back's
# Replace::OwnTorn (H1). v22 (H8, MV round 21 Minor 2): each design comparison in this model goes through
# ident_cmp with a tag from ident_use (IDENTITY_CALLS below), so a call site's predicate is its tag's; `--orders`
# prints the tagged uses (`Uses:` lines) and every IDENTITY_USES field with no tagged call site, with its reason.
# v23 (J5; round 22 traps m1, M m2): ReplaceConfirmed.identity and StagedState.old_aside ask "changed since it was
# read", so they are `unchanged` uses; a tokened name (StagedState.old_aside's set-aside among them) is deleted by name
# whatever its identity reads, and `unchanged` guards final names only. v23 (J5; MV round 22 Minor 2): the `Use:`
# lines are the ident_cmp(w, USE_x, ...) call sites read from this file by AST (use_sites), not the declarations.
# v25 (X11l, S2): the Replace::OwnTorn.id row is gone with Replace::OwnTorn; (S1) W78's lost-handle judge, the model's
# one Placed.id call site, went with the claim it ran under, so Placed.id is a `Use none:` field with its reason.
IDENTITY_USES = {
    "same_file": ["Placed.id", "StagedState.target_id"],
    "same_file_by_id": [],
    "unchanged": ["Deleted.id", "ReplaceConfirmed.identity", "StagedState.old_aside"],
}
# v22 (H8): the IDENTITY_USES fields this model holds no comparison for, each with its reason (printed by --orders)
IDENTITY_UNCALLED = {
    "ReplaceConfirmed.identity": "M's Save As onto the person's file (M_ONLY_STEPS); V's shapes never reach it",
    "StagedState.old_aside": "V's set-aside is a tokened name, ours by its name; the model compares no identity there",
    "Placed.id": "v25 (X11l): the model's resumes judge a present final by target_id and SHA_OWN's bytes; its one "
                 "Placed.id site, W78's lost-handle judge, went with the claim",
}
IDENTITY_CALLS = {}                # v22 (H8): {predicate: {record.field: [call-site labels]}}, filled by ident_use


def ident_use(pred, field, site):
    """v22 (H8, MV round 21 Minor 2): tag one comparison call site with the record field it compares; the tag picks the
    predicate ident_cmp runs, so switching a site's predicate changes the printed uses."""
    IDENTITY_CALLS.setdefault(pred, {}).setdefault(field, []).append(site)
    return (pred, field, site)


USE_TARGET_RENAME = ident_use("same_file", "StagedState.target_id", "resume_renaming: the Rename target's final")
USE_TARGET_COPY = ident_use("same_file", "StagedState.target_id", "resume_renaming: a CreateCopy final")
USE_DELETED = ident_use("unchanged", "Deleted.id", "listed_present: a listed delete's repeat")

# v21 (F8, CONTRACT.md's OTHER_POINTS and RESTART_POINTS): where this model's steps run off their main point (the
# step and the steps it may run right before; "<end>" the end of the call: a yield or a stop), and where a new attempt,
# pass or piece starts again (the step and the steps right after which it starts). --orders prints the sequences the
# contract check walks with these.
OTHER_POINTS = {
    # (v25, X11l: the DeleteClaim entries are gone with the claim)
    "WritePlaceRecord": ["DeleteTarget", "DeleteOld", "DeleteHeld", "RepeatDeletes"],
    "DeleteTarget": ["RecordPlaced", "DeleteOld", "WritePlaceRecord", "RepeatDeletes", "<end>"],   # (v25: the
    #   source-gone judge's DeleteTarget ends its call, and the later start's RepeatDeletes follows, the claim's
    #   delete no longer between)
    "CheckTarget": ["RecordRenaming", "RecordNamed", "WritePlaceRecord"],
    # (v23, J3: v22's RecordTargetId row, a CreateCopy final's identity journaled again after its first CopyData, is
    # retired with TARGET_REREAD's CreateCopy half; Z63, which makes it buy nothing, is OS-neutral, so the frozen
    # profile runs without it too)
}
RESTART_POINTS = {
    # (v25, X11l: the RecordClaiming row is gone with the claim)
    # (PlaceTarget: S20's same-volume rename Unsupported, the copy form's fresh attempt; a contract request)
    # (v25: v24's RecordTargetId entry, S1f's beat stop, went with the beat)
    "RecordNamed": ["CopyData", "PostPlaceSync", "CheckTarget", "RecordReadBackFailed", "PlaceTarget"],
    "PostPlaceSync": ["ReadBack", "RecordReadBackFailed"],
    # (PlaceTarget: S11's Taken on the same-volume rename, the next name with no judge; a contract request)
    "RecordRenaming": ["CheckTarget", "PlaceTarget"],
}
# v21 (F8): V's own steps between RecordNamed (v25: RecordClaiming before the strip) and RepeatDeletes in STEPS
# (RUN_ORDER only, never a PlaceStep)
V_OWN_STEPS = {"ParkNotConfirmed", "RecordTryAgain", "ParkChangedBeforeCheck", "ParkSoundDiffers", "DeleteSource",
               "RecordKeeping", "KeepMove", "KeepFreshTo", "KeepDelete", "KeepNext", "RecordRenamed",
               "RecordWorkDeleted", "DeleteWork", "ClosePiece", "SendAnswer", "RecordDelivered", "ClearEntry"}
PLACE_STEPS = [s for s in STEPS[STEPS.index("RecordNamed"):STEPS.index("RepeatDeletes") + 1] if s not in V_OWN_STEPS]
ORDERS_ON = False                  # v21 (F8): --orders traces each placement's steps and the records' written keys

# ---------------------------------------------------------------------------------------------------------------
# The fixes. Each can be removed alone with --without; the sweep shows each finding come back.
# ---------------------------------------------------------------------------------------------------------------

FIXES = {
    # kept from v12 and v13, each re-proven by removal
    "M1": "V round 12 M1: final_answer journaled with the last close, sent, then delivered; recovery resends marked recovered",
    "M2": "V round 12 M2: rule (b) appends SavedPiece Missing in its write (3); any_video sticky in an empty piece's write (2)",
    "M3": "V round 12 M3: Copying recovery checks the source first; source gone, the target is judged, never deleted unjudged",
    "DIGEST": "v13 pick for M3 (v16: named's whole-file SHA-256, interface M4): the judge compares the target's "
              "bytes, not only count, end and length",
    "M5": "V round 12 M5: the placeholder's identity journaled right after its create (the two-write claim)",
    "SYNC_PART": "v13 (model find): the checked part is synced before RecordPlacing",
    "DURABLE_MOVE": "v13 (model find): the move is durable before write (1); Renamed deletes a part only while final_path is ours",
    "C1": "V round 11 C1 (v12): write (3) moves the phase to Remuxing",
    "COPIED": "V round 11 M2 (v12): Copied recovery runs write (1) with the target",
    "RESERVED": "V round 11 M3 (v12): the first piece with frames takes the reserved stem",
    "PARK": "V133: an undeleted name this attempt creates is retried first, and parks without spending an attempt",
    "ORDER": "X11 (4): merge, sync, delete the claimed file, and only then act",
    "REV": "V round 12 M4 (kept part): each entry carries rev; a merge keeps the highest rev",
    # v14: V round 13 and M v14 (X11a)
    "KEEP_ALL": "V round 13 C1: Keeping moves (or copies and deletes) every covered part with bytes, one SavedPiece per file",
    "GONE_COPY": "V round 13 M1: a copy source gone with covered parts still on disk returns to remux",
    "REDO_RESET": "V round 13 M2: ClosePiece resets redo_vanished; ReturnToRemux undoes only its own count",
    "KEEP_GONE": "V round 13 M3: a Keeping Move whose source is gone ends that file as Missing",
    "DURABLE_DELETE": "V round 13 M4: a write that drops a deleted file's name first syncs the recordings folder",
    "KEEP_DAMAGED": "V round 13 M6: a failed judge with its source gone keeps the target as a damaged piece",
    "OWN_STOPS": "V round 13 M8: our own stops (interrupted, the killed store) spend no attempt and no start",
    "START_RESET": "V round 13 M9: recovery_starts resets on (piece, phase) progress; never a tombstone after final_answer",
    "CLAIM_EXACT": "V round 13 M16: the claim lists journal/<A>.json and <B>~<A>.json exactly; .tmp deleted unread",
    "CLAIM_ALL": "V round 13 M17: claim_set reads the names in every journal file",
    "GONE_READ": "MV round 13 M11: on Gone a job reads its entry from this run's journal; the claimer queues every entry",
    "VOLUME_ID": "MV round 13 M14: gone counts only while the journaled volume id is current, else FolderMissing",
    "SHARE_CLAIM": "X11a (5), (7): each shared-folder file claimed by rename before it is acted on; a clone's claim is LeftAlone",
    "TOKEN_NAMES": "X11a (7), state M10: final names reached only from tokened files; the no-id rule only on tokened names",
    "LIVE_PARK": "X11a (4): a Live owner (its run lock held) is parked WriterLive, never claimed",
    "HAND_PARTS": "v14 (model find): the piece in hand's listed parts are deleted only by its phase step, and a gone "
                  "source with any part still on disk returns to remux",
    "DELETE_PAST": "v14 (model find): the folder sync also precedes a write that moves past a delete while still "
                   "naming the file (M's rule reads only 'drops the name')",
    # v15: V round 14, MV round 14 and PLAN 3.9 X11b
    "MOVE_ANSWER": "V round 14 C1: every no-replace move answers Moved, Taken, Busy or SourceGone, and each caller acts "
                   "on the answer (Taken: a fresh name journaled first; Busy: parked with nothing recorded)",
    "SYNC_CREATE": "V round 14 M1: SyncPart and (v16, Local) SyncTarget also sync the file's folder, so a power cut "
                   "cannot undo the create of a file the journal then relies on",
    "LINK_SYNC": "V round 14 M2: on a link-only volume the folder is synced after the link and before the unlink",
    "EVER_BYTES": "V round 14 M4: a part journaled with bytes and gone under every name is never empty; every named "
                  "file gone at a recovery start ends LeftAlone { files: [] }",
    "DEL_RENAME": "V round 14 M11: a final-name delete renames the file to its del name with no replace, checks the "
                  "renamed file's identity, then unlinks it (a mismatch is renamed back)",
    "BUSY_CLAIM": "V round 14 Minor 7: a claim rename that answers Busy parks PlacementBusy, never acts on the file",
    "SYNC_ANSWER": "v15 (model find, N12): a sync that fails (the removable drive pulled) fails its step, so nothing "
                   "it was to make durable is journaled as done",
    "UNPLUG_ATTEMPT": "v15 (model find, N12): an attempt the pulled drive cut is uncounted in its FolderMissing park",
    # v16: PLAN 3.9 X11c (the one placement contract and backups), V round 15, MV round 15
    "NONCE": "X11c (2): every attempt names a fresh nonce target in `named` before its create, and older ones are "
             "deleted by name (v15: the journaled tokened target resumed, compared and rewritten)",
    "SYNC_KIND": "X11c (2), V round 15 M1: the sync form by the destination's kind; a Network destination gets no "
                 "folder-sync call (v15: the folder sync, which a Windows SMB or 9P share refuses, failing its step)",
    "POST_FLUSH": "X11c (2), V round 15 M1: after a Network place the final is re-opened, its length and head checked "
                  "and flushed, which commits the rename on the server",
    "CAP_CHAIN": "X11c (2), interface M5: a runtime Unsupported moves to the next capability (Rename, LinkUnlink, "
                 "CreateCopy) under a new `renaming`",
    "SHA_OWN": "X11c (2), state M8: after `renaming` with the target gone, a final whose id changed is ours when its "
               "length and SHA-256 equal named's (never read while dataless)",
    "UNDONE_PLACE": "v16 (this fold's pick): `placed` with the final gone and our nonce target back means a cut undid "
                    "the rename: the place runs again (X11c (2)'s notice is for a final gone with no target)",
    "CC_OWN": "X11c (2): a CreateCopy final is ours only while its id equals the id recorded for it; else it is never "
              "touched and named with the unfinished-copy words",
    "DEST_ID": "X11c (2), state M7, interface M12: every attempt finds the destination by its journaled identity; a "
               "mismatch parks FolderMissing and never places",
    "ADOPT_TAKEN": "V round 15 M11: a taken final whose length and SHA-256 equal the local file's (another build's: "
                   "whose packets equal by the scan digest) is adopted as placed, never read while dataless",
    "FAT_KEY": "v16 (this fold's find, X11c (1) makes built-in FAT InPlace): on a FAT or exFAT destination, whose ids "
               "a rename or a remount renumbers, a final-name file is ours by content (the placeholder's nonce bytes "
               "journaled before its create; a moved file's length and SHA-256), never by its id",
    "SPLIT": "X11c (1), (10) 8, V round 15 M9: a piece over the destination's max_file is split into pieces under it "
             "(EFBIG, error 223 or TooLarge), never retried and never an attempt spent",
    "DEL_BACK_SYNC": "V round 15 M2: after a del-rename's identity mismatch the rename-back's folder is synced at once, "
                     "before any other step",
    "DEL_SWEEP_BACK": "V round 15 M2: the job start's sweep renames a del name of this lineage that is not ours back "
                      "to its final name with no replace (or a fresh name, named in the notice)",
    "HOLD_PARTS": "interface M20: a read descriptor held on each Staged part from its create until placed; a part "
                  "missing by name is copied back from it into the re-made rec-work, its new identity journaled",
    "UNPROVEN_REDO": "v16 (this fold's find): on a Virtual or Unlisted destination a nonce target found after a restart "
                     "is never placed (its flush proved nothing, a cut may have torn it): the step runs again under a "
                     "fresh nonce from the local file",
    "FRESH_REPLACE": "X11c (2), state M12: a post-place sync that answered a failure is redone by a fresh nonce target "
                     "that replaces our placed final by the Save As form (set aside, checked, placed, deleted), never "
                     "by a compare that may read the cache",
    # v17: PLAN 3.9 X11d (Brandon's (B): no backups), V round 16, MV round 16
    "VERIFY": "X11d (B): on a Network, Virtual or Unlisted destination the final is read back after its post-place "
              "sync and `verified` journaled before any local delete; unequal places once more from a fresh nonce, "
              "then parks NotConfirmed with the local copy kept (removed: v16 less its backups, the local file "
              "deleted after the post-place sync)",
    "PLACE_RECORD": "X11d (5) Z30: the names a placement deleted on a Network, Virtual or Unlisted destination are "
                    "listed in a PlaceRecord, deleted again by name at each start, the record dropped only by a pass "
                    "a commit wait after the last delete",
    "STEM_PLACE_FREE": "V round 16 M1 (a): a `.snapflare-place-part` name never takes a stem (a no-replace place "
                       "answers Taken if two copies meet), so two copies of one recording choose the same name (v25: "
                       "v18's claim half went with the claim)",
    "RAW_ADOPT": "V round 16 M2: a raw end on a Staged destination first adopts another copy's finished file of this "
                 "piece (its packets equal by the scan; v18: sound too, RAW_ADOPT_SOUND) as its Finished item",
    "FORM_ADOPT": "v17 (this fold, V round 16 M2's other order): a finish placement that finds this piece's raw parts "
                  "placed by another copy ends the piece raw too, each Copy step adopting the copy already there",
    "FAT_NONCE_SYNC": "V round 16 M3: a FAT placeholder's nonce bytes are flushed with its folder before "
                      "RecordPlaceholderId and PlacePlaceholder (rewritten through the tokened name on a resume), and "
                      "the journaled nonce stays its identity",
    "COPYBACK_NAME": "V round 16 Minor 1: a copy-back goes to a fresh journaled name with the part's length and "
                     "SHA-256, is synced, then renamed onto the part's name; one found unequal at a restart is named "
                     "as an unfinished copy, never used as the part",
    "INPLACE_HOLD": "MV round 16 M11, X11d (8): InPlace parts are held too; one a sync client deleted is copied back "
                    "into rec-work and its entry continues Staged { CopiedBack } for the same destination",
    "SETASIDE_ANSWER": "V round 16 Minor 2: SetAsideOld's Busy parks PlacementBusy and SourceGone reads the records "
                       "again (v16 dropped the answer)",
    # v18: PLAN 3.9 X11e (the held copy first, a read-back that reaches the drive), V round 17 (v25: the destination
    # claim's fixes are RETIRED below)
    "HOLD": "X11e (B), Brandon's Keep until restart: on Unlisted (and after an unproven read) the local file is held in "
            "held/ until a start on a later boot reads the final back equal (removed: v17, deleted after verified)",
    "HOLD_FIRST": "X11e (B) Z66, state C1: the hold's steps run after the equal read-back and before RecordVerified "
                  "(removed: after it, so a resume between them deletes the local copy)",
    "RELEASE_BOOT": "X11e (B) Z69, (4): the release acts only on a BootRead other than the hold's (removed: at any "
                    "start, the same boot included)",
    "RP_FIX": "V round 17 M3 (a), X11e (5) Z95: RecordPlaced takes the final from the place's own result; a final gone "
              "after the place reads the records again (removed: a stat of the name, a dead end when a cut undid it)",
    "READBACK_ID": "V round 17 M3 (b), Z81, Z95: the read-back judges the final by its own open (length and modified "
                   "time as `placed`, then the hash), never by a stat taken before the post-place sync",
    "SYNC_LINKED": "X11e (5) Z95: LinkUnlink reopens the final by name between the link and the unlink, checks it is "
                   "the target's file and flushes it; a final gone there is linked again, never followed by the unlink",
    "LINK_LEFTOVER": "V round 17 M4, Z95: a nonce name that is a second link to the final is unlinked by name and listed "
                     "in the PlaceRecord (removed: skipped as 'the same file as the final')",
    "KEEP_PLACED_NAME": "V round 17 M6: a raw end's KeepNext journals the path the Placed answer names and the item "
                        "names that path (removed: the Copy step's planned `to`)",
    "RAW_ADOPT_SOUND": "V round 17 M7: an adopt across forms needs the parts' sound in the other file too (every track, "
                       "its duration, a clean decode); video alone parks SoundDiffers for the person, never an adopt",
    "CHANGED_PARK": "X11e (B) Z85: before `verified` a final gone with no target back, or changed after `placed`, parks "
                    "ChangedBeforeCheck with the local copy kept (removed: v17, placed once more)",
    "READ_ERR": "X11e (B) Z80, V round 17 Minor 5: a read error at the read-back is no answer: FolderMissing uncounted "
                "and read again (removed: counted as a failed read-back, placed once more)",
    "COPYBACK_WHOLE": "V round 17 Minor 9: a copy-back whose part is back whole (a cut undid the delete) is deleted by "
                      "name, never named as an unfinished copy",
    "LIST_PLACED": "v18 pick: on Unlisted the PlaceRecord also lists the target renamed onto the final, so a cut "
                   "that undoes the place after the entry closed leaves no unnamed copy (the held copy is the copy)",
    # v19: round 18 (D6 to D9; V round 18 Majors 1, 2, Minors 2, 8, 11; traps M4, m11; MV Minor 1)
    "DEL_IDENTITY": "D7, V round 18 Major 1: a final name in a PlaceRecord carries the identity it had just before its "
                    "delete, and RepeatDeletes deletes it only while that identity still matches (removed: by name, "
                    "which deletes our own next save at that name)",
    "RELEASE_ID": "D7, V round 18 Major 2: the held release calls a later, different final the person's only when "
                  "the read-back's handle shows the identity the HeldRecord holds; else HELD_NOT_WHOLE (removed: by "
                  "time and bytes, which deletes the only copy when another file took the name)",
    "CC_NO_REWRITE": "v19 (the model's find on S35u, power-c; MV round 18 Major 1 item 14): on every kind a CreateCopy "
                     "final that failed its read-back is never written again: named with the unfinished-copy words, "
                     "the next name taken (removed: v18 off the claim, X11c (2)'s rewrite through the handle)",
    # v20: round 19 (E1, E3, E10; M Critical 1, V Major 2, MV Minors 1, 2, V Minor 4)
    "FULL_IDENT": "E1, V round 19 Major 2: a listed or held final's identity is its length, modified time, creation "
                  "time and file id, each compared where both sides have it (removed: the file id alone, CONTRACT "
                  "v19's FileIdentity, which a volume that reuses a freed id for the next create defeats)",
    "CHECKED_BUSY": "E10, V round 19 Minor 4: a DeleteChecked whose DELETE open answers 32 parks PlacementBusy "
                    "uncounted and retries at the push (removed: the caller goes on to the next name, a stray "
                    "placeholder left at the final name)",
    # v21: round 20 (F1 to F4; V Majors 1, 2, 4, Minors 1, 2; MV Major 1, Minors 1, 2; traps M1, M2, m5; M Majors 1 to 4)
    "EQUAL_ONLY": "coordinator 2026-11-25 (after the V v21 fold; Brandon's Keep until restart; v22, H2: the one "
                  "release rule): the held release releases only on an equal read-back; there is no no-byte branch "
                  "(removed, v23 J7: the rule H2 withdrew, v21's no-byte branch: the same file by its id and creation "
                  "time on both sides and a modified time strictly later than placed_mtime released as the person's "
                  "edit, which a FAT slot behind Samba forges, S41f; v22 measured the weaker v20 cleanup rule)",
    "HELD_LATER": "F1: the held release's no-byte branch (the person's edit) needs a modified time strictly later "
                  "than placed_mtime besides held_same_file (removed: the v20 cleanup rule, the same file at another "
                  "length or modified time, which a cut rolling a held final back matches)",
    "SAME_ID": "F1: held_same_file needs the file id on both sides and equal besides the creation time (removed: the "
               "creation time alone, which NTFS tunnels to a new file at the name)",
    "SAME_FILE": "F2: each comparison asks its own question: target_id by same_file_by_id (the id read before the "
                 "data), Placed.id (LIST_PLACED's entry, the W78 judge, Put it back's own torn final) by same_file, "
                 "only a listed delete's repeat by unchanged (removed: E1's every-field form everywhere, against "
                 "identities journaled before the data was written)",
    "TARGET_CREATED": "this fold's find (S39f, power modes): target_id compares the creation time too where both "
                      "sides have one (removed: F2's same_file_by_id, the file id alone, which a volume that frees our "
                      "undone target's id and hands it to another computer's file at the final name matches: that "
                      "file is then replaced or written as ours, P8)",
    "DISP_FALLBACK": "F3: a DeleteChecked whose FileDispositionInfoEx answers 87 (FAT32, exFAT) sets "
                     "FILE_DISPOSITION_INFO on the same handle (removed: the 87 ends the call Io, every push)",
    "DELETE_SETTLE": "F3: a create or no-replace rename onto a name we just deleted or renamed away that meets the "
                     "delete still pending waits and retries inside the call, three times (removed: the first answer "
                     "counts, a needless next name; v20's one retry, CREATE_RETRY, is this fix's first wait)",
    # v22: round 21 (H1, H6, H8; V Major 1, Minors 2, 4; MV Major 2; traps M1, m3; M Minor 1, 3) (v25: the OWN_TORN
    # halves are RETIRED below with Replace::OwnTorn)
    "HELD_NO_COPY": "H6, J9: a Held record whose held file is gone (not found) keeps no copy: its final is still read "
                    "back, equal dropped silently, otherwise told with no copy (HELD_NOT_WHOLE_NO_COPY); the hold's "
                    "resume with neither the local nor the held file rewrites its record copy: false (removed: such a "
                    "record told HELD_NOT_WHOLE or HELD_GONE, 'Snapflare kept its copy', with Put it back over "
                    "nothing)",
    "TARGET_REREAD": "H8 (V round 21 Minor 4), J3: RecordRenaming journals the target's identity re-read after "
                     "SyncTarget and the renaming resume compares it by same_file (v23, J3: its CreateCopy half, the "
                     "final's identity journaled again after its first CopyData, is retired: under the claim that "
                     "final is never continued, Z63) (removed: v21's target_id read at length 0 before the data, which "
                     "a share whose creation time moves at the first write never matches: our own target not ours)",
    "NET_CREATED": "H8 (M round 21 Minor 3): on Network same_file is false unless both sides have a creation time "
                   "(removed: the file id alone there, which a FAT-backed Samba share hands to another computer's file "
                   "after a remount or a freed slot)",
    # (v23's CLAIM_PASS, GONE_LISTED and OWN_BEAT_LIST are RETIRED below with the claim, v25)
}

# fixes that v15 and v16 retire (the protocol they guarded is gone), each with its one line; the sweep no longer runs
RETIRED = {
    "TRUNCATE": "removed by v15 O11: Legacy and its fragmented work file go, so no part is cut to frag_end",
    "CONTENT_ID": "removed by v15 work rule: no composite volume holds a part or a placeholder (InPlace volumes keep "
                  "stable ids; a Staged destination gets no placeholder), and SOURCE_HEAD judges a staged target",
    "TARGET": "removed by v16 X11c (A): every attempt writes a fresh `named` with a new nonce target, which clears the "
              "old target id (V133's redo with a stale id has no target to act on)",
    "SOURCE_HEAD": "removed by v16 X11c (A): no head ownership; a nonce target is ours by its name, a placed final by "
                   "its id or its whole-file SHA-256 (SHA_OWN), so a redo whose bytes differ (V round 15 M5) owns "
                   "nothing by content",
    "KEEP_SOURCE": "removed by v16 X11c (A): backups replace kept sources (BACKUP), with no boot id and no write-back",
    "BACKUP": "removed by v17 X11d (B), Brandon's no backups: the read-back and `verified` (VERIFY) decide when the "
              "local file goes",
    "NO_WRITEBACK": "removed by v17 X11d (B): no backup exists to write from; after `verified` nothing of ours writes "
                    "to the final at all (P19)",
    "CHECK_FIRST": "removed by v17 X11d (B): no backup has a life to end",
    "TOLD_KEEP": "removed by v17 X11d (B): no backup is told or kept",
    "TAKEN_WAIT": "removed by v18 X11e (C): the destination claim replaces the bounded waits for another copy's target, "
                  "its retry length and the newer-target tie-break by server creation time (V round 17 M2, M5, M9, "
                  "Minors 7, 8)",
    "CREATE_RETRY": "retired by v21 (F3): DELETE_SETTLE's bounded backoff over creates and renames replaces v20's one "
                    "retry of a create after our own delete (its P29 was the adversary's own flag; P29 now judges "
                    "the outcome)",
    "OWN_TORN": "split by v23 (J6) into OWN_TORN_KIND, OWN_TORN_ID, OWN_TORN_CTIME, OWN_TORN_TIME and "
                "OWN_TORN_CONTENT, each removed alone on the shape its half needs (v22 removed H1's rule as one block)",
    # v25 (PLAN 3.9 X11l, decision 109; STRIP-DECISIONS.md S1, Brandon 2026-11-26 "Strip them"): the destination claim
    # is gone on every kind, so every fix of its protocol is retired; two copies placing at once meet the ordinary
    # rules (the exclusive create, the no-replace rename, Taken and the judge), and the worst case is a duplicate at
    # the next free name, which P11 allows across two copies
    "CLAIM": "retired by v25 (X11l, S1): no destination claim on any kind (the v17 placement less TAKEN_WAIT)",
    "CLAIM_RESUME": "retired by v25 (X11l, S1): no claim to resume",
    "CLAIM_REREAD": "retired by v25 (X11l, S1): no claim to read again",
    "CLAIM_STALE": "retired by v25 (X11l, S1): no claim beat to go stale, no AnotherCopy park",
    "CLAIM_SETTLE": "retired by v25 (X11l, S1): no claim create to settle",
    "BEAT_FLUSH": "retired by v25 (X11l, S1): no beat",
    "LOST_HANDLE_JUDGE": "retired by v25 (X11l, S1): it judged the stem series before a claim was made again",
    "CLAIM_DEL_OWN": "retired by v25 (X11l, S1): no claim to delete",
    "BEAT_OWN_FIRST": "retired by v25 (X11l, S1): no beat, no claim_own",
    "CLAIM_KEEP": "retired by v25 (X11l, S1): no claim_own or claim_watch",
    "CLAIM_LIST": "retired by v25 (X11l, S1): no ListedClaim",
    "CLAIM_PASS": "retired by v25 (X11l, S1): no ListedClaim waits, so no scheduled pass (Deadline::ClaimPass)",
    "GONE_LISTED": "retired by v25 (X11l, S1): no claim release",
    "OWN_BEAT_LIST": "retired by v25 (X11l, S1): no claim release",
    # v25 (X11l, S2): Put it back always places the held copy at the next free name, so Replace::OwnTorn and its
    # five halves go
    "OWN_TORN_KIND": "retired by v25 (X11l, S2): no Replace::OwnTorn",
    "OWN_TORN_ID": "retired by v25 (X11l, S2): no Replace::OwnTorn",
    "OWN_TORN_CTIME": "retired by v25 (X11l, S2): no Replace::OwnTorn",
    "OWN_TORN_TIME": "retired by v25 (X11l, S2): no Replace::OwnTorn",
    "OWN_TORN_CONTENT": "retired by v25 (X11l, S2): no Replace::OwnTorn",
}

# v19 (D9, round 18's ten zero-removal fixes): under the Windows profile two retire (each 0 with the shape its case
# needs), six do not apply (their protocol is Linux and macOS only), and one stays a mechanism, not a removable fix
WIN_RETIRED = {
    "BUSY_CLAIM": "retired on Windows by v19 (D9): it answered only SHARE_CLAIM's claim rename; with N10w (a holder busy "
                  "for a whole push at that rename) 0 of 10,001 in every mode; a later busy rename answers through "
                  "MOVE_ANSWER",
    "SHARE_CLAIM": "retired on Windows by v20 (E6; V round 19 Major 1, MV Major 3, traps M1, M Major 4 (c)): "
                   "CONTRACT.md's NOT_ON_WINDOWS holds ClaimShared, so V's recovery never takes it on Windows; 0 of "
                   "65,154 runs without it (--os windows --sample 8, every Windows shape); D9's case for it (a "
                   "portable copy on a NAS share with a cloned state) is M's duty 9 NewExe claim, with PartSweep "
                   "the Windows callers of state::claim_shared",
    # v22 (H2; round 21 V Minor 3, traps M2, MV Major 1): the no-byte branch's guards, withdrawn by EQUAL_ONLY. With
    # EQUAL_ONLY in the profile each was 0 when removed (traps round 21: the ten held shapes, sample 8, 7,974 runs each,
    # the three together 0), so no guard showed its finding alone; their code went with held_same_file, and on the
    # frozen profile each is a name only until that slice opens
    "HELD_LATER": "withdrawn by EQUAL_ONLY (v22, H2): it guarded the no-byte branch's 'strictly later' test",
    "SAME_ID": "withdrawn by EQUAL_ONLY (v22, H2): it guarded held_same_file's file id half",
    "RELEASE_ID": "withdrawn by EQUAL_ONLY (v22, H2): it guarded the v18 and v19 person's-edit release by identity",
}
# (v20, E6: the v19 comment below is history; SHARE_CLAIM is in WIN_RETIRED above and ClaimShared in WIN_UNREACHED)
# v19 (D9): SHARE_CLAIM stays on Windows (CONTRACT.md's RUN_ORDER keeps ClaimShared there): 0 when removed on every V
# shape (the block copy, the copied folder, two entries, N10, N10w: 0 of 18,047), because D9's case for it (a portable
# copy on a NAS share with a cloned state) is M's duty 9 NewExe claim, which this model does not hold; its retirement
# on Windows is the coordinator's (CHECK-DELTA-r18-V.md, Contract requests)
WIN_NA = {"DEL_RENAME", "DEL_BACK_SYNC", "DEL_SWEEP_BACK", "SYNC_LINKED", "LINK_SYNC", "LINK_LEFTOVER"}
KEPT = {"NONCE": "v19 (D9): 0 when removed, also with S54 (a dead client's durable handle on the old target, 0 of "
                 "29,091 in every mode): the fresh nonce name per attempt is the contract's target form (W44's split "
                 "clone relies on it), never a toggle the build carries; the removal sweep skips it"}

# steps and shapes v15 and v16 remove, each with its one line
REMOVED_STEPS = {
    "RecordFragEnd": "removed by v15 O11: no Legacy fragmented work file, so no box walk's end to journal",
    "KeepTruncate": "removed by v15 O11: no Legacy part to cut before its Move",
    "RecordRoomDeletes": "removed by v15 work rule: a copy runs only from the local work folder to another volume, "
                         "so deleting parts frees no room where the copy writes",
    "RoomDelete": "removed by v15 work rule: as RecordRoomDeletes",
    "RecordCopying": "removed by v16 X11c (A): it is PlaceLog's `named` (RecordNamed)",
    "ClearTargetId": "removed by v16 X11c (A): a fresh `named` clears the old target id (TARGET retired)",
    "RecordCopied": "removed by v16 X11c (A): it is PlaceLog's `placed` (RecordPlaced)",
    "RecordHeldBoot": "removed by v16 X11c (A): no kept source waits on a boot (KEEP_SOURCE retired)",
    "KeepCopyStart": "removed by v16 X11c (A): a raw end's Copy step runs the one place_staged (RecordNamed)",
    "KeepCreate": "removed by v16 X11c (A): as KeepCopyStart (CreateTarget)",
    "KeepRecordId": "removed by v16 X11c (A): as KeepCopyStart (RecordTargetId)",
    "KeepCopyData": "removed by v16 X11c (A): as KeepCopyStart (CopyData, SyncTarget)",
    "KeepPlace": "removed by v16 X11c (A): as KeepCopyStart (PlaceTarget)",
    "KeepDeleteTo": "removed by v16 X11c (A): as KeepCopyStart (DeleteTarget)",
    "KeepBackup": "removed by v17 X11d (B): no backups; the local file is deleted after `verified` (DeleteSource)",
    "WriteBackupRecord": "removed by v17 X11d (B): no BackupRecord; a placement's deleted names are in its PlaceRecord "
                         "(WritePlaceRecord)",
    "CheckBackup": "removed by v17 X11d (B): the read-back at placement (ReadBack) replaces the start-time check",
    "NoticeBackup": "removed by v17 X11d (B): no backup notice; an unconfirmed final parks NotConfirmed",
    "RecordBackupChecked": "removed by v17 X11d (B): as CheckBackup",
    "DeleteBackup": "removed by v17 X11d (B): no backup to delete",
    "DropBackupRecord": "removed by v17 X11d (B): a PlaceRecord is dropped by the RepeatDeletes pass",
}
REMOVED_SHAPES = {
    "two copied short of room": "work rule: no copy on the parts' own volume; S2 stages onto a copy-only destination",
    "copy, source gone at restart": "work rule: replaced by S3 (the local source gone at a restart)",
    "rule (b): one piece vanishes": "work rule: room deletes go; S4 wipes the work files instead",
    "rule (b): middle of three vanishes": "work rule: as above; S5",
    "raw MKV on a copy volume (Keeping Copy)": "work rule: raw parts are copied only from W/; S6",
    "Keeping Copy, source gone at restart": "work rule: S7",
    "N5 copy with room, source gone mid-copy": "work rule: S8",
    "N6 raw MKV of two parts on a copy volume": "work rule: S9",
    "two machines on a copy volume": "work rule: S10 (a copy-only share, names taken by another machine)",
    "composite identity, no birth time": "work rule: no composite volume holds a part; S1 and S2 stage onto one",
    "Legacy fragmented, finished": "O11: no Legacy profile",
    "Legacy fragmented, kept raw": "O11: no Legacy profile",
    "bad input crashes every recovery": "v15 work rule (V round 15 Minor 7: the line v15 left out): its in-place "
                                        "copy form went; S15 is its Staged form",
    "S14 staged onto a FAT or FUSE drive (no proven sync)": "removed by v16 X11c (A) and (1): built-in FAT is Local "
                                                            "and InPlace (S14a), FUSE is Virtual and Staged with a "
                                                            "backup (S14b)",
    "S29 backup: the stick absent at the checks": "removed by v17 X11d (B): it tested only the backup check on an "
                                                  "absent stick (CHECK_FIRST); the read-back runs at placement, while "
                                                  "the stick is there",
    "S36 backup: the final deleted a week later, after a check": "removed by v17 X11d (B): it tested only TOLD_KEEP; "
                                                                 "the person's delete after `verified` is S27",
    "S1f staged onto an SMB share, a beat's reply fails after its write lands": "removed by v25 (X11l, S1): it tested "
                                                                                "only the claim's beat; no beat is "
                                                                                "left (S1 is the same share)",
}
# shapes kept under another name (V round 15 Minor 7: renames are not removals)
RENAMED_SHAPES = {
    "two machines: names taken by the other": "names taken on another computer (removable drive) (v15: no other "
                                              "machine reaches an InPlace folder while we run)",
    "a VM clone recovers beside us": "a block copy of the state folder recovers after us (v15); on a Staged share "
                                     "the clone beside us is S24 again (v16, V round 15 M11)",
    "S2 staged onto a copy-only destination": "S2 staged onto NFS (LinkUnlink) (v16, V round 15 M6)",
    "S10 staged onto a copy-only share, names taken": "S10 staged onto NFS (LinkUnlink), names taken (v16)",
    "S14b staged onto a FUSE stick (Virtual), a backup": "S14b staged onto a FUSE stick (Virtual), read back (v17)",
    "S26 backup: the final moved by the person": "S26 the final moved by the person after verified (v17)",
    "S27 backup: the final deleted by the person": "S27 the final deleted by the person after verified (v17)",
    "S28 backup: the final edited by the person": "S28 the final edited by the person after verified (v17)",
    # v25 (X11l, S1): the dying and sleeping clones stay; their Save anyway went with the claim
    "S53 the clone dies holding the claim; Save anyway": "S53 the clone at twice our speed dies mid-run (v25)",
    "S53c the clone dies holding the claim on CreateCopy; Save anyway": "S53c S53 on a CreateCopy share (Samba over "
                                                                        "ext4) (v25)",
    "S53s S53c, the clone sleeps holding the claim and wakes": "S53s S53c, the clone sleeps and wakes (v25)",
}

PAIRS = ["REV+ORDER", "CLAIM_ALL+TOKEN_NAMES", "DEL_BACK_SYNC+DEL_SWEEP_BACK",
         # (v25, X11l: v19's claim pairs and v23's Replace::OwnTorn pairs went with their fixes)
         # v23 (J3; traps round 22 m5): TARGET_REREAD's Rename half and NET_CREATED stay as named second guards, so
         # each is removed with the guard it stands behind
         "TARGET_REREAD+SHA_OWN", "TARGET_REREAD+CC_OWN", "NET_CREATED+TARGET_REREAD", "NET_CREATED+CC_OWN"]

RANK = {"Recording": -1, "Remuxing": 0, "Placing": 1, "Copying": 2, "Keeping": 4, "Renamed": 5, "LeftAlone": 6}

# v16 (V round 15 M5): the finish's bytes vary across builds (MP4 carries the Lavf version string); a run's build
BUILD = {"A": 1, "B": 1, "C": 2, "D": 2, "E": 3, "F": 3, "G": 4, "H": 4, "X": 4, "Z": 4, "K": 5, "L": 5, "N": 5,
         "Q": 5, "?": 0}
MAX_FILE = 15                       # a FAT32 destination's largest file in model units (a part is 10, two are 20)
NEXT_CAP = {"Rename": "LinkUnlink", "LinkUnlink": "CreateCopy", "CreateCopy": None}

QUALITY = {"full": 2, "partial": 1, "torn": 1}   # what a file holds of a part's frames (short: none)


class Piece:
    def __init__(self, kind="frames", parts=1, fail=None, vanish=None, gif=False, gif_fail=False, no_room=False,
                 big=False, direct=False):
        self.kind = kind            # frames | short (video under one frame) | noframes
        self.parts = parts
        self.fail = fail            # None | once (fails once, the stuck child holds its part) | always | m1 (v18:
                                    #   always on this machine, never on the clone: another copy finishes it)
        self.vanish = vanish        # None | wipe | wipe_new | wipe_copied | restart | place | copy | restart_keep
                                    #   | restart_move | wipe_live (rec-work wiped while run A lives: M20)
                                    #   | move_live (v20, W83: gone inside KeepMove, after the hold's close)
        self.gif, self.gif_fail, self.no_room = gif, gif_fail, no_room
        self.big = big              # v16: its finished file is over a FAT32 destination's max_file (V round 15 M9)
        self.direct = direct        # v16: a macOS screencapture Direct entry, its part the finished .mov (MV M15)


class Shape:
    def __init__(self, name, pieces, pieces2=None, birth=True, panic=False, survivor=False, foreign=False,
                 clone=None, plants=False, press=False, away=False, quits=(), poison=None, new=False, link=False,
                 pieces3=None, staged=False, dkind="Local", cap="Rename", unsup=(), same_volume=False, cloud=False,
                 dcomp=None, fat=False, race=(), busy=(), removable=False, swap=False, person=None, stick=False,
                 failsync=(), speed=(1, 1), die=False, prealloc=False, unproven=False, person_early=None,
                 rb_error=False, sound_differs=False, shared_rng=False, click=None, busy_push=(), durable=False,
                 long_copy=False, reuse_id=False, tunnel=False, reuse_ctime=False, rb_bad=False,
                 click_now=None, ctime_moves=False, forge=False, index_id=False):
        self.name, self.pieces, self.pieces2, self.link, self.pieces3 = name, pieces, pieces2, link, pieces3
        self.birth, self.panic = birth, panic
        self.survivor, self.foreign, self.clone, self.plants = survivor, foreign, clone, plants
        self.press, self.away, self.quits, self.poison, self.new = press, away, quits, poison, new
        # v16 (X11c (1)): the destination's kind by driver, its capability, and where the work files are
        self.staged, self.dkind, self.cap, self.unsup = staged, dkind, cap, unsup
        self.same_volume, self.cloud, self.fat = same_volume, cloud, fat
        self.dcomp = dcomp if dcomp is not None else (dkind in ("Network", "Virtual") or fat)
        self.dunproven = staged and dkind in ("Virtual", "Unlisted")   # syncs that prove nothing
        self.network = staged and dkind == "Network"
        self.race, self.busy, self.removable = race, busy, removable   # adversaries inside our steps
        self.swap, self.person, self.stick, self.failsync = swap, person, stick, failsync
        # v17 (V round 16 M1): the VM clone's speed against ours (clone steps, our steps) and its death mid-run
        # (plan[1] is then the clone's crash point, after which it never runs again); a copy that sets the target's
        # length first (V round 16 Minor 12)
        self.speed, self.die, self.prealloc = speed, die, prealloc
        # v18 (X11e): a read-back route that cannot prove it bypassed this computer's cache (the held path, HeldWhy::
        # UnprovenRead); the person before `verified` (Z85); a read error at the first read-back (Z80); a clone of an
        # older build whose finish maps the sound differently (V round 17 M7); a live clone split during run A
        # (clone "split") drawing the same random stream (no VM generation id reseed, Z63); the person's click on a
        # parked or told entry at the start a week later (try_again, put_back, delete_copy; v25: save_anyway went with
        # the claim)
        self.unproven, self.person_early, self.rb_error = unproven, person_early, rb_error
        self.sound_differs, self.shared_rng, self.click = sound_differs, shared_rng, click
        # v19 (D9): a holder busy for a whole push at these steps (BUSY_CLAIM's case: Defender or an indexer holding a
        # dead run's part through our claim rename); a dead client's SMB durable handle on our target and claim after
        # our own cut, answering 32 for a few pushes (NONCE's case, M round 18's shape)
        self.busy_push, self.durable = busy_push, durable
        self.long_copy = long_copy  # v19 (S24L): a long copy (64 chunks) beside a VM clone
        # v20 (E1): the destination volume hands a freed file id to its next create (Samba over ext4, Ext4Fsd)
        self.reuse_id = reuse_id
        # v21 (F1): a new file at a name another just left takes its creation time (NTFS tunnelling, S39t); a FAT slot
        # behind Samba hands its freed id with the freed file's times to the next create (S41r); (F4) the read-back
        # reads other bytes until the person acts (S45t to S45w), the person's pick in the same run that parked
        self.tunnel, self.reuse_ctime, self.rb_bad, self.click_now = tunnel, reuse_ctime, rb_bad, click_now
        self.ctime_moves = ctime_moves  # v22 (H8): the share stamps a new creation time at a file's first write
        # v23 (J7): the FAT slot's new file carries its own, later modified time (S41f: HELD_FORGE as a standing shape)
        self.forge = forge
        # v23 (J6): the volume answers no FileIdInfo, so its id is the 64-bit index fallback (stable while the file
        # stays in its slot, handed to the next file in a freed slot): never a real id (S41u)
        self.index_id = index_id
        # (v25, X11l: X11e (C) Z53's `claim` kind flag is gone with the destination claim)
        self.held_kind = staged and (dkind == "Unlisted" or unproven)            # X11e (B) Z66, Z75


P = Piece
SHAPES = [
    Shape("one piece of two parts", [P(parts=2)]),
    Shape("two pieces", [P(), P()]),
    Shape("three pieces", [P(), P(parts=2), P()]),
    Shape("empty first piece", [P("noframes"), P()]),
    Shape("empty last piece", [P(), P("short")]),
    Shape("all empty, one short", [P("noframes"), P("short")]),
    Shape("all empty, no frames", [P("noframes"), P("noframes")]),
    Shape("checked part vanishes, parts kept", [P(vanish="place"), P()]),
    Shape("undeleted retry (stuck child)", [P(fail="once"), P()]),
    Shape("raw MKV second piece (Keeping Move)", [P(), P(fail="always")]),
    Shape("two pieces, no birth time", [P(), P()], birth=False),
    Shape("panic after the closing write", [P()], panic=True),
    # v14: round 13's shapes and M v14's (those the work rule keeps)
    Shape("N1 raw MKV of two parts (Keeping Move)", [P(parts=2, fail="always")], new=True),
    Shape("N4 two pieces each lose their checked part", [P(vanish="place"), P(vanish="place")], new=True),
    Shape("N7 Keeping Move, source gone at restart", [P(fail="always", vanish="restart_move")], new=True),
    Shape("two entries, the writer still live", [P(), P()], pieces2=[P()], pieces3=[P()], survivor=True, new=True),
    Shape("a survivor still writing the last part", [P(parts=2)], survivor=True, new=True),
    Shape("names taken on another computer (removable drive)", [P(), P(), P(fail="always")], foreign=True,
          new=True),
    Shape("a block copy of the state folder recovers after us", [P(), P()], pieces2=[P()], clone="clone",
          new=True),
    Shape("a copied state folder", [P(), P()], clone="copied", new=True),
    Shape("claim listing: set-aside, temp, newer version", [P()], plants=True, new=True),
    Shape("a press before recovery's merge", [P(), P()], press=True, new=True),
    Shape("the recordings volume away at restart", [P(), P()], away=True, new=True),
    Shape("a link-only volume: link, then unlink", [P(), P(fail="always")], link=True, birth=False, new=True),
    Shape("Quit now twice during the finish", [P(), P()], quits=("journal", "store"), new=True),
    Shape("a crash in each piece of three", [P(), P(), P()], poison=("RecordRenamed", "piece"), new=True),
    Shape("every send crashes four times", [P()], poison=("SendAnswer", 4), new=True),
    Shape("GIF placed", [P(gif=True)], new=True),
    Shape("GIF fails, kept as MP4", [P(gif=True, gif_fail=True)], new=True),
    Shape("no room: the free-space end", [P(parts=2, no_room=True)], new=True),
    # v15 InPlace: adversaries inside our steps (V round 14 C1, M11) and the removable drive
    Shape("N8 a name taken inside MovePart", [P(), P()], race=("MovePart",), new=True),
    Shape("N9 a name taken inside KeepMove", [P(), P(parts=2, fail="always")], race=("KeepMove",), new=True),
    Shape("N10 busy moves (MovePart, KeepMove, a claim)", [P(), P(fail="always")],
          busy=("MovePart", "KeepMove", "ClaimShared"), new=True),
    Shape("N11 a placeholder swapped inside its delete", [P(), P()], race=("DeletePlaceholder",), new=True),
    Shape("N12 a removable drive unplugged, plugged back", [P(), P(fail="always")], removable=True, new=True),
    # Staged: M's files::place_staged onto the destination (v16: X11c (2); kinds and capabilities by X11c (1))
    Shape("S1 staged onto an SMB share (Rename), two parts", [P(parts=2)], staged=True, dkind="Network", new=True),
    Shape("S2 staged onto NFS (LinkUnlink)", [P(), P()], staged=True, dkind="Network", cap="LinkUnlink", new=True),
    Shape("S3 staged, the local source gone at restart", [P(vanish="restart")], staged=True, dkind="Network",
          new=True),
    Shape("S4 staged: rule (b), the work files wiped", [P(vanish="wipe_new")], staged=True, dkind="Network",
          new=True),
    Shape("S5 staged: rule (b), middle of three wiped", [P(), P(vanish="wipe"), P()], staged=True,
          dkind="Virtual", cap="CreateCopy", new=True),
    Shape("S6 staged raw MKV onto a CreateCopy destination", [P(fail="always")], staged=True, dkind="Virtual",
          cap="CreateCopy", new=True),
    Shape("S7 staged Keeping Copy, source gone at restart", [P(fail="always", vanish="restart_keep")],
          staged=True, dkind="Unlisted", cap="CreateCopy", new=True),
    Shape("S8 staged, the local source gone mid-copy", [P(vanish="copy")], staged=True, dkind="Network", new=True),
    Shape("S9 staged raw MKV of two parts onto NFS", [P(parts=2, fail="always")], staged=True, dkind="Network",
          cap="LinkUnlink", new=True),
    Shape("S10 staged onto NFS, names taken", [P(), P(fail="always")], staged=True, dkind="Network",
          cap="LinkUnlink", foreign=True, new=True),
    Shape("S11 a cloud folder on the work volume, names synced down", [P(), P(fail="always")], staged=True,
          cloud=True, same_volume=True, race=("PlaceTarget",), foreign=True, new=True),
    Shape("S12 staged, the share offline at the restart", [P(), P()], staged=True, dkind="Network", away=True,
          new=True),
    Shape("S13 staged: busy target renames", [P(), P(fail="always")], staged=True, dkind="Network",
          busy=("PlaceTarget",), new=True),
    Shape("S14a a built-in FAT stick (InPlace, ids renumbered)", [P(), P(fail="always")], fat=True, new=True),
    Shape("S14b staged onto a FUSE stick (Virtual), read back", [P(), P(fail="always")], staged=True,
          dkind="Virtual", new=True),
    Shape("S15 staged: bad input crashes every recovery", [P(vanish="restart")], staged=True, dkind="Virtual",
          cap="CreateCopy", poison=("CheckTarget", 99), new=True),
    Shape("S16 staged GIF onto a share", [P(gif=True)], staged=True, dkind="Network", new=True),
    Shape("S17 staged: the work files wiped after the copy", [P(vanish="wipe_copied")], staged=True,
          dkind="Network", new=True),
    # v16: X11c (2) and (3), V round 15 M1, M2, M4, M5, M9, M11, interface M15, M20
    Shape("S18 a cloud folder on another volume (the Local sync form)", [P()], staged=True, cloud=True, new=True),
    Shape("S19 staged: Rename and LinkUnlink Unsupported at run time", [P(), P(fail="always")], staged=True,
          dkind="Network", unsup=("Rename", "LinkUnlink"), new=True),
    Shape("S20 same volume: the rename Unsupported, the copy form", [P()], staged=True, cloud=True,
          same_volume=True, unsup=("Rename",), new=True),
    Shape("S21 staged onto NFS, a name taken inside the link", [P(), P(fail="always")], staged=True,
          dkind="Network", cap="LinkUnlink", race=("PlaceTarget",), new=True),
    Shape("S22 staged: a failed post-place sync", [P()], staged=True, dkind="Network", failsync=("PostPlaceSync",),
          busy=("SetAsideOld",), new=True),
    Shape("S23 staged: another drive under the same letter", [P(), P()], staged=True, dkind="Unlisted", swap=True,
          new=True),
    Shape("S24 staged: a VM clone beside us on the share", [P(), P()], staged=True, dkind="Network",
          clone="concurrent", new=True),
    Shape("S24h staged: the VM clone at half our speed", [P(), P()], staged=True, dkind="Network",
          clone="concurrent", speed=(1, 2), new=True),
    Shape("S24d staged: the VM clone at twice our speed", [P(), P()], staged=True, dkind="Network",
          clone="concurrent", speed=(2, 1), new=True),
    Shape("S24x staged: the VM clone dies mid-run", [P(), P()], staged=True, dkind="Network", clone="concurrent",
          die=True, new=True),
    Shape("S25 staged: a block copy recovers after us (own rec-work)", [P(), P()], staged=True, dkind="Network",
          clone="clone", new=True),
    Shape("S26 the final moved by the person after verified", [P()], staged=True, dkind="Network", person="moved",
          new=True),
    Shape("S27 the final deleted by the person after verified", [P()], staged=True, dkind="Virtual",
          person="deleted", new=True),
    Shape("S28 the final edited by the person after verified", [P()], staged=True, dkind="Network",
          person="edited", new=True),
    Shape("S30 FAT32: a piece over max_file split (InPlace)", [P(parts=2, big=True), P()], fat=True, new=True),
    Shape("S31 FAT32 under a synced folder: TooLarge, split", [P(parts=2, big=True)], staged=True, cloud=True,
          fat=True, new=True),
    Shape("S32 a screencapture Direct entry (InPlace)", [P(direct=True), P()], new=True),
    Shape("S33 a screencapture Direct entry (Staged)", [P(direct=True)], staged=True, dkind="Network", new=True),
    Shape("S34 staged: rec-work wiped while the run lives", [P(parts=2, vanish="wipe_live")], staged=True,
          dkind="Network", new=True),
    # (added after the first sweep: CC_OWN measured 0 with no other maker at a CreateCopy final)
    Shape("S35 staged CreateCopy onto a share, names taken", [P(), P(fail="always")], staged=True, dkind="Network",
          cap="CreateCopy", foreign=True, new=True),
    # v17: an InPlace part a two-way sync client deletes while the run lives (Linux; MV round 16 M11), and a copy
    # that sets the target's length first, its work files wiped before its sync, on a Local cloud folder with no
    # read-back, so only DIGEST's SHA-256 tells the torn target (V round 16 Minor 12)
    Shape("S37 InPlace: a sync client deletes live parts (Linux)", [P(parts=2, vanish="wipe_live"), P()], new=True),
    Shape("S38 a cloud folder: a preallocating copy, the work files wiped", [P(vanish="wipe_copied")], staged=True,
          cloud=True, prealloc=True, new=True),
    # v18 (PLAN X11e (B), V round 17 M1: its X12, X13): the held copy on Unlisted, released only on a later boot after
    # an equal read-back; the person's Put it back and Delete copy on a told copy; the held path after an unproven read
    Shape("S39 staged onto Unlisted (Rename), two pieces, held", [P(), P()], staged=True, dkind="Unlisted",
          click="put_back", new=True),
    Shape("S40 staged raw MKV of two parts onto Unlisted, held", [P(parts=2, fail="always")], staged=True,
          dkind="Unlisted", click="delete_copy", new=True),
    Shape("S41 staged onto SMB, the read-back unproven (held)", [P()], staged=True, dkind="Network", unproven=True,
          new=True),
    # v18 (X11e (B) Z85, (10) 6): the person moves, deletes or edits the final between RecordPlaced and RecordVerified
    Shape("S42 the final moved by the person before verified", [P()], staged=True, dkind="Network",
          person_early="moved", new=True),
    Shape("S43 the final deleted by the person before verified", [P()], staged=True, dkind="Virtual",
          person_early="deleted", new=True),
    Shape("S44 the final edited by the person before verified", [P()], staged=True, dkind="Network",
          person_early="edited", new=True),
    # v18 (Z80, Z82): a read error at the read-back; the person's Try again on a NotConfirmed park (S15's form)
    Shape("S45 staged: a read error at the read-back", [P()], staged=True, dkind="Network", rb_error=True, new=True),
    Shape("S46 S15 with the person's Try again", [P(vanish="restart")], staged=True, dkind="Virtual",
          cap="CreateCopy", poison=("CheckTarget", 99), click="try_again", new=True),
    # v18 (X11e (C), (10) 2): the claim against a VM clone beside us on CreateCopy (V round 17 X1 to X3), NFS (X4 to
    # X6) and the replace window of a failed post-place sync (X14 to X16), each at 1:1, 1:2, 2:1 and dying mid-run
    Shape("S47 CreateCopy share: a VM clone beside us", [P(), P()], staged=True, dkind="Network", cap="CreateCopy",
          clone="concurrent", new=True),
    Shape("S47h CreateCopy share: the clone at half our speed", [P(), P()], staged=True, dkind="Network",
          cap="CreateCopy", clone="concurrent", speed=(1, 2), new=True),
    Shape("S47d CreateCopy share: the clone at twice our speed", [P(), P()], staged=True, dkind="Network",
          cap="CreateCopy", clone="concurrent", speed=(2, 1), new=True),
    Shape("S47x CreateCopy share: the clone dies mid-run", [P(), P()], staged=True, dkind="Network", cap="CreateCopy",
          clone="concurrent", die=True, new=True),
    Shape("S48 NFS: a VM clone beside us", [P(), P()], staged=True, dkind="Network", cap="LinkUnlink",
          clone="concurrent", new=True),
    Shape("S48h NFS: the clone at half our speed", [P(), P()], staged=True, dkind="Network", cap="LinkUnlink",
          clone="concurrent", speed=(1, 2), new=True),
    Shape("S48d NFS: the clone at twice our speed", [P(), P()], staged=True, dkind="Network", cap="LinkUnlink",
          clone="concurrent", speed=(2, 1), new=True),
    Shape("S48x NFS: the clone dies mid-run", [P(), P()], staged=True, dkind="Network", cap="LinkUnlink",
          clone="concurrent", die=True, new=True),
    Shape("S49 replace window: a clone beside a failed post-place sync", [P()], staged=True, dkind="Network",
          failsync=("PostPlaceSync",), clone="concurrent", new=True),
    Shape("S49h replace window: the clone at half our speed", [P()], staged=True, dkind="Network",
          failsync=("PostPlaceSync",), clone="concurrent", speed=(1, 2), new=True),
    Shape("S49d replace window: the clone at twice our speed", [P()], staged=True, dkind="Network",
          failsync=("PostPlaceSync",), clone="concurrent", speed=(2, 1), new=True),
    Shape("S49x replace window: the clone dies mid-run", [P()], staged=True, dkind="Network",
          failsync=("PostPlaceSync",), clone="concurrent", die=True, new=True),
    # v18 (Z63): a live VM clone split from run A, its own random stream, then the same stream as ours
    Shape("S50 a live VM clone split from run A", [P(), P()], staged=True, dkind="Network", clone="split", new=True),
    Shape("S50r a live split clone drawing our random stream", [P(), P()], staged=True, dkind="Network",
          clone="split", shared_rng=True, new=True),
    # v18 (V round 17 M7, M6, Minor 6): a clone of an older build whose finish maps the sound differently, while our
    # finish fails; V round 17's X7 (a clone at 1:2 with a raw piece); a clone at twice our speed that dies mid-run
    # (v25: v18's stale claim and Save anyway went with the claim; S53, S53c and S53s keep their clones)
    Shape("S51 a clone of another build finishes, its sound differs", [P(fail="m1")], staged=True, dkind="Network",
          clone="concurrent", sound_differs=True, new=True),
    Shape("S52 a clone at half our speed, a raw second piece", [P(), P(fail="always")], staged=True,
          dkind="Network", clone="concurrent", speed=(1, 2), new=True),
    Shape("S53 the clone at twice our speed dies mid-run", [P()], staged=True, dkind="Network",
          clone="concurrent", die=True, speed=(2, 1), new=True),
    # v19 (round 18, D7 to D9): S53 on a CreateCopy share (V round 18 Major 1); the held shapes with names taken on
    # another computer (Major 2); CreateCopy onto Unlisted, names taken (Minor 4, CC_OWN's case); the clone that
    # sleeps instead of dying (Minor 8); a holder busy for a whole push at the journal claim rename (BUSY_CLAIM's
    # case); a dead client's durable handle on our target (NONCE's case)
    # (v20, E1: S53c's share is Samba over ext4, inode ids that survive a reconnect and that the next create reuses)
    Shape("S53c S53 on a CreateCopy share (Samba over ext4)", [P()], staged=True, dkind="Network",
          cap="CreateCopy", clone="concurrent", die=True, speed=(2, 1), new=True, dcomp=False, reuse_id=True),
    Shape("S53s S53c, the clone sleeps and wakes", [P()], staged=True, dkind="Network",
          cap="CreateCopy", clone="concurrent", die="stall", speed=(2, 1), new=True),
    Shape("S39f S39 with names taken on another computer", [P(), P()], staged=True, dkind="Unlisted",
          click="put_back", foreign=True, new=True, reuse_id=True),
    Shape("S35u staged CreateCopy onto Unlisted, names taken", [P(), P(fail="always")], staged=True,
          dkind="Unlisted", cap="CreateCopy", foreign=True, new=True),
    Shape("N10w a holder busy for a whole push at the claim rename", [P(), P(fail="always")],
          busy_push=("ClaimShared",), new=True),
    Shape("S54 a power cut holding the target: a durable handle answers 32", [P(), P()], staged=True,
          dkind="Network", durable=True, new=True),
    # v19: a VM clone beside a long copy (v25: kept as a clone shape; its v19 case, the unflushed beat, went with the
    # claim)
    Shape("S24L a VM clone beside us, a long copy", [P()], staged=True, dkind="Network", clone="concurrent",
          long_copy=True, new=True),
    # v20 (round 19, E10): a holder busy for a whole push at the placeholder's DeleteChecked (V Minor 4, CHECKED_BUSY's
    # case); an InPlace part gone between the hold's close and KeepMove's DELETE open (V Minor 8, W83's Windows shape)
    # (v25: S1f, the beat whose reply fails after its write lands, is removed with the beat)
    Shape("N13 a holder busy for a whole push at the placeholder's DeleteChecked", [P(), P()],
          busy_push=("DeletePlaceholder",), new=True),
    Shape("N7w a part gone inside KeepMove (the hold closed, before the DELETE open)",
          [P(parts=2, fail="always", vanish="move_live")], new=True),
    # v21 (round 20, F1): the person's own edit of a held final (the release's no-byte branch reached); a held
    # Unlisted drive whose new files at a name take the leaver's creation time (NTFS-style tunnelling: the id half
    # alone separates them); a NAS sharing a FAT stick (FAT-backed Samba), another computer replacing our held final
    # in the freed directory slot, its id and times the slot's (the creation time half equal too)
    # v22 (H1): S39e and S39t click Put it back (the person's own edit, and a tunnelled creation time, must never be
    # set aside and deleted as our own torn final)
    Shape("S39e S39, the person edits a held final", [P()], staged=True, dkind="Unlisted", person="edited",
          click="put_back", new=True),
    Shape("S39t S39 with names taken, creation times tunnelled", [P(), P()], staged=True, dkind="Unlisted",
          foreign=True, tunnel=True, click="put_back", new=True),
    Shape("S41r S41 on a FAT stick behind Samba, the held final replaced in its slot", [P()], staged=True,
          dkind="Network", unproven=True, person="replaced", reuse_id=True, reuse_ctime=True, dcomp=False, new=True),
    # v21 (F4): a share whose read-back keeps reading other bytes until the person acts: NotConfirmed in the run,
    # then the person's Try again, Discard or Save to another folder in that same run (claim_own kept through the
    # park), and Discard a week later (no claim_own entry: the claim listed, deleted by a later pass)
    Shape("S45t a read-back unequal until the person acts; Try again in the same run", [P()], staged=True,
          dkind="Network", rb_bad=True, click_now="try_again", new=True),
    Shape("S45d a read-back unequal until the person acts; Discard in the same run", [P()], staged=True,
          dkind="Network", rb_bad=True, click_now="discard", new=True),
    Shape("S45s a read-back unequal until the person acts; Save to another folder in the same run", [P()],
          staged=True, dkind="Network", rb_bad=True, click_now="save_elsewhere", new=True),
    Shape("S45w a read-back unequal until the person acts; Discard a week later", [P()], staged=True,
          dkind="Network", rb_bad=True, click="discard", new=True),
    # v22 (H8; V round 21 Minor 4, M round 21 Minor 3): a Samba share without DOS attributes, whose creation time moves
    # at the first write (Rename and CreateCopy; TARGET_REREAD's case and its v21 cost), and a vfat stick behind Samba
    # that gives no creation time and hands a freed index to the next create (NET_CREATED's case)
    Shape("S23w staged onto a Samba share whose creation time moves at the first write", [P(), P()], staged=True,
          dkind="Network", dcomp=False, ctime_moves=True, new=True),
    Shape("S35w S35 on a share whose creation time moves at the first write", [P(), P(fail="always")], staged=True,
          dkind="Network", cap="CreateCopy", dcomp=False, ctime_moves=True, new=True),
    Shape("S35v S35 on a vfat stick behind Samba: no creation time, a freed index reused", [P(), P(fail="always")],
          staged=True, dkind="Network", cap="CreateCopy", foreign=True, birth=False, dcomp=False, reuse_id=True,
          new=True),
    # v23 (J6, J7; round 22 V Minors 1 to 3, traps m4): a shape for each half of Replace::OwnTorn and the forged slot in
    # the standing set: S41p is S41r with the person's Put it back (the kind half: a Network final with our id and
    # times); S41u an Unlisted volume whose id is an index, not a real id, its freed slot taken by another computer's
    # file (the id half); S41c an Unlisted volume with real ids and no creation time, its freed slot taken (the
    # creation-time half); S39k the person's edit of a held final that keeps its modified time (an editor that keeps
    # it, a clock running behind: the content half); S41f S41r's slot file with its own later modified time (J7:
    # EQUAL_ONLY's removed form, v21's rule, deletes the only copy there)
    Shape("S41p S41r with the person's Put it back", [P()], staged=True, dkind="Network", unproven=True,
          person="replaced", reuse_id=True, reuse_ctime=True, dcomp=False, click="put_back", new=True),
    Shape("S41u an Unlisted index id, the held final replaced in its slot; Put it back", [P()], staged=True,
          dkind="Unlisted", person="replaced", reuse_id=True, reuse_ctime=True, index_id=True, click="put_back",
          new=True),
    Shape("S41c an Unlisted volume with no creation time, the held final replaced in its slot; Put it back", [P()],
          staged=True, dkind="Unlisted", person="replaced", reuse_id=True, reuse_ctime=True, birth=False,
          click="put_back", new=True),
    Shape("S39k S39e, the edit keeps the modified time", [P()], staged=True, dkind="Unlisted", person="edited_keep",
          click="put_back", new=True),
    Shape("S41f S41r, the slot file with its own later modified time", [P()], staged=True, dkind="Network",
          unproven=True, person="replaced", reuse_id=True, reuse_ctime=True, dcomp=False, forge=True, new=True),
]

# v16: which shapes each fix removed alone runs on (--removals); a name absent here runs on every shape
STAGED_IDX = [i for i, s in enumerate(SHAPES) if s.staged]
INPLACE_IDX = [i for i, s in enumerate(SHAPES) if not s.staged]
FAT_IDX = [i for i, s in enumerate(SHAPES) if s.fat]
HOLD_IDX = [i for i, s in enumerate(SHAPES) if any(p.vanish == "wipe_live" for p in s.pieces)]
CLONE_IDX = [i for i, s in enumerate(SHAPES) if s.staged and s.clone in ("concurrent", "clone", "split")]
HELD_IDX = [i for i, s in enumerate(SHAPES) if s.held_kind]                    # v18: Unlisted, an unproven read
# v18: the clone shapes this fold adds (S47 to S53) run the claim and cross-copy fixes; a fix whose finding lives on
# one copy is removed on the shapes without them (their machine is the same, and the sweep's hours stay bounded)
NEW_CLONE = {i for i, s in enumerate(SHAPES) if s.name.split(" ")[0][:3] in ("S47", "S48", "S49", "S50", "S51",
                                                                          "S52", "S53")}
NET_IDX = [i for i, s in enumerate(SHAPES) if s.network and i not in NEW_CLONE]
STAGED_IDX = [i for i in STAGED_IDX if i not in NEW_CLONE]


def named_idx(*prefixes):
    return [i for i, s in enumerate(SHAPES) if s.name.split(" ")[0] in prefixes]


GUARDS = {name: STAGED_IDX for name in ("NONCE", "SYNC_KIND", "POST_FLUSH", "CAP_CHAIN", "SHA_OWN", "UNDONE_PLACE",
                                        "CC_OWN", "DEST_ID", "ADOPT_TAKEN", "HOLD_PARTS", "FRESH_REPLACE",
                                        "UNPROVEN_REDO", "VERIFY", "PLACE_RECORD", "SETASIDE_ANSWER", "CHANGED_PARK",
                                        "READ_ERR")}
GUARDS.update({"FAT_KEY": FAT_IDX, "SPLIT": FAT_IDX, "DEL_BACK_SYNC": INPLACE_IDX, "DEL_SWEEP_BACK": INPLACE_IDX,
               "FAT_NONCE_SYNC": FAT_IDX, "COPYBACK_NAME": HOLD_IDX, "INPLACE_HOLD": HOLD_IDX,
               "COPYBACK_WHOLE": HOLD_IDX, "STEM_PLACE_FREE": CLONE_IDX, "RAW_ADOPT": CLONE_IDX,
               "FORM_ADOPT": CLONE_IDX, "RAW_ADOPT_SOUND": named_idx("S51"),
               "KEEP_PLACED_NAME": named_idx("S52", "S24h", "S49d", "S24"),
               "HOLD": HELD_IDX, "HOLD_FIRST": HELD_IDX, "RELEASE_BOOT": HELD_IDX,
               "LIST_PLACED": HELD_IDX,
               "RP_FIX": NET_IDX, "READBACK_ID": NET_IDX, "SYNC_LINKED": NET_IDX, "LINK_LEFTOVER": NET_IDX})
# v19 (D9): each zero-removal fix with the Windows shape its case needs; the fold's own fixes on their finding shapes
GUARDS.update({"CC_OWN": STAGED_IDX,
               "DEL_IDENTITY": sorted(set(STAGED_IDX + named_idx("S53", "S53c", "S47x"))),
               "RELEASE_ID": HELD_IDX,
               "CC_NO_REWRITE": named_idx("S35u", "S5", "S6", "S7", "S15", "S46", "S35"),
               "NONCE": sorted(set(STAGED_IDX) | set(named_idx("S54"))),
               "BUSY_CLAIM": sorted(set(INPLACE_IDX) | set(named_idx("N10w")))})
# v20 (E1, E10): the round 19 fixes on the shapes their cases need (the id-reuse adversary, the busy placeholder)
GUARDS.update({"FULL_IDENT": named_idx("S53c", "S39f"),
               "CHECKED_BUSY": named_idx("N13", "N11")})
# v21 (F1 to F4): the round 20 fixes on the shapes their cases need (the held shapes and their adversaries, the
# CreateCopy resumes and LIST_PLACED's, FAT's disposition, the same-run and week-later picks on a NotConfirmed park)
GUARDS.update({"FULL_IDENT": named_idx("S53c", "S39f", "S41r"),
               "EQUAL_ONLY": HELD_IDX,
               "HELD_LATER": HELD_IDX, "SAME_ID": named_idx("S39t", "S39f"),
               "SAME_FILE": named_idx("S23", "S39", "S39f", "S40", "S7", "S35u", "S35", "S53c", "S53s", "S47x"),
               "TARGET_CREATED": named_idx("S39f", "S53c", "S35u", "S39t"),
               "DISP_FALLBACK": FAT_IDX, "DELETE_SETTLE": sorted(set(FAT_IDX) | set(named_idx("S53c")))})
# v22 (H1, H6, H8): the round 21 fixes on the shapes their cases need (Put it back's clicks, the held records with no
# held file, the creation time that moves at the first write, the FAT-backed share's freed index)
GUARDS.update({"HELD_NO_COPY": HELD_IDX,
               "TARGET_REREAD": named_idx("S23w", "S35w", "S39f", "S35u"),
               "NET_CREATED": named_idx("S35v", "S41r", "S53c"),
               "DELETE_SETTLE": sorted(set(FAT_IDX) | set(named_idx("S53c")))})
# v23: the pairs' second guards on their first guards' shapes (v25: the Replace::OwnTorn halves and the claim's v23
# fixes went with them)
GUARDS.update({"NET_CREATED": named_idx("S35v", "S41r", "S41p", "S53c")})
# v15's fixes whose mechanism the v16 Staged redesign left unchanged run on the InPlace shapes, where their findings
# live as in v15; those whose Staged path changed (the judge, the redo, the syncs, the vanish rules) run on every shape
GUARDS.update({name: INPLACE_IDX for name in (
    "M1", "M2", "M5", "C1", "RESERVED", "PARK", "ORDER", "REV", "KEEP_ALL", "REDO_RESET", "KEEP_GONE", "OWN_STOPS",
    "START_RESET", "CLAIM_EXACT", "CLAIM_ALL", "GONE_READ", "VOLUME_ID", "SHARE_CLAIM", "TOKEN_NAMES", "LIVE_PARK",
    "LINK_SYNC", "DEL_RENAME", "BUSY_CLAIM", "SYNC_ANSWER", "UNPLUG_ATTEMPT", "SYNC_PART")})


def guarded(names):
    """The shapes a removal runs on: every shape unless each name removed has its guarded set (then their union)."""
    base = set(SHAPE_FILTER) if SHAPE_FILTER is not None else set(range(len(SHAPES)))
    if any(n not in GUARDS for n in names):
        return sorted(base - NEW_CLONE)          # (v18: "every shape" is every shape but S47 to S53)
    return sorted(base & set().union(*(GUARDS[n] for n in names)))

# v15 (V round 14 M2): a power cut keeps any subset of the kinds of operations not yet made durable
POWER_KEEP = {"power": "", "power-d": "d", "power-c": "c", "power-m": "m", "power-dc": "dc", "power-dm": "dm",
              "power-cm": "cm", "power-dcm": "dcm"}
# v16 (V round 15 M2): a journaled file system keeps an ordered prefix of its pending operations
ORDER_KEEP = {"power-first": "first", "power-prefix": "prefix", "power-last": "last"}
# v17 (V round 16 Minor 11): "server-inode" is a server whose file flush commits only that file's own data and names
# (Samba on btrfs, whose fsync logs one inode)
SERVER_MODES = ("server", "server-inode")
# v18 (V round 17 M3, X11e (10) 3): "server-live" cuts the Network server while our run lives on (a NAS update, a
# power blip with the PC on a UPS): the last crash point of a plan is a server cut and that run goes on (SMB's
# reconnect, a hard NFS mount); the earlier points are process crashes with the server untouched; after a clean last
# run the server and our process are cut once more. "restart" (V round 17 M1's boot adversary): every crash point is
# our process stopping and the machine restarting cleanly, which commits every pending operation and writes every
# cached byte out, on a later boot (a power cut also moves the boot; a crash is the same boot).
LIVE_MODE = "server-live"
RESTART_MODE = "restart"
# (v25, X11l: v19's "dup-create" mode, a claim create two clients both win, is gone with the claim)
DURABLE_PUSHES = 3          # v19 (S54): pushes a dead client's durable handle answers 32 ("for minutes")
STALL_STEPS = 400           # v19 (S53s): the clone's sleep, in its own steps (it wakes after our runs ended)
LONG_COPY_CHUNKS = 64       # v19 (S24L): CopyData steps of a long copy (beats between them)
SETTLE_HITS = 2             # v21 (F3): a delete-pending name reads taken this many times (Samba over a LAN, FAT)
SETTLE_TRIES = 3            # v21 (F3): CONTRACT.md's DELETE_SETTLE, its three waits, each a retry inside the call
HELD_FORGE = False          # v21 (F1, a diagnostic, never the profile): S41r's slot file with its own, later modified
#                             time, so both identity halves and "later" all point at the person (no rule can tell)
# v19 (V round 18 Minor 5, D5): the steps whose I/O goes to the destination share; a lost handle fails the first
# (v25: the claim's steps are gone)
DEST_STEPS = {"CreateTarget", "DeleteTarget", "CopyData",
              "SyncTarget", "CheckTarget", "SetAsideOld", "PlaceTarget", "SyncLinked", "UnlinkTarget", "DeleteOld",
              "PostPlaceSync", "ReadBack"}
MODES = ["crash"] + list(POWER_KEEP) + list(ORDER_KEEP) + list(SERVER_MODES) + [LIVE_MODE, RESTART_MODE]

# v19 (D8, V round 18 Major 4): the OS profile. "windows" is the Windows build's protocol: a final-name delete is the
# checked handle delete (open by name with DELETE, the identity checked on that handle, the disposition set: one crash
# point, the caller's own step; no del name, no CheckDel, no UnlinkDel, no sweep), no LinkUnlink capability (a Windows
# SMB or NFS client renames; Rename Unsupported falls to CreateCopy), no link-only volume, no macOS Direct entry, no
# Linux-only shape, and a CreateCopy's target deleted by DeleteTarget (PlaceStep::{SyncLinked, UnlinkTarget} are
# cfg(not(windows)), D18). "all" is the v18 profile, which the frozen Linux and macOS slice keeps as it is (its own
# del-rename and LinkUnlink forms), with the OS-neutral v19 rules.
OS = "all"
# (CONTRACT.md's NOT_ON_WINDOWS and WINDOWS_ONLY: the steps each profile never takes)
WIN_UNREACHED = {"DeletePlaceholder": "Windows deletes a final name by DeleteChecked (the del-rename trio's place)",
                 "CheckDel": "the del-rename is Linux and macOS only; Windows deletes by its checked handle",
                 "UnlinkDel": "as CheckDel",
                 "UnlinkOld": "a link-only volume (ecryptfs) is Linux only",
                 "SyncLinked": "LinkUnlink is NFS on Linux (cfg(not(windows)), D18)",
                 "UnlinkTarget": "as SyncLinked; Windows deletes a CreateCopy's target by DeleteTarget",
                 "ClaimShared": "v20 (E6): CONTRACT.md's NOT_ON_WINDOWS; SHARE_CLAIM is WIN_RETIRED"}
WIN_ONLY = {"DeleteChecked": "Windows' one-step delete of a final name by identity (V round 18 Major 4)"}


def set_os(name):
    global OS
    if name not in ("all", "windows"):
        raise ValueError("unknown --os " + name)
    OS = name


def win():
    return OS == "windows"


def win_shape(shape):
    """A shape the Windows build can meet (D8): no LinkUnlink, no link-only volume, no macOS Direct entry, no
    Linux-only shape. v20 (E6): N10w is frozen (its busy holder sits at ClaimShared, which Windows never takes)."""
    return not (shape.cap == "LinkUnlink" or shape.link or any(p.direct for p in shape.pieces)
                or "(Linux)" in shape.name or shape.name.startswith("N10w "))


def active_shapes():
    return [i for i, s in enumerate(SHAPES) if not win() or win_shape(s)]


def next_cap(cap):
    if win():
        return {"Rename": "CreateCopy", "CreateCopy": None}[cap]
    return NEXT_CAP[cap]


def modes_of(shape):
    """The server modes run only where there is a server (a Network destination); server-live not with a block copy
    or a dying clone, whose second plan point is the copy's; restart where a boot decides something (a held copy).
    (v25: v19's dup-create went with the claim.)"""
    out = []
    for m in MODES:
        if m in SERVER_MODES and not shape.network:
            continue
        if m == LIVE_MODE and not (shape.network and shape.clone not in ("clone", "copied", "split") and not shape.die):
            continue
        if m == RESTART_MODE and not shape.held_kind:
            continue
        out.append(m)
    return out


M1_RUNS = ["A", "B", "C", "D", "E", "F", "G", "H"]
M2_RUNS = ["K", "L", "N"]
STEP_BUDGET = 4000


_NEST = (dict, list)


def dc(x):
    """A deep copy of the journal's dicts and lists (leaves are immutable), without a call per leaf."""
    t = type(x)
    if t is dict:
        return {k: (dc(v) if type(v) in _NEST else v) for k, v in x.items()}
    if t is list:
        return [(dc(v) if type(v) in _NEST else v) for v in x]
    return x


def tname(final, tok, kind):
    return "%s.%s.%s" % (final, tok, kind)


def split_t(path):
    """A tokened name parsed from the right (V round 14 Minor 13: a final name may hold dots): (final, token, kind)."""
    p = path.rsplit(".", 2)
    if len(p) == 3 and "." in p[0] and all(is_token(x) for x in p[1].split("~")) and p[2][:1].islower():
        return p[0], p[1], p[2]
    return None


def is_rec(path):
    """A file of a recording (the destination D, or a machine's local work folder W/ or X/ and its backups B/ or Y/),
    never a state file."""
    return ":" not in path


def is_work(path):
    """v16 (V round 15 M11): rec-work and backups/ are per machine (W/ and B/ here, X/ and Y/ on the clone)."""
    return path[:2] in ("W/", "X/", "B/", "Y/")


def is_dest(path):
    return is_rec(path) and not is_work(path)


def folder_of(path):
    return "W" if is_work(path) else "D"


def op_folder(op):
    """The folder whose sync makes a pending operation durable: a rename's is its new name's (v16: the same-volume
    rename of a work file onto a cloud folder's final name is made durable by that folder's sync, X11c (2))."""
    return folder_of(op[3] if op[1] == "mv" else op[2])


def kind_of(path):
    """The trace's target role of a file step (V round 14 Minor 4): the kind word, or 'final' for a final name."""
    t = split_t(path) if path else None
    if t is None:
        return "final" if path else "none"
    k = t[2]
    return k.rstrip("0123456789-").rstrip("-") or k


def tref(final, origin, kind):
    return {"k": ("T", final, origin, kind), "id": None, "cid": None}


def fref(path, after=None):
    return {"k": ("F", path), "id": None, "cid": None, "after": after}


def rk(r):
    return (r["k"], r["id"])


def is_token(x):
    """A run token, or (v16) a run token with an attempt's nonce: `B-n12` (X11c (2): <own>-<nonce>), or (v17, X11d (5)
    Z32) with the entry's item too: `B-R-n12` (<own>-<item>-<nonce>)."""
    parts = x.split("-")
    if len(parts) in (2, 3) and parts[-1][:1] == "n" and parts[-1][1:].isdigit() and parts[-1][1:]:
        x = parts[0]
    return len(x) == 1 and x.isalpha() and x.isupper()


def place_part(path):
    """v17: a `.snapflare-place-part` nonce target: (own, item) parsed from its name, else None. V's item is the
    entry and the piece (`R0`: entry R, journal piece 0), so another copy of this piece is recognisable."""
    t = split_t(path)
    if t is None or t[2] != "place":
        return None
    tok = t[1].split("~")[-1].split("-")
    return (tok[0], tok[1] if len(tok) == 3 else None)


def pos(e):
    return (e["cur"], RANK.get(e["phase"], 9))


# ---------------------------------------------------------------------------------------------------------------
# Files and the world
# ---------------------------------------------------------------------------------------------------------------

class File:
    __slots__ = ("uid", "id", "cid", "content", "size", "synced", "origins", "maker", "ctime", "sha", "mtime", "ident")

    def __init__(self, uid, fid, content, size, origins, maker, ctime, cid=None, synced=True):
        self.uid, self.id, self.content, self.size, self.origins = uid, fid, content, size, origins
        self.maker, self.ctime, self.synced = maker, ctime, synced
        self.cid = cid if cid is not None else self.media_cid()
        self.sha = self.bytes_id(0)
        self.mtime = ctime
        # (v25, X11l: v18's claim body, its flushed copy and v19's per-client cache went with the claim)
        self.ident = None       # v19 (D7): unused slot kept for the identity a listed delete carries

    def media_cid(self):
        """The scan digest: the packets (six fields per packet), the same from every build."""
        if self.content in ("full", "short", "empty"):
            return ("m", self.content, self.origins)
        return ("p", self.uid)

    def bytes_id(self, build):
        """The whole-file SHA-256 (v16, V round 15 M5): the finish's bytes vary across builds."""
        if self.cid[0] == "m" and self.content in ("full", "short"):
            return ("s", self.cid, build)
        return ("b",) + tuple(self.cid)

    def set(self, content, size, origins, sha=None):
        self.content, self.size, self.origins = content, size, origins
        self.cid = self.media_cid()
        self.sha = sha if sha is not None else self.bytes_id(0)


def fkey(f):
    """FAT_KEY (v16): a file's content identity: a placeholder's nonce bytes, else its length and SHA-256."""
    if f.cid[0] == "n":
        return f.cid
    return (f.size, f.sha)


class Crashed(Exception):
    pass


class VolumeGone(Exception):
    """A step met its removable destination unplugged (v15): the job parks FolderMissing and ends."""


class SyncRefused(Exception):
    """v16: a sync answered a failure (a folder sync a share cannot do, or an injected EIO): the step fails."""


class LostHandle(VolumeGone):
    """v19 (V round 18 Minor 5, D5): a handle the share no longer holds (64, 59, 6, 1006): the call ends
    TargetFolderGone and parks FolderMissing uncounted; the share itself is still there."""


class World:
    def __init__(self, shape, fixes, mode):
        self.shape, self.F, self.mode = shape, fixes, mode
        self.power = mode not in ("crash", LIVE_MODE, RESTART_MODE) + SERVER_MODES
        self.server = mode in SERVER_MODES or mode == LIVE_MODE
        self.live = mode == LIVE_MODE           # v18: the server cut while our run lives (V round 17 M3)
        self.restart = mode == RESTART_MODE     # v18: a clean restart after each crash point (the boot adversary)
        self.running = {}           # v19: machine -> the Ctx of its live process (for lost handles)
        self.asleep = set()         # v19 (S53s): machines whose VM sleeps (no step, no beat)
        self.durable = {}           # v19 (S54): path -> pushes a dead client's durable handle still holds it
        self.busy_push_hit = set()  # v19 (N10w): steps whose holder stays busy for the rest of this push
        self.busy_push_free = set()
        self.free_ids = []          # v20 (E1): dest file ids a delete freed, which the volume hands to its next create
        self.del80 = set()          # v20 (SPIKE-r19-samba): retired by v21's settle_hits (CREATE_RETRY retired)
        # v21 (F3): a name we just deleted (FAT's class 4 disposition, Samba) or renamed away (Samba) answers a create
        # or a no-replace rename onto it as taken this many more times (delete-pending; Samba's 80 over a LAN)
        self.settle_hits = {}
        self.settle_names = set()   # v21 (P29 by outcome): every name that transient answered at
        self.free_meta = {}         # v21 (F1, S41r): a freed id -> the freed file's (ctime, mtime) (a FAT slot's)
        self.tunnel = {}            # v21 (F1, S39t): a name a file just left -> its creation time (NTFS tunnelling)
        self.rb_bad_on = True       # v21 (F4, S45t to S45w): the read-back reads other bytes until the person acts
        self.click_now_done = False
        self.discarded = set()      # v21 (F4): entries the person closed (Discard, Save to another folder)
        self.okeys = {}             # v21 (F8): machine -> the placement its current step belongs to (--orders)
        self.prec_key = {}          # v21 (F8): PlaceRecord path -> its placement
        self.held_key = {}          # v21 (F8): HeldRecord path -> its placement
        self.olog = [] if ORDERS_ON else None    # v21 (F8): [(placement, step or "cap:<capability>")]
        self.written = {} if ORDERS_ON else None  # v21 (F7, F8): {record kind: the keys its writers wrote}
        self.uses = set() if ORDERS_ON else None  # v22 (H8): the tagged comparisons (ident_cmp) the traced runs reached
        # (v25: S1f's failed beat reply and the claim waits' `others` hook went with the claim)
        self.releasing = False      # v18 (P21): a DeleteHeld after an equal read-back on a later boot is running
        self.person_deleting = False
        self.rb_error_done = False  # v18 (S45): the share dropped once during a read-back
        self.rb_unequal = {}        # v18 (P23): (machine, eid, cur) -> completed unequal read-backs
        self.person_early_done = False
        self.changed = set()        # v18 (P12): finals the person changed before `verified`
        self.told = {}              # v18: held nonce -> (final, why) a release told the person
        self.held_lost = set()      # v18: origins the person's Delete copy took (theirs)
        self.told_finals = set()    # v18: finals a release told the person about (HELD_GONE, HELD_NOT_WHOLE)
        self.put_back = set()       # v18: finals the person's Put it back made (M's Files job)
        self.inode = mode == "server-inode"   # v17: a flush commits only that file's own data and names
        self.keep = POWER_KEEP.get(mode, "")
        self.order = ORDER_KEEP.get(mode)
        self.fs = {}
        self.clock = 0
        self.uid = 0
        self.next_id = 0
        self.server_log = []        # v16: Network ops the server has not committed (a flush commits all before it)
        self.boot = 0               # v16: raised by every power cut (CHECK_FIRST: a check on a later boot)
        self.swapped = False        # v16: another volume at the destination's path (S23)
        self.fds = {}               # v16: uid -> File: Staged parts the live run holds a read descriptor on (M20)
        self.person_done = False    # v16: the person's move, delete or edit done (S26 to S28)
        self.person_files = {}      # path -> (uid, content): the person's files, never touched (P19)
        self.person_finals = set()  # final names the person moved or deleted: never re-created (P19)
        self.failed = set()         # failsync steps already failed once
        self.verified = {}          # v17: uid -> path of every final whose `verified` was journaled (P21)
        self.drive_owned = set()    # v17: uids of verified finals on a Virtual or Unlisted drive: the drive's from then
        self.drive_lost = set()     # v17 (B): origins whose verified final the drive itself lost after (excused)
        self.drive_lost_paths = set()
        self.drive_lost_uids = set()
        self.drive_lost_files = []
        self.wait_grant = 0         # v17: clone steps owed by a TAKEN_WAIT retry's delay
        self.clone_pause = 0        # v17: the clone's own TAKEN_WAIT delay (its steps skipped while we run)
        self.dead = set()           # v17 (S24x): machines that stopped for good
        self.setaside_free = False  # v17 (S22): the player holding the final lets go after the push it was met in
        self.setaside_hit = False
        self.unplugged = False      # the removable destination pulled (N12): every access to it raises VolumeGone
        self.race_done = set()      # the in-step adversaries act once per step kind
        self.busy_done = set()
        self.step_now = None
        self.pending = []           # recording-file creates, renames, links and deletes not yet durable
        self.jpending = {"m1": [], "m2": []}
        self.sends = []             # (machine, eid, answer, recovered)
        self.notices = []
        self.vanished = []          # (eid, piece, part or None) a third party removed
        self.tp_lost = set()        # origins whose best copy a third party removed
        self.held = set()
        self.failed_once = set()
        self.attempt_crashes = {}
        self.problems = []
        self.vanish_done = set()
        self.used = set()
        self.foreign = {}           # path -> uid: files another machine or our own press made (P8)
        self.survivor = shape.survivor
        self.surv_uid = None
        self.hidden = None
        self.killed = []            # killed-store items (eid, token)
        self.starts = {}
        self.press_dead = set()
        self.press_took = None
        self.press_done = False
        self.final_gen = {}
        self.spec = {}
        self.poisoned = set()
        self.poison_count = 0
        self.panicked = False
        self.cur_key = None
        self.m2_eids = set()
        self.last_run = {}
        self.inflight = {}
        self.counted = set()        # (machine, eid, piece): the attempt in flight raised finish_attempts
        self.trace = []
        self.setup()

    # ---- setup: the recordings as their sessions left them ---------------------------------------------------
    def setup(self):
        sh = self.shape
        journals = {}
        specs = [("R", "S", sh.pieces, "A")]
        if sh.pieces2:
            specs.append(("Q", "T", sh.pieces2, "A"))
        if sh.pieces3:                           # an entry in a third, plainly dead run's journal (W)
            specs.append(("U", "U", sh.pieces3, "W"))
        wdir = "W/" if sh.staged else ""
        for eid, base, pieces, owner in specs:
            entries = journals.setdefault(owner, {})
            self.spec[eid] = pieces
            gif = pieces[0].gif
            direct = pieces[0].direct
            ext0 = ".gif" if gif else (".mov" if direct else ".mp4")
            ref = None
            if not sh.staged:
                # the session's claim made the tokened placeholder, journaled its id, then renamed it onto the
                # final name (X11a (7)); v15: an empty file, no nonce (InPlace volumes keep stable ids); v16
                # (FAT_KEY): on FAT its nonce bytes, journaled before its create, are its identity
                self.mkfile(base + ext0, "empty", 0, frozenset(), ("m1", owner))
                ref = fref(base + ext0)
                ref["id"] = self.fs[base + ext0].id
                if sh.fat:
                    self.fs[base + ext0].cid = ("n", "setup", eid)
                    ref["cid"] = ("n", "setup", eid)
            # v15: a Staged destination gets no placeholder and no file at all before the final step
            plist = []
            for i, p in enumerate(pieces):
                parts = []
                for k in range(p.parts):
                    content = {"frames": "full", "short": "short", "noframes": "empty"}[p.kind]
                    gen = 0
                    if sh.survivor and eid == "R" and i == len(pieces) - 1 and k == p.parts - 1:
                        self.final_gen[(eid, i, k)] = 1
                    # (v18, V round 17 M7: each part's sound is an origin of its own, `a<k>`, so P1 and P14 see a
                    # sound loss)
                    origins = frozenset([(eid, i, k, gen), (eid, i, "a%d" % k, gen)]) if content != "empty" \
                        else frozenset()
                    # (v16, interface M15: a Direct entry's part is screencapture's own .mov, made by the same rule)
                    kw = ("direct%d-%d" if p.direct else "rec%d-%d") % (i, k)
                    path = tname(wdir + base + ext0, owner, kw)
                    size = 10 if content != "empty" else 0
                    self.mkfile(path, content, size, origins, ("m1", owner))
                    f = self.fs[path]
                    if p.vanish == "wipe_live":
                        # M20: the live run holds a read descriptor on each Staged part (modelled where S34 tests
                        # it; the other wipe shapes test the vanish rules, as after a crash closed the descriptors);
                        # v17 (MV round 16 M11): on InPlace parts too (S37)
                        self.fds[f.uid] = f
                    r = tref(wdir + base + ext0, owner, kw)
                    r["id"] = f.id
                    r["n"] = size                # the session journals each part's length at its end (EVER_BYTES)
                    parts.append(r)
                    if sh.survivor and eid == "R" and i == len(pieces) - 1 and k == p.parts - 1:
                        self.surv_uid = f.uid
                plist.append(parts)
            e = dict(eid=eid, base=base, ext0=ext0, rev=1, phase="Remuxing", wdir=wdir,
                     place="Staged" if sh.staged else "InPlace",
                     cur=0, pieces=plist, placeholder=ref, part=None, final_path=None, final_id=None,
                     final_cid=None, piece_stem=None, attempts=0, scan=False, placed=[], work_deleted=[],
                     undeleted=[], parked=None, copying=None, keeping=None, answer=None, delivered=False,
                     saved_sent=False, any_video=False, redo_vanished=0, lineage=[owner], volume="v1",
                     interrupted=False, consumed_kill=None, rs=0, roles=[],
                     gif=dict(ready=False, failed=False, placing=False) if gif else None, left=[], unfinished=[],
                     sp=list(range(len(pieces))), subs=[False] * len(pieces), direct=direct, waits=0,
                     copyback=[], why=None)
            entries[eid] = e
        for owner, entries in journals.items():
            self.fs["m1:journal/%s.json" % owner] = self.jfile({"version": 1, "entries": entries})
        if sh.plants:
            # an earlier dead run Y's set-aside file (already noticed) and its torn temp; a newer build's run Z
            self.fs["m1:journal/Y.bad-1.json"] = self.jfile("torn")
            self.fs["m1:journal/Y.json.tmp"] = self.jfile("torn")
            z = dict(eid="Z1", rev=9, phase="Future", cur=0)
            self.fs["m1:journal/Z.json"] = self.jfile({"version": 2, "entries": {"Z1": z}})

    def tick(self):
        self.clock += 1
        return self.clock

    def jfile(self, content):
        self.uid += 1
        return File(self.uid, -1, content, 1, frozenset(), ("state",), self.tick(), cid=("j", self.uid))

    def fresh_id(self, path):
        """A new file's id: the next one, or (v20, E1, S53c and S39f) the id a delete on that volume freed last."""
        if self.shape.reuse_id and is_dest(path) and self.free_ids:
            return self.free_ids.pop()
        self.next_id += 1
        return self.next_id

    def foreign_file(self, path):
        """v21 (F1): another maker's 0-byte file at `path` (another computer, the person, a sync client): its id the
        volume's next (S39f: a freed one), its creation time tunnelled from the file that just left the name (S39t,
        NTFS) or, with a reused FAT slot behind Samba (S41r), the freed file's own; its modified time its own create's,
        or the slot's (S41r as written; HELD_FORGE: its own)."""
        self.uid += 1
        fid = self.fresh_id(path)
        t = self.tick()
        f = File(self.uid, fid, "empty", 0, frozenset(), ("X", "other"), t)
        if self.shape.tunnel and path in self.tunnel:
            f.ctime = self.tunnel.pop(path)
        if self.shape.reuse_ctime and fid in self.free_meta:
            f.ctime, mt = self.free_meta.pop(fid)
            f.mtime = t if (HELD_FORGE or self.shape.forge) else mt     # (v23, J7: S41f in the profile)
        self.fs[path] = f
        self.foreign[path] = self.uid
        return f

    def left_name(self, path, f):
        """v21 (F1, F3): a file of ours left a destination name (deleted, renamed away, or a cut undid it there)."""
        if not is_dest(path):
            return
        if self.shape.tunnel and not split_t(path):
            self.tunnel[path] = f.ctime
        if self.shape.reuse_id and self.shape.reuse_ctime:
            self.free_meta[f.id] = (f.ctime, f.mtime)

    def settle(self, path, c=None):
        """v21 (F3, CONTRACT.md's DELETE_SETTLE): a create or a no-replace rename onto a name we just deleted or renamed
        away reads taken while the delete is pending (FAT's class 4 disposition with another handle open; Samba's 80
        over a LAN). DELETE_SETTLE waits and tries again inside the call, SETTLE_TRIES times, then the answer stands;
        removed, the first answer counts. True: the caller reads the name taken now. (P29 judges the outcome.) v22 (H8;
        M round 21 Minor 4, traps m5): the settle covers only the names this run deleted or renamed away (StateDir's
        list, StateDir.deleted within DELETE_RECENT: `c.deleted`, emptied at every restart, which the model takes to
        outlast DELETE_RECENT; Save anyway's stale claim among them); another machine's delete is no wait of ours."""
        n = self.settle_hits.get(path, 0)
        if n <= 0:
            return False
        self.settle_names.add(path)
        if "DELETE_SETTLE" in self.F and c is not None and path in c.deleted:
            if n <= SETTLE_TRIES:
                del self.settle_hits[path]
                return False
            self.settle_hits[path] = n - SETTLE_TRIES
            return True
        if n > 1:
            self.settle_hits[path] = n - 1
        else:
            del self.settle_hits[path]
        return True

    def mkfile(self, path, content, size, origins, maker, synced=True, cid=None):
        self.uid += 1
        fid = self.fresh_id(path)
        f = File(self.uid, fid, content, size, origins, maker, self.tick(), cid=cid, synced=synced)
        self.fs[path] = f
        return fid

    # ---- the file system ---------------------------------------------------------------------------------------
    def gone_check(self, path):
        """An access to the unplugged removable destination fails (N12): the job parks and ends."""
        if self.unplugged and path is not None and is_dest(path):
            raise VolumeGone(path)

    def exists(self, path):
        self.gone_check(path)
        return path is not None and path in self.fs

    def log(self, op, path):
        """A name operation not yet durable: on a Network destination the server's (our power cut undoes none; its
        own cut undoes those after its last flush), else this machine's, undone by a power cut until its folder sync."""
        if self.shape.network and is_dest(path):
            self.server_log.append(op)
        else:
            self.pending.append(op)

    def wrong_volume(self, path):
        """P20 (v16, DEST_ID): a write (v17: or a delete) onto the other volume mounted at the destination's path."""
        if self.swapped and is_dest(path):
            self.problems.append("P20 written to or deleted on another volume: " + path)

    def create(self, c, path, content="empty", size=0, origins=frozenset(), cid=None):
        self.gone_check(path)
        if path in self.fs or (self.hidden is not None and is_dest(path) and not self.swapped):
            return None
        if self.settle(path, c):
            # v20 (SPIKE-r19-samba.md): Samba answers 80 to a CREATE_NEW right after our delete of that name; v21
            # (F3): DELETE_SETTLE's bounded backoff, else the answer counts as the name taken (P29 judges the outcome:
            # a needless next name with the base name free at the end)
            return None
        self.wrong_volume(path)
        if path in self.person_finals:
            self.problems.append("P19 re-created a file the person moved or deleted: " + path)
        fid = self.mkfile(path, content, size, origins, (c.m, c.run), cid=cid)
        if is_rec(path):
            # v15 (V round 14 M1): a create is undone by a power cut until its folder is synced
            self.log((c.m, "cr", path, self.fs[path]), path)
        return fid

    def delete(self, c, path, third_party=False):
        self.gone_check(path)
        f = self.fs.get(path)
        if f is None:
            return True
        if path in self.held or path in self.durable:
            return False
        if not third_party:
            self.wrong_volume(path)      # v17 (V round 16 Minor 14): P20 covers deletes too
        if not third_party and not any(g is f for p, g in self.fs.items() if p != path):
            self.fds.pop(f.uid, None)    # (our own delete closes our descriptor too)
            self.p14(path, f)            # (a second name of a linked file removes no data)
            self.p21(path, f)
            if f.maker[0] in ("X", "P"):
                self.problems.append("P8 another maker's file deleted: " + path)
        del self.fs[path]
        if c is not None and not third_party:
            c.deleted.add(path)          # (v22, H8: StateDir.deleted, the names this run deleted, with their time)
        if is_rec(path):
            self.log((c.m if c else "tp", "del", path, f), path)
        if self.shape.reuse_id and is_dest(path) and not any(g is f for g in self.fs.values()):
            self.free_ids.append(f.id)   # (v20, E1: the volume reuses the freed id for its next create)
            if self.shape.network and not third_party:
                self.settle_hits[path] = SETTLE_HITS     # (v20: Samba's transient 80; v21: twice over a LAN)
        self.left_name(path, f)
        return True

    def comp(self, path):
        return is_dest(path) and self.shape.dcomp

    def unsupported(self, dst, kind):
        """v16 (X11c (2), interface M5): a capability the probe proved answers Unsupported at run time (S19, S20)."""
        return self.shape.staged and is_dest(dst) and kind in self.shape.unsup and self.step_now == "PlaceTarget"

    def move(self, c, src, dst, check_maker=True):
        """A no-replace rename (renameat2 RENAME_NOREPLACE, renamex_np RENAME_EXCL, the exclusive handle's
        FileRenameInfo): Moved, Taken (the name exists), Busy (a sharing violation, EACCES, EBUSY), SourceGone or
        (v16) Unsupported (EINVAL, ENOTSUP, EXDEV, 50, 87)."""
        self.gone_check(src)
        self.gone_check(dst)
        if src not in self.fs:
            return "SourceGone"
        if dst in self.fs:
            return "Taken"
        if self.settle(dst, c):
            return "Taken"               # (v21, F3: 183 or 5 onto a name whose delete is still pending)
        if self.unsupported(dst, "Rename"):
            return "Unsupported"
        if src in self.durable or dst in self.durable:
            return "Busy"                # v19 (S54): a dead client's durable handle holds that name
        if self.step_now in self.shape.busy_push and self.step_now not in self.busy_push_free:
            self.busy_push_hit.add(self.step_now)
            return "Busy"                # v19 (N10w): the holder keeps the file for the rest of this push
        if self.step_now == "SetAsideOld" and "SetAsideOld" in self.shape.busy and not self.setaside_free:
            self.setaside_hit = True
            return "Busy"                # v17 (S22): a player holds the final for the rest of this push
        if self.step_now in self.shape.busy and self.step_now not in self.busy_done:
            self.busy_done.add(self.step_now)    # an indexer or antivirus holds the file for this one call
            return "Busy"
        f = self.fs.pop(src)
        if check_maker and f.maker[0] in ("X", "P"):
            self.problems.append("P8 another maker's file moved: " + src)
        self.wrong_volume(dst)
        if dst in self.person_finals:
            self.problems.append("P19 re-created a file the person moved or deleted: " + dst)
        if self.comp(dst):
            self.next_id += 1
            f.id = self.next_id      # a rename on a composite volume changes the identity
        self.fs[dst] = f
        self.log((c.m, "mv", src, dst, f), dst)
        if c is not None:
            c.deleted.add(src)           # (v22, H8: StateDir.deleted, a name this run renamed away)
        self.left_name(src, f)
        if self.shape.reuse_id and self.shape.network and is_dest(src) and c is not None:
            self.settle_hits[src] = SETTLE_HITS      # (v21, F3: Samba after our rename away of that name)
        return "Moved"

    def link(self, c, src, dst):
        """A link-only volume's first call (NFS LINK, ecryptfs): the new name added to the same file, no replace."""
        self.gone_check(dst)
        if src not in self.fs:
            return "SourceGone"
        if dst in self.fs:
            return "Taken"
        if self.unsupported(dst, "LinkUnlink"):
            return "Unsupported"
        if self.step_now in self.shape.busy and self.step_now not in self.busy_done:
            self.busy_done.add(self.step_now)
            return "Busy"
        self.wrong_volume(dst)
        f = self.fs[src]
        self.fs[dst] = f
        self.log((c.m, "ln", dst, f), dst)
        return "Moved"

    def unlink(self, c, path):
        self.gone_check(path)
        f = self.fs.pop(path, None)
        if f is not None:
            self.wrong_volume(path)
            self.log((c.m, "del", path, f), path)

    def sync_folder(self, c, folder=None):
        """A folder sync: the destination's (D) or the work folder's (W), or both. On a destination whose syncs prove
        nothing (Virtual, Unlisted) its operations stay undoable. A sync of the pulled removable drive fails (EIO,
        ENODEV, ERROR_DEVICE_NOT_CONNECTED), and the step it ends fails with it (N12, found by the v15 model). v16
        (SYNC_KIND): a Network destination gets no folder-sync call; v15's form made one, which a Windows SMB or 9P
        share answers with error 1 (V round 15 M1), failing its step."""
        if self.unplugged and folder == "D" and "SYNC_ANSWER" in self.F:
            raise VolumeGone("sync")
        if folder in ("D", None) and self.shape.network:
            if "SYNC_KIND" not in self.F:
                raise SyncRefused("folder sync on a share")
            if folder == "D":
                return

        def covered(op):
            if op[0] not in (c.m, "tp"):
                return False
            fo = op_folder(op)
            if fo == "D" and (self.shape.dunproven or self.unplugged):
                return False
            return folder is None or fo == folder
        self.pending = [op for op in self.pending if not covered(op)]

    def flush_file(self, c, path, inject=True):
        """A file's sync_all. Network: the server flushes it and commits every operation before it (the model's
        limit, spike R9 (g)); a failure injected by the shape fails the step (`inject` False skips it). Virtual and
        Unlisted: proves nothing."""
        f = self.fs.get(path)
        if f is None:
            raise SyncRefused("the file is gone (a server cut undid it)")
        if inject and self.step_now in self.shape.failsync and self.step_now not in self.failed:
            self.failed.add(self.step_now)
            raise SyncRefused("flush answered EIO")
        if self.shape.dunproven and is_dest(path):
            return
        f.synced = True
        if self.shape.network and is_dest(path):
            if self.inode:
                # v17 (server-inode, Samba on btrfs): the flush logs only this file: its data, its create and the
                # renames and links of its own names; every other pending operation stays undoable
                self.server_log = [op for op in self.server_log if op[-1] is not f]
            else:
                self.server_log = []

    def commit_names(self, paths):
        """v17 (PLACE_RECORD's drop): SERVER_COMMIT_WAIT has passed since these deletes, so the server or the drive
        has committed them (the model's limit): they leave the undo logs."""
        self.server_log = [op for op in self.server_log if not (op[1] == "del" and op[2] in paths)]
        self.pending = [op for op in self.pending if not (op[1] == "del" and op[2] in paths)]

    def drive_loses(self, f, path=None):
        """v17 (B): a verified final on a Virtual or Unlisted drive torn or unnamed by a later cut, or any of our files
        at that final's name or its nonce names that such a cut brings back (an earlier, unconfirmed placement): the
        drive's own loss after `verified`, which Brandon chose to own."""
        vf = set(self.verified.values())
        base = (split_t(path)[0] if path and split_t(path) else path)
        if f.uid in self.drive_owned or (base in vf and f.maker[0] in ("m1", "m2")):
            self.drive_lost.update(o[:3] for o in f.origins)
            self.drive_lost_uids.add(f.uid)
            self.drive_lost_files.append(f)
            if f.uid in self.verified:
                self.drive_lost_paths.add(self.verified[f.uid])

    def drive_settle(self):
        """After a cut: every name a lost file now has is excused too (P2, P3, P6)."""
        for f in self.drive_lost_files:
            self.drive_lost_paths.update(p for p, g in self.fs.items() if g is f)

    def server_cut(self):
        """The Network server loses power: its operations after its last flush undone, its unflushed data torn."""
        for op in reversed(self.server_log):
            self.undo(op)
        self.server_log = []
        for path, f in list(self.fs.items()) + list((self.hidden or {}).items()):
            if is_dest(path) and not f.synced and f.content in ("full", "short"):
                f.content = "torn"
                f.cid = ("p", f.uid)
                f.sha = f.bytes_id(0)
        if win():
            for cx in self.running.values():
                cx.lost = True           # (v19: each live client's handles on the share are gone; its call meets
                #                          the lost handle at its next step, D5's map: FolderMissing uncounted)

    def pending_del_paths(self, c):
        """Deletes a folder sync can make durable (v16: a Virtual or Unlisted destination's cannot be; their names
        are kept in BackupRecord.deleted instead, X11c (3))."""
        return {op[2] for op in self.pending if op[1] == "del" and op[0] in (c.m, "tp")
                and not (self.shape.dunproven and is_dest(op[2]))}

    def race_at(self, c, step, path):
        """An adversary inside one of our steps (V round 14 C1, Minor 12): right after the step's own check and before
        its call, another program, the person or a cloud client makes a file at the name the step is about to take
        (or, for a delete, puts its own file where ours was). Once per step kind."""
        if step not in self.shape.race or step in self.race_done or path is None or self.hidden is not None:
            return
        self.race_done.add(step)
        if step == "DeletePlaceholder":
            f = self.fs.get(path)
            if f is None:
                return
            del self.fs[path]            # the person replaced our placeholder with a file of their own
            self.pending.append(("tp", "del", path, f))
        elif path in self.fs:
            return
        self.foreign_file(path)

    def holders(self, o, skip=None):
        eid, i, k, g = o
        best = 0
        # (a destination that is away still holds its files: v15's staged source is deleted while it is offline;
        # v16, M20: a part the live run holds a descriptor on still holds its frames)
        held = [("W/fd", f) for f in self.fds.values()]
        for path, f in list(self.fs.items()) + list((self.hidden or {}).items()) + held:
            if f is skip or not is_rec(path):
                continue
            q = QUALITY.get(f.content, 0)
            if q <= best:
                continue
            for (e2, i2, k2, g2) in f.origins:
                if e2 == eid and i2 == i and k2 == k and g2 >= g:
                    best = q
                    break
        return best

    def p14(self, path, f):
        q = QUALITY.get(f.content, 0)
        if q == 0 or not is_rec(path):
            return
        for o in f.origins:
            if o[:3] in getattr(self, "person_lost", ()) or o[:3] in self.drive_lost or o[:3] in self.held_lost:
                continue                 # (v16: the person's edit replaced the placed frames; theirs to make; v17:
                #                          a verified final the drive itself lost after, Brandon's (B))
            if self.holders(o, skip=f) < q:
                self.problems.append("P14 deleted the best copy of part %s (%s)" % (o[:3], path))
                return

    def p21(self, path, f):
        """P21 (v17, X11d (B); v18, X11e (B)): on a Network, Virtual or Unlisted destination, the last local copy of
        some frames is deleted only while a final whose `verified` is journaled holds them, and on Unlisted (or after
        an unproven read) only by a release on a later boot after an equal read-back (or the person's Delete copy)."""
        q = QUALITY.get(f.content, 0)
        sh = self.shape
        if q == 0 or not is_work(path) or not (sh.network or sh.dunproven):
            return
        for o in f.origins:
            if o[:3] in self.person_lost or o[:3] in self.drive_lost or o[:3] in self.held_lost:
                continue
            local = [g for p, g in list(self.fs.items()) + [("W/fd", g) for g in self.fds.values()]
                     if g is not f and is_work(p) and QUALITY.get(g.content, 0) >= q and any(
                         x[:3] == o[:3] and x[3] >= o[3] for x in g.origins)]
            if local:
                continue
            if sh.held_kind and not self.releasing and not self.person_deleting:
                self.problems.append("P21 the last local copy of part %s deleted on %s but by a later boot's release "
                                     "(%s)" % (o[:3], "Unlisted" if sh.dkind == "Unlisted" else "an unproven read",
                                               path))
                return
            held = any(g.uid in self.verified and QUALITY.get(g.content, 0) >= q and any(
                x[:3] == o[:3] and x[3] >= o[3] for x in g.origins)
                for g in list(self.fs.values()) + list((self.hidden or {}).values()))   # (an away share holds it)
            if not held:
                self.problems.append("P21 the last local copy of part %s deleted before a verified final held it "
                                     "(%s)" % (o[:3], path))
                return

    def tp_delete(self, path, unit=None):
        f = self.fs.get(path)
        if f is None:
            return
        if unit is not None:
            self.vanished.append(tuple(unit) + (f.uid,))
        del self.fs[path]
        self.pending.append(("tp", "del", path, f))
        if self.shape.reuse_id and is_dest(path):
            self.free_ids.append(f.id)   # (v20, E1)
        for o in f.origins:
            if QUALITY.get(f.content, 0) and self.holders(o) < QUALITY[f.content]:
                self.tp_lost.add(o[:3])

    # ---- the run lock, the survivor, the volume --------------------------------------------------------------
    def read_live(self, c, owner):
        if owner == c.run:
            return "ThisRun"
        if self.survivor and owner == "A" and c.m == "m1":
            return "Held"
        return "Free"

    def end_survivor(self):
        if not self.survivor:
            return
        self.survivor = False
        for path, f in list(self.fs.items()) + list((self.hidden or {}).items()):
            if f.uid == self.surv_uid:
                f.origins = frozenset((e, i, k, 1) for (e, i, k, g) in f.origins)
                f.cid = f.media_cid()

    def volume_ok(self, e):
        return self.hidden is None

    def go_away(self):
        self.hidden = {p: f for p, f in self.fs.items() if is_dest(p)}
        for p in self.hidden:
            del self.fs[p]

    def come_back(self):
        self.unplugged = False
        self.swapped = False
        if self.hidden is not None:
            for p, f in self.hidden.items():
                if p not in self.fs:
                    self.fs[p] = f
            self.hidden = None

    def unplug(self):
        """N12: the removable destination pulled mid-step. Its write cache is lost like a power cut's (every name
        operation there not yet synced undone, its unsynced data torn); the run lives on and every access to the
        drive fails until it is plugged back at the next push."""
        keep = []
        for op in reversed(self.pending):
            if not is_dest(op[2]):
                keep.append(op)
                continue
            self.undo(op)
        self.pending = list(reversed(keep))
        for path, f in list(self.fs.items()):
            if is_dest(path) and not f.synced and f.content in ("full", "short"):
                f.content = "torn"
                f.cid = ("p", f.uid)
            elif is_dest(path) and not f.synced and f.cid[0] == "n":
                f.cid = ("p", f.uid)         # v17: an unflushed FAT nonce lost with the pull
                f.sha = f.bytes_id(0)
        self.go_away()
        self.unplugged = True

    def undo(self, op):
        if op[1] == "mv":
            _, _, src, dst, f = op
            if self.fs.get(dst) is f and src not in self.fs:
                self.fs[src] = self.fs.pop(dst)
                self.left_name(dst, f)   # (v21, F1: the cut took the file off that name)
        elif op[1] == "ln":
            _, _, dst, f = op
            if self.fs.get(dst) is f:
                del self.fs[dst]
        elif op[1] == "cr":
            _, _, path, f = op
            if self.fs.get(path) is f:
                del self.fs[path]        # a create whose folder was never synced: the name is gone
                self.left_name(path, f)
                if self.shape.reuse_id and is_dest(path) and not any(g is f for g in self.fs.values()):
                    self.free_ids.append(f.id)   # (v21, F1: the cut freed its id; the volume's next create takes it)
        else:
            _, _, path, f = op
            if path not in self.fs:
                self.fs[path] = f

    # ---- crash, power cut, third parties ---------------------------------------------------------------------
    def latest(self, m):
        best = {}
        for p in sorted(self.fs):
            if not p.startswith(m + ":journal/"):
                continue
            ct = self.fs[p].content
            if not isinstance(ct, dict) or ct.get("version") != 1:
                continue
            for eid, e in ct["entries"].items():
                if eid not in best or e["rev"] > best[eid]["rev"]:
                    best[eid] = e
        return best

    def clean_restart(self, m):
        """v18 (the boot adversary): our machine restarts cleanly: every pending operation of this machine committed,
        every cached byte written out (a drive whose syncs prove nothing is flushed at its unmount), a later boot."""
        self.boot += 1
        self.pending = [op for op in self.pending if op[0] not in (m, "tp")]
        self.jpending[m] = []
        for path, f in list(self.fs.items()):
            if is_rec(path) and f.maker[0] in (m, "tp", "X", "P") and not (is_dest(path) and self.shape.network):
                f.synced = True

    def crash(self, m, r, quit=False, side=False, final=False):
        """side (v17, S24x): the VM clone beside us stops for good; our run, the server and our connection go on.
        final (v18): the cut after a clean last run (in server-live mode the only cut at our own crash)."""
        for key in self.inflight.get(m, set()):
            if not quit:                 # a crash while an attempt of that piece ran (scan, finish): it counts
                key = (m,) + key             # (a clone's crashes are its own, not ours)
                self.attempt_crashes[key] = self.attempt_crashes.get(key, 0) + 1
        self.inflight[m] = set()
        if not side:
            # v22 (H8): a restart outlasts DELETE_SETTLE's window (a second): a delete's pending answers end with it,
            # and the next run's StateDir list starts empty
            self.settle_hits = {}
        if self.shape.durable and self.power and not quit and not side and m == "m1":
            # v19 (S54, NONCE's case): our power cut leaves the server holding our open target (sharing none) as a
            # durable handle that answers 32 to every other open for a few pushes (v25: v19's claim handle is gone)
            for e in self.latest("m1").values():
                if e.get("phase") not in RANK:
                    continue
                for pl in place_records(e):
                    t = pl.get("target")
                    if t and t in self.fs and pl.get("placed") is None and not pl.get("same"):
                        self.durable[t] = DURABLE_PUSHES
        if not side:
            self.unplugged = False
        if self.server and not quit and not side and (final or not self.live):
            self.server_cut()            # v16: the server loses power at the instant our process dies
        if self.restart and not quit and not side:
            self.clean_restart(m)
        if self.power and not quit:
            self.boot += 1
            torn_now = set()
            for path, f in list(self.fs.items()):
                # only this machine's unsynced writes tear (another machine's data is on its own path to disk)
                if is_rec(path) and not f.synced and f.content in ("full", "short") and f.maker[0] == m:
                    if is_dest(path) and self.shape.dkind == "Virtual":
                        self.drive_loses(f, path)    # (v18: Brandon's owned loss on Virtual only; Unlisted holds)
                    f.content = "torn"
                    f.cid = ("p", f.uid)
                    f.sha = f.bytes_id(0)
                    torn_now.add(f.uid)
                elif is_rec(path) and not f.synced and f.cid[0] == "n" and f.maker[0] == m:
                    # v17 (V round 16 M3): FAT keeps the directory entry and loses the unflushed nonce cluster
                    f.cid = ("p", f.uid)
                    f.sha = f.bytes_id(0)
            if self.shape.held_kind and m == "m1":
                # v21 (F1; round 20 V Major 1, traps M1): the cut rolls a held final back: the drive keeps its record
                # (the file id and the creation time) but loses the tail and the last write time (an NTFS log tail on a
                # drive that lies about flushes, a FAT entry chkdsk trims): a shorter length, an earlier modified time
                for p in sorted(q for q in self.fs if q.startswith("m1:held/")):
                    rec = self.fs[p].content
                    g = self.fs.get(rec.get("final"))
                    if rec.get("state") in ("Holding", "Held") and g is not None and g.uid in torn_now and \
                            g.size == rec["len"]:
                        g.size -= 1
                        g.mtime = g.ctime
            kinds = {"del": "d", "cr": "c", "mv": "m", "ln": "m"}
            who = (m,) if side else (m, "tp")
            mine = [op for op in self.pending if op[0] in who]
            keep = [op for op in self.pending if op[0] not in who]
            if self.order is None:
                # V round 14 M2: the cut keeps one subset of the kinds not yet durable and undoes the rest
                lost = [op for op in mine if kinds[op[1]] not in self.keep]
            else:
                # v16 (V round 15 M2): each volume keeps an ordered prefix (or, adversarially, the newest only)
                lost = []
                for vol in ("D", "W"):
                    ops = [op for op in mine if op_folder(op) == vol]
                    if self.order == "first":
                        lost += ops[1:]
                    elif self.order == "prefix":
                        lost += ops[-1:]
                    else:
                        lost += ops[:-1]
            lost_ids = {id(op) for op in lost}
            for op in reversed(mine):
                if id(op) in lost_ids:
                    if is_dest(op[2]) and self.shape.dkind == "Virtual":
                        self.drive_loses(op[-1], op[3] if op[1] == "mv" else op[2])
                        if op[1] == "mv":
                            self.drive_loses(op[-1], op[2])
                    self.undo(op)
            self.drive_settle()
            self.pending = keep
            jl = self.jpending[m]
            if self.order is None:
                jlost = [op for op in jl if not (("m" if op[0] == "rename" else "d") in self.keep)]
            elif self.order == "first":
                jlost = jl[1:]
            elif self.order == "prefix":
                jlost = jl[-1:]
            else:
                jlost = jl[:-1]
            for op in reversed(jlost):
                if op[0] == "rename":
                    _, src, dst = op
                    if dst in self.fs and src not in self.fs:
                        self.fs[src] = self.fs.pop(dst)
                else:
                    _, path, f = op
                    if path not in self.fs:
                        self.fs[path] = f
            self.jpending[m] = []
        if m == "m1":
            self.drop_fds(excuse=not quit)   # (the run's descriptors close with it, after what the cut undid)
        if side:
            return
        self.held.clear()
        if self.shape.dcomp and not quit:
            for path, f in self.fs.items():
                if is_dest(path):
                    self.next_id += 1
                    f.id = self.next_id      # a composite destination's ids do not survive a reconnect
        if m != "m1":
            return
        sh = self.shape                  # (a survivor outlives a crash of the run judging it: it ends at a push)
        if r == 0 and sh.away and not quit:
            self.go_away()
        if r == 0 and sh.swap and not quit:
            self.go_away()               # v16 (S23): another drive answers at the destination's path
            self.swapped = True
        latest = self.latest("m1")
        for eid, e in latest.items():
            if e.get("phase") not in RANK:
                continue
            i = e["cur"]
            if i >= len(e["pieces"]):
                continue
            p = spec_piece(self, e, i)
            cx = Ctx(self, "m1", "?", False)
            if p.vanish == "restart_keep" and (eid, i) not in self.vanish_done and e["phase"] == "Keeping":
                k = e["keeping"]
                st = k["steps"][k["next"]] if k["next"] < len(k["steps"]) else None
                if st and st[0] == "Copy" and st[4]:
                    src = rpath(cx, e, st[1])
                    pl = st[4]
                    if src and (st[2]["k"][1] in self.fs or (pl.get("target") and pl["target"] in self.fs)):
                        self.tp_delete(src, (eid, i, None))
                        self.vanish_done.add((eid, i))
            if p.vanish == "restart_move" and (eid, i) not in self.vanish_done and e["phase"] == "Keeping":
                k = e["keeping"]
                st = k["steps"][k["next"]] if k["next"] < len(k["steps"]) else None
                if st and st[0] == "Move":
                    src = rpath(cx, e, st[1])
                    if src:
                        self.tp_delete(src, (eid, i, int(st[1]["k"][3].split("-")[1])))
                        self.vanish_done.add((eid, i))
            if p.vanish == "restart" and (eid, i) not in self.vanish_done and e["part"] \
                    and e["phase"] == "Copying":
                src = rpath(cx, e, e["part"])
                if src:                      # the local source deleted by someone while we were down (S3)
                    self.tp_delete(src, (eid, i, None))
                    self.vanish_done.add((eid, i))
        if sh.foreign and not quit:
            self.foreign_takes(latest)

    def foreign_takes(self, latest):
        """Between our runs another computer (a removable drive it saw; v15: InPlace) or another machine on the share (a
        Staged destination) makes its own 0-byte file at each free final name our journal names but has not made yet
        (it found the name free). It never makes one of our tokened names."""
        names = set()
        for eid, e in latest.items():
            if e.get("phase") not in RANK:
                continue
            ps = e["piece_stem"]
            if ps:
                names.add(ps["stem"] + (".gif" if e["gif"] and not e["gif"]["failed"] else ".mp4"))
            if e["final_path"]:
                names.add(e["final_path"])
            if e["copying"]:
                names.add(e["copying"]["final"])
                if e["copying"]["ren"]:
                    names.add(e["copying"]["ren"]["to"])
            if e["keeping"]:
                for st in e["keeping"]["steps"]:
                    if st[0] in ("Move", "Copy"):
                        names.add(st[2]["k"][1])
        # v21 (F1, S39f, S39t): the final a HeldRecord holds for, once a cut took it off its name, is a free name too
        if self.shape.held_kind and (self.shape.reuse_id or self.shape.tunnel):
            for p in sorted(q for q in self.fs if q.startswith("m1:held/")):
                rec = self.fs[p].content
                if rec.get("state") in ("Holding", "Held"):
                    names.add(rec["final"])
        for n in sorted(names):
            if n not in self.fs and self.hidden is None and split_t(n) is None and is_dest(n):
                self.foreign_file(n)

    def clone_state(self, copied):
        """A block copy of the state folder: the journal and (v16, V round 15 M11) the whole rec-work and backups/,
        which the copy carries to its own machine (W/ to X/, B/ to Y/)."""
        for p in list(self.fs):
            f = self.fs[p]
            if p.startswith("m1:"):
                g = File(f.uid, f.id, dc(f.content), f.size, f.origins, f.maker, f.ctime, cid=f.cid)
                self.fs["m2:" + p[3:]] = g
            elif p[:2] in ("W/", "B/") and not copied:
                self.uid += 1
                g = File(self.uid, f.id, f.content, f.size, f.origins, ("m2", f.maker[1]), f.ctime, cid=f.cid)
                g.sha, g.synced = f.sha, f.synced
                self.fs[("X/" if p[0] == "W" else "Y/") + p[2:]] = g
        self.m2_eids = set(self.latest("m2"))

    def drop_fds(self, excuse):
        """The live run's descriptors close (M20). A part only they still held is lost: a third party's wipe when a
        crash closed them first (excused, the vanish rules name it), ours when the run ended without copying it
        back (P1)."""
        live = {id(f) for f in self.fs.values()}
        held = dict(self.fds)
        self.fds.clear()
        for uid, f in held.items():
            if id(f) not in live and excuse:
                for o in f.origins:
                    if self.holders(o) < QUALITY.get(f.content, 0):    # (a part copied back holds them still)
                        if isinstance(o[2], int):                      # (v18: one unit per part, not per stream)
                            self.vanished.append((o[0], o[1], o[2], uid))
                        self.tp_lost.add(o[:3])

    def finals_of(self, f):
        """The final names a file sits at (what a backup notice names)."""
        return {p for p, g in self.fs.items() if g is f and is_dest(p) and not split_t(p)}

    def send(self, c, eid, answer, recovered):
        self.sends.append((c.m, eid, dc(answer), recovered))


class Ctx:
    """One run of Snapflare on one machine (its token, its state folder, its in-memory sets)."""

    def __init__(self, w, m, run, first, copied=False):
        self.w, self.m, self.run, self.first, self.copied = w, m, run, first, copied
        self.F = w.F
        self.waiting = {}
        self.known = set()
        self.started = set()
        self.start_pos = {}
        self.deferred = []
        self.wrote_answer = set()
        self.stopped = False
        self.quit_kind = None
        self.unclaimed = set()
        self.sent = set()
        self.nc = set()             # v17: entries this run parked NotConfirmed
        # (v25, X11l: v18 to v21's claim memory, claim_own, claim_watch, the AnotherCopy set, the beats and the record
        # pass counters, went with the claim)
        self.rng = None             # v18 (S50r): a random stream shared with a split clone ([next value])
        self.clicks = {}            # v18: the person's click this run applies (the start a week later)
        self.lost = False           # v19 (V round 18 Minor 5): a server restart or a sleep ended this life's handles
        self.del_busy = False       # v20 (CHECKED_BUSY): the last DeleteChecked's DELETE open answered 32
        self.del_err = False        # v21 (F3, DISP_FALLBACK removed): the last DeleteChecked's disposition answered 87
        self.deleted = set()        # v22 (H8): StateDir.deleted, the names this run deleted or renamed away
        self.in_drive = False

    def draw(self):
        """A value from the OS random source (v18): this machine's own, or a stream a split clone shares (Z63)."""
        if self.rng is not None:
            self.rng[0] += 1
            return self.rng[0]
        return self.w.tick()

    def loc(self, path):
        """v16 (V round 15 M11): rec-work and backups/ are per machine; a clone's copy of W/ is its own X/."""
        if self.m == "m2" and path[:2] in ("W/", "B/"):
            return ("X/" if path[0] == "W" else "Y/") + path[2:]
        return path

    def jdir(self):
        return self.m + ":journal/"

    def jpath(self):
        return self.jdir() + self.run + ".json"

    def jfiles(self):
        return sorted(p for p in self.w.fs if p.startswith(self.jdir()))

    def own(self):
        f = self.w.fs.get(self.jpath())
        return f.content["entries"] if f else {}

    def eids(self):
        return sorted(self.own())

    def entry(self, eid):
        e = self.own().get(eid)
        return dc(e) if e is not None else None

    def raw(self, eid):
        """The stored entry itself, for a caller that only reads it (no copy; journal writes always copy)."""
        return self.own().get(eid)

    def put(self, eid, e):
        w = self.w
        p = self.jpath()
        f = w.fs.get(p)
        ents = dict(f.content["entries"]) if f else {}
        if e is None:
            ents.pop(eid, None)
        else:
            e["rev"] += 1
            ents[eid] = e            # (every caller hands a copy it no longer uses; reads copy it again)
            note_entry(w, e)         # (v21, F8: --orders' Shape lines)
        w.fs[p] = w.jfile({"version": 1, "entries": ents})
        w.jpending[self.m] = []      # the write's folder sync covers every earlier rename and delete there

    def jrename(self, src, dst):
        w = self.w
        if src not in w.fs or dst in w.fs:
            return False
        w.fs[dst] = w.fs.pop(src)
        w.jpending[self.m].append(("rename", src, dst))
        return True

    def jdelete(self, path):
        w = self.w
        f = w.fs.pop(path, None)
        if f is not None:
            w.jpending[self.m].append(("delete", path, f))


# ---------------------------------------------------------------------------------------------------------------
# Names, identity, journal writes
# ---------------------------------------------------------------------------------------------------------------

def cands(c, e, ref):
    k = ref["k"]
    if k[0] == "F":
        return [k[1]]
    _, final, origin, kind = k
    final = c.loc(final)
    out = [tname(final, origin, kind)]
    for L in e["lineage"] + [c.run]:
        if L != origin:
            out.append(tname(final, L + "~" + origin, kind))
    return out


def rpath(c, e, ref):
    for p in cands(c, e, ref):
        c.w.gone_check(p)
        if p in c.w.fs:
            return p
    return None


def at(step, path):
    """A file step's yield with its target role, which the trace fixture hashes too (V round 14 Minor 4)."""
    return step + "@" + kind_of(path)


def make_name(c, ref):
    """The name this run creates a tokened file under: its own token, or its claim form of the ref's origin."""
    _, final, origin, kind = ref["k"]
    return tname(c.loc(final), origin if origin == c.run else c.run + "~" + origin, kind)


def fat_path(w, path):
    """v16 (FAT_KEY): a final name on a built-in FAT or exFAT destination, whose ids a rename or remount renumbers."""
    return w.shape.fat and not w.shape.staged and is_dest(path)


def same_ref(c, path, ref):
    """A final-name file is the one the ref names: by its id, or (FAT_KEY) on FAT by its content identity. (v21: named
    same_ref; `same_file` is CONTRACT.md's FileIdentity predicate below, F2.)"""
    f = c.w.fs[path]
    if fat_path(c.w, path) and "FAT_KEY" in c.F:
        return ref.get("cid") is not None and fkey(f) == ref["cid"]
    return ref["id"] is not None and f.id == ref["id"]


def ours(c, e, ref):
    if ref is None:
        return False
    w = c.w
    p = rpath(c, e, ref)
    if p is None:
        return False
    f = w.fs[p]
    if ref["k"][0] == "T":
        # a tokened name of this lineage is ours by its name (v15: no other run makes a name with this lineage's
        # tokens, and no other machine reaches the volume). A journaled id that differs is our own re-create
        # after a power cut undid the first create (M1); the next write that names the file journals it again.
        # (v14 also asked the id to match where known.)
        return "TOKEN_NAMES" in c.F or ref["id"] is None or f.id == ref["id"]
    if ref["id"] is not None or (fat_path(w, p) and ref.get("cid") is not None):
        return same_ref(c, p, ref)
    if "TOKEN_NAMES" in c.F:
        return False                 # a final name whose identity was never journaled is never ours
    after = ref.get("after")
    return after is not None and w.shape.birth and f.size == 0 and f.ctime > after   # v13's no-id rule


def stamp(c, ref, path):
    """The identity to journal for a file this run just made or moved (v16, FAT_KEY: on FAT its content identity
    too, which a rename or a remount keeps)."""
    f = c.w.fs[path]
    r = dc(ref)
    r["id"] = f.id
    r["cid"] = fkey(f) if c.w.shape.fat else None
    return r


def all_refs(e, live_only=False):
    out = []
    start = e["cur"] if live_only else 0
    for i in range(start, len(e["pieces"])):
        out += e["pieces"][i]
    if e["part"]:
        out.append(e["part"])
    out += e["roles"] + e["work_deleted"] + e["undeleted"]
    if e["placeholder"]:
        out.append(e["placeholder"])
    if e["piece_stem"] and e["piece_stem"]["hold"]:
        out.append(e["piece_stem"]["hold"])
    if e["keeping"]:
        for st in e["keeping"]["steps"]:
            for x in st[1:4]:
                if isinstance(x, dict) and "k" in x:
                    out.append(x)
    return out


def pl_names(c, pl):
    """Every destination name a place record (PlaceLog's records) names: the nonce target and every older one, the
    final, a renaming's `to` and a replace's old-part, the placed path (v17: no backup)."""
    out = set()
    if not pl:
        return out
    for p in [pl.get("target"), pl.get("final")] + list(pl.get("older", [])):
        if p:
            out.add(p)
    ren = pl.get("ren")
    if ren:
        out.add(ren["to"])
        if ren.get("old"):
            out.add(ren["old"])
    if pl.get("placed"):
        out.add(pl["placed"]["path"])
    return out


def place_records(e):
    out = []
    if e["copying"]:
        out.append(e["copying"])
    if e["keeping"]:
        for st in e["keeping"]["steps"]:
            if st[0] == "Copy" and st[4]:
                out.append(st[4])
    return out


def names_of(c, e):
    if e is None:
        return set()
    out = set()
    for r in all_refs(e):
        out.update(cands(c, e, r))
    for k in ("final_path",):
        if e[k]:
            out.add(e[k])
    for pl in place_records(e):
        out |= pl_names(c, pl)
    if e["keeping"]:
        for st in e["keeping"]["steps"]:
            if st[0] == "Drop":
                out.update(st[1])
    if e["piece_stem"]:
        out.add(e["piece_stem"]["stem"] + ".mp4")
    for p in e["left"] + e["unfinished"]:
        out.add(p)
    for cb in e.get("copyback", []):
        out.add(c.loc(cb["name"]))
    return out


def jw(c, eid, step, fn, late=False):
    """A journal write: fn changes a copy of the entry (returning "clear" removes it). A write that drops the name
    of a file deleted but not yet durable first syncs the recordings folder (SyncDeletes, V round 13 M4). late
    (v19): fn is applied again after the step's own crash point, so what it reads is read at the write."""
    w = c.w
    old = c.raw(eid)
    new = dc(old)
    if fn(new) == "clear":
        new = None
    pend = w.pending_del_paths(c) if "DURABLE_DELETE" in c.F else set()
    if pend and ("DELETE_PAST" in c.F or (names_of(c, old) - names_of(c, new)) & pend):
        # a delete whose name this write drops (V round 13 M4), or that it moves past while still naming the file
        # (DELETE_PAST, the v14 model's find), is made durable first: a power cut would bring the file back with
        # nothing left to delete it
        yield "SyncDeletes"
        for fo in sorted({folder_of(p) for p in pend}):
            w.sync_folder(c, fo)             # each folder holding such a delete (a pulled drive's sync fails)
    yield step
    if late:
        old = c.raw(eid)
        new = dc(old)
        if fn(new) == "clear":
            new = None
    if new is not None and old is not None and "START_RESET" in c.F and pos(new) > pos(old):
        new["rs"] = 0                # V round 13 M9: any (piece, phase) progress, ClosePiece included
    if step in ATTEMPT_ENDS and old is not None:
        w.inflight.setdefault(c.m, set()).discard(skey(old))
    c.put(eid, new)
    if step == "RecordRenaming" and w.olog is not None and new is not None:
        # v21 (F8): the capability this RecordRenaming journaled, for --orders' form
        olds = place_records(old) if old is not None else []
        for k, pn in enumerate(place_records(new)):
            po = olds[k] if k < len(olds) else {}
            if pn.get("ren") and pn.get("ren") != po.get("ren"):
                w.olog.append((w.okeys.get(c.m), "cap:" + pn["ren"]["cap"]))
                break
    if step == "CountAttempt":
        w.inflight.setdefault(c.m, set()).add(skey(old))


def skey(e):
    """An attempt's crash bookkeeping is kept per shape piece (v16: a split piece's parts share it)."""
    i = e["cur"]
    if i >= len(e["sp"]):
        return (e["eid"], i, None)
    first = e["pieces"][i][0]["k"][3] if e["pieces"][i] and e["subs"][i] else None
    return (e["eid"], e["sp"][i], first)


# the writes that end an attempt (the model's bookkeeping of which crashes an attempt's count must cover)
ATTEMPT_ENDS = {"RecordPlacing", "RecordFailure", "RecordGifFailed", "RecordWorkDeleted", "RecordKeeping",
                "RecordInterrupted", "ReturnToRemux", "ParkFolderMissing"}


def v13_start_reset(c, eid):
    """v13 (START_RESET removed): recovery_starts back to 0 only when a recovery ends, uncrashed, with the entry
    waiting or in a later phase than it started (no step of its own in v13's form)."""
    e = c.entry(eid)
    sp = c.start_pos.get(eid)
    if e is None or sp is None or e["rs"] == 0:
        return
    if e["parked"] or RANK.get(e["phase"], 0) > sp[1]:
        e["rs"] = 0
        c.put(eid, e)


def do_move(c, src, dst):
    """A no-replace move after its own step's yield: one call (renameat2 RENAME_NOREPLACE, renamex_np RENAME_EXCL,
    Windows the exclusive handle's FileRenameInfo with ReplaceIfExists FALSE), or on a link-only volume `link`
    then `unlink`, two calls with a crash point between them (V round 13 Minor 6), the folder synced between them
    (LINK_SYNC, V round 14 M2). It answers Moved, Taken, Busy or SourceGone (V round 14 C1)."""
    w = c.w
    if not w.shape.link:
        return w.move(c, src, dst)
    r = w.link(c, src, dst)
    if r != "Moved":
        return r
    if "LINK_SYNC" in c.F:
        yield at("SyncFolder", dst)
        w.sync_folder(c, folder_of(dst))
    yield at("UnlinkOld", src)
    w.unlink(c, src)
    return "Moved"


def delete_ref(c, e, r, step):
    """Delete a file the entry names, by identity. A tokened name is ours by its name and is unlinked by name; a
    final name goes through the del-rename (DEL_RENAME, V round 14 M11): renamed with no replace to
    <final>.<token>.del, the renamed file's identity checked, then unlinked (UnlinkDel), or renamed back on a
    mismatch, so a file someone put at that name inside our step is never deleted. Answers whether it was ours
    and is gone."""
    w = c.w
    p = rpath(c, e, r)
    if p is None:
        return True
    if win() and (r["k"][0] != "T" or step == "DeletePlaceholder"):
        # v19 (D8, V round 18 Major 4, CONTRACT.md's WINDOWS_ONLY): Windows' one-step delete of a final name by
        # identity, DeleteChecked: open by name with DELETE, the identity checked on that handle, the disposition set,
        # one crash point in place of the del-rename trio; a file someone put at the name inside the step is untouched
        yield at("DeleteChecked", p)
        if step in w.shape.busy_push and step not in w.busy_push_free:
            w.busy_push_hit.add(step)            # (v20, N13: the DELETE open answers 32 for the rest of this push)
            c.del_busy = True
            return False
        w.race_at(c, step, p)
        if r["k"][0] != "T" and not same_ref(c, p, r):
            return False
        if w.shape.fat:
            # v21 (F3; round 20 V Major 4, M Major 4: the WDK fastfat source, Rust std's windows delete): FAT32 and
            # exFAT answer FileDispositionInfoEx with 87; DISP_FALLBACK sets FILE_DISPOSITION_INFO (class 4) on the
            # same handle, closed before the next step, and a create or rename onto the name right after may meet the
            # delete still pending (183 or 5), DELETE_SETTLE's case; removed, the 87 ends the call Io
            if "DISP_FALLBACK" not in c.F:
                c.del_err = True
                return False
            gone = w.delete(c, p)
            if gone:
                w.settle_hits[p] = SETTLE_HITS
            return gone
        return w.delete(c, p)
    if r["k"][0] == "T":
        yield at(step, p)
        return w.delete(c, p)
    yield at(step, p)
    w.race_at(c, step, p)
    if "DEL_RENAME" not in c.F:
        return w.delete(c, p)            # v14: check, then unlink by name
    dn = tname(p, c.run, "del")
    got = w.move(c, p, dn, check_maker=False)
    if got == "SourceGone":
        return True
    if got != "Moved":
        c.del_busy = got == "Busy"       # (v20: CHECKED_BUSY's caller rule is OS-neutral)
        return False                     # Busy (or our own del name left by a crash: swept at the job start)
    yield at("CheckDel", dn)             # v16 (V round 15 M2): its own crash point; the sweep covers a cut here
    if not same_ref(c, dn, r):
        w.move(c, dn, p, check_maker=False)  # not ours: back under its name, untouched
        if "DEL_BACK_SYNC" in c.F:
            w.sync_folder(c, folder_of(p))   # V round 15 M2: the rename-back durable before any other step
        return False
    yield at("UnlinkDel", dn)
    return w.delete(c, dn)


def final_refs(c, e):
    """Every final-name ref with a journaled identity the entry names (a T hold's placeholder at its final name
    included), the names a del-rename may have left under `<final>.<token>.del`."""
    out = [r for r in all_refs(e) + [x for x in [e["placeholder"]] if x] if r["k"][0] == "F" and
           (r["id"] is not None or r.get("cid") is not None)]
    ps = e["piece_stem"]
    if ps and ps["hold"] and ps["hold"]["k"][0] == "T" and ps["hold"]["id"] is not None:
        out.append({"k": ("F", ps["stem"] + ext_of(e, e["cur"], c.w)), "id": ps["hold"]["id"],
                    "cid": ps["hold"].get("cid")})
    return out


def sweep_dels(c, e):
    """The job start's sweep of our own del names (a crash between DeletePlaceholder's rename and UnlinkDel): a
    `<final>.<token>.del` of the entry's lineage whose identity matches a final name the entry names is unlinked;
    v16 (DEL_SWEEP_BACK, V round 15 M2) one that is not ours is someone's file a cut caught inside our check: renamed
    back to its final name with no replace, or to a fresh name named in the notice."""
    w = c.w
    if win():
        return                           # (v19: Windows makes no del name, so there is nothing to sweep)
        yield
    refs = {}
    for r in final_refs(c, e):
        refs.setdefault(r["k"][1], []).append(r)
    for path, rs in sorted(refs.items()):
        for L in e["lineage"] + [c.run]:
            dn = tname(path, L, "del")
            if not w.exists(dn):
                continue
            if any(same_ref(c, dn, r) for r in rs):
                yield at("UnlinkDel", dn)
                w.delete(c, dn)
            elif "DEL_SWEEP_BACK" in c.F:
                yield at("CheckDel", dn)
                got = w.move(c, dn, path, check_maker=False)
                if got == "Taken":
                    fresh = claim_stem(c, e) + path[path.index("."):]
                    got = w.move(c, dn, fresh, check_maker=False)
                    if got == "Moved":
                        w.foreign[fresh] = w.foreign.pop(path, w.fs[fresh].uid)
                        w.notices.append((c.m, "moved-back", fresh))
                if got == "Moved":
                    w.sync_folder(c, folder_of(path))


def unlink_twins(c, e, ref, keep):
    """A crash between a link and its unlink leaves two names of one file: the extra lineage names are unlinked."""
    w = c.w
    f = w.fs.get(keep)
    for p in cands(c, e, ref):
        if p != keep and w.fs.get(p) is f and f is not None:
            yield "UnlinkOld"
            w.unlink(c, p)


def new_mem():
    return dict(removed=set(), add_und=[], any_video=False, hint=None, fresh=set(), gif_fresh=False)


def apply_mem_fn(mem):
    def apply_mem(x):
        x["undeleted"] = [u for u in x["undeleted"] if rk(u) not in mem["removed"]] + \
                         [dc(u) for u in mem["add_und"] if rk(u) not in {rk(v) for v in x["undeleted"]}]
        mem["removed"].clear()
        mem["add_und"] = []
    return apply_mem


def leftovers(c, e, mem):
    und = [u for u in e["undeleted"] if rk(u) not in mem["removed"]]
    return bool(und) or any(ours(c, e, r) for r in e["work_deleted"])


def ext_of(e, i, w):
    g = e["gif"]
    if e.get("direct"):
        return ".mov"
    return ".gif" if (g and not g["failed"]) else ".mp4"


def spec_piece(w, e, i):
    """The shape's piece a journal piece came from (v16: a split piece's parts are journal pieces of their own)."""
    return w.spec[e["eid"]][e["sp"][i]]


# ---------------------------------------------------------------------------------------------------------------
# The protocol. Each `yield NAME` is a crash point; the step's effect runs only after it resumes.
# ---------------------------------------------------------------------------------------------------------------

def parse_jname(name, exact):
    if exact:
        if name.endswith(".json.tmp"):
            base, kind = name[:-9], "tmp"
        elif name.endswith(".json"):
            base, kind = name[:-5], "json"
        else:
            return None
        parts = base.split("~")
        if len(parts) > 2 or not all(is_token(x) for x in parts):
            return None              # a set-aside .bad-<ms> file, or anything else: never claimed
        return kind, parts[0], parts[-1] + (".json" if kind == "json" else ".json.tmp")
    # v13: every file in journal/ whose owner part is not this run is a journal
    owner = name.split("~")[0].split(".")[0]
    rest = name.split("~", 1)[1] if "~" in name else name
    return "json", owner, rest


def claim_one(c, path, rest):
    """X11a (7): claim one Dead owner's journal file, merge it by rev, write synced, delete it. None is Gone."""
    w, F = c.w, c.F
    yield "ClaimJournal"
    to = c.jdir() + c.run + "~" + rest
    if not c.jrename(path, to):
        return None
    f = w.fs[to]
    if not isinstance(f.content, dict):          # unparseable: set aside with a notice (only v13's listing reaches it)
        yield "SetAside"
        c.jrename(to, c.jdir() + c.run + "~" + rest.split(".")[0] + ".bad-%d.json" % w.tick())
        w.notices.append((c.m, "unreadable"))
        return []
    if f.content["version"] > 1 and "CLAIM_EXACT" in F:
        w.notices.append((c.m, "newer"))     # claimed and kept unread, with the update notice
        return []
    yield "MergeJournal"
    own = dict(c.own())
    for eid, e in f.content["entries"].items():
        e = dc(e)
        if "lineage" in e and c.run not in e["lineage"]:
            e["lineage"].append(c.run)
        if eid not in own:
            own[eid] = e
        else:
            a = own[eid]
            if "REV" in F:
                other = e["rev"] > a["rev"]
            else:                                # v12: the newer phase wins
                other = RANK.get(e["phase"], 0) > RANK.get(a["phase"], 0)
            if other:
                own[eid] = e
    w.fs[c.jpath()] = w.jfile({"version": 1, "entries": own})
    w.jpending[c.m] = []
    merged = sorted(f.content["entries"])
    if "ORDER" in F:
        yield "DeleteClaimed"
        c.jdelete(to)
    else:
        c.deferred.append(to)
    return merged


def claims(c):
    """Recovery's first pass: each journal file of a Dead owner claimed; a Live owner's entries parked WriterLive."""
    w, F = c.w, c.F
    exact = "CLAIM_EXACT" in F
    for path in c.jfiles():
        name = path[len(c.jdir()):]
        got = parse_jname(name, exact)
        if got is None:
            continue
        kind, owner, rest = got
        if owner == c.run:
            continue
        if w.read_live(c, owner) == "Held" and "LIVE_PARK" in F:
            f = w.fs[path]
            if kind == "json" and isinstance(f.content, dict) and f.content.get("version") == 1:
                c.waiting[path] = sorted(f.content["entries"])
            continue
        if kind == "tmp":
            yield "ClaimTemp"
            to = c.jdir() + c.run + "~" + rest
            if not c.jrename(path, to):
                continue
            yield "DeleteTemp"
            c.jdelete(to)
            continue
        merged = yield from claim_one(c, path, rest)
        if merged:
            c.known.update(merged)               # recovery answers Queued for every merged entry


def finish_claim(c, path, eid):
    """A Finish job for an entry recovery parked WriterLive: judge again; Dead is claimed; Gone reads this run's
    journal (MV round 13 M11)."""
    w = c.w
    if path in w.fs:
        got = parse_jname(path[len(c.jdir()):], True)
        if w.read_live(c, got[1]) == "Held":
            return "live"
        merged = yield from claim_one(c, path, got[2])
        if merged:
            if "GONE_READ" in c.F:
                c.known.update(merged)           # the claimer queues every merged entry
            else:
                c.known.add(eid)
        return "claimed"
    if eid in c.own() and "GONE_READ" in c.F:
        c.known.add(eid)
    return "gone"


def press(c):
    """A record press in run B before recovery's merge (V round 13 M17): its claim_set picks a stem."""
    w = c.w
    w.press_done = True
    taken = set()
    dead = set()
    for p in c.jfiles():
        ct = w.fs[p].content
        if not isinstance(ct, dict) or ct.get("version") != 1:
            continue
        for e in ct["entries"].values():
            st = stems_of(e)
            if p != c.jpath():
                dead |= st
            if "CLAIM_ALL" in c.F or p == c.jpath():
                taken |= st
    n = 2
    while True:
        stem = "S%d" % n
        if stem not in taken and not any(q.startswith(stem + ".") for q in w.fs):
            break
        n += 1
    w.press_took = stem
    w.press_dead = dead
    w.uid += 1
    w.next_id += 1
    w.fs[stem + ".mp4"] = File(w.uid, w.next_id, "empty", 0, frozenset(), ("P", c.run), w.tick())
    w.foreign[stem + ".mp4"] = w.uid


def stems_of(e):
    out = set()
    if e.get("phase") not in RANK:
        return out
    if e["piece_stem"]:
        out.add(e["piece_stem"]["stem"])
    for k in ("final_path",):
        if e[k]:
            out.add(e[k].split(".")[0])
    for it in e["placed"]:
        if it[0]:
            out.add(it[0].split(".")[0])
    if e["keeping"]:
        for st in e["keeping"]["steps"]:
            if st[0] in ("Move", "Copy"):
                out.add(st[2]["k"][1].split(".")[0])
    if e["copying"]:
        out.add(e["copying"]["final"].split(".")[0])
    for p in e["left"]:
        out.add(p.split(".")[0])
    return out


def claim_stem(c, e, extra=()):
    w = c.w
    taken = stems_of(e) | set(extra) | {e["base"]}
    if "CLAIM_ALL" in c.F:
        for p in c.jfiles():
            ct = w.fs[p].content
            if isinstance(ct, dict) and ct.get("version") == 1:
                for e2 in ct["entries"].values():
                    taken |= stems_of(e2)
    free_place = "STEM_PLACE_FREE" in c.F       # v17 (V round 16 M1 (a)): a nonce target never takes a stem
    # (v25, X11l: v18's W65 rule, another copy's claim of this piece naming its stem, went with the claim)
    n = 2
    while True:
        stem = "%s%d" % (e["base"], n)
        if stem not in taken and not any(q.startswith(stem + ".") for q in w.fs if is_rec(q)
                                         and not (free_place and place_part(q))):
            return stem
        n += 1


def shared_refs(c, e):
    return [r for r in all_refs(e, live_only=True) if r["k"][0] == "T"]


def foreign_claim(c, e, ref):
    _, final, origin, kind = ref["k"]
    final = c.loc(final)
    suffix = "~" + origin + "." + kind
    for p in c.w.fs:
        if p.startswith(final + ".") and p.endswith(suffix):
            claimer = split_t(p)[1].split("~")[0]
            if claimer not in e["lineage"] and claimer != c.run:
                return p
    return None


def claim_shared(c, eid):
    """X11a (5), (7): before acting, each shared-folder file of a dead run is claimed by the claim's own rename; a
    file another claimer holds (a VM clone's run) leaves the entry alone."""
    w = c.w
    e = c.entry(eid)
    for r in shared_refs(c, e):
        if foreign_claim(c, e, r):
            return "foreign"
    for r in shared_refs(c, e):
        p = rpath(c, e, r)
        if p is None:
            if foreign_claim(c, e, r):
                return "foreign"
            continue
        if split_t(p)[1].split("~")[0] == c.run:
            continue
        _, final, origin, kind = r["k"]
        yield at("ClaimShared", p)
        to = tname(c.loc(final), c.run + "~" + origin, kind)
        got = yield from do_move(c, p, to)
        if got == "Busy" and "BUSY_CLAIM" in c.F:
            return "busy"                # V round 14 Minor 7: never act on a file whose claim failed busy
        if got != "Moved" and foreign_claim(c, e, r):
            return "foreign"
        if got == "Moved":
            yield from unlink_twins(c, e, r, to)
    return "ok"


def all_gone(c, e):
    """EVER_BYTES (V round 14 M4): every file the entry names gone at a recovery start (a block copy of the state
    folder recovering after a run that finished these recordings, or the files removed)."""
    w = c.w
    wd = {rk(x) for x in e["work_deleted"]}
    if not any(r.get("n", 0) > 0 and rk(r) not in wd for i in range(e["cur"], len(e["pieces"]))
               for r in e["pieces"][i]):
        return False
    for r in all_refs(e, live_only=True):
        if ours(c, e, r):
            return False
    for pl in place_records(e):
        if any(w.exists(p) for p in pl_names(c, pl)):
            return False
    if any(w.exists(c.loc(cb["name"])) for cb in e.get("copyback", [])):
        return False                             # (v17: a copy-back still to judge)
    return True


PERSON_PARKS = ("NotConfirmed", "ChangedBeforeCheck", "SoundDiffers")     # (v25: AnotherCopy went with the claim)


def left_alone(c, eid):
    w = c.w
    e = c.entry(eid)
    files = []
    for r in all_refs(e, live_only=True):
        p = rpath(c, e, r)
        if p and is_rec(p) and (p, w.fs[p].uid) not in files:
            files.append((p, w.fs[p].uid))
    extra = [e["final_path"]] + list(e["left"]) + list(e["unfinished"]) + [it[0] for it in e["placed"] if it[0]]
    for pl in place_records(e):
        extra += sorted(pl_names(c, pl))
    for p in extra:
        if p and w.exists(p) and (p, w.fs[p].uid) not in files:
            files.append((p, w.fs[p].uid))
    yield from jw(c, eid, "RecordLeftAlone", lambda x: x.update(answer=["LeftAlone", sorted(files)], phase="LeftAlone"))
    c.wrote_answer.add(eid)


def excused(c, e):
    if "OWN_STOPS" not in c.F:
        return None
    if e["interrupted"]:
        return ("flag",)
    for (eid, tok) in c.w.killed:
        if eid == e["eid"] and e["consumed_kill"] != tok:
            return ("kill", tok)
    return None


def recover_start(c, eid):
    w, F = c.w, c.F
    e = c.entry(eid)
    if e["phase"] not in RANK:
        w.problems.append("P12 a newer version's entry acted on")
        return "skip"
    c.start_pos[eid] = (e["cur"], RANK[e["phase"]])
    if c.copied:
        if e["answer"] is None:          # (a copy's LeftAlone is written once; a later start only resends it)
            yield from left_alone(c, eid)
        return None
    if not w.volume_ok(e) and "VOLUME_ID" in F and e["place"] == "InPlace":
        return None
    if (e["answer"] is None or "START_RESET" not in F) and e["phase"] != "LeftAlone" and not excused(c, e) and \
            e["parked"] not in PERSON_PARKS:     # (v18 W47: a park waiting on the person crashes nothing)
        yield from jw(c, eid, "CountRecoveryStart", lambda x: x.update(rs=x["rs"] + 1))
        e = c.entry(eid)
        hist = w.starts.setdefault((c.m, eid), [])
        hist.append(pos(e))
        if e["rs"] >= 3:
            last = hist[-3:]
            if e["answer"] is not None:
                w.problems.append("P15 tombstoned after its final answer was journaled")
            elif len(set(last)) > 1:
                w.problems.append("P15 tombstoned though a start progressed %s" % last)
            yield from left_alone(c, eid)
            return None
    if "SHARE_CLAIM" in F and e["answer"] is None:
        got = yield from claim_shared(c, eid)
        if got == "foreign":
            yield from left_alone(c, eid)
            return None
        if got == "busy":
            yield from jw(c, eid, "ParkBusy", lambda x: x.update(parked="PlacementBusy"))
            c.unclaimed.add(eid)         # claimed again at its retry, before anything acts on its files
            return "skip"
    e = c.entry(eid)
    if "EVER_BYTES" in F and e is not None and e["answer"] is None and e["phase"] != "LeftAlone" and all_gone(c, e):
        yield from left_alone(c, eid)
    return None


def process(c):
    w = c.w
    if not c.first:
        if w.shape.press and c.m == "m1" and not w.press_done:
            press(c)
        yield from claims(c)
        c.known.update(c.eids())
    else:
        c.known.update(c.eids())
    todo = [e for e in c.eids() if e in c.known]
    waiting = dict(c.waiting)
    push = 0
    while push < 8:
        # (v25: v18's "up to 32 pushes while an entry waits on another copy's claim" went with the claim)
        push += 1
        for eid in todo:
            if c.entry(eid) is None:
                continue
            if not c.first and eid not in c.started:
                c.started.add(eid)
                try:
                    r = yield from recover_start(c, eid)
                except VolumeGone:
                    yield from park_missing(c, eid)
                    c.unclaimed.add(eid)
                    continue
                if r == "skip":
                    continue
            yield from drive(c, eid)
            if c.stopped:
                return
            if "START_RESET" not in c.F and not c.first:
                v13_start_reset(c, eid)
        # time passes before the next push: a stuck child ends, the survivor ends, the volume comes back (a
        # removable drive unplugged during this run is plugged back)
        w.held.clear()
        if w.setaside_hit:
            w.setaside_free = True       # (the player let go of the final it held)
        w.busy_push_free |= w.busy_push_hit      # (v19, N10w: the holder lets go after the push it was met in)
        for p in list(w.durable):                # (v19, S54: the durable handle's timeout runs out)
            w.durable[p] -= 1
            if w.durable[p] <= 0:
                del w.durable[p]
        if not c.first:
            w.end_survivor()
            w.come_back()
        elif w.unplugged:
            w.come_back()
        todo = []
        for path, eids in list(waiting.items()):
            for eid in eids:
                got = yield from finish_claim(c, path, eid)
                if got == "live":
                    continue
                if eid in c.own() and eid in c.known and eid not in todo:
                    todo.append(eid)
            if path not in w.fs:
                del waiting[path]
        for eid in c.eids():
            if eid in todo or eid not in c.known:
                continue
            e = c.entry(eid)
            if e["phase"] not in RANK:
                continue
            if eid not in c.started and not c.first:
                todo.append(eid)
            elif e["parked"] or e["undeleted"] or any(ours(c, e, r) for r in e["work_deleted"]) or (
                    e["answer"] is not None and not e["delivered"]):
                todo.append(eid)
        if not todo and not waiting:
            break
    for to in c.deferred:                # ORDER removed: the claimed file deleted only after acting
        yield "DeleteClaimed"
        c.jdelete(to)
    if not c.first:
        yield from place_record_pass(c)  # v17 (X11d (5) Z30): PartSweep's PlaceRecord pass, after its resumes
        yield from held_release(c)       # v18 (X11e (B) Z69): the held-release Files job
        yield from person_held(c)        # (v23, J4: the person's Delete copy traced as its own line)
        # (v25, X11l: v21 to v23's second record pass for a waiting ListedClaim, Deadline::ClaimPass, went with the
        # claim)


def answer_of(e, mem, F):
    if e["placed"]:
        return ["Saved", [list(x) for x in e["placed"]], sorted(e["left"]), sorted(e["unfinished"])]
    any_video = e["any_video"] if "M2" in F else mem["any_video"]
    return ["TooShort"] if any_video else ["NoFrames"]


def park_missing(c, eid):
    """Parked FolderMissing. An attempt the missing folder cut is not the input's fault: its count is undone in the
    same write (like ReturnToRemux's, V round 13 M2), so an unplugged drive never spends a piece's attempts."""
    w = c.w
    e = c.entry(eid)
    if e is None:
        return "stop"
    cut = skey(e) in w.inflight.get(c.m, set()) and (c.m, eid, e["cur"]) in w.counted \
        and "UNPLUG_ATTEMPT" in c.F

    def fn(x):
        x["parked"] = "FolderMissing"
        if cut and x["attempts"] > 0:
            x["attempts"] -= 1
            x["scan"] = False
    if e["parked"] != "FolderMissing" or cut:
        yield from jw(c, eid, "ParkFolderMissing", fn)
    return "stop"


def drive(c, eid):
    """One job of an entry. A step that meets the removable destination unplugged ends the job parked
    FolderMissing (N12); the next push, with the drive back, resumes from the journal."""
    w = c.w
    try:
        c.in_drive = True
        if eid in c.unclaimed:
            got = yield from claim_shared(c, eid)
            if got == "busy":
                return
            c.unclaimed.discard(eid)
            if got == "foreign":
                yield from left_alone(c, eid)
        yield from drive_body(c, eid)
    except (VolumeGone, KeyError) as ex:
        # (a file read or sync on the pulled drive fails with it: any KeyError for one of its paths is that error)
        c.in_drive = False
        if isinstance(ex, KeyError) and not (w.unplugged and is_dest(str(ex.args[0]))):
            raise
        if not isinstance(ex, LostHandle):
            w.unplugged = True
        yield from park_missing(c, eid)
    except SyncRefused:
        # v16 (X11c (2)): a failed sync fails its step; the entry waits for its retry, whose attempt writes a fresh
        # nonce target (a failed post-place sync: one that replaces our placed final, FRESH_REPLACE)
        c.in_drive = False

        def fn(x):
            x["parked"] = "SyncFailed"
            for pl in place_records(x):
                if pl.get("placed") and not pl.get("verified"):
                    pl["failed"] = True
        yield from jw(c, eid, "ParkBusy", fn)
    finally:
        c.in_drive = False


def copy_back(c, eid):
    """Interface M20 (HOLD_PARTS): rec-work wiped while the run lives (a cleaner, `rm -r` of the state folder; S34)
    unlinks the parts by name, but the run holds a read descriptor on each from its create until placed: a part
    missing by name is copied back from it into the re-made rec-work and its new identity journaled."""
    w, F = c.w, c.F
    e = c.entry(eid)
    if e is None or e["cur"] >= len(e["pieces"]):
        return
    inplace = e["place"] == "InPlace"
    i = e["cur"]
    sp = spec_piece(w, e, i)
    if sp.vanish == "wipe_live" and c.first and (eid, i) not in w.vanish_done:
        w.vanish_done.add((eid, i))
        for r in e["pieces"][i]:
            p = rpath(c, e, r)
            if p:
                w.tp_delete(p)           # (no unit: the run still holds the data, so its loss would be ours)
    # v17 (COPYBACK_NAME, V round 16 Minor 1): a copy-back a crash left. Whole by its journaled length and SHA-256,
    # it is renamed onto the part's name; otherwise it is a partial copy, named with the unfinished-copy words and
    # never used as the part (the part then takes the vanish rules)
    for cb in [dc(x) for x in e.get("copyback", []) if x["i"] == i]:
        name = c.loc(cb["name"])
        r = e["pieces"][i][cb["k"]]
        part = rpath(c, e, r)
        if not w.exists(name):
            nid = w.fs[part].id if part else None
            yield from jw(c, eid, "RecordCopyBack", lambda x, cb=cb, nid=nid: (
                x["copyback"].remove(cb) if cb in x["copyback"] else None,
                x["pieces"][cb["i"]][cb["k"]].update(id=nid) if nid is not None else None))
            continue
        f = w.fs[name]
        if part is not None and "COPYBACK_WHOLE" in F and (w.fs[part].size, w.fs[part].sha) == (cb["len"], cb["sha"]):
            # v18 (V round 17 Minor 9): the part is back whole (a cut undid the delete): the copy-back is a second
            # copy, deleted by name, never named as an unfinished copy
            yield at("DeleteWork", name)
            w.delete(c, name)
            yield from jw(c, eid, "RecordCopyBack", lambda x, cb=cb: x["copyback"].remove(cb))
            continue
        if part is None and (f.size, f.sha) == (cb["len"], cb["sha"]):
            to = make_name(c, r)
            yield at("PlaceCopyBack", to)
            w.move(c, name, to, check_maker=False)
            w.sync_folder(c, "W")
            nid = w.fs[to].id
            yield from jw(c, eid, "RecordCopyBack", lambda x, cb=cb, nid=nid: (
                x["copyback"].remove(cb), x["pieces"][cb["i"]][cb["k"]].update(id=nid)))
        else:
            yield from jw(c, eid, "RecordCopyBack", lambda x, cb=cb, name=name: (
                x["copyback"].remove(cb), x["unfinished"].append(name) if name not in x["unfinished"] else None))
    e = c.entry(eid)
    if ("INPLACE_HOLD" if inplace else "HOLD_PARTS") not in F:
        return
    for k, r in enumerate(e["pieces"][i]):
        if rpath(c, e, r) is not None:
            continue
        held = next((f for f in w.fds.values() if f.id == r["id"]), None)
        if held is None:
            continue
        n = w.tick()
        e = c.entry(eid)
        name = None
        if "COPYBACK_NAME" in F:
            _, final0, origin0, kind0 = r["k"]
            wfinal = final0 if is_work(final0) else "W/" + final0
            name = tname(c.loc(wfinal), "%s-n%d" % (c.run, n), "cb" + kind0)
        drop = []
        if e["place"] == "InPlace":
            # v17 (INPLACE_HOLD, X11d (8)): never back into the synced folder: into rec-work, and the entry goes on
            # Staged { CopiedBack } for the same destination; its placeholders at final names are listed and deleted
            drop = [dc(x) for x in [e["placeholder"], e["piece_stem"]["hold"] if e["piece_stem"] else None]
                    if x and ours(c, e, x)]

        def rec(x, k=k, name=name, held=held, drop=drop):
            if x["place"] == "InPlace":
                x.update(place="Staged", wdir="W/", why="CopiedBack", placeholder=None, piece_stem=None)
                for d in drop:
                    x["work_deleted"].append(dc(d))
            r2 = x["pieces"][x["cur"]][k]
            if not is_work(r2["k"][1]):
                r2["k"] = ("T", "W/" + r2["k"][1], r2["k"][2], r2["k"][3])
            if name is not None:
                x["copyback"].append(dict(i=x["cur"], k=k, name=name, len=held.size, sha=held.sha))
        if name is not None or drop or e["place"] == "InPlace":
            yield from jw(c, eid, "RecordCopyBackName", rec)
        e = c.entry(eid)
        for d in drop:
            if ours(c, e, d):
                yield from delete_ref(c, e, d, "DeleteWork")
        e = c.entry(eid)
        r = e["pieces"][i][k]
        p = name if name is not None else make_name(c, r)
        for block in (1, 2):
            yield at("CopyBack", p)
            if block == 1:
                if w.create(c, p) is None:
                    break
                w.fs[p].set("partial", 5, held.origins)
            elif w.exists(p):
                w.fs[p].set(held.content, held.size, held.origins, held.sha)
            w.fs[p].synced = False
        if not w.exists(p):
            continue
        yield at("SyncCopyBack", p)
        w.fs[p].synced = True
        w.sync_folder(c, "W")
        if name is not None:
            to = make_name(c, r)
            yield at("PlaceCopyBack", to)
            w.move(c, name, to, check_maker=False)
            w.sync_folder(c, "W")
            p = to
        w.fds[w.fs[p].uid] = w.fs[p]
        nid = w.fs[p].id
        yield from jw(c, eid, "RecordCopyBack", lambda x, k=k, nid=nid, name=name: (
            x["pieces"][x["cur"]][k].update(id=nid),
            x.update(copyback=[cb for cb in x["copyback"] if cb["name"] != name])))


# ---- place records (v17, X11d (5) Z30; backups removed by X11d (B)) ------------------------------------------

def precord_files(c):
    return sorted(p for p in c.w.fs if p.startswith(c.m + ":places/"))


def dest_state(c):
    """'ok', 'away' (offline, unplugged) or 'other' (another volume under the journaled path: S23)."""
    w = c.w
    if w.swapped:
        return "other"
    if w.hidden is not None or w.unplugged:
        return "away"
    return "ok"


def write_place_record(c, pl, names, lp=None):
    """state::write_place_record (X11d (5) Z30): places/<own>.<nonce>.json names what this placement deleted on a
    Network, Virtual or Unlisted destination (older nonce targets, a target that was not placed, a replace's
    old-part), by write_atomic; a resume that deleted more rewrites it. A target renamed onto the final is not a
    delete (a cut that undoes that place brings it back as the place's own source, UNDONE_PLACE). (v25: v20's
    `claims`, the ListedClaims, went with the claim.)"""
    w = c.w
    rp = "%s:places/%s.%s.json" % (c.m, c.run, pl["nonce"])
    old = w.fs[rp].content if rp in w.fs else None
    # v19 (D7, V round 18 Major 1): a final name in the list carries the identity it has now, just before its delete
    # (its length and modified time, and its file id where the volume keeps ids); a tokened name is never reused, so
    # its name is its identity
    ids = dict((old or {}).get("ids", {}))
    for t in names:
        if t not in ids and not split_t(t) and t in w.fs:
            ids[t] = list_ident(w, t)
    # v21 (F2): LIST_PLACED's entry carries Placed.id (and, for SAME_FILE's removed form, target_id's identity)
    lps = dict((old or {}).get("lp", {}))
    lps.update(lp or {})
    if old is not None and set(names) <= set(old["deleted"]):
        return
    yield at("WritePlaceRecord", rp)
    w.prec_key.setdefault(rp, w.okeys.get(c.m))  # (v21, F8: the placement this record belongs to, for --orders)
    w.fs[rp] = w.jfile(dict(deleted=sorted(set(names) | set(old["deleted"] if old else [])),
                            last=c.run, boot=w.boot, clean=0, ids=ids, lp=lps))
    rec = w.fs[rp].content
    note_written(w, "PlaceRecord", rec)
    if rec["deleted"]:
        note_written(w, "Deleted", [k for k in ("deleted", "ids") if k in rec])


def list_ident(w, path):
    """v19 (D7): the identity a listed final name carries: length and modified time, and the file id where the
    volume keeps ids (Windows: FileId and the volume serial). v20 (E1, CONTRACT.md's FileIdentity): length, modified
    time, creation time where the volume gives one (`birth`), and the file id where it gives one (None on the model's
    renumbering volumes, which stand for an id that cannot be read or trusted)."""
    f = w.fs[path]
    return (f.size, f.mtime, f.ctime if w.shape.birth else None, None if w.comp(path) else f.id)


def ident_same(w, want, path, full=True):
    """v20 (E1): every field present on both sides compared; FULL_IDENT removed (full False): the file id alone where
    the volume gives one (CONTRACT v19's form), else the v19 model's length and modified time. v21 (F2): the unchanged
    predicate, used only by a listed delete's repeat (Deleted.id)."""
    have = list_ident(w, path)
    want = tuple(want)
    if len(want) == 3:                   # (a v19-form record: length, modified time, id)
        want = (want[0], want[1], None, want[2])
    if not full and want[3] is not None:
        return have[3] == want[3]
    return ident_cmp(w, USE_DELETED, want, have)


def ident_now(w, path):
    """v21 (F2): the FileIdentity the file's own handle answers now, (len, modified, created where the volume gives
    one, the file id as read now). A renumbering volume (`dcomp`) changes the id at each reconnect, so an id read in
    an earlier life is another file's there; list_ident's `None` is the Deleted record's form of that."""
    f = w.fs[path]
    return (f.size, f.mtime, f.ctime if w.shape.birth else None, f.id)


def note_written(w, kind, keys):
    """v21 (F7, F8): --orders records which keys the model's writers wrote per record kind (`Shape:` lines)."""
    if w.written is not None:
        w.written.setdefault(kind, set()).update(keys)


def note_entry(w, e):
    """v21 (F7, F8): the PlaceLog records a journal write of entry `e` holds (V's StagedState, its Named and Placed),
    the identities among them as FileIdentity's positions. (v25: v21's ClaimRecord went with the claim.)"""
    if w.written is None or not isinstance(e, dict) or e.get("phase") not in RANK:
        return
    for pl in place_records(e):
        note_written(w, "StagedState", [k for k in pl if pl[k] is not None or k in ("rb", "verified")])
        note_written(w, "Named", [k for k in ("target", "final", "len", "sha", "nonce") if k in pl])
        if pl.get("ren") and pl["ren"].get("old"):
            note_written(w, "StagedState", ["ren.old"])
        if pl.get("placed"):
            note_written(w, "Placed", pl["placed"])
        for ident in (pl.get("tidf"), (pl.get("placed") or {}).get("fid")):
            if ident is not None:
                note_written(w, "FileIdentity", ["[0]", "[1]", "[2]", "[3]"])


def same_file(want, have, on="Local", created=True, net_created=True):
    """CONTRACT.md's FileIdentity::same_file (v21, F2; IDENTITY_USES): "which file": the file id (and the volume, one
    in the model) present on both sides and equal, plus the creation time when both sides have one and `created` is
    true; same_file_by_id (created False) is target_id's, read before the data. No file id on a side: False, and the
    name rules apply. v22 (H8, CONTRACT.md's `same_file(other, on)`): `on` is the destination kind; on `Network` both
    sides need a creation time (M round 21 Minor 3; `net_created` False is NET_CREATED removed, the id alone there)."""
    if want is None or have is None or want[3] is None or have[3] is None or want[3] != have[3]:
        return False
    if on == "Network" and net_created and (want[2] is None or have[2] is None):
        return False
    return not (created and want[2] is not None and have[2] is not None and want[2] != have[2])


def unchanged(want, have):
    """CONTRACT.md's FileIdentity::unchanged (v21, F2): "unchanged since read": every field present on both sides
    equal. Only a listed delete's repeat (Deleted.id) uses it."""
    return all(a == b for a, b in zip(want, have) if a is not None and b is not None)


def dest_kind(w):
    """v22 (H8): the destination's DestKind as same_file's `on` reads it (an InPlace shape's destination is Local)."""
    return w.shape.dkind if w.shape.staged else "Local"


def ident_cmp(w, tag, want, have):
    """v22 (H8): a design comparison, its predicate the call site's tag (IDENTITY_CALLS). same_file on Network is false
    unless both sides have a creation time (NET_CREATED, M round 21 Minor 3: a FAT-backed Samba share has none and
    hands a freed index to the next create); removed, the file id alone decides there."""
    pred = tag[0]
    if w.uses is not None:
        w.uses.add(tag)
    if pred == "same_file":
        return same_file(want, have, on=dest_kind(w), net_created="NET_CREATED" in w.F)
    if pred == "unchanged":
        return unchanged(want, have)
    raise AssertionError("no such predicate: " + pred)


# (v22, H2: held_same_file, the withdrawn no-byte branch's test, is gone with it; EQUAL_ONLY)


def target_same(c, pl, path, final=False):
    """target_id's comparison (v21, F2: same_file_by_id, the id read before the data): as written the journaled
    file id against the handle's; SAME_FILE removed, E1's every-field form (unchanged) against the identity journaled
    at RecordTargetId (length 0, the create's times), which our own file never matches once written. v22 (H8,
    TARGET_REREAD): a Rename target's identity is the one RecordRenaming journaled after SyncTarget, and a CreateCopy
    final's the one journaled again after its first CopyData; removed, v21's identity read before the data. (v23, J3:
    the CreateCopy half is retired; a CreateCopy final's identity is its one RecordTargetId, read before the data.)"""
    w = c.w
    f = w.fs.get(path)
    want_id = (pl.get("ren") or {}).get("ftid") if final else pl.get("tid")
    if f is None or want_id is None:
        return False
    full = (pl.get("ren") or {}).get("ftidf") if final else pl.get("tidf")
    if "SAME_FILE" not in c.F:
        return full is not None and unchanged(full, ident_now(w, path))
    if not final and "TARGET_REREAD" in c.F and (pl.get("ren") or {}).get("tidr") is not None:
        return ident_cmp(w, USE_TARGET_RENAME, pl["ren"]["tidr"], ident_now(w, path))
    if "TARGET_CREATED" in c.F and full is not None:
        # v21 (this fold's find on S39f, power modes: a cut undoes our target's create, the volume frees its id, and
        # another computer's file at the final name takes it): the creation time too where both sides have one
        return ident_cmp(w, USE_TARGET_COPY if final else USE_TARGET_RENAME, full, ident_now(w, path))
    return f.id == want_id                       # (F2 as decided: same_file_by_id, the file id alone)


def listed_present(c, rec, t):
    """A listed name still there that is still the file the list named (D7; DEL_IDENTITY removed: by name only).
    v20 (E1, MV round 19 Minor 5): a name that is absent or holds another identity counts as gone. v21 (F2): a tokened
    name listed with Placed.id (LIST_PLACED's entry) is compared by same_file; SAME_FILE removed, by unchanged against
    target_id's identity (length 0), which the un-renamed target never matches. (v23, J5: that comparison is withdrawn;
    a tokened name goes by its name.)"""
    w = c.w
    if not w.exists(t):
        return False
    # v23 (J5; MV round 22 Minor 4): a tokened nonce name is deleted by name whatever its identity reads (LIST_PLACED's
    # entry too: v22 compared it with Placed.id by same_file, so a FAT share whose index changed at a router's reboot
    # left a multi-GB partial for good); `unchanged` guards final names only (Deleted's comment)
    if split_t(t) or "DEL_IDENTITY" not in c.F:
        return True
    want = rec.get("ids", {}).get(t)
    if want is not None and NOID_ALONE and tuple(want)[-1] is None:
        return False                     # (v20, E1: a final with no file id is left alone and counts as gone)
    return want is not None and ident_same(w, want, t, full="FULL_IDENT" in c.F)


NOID_ALONE = True                        # v20 (E1): RepeatDeletes leaves a listed final with `file: None` alone


def place_record_pass(c):
    """The PlaceRecord pass at each start (X11d (5) Z30): while the destination is reachable with its journaled
    identity, each listed name still there is deleted again by name (ours by its nonce name) and the record rewritten
    with this run as its last delete; a record whose names a pass in a later run than its last delete found all gone
    is dropped (SERVER_COMMIT_WAIT has passed: the model commits those deletes, its limit). An unreachable destination
    keeps the record waiting. (v25: v18 to v23's listed claims went with the claim.)"""
    w = c.w
    for rp in precord_files(c):
        rec = w.fs[rp].content
        if dest_state(c) != "ok":
            continue
        w.okeys[c.m] = w.prec_key.get(rp)
        present = [t for t in rec["deleted"] if listed_present(c, rec, t)]
        if present:
            for t in present:
                yield at("RepeatDeletes", t)
                w.delete(c, t)
            yield at("RepeatDeletes", rp)
            w.fs[rp] = w.jfile(dict(rec, last=c.run, boot=w.boot, clean=0))
        elif rec["last"] != c.run and (w.shape.dkind != "Unlisted" or rec["boot"] != w.boot):
            # v18 (X11e (5) Z92): dropped after two passes that each found every name gone, on Network and Virtual a
            # commit wait apart (the model: later runs), on Unlisted the second on another boot than its last delete
            if rec.get("clean", 0) + 1 < 2:
                yield at("RepeatDeletes", rp)
                w.fs[rp] = w.jfile(dict(rec, clean=rec.get("clean", 0) + 1, last=c.run))
                continue
            yield at("RepeatDeletes", rp)
            w.commit_names(set(rec["deleted"]))
            del w.fs[rp]


def held_release(c):
    """X11e (B) Z69: the held-release Files job at each start, after PartSweep's resumes: a Held record's final read
    back by the uncached route only on a BootRead other than the hold's (RELEASE_BOOT). Equal: the held file deleted,
    then its record. v22 (H2, EQUAL_ONLY): only an equal read releases; gone or not whole (the person's own edit
    included): the record turns Told before the notice (HELD_GONE, HELD_NOT_WHOLE: Put it back, Delete copy). v22 (H6,
    HELD_NO_COPY): a Held record whose held file is gone (only DeleteHeld removes one in that state) is dropped with no
    read-back and no notice. (v23, J9: it is read back first; equal, dropped; otherwise told with no copy.) A volume
    that is away or another (its root fails) is skipped."""
    w, F = c.w, c.F
    for rp in sorted(p for p in w.fs if p.startswith(c.m + ":held/")):
        rec = w.fs[rp].content
        if rec["state"] != "Held":
            continue
        hp = c.loc(rec["file"]) if rec["file"] else None
        no_copy = False
        if "HELD_NO_COPY" in F and hp is not None and not w.exists(hp):
            # v22 (H6; V round 21 Minor 2, traps m3): DeleteHeld ran and a cut came before DropHeldRecord, or (v23, J9;
            # traps round 22 m7) something else removed the held file: "gone" is not-found alone, and the record keeps
            # no copy. v23 (J9): its final is still read back below: equal, the record is dropped silently (held/
            # synced after it; the model's drop is durable at once); otherwise told with no copy
            # (HELD_NOT_WHOLE_NO_COPY). (v22 dropped it here with no read-back, so a torn final was never told.)
            hp, no_copy = None, True
        if rec["boot"] == w.boot and "RELEASE_BOOT" in F:
            continue                             # (the same boot releases nothing)
        if dest_state(c) != "ok":
            continue
        fin = rec["final"]
        # (v22, H8: --orders traces the release, M's HeldRelease job at a later start, as its placement's own line)
        w.okeys[c.m] = ("release", w.held_key.get(rp))
        yield at("ReleaseReadBack", fin)
        g = w.fs.get(fin)
        # v22 (H2; CONTRACT.md's HeldRecord, the final form): released only on an equal read-back; every other state,
        # the person's own edit and a cut that rolled the final back included, is HELD_NOT_WHOLE with the copy kept
        equal = g is not None and g.size == rec["len"] and g.sha == rec["sha"]
        later = False
        if "EQUAL_ONLY" not in F and g is not None and not equal and rec.get("fid") is not None:
            # (EQUAL_ONLY removed, v23 J7; V round 22 Minor 2: the rule H2 withdrew, v21's no-byte branch:
            # held_same_file, the file id and the creation time present on both sides and equal, and a modified time
            # strictly later than placed_mtime, released as the person's edit; v22 measured the v20 cleanup rule here)
            now = ident_now(w, fin)
            want = rec["fid"]
            later = want[3] is not None and now[3] is not None and want[3] == now[3] and want[2] is not None and \
                now[2] is not None and want[2] == now[2] and g.mtime > rec["mtime"]
        if equal or later:
            if hp is not None and w.exists(hp):
                yield at("DeleteHeld", hp)
                hf = w.fs.get(hp)
                for o in (hf.origins if hf is not None else ()):
                    # v21 (F1): P30 the held release deleted a verified recording's only copy (the person's own edit
                    # made the frames theirs; the drive's owned loss is Virtual only)
                    if o[:3] not in w.person_lost and o[:3] not in w.drive_lost and o[:3] not in w.held_lost and \
                            w.holders(o, skip=hf) < QUALITY.get(hf.content, 0):
                        w.problems.append("P30 the held release deleted the only copy of part %s (%s)" % (o[:3], hp))
                        break
                w.releasing = equal and rec["boot"] != w.boot
                w.person_deleting = later and not equal
                try:
                    w.delete(c, hp)
                finally:
                    w.releasing = w.person_deleting = False
                w.sync_folder(c, "W")            # (the delete durable before its record goes, W39)
            yield at("DropHeldRecord", rp)
            del w.fs[rp]                         # (v22, H6: held/ synced after the drop; the model's drop is durable)
        else:
            if hp is not None and not w.exists(hp):
                # v22 (H6, P32): a notice saying "Snapflare kept its copy" with no held file (HELD_NO_COPY removed)
                w.problems.append("P32 a held notice says a copy was kept with no held file (%s)" % rp)
            yield at("MarkTold", rp)
            # (v23, J9: a record whose held file was gone is told with no copy, HELD_NOT_WHOLE_NO_COPY's words)
            w.fs[rp] = w.jfile(dict(rec, state="Told", told="gone" if g is None else "not whole",
                                    file=None if no_copy else rec["file"]))
            w.notices.append((c.m, "held", fin))
            w.told_finals.add(fin)


def person_held(c):
    """v18: the person's click on a told held copy at the start a week later. Delete copy: the held file, then its
    record (state::drop_held; v22, H6: held/ synced after it), the frames theirs. Put it back: M's Files job places
    the held copy again (its own ledger entry and crash points are M's): v25 (X11l, S2): always at the next free name,
    and nothing at the final's name is touched (a final gone leaves its name free, the next free name); its result
    names both files (PUT_BACK_NEXT_NAME); the copy stays held until a later boot reads the new final back equal.
    (v22 to v24's Replace::OwnTorn, which replaced our own torn final in place, is retired.)"""
    w = c.w
    click = w.shape.click
    if click not in ("put_back", "delete_copy") or c.m != "m1" or not c.clicks:
        return
    for rp in sorted(p for p in w.fs if p.startswith(c.m + ":held/")):
        rec = w.fs[rp].content
        if rec["state"] != "Told":
            continue
        hp = c.loc(rec["file"]) if rec["file"] else None
        f = w.fs.get(hp) if hp else None
        if click == "delete_copy":
            # (v23, J4: --orders traces the person's Delete copy as its placement's `[<kind>, person]` line, exempt
            # from the release line's rules; the week-later start is never crashed, so these add no crash point)
            w.okeys[c.m] = ("person", w.held_key.get(rp))
            if f is not None:
                yield at("DeleteHeld", hp)
                for o in f.origins:
                    w.held_lost.add(o[:3])
                w.person_deleting = True
                try:
                    w.delete(c, hp)
                finally:
                    w.person_deleting = False
                w.sync_folder(c, "W")
            yield at("DropHeldRecord", rp)
            del w.fs[rp]                         # (v22, H6: held/ synced after drop_held; durable at once here)
            continue
        if f is None:
            del w.fs[rp]
            continue
        fin = rec["final"]
        g = w.fs.get(fin)
        target = fin
        # v25 (X11l, S2): no Replace::OwnTorn; whatever is at the final's name (our torn final, the person's edit,
        # another computer's file) stays, and the held copy takes the stem series' next free stem
        if g is not None:
            target = claim_stem(c, dict(base=fin.split(".")[0].rstrip("0123456789"), piece_stem=None,
                                        final_path=None, placed=[], keeping=None, copying=None, left=[],
                                        phase="Remuxing"), extra=(fin.split(".")[0],)) + fin[fin.index("."):]
        w.mkfile(target, f.content, f.size, f.origins, (c.m, c.run), synced=not w.shape.dunproven)
        w.put_back.add(target)                   # (named in M's own notice and ledger entry)
        h = w.fs[target]
        h.sha = f.sha
        h.mtime = w.tick()
        w.fs[rp] = w.jfile(dict(rec, state="Held", final=target, mtime=h.mtime, boot=w.boot, uid=h.uid,
                                was=fin))


def person_early(c, fin):
    """v18 (X11e (B) Z85, (10) 6): the person moves, deletes or edits the placed final between RecordPlaced and
    RecordVerified, once: never written to, deleted or re-created by us after (P19)."""
    w = c.w
    sh = w.shape
    if not sh.person_early or w.person_early_done or c.m != "m1":
        return
    f = w.fs.get(fin)
    if f is None:
        return
    w.person_early_done = True
    w.changed.add(fin)
    if sh.person_early == "moved":
        del w.fs[fin]
        w.fs["P/" + fin] = f
        f.maker = ("X", "person")
        w.person_files["P/" + fin] = (f.uid, f.content)
        w.person_finals.add(fin)
    elif sh.person_early == "deleted":
        for o in f.origins:
            w.person_lost.add(o[:3])
        del w.fs[fin]
        w.person_finals.add(fin)
    else:
        for o in f.origins:
            w.person_lost.add(o[:3])
        f.set("edited", f.size, frozenset())
        f.mtime = w.tick()
        f.maker = ("X", "person")
        w.person_files[fin] = (f.uid, "edited")


def person_close(c, eid, how):
    """v21 (F4; E3, E8): the person's Discard or Save to another folder on a park: the local copy: Discard deletes it
    (its frames the person's to drop), Save to another folder moves it to the person's other folder `O/` (that
    folder's own Local placement is not modelled again); the final left unconfirmed on the destination is the person's
    from here; the entry closes (RemuxEvent::Closed). The model's limit: Save to another folder's new placement is one
    move, no crash point. (v25: the claim release that came first went with the claim.)"""
    w = c.w
    e = c.raw(eid)
    if e is None:
        return
    names = names_of(c, e) | {p for p, f in w.fs.items() if is_work(p) and f.maker[0] == c.m and any(
        o[0] == eid for o in f.origins)}
    tok = sorted(p for p in names if p in w.fs and is_dest(p) and split_t(p))
    if tok and (w.shape.network or w.shape.dunproven) and "PLACE_RECORD" in c.F:
        yield from write_place_record(c, dict(nonce="d%s" % eid), tok)
    for p in tok:
        w.delete(c, p)
    for p in sorted(names):
        f = w.fs.get(p)
        if f is None or not is_rec(p) or f.maker[0] != c.m:
            continue
        if is_dest(p):
            f.maker = ("X", "person")            # (the unconfirmed final: the person's now, never touched again)
            w.person_files[p] = (f.uid, f.content)
        elif how == "discard" or not f.origins:
            for o in f.origins:
                w.person_lost.add(o[:3])
            w.person_deleting = True
            try:
                w.delete(c, p)
            finally:
                w.person_deleting = False
        else:
            del w.fs[p]
            q = "O/" + p.split("/")[-1]
            w.fs[q] = f
            f.maker = ("X", "person")
            w.person_files[q] = (f.uid, f.content)
    w.sync_folder(c, "W")
    w.discarded.add(eid)
    yield from jw(c, eid, "ClearEntry", lambda x: "clear")


def drive_body(c, eid):
    w, F, shape = c.w, c.F, c.w.shape
    mem = new_mem()
    apply_mem = apply_mem_fn(mem)
    e = c.entry(eid)
    if e is None:
        return
    if not w.volume_ok(e) and "VOLUME_ID" in F and e["place"] == "InPlace":
        # (a Staged entry finishes locally while its destination is away and parks only at its final step)
        yield from park_missing(c, eid)
        return
    if e["parked"] == "FolderMissing":
        e["parked"] = None
    click = c.clicks.get(eid)
    if shape.click_now and e["parked"] == "NotConfirmed" and eid in c.nc and not w.click_now_done and c.m == "m1":
        # v21 (F4): the person's pick in the same run that parked it (the claim_own entry kept through the park)
        w.click_now_done = True
        click = c.clicks[eid] = shape.click_now
    if e["parked"] == "NotConfirmed" and click in ("discard", "save_elsewhere") and c.m == "m1":
        c.clicks.pop(eid, None)
        w.rb_bad_on = False
        yield from person_close(c, eid, click)
        return
    if e["parked"] == "NotConfirmed" and click == "try_again":
        # v18 (Z82): the person's Try again: PlaceLog::try_again (the count back to 1) before the call, which reads
        # back, then places once more
        c.clicks.pop(eid)
        c.nc.discard(eid)
        w.rb_bad_on = False
        acc = Acc() if e["keeping"] is None else Acc(e["keeping"]["next"])

        def again(x, acc=acc):
            pl = acc.get(x)
            if pl is not None:
                pl.update(rb=1, tried=True)
            x["parked"] = None
        yield from jw(c, eid, "RecordTryAgain", again)
        e = c.entry(eid)
    if e["parked"] == "NotConfirmed" and eid in c.nc:
        return                                   # v17: read back again at the next start or on Try again only
    if e["parked"] in ("ChangedBeforeCheck", "SoundDiffers") and e["answer"] is None:
        return                                   # v18: the person's to answer (Put it back, Discard; Keep both)
    # (v25, X11l: v18's AnotherCopy park and its Save anyway went with the claim)
    yield from sweep_dels(c, e)
    in_hand = {rk(r) for r in e["pieces"][e["cur"]]} if e["cur"] < len(e["pieces"]) else set()
    for r in e["work_deleted"]:
        # the piece in hand's own parts are deleted only by its phase's step, once its data is held elsewhere
        # (v14 model find: a room delete listed, then the copy's source gone, left the parts as the only copy)
        if rk(r) in in_hand and "HAND_PARTS" in F:
            continue
        if ours(c, e, r):
            yield from delete_ref(c, e, r, "DeleteWorkDeleted")
    for r in e["undeleted"]:
        if not ours(c, e, r):
            mem["removed"].add(rk(r))
            continue
        p = rpath(c, e, r)
        yield at("RetryUndeleted", p)
        if w.delete(c, p):
            mem["removed"].add(rk(r))
    yield from copy_back(c, eid)
    guard = 0
    while True:
        guard += 1
        if guard > 300:
            w.problems.append("no progress")
            return
        e = c.raw(eid)                           # (read only)
        if e is None:
            return
        n = len(e["pieces"])
        # ---- the final answer --------------------------------------------------------------------------------
        if "M1" in F and e["answer"] is not None:
            if not e["delivered"]:
                if shape.panic and not w.panicked and eid in c.wrote_answer:
                    w.panicked = True    # the job's panic catch reads the journaled answer and sends it
                if eid not in c.sent:    # (the loop drops a repeat this process already showed, V153)
                    yield "SendAnswer"
                    w.send(c, eid, e["answer"], recovered=eid not in c.wrote_answer)
                    c.sent.add(eid)
                if not leftovers(c, e, mem):
                    yield from jw(c, eid, "RecordDelivered", lambda x: "clear")
                else:
                    yield from jw(c, eid, "RecordDelivered", lambda x: (x.update(delivered=True), apply_mem(x)))
                return
            if not leftovers(c, e, mem):
                yield from jw(c, eid, "ClearEntry", lambda x: "clear")
            elif mem["removed"]:
                yield from jw(c, eid, "RecordDelivered", apply_mem)
            return
        if "M1" not in F and e["saved_sent"]:
            if not leftovers(c, e, mem):
                yield from jw(c, eid, "ClearEntry", lambda x: "clear")
            return
        i = e["cur"]
        assert i < n, "every piece closed with no answer journaled"
        w.cur_key = (c.m, eid, i)
        phase = mem["hint"] or e["phase"]
        mem["hint"] = None
        if phase == "Renamed" and e["final_path"] is None and "C1" in F:
            phase = "Remuxing"
        if phase == "Remuxing":
            r = yield from attempt(c, eid, mem, apply_mem)
        elif phase == "Placing":
            r = yield from placing(c, eid, mem, apply_mem)
        elif phase == "Copying":
            r = yield from copying(c, eid, mem, apply_mem)
        elif phase == "Keeping":
            r = yield from keeping(c, eid, mem, apply_mem)
        elif phase == "Renamed":
            r = yield from renamed(c, eid, mem, apply_mem)
        else:
            raise AssertionError(phase)
        if r == "stop" or c.stopped:
            return


def close_piece(c, eid, mem, apply_mem, saved, left=()):
    """V117's write (3): the piece closed, the next one in hand; the last one carries the final answer."""
    w, F = c.w, c.F
    x = c.entry(eid)
    n = len(x["pieces"])
    hold = x["piece_stem"]["hold"] if x["piece_stem"] else None
    if hold and hold["k"][0] == "F" and hold["id"] is None and "TOKEN_NAMES" in F and w.exists(hold["k"][1]) \
            and not any(s[0] == hold["k"][1] for s in saved) and not any(
                it[0] == hold["k"][1] for it in x["placed"]):
        left = list(left) + [hold["k"][1]]       # a placeholder made in the window before its id write: named
    for p in left:
        if p and p not in x["left"]:
            x["left"].append(p)
    for p in mem.pop("unf", []):
        if p not in x["unfinished"]:
            x["unfinished"].append(p)
    if x.get("gone") and not any(s[1] == "Missing" for s in saved):
        saved = list(saved) + [[None, "Missing", None]] * x["gone"]
    x["gone"] = 0
    x["waits"] = 0
    x["cur"] += 1
    x["phase"] = "Remuxing" if "C1" in F else "Renamed"
    for k in ("part", "final_path", "final_id", "final_cid", "piece_stem", "copying", "keeping"):
        x[k] = None
    x["roles"] = []
    x["attempts"], x["scan"] = 0, False
    if "REDO_RESET" in F:
        x["redo_vanished"] = 0
    for s in saved:
        if list(s) not in x["placed"]:
            x["placed"].append(list(s))
    last = x["cur"] >= n
    if last:
        ans = answer_of(x, mem, F)
        if ans[0] != "Saved" and (x["left"] or x["unfinished"]):
            # P16 (MV round 14 Minor 4): `left` is carried only by Saved; the sweep proves no other answer needs it
            w.problems.append("P16 left %s with answer %s" % (x["left"], ans[0]))
        if "M1" in F:
            x["answer"] = ans
        elif leftovers(c, x, mem):
            x["saved_sent"] = True
    final_x = x

    def fn(y):
        y.clear()
        y.update(dc(final_x))
        apply_mem(y)
        if last and "M1" not in F and not y["saved_sent"]:
            return "clear"
    yield from jw(c, eid, "ClosePiece", fn)
    if not last:
        mem["hint"] = "Remuxing"
        return "go"
    if "M1" in F:
        c.wrote_answer.add(eid)
        if w.shape.panic and not w.panicked:
            w.panicked = True
        return "go"
    if w.shape.panic and not w.panicked:
        w.panicked = True
        w.send(c, eid, ["Panicked"], recovered=False)
        return "stop"
    yield "SendAnswer"
    w.send(c, eid, ans, recovered=False)
    return "stop"


def write1(c, eid, mem, apply_mem, items, final_id=None):
    """V117's write (1): phase Renamed and one SavedPiece per kept file (v16: for a Staged file, PlaceLog's
    `backup_kept`). (v25: v18's claim release before it went with the claim.)"""

    def fn(x):
        x["phase"] = "Renamed"
        if items and items[0][0]:
            x["final_path"] = items[0][0]
        if final_id is not None:
            x["final_id"] = final_id
        for it in items:
            if list(it) not in x["placed"]:
                x["placed"].append(list(it))
        apply_mem(x)
    yield from jw(c, eid, "RecordRenamed", fn)
    return "go"


def placeholder_ref(c, e, final):
    """The placeholder at `final` as a final-name ref with the identity to check, or None (v15: InPlace only)."""
    w = c.w
    if final is None:
        return None
    if e["placeholder"] and final == e["placeholder"]["k"][1]:
        return e["placeholder"]
    ps = e["piece_stem"]
    if ps and ps["hold"] and final == ps["stem"] + ext_of(e, e["cur"], w):
        hold = ps["hold"]
        if hold["k"][0] == "F":
            return hold
        return {"k": ("F", final), "id": hold["id"], "cid": hold.get("cid")}
    return None


def placeholder_ours(c, e, final):
    r = placeholder_ref(c, e, final)
    if r is None or (r["k"][0] == "F" and r["id"] is None and r.get("cid") is None and "TOKEN_NAMES" in c.F):
        return False
    return c.w.exists(final) and ours(c, e, r)


def unproven_hold(c, e, final):
    """A final-name placeholder made by create_new whose identity the journal never got: never ours (X11a (7)),
    so it is left and named in the answer."""
    ps = e["piece_stem"]
    if "TOKEN_NAMES" in c.F and ps and ps["hold"] and ps["hold"]["k"] == ("F", final) and ps["hold"]["id"] is None:
        return final
    return None


def old_hold(c, e):
    """The piece's tokened placeholder still under its tokened name (a power cut undid its rename): listed for
    deletion in the write that replaces the stem."""
    ps = e["piece_stem"]
    if ps and ps["hold"] and ps["hold"]["k"][0] == "T" and ours(c, e, ps["hold"]):
        return dc(ps["hold"])
    return None


def drop_old_hold(c, eid, hold):
    if hold is None:
        return
    e = c.entry(eid)
    if ours(c, e, hold):
        yield from delete_ref(c, e, hold, "DeleteWork")


def fresh_stem(c, eid, mem, apply_mem, left):
    w = c.w
    e = c.entry(eid)
    stem2 = claim_stem(c, e)
    ext = ext_of(e, e["cur"], w)
    old = e["piece_stem"]["hold"] if e["piece_stem"] else None
    t = w.tick()
    tokened = "TOKEN_NAMES" in c.F            # (InPlace only: a Staged entry has no placeholder)
    wd = e["wdir"]

    def fr(x):
        if old and old["k"][0] == "T" and ours(c, e, old):
            x["work_deleted"].append(dc(old))
        hold = tref(stem2 + ext, c.run, "hold") if tokened else fref(stem2 + ext, after=t)
        if w.shape.fat:
            hold["cid"] = ("n", t)       # FAT_KEY: its nonce bytes, journaled before its create
        x["piece_stem"] = dict(stem=stem2, claimed_at=t, hold=hold)
        x["part"] = tref(wd + stem2 + ext, c.run, "gif" if ext == ".gif" else "fin")
        x["roles"] = [tref(wd + stem2 + ext, c.run, "role")]
        if left and left not in x["left"]:
            x["left"].append(left)
        apply_mem(x)
    yield from jw(c, eid, "RecordFreshStem", fr)
    e = c.entry(eid)
    if old and old["k"][0] == "T" and ours(c, e, old):
        yield from delete_ref(c, e, old, "DeleteWork")
    return "again"


def make_placeholder(c, eid, mem, apply_mem):
    """A fresh stem's placeholder: tokened, its id journaled, then renamed onto the final name (X11a (7)); on a copy
    volume (no no-replace rename) made at the final name by create_new."""
    w, F = c.w, c.F
    for _ in range(8):
        e = c.entry(eid)
        ps = e["piece_stem"]
        ext = ext_of(e, e["cur"], w)
        final = ps["stem"] + ext
        if placeholder_ours(c, e, final):
            return None
        hold = ps["hold"]
        if hold is None:                         # a stem the ladder's collision step claimed: no placeholder
            return None
        if hold["k"][0] == "T":
            hp = rpath(c, e, hold)
            made = False
            nonce = hold.get("cid") is not None and hold["cid"][0] == "n"
            if hp is None:
                yield at("CreatePlaceholder", make_name(c, hold))
                if w.create(c, make_name(c, hold), "empty", 1 if nonce else 0, cid=hold.get("cid")) is None:
                    r = yield from fresh_stem(c, eid, mem, apply_mem, None)
                    continue
                e = c.entry(eid)
                hp = rpath(c, e, hold)
                if nonce:
                    w.fs[hp].synced = False      # v17 (V round 16 M3): the 16 nonce bytes are not yet on the stick
                made = True
            if nonce and "FAT_NONCE_SYNC" in F and (fkey(w.fs[hp]) != hold["cid"] or not w.fs[hp].synced):
                # v17: ours by its tokened name: the journaled nonce written through it again, file and folder flushed
                yield at("SyncPlaceholder", hp)
                f = w.fs[hp]
                f.cid = hold["cid"]
                f.sha = f.bytes_id(0)
                f.synced = True
                w.sync_folder(c, folder_of(hp))
            if "M5" in F and (hold["id"] is None or made or w.fs[hp].id != hold["id"]):
                st = stamp(c, hold, hp)
                if nonce and "FAT_NONCE_SYNC" in F:
                    st["cid"] = hold["cid"]      # (the journaled nonce stays the identity, never the file's bytes)
                yield from jw(c, eid, "RecordPlaceholderId", lambda x: x["piece_stem"].update(hold=st))
                e = c.entry(eid)
            yield at("PlacePlaceholder", final)
            got = yield from do_move(c, rpath(c, e, e["piece_stem"]["hold"]), final)
            if got == "Moved":
                return None
            if got == "Busy" and "MOVE_ANSWER" in F:
                yield from jw(c, eid, "ParkBusy", lambda x: (x.update(parked="PlacementBusy"), apply_mem(x)))
                return "stop"
            if got == "SourceGone" and "MOVE_ANSWER" in F:
                continue                     # the tokened file went (a power cut undid its create): made again
            yield from fresh_stem(c, eid, mem, apply_mem, None)
            continue
        # a final-name placeholder (v13's form, TOKEN_NAMES removed)
        if w.exists(final):
            left = final if ("TOKEN_NAMES" in F and hold["id"] is None) else None
            yield from fresh_stem(c, eid, mem, apply_mem, left)
            continue
        yield at("CreatePlaceholder", final)
        if w.create(c, final, "empty", 0, cid=hold.get("cid")) is None:
            yield from fresh_stem(c, eid, mem, apply_mem, None)
            continue
        if "M5" in F:
            st = stamp(c, hold, final)
            yield from jw(c, eid, "RecordPlaceholderId", lambda x: x["piece_stem"].update(hold=st))
        return None
    w.problems.append("placeholder loop")
    return "stop"


def attempt(c, eid, mem, apply_mem):
    w, F, shape = c.w, c.F, c.w.shape
    e = c.entry(eid)
    i = e["cur"]
    sp = spec_piece(w, e, i)
    g = e["gif"]
    # a crashed GIF hand-off: cleared in the write that names what it deletes (V round 8 M2)
    if g and (g["ready"] or g["placing"]) and not mem["gif_fresh"]:
        drop = [dc(r) for r in e["roles"] + ([e["part"]] if e["part"] else []) if ours(c, e, r)]

        def clr(x):
            x["gif"].update(ready=False, placing=False)
            for r in drop:
                if rk(r) not in {rk(v) for v in x["work_deleted"]}:
                    x["work_deleted"].append(dc(r))
            x.update(part=None, roles=[], phase="Remuxing", final_path=None, final_id=None, final_cid=None)
            apply_mem(x)
        yield from jw(c, eid, "ClearGifReady", clr)
        e = c.entry(eid)
        for r in drop:
            if ours(c, e, r):
                yield from delete_ref(c, e, r, "DeleteWork")
        e = c.entry(eid)
    # the stale finish part and role files of a crashed attempt (a Direct piece's part is its recording: kept)
    if e["part"] and ours(c, e, e["part"]) and not e.get("direct"):
        p = rpath(c, e, e["part"])
        yield at("DeletePart", p)
        if not w.delete(c, p):
            mem["add_und"].append(stamp(c, e["part"], p))
    for r in e["roles"]:
        if ours(c, e, r):
            p = rpath(c, e, r)
            yield at("DeleteRoleFile", p)
            if not w.delete(c, p):
                mem["add_und"].append(stamp(c, r, p))
    live = [r for r in e["pieces"][i] if ours(c, e, r) and w.fs[rpath(c, e, r)].size > 0]
    if not live:
        wdel = {rk(x) for x in e["work_deleted"]}
        if "EVER_BYTES" in F and any(r.get("n", 0) > 0 and rk(r) not in wdel for r in e["pieces"][i]):
            # V round 14 M4: parts journaled with bytes and gone under every name were not empty: missing
            return (yield from rule_b(c, eid, mem, apply_mem))
        # v13 pick: a piece whose parts hold no bytes closes as empty with no attempt and no scan
        return (yield from close_empty(c, eid, mem, apply_mem, "noframes"))
    if sp.no_room:                               # the free-space end: kept raw, no attempt spent
        return (yield from raw_end(c, eid, mem, apply_mem))
    exc = excused(c, e)
    if e["attempts"] >= 2 and not exc:           # an attempt our own stop cut is redone under its own number
        return (yield from raw_end(c, eid, mem, apply_mem))
    # V133: the names this attempt creates, if a live child's refusal left them in undeleted
    if "PARK" in F:
        mine = set()
        stem = e["piece_stem"]["stem"] if e["piece_stem"] else (e["base"] if not e["placed"] else None)
        if stem:
            ext = ext_of(e, i, w)
            mine = {e["wdir"] + stem + ext}
        for u in list(e["undeleted"]) + list(mem["add_und"]):
            if u["k"][0] == "T" and u["k"][1] in mine and rk(u) not in mem["removed"] and ours(c, e, u):
                yield at("RetryUndeleted", rpath(c, e, u))
                if w.delete(c, rpath(c, e, u)):
                    mem["removed"].add(rk(u))
                    if u in mem["add_und"]:
                        mem["add_und"].remove(u)
                        mem["removed"].discard(rk(u))
                else:
                    yield from jw(c, eid, "ParkBusy", lambda x: (x.update(parked="PlacementBusy"), apply_mem(x)))
                    return "stop"

    def count(x):
        if exc:
            x["interrupted"] = False
            if exc[0] == "kill":
                x["consumed_kill"] = exc[1]
        else:
            x["attempts"] += 1
        x.update(scan=True, part=None, roles=[], parked=None)
        apply_mem(x)
    yield from jw(c, eid, "CountAttempt", count)
    if not exc:
        w.counted.add((c.m, eid, i))
    else:
        w.counted.discard((c.m, eid, i))
    yield "ScanParts"
    if w.attempt_crashes.get((c.m,) + skey(e), 0) >= 2 and not (w.shape.clone and e.get("redo_vanished")):
        # (v25, X11l, this fold's find on S49d at sample 4: in a clone shape our adopt of the other copy's final can
        # read back unequal when that copy replaces it, and the redo from our parts scans once more; a clone race,
        # neither a loss, a wrong delete nor a missed placement, so P7 allows it there)
        w.problems.append("P7 piece %s.%d scanned again after crashing us twice" % (eid, i))
    e = c.entry(eid)
    have = [w.fs[rpath(c, e, r)].content for r in e["pieces"][i] if ours(c, e, r)]
    kind = "frames" if "full" in have else ("short" if "short" in have else "noframes")
    if kind != "frames":
        return (yield from close_empty(c, eid, mem, apply_mem, kind))
    ext = ext_of(e, i, w)
    reserved = (not e["placed"]) if "RESERVED" in F else (i == 0)
    tokened = "TOKEN_NAMES" in F
    staged = e["place"] == "Staged"
    if e["piece_stem"]:
        stem = e["piece_stem"]["stem"]
    elif reserved:
        stem = e["base"]
    else:
        stem = claim_stem(c, e)
    t = w.tick()
    final = stem + ext
    fresh = not (stem == e["base"] and reserved) and not e["piece_stem"]
    wd = e["wdir"]

    wdel0 = {rk(r) for r in e["work_deleted"]}
    gone = sum(1 for r in e["pieces"][i] if r.get("n", 0) > 0 and rk(r) not in wdel0 and not ours(c, e, r))

    def start(x):
        # (v16, S34: a part journaled with bytes and gone while others remain is named Missing beside the piece)
        x["gone"] = gone
        if x.get("direct"):
            # v16 (interface M15): screencapture's own .mov is the finished file: no finish part, no role file
            x["part"] = dc(x["pieces"][x["cur"]][0])
            x["roles"] = []
        else:
            x["part"] = tref(wd + final, c.run, "gif" if ext == ".gif" else "fin")
            x["roles"] = [tref(wd + final, c.run, "role")]
        x["scan"] = False
        if fresh:
            # v15: a Staged destination gets no placeholder (its final name is taken only by the final step)
            hold = None if staged else (tref(final, c.run, "hold") if tokened else
                                        fref(final, after=t if "M5" in F else 0))
            if hold is not None and shape.fat:
                hold["cid"] = ("n", t)   # FAT_KEY: the nonce bytes, journaled before the create
            x["piece_stem"] = dict(stem=stem, claimed_at=t, hold=hold)
        apply_mem(x)
    yield from jw(c, eid, "PieceStart", start)
    e = c.entry(eid)
    if e["piece_stem"]:
        r = yield from make_placeholder(c, eid, mem, apply_mem)
        if r == "stop":
            return "stop"
        e = c.entry(eid)
    final = (e["piece_stem"]["stem"] if e["piece_stem"] else e["base"]) + ext
    fin = e["part"]
    if e.get("direct"):
        p = rpath(c, e, fin)
        if "SYNC_PART" in F:
            yield at("SyncPart", p)
            w.fs[p].synced = True
            if "SYNC_CREATE" in F:
                w.sync_folder(c, folder_of(p))
        fpid, fcid = w.fs[p].id, (fkey(w.fs[p]) if shape.fat else None)
        yield from jw(c, eid, "RecordPlacing",
                      lambda x: x.update(phase="Placing", final_path=final, final_id=fpid, final_cid=fcid))
        return "go"
    role = e["roles"][0]
    covered = frozenset(o for r in e["pieces"][i] if ours(c, e, r) for o in w.fs[rpath(c, e, r)].origins)
    if g and not g["failed"]:
        yield at("CreateRoleFile", make_name(c, role))
        w.create(c, make_name(c, role))
        yield from jw(c, eid, "RecordGifReady", lambda x: x["gif"].update(ready=True))
        mem["gif_fresh"] = True
    yield at("CreatePart", make_name(c, fin))
    fid = w.create(c, make_name(c, fin))
    if fid is None:                              # the name is held by a live child (no PARK fix)
        yield from jw(c, eid, "RecordFailure", lambda x: (x.update(part=None, scan=False), apply_mem(x)))
        return "go"
    st = stamp(c, fin, make_name(c, fin))
    yield from jw(c, eid, "RecordPartId", lambda x: x.update(part=st))
    e = c.entry(eid)
    fin = e["part"]
    if not (g and not g["failed"]):
        yield at("CreateRoleFile", make_name(c, role))
        w.create(c, make_name(c, role))
    if g and not g["failed"]:
        yield "RunGif"
        fails = sp.gif_fail
        if fails:
            yield at("DeletePart", rpath(c, e, fin))
            w.delete(c, rpath(c, e, fin))
            yield from jw(c, eid, "RecordGifFailed",
                          lambda x: (x["gif"].update(failed=True, ready=False), x.update(part=None), apply_mem(x)))
            mem["gif_fresh"] = False
            return "go"
    else:
        yield "RunFinish"
        q = shape.quits[c_index(c)] if c_index(c) < len(shape.quits) and c.m == "m1" else None
        if q and not c.quit_kind:
            c.quit_kind = q
            if q == "journal":
                yield from jw(c, eid, "RecordInterrupted", lambda x: x.update(interrupted=True))
            else:                                # the interrupted write did not land; the killed store has the item
                w.killed.append((eid, c.run))
            c.stopped = True
            return "stop"
        fails = sp.fail == "always" or (sp.fail == "once" and (eid, i) not in w.failed_once) or \
            (sp.fail == "m1" and c.m == "m1")
        if sp.big and shape.fat and not staged and not e["subs"][i]:
            # v16 (V round 15 M9): the finish's write meets EFBIG (Windows 223) at the FAT32 limit
            if "SPLIT" in F:
                return (yield from split_piece(c, eid, mem, apply_mem))
            fails = True                         # (removed: answered as a failed finish, an attempt spent)
        if fails:
            w.failed_once.add((eid, i))
            p = rpath(c, e, fin)
            if sp.fail == "once":
                w.held.add(p)                    # the stuck child holds its output past the 2 s wait
            yield at("DeletePart", p)
            if not w.delete(c, p):
                mem["add_und"].append(stamp(c, fin, p))
            rp = rpath(c, e, role)
            if rp and ours(c, e, role):
                yield at("DeleteRoleFile", rp)
                w.delete(c, rp)
            yield from jw(c, eid, "RecordFailure",
                          lambda x: (x.update(part=None, roles=[], scan=False), apply_mem(x)))
            return "go"
    p = rpath(c, e, fin)
    f = w.fs[p]
    f.synced = not w.power
    if shape.sound_differs and c.m == "m2":
        # v18 (S51, V round 17 M7): the clone's older build maps the sound differently: the video is the parts'
        # packets, the sound is not the parts' sound
        covered = video_of(covered)              # (its own sound is not this recording's: the parts' is missing)
    f.set("full", 20 if sp.big and not e["subs"][i] else 10, covered)
    f.sha = f.bytes_id(BUILD.get(c.run, 0))      # v16 (V round 15 M5): the bytes this build writes
    f.mtime = w.tick()
    if "SYNC_PART" in F:
        yield at("SyncPart", p)
        w.fs[p].synced = True
        if "SYNC_CREATE" in F:
            w.sync_folder(c, folder_of(p))   # V round 14 M1: the create's directory entry made durable too
    fcid = fkey(w.fs[p]) if shape.fat else None  # FAT_KEY: the moved file's length and SHA-256
    fpid = fin["id"]
    yield from jw(c, eid, "RecordPlacing",
                  lambda x: (x.update(phase="Placing", final_path=final, final_id=fpid, final_cid=fcid),
                             x["gif"].update(placing=True) if x["gif"] and not x["gif"]["failed"] else None))
    return "go"


def c_index(c):
    return M1_RUNS.index(c.run) if c.run in M1_RUNS else 99


def close_empty(c, eid, mem, apply_mem, kind):
    """An empty piece closes by writes (2) and (3); the reserved placeholder goes with the last one if nothing
    was placed."""
    w, F = c.w, c.F
    e = c.entry(eid)
    i = e["cur"]
    drop = [dc(r) for r in e["pieces"][i]] + [dc(r) for r in e["roles"]]
    if not e["placed"] and i == len(e["pieces"]) - 1 and "RESERVED" in F and e["placeholder"]:
        drop.append(dc(e["placeholder"]))
    if kind == "short":
        mem["any_video"] = True

    def wd(x):
        have = {rk(v) for v in x["work_deleted"]}
        for d in drop:
            if rk(d) not in have:
                x["work_deleted"].append(dc(d))
        if kind == "short" and "M2" in F:
            x["any_video"] = True
        x["scan"] = False
        apply_mem(x)
    yield from jw(c, eid, "RecordWorkDeleted", wd)
    e = c.entry(eid)
    for r in drop:
        if ours(c, e, r):
            yield from delete_ref(c, e, r, "DeleteWork")
    return (yield from close_piece(c, eid, mem, apply_mem, []))


def rule_b(c, eid, mem, apply_mem, left=(), damaged=None, unf=()):
    """The checked part is gone and no covered part is left: the piece went missing (or only a damaged copy
    target holds it, which is kept and named). unf: a CreateCopy final not provably ours, named with the
    unfinished-copy words (X11c (2))."""
    if unf:
        mem["unf"] = list(unf)
    w, F = c.w, c.F
    e = c.entry(eid)
    final = e["final_path"]
    drop = []
    if damaged is None and final and w.exists(final) and placeholder_ours(c, e, final):
        drop.append(stamp(c, fref(final), final))
    for r in e["roles"]:
        if ours(c, e, r):
            drop.append(dc(r))
    if drop:
        yield from jw(c, eid, "RecordWorkDeleted", lambda x: (x["work_deleted"].extend(dc(drop)), apply_mem(x)))
        e = c.entry(eid)
        for r in drop:
            if ours(c, e, r):
                yield from delete_ref(c, e, r, "DeleteWork")
    if damaged is not None:
        return (yield from close_piece(c, eid, mem, apply_mem, [damaged], left))
    if "M2" in F:
        return (yield from close_piece(c, eid, mem, apply_mem, [[final, "Missing", None]], left))
    r = yield from close_piece(c, eid, mem, apply_mem, [], left)
    yield "SendNotice"
    w.notices.append((c.m, "missing"))
    return r


def return_to_remux(c, eid):
    F = c.F

    def back(x):
        # another program took our checked output, not the input's fault: the redo undoes only this attempt's own
        # count (V round 13 M2), and a second such loss of the same piece keeps it raw (the redo bound)
        x["redo_vanished"] = x.get("redo_vanished", 0) + 1
        if x["redo_vanished"] >= 2:
            x["attempts"] = 2
        elif "REDO_RESET" in F:
            x["attempts"] = max(0, x["attempts"] - 1)
        else:
            x["attempts"] = 0
        x.update(phase="Remuxing", part=None, final_path=None, final_id=None, final_cid=None)
        if x["place"] != "Staged":
            x["copying"] = None
        # (a Staged entry keeps its destination target and its identity: the redo writes the new local source into
        # that same file through its handle, M's resume, X11b (3))
        hand = {rk(p) for p in x["pieces"][x["cur"]]}
        x["work_deleted"] = [r for r in x["work_deleted"] if rk(r) not in hand]   # its parts are its data again
        if x["gif"]:
            x["gif"].update(ready=False, placing=False)
    yield from jw(c, eid, "ReturnToRemux", back)
    return "go"


def collide(c, eid, final, unf=None):
    """The final name is another file's: a fresh stem journaled before anything moves (RecordPlacing). unf (v17): a
    file there named with the unfinished-copy words (another copy's place still not whole after TAKEN_WAIT)."""
    w = c.w
    e = c.entry(eid)
    stem = claim_stem(c, e)
    ext = ext_of(e, e["cur"], w)
    t = w.tick()
    maybe = unproven_hold(c, e, final)
    oh = old_hold(c, e)
    yield from jw(c, eid, "RecordPlacing", lambda x: (x.update(
        final_path=stem + ext, piece_stem=dict(stem=stem, claimed_at=t, hold=None)),
        x["left"].append(maybe) if maybe and maybe not in x["left"] else None,
        x["unfinished"].append(unf) if unf and unf not in x["unfinished"] else None,
        x["work_deleted"].append(oh) if oh else None))
    yield from drop_old_hold(c, eid, oh)
    return "go"


def placing(c, eid, mem, apply_mem):
    w, F, shape = c.w, c.F, c.w.shape
    e = c.entry(eid)
    i = e["cur"]
    sp = spec_piece(w, e, i)
    part, final = e["part"], e["final_path"]
    fr_ = {"k": ("F", final), "id": e["final_id"], "cid": e["final_cid"]}
    kind = "Finished"
    if w.exists(final) and e["final_id"] is not None and ours(c, e, fr_):
        return (yield from write1(c, eid, mem, apply_mem, [[final, kind, w.fs[final].uid]]))
    if sp.vanish == "place" and (eid, i) not in w.vanish_done and part and rpath(c, e, part):
        w.vanish_done.add((eid, i))
        w.tp_delete(rpath(c, e, part))           # another program deletes the checked part; its parts remain
    if e["place"] == "Staged":
        return (yield from stage_place(c, eid, mem, apply_mem))
    if part and ours(c, e, part):
        if w.exists(final):
            if placeholder_ours(c, e, final):
                c.del_busy = c.del_err = False
                yield from delete_ref(c, e, placeholder_ref(c, e, final), "DeletePlaceholder")
                if c.del_err:
                    # v21 (F3, DISP_FALLBACK removed): the disposition's 87 is MoveAnswer's Io: FolderMissing uncounted,
                    # the same at every push (P24 at the end)
                    c.del_err = False
                    return (yield from park_missing(c, eid))
                if c.del_busy and "CHECKED_BUSY" in F:
                    # v20 (E10, V round 19 Minor 4): DeleteChecked's busy answer (Defender, the indexer or a player
                    # holding our 0-byte placeholder): PlacementBusy, uncounted, retried at the push; never the next
                    # name with our placeholder left at this one
                    c.del_busy = False
                    yield from jw(c, eid, "ParkBusy", lambda x: (x.update(parked="PlacementBusy"), apply_mem(x)))
                    return "stop"
                c.del_busy = False
            else:                               # collision: a fresh stem, journaled before the move
                return (yield from collide(c, eid, final))
        yield at("MovePart", final)
        w.race_at(c, "MovePart", final)
        got = yield from do_move(c, rpath(c, e, part), final)
        if "MOVE_ANSWER" in F:
            # V round 14 C1: the rename's own answer, never the pre-check, says what happened
            if got == "Taken":                   # someone made the name inside the step: a fresh stem first
                return (yield from collide(c, eid, final))
            if got == "Busy":                    # an indexer or antivirus held it: parked, nothing recorded
                yield from jw(c, eid, "ParkBusy", lambda x: (x.update(parked="PlacementBusy"), apply_mem(x)))
                return "stop"
            if got == "SourceGone":              # the part went inside the step: the vanish rules decide
                return "go"
        if "DURABLE_MOVE" in F:
            yield at("SyncFolder", final)
            w.sync_folder(c, "D")
        return (yield from write1(c, eid, mem, apply_mem, [[final, kind, w.fs[final].uid]]))
    if "HAND_PARTS" in F:
        if not any(ours(c, e, r) for r in e["pieces"][i]):
            return (yield from rule_b(c, eid, mem, apply_mem))
    else:
        wd = {rk(x) for x in e["work_deleted"]}
        if all(rk(r) in wd for r in e["pieces"][i]):
            return (yield from rule_b(c, eid, mem, apply_mem))
    return (yield from return_to_remux(c, eid))


def wipe(c, eid, i):
    """A third party removes every work file of the piece (S4, S5: the person clears the work folder)."""
    w = c.w
    e = c.entry(eid)
    for r in e["pieces"][i] + ([e["part"]] if e["part"] else []):
        p = rpath(c, e, r)
        if p:
            w.tp_delete(p, (eid, i, None))


def stage_place(c, eid, mem, apply_mem):
    """A Staged piece's checked file is ready in its rec-work: M's files::place_staged places it (X11c (2)), after
    V's own checks: the destination reachable, and a file over a FAT32 destination's max_file split (place_staged
    would answer TooLarge before naming anything)."""
    w, F = c.w, c.F
    e = c.entry(eid)
    i = e["cur"]
    sp = spec_piece(w, e, i)
    parts = e["pieces"][i]
    if sp.vanish == "wipe" and (eid, i) not in w.vanish_done:
        w.vanish_done.add((eid, i))
        wipe(c, eid, i)
    e = c.entry(eid)
    if not ours(c, e, e["part"]) and e["copying"] is None:
        if "HAND_PARTS" in F and any(ours(c, e, r) for r in parts):
            return (yield from return_to_remux(c, eid))
        return (yield from rule_b(c, eid, mem, apply_mem))
    st = dest_state(c)
    if st == "away" or (st == "other" and "DEST_ID" in F):
        return (yield from park_missing(c, eid))  # the destination offline: parked, the local files safe
    p = rpath(c, e, e["part"])
    if p and w.shape.fat and w.fs[p].size > MAX_FILE and not e["subs"][i]:
        if "SPLIT" in F:
            return (yield from split_piece(c, eid, mem, apply_mem))
        return (yield from too_large_failure(c, eid, mem, apply_mem))
    if e["copying"] is None and "FORM_ADOPT" in F and not e.get("direct"):
        # v17 (V round 16 M2, the other order): this piece's raw parts already placed by another copy (a VM clone, a
        # restored snapshot that kept it raw): the piece ends raw too, each Copy step adopting the copy there
        po = piece_origins(c, e, i)
        if po and any(q.endswith(".mkv") and other_copy(c, w.fs[q]) and w.fs[q].content == "full" and
                      w.fs[q].origins <= po for q in series_files(c, e)):
            yield at("CheckTarget", p)
            return (yield from raw_end(c, eid, mem, apply_mem))
    return (yield from place_finish(c, eid, mem, apply_mem))


def series_files(c, e):
    """v17: the finals in this recording's own stem series on the destination (`S.mp4`, `S2.mkv`, ...)."""
    return sorted(q for q in c.w.fs if is_dest(q) and not split_t(q) and
                  q.split(".")[0].rstrip("0123456789") == e["base"])


def other_copy(c, f):
    """A file another copy of Snapflare made (a clone's or a block copy's run), not this machine's."""
    return f.maker[0] in ("m1", "m2") and f.maker[0] != c.m


def piece_origins(c, e, i):
    """The frames of the piece in hand, by the scan of its parts (the model: their origins)."""
    w = c.w
    out = set()
    for r in e["pieces"][i]:
        p = rpath(c, e, r)
        if p and ours(c, e, r) and w.fs[p].size > 0:
            out |= w.fs[p].origins
    return frozenset(out)


# ---- (v25, PLAN 3.9 X11l, decision 109: v18 to v24's destination claim, its beat, its waits, its release and its
# listing are gone with the claim; two copies placing at once meet the ordinary placement rules) -----------------


def held_open(c, path):
    """v19 (S54): a dead client's durable handle on this name answers 32 to our open."""
    return path in c.w.durable


def cross_form(c, eid, acc, mem, apply_mem, pl):
    """v17 (V round 16 M2, both orders): just before our place, another copy's placed file of this piece in the other
    form is adopted: a finish ends the piece raw when its raw parts are there (FORM_ADOPT); a raw Copy step that has
    placed nothing yet takes another copy's finished file as the piece's Finished item (RAW_ADOPT). Answers None when
    there is none."""
    w, F = c.w, c.F
    e = c.raw(eid)
    i = e["cur"]
    po = piece_origins(c, e, i)
    if not po:
        return None
    if acc.idx is None and "FORM_ADOPT" in F and not e.get("direct"):
        if any(q.endswith(".mkv") and other_copy(c, w.fs[q]) and w.fs[q].content == "full" and w.fs[q].origins <= po
               for q in series_files(c, e)):
            yield at("CheckTarget", pl["ren"]["to"] if pl.get("ren") else pl["final"])
            yield from raw_end(c, eid, mem, apply_mem)
            return "switch"                      # (the entry's phase changed: back to the driver)
    if acc.idx is not None and "RAW_ADOPT" in F and not any(o == "RawMkv" for o in e["keeping"]["out"]):
        for q in series_files(c, e):
            f = w.fs[q]
            if not q.endswith(".mkv") and other_copy(c, f) and f.content == "full" and \
                    video_of(f.origins) == video_of(po):
                if not sound_ok(c, f, po):
                    return (yield from sound_park(c, eid, apply_mem, q))
                yield at("CheckTarget", q)
                e = c.raw(eid)
                drop = [n for st in e["keeping"]["steps"] if st[0] == "Copy" and st[4] for n in
                        [st[4].get("target")] + list(st[4]["older"]) if n] + \
                    [n for st in e["keeping"]["steps"] if st[0] == "Drop" for n in st[1]]
                new = dict(final=q, target=None, nonce=w.tick(), older=drop, len=f.size, sha=f.sha, scan=f.cid,
                           cap=w.shape.cap, tid=None, ren=None, same=False, copyform=False, replace=None,
                           failed=False, unfinished=None, rb=0,
                           placed=dict(path=q, len=f.size, mtime=f.mtime, uid=f.uid, sha=f.sha), adopted=True)
                yield from jw(c, eid, "RecordPlaced", lambda x: (x.update(keeping=None, phase="Copying", copying=new,
                                                                          final_path=q, parked=None), apply_mem(x)))
                return "switch"
    return None


def video_of(origins):
    """v18 (V round 17 M7): a part's video origins (its sound's carry an `a<k>` part number)."""
    return frozenset(o for o in origins if isinstance(o[2], int))


def sound_ok(c, f, po):
    """RAW_ADOPT_SOUND: every sound track of the parts in the other file too (the model: the sound origins equal);
    removed, the adopt compares video only (V v17)."""
    if "RAW_ADOPT_SOUND" in c.F:
        return f.origins == po
    return True


def sound_park(c, eid, apply_mem, other):
    """Question 7: 'Another copy of Snapflare saved <name>, but its sound differs from this recording.' with Keep
    both and Use the other copy; nothing adopted, nothing placed beside it, the parts kept."""
    e = c.raw(eid)
    if e["parked"] != "SoundDiffers":
        yield from jw(c, eid, "ParkSoundDiffers", lambda x: (x.update(parked="SoundDiffers"), apply_mem(x)))
    return "stop"


class Acc:
    """Where a finished file's PlaceLog records live in V's journal: a finish piece's `copying` record, or a raw
    end's Copy step `keeping.steps[idx]` (v16: one place_staged for every finished file)."""

    def __init__(self, idx=None):
        self.idx = idx

    def get(self, e):
        if self.idx is None:
            return e["copying"]
        return e["keeping"]["steps"][self.idx][4]

    def put(self, x, pl):
        if self.idx is None:
            x["copying"] = pl
            x["phase"] = "Copying"
        else:
            x["keeping"]["steps"][self.idx][4] = pl

    def src(self, e):
        return e["part"] if self.idx is None else e["keeping"]["steps"][self.idx][1]

    def final(self, e):
        return e["final_path"] if self.idx is None else e["keeping"]["steps"][self.idx][2]["k"][1]

    def rename_to(self, x, old, new, t):
        """V's own fields for the next name (today's notice): the piece's stem, or the Copy step's `to`."""
        if self.idx is None:
            x.update(final_path=new, piece_stem=dict(stem=new.split(".")[0], claimed_at=t, hold=None))
        else:
            x["keeping"]["steps"][self.idx][2] = fref(new)
            if x["final_path"] == old:
                x["final_path"] = new


def next_name(c, e, old):
    stem = claim_stem(c, e)
    return stem + old[old.index("."):]


def dataless(w, path):
    """A cloud placeholder whose bytes are not on this machine (never read). The model's destinations hold data."""
    return False


def adoptable(c, f, pl_len, pl_sha, scan):
    """ADOPT_TAKEN (V round 15 M11): a taken final that is this recording finished by another copy: its length and
    SHA-256 equal the local file's, or (another build's finish) its packets equal by the scan digest."""
    if "ADOPT_TAKEN" not in c.F or f is None or f.content != "full" or dataless(c.w, None):
        return False
    return (f.size == pl_len and f.sha == pl_sha) or f.cid == scan


def sync_by_kind(c, path):
    """SyncTarget: the file flushed by its destination's kind (X11c (2); V round 15 M1): Local the file then its
    folder (SYNC_CREATE), Network the file only (SYNC_KIND; a folder sync there is refused), Virtual and Unlisted the
    file and syncfs, which prove nothing."""
    w = c.w
    w.flush_file(c, path)
    if "SYNC_CREATE" in c.F or w.shape.network:
        w.sync_folder(c, "D")


def post_sync(c, path, pl):
    """PostPlaceSync by kind: Local the destination folder (DURABLE_MOVE); Network (POST_FLUSH) the final re-opened,
    its length and head checked against the local file's, and flushed, which commits the place on the server;
    Virtual and Unlisted syncfs (proves nothing)."""
    w = c.w
    if w.shape.network:
        if "POST_FLUSH" in c.F:
            f = w.fs.get(path)
            if f is None:
                raise SyncRefused("the placed final is gone")
            pp = pl["placed"]                    # (an adopted final is checked against what was adopted)
            if f.size != pp["len"] or f.sha != pp.get("sha", pl["sha"]):
                raise SyncRefused("the placed final's head differs")
            w.flush_file(c, path)
        elif "SYNC_KIND" not in c.F:
            w.sync_folder(c, "D")
    elif w.shape.dunproven:
        w.flush_file(c, path)
    elif "DURABLE_MOVE" in c.F:
        w.sync_folder(c, "D")


def copy_into(c, eid, tgt, sp_path, acc, after_first=None):
    """CopyData twice from the local file (a crash point between): False when the source went mid-copy. v22 (H8):
    after_first, a generator run after the first CopyData (a CreateCopy final's identity journaled again)."""
    w = c.w
    e = c.entry(eid)
    i = e["cur"]
    spc = spec_piece(w, e, i)
    nb = LONG_COPY_CHUNKS if w.shape.long_copy else 2
    for block in range(1, nb + 1):
        yield at("CopyData", tgt)
        if 1 < block < nb:
            if sp_path not in w.fs or tgt not in w.fs:
                return False
            w.fs[tgt].mtime = w.tick()           # (v19, S24L: a long copy's middle chunks; the target still partial)
            continue
        block = 1 if block == 1 else 2
        if block == 2 and spc.vanish == "copy" and (eid, i) not in w.vanish_done and acc.idx is None:
            w.vanish_done.add((eid, i))
            w.tp_delete(sp_path, (eid, i, None))     # another program deletes the source mid-copy (S8)
        if sp_path not in w.fs or tgt not in w.fs:
            return False
        t = w.fs[tgt]
        s = w.fs[sp_path]
        if block == 1:
            if w.shape.ctime_moves and is_dest(tgt) and t.size == 0:
                t.ctime = w.tick()               # (v22, H8: S23w, S35w: the share stamps the creation time anew here)
            # (v17, S38: a copy that sets the target's length first leaves a full-length torn target)
            t.size = s.size if w.shape.prealloc else max(t.size, 5)
            if t.content not in ("full", "short") or t.sha != s.sha:
                # (a preallocated target is full length with an unwritten tail: torn, not merely short)
                t.set("torn" if w.shape.prealloc else "partial", t.size, s.origins)
        else:
            t.set(s.content, s.size, s.origins, s.sha)
        t.synced = False
        t.mtime = w.tick()
        if block == 1 and after_first is not None:
            yield from after_first()
            if sp_path not in w.fs or tgt not in w.fs:
                return False
    if spc.vanish == "wipe_copied" and (eid, i) not in w.vanish_done and acc.idx is None:
        w.vanish_done.add((eid, i))
        wipe(c, eid, i)                          # the work folder cleared after the copy, before its sync (S17)
    return True


def place_staged(c, eid, acc, mem, apply_mem):
    """M's files::place_staged (X11c (2)) with V's journal as its PlaceLog. Each pass reads the last record (the
    crash rules) and acts on it: no record, or only `named` and `target_id`: a fresh attempt (a new nonce, the
    older targets deleted by name); `renaming`: the place by its capability (the target gone: the final ours by its
    id, else by length and SHA-256; LinkUnlink's final the same file as the target: the link landed); `placed`: the
    post-place sync, then the backup or the local file's delete. Answers ("Placed", path, uid, damaged),
    ("Missing", left), ("Remux",), "stop" or "go"."""
    w, F = c.w, c.F
    for _ in range(60):
        e = c.raw(eid)                           # (read only here; every change goes through a journal write)
        if e is None:
            return "stop"
        w.okeys[c.m] = (c.m, eid, e["cur"], acc.idx)     # (v21, F8: --orders' placement)
        pl = acc.get(e)
        st = dest_state(c)
        if st == "away" or (st == "other" and "DEST_ID" in F):
            return (yield from park_missing(c, eid))   # DEST_ID: another drive under the letter never placed onto
        sref = acc.src(e)
        sp = rpath(c, e, sref) if sref and ours(c, e, sref) else None
        if sp is None and acc.idx is None and "GONE_COPY" in F and not (pl and pl["placed"]):
            # the finish's local file went but its covered parts are still there: finished again from them first
            wd = {rk(x) for x in e["work_deleted"]}
            if any(ours(c, e, r) and ("HAND_PARTS" in F or rk(r) not in wd) for r in e["pieces"][e["cur"]]):
                return ("Remux",)
        # (v25, X11l: v18's claim before any form is gone; two copies meet the ordinary placement rules below)
        changed = pl is not None and pl["placed"] is None and sp is not None and \
            (pl["len"], pl["sha"]) != (w.fs[sp].size, w.fs[sp].sha)
        if changed:
            # the local file was made again (a finish redone after its source went, maybe by another build): a
            # fresh `named` for it; a CreateCopy final ours by its id is written through with the new bytes, one not
            # provably ours is named with the unfinished-copy words
            ren = pl["ren"]
            s = w.fs[sp]
            if ren and pl["cap"] == "CreateCopy" and w.exists(ren["to"]) and target_same(c, pl, ren["to"], final=True):
                yield from jw(c, eid, "RecordNamed", lambda x: acc.get(x).update(len=s.size, sha=s.sha, scan=s.cid))
                r = "go"
            else:
                unf = ren["to"] if (ren and pl["cap"] == "CreateCopy" and w.exists(ren["to"])) else None
                r = yield from fresh_attempt(c, eid, acc, mem, apply_mem, pl, sp, unfinished=unf)
        elif pl is not None and pl["placed"] is not None:
            r = yield from after_placed(c, eid, acc, mem, apply_mem, pl, sp)
        elif pl is not None and pl["ren"] is not None:
            tleft = pl.get("target") and not pl["same"] and w.exists(pl["target"])
            if sp is None and tleft and not pl["ren"].get("judged"):
                r = yield from source_gone(c, eid, acc, mem, apply_mem, pl)
            else:
                r = yield from resume_renaming(c, eid, acc, mem, apply_mem, pl, sp)
        elif sp is None:
            r = yield from source_gone(c, eid, acc, mem, apply_mem, pl)
        else:
            r = yield from fresh_attempt(c, eid, acc, mem, apply_mem, pl, sp)
        if r == "switch":
            return "go"                          # (v17: a cross-form adopt changed the entry's phase)
        if r != "go":
            return r
    w.problems.append("place loop")
    return "stop"


def fresh_attempt(c, eid, acc, mem, apply_mem, pl, sp, replace=None, unfinished=None):
    """`named` with a fresh nonce target (NONCE; v15: the journaled tokened target resumed), the older targets
    deleted by name, the target made, its id, the copy, the flush by kind, then `renaming`. A cloud folder on the
    work file's volume names the work file itself and renames it once. A journaled CreateCopy makes no target."""
    w, F = c.w, c.F
    e = c.entry(eid)
    s = w.fs[sp]
    if replace is None and pl is not None and pl.get("replace") and pl["placed"] is None:
        replace = pl["replace"]                  # (a replacing attempt a crash cut goes on replacing)
    final = acc.final(e) if replace is None else replace["path"]
    if unfinished and unfinished not in e["unfinished"]:
        def unf(x):
            p = acc.get(x)
            x["unfinished"].append(unfinished)
            # (v17: a replace's old-part stays named until the next attempt deletes it by name)
            if p.get("ren") and p["ren"].get("old") and p["ren"]["old"] not in p["older"]:
                p["older"] = p["older"] + [p["ren"]["old"]]
            p["ren"] = None
        yield from jw(c, eid, "RecordRenaming", unf)
        return "go"
    if pl is None and replace is None and acc.idx is not None:
        r = yield from cross_form(c, eid, acc, mem, apply_mem, None)
        if r is not None:
            return r
    if pl is None and replace is None and "ADOPT_TAKEN" in F:
        # (V round 15 M11) before its first name: this recording's own stem series on the destination (`S`, `S (2)`,
        # ...) may already hold it, finished by another copy (a VM clone, a restored snapshot): adopted, never doubled
        base = final.split(".")[0].rstrip("0123456789")
        for q in sorted(p for p in w.fs if is_dest(p) and not split_t(p) and p.split(".")[0].rstrip("0123456789") ==
                        base and p.endswith(final[final.index("."):])):
            if adoptable(c, w.fs[q], s.size, s.sha, s.cid):
                yield at("CheckTarget", q)
                yield from adopt(c, eid, acc, pl, q, s)
                return "go"
    if replace is None and w.exists(final):
        f = w.fs[final]
        if adoptable(c, f, s.size, s.sha, s.cid):
            yield at("CheckTarget", final)
            yield from adopt(c, eid, acc, pl, final, s)
            return "go"
        unf = None
        if f.size == s.size and f.sha != s.sha and final in series_files(c, e) and f.content in ("torn", "partial"):
            unf = final                          # (a torn final of our length: named, never touched)
        if acc.idx is None:                      # the name is another file's already: a fresh stem first
            yield from collide(c, eid, final, unf=unf)
        else:
            yield from keep_fresh_to(c, eid, acc.idx, final, unf=unf)
        return "go"
    same = w.shape.same_volume and not (pl and pl.get("copyform"))
    cap = pl["cap"] if pl else w.shape.cap
    n = c.draw()
    if same:
        target = sp
    elif cap == "CreateCopy":
        target = None                            # (this fold's pick: a journaled CreateCopy makes no nonce target)
    elif "NONCE" in F:
        # (v17, X11d (5) Z32: `<final>.<own>-<item>-<nonce>.snapflare-place-part`, the item the entry's id)
        target = tname(final, "%s-%s%d-n%d" % (c.run, eid, e["cur"], n), "place")
    else:                                        # v15: the journaled tokened target resumed by every attempt
        target = pl["target"] if pl and pl.get("target") else tname(final, e["lineage"][0], "place")
    older = []
    if pl:
        older = [t for t in pl["older"] + ([pl["target"]] if pl.get("target") and not pl.get("same") else [])
                 + ([pl["ren"]["old"]] if pl.get("ren") and pl["ren"].get("old") else [])
                 if t != target and t]
    new = dict(final=final, target=target, nonce=n, older=older, len=s.size, sha=s.sha, scan=s.cid, cap=cap,
               tid=None, ren=None, placed=None, same=same, copyform=bool(pl and pl.get("copyform")),
               replace=replace, failed=False, unfinished=None, rb=pl.get("rb", 0) if pl else 0)
    yield from jw(c, eid, "RecordNamed", lambda x: (acc.put(x, new), x.update(parked=None), apply_mem(x)))
    gone_older = [t for t in older if w.exists(t)]
    if gone_older and (w.shape.network or w.shape.dunproven) and "PLACE_RECORD" in F:
        # (v18: listed before they are deleted, so a cut that undoes a delete of a piece that then closes unplaced
        # leaves no name unlisted; found under a live server cut, S17)
        yield from write_place_record(c, new, gone_older)
    for t in older:
        if w.exists(t):
            yield at("DeleteTarget", t)
            w.delete(c, t)
    if same:
        tid, tidf = w.fs[sp].id, ident_now(w, sp)
        yield from jw(c, eid, "RecordTargetId", lambda x: acc.get(x).update(tid=tid, tidf=tidf))
    elif target is not None:
        if w.exists(target):
            if "NONCE" in F:
                if w.shape.shared_rng:
                    # v18 (Z63): a split clone drawing our random stream made this name first: never ours; a fresh
                    # nonce, this one dropped from the older list (it is the other copy's)
                    yield from jw(c, eid, "RecordNamed", lambda x: acc.get(x).update(
                        target=None, older=[t for t in acc.get(x)["older"] if t != target]))
                    return "go"
                w.problems.append("a fresh nonce target already there: " + target)
                return "stop"
            # v15: the tokened target is ours by its name: adopted, compared and written again through its handle
        else:
            yield at("CreateTarget", target)
            if w.create(c, target) is None:
                if w.shape.shared_rng and "NONCE" in F:
                    yield from jw(c, eid, "RecordNamed", lambda x: acc.get(x).update(
                        target=None, older=[t for t in acc.get(x)["older"] if t != target]))
                return "go"
            e = c.entry(eid)
            spc = spec_piece(w, e, e["cur"])
            if spc.vanish == "wipe_new" and (eid, e["cur"]) not in w.vanish_done and acc.idx is None:
                w.vanish_done.add((eid, e["cur"]))
                wipe(c, eid, e["cur"])           # the work folder cleared just after the target's create (S4)
        tid, tidf = w.fs[target].id, ident_now(w, target)    # (v21, F2: target_id, read before CopyData)
        yield from jw(c, eid, "RecordTargetId", lambda x: acc.get(x).update(tid=tid, tidf=tidf))
        if target not in w.fs:
            return "go"                          # (a server cut undid the create: the records are read again)
        if held_open(c, target):
            # v19 (S54): the write open of a target a dead client's durable handle holds answers 32 (only the
            # resumed v15 target meets it; NONCE's fresh name never does): PlacementBusy, uncounted
            yield from jw(c, eid, "ParkBusy", lambda x: (x.update(parked="PlacementBusy"), apply_mem(x)))
            return "stop"
        t = w.fs[target]
        if not (t.size == s.size and t.sha == s.sha):
            ok = yield from copy_into(c, eid, target, sp, acc)
            if not ok:
                return "go"
        yield at("SyncTarget", target)
        sync_by_kind(c, target)
    ren = dict(to=final, cap=cap)
    if replace is not None:
        ren["old"] = tname(final, "%s-n%d" % (c.run, n), "old")
    tg0 = sp if same else target
    if "TARGET_REREAD" in F and tg0 is not None and w.exists(tg0):
        # v22 (H8, V round 21 Minor 4): the target's identity re-read on its handle after SyncTarget, journaled with
        # `renaming`; the renaming resume compares it by same_file (a creation time the first write moved included)
        ren["tidr"] = ident_now(w, tg0)
    yield from jw(c, eid, "RecordRenaming", lambda x: acc.get(x).update(ren=ren))
    mem["fresh"].add(("ren", eid, acc.idx))      # (this process flushed the target it is about to place)
    return "go"


def adopt(c, eid, acc, pl, final, s, unf=None):
    """ADOPT_TAKEN: the taken final is this recording, placed by another copy: recorded as placed with the judge's
    own hash (v18 Z81: `AdoptAnswer::Same { len, sha256 }`; its target, if any, is deleted by name after). (v25: v18's
    `loser`, an adopt while another copy held the claim, went with the claim.)"""
    w = c.w
    f = w.fs.get(final)
    if f is None:
        return                                   # (it went while we read it: the records are read again)
    base = pl or dict(final=final, target=None, nonce=w.tick(), older=[], len=s.size, sha=s.sha, scan=s.cid,
                      cap=w.shape.cap, tid=None, ren=None, same=False, copyform=False, replace=None, failed=False,
                      unfinished=None, rb=0)
    new = dict(base, placed=dict(path=final, len=f.size, mtime=f.mtime, uid=f.uid, sha=f.sha, boot=w.boot,
                                 fid=ident_now(w, final)),
               adopted=True)
    yield from jw(c, eid, "RecordPlaced", lambda x: (acc.put(x, new), x.update(parked=None),
                                                     x["unfinished"].append(unf) if unf and unf not in
                                                     x["unfinished"] else None))


def record_placed(c, eid, acc, path, damaged=False, torn=False):
    """`placed`: the final's length and modified time as they are (its identity for the post-place rules), and the
    bytes it must hold (named's SHA-256; a damaged one's own). torn: ours by id but not whole after a cut on a drive
    whose syncs prove nothing, so the fresh replacing target follows (UNPROVEN_REDO)."""
    w = c.w
    f = w.fs.get(path)
    if f is None and "RP_FIX" in c.F:
        return "go"                              # (v18 Z95: gone after the place, a cut undid it: read again)
    f = w.fs[path]                               # (RP_FIX removed: a stat of the name, a dead end when it is gone)
    own = (f.size, f.mtime, f.uid, f.sha)        # (the place's own result: the identity its handle answered)
    fid = ident_now(w, path)                     # (v20, E1; v21, F2: Placed.id, re-read on the handle after SyncTarget)
    pl = c.raw(eid) and acc.get(c.raw(eid))

    def fn(x):
        # v19 (D8, V round 18 Minor 3): the identity is taken at the journal write, after RecordPlaced's crash point,
        # so a server cut between the place's answer and this write lands here; RP_FIX keeps the place's own answer,
        # its removed form stats the name (a dead end once the cut undid the place)
        size, mtime, uid, fsha = own if "RP_FIX" in c.F else (lambda g: (g.size, g.mtime, g.uid, g.sha))(w.fs[path])
        sha = fsha if (damaged or not pl) else pl["sha"]
        pp = dict(path=path, len=size, mtime=mtime, uid=uid, sha=sha, boot=w.boot,
                  fid=fid if "RP_FIX" in c.F else (ident_now(w, path) if path in w.fs else None))
        acc.get(x).update(placed=pp, damaged=damaged, failed=torn)
    yield from jw(c, eid, "RecordPlaced", fn, late=True)
    return "go"


def next_place_name(c, eid, acc, pl, old, unfinished=None):
    """Taken (or a CreateCopy final not provably ours): the caller's next name under a new `renaming`, the flushed
    target kept; an unproven CreateCopy final named with the unfinished-copy words, never touched."""
    w = c.w
    e = c.entry(eid)
    # (v25, X11l: v18's series judge under the claim and W38's claim-named target went with the claim; a Taken is
    # judged at PlaceTarget, Same adopting and Different the next name)
    nf = next_name(c, e, old)
    t = w.tick()

    def fn(x):
        p = acc.get(x)
        p["ren"] = dict(p["ren"], to=nf, ftid=None)
        p["final"] = nf
        acc.rename_to(x, old, nf, t)
        if unfinished and unfinished not in x["unfinished"]:
            x["unfinished"].append(unfinished)
    yield from jw(c, eid, "RecordRenaming", fn)
    return "go"


def sync_linked(c, to, tgt):
    """SyncLinked (v18, X11e (5) Z95): between the link and the unlink the final is reopened by name, checked to be
    the target's file and flushed (which commits the link on the server); a final gone there is linked again (the
    records read again), never followed by the unlink. Answers None to unlink."""
    w = c.w
    if "SYNC_LINKED" not in c.F or not w.shape.network:
        return None
    yield at("SyncLinked", to)
    f = w.fs.get(to)
    if f is None or f is not w.fs.get(tgt):
        return "go"
    w.flush_file(c, to)
    return None


def do_place(c, eid, acc, mem, apply_mem, pl, sp):
    """PlaceTarget by the journaled capability (X11c (2)): Moved, Taken (the next name, or ADOPT_TAKEN), Busy
    (parked PlacementBusy), SourceGone (read again), Unsupported (CAP_CHAIN: the next capability under a new
    `renaming`; a same-volume rename falls to the copy form)."""
    w, F = c.w, c.F
    ren = pl["ren"]
    to, cap = ren["to"], ren["cap"]
    tgt = sp if pl["same"] else pl["target"]
    r = yield from cross_form(c, eid, acc, mem, apply_mem, pl)
    if r is not None:
        return r
    yield at("PlaceTarget", to)
    w.race_at(c, "PlaceTarget", to)
    if cap == "Rename":
        got = w.move(c, tgt, to, check_maker=False)
    elif cap == "LinkUnlink":
        got = w.link(c, tgt, to)
    else:
        got = "Taken" if w.exists(to) else ("Moved" if w.create(c, to) is not None else "Taken")
    if got == "Unsupported":
        if "CAP_CHAIN" not in F:
            w.problems.append("protocol dead end: Unsupported has no answer")
            return "stop"
        if pl["same"]:
            return (yield from fresh_attempt(c, eid, acc, mem, apply_mem, dict(pl, copyform=True, same=False,
                                                                              target=None), sp))
        nxt = next_cap(cap)
        yield from jw(c, eid, "RecordRenaming", lambda x: (acc.get(x).update(cap=nxt),
                                                            acc.get(x)["ren"].update(cap=nxt)))
        return "go"
    if got == "Taken":
        f = w.fs.get(to)
        if f is not None and sp is not None and adoptable(c, f, pl["len"], pl["sha"], pl["scan"]):
            yield at("CheckTarget", to)
            yield from adopt(c, eid, acc, pl, to, w.fs[sp])
            return "go"
        unf = None
        if f is not None and f.size == pl["len"] and f.sha != pl["sha"] and to in series_files(c, c.raw(eid)) and \
                f.content in ("torn", "partial"):
            unf = to                             # (a torn final of our length: named, never touched)
        return (yield from next_place_name(c, eid, acc, pl, to, unfinished=unf))
    if got == "Busy":
        yield from jw(c, eid, "ParkBusy", lambda x: (x.update(parked="PlacementBusy"), apply_mem(x)))
        return "stop"
    if got == "SourceGone":
        return "go"
    if cap == "LinkUnlink":
        r = yield from sync_linked(c, to, tgt)
        if r is not None:
            return r
        yield at("UnlinkTarget", tgt)
        w.unlink(c, tgt)
    elif cap == "CreateCopy":
        fid, fidf = w.fs[to].id, ident_now(w, to)            # (v21, F2: target_id, read before CopyData)
        yield from jw(c, eid, "RecordTargetId", lambda x: acc.get(x)["ren"].update(ftid=fid, ftidf=fidf))
        # (v23, J3; M round 22 Major 2, traps m5, MV m8: v22's second RecordTargetId after the first CopyData is
        # retired; v25: with the claim gone the checked-handle rewrite stands on the first record on every kind)
        ok = yield from copy_into(c, eid, to, sp, acc)
        if not ok:
            return "go"
        yield at("SyncTarget", to)
        sync_by_kind(c, to)
        if tgt and w.exists(tgt):
            if (w.shape.network or w.shape.dunproven) and "PLACE_RECORD" in F:
                # v21 (F8's OTHER_POINTS, the M fold's request on S19): W70's switch lists the Rename target before
                # its delete, like every other delete of our own names on such a destination
                yield from write_place_record(c, pl, [tgt])
            yield at("DeleteTarget" if win() else "UnlinkTarget", tgt)   # (v19, D18: cfg(not(windows)))
            w.delete(c, tgt)
    return (yield from record_placed(c, eid, acc, to, damaged=bool(ren.get("damaged"))))


def resume_renaming(c, eid, acc, mem, apply_mem, pl, sp):
    """`renaming` is the last record: the crash rules (X11c (2))."""
    w, F = c.w, c.F
    ren = pl["ren"]
    to, cap = ren["to"], ren["cap"]
    tgt = None if pl["same"] else pl["target"]
    if pl["same"]:
        tpresent = sp is not None
    else:
        tpresent = tgt is not None and w.exists(tgt)
    if ren.get("old"):
        return (yield from resume_replace(c, eid, acc, mem, apply_mem, pl, sp))
    f = w.fs.get(to)
    if cap == "CreateCopy":
        if sp is None and not (f is not None and target_same(c, pl, to, final=True)):
            return ("Missing", [to] if f is not None else [])
        if f is not None and f.size == pl["len"] and f.sha == pl["sha"] and "SHA_OWN" in F and \
                not dataless(w, to) and ren.get("ftid") is not None:
            # (this fold's pick) a whole final whose id a remount renumbered is ours by its bytes, read only
            return (yield from record_placed(c, eid, acc, to, damaged=bool(ren.get("damaged"))))
        if f is not None and ren.get("ftid") is not None and (target_same(c, pl, to, final=True) or "CC_OWN" not in F):
            if f.size == pl["len"] and f.sha == pl["sha"]:
                return (yield from record_placed(c, eid, acc, to, damaged=bool(ren.get("damaged"))))
            if sp is None and f.size == 0:
                return ("Missing", [], [to])     # ours and empty: no safe delete of a final name here; named
            if sp is None and "KEEP_DAMAGED" not in F:
                return ("Missing", [], [])
            # (v25, X11l: v18's Z63 rule under the claim, a CreateCopy final never continued, went with the claim)
            if sp is not None:                   # ours and short: written again through its checked handle
                ok = yield from copy_into(c, eid, to, sp, acc)
                if not ok:
                    return "go"
                yield at("SyncTarget", to)
                sync_by_kind(c, to)
                return (yield from record_placed(c, eid, acc, to))
            return (yield from record_placed(c, eid, acc, to, damaged=True))
        if f is not None and "CC_OWN" not in F:  # (removed: a final at the name taken as ours, written into)
            ftid, ftidf = f.id, ident_now(w, to)
            yield from jw(c, eid, "RecordTargetId", lambda x: acc.get(x)["ren"].update(ftid=ftid, ftidf=ftidf))
            return "go"
        if f is not None:                        # not provably ours: never touched; the next name, named
            return (yield from next_place_name(c, eid, acc, pl, to, unfinished=to))
        return (yield from do_place(c, eid, acc, mem, apply_mem, pl, sp))
    if not tpresent:
        if f is not None and (target_same(c, pl, to) or ("SHA_OWN" in F and f.size == pl["len"] and f.sha == pl["sha"]
                                                    and not dataless(w, to))):
            whole = f.size == pl["len"] and f.sha == pl["sha"]
            torn = not whole and sp is not None and w.shape.dunproven and "UNPROVEN_REDO" in F
            return (yield from record_placed(c, eid, acc, to, damaged=bool(ren.get("damaged")) or
                                             (sp is None and not whole), torn=torn))
        if sp is None:
            return ("Missing", [to] if f is not None else [])
        # not ours: the step runs again under a fresh nonce (the old target, if it comes back, deleted by name); a
        # file at the final name that may be our renamed target, torn by a cut and renumbered (this fold's find), is
        # never touched and is named with the unfinished-copy words
        return (yield from fresh_attempt(c, eid, acc, mem, apply_mem, pl, sp, unfinished=to if f is not None else None))
    if cap == "LinkUnlink" and f is not None and f is w.fs.get(tgt):
        r = yield from sync_linked(c, to, tgt)   # (v18 Z95)
        if r is not None:
            return r
        yield at("UnlinkTarget", tgt)            # the link landed: the target unlinked by name
        w.unlink(c, tgt)
        return (yield from record_placed(c, eid, acc, to, damaged=bool(ren.get("damaged"))))
    if w.shape.dunproven and sp is not None and ("ren", eid, acc.idx) not in mem["fresh"] and \
            "UNPROVEN_REDO" in F and not pl["same"]:
        # (this fold's find) a target found after a restart on a drive whose flush proves nothing may be torn: never
        # placed; the step runs again under a fresh nonce from the local file (its older target deleted by name)
        return (yield from fresh_attempt(c, eid, acc, mem, apply_mem, pl, sp))
    return (yield from do_place(c, eid, acc, mem, apply_mem, pl, sp))


def resume_replace(c, eid, acc, mem, apply_mem, pl, sp):
    """FRESH_REPLACE's Save As form (X11b (5), X11c (2)): our placed final set aside to its old-part name, checked
    against `placed`'s identity on its handle, the fresh target placed, then the old-part deleted by name."""
    w = c.w
    ren = pl["ren"]
    to, old, rep = ren["to"], ren["old"], pl["replace"]
    tgt = pl["target"]
    fo, fold, ft = w.fs.get(to), w.fs.get(old), w.fs.get(tgt) if tgt else None
    if fold is None and fo is not None and ft is not None:
        yield at("SetAsideOld", old)
        if (fo.size != rep["len"] or fo.mtime != rep["mtime"]) and "CHANGED_PARK" in c.F:
            # v18 (X11e (B) Z85): the final changed since our placement, before any `verified`: the person's or
            # another program's, never touched and never placed beside it: parked ChangedBeforeCheck
            return (yield from changed_park(c, eid, apply_mem, to))
        if fo.size != rep["len"] or fo.mtime != rep["mtime"]:
            # the final changed since our placement, before any `verified`: another's now, never touched; v17: our
            # fresh, flushed target is placed at the next name instead (X11d (B): placed once more)
            nf = next_name(c, c.entry(eid), to)
            t = w.tick()

            def fn(x):
                p = acc.get(x)
                p["ren"] = dict(to=nf, cap=p["cap"])
                p["final"] = nf
                p["replace"] = None
                acc.rename_to(x, to, nf, t)
            yield from jw(c, eid, "RecordRenaming", fn)
            return "go"
        got = w.move(c, to, old, check_maker=False)
        if got == "Busy" and "SETASIDE_ANSWER" in c.F:
            # v17 (V round 16 Minor 2): a player or thumbnailer holds the final on the share: parked, retried
            yield from jw(c, eid, "ParkBusy", lambda x: (x.update(parked="PlacementBusy"), apply_mem(x)))
            return "stop"
        return "go"                              # (Moved; SourceGone and Taken read the records again)
    if fo is None and ft is not None:
        yield at("PlaceTarget", to)
        got = w.move(c, tgt, to, check_maker=False)
        if got == "Taken":
            f2 = w.fs.get(to)
            if f2 is not None and sp is not None and adoptable(c, f2, pl["len"], pl["sha"], pl["scan"]):
                yield at("CheckTarget", to)      # (another copy placed this recording while we replaced ours)
                yield from adopt(c, eid, acc, pl, to, w.fs[sp])
                return "go"
            return (yield from next_place_name(c, eid, acc, pl, to))
        if got != "Moved":
            return "go"
        return (yield from record_placed(c, eid, acc, to))
    if ft is None and fo is not None and (target_same(c, pl, to) or (fo.size == pl["len"] and fo.sha == pl["sha"])):
        return (yield from record_placed(c, eid, acc, to))
    if sp is None:
        return ("Missing", [])
    # (v17, as resume_renaming: our renamed target a cut tore and renumbered is not provably ours: named with the
    # unfinished-copy words, never touched, before the replace runs again)
    unf = to if (ft is None and fo is not None and fold is not None) else None
    return (yield from fresh_attempt(c, eid, acc, mem, apply_mem, pl, sp, replace=rep, unfinished=unf))


def after_placed(c, eid, acc, mem, apply_mem, pl, sp):
    """`placed` is the last record: the post-place sync (V's pick: a crash re-runs it, since the target's bytes were
    flushed before the place; only a sync that answered a failure takes FRESH_REPLACE's fresh target), the
    destination's leftover names deleted by name (v17: listed in a PlaceRecord), then (v17, X11d (B)) on a Network,
    Virtual or Unlisted destination the read-back: equal journals `verified` and only then is the local file deleted;
    unequal, short, gone or changed places once more from a fresh nonce, and a second failure parks NotConfirmed with
    the local file kept. Local and Memory keep their syncs as the proof. After `verified`, nothing touches the
    final."""
    w, F = c.w, c.F
    pp = pl["placed"]
    fin = pp["path"]
    f = w.fs.get(fin)
    tgt = None if pl["same"] else pl["target"]
    rb_kind = w.shape.network or w.shape.dunproven
    held = w.shape.held_kind and "HOLD" in F     # v18 (X11e (B)): Unlisted, or an unproven read-back
    if pl.get("verified"):
        # (a crash after `verified`: the final is the person's from here; only the local file is still to go; v18:
        # on a held kind the hold is finished instead, never a delete)
        holding = held and (pl.get("holding") is not None or "HOLD_FIRST" in F)
        if holding:
            r = yield from hold_steps(c, eid, acc, sp)
            if r is not None:
                return r
        if sp is not None and not holding:       # (HOLD_FIRST removed: v17's "a crash after verified deletes it")
            yield at("DeleteSource", sp)
            w.delete(c, sp)
        return ("Placed", fin, pp["uid"], bool(pl.get("damaged")))
    if held and pl.get("holding") is not None and "HOLD_FIRST" in F:
        # v18 (Z66): `holding` is journaled only after an equal read-back: the hold is owed, never a read again
        r = yield from hold_steps(c, eid, acc, sp)
        if r is not None:
            return r
        return "go"
    ours_now = f is not None and f.size == pp["len"] and f.mtime == pp["mtime"]
    if pl.get("failed") and sp is not None and pl["cap"] == "CreateCopy" and f is not None and "CC_NO_REWRITE" in F:
        # v18 (Z63, W56): a CreateCopy final that failed its read-back is never written again through a later open:
        # the unconfirmed one is named with the unfinished-copy words and the placement takes the next name; v19
        # (CC_NO_REWRITE, found on S35u in power-c): on every kind, since the rewrite moves the final's modified
        # time and the next read-back reads our own write as a change before `verified` (ChangedBeforeCheck), leaving
        # a torn final named nowhere
        e = c.entry(eid)
        nf = next_name(c, e, fin)
        t = w.tick()

        def fn(x):
            p = acc.get(x)
            p.update(placed=None, failed=False, final=nf, ren=dict(to=nf, cap="CreateCopy", ftid=None))
            acc.rename_to(x, fin, nf, t)
            if fin not in x["unfinished"]:
                x["unfinished"].append(fin)
        yield from jw(c, eid, "RecordRenaming", fn)
        return "go"
    if pl.get("failed") and ours_now and sp is not None:
        if pl["cap"] == "CreateCopy" and "FRESH_REPLACE" in F:
            # X11c (2): on a CreateCopy volume the confirmed file's checked handle is written through again
            ok = yield from copy_into(c, eid, fin, sp, acc)
            if not ok:
                return "go"
            yield at("SyncTarget", fin)
            sync_by_kind(c, fin)
            return (yield from record_placed(c, eid, acc, fin))
        if "FRESH_REPLACE" in F:
            return (yield from fresh_attempt(c, eid, acc, mem, apply_mem, pl, sp, replace=pp))
        yield from jw(c, eid, "RecordPlaced", lambda x: acc.get(x).update(failed=False))
        return "go"
    if not ours_now and "UNDONE_PLACE" in F and pl["ren"] and not pl.get("adopted"):
        back = (sp is not None) if pl["same"] else (tgt is not None and w.exists(tgt) and w.fs[tgt] is not f)
        if back:
            # a cut undid the place (our nonce target, or the work file, is back), whatever took the final name
            # since: placed again under `renaming` (its own Taken moves it to the next name)
            ren = dict(pl["ren"])
            yield from jw(c, eid, "RecordRenaming", lambda x: acc.get(x).update(ren=ren, placed=None))
            return "go"
    person = f is None or not ours_now           # (v17: before `verified` a gone or changed final is a failed one)
    verify = "VERIFY" in F
    if not verify and not person and sp is None and w.shape.dunproven and acc.idx is None and \
            "UNPROVEN_REDO" in F and ("ren", eid, acc.idx) not in mem["fresh"] and "GONE_COPY" in F:
        # (v16's find, VERIFY removed) no local file left and a drive whose syncs prove nothing: the placed final is
        # judged before the piece's parts go; not whole is finished again from the parts and replaces it
        e = c.entry(eid)
        if any(ours(c, e, r) for r in e["pieces"][e["cur"]]):
            yield at("CheckTarget", fin)
            if not (f.size == pl["len"] and f.sha == pl["sha"]):
                yield from jw(c, eid, "RecordPlaced", lambda x: acc.get(x).update(failed=True))
                return ("Remux",)
    # the destination's leftover names deleted by name first, so a Network post-place flush commits them too
    gone_names = []
    for t in ([tgt] if tgt else []) + list(pl["older"]):
        # (v18, V round 17 M4, LINK_LEFTOVER: a nonce name that is a second link to the final is a leftover too)
        if t and w.exists(t) and (w.fs[t] is not w.fs.get(fin) or "LINK_LEFTOVER" in F):
            yield at("DeleteTarget", t)
            w.delete(c, t)
            gone_names.append(t)                 # (a target that was not placed: an adopt's, a CreateCopy's)
    if pl["ren"] and pl["ren"].get("old") and w.exists(pl["ren"]["old"]):
        yield at("DeleteOld", pl["ren"]["old"])
        w.delete(c, pl["ren"]["old"])
        gone_names.append(pl["ren"]["old"])
    gone_names = set(gone_names) | {t for t in pl["older"] if t and not w.exists(t)}
    if tgt and not w.exists(tgt) and (pl["cap"] == "CreateCopy" or pl.get("adopted")):
        gone_names.add(tgt)                      # (a target deleted unplaced: before CreateCopy, or an adopt's)
    if tgt and not w.exists(tgt) and pl["ren"] and pl["ren"]["cap"] == "LinkUnlink" and "LINK_LEFTOVER" in F:
        gone_names.add(tgt)                      # (v18, V round 17 M4: LinkUnlink's unlink is a delete of a name)
    if tgt and not w.exists(tgt) and w.shape.dkind == "Unlisted" and "LIST_PLACED" in F:
        # v18 pick (W40): on Unlisted the target renamed onto the final is listed too: a later cut that undoes the
        # place brings it back unnamed once the entry has closed, and the held copy, not that target, is the copy
        gone_names.add(tgt)
        # v21 (F2): listed with Placed.id (read after SyncTarget), compared by same_file at the repeat
        lp = {tgt: (pp.get("fid"), pl.get("tidf"))}
    else:
        lp = None
    gone_names = sorted(gone_names)
    if gone_names and rb_kind and "PLACE_RECORD" in F:
        # v17 (X11d (5) Z30): what this placement deleted on such a destination (its RecordNamed's older targets
        # too), repeated at each start
        yield from write_place_record(c, pl, gone_names, lp=lp)
    # (v21, the model's own find on S45d: keyed by the placed file too, so the replacing placement after a same-run
    # read-back failure runs its own post-place sync; keyed by the name alone it skipped it, and a server cut then
    # undid the unflushed replace)
    if not person and ("post", eid, fin, pp["uid"]) not in mem["fresh"]:
        yield at("PostPlaceSync", fin)
        post_sync(c, fin, pl)
        mem["fresh"].add(("post", eid, fin, pp["uid"]))
    person_early(c, fin)                         # (v18, S42 to S44: the person before `verified`)
    if (rb_kind and verify) or (person and verify):
        if rb_kind:
            if w.shape.rb_error and not w.rb_error_done:
                w.rb_error_done = True           # (S45: the share drops during the read, for this push)
                if "READ_ERR" in F:
                    # v18 (Z80): a read error is no answer: parked FolderMissing uncounted, read again at the next push
                    yield at("ReadBack", fin)
                    return (yield from park_missing(c, eid))
                yield at("ReadBack", fin)
                return (yield from read_back_failed(c, eid, acc, apply_mem, pl, completed=False))
            yield at("ReadBack", fin)
        g = w.fs.get(fin)
        if "READBACK_ID" in F:
            # v18 (V round 17 M3 (b), Z95): the final judged by what this read's own open sees, never the stat taken
            # before the post-place sync
            ours_rb = g is not None and g.size == pp["len"] and g.mtime == pp["mtime"]
        else:
            ours_rb = not person
        whole = g is not None and ours_rb and g.size == pp["len"] and g.sha == pp["sha"]
        if whole and w.shape.rb_bad and w.rb_bad_on and c.m == "m1":
            whole = False                        # (v21, F4: S45t to S45w, other bytes read until the person acts)
        if whole:
            if held:
                if "HOLD_FIRST" in F:
                    # v18 (X11e (B) Z66): the hold before `verified`: RecordHolding, WriteHeldRecord, HoldLocal,
                    # SyncHeld, RecordVerified, MarkHeld
                    r = yield from hold_steps(c, eid, acc, sp, g=g)
                    if r is not None:
                        return r
                else:
                    yield from jw(c, eid, "RecordVerified", lambda x: acc.get(x).update(verified=True, failed=False))
                    w.verified[g.uid] = fin
                    r = yield from hold_steps(c, eid, acc, sp, g=g)
                    if r is not None:
                        return r
                return ("Placed", fin, g.uid, bool(pl.get("damaged")))
            yield from jw(c, eid, "RecordVerified", lambda x: acc.get(x).update(verified=True, failed=False))
            w.verified[g.uid] = fin
            if w.shape.dkind == "Virtual":
                w.drive_owned.add(g.uid)             # (B): from here a Virtual drive owns it (v18: Virtual only)
        elif sp is None:
            e = c.entry(eid)
            if acc.idx is None and "GONE_COPY" in F and any(ours(c, e, r) for r in e["pieces"][e["cur"]]):
                # no local file but the parts: finished again from them, and the fresh target replaces the final
                if g is not None and ours_rb:
                    w.rb_unequal[(c.m, eid, e["cur"])] = w.rb_unequal.get((c.m, eid, e["cur"]), 0) + 1
                yield from jw(c, eid, "RecordReadBackFailed", lambda x: acc.get(x).update(
                    failed=True, rb=acc.get(x).get("rb", 0) + 1))
                return ("Remux",)
            if g is None:
                return ("Missing", [])
            return ("Placed", fin, g.uid, True)  # (the placed final is all there is: named Damaged)
        elif ours_rb:
            # v18 (Z85): the length and modified time still `placed`'s but other bytes: a tear; one placement again
            # (a fresh nonce target replacing it), a second parks NotConfirmed (PlaceLog::read_back_failed)
            return (yield from read_back_failed(c, eid, acc, apply_mem, pl, completed=True))
        elif "CHANGED_PARK" in F:
            # v18 (X11e (B) Z85): gone with no target back, or changed after `placed`, before `verified`: the
            # person's or another program's; parked with the local copy kept, never a silent re-place
            return (yield from changed_park(c, eid, apply_mem, fin))
        else:
            # (CHANGED_PARK removed, v17) gone or changed before `verified`: placed once more from a fresh nonce
            return (yield from fresh_attempt(c, eid, acc, mem, apply_mem, dict(pl, rb=1), sp))
    if sp is not None:
        yield at("DeleteSource", sp)
        w.delete(c, sp)
    return ("Placed", fin, f.uid if f is not None else pp["uid"], bool(pl.get("damaged")))


def read_back_failed(c, eid, acc, apply_mem, pl, completed):
    """PlaceLog::read_back_failed(count) (v18 Z82): a read that finished with another length or hash. At count 0 (or
    after the person's Try again) one placement again, the fresh replacing target; else the count goes to 2 and the
    entry parks NotConfirmed with the local copy kept. completed False: a read error counted (READ_ERR removed),
    which P23 names."""
    w = c.w
    e = c.raw(eid)
    key = (c.m, eid, e["cur"])
    if completed:
        w.rb_unequal[key] = w.rb_unequal.get(key, 0) + 1
    else:
        w.problems.append("P23 a read error counted as a failed read-back (%s)" % eid)
    rb = pl.get("rb", 0)
    if rb == 0 or pl.get("tried"):
        yield from jw(c, eid, "RecordReadBackFailed", lambda x: acc.get(x).update(failed=True, rb=1, tried=False))
        return "go"
    if rb < 2:
        yield from jw(c, eid, "RecordReadBackFailed", lambda x: acc.get(x).update(rb=2))
    # "Snapflare couldn't confirm <name> on <drive>, so it kept the recording on this computer." with Try again,
    # Save to another folder, Discard
    if c.raw(eid)["parked"] != "NotConfirmed":
        yield from jw(c, eid, "ParkNotConfirmed", lambda x: (x.update(parked="NotConfirmed"), apply_mem(x)))
    c.nc.add(eid)
    return "stop"


def changed_park(c, eid, apply_mem, fin):
    """Z85: 'Snapflare saved <name> to <drive>, but before it finished checking the file, it was moved, deleted or
    changed there. Snapflare kept its copy on this computer.' with Put it back and Discard; the claim stays held."""
    e = c.raw(eid)
    if e["parked"] != "ChangedBeforeCheck":
        yield from jw(c, eid, "ParkChangedBeforeCheck", lambda x: (x.update(parked="ChangedBeforeCheck"),
                                                                    apply_mem(x)))
    return "stop"


def hold_steps(c, eid, acc, sp, g=None):
    """X11e (B) Z66: the hold of the local file after an equal read-back (state::hold_placed), each step its own
    crash point with its resume: `holding` and no record writes it; the record and the file still in the work folder
    renames it; the file in held/ goes on to RecordVerified; after `verified` only MarkHeld is left. Answers None
    when the copy is held and `verified` journaled."""
    w, F = c.w, c.F
    e = c.raw(eid)
    pl = acc.get(e)
    pp = pl["placed"]
    if pl.get("holding") is None and sp is None and pl.get("verified"):
        return None
    if pl.get("holding") is None:
        n = c.draw()
        yield from jw(c, eid, "RecordHolding", lambda x: acc.get(x).update(holding=n))
        pl = acc.get(c.raw(eid))
    n = pl["holding"]
    rp = "%s:held/%s.json" % (c.m, n)
    hname = tname("B/" + pp["path"], "%s-n%d" % (c.run, n), "held")    # (held/<own>.<nonce>.<ext> in the model)
    hp = c.loc(hname)
    if rp not in w.fs and not pl.get("verified"):
        # (W42: with no local file left, another program deleted it, the record is written with no file, so the
        # later boot's read-back still tells the person; its words say no copy was kept)
        yield at("WriteHeldRecord", rp)
        w.held_key[rp] = w.okeys.get(c.m)        # (v21, F8: --orders follows the release to its placement)
        w.fs[rp] = w.jfile(dict(state="Holding", nonce=n, final=pp["path"], len=pp["len"], sha=pp["sha"],
                                mtime=pp["mtime"], uid=pp["uid"], fid=pp.get("fid"), boot=w.boot,
                                file=hname if sp else None,
                                eid=eid, why="Unlisted" if w.shape.dkind == "Unlisted" else "UnprovenRead"))
        note_written(w, "HeldRecord", w.fs[rp].content)
    if rp in w.fs and w.fs[rp].content["file"]:
        hp = c.loc(w.fs[rp].content["file"])
    if rp in w.fs and sp is not None and w.fs[rp].content["file"] and not w.exists(hp):
        yield at("HoldLocal", hp)
        got = w.move(c, sp, hp, check_maker=False)
        if got != "Moved":
            return "go"
        yield at("SyncHeld", hp)
        w.sync_folder(c, "W")
    if not pl.get("verified"):
        if not w.exists(hp) and sp is not None:
            return "go"                          # (the work file still there, not held: read the records again)
        if rp not in w.fs:
            return "go"
        if "HELD_NO_COPY" in F and sp is None and w.fs[rp].content["file"] and not w.exists(hp):
            # v22 (H6; V round 21 Minor 2 (b), S7 power-c: the cut undid the hold's rename before SyncHeld and another
            # program deleted the work file): neither the local nor the held file is left, so the record is rewritten
            # `copy: false` (W42's words: no copy kept), never a record that promises a copy
            yield at("WriteHeldRecord", rp)
            w.fs[rp] = w.jfile(dict(w.fs[rp].content, file=None))
        # (no local file at all, another program deleted it: nothing is left to hold; the read-back was equal)
        yield from jw(c, eid, "RecordVerified", lambda x: acc.get(x).update(verified=True, failed=False))
        gg = w.fs.get(pp["path"]) if g is None else g
        if gg is not None:
            w.verified[gg.uid] = pp["path"]
    if rp in w.fs and w.fs[rp].content["state"] == "Holding":
        yield at("MarkHeld", rp)
        w.fs[rp] = w.jfile(dict(w.fs[rp].content, state="Held"))
    return None


def source_gone(c, eid, acc, mem, apply_mem, pl):
    """The local file is gone (S3, S8, S15, S17): a finish whose covered parts are still on disk runs again
    (GONE_COPY); else the target, ours by its name (a CreateCopy final by its recorded id), is judged against
    `named`'s length and SHA-256 (M3, DIGEST): whole is placed; damaged but not empty is placed and named Damaged
    (KEEP_DAMAGED); else it is deleted by name and the piece is Missing."""
    w, F = c.w, c.F
    e = c.entry(eid)
    i = e["cur"]
    if acc.idx is None:
        wd = {rk(x) for x in e["work_deleted"]}
        left = [r for r in e["pieces"][i] if ours(c, e, r)]
        if "HAND_PARTS" not in F:                # round 13's M1 counted only parts outside work_deleted
            left = [r for r in left if rk(r) not in wd]
        if "GONE_COPY" in F and left:
            return ("Remux",)
    if pl is None:
        return ("Missing", [])
    if "M3" not in F:
        w.problems.append("P4 entry stuck")
        return "stop"
    ren = pl["ren"]
    cand = None
    if pl["cap"] == "CreateCopy" and not pl.get("copyform"):
        to = ren["to"] if ren else None
        if to and ren.get("ftid") is not None and w.exists(to) and w.fs[to].id == ren["ftid"]:
            cand = to
    elif pl.get("target") and not pl["same"] and w.exists(pl["target"]):
        cand = pl["target"]
    elif not pl["same"] and (w.shape.network or w.shape.dunproven):
        # (W69, found on S17 under a live server cut: a cut undid the delete of an older target of this entry, ours by
        # its name, while the current one went; whole by named's length and SHA-256 it becomes the target)
        olds = [t for t in pl.get("older", []) if w.exists(t) and place_part(t)]
        whole = [t for t in olds if w.fs[t].size == pl["len"] and w.fs[t].sha == pl["sha"]]
        some = [t for t in olds if w.fs[t].size > 0 and "KEEP_DAMAGED" in F]   # (else the last, damaged copy)
        for t in (whole or some)[:1]:
            if True:
                yield at("CheckTarget", t)
                if w.exists(t):
                    yield from jw(c, eid, "RecordNamed", lambda x, t=t: acc.get(x).update(
                        target=t, older=[o for o in acc.get(x)["older"] if o != t]))
                    return "go"
    unf = []
    if cand is not None:
        yield at("CheckTarget", cand)
        t = w.fs.get(cand)
        if t is None:
            return "go"                          # (v18: gone at its own open, a server cut undid it: read again)
        if "DIGEST" in F:
            good = t.size == pl["len"] and t.sha == pl["sha"]
        else:                                    # count, end and length: a torn tail of the right length passes
            good = t.size == pl["len"] and t.content in ("full", "torn")
        if good or ("KEEP_DAMAGED" in F and t.size > 0):
            if cand == pl.get("target"):
                nren = dict(ren or dict(to=pl["final"], cap=pl["cap"]), judged=True, damaged=not good)
                yield from jw(c, eid, "RecordRenaming", lambda x: acc.get(x).update(ren=nren))
                return "go"
            return (yield from record_placed(c, eid, acc, cand, damaged=not good))
        if cand == pl.get("target"):
            if (w.shape.network or w.shape.dunproven) and "PLACE_RECORD" in F:
                yield from write_place_record(c, pl, [cand])     # (v18, W43's class: listed before its delete)
            yield at("DeleteTarget", cand)       # a 0-byte nonce target: ours by its name, deleted by name
            w.delete(c, cand)
    if ren and pl["cap"] == "CreateCopy" and w.exists(ren["to"]) and ren["to"] != cand:
        if ren.get("ftid") is not None:
            unf = [ren["to"]]                    # a CreateCopy final not provably ours: named, never touched
    return ("Missing", unf)


def too_large_failure(c, eid, mem, apply_mem):
    """SPLIT removed: TooLarge answered as a failed finish (an attempt spent), as v15 would retry it."""
    yield from jw(c, eid, "RecordFailure", lambda x: (x.update(part=None, roles=[], scan=False, phase="Remuxing",
                                                               final_path=None, final_id=None, copying=None),
                                                      apply_mem(x)))
    return "go"


def split_piece(c, eid, mem, apply_mem):
    """SPLIT (V round 15 M9; X11c (1), (10) 8): a piece over the destination's max_file splits into pieces under
    it, one per part (each part rotated under max_file), in the journal's piece list; no attempt is spent and the
    partial finish part is listed and deleted."""
    w = c.w
    e = c.entry(eid)
    i = e["cur"]
    drop = [dc(r) for r in ([e["part"]] if e["part"] else []) + e["roles"] if ours(c, e, r)]
    t = w.tick()

    def fn(x):
        parts = x["pieces"][i]
        x["pieces"][i:i + 1] = [[r] for r in parts]
        x["sp"][i:i + 1] = [x["sp"][i]] * len(parts)
        x["subs"][i:i + 1] = [True] * len(parts)
        x["attempts"] = 0                        # (new pieces: none has spent an attempt)
        for r in drop:
            x["work_deleted"].append(dc(r))
        x.update(part=None, roles=[], scan=False, phase="Remuxing", final_path=None, final_id=None,
                 final_cid=None, copying=None)
        if x["piece_stem"] and x["piece_stem"]["hold"]:
            pass
        apply_mem(x)
    yield from jw(c, eid, "RecordSplit", fn)
    w.inflight.setdefault(c.m, set()).discard(skey(e))
    e = c.entry(eid)
    for r in drop:
        if ours(c, e, r):
            yield from delete_ref(c, e, r, "DeleteWork")
    return "go"


def copying(c, eid, mem, apply_mem):
    """A Staged finish piece's placement (phase Copying): place_staged, then V's write (1) as `backup_kept`."""
    return (yield from place_finish(c, eid, mem, apply_mem))


def place_finish(c, eid, mem, apply_mem):
    w, F = c.w, c.F
    r = yield from place_staged(c, eid, Acc(), mem, apply_mem)
    if r in ("stop", "go"):
        return r
    if r[0] == "Remux":
        return (yield from return_to_remux(c, eid))
    if r[0] == "Missing":
        return (yield from rule_b(c, eid, mem, apply_mem, left=r[2] if len(r) > 2 else (), unf=r[1]))
    _, fin, uid, damaged = r
    if damaged:
        return (yield from rule_b(c, eid, mem, apply_mem, damaged=[fin, "Damaged", uid]))
    if "COPIED" not in F:                        # v11: the source deleted and the piece never appended
        return (yield from close_piece(c, eid, mem, apply_mem, []))
    kind = "RawMkv" if fin.endswith(".mkv") else "Finished"
    return (yield from write1(c, eid, mem, apply_mem, [[fin, kind, uid]]))


def raw_end(c, eid, mem, apply_mem):
    w, F, shape = c.w, c.F, c.w.shape
    e = c.entry(eid)
    i = e["cur"]
    if e["place"] == "Staged" and "RAW_ADOPT" in F and e["copying"] is None:
        # (v25, X11l: W67's claim kinds, where this adopt ran inside the first Copy step's placement after its claim,
        # went with the claim; the adopt runs here on every kind, as v17 had it)
        # v17 (V round 16 M2): another copy finished this piece (its video packets equal the parts' by the scan; the
        # finish copies video unchanged): adopted as the piece's Finished item, read back, never placed raw beside it;
        # v18 (V round 17 M7, RAW_ADOPT_SOUND): only with the parts' sound in it too, else parked for the person
        po = piece_origins(c, e, i)
        for q in series_files(c, e):
            f = w.fs[q]
            if po and not q.endswith(".mkv") and other_copy(c, f) and f.content == "full" and \
                    video_of(f.origins) == video_of(po):
                if not sound_ok(c, f, po):
                    return (yield from sound_park(c, eid, apply_mem, q))
                yield at("CheckTarget", q)
                yield from adopt(c, eid, Acc(), None, q, f)
                return "go"
    reserved = (not e["placed"]) if "RESERVED" in F else (i == 0)
    if e["piece_stem"]:
        stem0 = e["piece_stem"]["stem"]
    elif reserved:
        stem0 = e["base"]
    else:
        stem0 = claim_stem(c, e)
    covered = [r for r in e["pieces"][i] if ours(c, e, r) and w.fs[rpath(c, e, r)].size > 0]
    if "KEEP_ALL" not in F:
        covered = covered[:1]                    # v13: only the first part is kept (V round 13 C1)
    left = []
    cp = e["copying"]
    drop = []
    if cp:
        # a finish placement that then ended raw: its nonce targets dropped by name by the Keeping's first step; a
        # CreateCopy final it made, ours by its recorded id (a final name with no safe delete there), emptied through
        # its checked handle and named in `left`
        names = sorted(n for n in [cp.get("target")] + list(cp["older"]) if n and not cp["same"])
        ccf = cp["ren"]["to"] if cp["ren"] and cp["cap"] == "CreateCopy" and cp["ren"].get("ftid") else None
        if names or ccf:
            drop = [["Drop", names, ccf, cp["ren"]["ftid"] if ccf else None]]
    stems = [stem0]
    while len(stems) < len(covered):
        stems.append(claim_stem(c, e, extra=stems))
    steps = []
    for r, st in zip(covered, stems):
        to = fref(st + ".mkv")
        f = w.fs[rpath(c, e, r)]
        if e["place"] == "Staged":
            # v16: M's files::place_staged per raw part (its own PlaceLog record in the step), which keeps the
            # local part as a backup or deletes it after the placement
            steps.append(["Copy", dc(r), to, f.size, None])    # (v25: v18's [5], the step's ClaimRecord, is gone)
        else:
            steps.append(["Move", dc(r), to, fkey(f) if shape.fat else None])
    for ph in (e["placeholder"], e["piece_stem"]["hold"] if e["piece_stem"] else None):
        if ph and ph["k"][0] == "F" and ph["k"][1].split(".")[0] in stems and ours(c, e, ph):
            steps.append(["Delete", stamp(c, ph, ph["k"][1])])
    if e["piece_stem"] and e["piece_stem"]["hold"] and e["piece_stem"]["hold"]["k"][0] == "T":
        hold = e["piece_stem"]["hold"]
        fin = e["piece_stem"]["stem"] + ext_of(e, i, w)
        if placeholder_ours(c, e, fin):
            steps.append(["Delete", stamp(c, fref(fin), fin)])
        elif ours(c, e, hold):
            steps.append(["Delete", dc(hold)])
    st0 = w.tick()
    ps = dc(e["piece_stem"]) if e["piece_stem"] else dict(stem=stem0, claimed_at=st0, hold=None)
    steps = drop + steps
    yield from jw(c, eid, "RecordKeeping", lambda x: (x.update(
        phase="Keeping", final_path=stems[0] + ".mkv", piece_stem=ps, copying=None,
        keeping=dict(steps=steps, next=0, to_id=None, started=st0, out=[])),
        x["left"].extend(p for p in left if p not in x["left"])))
    mem["fresh"].add(("keep", eid, i, 0))
    return "go"


def moved_here(c, e, frm, to, ck=None):
    """The Move step already happened: the file at `to` is the part (its stable id: v15 moves happen only on
    InPlace volumes; v16, FAT_KEY: on FAT its length and SHA-256 journaled in RecordKeeping)."""
    w = c.w
    f = w.fs.get(to)
    if f is None:
        return False
    if fat_path(w, to) and "FAT_KEY" in c.F:
        return ck is not None and fkey(f) == ck
    return f.id == frm["id"]


def keep_fresh_to(c, eid, idx, to, left=None, unf=None):
    """A Move or Copy step's `to` went to another file: a fresh `to`, journaled first (KeepFreshTo)."""
    e = c.entry(eid)
    stem = claim_stem(c, e)

    def fresh_to(x, idx=idx, stem=stem):
        x["keeping"]["steps"][idx][2] = fref(stem + ".mkv")
        if x["final_path"] == to:
            x["final_path"] = stem + ".mkv"
        if left and left not in x["left"]:
            x["left"].append(left)
        if unf and unf not in x["unfinished"]:
            x["unfinished"].append(unf)
    yield from jw(c, eid, "KeepFreshTo", fresh_to)


def keeping(c, eid, mem, apply_mem):
    w, F = c.w, c.F
    e = c.entry(eid)
    i = e["cur"]
    k = e["keeping"]
    while k["next"] < len(k["steps"]):
        idx = k["next"]
        st = k["steps"][idx]
        out = None
        oid = None
        maybe = None
        unf_now = []
        pth = st[2]["k"][1] if st[0] in ("Move", "Copy") else None
        if st[0] == "Move":
            frm, to = st[1], st[2]["k"][1]
            if moved_here(c, e, frm, to, st[3] if len(st) > 3 else None):
                out = "RawMkv"
                old = rpath(c, e, frm)
                if old and w.fs.get(old) is w.fs.get(to):
                    yield at("UnlinkOld", old)   # a crash between a link and its unlink left the part's name too
                    w.unlink(c, old)
            elif ours(c, e, frm):
                if w.exists(to):                 # another file took the name: a fresh `to`, journaled first
                    yield from keep_fresh_to(c, eid, idx, to)
                    e = c.entry(eid)
                    k = e["keeping"]
                    continue
                yield at("KeepMove", to)
                w.race_at(c, "KeepMove", to)
                spc = spec_piece(w, e, i)
                if spc.vanish == "move_live" and (eid, i) not in w.vanish_done:
                    # v20 (W83's Windows shape, N7w): the part goes between the hold's close and the DELETE open;
                    # the rename answers SourceGone and the vanish rules decide (KEEP_GONE)
                    w.vanish_done.add((eid, i))
                    src = rpath(c, e, frm)
                    if src:
                        w.tp_delete(src, (eid, i, int(frm["k"][3].split("-")[1])))
                got = yield from do_move(c, rpath(c, e, frm), to)
                if "MOVE_ANSWER" in F:
                    # V round 14 C1: the rename's own answer decides
                    if got == "Taken":
                        yield from keep_fresh_to(c, eid, idx, to)
                        e = c.entry(eid)
                        k = e["keeping"]
                        continue
                    if got == "Busy":
                        yield from jw(c, eid, "ParkBusy", lambda x: (x.update(parked="PlacementBusy"),
                                                                     apply_mem(x)))
                        return "stop"
                    if got == "SourceGone":
                        e = c.entry(eid)
                        k = e["keeping"]
                        continue
                if "DURABLE_MOVE" in F:
                    yield at("SyncFolder", to)
                    w.sync_folder(c, "D")
                out = "RawMkv"
            elif "KEEP_GONE" in F:
                out = "Missing"                  # the source is gone and `to` is not it: that file is missing
            else:
                yield at("KeepMove", to)         # v13: the move of a gone source, answered as kept
                out = "RawMkv"
        elif st[0] == "Delete":
            if ours(c, e, st[1]):
                yield from delete_ref(c, e, st[1], "KeepDelete")
        elif st[0] == "Drop":
            names, ccf, ftid = st[1], st[2], st[3]
            for path in names:
                if w.exists(path):               # our nonce targets, by their names
                    yield at("DeleteTarget", path)
                    w.delete(c, path)
            if names and (w.shape.network or w.shape.dunproven) and "PLACE_RECORD" in F:
                # v17 (this fold's pick): the Drop step's deletes go into a PlaceRecord of their own
                yield from write_place_record(c, dict(nonce="drop-%s-%d-%d" % (eid, i, idx)), names)
            if ccf and w.exists(ccf) and w.fs[ccf].id == ftid:
                # a CreateCopy final ours by its recorded id: emptied through its checked handle, never deleted
                yield at("DeleteTarget", ccf)
                w.fs[ccf].set("empty", 0, frozenset())
            if ccf and w.exists(ccf) and w.fs[ccf].size == 0:
                maybe = ccf
        elif st[0] == "Copy":
            if dest_state(c) == "away" or (dest_state(c) == "other" and "DEST_ID" in F):
                return (yield from park_missing(c, eid))
            r = yield from place_staged(c, eid, Acc(idx), mem, apply_mem)
            if r in ("stop", "go"):
                if r == "stop":
                    return "stop"
                e = c.entry(eid)
                k = e["keeping"]
                if k is None:
                    return "go"                  # (v17: the piece adopted another copy's finished file)
                continue
            if r[0] == "Placed":
                out, oid = ("Damaged" if r[3] else "RawMkv"), r[2]
                if "KEEP_PLACED_NAME" in F:
                    pth = r[1]                   # (v18, V round 17 M6: the name the Placed answer gives)
                    if not r[3] and not pth.endswith(".mkv"):
                        out = "Finished"         # (an adopt of another copy's finished file: its own kind)
            else:
                out, oid = "Missing", None
                unf_now = list(r[1])             # (journaled in this step's KeepNext)
                if len(r) > 2 and r[2]:
                    maybe = r[2][0]
        else:
            raise AssertionError(st[0])
        if st[0] == "Move" and out == "RawMkv" and w.exists(st[2]["k"][1]):
            oid = w.fs[st[2]["k"][1]].uid
        yield from jw(c, eid, "KeepNext", lambda x, out=out, oid=oid, maybe=maybe, unf=unf_now, pth=pth: (
            x["keeping"].update(next=x["keeping"]["next"] + 1, to_id=None),
            x["keeping"]["out"].append(out) if out else None,
            x["keeping"].setdefault("ids", []).append(oid) if out else None,
            x["keeping"].setdefault("paths", []).append(pth) if out else None,
            x["left"].append(maybe) if maybe and maybe not in x["left"] else None,
            x["unfinished"].extend(p for p in unf if p not in x["unfinished"])))
        mem["fresh"] = {f for f in mem["fresh"] if not (f[0].startswith("kc") and f[1:3] == (eid, i))}
        mem["fresh"].add(("keep", eid, i, idx + 1))
        e = c.entry(eid)
        k = e["keeping"]
    items = []
    outs = list(k["out"])
    ids = list(k.get("ids", []))
    paths = list(k.get("paths", []))
    for st in k["steps"]:
        if st[0] in ("Move", "Copy") and outs:
            o = outs.pop(0)
            oid = ids.pop(0) if ids else None
            to = paths.pop(0) if paths else st[2]["k"][1]
            if o == "Missing":
                items.append([to, "Missing", None])
            else:
                # (V round 15 Minor 1: the identity from KeepNext's outcome, never a read of a destination that
                # may be away now)
                items.append([to, o, oid])
    return (yield from write1(c, eid, mem, apply_mem, items))


def renamed(c, eid, mem, apply_mem):
    w, F = c.w, c.F
    e = c.entry(eid)
    i = e["cur"]
    final, part = e["final_path"], e["part"]
    fr_ = {"k": ("F", final), "id": e["final_id"], "cid": e["final_cid"]}
    final_ours = final is not None and w.exists(final) and ours(c, e, fr_)
    if "DURABLE_MOVE" in F and final is not None and part and not final_ours and ours(c, e, part) \
            and e["final_id"] is not None and e["place"] == "InPlace":
        # the move was undone: place again, delete nothing
        yield from jw(c, eid, "RecordPlacing", lambda x: x.update(phase="Placing"))
        return "go"
    covers = [dc(r) for r in e["pieces"][i] if not (e.get("direct") and part and rk(r) == rk(part))] + \
        [dc(r) for r in e["roles"]]
    hold = e["piece_stem"]["hold"] if e["piece_stem"] else None
    if hold and hold["k"][0] == "T" and ours(c, e, hold):
        covers.append(dc(hold))                  # a placeholder whose rename a power cut undid
    ph = e["placeholder"]
    if ph and ph["k"][1] != final and ours(c, e, ph) and not any(
            it[0] == ph["k"][1] for it in e["placed"]):
        covers.append(dc(ph))
    wd = {rk(x) for x in e["work_deleted"]}
    if not all(rk(r) in wd for r in covers):
        yield from jw(c, eid, "RecordWorkDeleted", lambda x: (x["work_deleted"].extend(
            [dc(r) for r in covers if rk(r) not in {rk(v) for v in x["work_deleted"]}]), apply_mem(x)))
    e = c.entry(eid)
    for r in covers:
        if ours(c, e, r):
            yield from delete_ref(c, e, r, "DeleteWork")
    if part and ours(c, e, part):
        p = rpath(c, e, part)
        yield at("DeletePart", p)
        if not w.delete(c, p):
            mem["add_und"].append(stamp(c, part, p))
    return (yield from close_piece(c, eid, mem, apply_mem, []))


# ---------------------------------------------------------------------------------------------------------------
# The driver and the properties.
# ---------------------------------------------------------------------------------------------------------------

def poisoned(w, c, name):
    p = w.shape.poison
    if not p or name != p[0] or c.m != "m1":
        return False
    if p[1] == "piece":
        key = w.cur_key
        if key in w.poisoned:
            return False
        w.poisoned.add(key)
        return True
    if w.poison_count < p[1]:
        w.poison_count += 1
        return True
    return False


class Run:
    """One process of Snapflare driven step by step: its crash point (and N12's pull) counted on its own steps."""

    def __init__(self, w, c, crash_at, trace, unplug_at=None, crash_after=None, cut_at=None, split_at=None,
                 on_split=None, stall_at=None):
        self.w, self.c, self.crash_at, self.trace = w, c, crash_at, trace
        self.unplug_at, self.crash_after = unplug_at, crash_after
        self.cut_at = cut_at            # v18 (server-live): the server cut before this step, the run going on
        self.split_at, self.on_split = split_at, on_split   # v18 (S50): a live VM clone split before this step
        self.stall_at = stall_at        # v19 (S53s): the VM sleeps before this step, then wakes with its handles gone
        self.gen = process(c)
        self.count = 0
        self.after = None
        w.running[c.m] = c

    def advance(self):
        """One step: None while the process runs on, else its outcome (done, crash, quit, v19 stall)."""
        w, c = self.w, self.c
        try:
            y = next(self.gen)
            if c.lost and y.split("@")[0] in DEST_STEPS:
                # v19 (V round 18 Minor 5, D5): this life's handles on the share are gone (a server restart, a long
                # sleep): the call's next I/O on the share fails, the job parks FolderMissing uncounted, and the next
                # call reads the records again (a journal step needs no share handle). (v25: v22's claim_own drop here
                # went with the claim.)
                c.lost = False
                if c.in_drive:
                    y = self.gen.throw(LostHandle("lost handle"))
        except StopIteration:
            return self.end("done")
        except (AssertionError, KeyError, TypeError, IndexError, AttributeError) as ex:
            w.problems.append("protocol dead end%s: %s %s" % (
                " (block copy)" if c.m == "m2" else "", type(ex).__name__, ex))
            return self.end("done")
        name = y.split("@")[0]
        if name not in STEPS and name not in OLD_STEPS:
            raise AssertionError("unknown step " + name)
        w.used.add(name)
        if win() and name in WIN_UNREACHED:
            # v20 (E5, E6): the Windows build's Step has no such variant (CONTRACT.md's NOT_ON_WINDOWS)
            w.problems.append("P27 the Windows profile took %s, a NOT_ON_WINDOWS step" % name)
        w.step_now = name
        if self.trace:
            w.trace.append(("2" if c.m == "m2" else "") + y)
        if w.olog is not None and c.m == "m1" and name in PLACE_STEPS:
            w.olog.append((w.okeys.get(c.m), name))      # (v21, F8: every PlaceStep of the placement it serves)
        if self.after is not None:
            if self.after == self.crash_after:
                return self.end("crash")
            self.after += 1
        elif self.unplug_at is not None and self.count == self.unplug_at:
            w.unplug()                           # the step goes on and meets the pulled drive
            self.after = 0
            self.count += 1
            return None
        elif self.split_at is not None and self.count == self.split_at:
            self.on_split(c)                     # the VM is cloned here; both go on from this step
            self.after = 0
            self.count += 1
            return None
        if self.cut_at is not None and self.count == self.cut_at:
            w.server_cut()                       # (the NAS loses power; SMB reconnects, a hard NFS mount waits)
        if self.stall_at is not None and self.count == self.stall_at:
            self.stall_at = None                 # (v19, S53s: the VM sleeps here; this step runs when it wakes)
            self.count += 1
            return "stall"
        if self.count == self.crash_at or poisoned(w, c, name):
            return self.end("crash")
        self.count += 1
        if self.count > STEP_BUDGET:
            w.problems.append("step budget")
            return self.end("done")
        return None

    def end(self, outcome):
        self.gen.close()
        if self.w.running.get(self.c.m) is self.c:
            del self.w.running[self.c.m]
        if outcome == "done" and self.c.stopped:
            outcome = "quit"
        return outcome

    def finish(self):
        while True:
            out = self.advance()
            if out is not None:
                return out


def between_runs(w, week=False):
    """v16: what happens between two of our starts: the person acts on a placed final (S26 to S28); v17: only on a
    final whose `verified` is journaled (from then it is the person's, X11d (B))."""
    person_act(w)


def person_act(w):
    """The person moves, deletes or edits a verified final once (V round 15 M4; v17: after `verified`): never
    written to, deleted or re-created by us after (P19); the frames they deleted or edited are theirs to lose."""
    sh = w.shape
    if not sh.person or w.person_done:
        return
    for uid, fin in sorted(w.verified.items()):
        f = w.fs.get(fin)
        if f is None or f.uid != uid:
            continue
        w.person_done = True
        if sh.person == "moved":
            del w.fs[fin]
            w.fs["P/" + fin] = f
            f.maker = ("X", "person")
            w.person_files["P/" + fin] = (f.uid, f.content)
            w.person_finals.add(fin)
        elif sh.person == "deleted":
            for o in f.origins:
                w.person_lost.add(o[:3])         # the person deleted our frames: theirs to delete
            del w.fs[fin]
            w.person_finals.add(fin)
        elif sh.person == "replaced":
            # v21 (F1, S41r): another computer deletes our verified final on the NAS's FAT stick and saves its own file
            # in the freed directory slot: the slot's id and times (HELD_FORGE: its own modified time); our frames
            # are still the held copy's, never the other computer's to drop (only while a HeldRecord holds for it: a
            # released final is the person's). v22 (H6; V round 21 Minor 1, traps m3): only while the record's held
            # file exists: the release on an equal read is Brandon's release condition, and from then the final
            # belongs to the drive's people (a record outliving DeleteHeld by one crash point is no copy of ours)
            if not any(p.startswith("m1:held/") and w.fs[p].content.get("final") == fin and
                       (not w.fs[p].content.get("file") or w.fs[p].content["file"] in w.fs) for p in w.fs):
                w.person_done = False
                continue
            del w.fs[fin]
            if sh.reuse_id:
                w.free_ids.append(f.id)
            w.left_name(fin, f)
            w.foreign_file(fin)
            w.person_finals.add(fin)
        else:
            for o in f.origins:
                w.person_lost.add(o[:3])         # the person's edit replaced our frames: theirs to make
            f.set("edited", f.size, frozenset())
            if sh.person != "edited_keep":
                f.mtime = w.tick()               # (v23, J6, S39k: an editor that keeps the modified time, or a clock
            f.maker = ("X", "person")            # running behind, leaves it as it was)
            w.person_files[fin] = (f.uid, "edited")
        return


def run_case(shape, fixes, mode, plan, trace=False):
    if win():
        fixes = frozenset(fixes) - set(WIN_RETIRED)     # (v19, D9: retired on Windows)
    w = World(shape, fixes, mode)
    w.person_lost = set()
    cut = w.power or w.server or w.restart
    cut_done = False
    # a survivor shape starts after run A's crash (A's recorder still writes its last part and holds A's run lock),
    # and so does the claim-listing shape (its plants are earlier dead runs' files that a start lists)
    r0 = 1 if (shape.survivor or shape.plants) else 0
    r = r0
    steps_run = []
    # v15: a block copy of the state folder (clone shapes) recovers after every run of ours: plan[0] crashes run A
    # and the copy is taken then; plan[1] crashes the copy's first run. A removable drive (N12): plan[0] pulls it at
    # that step of run A, which goes on; plan[1] then crashes run A that many steps after the pull. v16 (V round 15
    # M11): a VM clone beside us (S24): the copy is taken at run A's crash and its first run goes step for step
    # with our next runs, never crashed.
    seq = shape.clone in ("clone", "copied")
    conc = shape.clone == "concurrent"
    split = shape.clone == "split"
    # v17 (V round 16 M1): the clone at its own speed (shape.speed: clone steps per our steps), and S24x's clone
    # dying for good at its plan[1]-th step (our later runs then go uncrashed); v18 (S50): a live clone split from
    # run A at plan[0], run A crashed plan[1] steps after the split
    m1_plan = plan[:1] if (seq or shape.removable or shape.die) else ([] if split else plan)
    m2_plan = plan[1:2] if (seq or shape.die) else []
    side = None                                  # the clone's run beside ours (S24)
    side_count = [0]
    cs, os_ = shape.speed
    tick = [0]
    cur = [None, 0]                              # (v18: our run now and its index, for a wait inside the clone)
    pending = []                                 # (v18: our run's outcome met inside the clone's wait)

    def clone_steps(n):
        """Advance the clone n of its steps; answers False once it ended (done or dead)."""
        nonlocal side
        for _ in range(n):
            if side is None:
                return
            if w.clone_pause:
                w.clone_pause -= 1
                if not w.clone_pause and "m2" in w.asleep:
                    w.asleep.discard("m2")       # (v19, S53s: the VM wakes; its SMB session and handles are gone)
                    if win():
                        side.c.lost = True
                continue
            out = side.advance()
            side_count[0] = side.count
            if out == "stall":
                w.clone_pause = STALL_STEPS
                w.asleep.add("m2")
                continue
            if out is not None:
                if out == "crash":
                    w.crash("m2", 0, side=True)  # (S24x: the VM stops for good; it never runs again)
                    w.dead.add("m2")
                side = None
                return

    # (v25, X11l: v18's `others` hook, a claim wait letting the other machine run inside a call, went with the claim)
    applied = [False]

    def do_split(cA):
        """v18 (S50, Z63): the VM is cloned live: its state folder and rec-work copied, a second machine running
        the same run token; with a shared random stream both draw alike. (v25: no claims in memory to copy.)"""
        nonlocal side
        w.clone_state(False)
        cx = Ctx(w, "m2", cA.run, first=cA.first)
        cx.known, cx.started = set(cA.known), set(cA.started)
        if shape.shared_rng:
            base = 900000 + 10 * w.clock
            cA.rng, cx.rng = [base], [base]
        w.last_run["m2"] = cx.run
        side = Run(w, cx, None, trace)

    while r < len(M1_RUNS):
        if r > r0:
            between_runs(w)
        c = Ctx(w, "m1", M1_RUNS[r], first=(r == 0))
        w.last_run["m1"] = c.run
        crash_at = m1_plan[r - r0] if r - r0 < len(m1_plan) else None
        cut_at = None
        if w.live and r - r0 == len(m1_plan) - 1:
            crash_at, cut_at = None, crash_at   # (v18 server-live: the last point cuts the server, our run lives)
        if shape.removable and r == 0:
            run = Run(w, c, None, trace, unplug_at=crash_at, crash_after=plan[1] if len(plan) > 1 else None)
            outcome = run.finish()
            steps_run.append(run.count if run.after is None else crash_at)
            if run.after is not None:
                steps_run.append(run.after)
        else:
            if split and r == 0:
                run = Run(w, c, None, trace, split_at=plan[0] if plan else None,
                          crash_after=plan[1] if len(plan) > 1 else None, on_split=do_split)
            else:
                run = Run(w, c, crash_at, trace, cut_at=cut_at)
            cur[0], cur[1] = run, r
            outcome = None
            while outcome is None:
                outcome = pending.pop(0) if pending else run.advance()
                if outcome is None and side is not None:
                    tick[0] += 1
                    if tick[0] % os_ == 0:
                        clone_steps(cs)
                if outcome is None and pending:
                    outcome = pending.pop(0)
            cur[0] = None
            if split and r == 0:
                steps_run.append(run.count if run.after is None else plan[0])
                if run.after is not None:
                    steps_run.append(run.after)
            elif not (seq and r > r0):           # (a block copy's second number is the copy's run)
                steps_run.append(run.count)
        if outcome == "done":
            w.drop_fds(excuse=False)             # (a run that ended closes its descriptors)
        inside = applied[0]
        applied[0] = False
        if outcome == "crash":
            if not inside:
                w.crash("m1", r)
            if shape.clone and not split and r == 0:
                w.clone_state(shape.clone == "copied")
                if conc:
                    cx = Ctx(w, "m2", M2_RUNS[0], first=False)
                    w.last_run["m2"] = cx.run
                    if shape.die == "stall":
                        side = Run(w, cx, None, trace, stall_at=m2_plan[0] if m2_plan else None)
                    else:
                        side = Run(w, cx, m2_plan[0] if m2_plan else None, trace)
            r += 1
            continue
        if outcome == "quit":
            if not inside:
                w.crash("m1", r, quit=True)
            r += 1
            continue
        if cut and not cut_done:
            w.problems.extend(stranded(w))       # P4 holds for the clean run itself, before the last cut
            cut_done = True                      # a power or server cut after the last step, then one more start
            w.crash("m1", r, final=True)         # (v18 restart: a clean restart, then one more start)
            r += 1
            continue
        break
    while side is not None:                      # the clone's run, if it outlives ours
        clone_steps(1)
    if shape.die:
        steps_run = steps_run[:1] + [side_count[0]]  # (plan[1] ranges over the clone's own steps)
    w.come_back()
    w.end_survivor()
    if seq and w.m2_eids is not None and any(p.startswith("m2:") for p in w.fs):
        # the block copy's runs, after ours (a reverted snapshot; a state folder restored from a backup)
        for k, run_tok in enumerate(M2_RUNS):
            cx = Ctx(w, "m2", run_tok, first=False, copied=(shape.clone == "copied"))
            w.last_run["m2"] = cx.run
            run = Run(w, cx, m2_plan[k] if k < len(m2_plan) else None, trace)
            outcome = run.finish()
            if k == 0:
                steps_run.append(run.count)
            if outcome == "crash":
                w.crash("m2", k)
                continue
            break
        w.come_back()
    # v16: a start a week later (no crash); v17: its PartSweep runs the PlaceRecord pass a commit wait later
    between_runs(w, week=True)
    cx = Ctx(w, "m1", "X", first=False)
    if shape.click:
        cx.clicks = {eid: shape.click for eid in w.spec}    # (v18: the person's click on what it was told)
    w.last_run["m1"] = cx.run
    Run(w, cx, None, trace).finish()
    return w, steps_run


def stranded(w):
    out = []
    for m in ("m1",):                    # (the block copy's state has not run yet; it is judged after its runs)
        for eid, e in w.latest(m).items():
            if e.get("phase") in RANK and not (e["parked"] or e["undeleted"] or e["delivered"] or e["saved_sent"]):
                out.append("P4 entry %s neither cleared nor parked (phase %s)" % (eid, e["phase"]))
    return out


V14_CHECKS = ("P8", "P10", "P11", "P12", "P13", "P14", "P15")


def check(w, weak=False):
    """The fourteen properties (P1 to P15; P9 is unused). weak: v13's seven, P1 by piece and P2 by path."""
    bad = list(w.problems)
    if weak:
        bad = [b for b in bad if not b.startswith(V14_CHECKS)]
    F = w.F
    ours_m = ("m1", "m2")
    live = {}
    lastrun = dict(w.last_run)
    for m in ours_m:
        live[m] = w.latest(m)
    finals = {}                                  # (m, eid) -> list of (answer, recovered)
    for m, eid, a, rec in w.sends:
        finals.setdefault((m, eid), []).append((a, rec))
    # what is named, by (path, uid)
    named = set()
    named_paths = set()
    for m in ours_m:
        cx = Ctx(w, m, lastrun.get(m, "?"), False)
        for eid, e in live[m].items():
            if e.get("phase") not in RANK:
                continue
            for r in all_refs(e, live_only=True) + [x for x in [e["placeholder"]] if x] + list(
                    e["work_deleted"]) + list(e["undeleted"]):
                p = rpath(cx, e, r)
                if p and ours(cx, e, r):
                    named.add((p, w.fs[p].uid))
                    named_paths.add(p)
            for r in final_refs(cx, e):
                for L in e["lineage"] + [lastrun.get(m, "?")]:
                    dn = tname(r["k"][1], L, "del")         # a del name the next job start sweeps
                    if dn in w.fs and same_ref(cx, dn, r):
                        named.add((dn, w.fs[dn].uid))
            for k in ("final_path",):
                if e[k] and w.exists(e[k]):
                    fr_ = {"k": ("F", e[k]), "id": e["final_id"], "cid": e["final_cid"]}
                    if ours(cx, e, fr_):
                        named.add((e[k], w.fs[e[k]].uid))
                    named_paths.add(e[k])
            for pl in place_records(e):
                # v16: a place record names its nonce targets (ours by name), a placed or renaming final that is
                # ours by its id or bytes, a replace's old-part and the backup it is making
                for t in pl_names(cx, pl):
                    if not w.exists(t):
                        continue
                    named_paths.add(t)
                    f = w.fs[t]
                    if split_t(t) or is_work(t) or f.id in (pl.get("tid"), (pl.get("ren") or {}).get("ftid")) or (
                            f.size == pl["len"] and f.sha == pl["sha"]) or (
                            pl.get("placed") and t == pl["placed"]["path"]):
                        named.add((t, f.uid))
            for cb in e.get("copyback", []):
                q = cx.loc(cb["name"])
                if w.exists(q):
                    named.add((q, w.fs[q].uid))
                    named_paths.add(q)
            if e["keeping"]:
                for st in e["keeping"]["steps"]:
                    if st[0] in ("Move", "Copy") and w.exists(st[2]["k"][1]):
                        named.add((st[2]["k"][1], w.fs[st[2]["k"][1]].uid))
                        named_paths.add(st[2]["k"][1])
                    if st[0] == "Drop":
                        for p in st[1] + ([st[2]] if st[2] else []):
                            if w.exists(p):
                                named.add((p, w.fs[p].uid))
                                named_paths.add(p)
            for p in e["unfinished"]:
                named_paths.add(p)
                if w.exists(p):
                    named.add((p, w.fs[p].uid))
            if e["piece_stem"] and e["piece_stem"]["hold"]:
                fin = e["piece_stem"]["stem"] + ext_of(e, e["cur"], w)
                if placeholder_ours(cx, e, fin):
                    named.add((fin, w.fs[fin].uid))
            for p in e["left"]:
                named_paths.add(p)
                if w.exists(p):
                    named.add((p, w.fs[p].uid))
            for it in e["placed"]:
                if it[0] and w.exists(it[0]):
                    named.add((it[0], it[2]))
                    named_paths.add(it[0])
            if e["answer"]:
                for it in answer_files(e["answer"], w):
                    named.add(it)
                    named_paths.add(it[0])
    for (m, eid), sends in finals.items():
        for a, _ in sends:
            for it in answer_files(a, w):
                named.add(it)
                named_paths.add(it[0])
    # v17 (X11d (5) Z30): a PlaceRecord names the nonce names in its `deleted` (ours by name) (v25: v18's claims went
    # with the claim)
    for m in ours_m:
        for rp in (p for p in list(w.fs) if p.startswith(m + ":places/")):
            for p in list(w.fs[rp].content["deleted"]):
                if p in w.fs:
                    named.add((p, w.fs[p].uid))
                    named_paths.add(p)
    # v18 (X11e (B)): a held copy and the final it holds for are named by its HeldRecord (v25: X11e (C)'s claim naming
    # went with the claim)
    held_finals = {}
    for m in ours_m:
        cx = Ctx(w, m, lastrun.get(m, "?"), False)
        for rp in (p for p in list(w.fs) if p.startswith(m + ":held/")):
            rec = w.fs[rp].content
            hp = cx.loc(rec["file"]) if rec["file"] else None
            if hp in w.fs:
                named.add((hp, w.fs[hp].uid))
                named_paths.add(hp)
            held_finals[rec["final"]] = rec["state"]
            if rec.get("was"):
                held_finals[rec["was"]] = "Told"
            if rec["final"] in w.fs:
                named.add((rec["final"], w.fs[rec["final"]].uid))
                named_paths.add(rec["final"])
    for p in w.told_finals:                      # (a final a release told the person about, at the person's name)
        if p in w.fs:
            named.add((p, w.fs[p].uid))
            named_paths.add(p)
    # v17 (B): a verified final that a Virtual or Unlisted drive itself lost later is the drive's (excused)
    for path, f in w.fs.items():
        if f.uid in w.drive_lost_uids:
            named.add((path, f.uid))
            named_paths.add(path)
    # P1 no part's frames lost (per part, by origin; v13: by piece; v18: its sound too, `a<k>`)
    for eid, pieces in w.spec.items():
        for i, p in enumerate(pieces):
            for k in [k for kk in range(p.parts) for k in (kk, "a%d" % kk)]:
                if p.kind != "frames":
                    continue
                if (eid, i, k) in w.person_lost or (eid, i, k) in w.drive_lost or (eid, i, k) in w.held_lost:
                    continue                     # v16: the person edited the placed file (S28); v17: (B)
                kk = k if isinstance(k, int) else int(k[1:])
                o = (eid, i, k, w.final_gen.get((eid, i, kk), 0))
                if weak:
                    held = any(f.content == "full" and any(x[0] == eid and x[1] == i for x in f.origins)
                               for q, f in w.fs.items() if is_rec(q) and not split_t(q))
                else:
                    held = w.holders(o) >= 2
                if held:
                    continue
                if o[:3] in w.tp_lost or any(v[:2] == (eid, i) for v in w.vanished):
                    told = any(it[1] in ("Missing", "Damaged") for (m, e2), s in finals.items() if e2 == eid
                               for a, _ in s if a[0] == "Saved" for it in a[1])
                    told = told or any(a[0] == "LeftAlone" for (m, e2), s in finals.items() if e2 == eid
                                       for a, _ in s)
                    # (v18: an entry parked for the person still holds the answer to come, its Missing journaled)
                    told = told or any(ee.get("phase") in RANK and ee["parked"] in PERSON_PARKS and any(
                        it[1] == "Missing" for it in ee["placed"]) for mm in ours_m
                        for e3, ee in live[mm].items() if e3 == eid)
                    damaged = w.holders(o) >= 1
                    if told or damaged:
                        continue
                    bad.append("P1 vanished part %s named nowhere" % (o[:3],))
                    continue
                bad.append("P1 part %s lost" % (o[:3],))
    # P2 every file we made is named (by path and identity; v13: by path); P25 (v19, D8: LIST_PLACED's case) the
    # same once every entry of ours has closed: a leftover on the destination that no record names
    closed = not any(e.get("phase") in RANK for m in ours_m if m not in w.dead for e in live[m].values())
    # v25 (X11l, S1): a copy that stopped for good mid-placement (a VM clone that died, S24x, S47x, S53c) leaves its
    # own files on the destination, the second copy's file at the next free name, maybe empty or torn, named only by
    # that copy's own journal, which never runs again (as P4 and P13 already read it): no loss, wrong delete or missed
    # placement of the recording, which the live copy placed (P1, P5, P6 judge that), so P2, P25 and P3 skip them.
    # v25 (X11l, S1, this fold's find on S49 at sample 4): in a clone shape (two copies of one journal) a copy of the
    # recording either copy left on the destination beside the placed one (torn by a server cut in the race, or at a
    # name its own journal moved on from) is the duplicate X11l allows: P1 still fails a lost part, P8 and P14 a wrong
    # delete, P4 and P5 a missed placement
    dup_ok = (lambda path, f: bool(w.shape.clone) and is_dest(path) and bool(f.origins))
    for path, f in w.fs.items():
        if not is_rec(path) or f.maker[0] not in ours_m or f.maker[0] in w.dead or dup_ok(path, f):
            continue
        if weak:
            if path not in named_paths:
                bad.append("P2 unnamed " + path)
        elif (path, f.uid) not in named:
            bad.append(("P25 a leftover no record names after its entry closed: " if closed and is_dest(path)
                        else "P2 unnamed ") + path)
    # P3 no partial final file (a damaged piece named so excepted)
    damaged_ok = set()
    for (m, eid), sends in finals.items():
        for a, _ in sends:
            if a[0] == "Saved":
                for it in a[1]:
                    if it[1] == "Damaged":
                        damaged_ok.add(it[0])
            if a[0] == "LeftAlone":
                damaged_ok |= {x[0] for x in a[1]}
            if a[0] == "Saved" and len(a) > 2:
                # a final name it may have made, left and named: v15 (V round 14 Minor 3) only an empty one
                for p in a[2]:
                    if p in w.fs and w.fs[p].size > 0 and w.fs[p].maker[0] in ours_m and not weak:
                        bad.append("P3 a file with bytes named in left: " + p)
                    damaged_ok.add(p)
            if a[0] == "Saved" and len(a) > 3:
                damaged_ok |= set(a[3])          # v16: named with the unfinished-copy words (X11c (2))
    damaged_ok |= w.drive_lost_paths             # v17 (B): the drive's own loss after `verified`
    damaged_ok |= set(held_finals) | w.told_finals   # v18 (X11e (B)): a held copy's final, told by its release
    for m in ours_m:
        for eid, e in live[m].items():
            if e.get("phase") in RANK:
                damaged_ok |= set(e["unfinished"])   # (named in the answer still to come)
                if e["parked"] == "NotConfirmed":
                    # v17: "Snapflare couldn't confirm <name> on <drive>, so it kept the recording on this PC."
                    damaged_ok |= {pl["placed"]["path"] for pl in place_records(e) if pl.get("placed")}
    for path, f in w.fs.items():
        if not is_rec(path) or split_t(path):
            continue
        if f.content in ("partial", "torn") and path not in damaged_ok and f.maker[0] not in w.dead and \
                not dup_ok(path, f):
            bad.append("P3 partial final " + path)   # (v25: a dead copy's own file, and a clone race's, as P2 above)
    # P4 cleared or parked with a reason; P13 no dead run's state file left (v17: not on a machine that stopped for
    # good, S24x's clone; its files stay named by its own journal)
    for m in ours_m:
        if m in w.dead:
            continue
        for eid, e in live[m].items():
            if e.get("phase") not in RANK:
                continue
            if not (e["parked"] or e["undeleted"] or e["delivered"] or e["saved_sent"]):
                bad.append("P4 entry %s neither cleared nor parked (phase %s)" % (eid, e["phase"]))
        for p in sorted(q for q in w.fs if q.startswith(m + ":journal/")):
            name = p.split("/")[-1]
            ct = w.fs[p].content
            if name == lastrun.get(m, "?") + ".json" or name == "Y.bad-1.json":
                continue
            if isinstance(ct, dict) and ct.get("version", 1) > 1:
                continue
            bad.append("P13 state file left: %s %s" % (m, name))
    # P5 delivered at least once; every repeat marked recovered
    for m in ours_m:
        if m in w.dead:
            continue
        had = set(w.spec) if m == "m1" else w.m2_eids
        for eid in had:
            if eid in w.discarded and m == "m1":
                continue                         # (v21: the person closed it, Discard or Save to another folder)
            e = live[m].get(eid)
            if e is not None and e.get("phase") in RANK and not (e["delivered"] or e["saved_sent"]):
                continue                         # still in hand: P4 judges it
            if not finals.get((m, eid)):
                bad.append("P5 answer for %s never delivered (%s)" % (eid, m))
            for a, r in finals.get((m, eid), [])[1:]:
                if not r:
                    bad.append("P5 repeat not marked recovered")
    # P6 the answer matches what was placed (v16: a final the person moved, deleted or edited is theirs now)
    # and a final a drive whose syncs prove nothing lost after its placement is told by the backup check instead
    # (and a CreateCopy final named with the unfinished-copy words is not a placement)
    unf_named = {p for (m, e2), s in finals.items() for a, _ in s if a[0] == "Saved" and len(a) > 3 for p in a[3]}
    pp = set(w.person_files) | w.person_finals | w.drive_lost_paths | unf_named | \
        {f for f, st in held_finals.items() if st == "Told"} | w.changed | w.told_finals | w.put_back
    # (v25, X11l: a clone race's torn or partial copy, P2 above, is not a placement either answer must name)
    pp |= {p for p, f in w.fs.items() if is_rec(p) and dup_ok(p, f) and f.content in ("partial", "torn")}
    for (m, eid), sends in finals.items():
        # (v16: with a clone, each machine's answer is judged against the files it made or adopted)
        mine = {it[0] for _, s2 in [((m, eid), sends)] for a2, _ in s2 if a2[0] == "Saved" for it in a2[1]}
        other = {p for p, f in w.fs.items() if f.maker[0] in ours_m and f.maker[0] != m and p not in mine}
        exp0 = expected(w, eid, frozenset(other))
        expx = expected(w, eid, pp | other)
        for a, _ in sends:
            exp = exp0
            if a[0] in ("LeftAlone", "Panicked"):
                continue
            if a[0] == "Saved" and pp:
                kept = [it for it in a[1] if it[0] not in pp or it[1] == "Missing"]
                exp = ("Saved", tuple(expx[1] if expx[0] == "Saved" else ()))
                if len(kept) < len(a[1]):
                    # an item the person or the drive took is told by the backup check: the piece it was is not
                    # "missing" in the answer, whatever the files show now
                    kept = [it for it in kept if it[1] != "Missing"]
                    exp = ("Saved", tuple(it for it in exp[1] if it[1] != "Missing"))
                a = [a[0], kept] + list(a[2:])
                if not a[1] and not exp[1]:
                    continue
            if not same_answer(a, exp):
                bad.append("P6 %s answer %s, placed %s" % (eid, short_ans(a), short_ans(exp)))
                break
    # P7 each piece ends as its shape says, unless crashes spent its attempts
    for eid, pieces in w.spec.items():
        exp = expected(w, eid)
        for i, p in enumerate(pieces):
            if p.kind != "frames" or any(v[:2] == (eid, i) for v in w.vanished):
                continue
            spent = sum(max([v for k, v in w.attempt_crashes.items() if k[0] == mm and k[1:3] == (eid, i)] or [0])
                        for mm in ours_m) + \
                (1 if p.fail == "once" else 0) + \
                (2 if p.fail in ("always", "m1") else 0) + (1 if p.gif_fail else 0)
            want_raw = p.fail == "always" or p.no_room
            got = [it[1] for it in (exp[1] if exp[0] == "Saved" else []) if it[0] and w.exists(it[0])
                   and any(o[0] == eid and o[1] == i for o in w.fs[it[0]].origins)]
            if not got:
                continue
            if got[0] == "RawMkv" and not want_raw and spent < 2:
                bad.append("P7 piece %s.%d kept raw with %d attempts spent" % (eid, i, spent))
            if got[0] == "Finished" and want_raw:
                bad.append("P7 piece %s.%d finished though its finish always fails" % (eid, i))
            if p.gif and not p.gif_fail and got[0] == "Finished" and spent < 2:
                its = [it for it in exp[1] if it[1] == "Finished" and any(
                    o[0] == eid and o[1] == i for o in w.fs[it[0]].origins)]
                if its and not its[0][0].endswith(".gif"):
                    bad.append("P7 GIF piece kept as MP4 with %d attempts spent" % spent)
    if weak:
        return bad
    # P8 no file another maker made touched
    for path, uid in w.foreign.items():
        f = w.fs.get(path)
        if f is None or f.uid != uid or f.content != "empty":
            bad.append("P8 another maker's file touched: " + path)
    # P10 our own press never took a dead entry's stem
    if w.press_took and w.press_took in w.press_dead:
        bad.append("P10 a press took a dead entry's stem " + w.press_took)
    # P11 no part placed twice by one copy. v25 (X11l, S1; STRIP-DECISIONS.md): with the destination claim gone, two
    # copies of one recording (a VM clone, a restored snapshot, a block copy of the state folder) that place at once
    # meet the ordinary rules, and the worst case is the second copy's file at the next free name ("name (2)"): a part
    # held by two finals of two machines' making is allowed; one machine's two finals of one part still fail
    seen = {}
    for path, f in w.fs.items():
        if not is_rec(path) or split_t(path) or QUALITY.get(f.content, 0) < 2:
            continue
        if path in w.person_files and any(o[0] in w.discarded for o in f.origins):
            continue                             # (v21: the copy the person's Save to another folder made)
        for o in f.origins:
            key = (o[:3], f.maker[0])
            if key in seen and seen[key] != path:
                # (v17, V round 16 M1, M2: no exemption; v16 excused a clone's other form and the server-cut
                # duplicate; v25: a duplicate across two copies is allowed, above)
                bad.append("P11 part %s placed twice (%s, %s)" % (key[0], seen[key], path))
            seen[key] = path
    # P12 notices: an unreadable-journal notice only for a real unreadable journal
    for n in w.notices:
        if n[1] == "unreadable":
            bad.append("P12 a false or repeated unreadable-journal notice")
    if w.shape.plants and "m1:journal/Y.bad-1.json" not in w.fs:
        bad.append("P12 the set-aside file was claimed")
    # (v18, V round 17 Minor 9: the unfinished-copy words never name a whole copy in rec-work)
    for m in ours_m:
        for eid, e in live[m].items():
            for p in (e.get("unfinished") or []) if e.get("phase") in RANK else []:
                if is_work(p) and p in w.fs and w.fs[p].content == "full":
                    bad.append("P12 a whole rec-work copy named as an unfinished copy: " + p)
    for (m, eid), sends in finals.items():
        for a, _ in sends:
            if a[0] == "Saved" and len(a) > 3:
                for p in a[3]:
                    if is_work(p) and p in w.fs and w.fs[p].content == "full":
                        bad.append("P12 a whole rec-work copy named as an unfinished copy: " + p)
    # P17 (v16) no entry parked for ever on a sync its volume cannot do, its destination present at the end
    for m in ours_m:
        if m in w.dead:
            continue                             # (v18, V round 17 M9's note: P4's exclusion of a machine gone for good)
        for eid, e in live[m].items():
            if e.get("phase") in RANK and e["parked"] == "SyncFailed" and w.hidden is None:
                bad.append("P17 entry %s parked for ever on a refused sync" % eid)
    # P19 (v16) the person's files untouched
    for path, (uid, content) in w.person_files.items():
        f = w.fs.get(path)
        if f is None or f.uid != uid or f.content != content:
            bad.append("P19 a file the person moved or edited was touched: " + path)
    # (P22, v18's "no entry left parked Claimed", is retired with the claim, v25)
    # P24 (v19, D8: liveness, RP_FIX's case) no entry of ours stuck at the end on a machine-side park whose cause is
    # gone (the destination present, every busy holder and durable handle let go, the survivor ended): after the
    # start a week later only a park for the person, or none, is left; a protocol dead end is P24 too
    for eid, e in live["m1"].items():
        if e.get("phase") in RANK and e["parked"] in ("FolderMissing", "PlacementBusy", "WriterLive") and \
                w.hidden is None and not w.durable:
            bad.append("P24 entry %s stuck at the end, parked %s" % (eid, e["parked"]))
    for p in w.problems:
        if p.startswith("protocol dead end"):
            bad.append("P24 " + p)
            break
    # P29 (v21, F3; round 20 V Minor 2: the outcome, not the adversary's flag) a needless next name: a final name the
    # delete-pending transient answered at is free at the end while this recording sits at another name of its series
    for n in sorted(w.settle_names):
        if n in w.fs or not is_dest(n) or split_t(n):
            continue
        base, ext = n.split(".")[0].rstrip("0123456789"), n[n.index("."):]
        for p, f in w.fs.items():
            if p != n and is_dest(p) and not split_t(p) and p.endswith(ext) and f.maker[0] in ours_m and \
                    p.split(".")[0].rstrip("0123456789") == base and QUALITY.get(f.content, 0) >= 1:
                bad.append("P29 a needless next name: %s free at the end, the recording at %s" % (n, p))
                break
    # (P31, v21's "no claim of ours left on the destination", and P26 and P28, the beat's checks, are retired with the
    # claim, v25)
    return bad


def answer_files(a, w=None):
    out = []
    if a[0] == "Saved":
        for it in a[1]:
            if it[0] and it[2] is not None:
                out.append((it[0], it[2]))
        if len(a) > 2 and w is not None:
            out += [(p, w.fs[p].uid) for p in a[2] if p in w.fs]
        if len(a) > 3 and w is not None:
            out += [(p, w.fs[p].uid) for p in a[3] if p in w.fs]
    if a[0] == "LeftAlone":
        out += [tuple(x) for x in a[1]]
    return out


def short_ans(a):
    if a[0] != "Saved":
        return a[0]
    return "Saved(%s)" % ", ".join("%s:%s" % (it[0], it[1]) for it in a[1])


def expected(w, eid, exclude=frozenset()):
    items = []
    for i, p in enumerate(w.spec[eid]):
        files = sorted(path for path, f in w.fs.items() if is_rec(path) and not split_t(path) and path not in exclude
                       and f.content in ("full", "short", "torn", "partial")
                       and any(o[0] == eid and o[1] == i for o in f.origins))
        for path in files:
            f = w.fs[path]
            if f.content in ("torn", "partial"):
                items.append((path, "Damaged"))
            elif path.endswith(".mkv"):
                items.append((path, "RawMkv"))
            else:
                items.append((path, "Finished"))
        back = {f.uid for f in w.fs.values()}
        units = [v for v in w.vanished if v[:2] == (eid, i) and v[3] not in back]   # a cut can undo a delete
        if units:
            if units[0][2] is None or not files:
                # (a piece with nothing left is one Missing item; v17: also when its parts went one by one with the
                # run's held descriptors, S37)
                if not files:
                    items.append((None, "Missing"))
            else:
                items += [(None, "Missing") for _ in units]
    if items:
        return ("Saved", tuple(items))
    if any(p.kind == "short" for p in w.spec[eid]):
        return ("TooShort",)
    return ("NoFrames",)


def same_answer(a, exp):
    if a[0] != exp[0]:
        return False
    if a[0] != "Saved":
        return True
    got = sorted((it[0], it[1]) for it in a[1] if it[1] != "Missing")
    want = sorted((it[0], it[1]) for it in exp[1] if it[1] != "Missing")
    return got == want and sum(1 for it in a[1] if it[1] == "Missing") == sum(1 for it in exp[1]
                                                                             if it[1] == "Missing")


# ---------------------------------------------------------------------------------------------------------------
# The out-of-scope list (AUX): three small step machines, each with its own steps, crashes and check.
#   sleep:   the session's stop point (suspended_at) copied from the rec-work sleep file into the journal before
#            recovery deletes the rec-work files (4.9)
#   rescue:  M's build's gif-work MP4 taken over as a Rescue entry: claimed, scanned, journaled, then placed by M's
#            final step (v15, V round 14 Minor 6: copied to a tokened name, synced, renamed with no replace)
#   orphans: the rec-work orphan pass: scan, stderr, stats and mic-list files of dead runs claimed, then deleted
# v15 (V round 14 Minor 6): each is also run with power cuts (unsynced data torn, every rename, create and delete
# not covered by a later journal write's or its own folder sync undone, a cut after the last run and one more run);
# names in M's grammar: gif-work/<A>.<ms>.mp4, claimed gif-work/<B>~<A>.<ms>.mp4 (MV round 14 M7)
# ---------------------------------------------------------------------------------------------------------------

AUX_STEPS = {
    "sleep": ["ReadSleepFile", "RecordSuspendedAt", "ClaimRecWork", "DeleteRecWork"],
    "rescue": ["ClaimGifWork", "ScanRescue", "RecordRescue", "RescueDeleteOld", "RescueCreate", "RescueCopy",
               "RescueSync", "RescuePlace", "RecordRescueDone", "DeleteGifWork"],
    "orphans": ["JudgeOwner", "ClaimRecWork", "DeleteRecWork"],
}


AUX_FIXES = {
    "SLEEP_FIRST": "4.9: a nonzero stop point copied into the journal before recovery deletes the rec-work files",
    "RESCUE_ENTRY_FIRST": "4.5: the Rescue entry names the claimed gif-work file before its move",
    "ORPHAN_JUDGE": "X11a (4): the orphan pass claims only a Dead run's file, and a Live run's is left",
    "RESCUE_STAGED": "v15 (V round 14 Minor 6; v16: X11c (2)'s place_staged): Rescue copies to a nonce target, syncs "
                     "it and its folder, then renames onto the final name with no replace; an attempt that finds its "
                     "target unsynced names a fresh one and deletes the old by name (v14: create_new of the final)",
}


def aux_cut(st, power):
    """A power cut in an AUX machine: every pending name operation undone, in reverse order."""
    if power:
        for undo in reversed(st["pend"]):
            undo()
    st["pend"] = []


def aux_runs(st, run, plan, power, runs):
    """Run A's successors, each crashed at its plan point (power: a cut), then (power) one more cut and run."""
    cut_done = False
    r = 0
    while r < len(runs):
        crashed = run(runs[r], plan[r] if r < len(plan) else None)
        if crashed:
            aux_cut(st, power)
            r += 1
            continue
        if power and not cut_done:
            cut_done = True
            aux_cut(st, power)
            r += 1
            continue
        return True
    return False


def aux_sleep(plan, fx=frozenset(AUX_FIXES), power=False):
    st = dict(rec={"A.sleep": 7, "A.scan": 0}, journal=dict(suspended_at=None, files=["A.sleep", "A.scan"]),
              claimed={}, pend=[])
    used = set()

    def run(run, crash_at):
        n = 0

        def step(name):
            nonlocal n
            used.add(name)
            hit = n == crash_at
            n += 1
            return hit
        j = st["journal"]
        for f in list(j["files"]):
            src = f if f in st["rec"] else st["claimed"].get(f)
            if src is None or src not in st["rec"]:
                continue                         # already deleted
            sleep = f.endswith(".sleep") and j["suspended_at"] is None
            value = None
            if sleep:
                if step("ReadSleepFile"):
                    return True
                value = st["rec"][src]
                if "SLEEP_FIRST" in fx:
                    if step("RecordSuspendedAt"):
                        return True
                    j["suspended_at"] = value
                    st["pend"] = []              # the journal write's folder sync covers earlier renames
            if step("ClaimRecWork"):
                return True
            new = run + "~" + f.split("~")[-1]
            st["rec"][new] = st["rec"].pop(src)
            st["claimed"][f] = new
            st["pend"].append(lambda new=new, src=src: st["rec"].__setitem__(src, st["rec"].pop(new))
                              if new in st["rec"] and src not in st["rec"] else None)
            if step("DeleteRecWork"):
                return True
            v = st["rec"].pop(new)
            st["pend"].append(lambda new=new, v=v: st["rec"].__setitem__(new, v) if new not in st["rec"] else None)
            if sleep and "SLEEP_FIRST" not in fx:   # the copy after the delete: a crash between loses it
                if step("RecordSuspendedAt"):
                    return True
                j["suspended_at"] = value
                st["pend"] = []
        return False
    aux_runs(st, run, plan, power, "BCDE")
    bad = []
    if st["journal"]["suspended_at"] != 7:
        bad.append("sleep: the stop point lost")
    if st["rec"]:
        bad.append("sleep: a rec-work file left")
    return bad, used


def aux_rescue(plan, fx=frozenset(AUX_FIXES), power=False):
    """M's build's gif-work MP4 (`gif-work/A.100.mp4`, M's grammar) of a dead run A, rescued by a later run: claimed
    (`gif-work/<run>~A.100.mp4`), scanned, journaled, then placed on the destination by M's final step: copied to a
    tokened name `S9.mp4.<run>.fin`, synced with its folder, renamed onto `S9.mp4` with no replace, journaled done,
    and the gif-work file deleted. The destination may be another volume, so nothing is moved across it."""
    st = dict(gif={"A.100.mp4": "full"}, dest={}, synced=set(), entry=None, pend=[])
    used = set()
    staged = "RESCUE_STAGED" in fx

    def jwrite():
        st["pend"] = [u for u in st["pend"] if u[0] == "dest"]   # a journal write syncs the state folder

    def run(run, crash_at):
        n = 0

        def step(name):
            nonlocal n
            used.add(name)
            hit = n == crash_at
            n += 1
            return hit
        if st["entry"] is None:
            names = [p for p in st["gif"] if p.split(".")[0].split("~")[0] != run]
            for p in names:
                if step("ClaimGifWork"):
                    return True
                new = "%s~A.100.mp4" % run
                st["gif"][new] = st["gif"].pop(p)
                st["pend"].append(("state", lambda new=new, p=p: st["gif"].__setitem__(p, st["gif"].pop(new))
                                   if new in st["gif"] and p not in st["gif"] else None))
                if step("ScanRescue"):
                    return True
                tmp = ("S9.mp4.%s-n0.place" % run) if staged else "S9.mp4"
                if "RESCUE_ENTRY_FIRST" not in fx:   # the copy before the entry: a crash between leaves it unnamed
                    if step("RescueCreate"):
                        return True
                    st["dest"][tmp] = "partial"
                if step("RecordRescue"):
                    return True
                st["entry"] = dict(src=new, tmp=tmp, to="S9.mp4", done=False)
                jwrite()
        e = st["entry"]
        if e and not e["done"]:
            src = e["src"] if e["src"] in st["gif"] else None
            placed = e["to"] in st["dest"] and st["dest"][e["to"]] == "full" and (not staged or e["tmp"] not in st["dest"])
            if not placed:
                if src is None:
                    return False                 # (never: the source is deleted only after RecordRescueDone)
                if staged and e["tmp"] in st["dest"] and (st["dest"][e["tmp"]] != "full"
                                                          or e["tmp"] not in st["synced"]):
                    # v16 (X11c (2)): a fresh nonce target per attempt, the older one deleted by name
                    if step("RecordRescue"):
                        return True
                    e["old"] = e.get("old", []) + [e["tmp"]]
                    e["n"] = e.get("n", 0) + 1
                    e["tmp"] = "S9.mp4.%s-n%d.place" % (run, e["n"])
                    jwrite()
                for o in [o for o in e.get("old", []) if o in st["dest"]]:
                    if step("RescueDeleteOld"):
                        return True
                    st["dest"].pop(o)
                if e["tmp"] not in st["dest"]:
                    if step("RescueCreate"):
                        return True
                    st["dest"][e["tmp"]] = "empty"
                    st["pend"].append(("dest", lambda t=e["tmp"]: st["dest"].pop(t, None)))
                if st["dest"][e["tmp"]] != "full" or e["tmp"] not in st["synced"]:
                    if step("RescueCopy"):
                        return True
                    st["dest"][e["tmp"]] = "full"    # written from offset 0 through the kept handle
                    st["synced"].discard(e["tmp"])
                    if step("RescueSync"):
                        return True
                    st["synced"].add(e["tmp"])
                    st["pend"] = [u for u in st["pend"] if u[0] != "dest"]   # the file and its folder synced
                if staged:
                    if step("RescuePlace"):
                        return True
                    st["dest"][e["to"]] = st["dest"].pop(e["tmp"])
                    st["synced"].add(e["to"])
                    st["pend"].append(("dest", lambda e=e: st["dest"].__setitem__(e["tmp"], st["dest"].pop(e["to"]))
                                       if e["to"] in st["dest"] and e["tmp"] not in st["dest"] else None))
                    if step("RescueSync"):
                        return True
                    st["pend"] = [u for u in st["pend"] if u[0] != "dest"]
            if step("RecordRescueDone"):
                return True
            e["done"] = True
            jwrite()
        if e and e["done"]:
            for p in [q for q in st["gif"] if q.endswith("~A.100.mp4")]:
                if step("DeleteGifWork"):
                    return True
                v = st["gif"].pop(p)
                st["pend"].append(("state", lambda p=p, v=v: st["gif"].__setitem__(p, v) if p not in st["gif"]
                                   else None))
        return False

    bad = []

    def stop(pw):
        """A crash (pw: a power cut, which tears unsynced data and undoes pending name operations)."""
        if pw:
            for p in list(st["dest"]):
                if p not in st["synced"] and st["dest"][p] == "full":
                    st["dest"][p] = "torn"
            for u in reversed(st["pend"]):
                u[1]()
        st["pend"] = []
        msg = "rescue: a partial file at the final name after a crash"     # what the person sees
        if st["dest"].get("S9.mp4") in ("partial", "torn", "empty") and msg not in bad:
            bad.append(msg)

    def runs():
        cut_done = False
        r = 0
        rs = "BCDE"
        while r < len(rs):
            if run(rs[r], plan[r] if r < len(plan) else None):
                stop(power)
                r += 1
                continue
            if power and not cut_done:
                cut_done = True
                stop(power)
                r += 1
                continue
            return True
        return False
    clean = runs()
    whole = [p for p, v in list(st["gif"].items()) + list(st["dest"].items()) if v == "full"]
    if not whole:
        bad.append("rescue: the MP4 lost")
    if st["dest"].get("S9.mp4") == "full" and any(v == "full" for p, v in st["dest"].items() if p != "S9.mp4"):
        bad.append("rescue: the MP4 duplicated")
    named = ({st["entry"]["tmp"], st["entry"]["to"]} | set(st["entry"].get("old", []))) if st["entry"] else set()
    if any(p not in named for p in st["dest"]):
        bad.append("rescue: a destination file no entry names")
    if clean and not (st["entry"] and st["entry"]["done"] and st["dest"].get("S9.mp4") == "full"
                      and not [p for p in st["gif"]]):
        bad.append("rescue: a clean run ended without the MP4 placed and its gif-work file gone")
    return bad, used


def aux_orphans(plan, fx=frozenset(AUX_FIXES), power=False):
    st = dict(files={"A.e1-scan-1.txt": "A", "A.mics-list-1.json": "A", "L.e2-scan-1.txt": "L"}, pend=[])
    used = set()

    def run(run, crash_at):
        n = 0
        for p in sorted(st["files"]):
            owner = p.split(".")[0].split("~")[0]
            if owner == run:
                continue
            used.add("JudgeOwner")
            if n == crash_at:
                return True
            n += 1
            if owner == "L" and "ORPHAN_JUDGE" in fx:    # a Live run's file (its run lock held): left
                continue
            used.add("ClaimRecWork")
            if n == crash_at:
                return True
            n += 1
            origin = p.split(".")[0].split("~")[-1]
            new = run + "~" + origin + "." + p.split(".", 1)[1]
            st["files"][new] = st["files"].pop(p)
            st["pend"].append(lambda new=new, p=p: st["files"].__setitem__(p, st["files"].pop(new))
                              if new in st["files"] and p not in st["files"] else None)
            used.add("DeleteRecWork")
            if n == crash_at:
                return True
            n += 1
            v = st["files"].pop(new)
            st["pend"].append(lambda new=new, v=v: st["files"].__setitem__(new, v) if new not in st["files"]
                              else None)
        return False
    aux_runs(st, run, plan, power, "BCDE")
    bad = []
    if set(st["files"]) != {"L.e2-scan-1.txt"}:
        bad.append("orphans: %s" % sorted(st["files"]))
    return bad, used


def aux_all(verbose=True, fx=frozenset(AUX_FIXES), label="as written"):
    """Each AUX machine crashed before every step of up to three runs (every single, double and, for the rescue,
    triple crash plan), as process crashes and (v15) as power cuts."""
    bad_total = 0
    lines = []
    for name, fn in (("sleep", aux_sleep), ("rescue", aux_rescue), ("orphans", aux_orphans)):
        runs = bad = 0
        used = set()
        for power in (False, True):
            for i in [None] + list(range(12)):
                for j in [None] + list(range(12)):
                    for k in ([None, 0, 1, 2] if name == "rescue" else [None]):
                        plan = [i, j, k] if i is not None and j is not None else ([i, j] if i is not None else [i])
                        b, u = fn(plan, fx, power)
                        used |= u
                        runs += 1
                        if b:
                            bad += 1
        unused = [s for s in AUX_STEPS[name] if s not in used]
        lines.append("AUX %-8s %-26s %5d runs, %d with a violation%s" % (name, label, runs, bad,
                     ("; never reached: " + ", ".join(unused)) if unused else ""))
        bad_total += bad + (1 if unused and label == "as written" else 0)
    if verbose:
        for ln in lines:
            print(ln)
    return bad_total


# ---------------------------------------------------------------------------------------------------------------
# The sweep
# ---------------------------------------------------------------------------------------------------------------

def trace_digest(trace):
    return hashlib.sha256("\n".join(trace).encode()).hexdigest()[:16]


def sweep_shape(args):
    si, mode, fixes, weak, want_fixture = args[:5]
    osname, stride = (args[5], args[6]) if len(args) > 5 else ("all", 1)
    set_os(osname)                       # (v19: a worker process starts with the default profile)
    shape = SHAPES[si]
    res = dict(single=0, double=0, single_bad=0, double_bad=0, first=None, used=set(), steps=0, repeats=0,
               fixture=[])

    def one(plan):
        w, steps = run_case(shape, fixes, mode, plan, trace=want_fixture)
        b = check(w, weak)
        if len([s for s in w.sends if s[2][0] != "Panicked"]) > len({(s[0], s[1]) for s in w.sends}):
            res["repeats"] += 1
        if b and res["first"] is None:
            res["first"] = (plan, b[:2])
        res["used"] |= w.used
        if want_fixture:
            res["fixture"].append("%s|%s|%s|%d|%s" % (shape.name, mode, ",".join(str(x) for x in plan),
                                                     len(w.trace), trace_digest(w.trace)))
        return w, steps, b
    w0, steps0, b0 = one([None])
    n0 = steps0[0]
    res["steps"] = n0
    res["single"] += 1
    res["single_bad"] += 1 if b0 else 0
    for i in range(0, n0, stride):       # (v19, D8: --sample K takes every K-th point, the CI sample)
        w1, steps1, b1 = one([i])
        res["single"] += 1
        res["single_bad"] += 1 if b1 else 0
        _, stepsb, _ = one([i, None])
        n1 = stepsb[1] if len(stepsb) > 1 else 0
        res["double"] += 1
        for j in range(0, n1, stride):
            w2, _, b2 = one([i, j])
            res["double"] += 1
            res["double_bad"] += 1 if b2 else 0
    return si, mode, res


SHAPE_FILTER = None                 # --shapes 3,7: a diagnostic run over those shapes only


SAMPLE = 1                          # v19 (D8): --sample K, every K-th crash point (CI's fixed sample per mode)
DIGESTS = None                      # v19 (D8): --digests FILE, one SHA-256 per (shape, mode) over its fixture lines


def run_config(pool, fixes, label, weak=False, verbose=True, fixture=None, idx=None):
    if idx is None:
        idx = SHAPE_FILTER if SHAPE_FILTER is not None else range(len(SHAPES))
    act = set(active_shapes())
    idx = [si for si in idx if si in act]       # (v19: the OS profile's shapes)
    want = fixture is not None or DIGESTS is not None
    tasks = [(si, mode, frozenset(fixes), weak, want, OS, SAMPLE) for si in idx for mode in modes_of(SHAPES[si])]
    tasks.sort(key=lambda t: -len(SHAPES[t[0]].pieces) - 2 * bool(SHAPES[t[0]].pieces2))   # big ones first
    results = {}
    it = pool.imap_unordered(sweep_shape, tasks) if pool else map(sweep_shape, tasks)
    for si, mode, r in it:
        results[(si, mode)] = r
    total_bad = total_runs = total_rep = 0
    used = set()
    lines = []
    per_mode = {mode: [0, 0] for mode in MODES}
    for si, shape in enumerate(SHAPES):
        if (si, "crash") not in results:
            continue
        rc, rp = results[(si, "crash")], results[(si, "power")]
        subs = [results[(si, m)] for m in POWER_KEEP if m != "power"]
        ords = [results[(si, m)] for m in ORDER_KEEP]
        srv = results.get((si, "server"))
        srv2 = results.get((si, "server-inode"))
        srv3 = results.get((si, LIVE_MODE))
        rst = results.get((si, RESTART_MODE))
        for m in modes_of(shape):
            r = results[(si, m)]
            used |= r["used"]
            total_bad += r["single_bad"] + r["double_bad"]
            total_runs += r["single"] + r["double"]
            total_rep += r["repeats"]
            per_mode[m][0] += r["single_bad"] + r["double_bad"]
            per_mode[m][1] += r["single"] + r["double"]
        sb = sum(r["single_bad"] + r["double_bad"] for r in subs)
        sn = sum(r["single"] + r["double"] for r in subs)
        ob = sum(r["single_bad"] + r["double_bad"] for r in ords)
        on = sum(r["single"] + r["double"] for r in ords)
        line = "%-52s %3d steps  crash %4d/%-5d power %5d/%-6d subsets %6d/%-7d order %5d/%-6d" % (
            shape.name, rc["steps"], rc["single_bad"] + rc["double_bad"], rc["single"] + rc["double"],
            rp["single_bad"] + rp["double_bad"], rp["single"] + rp["double"], sb, sn, ob, on)
        if srv:
            line += " server %4d/%-5d" % (srv["single_bad"] + srv["double_bad"], srv["single"] + srv["double"])
        if srv2:
            line += " inode %4d/%-5d" % (srv2["single_bad"] + srv2["double_bad"], srv2["single"] + srv2["double"])
        if srv3:
            line += " live %4d/%-5d" % (srv3["single_bad"] + srv3["double_bad"], srv3["single"] + srv3["double"])
        if rst:
            line += " restart %4d/%-5d" % (rst["single_bad"] + rst["double_bad"], rst["single"] + rst["double"])
        first = rc["first"] or rp["first"] or next((r["first"] for r in subs + ords + [x for x in (srv, srv2, srv3, rst)
                                                                                       if x] if r["first"]), None)
        if first and verbose:
            fm = next((m for m in modes_of(shape) if results[(si, m)]["first"] is first), "?")
            first = (("%s %s" % (fm, first[0])), first[1])
        if first and verbose:
            line += "  first: %s: %s" % (first[0], "; ".join(first[1]))
        lines.append(line)
    if verbose:
        lines.append("by mode: " + ", ".join("%s %d/%d" % (m, b, n) for m, (b, n) in per_mode.items()))
    if verbose:
        for ln in lines:
            print(ln)
    print("%s: %d runs, %d with a violation, %d resending the answer marked recovered" % (
        label, total_runs, total_bad, total_rep))
    if fixture:
        with open(fixture, "w", encoding="utf-8", newline="\n") as fh:
            fh.write("# V-crash-model.py trace fixture: shape|mode|plan|steps|sha256-16 of the step names\n")
            for si in range(len(SHAPES)):
                for mode in modes_of(SHAPES[si]):
                    if (si, mode) in results:
                        for ln in results[(si, mode)]["fixture"]:
                            fh.write(ln + "\n")
    if DIGESTS:
        # v19 (D8, V round 18 Major 3): the committed form, one line per (shape, mode): its run count and the SHA-256
        # of that pair's fixture lines in order, joined by "\n" (the Rust test hashes its own lines per pair)
        with open(DIGESTS, "w", encoding="utf-8", newline="\n") as fh:
            fh.write("# V-crash-model.py digests v19: os %s, sample %d: shape|mode|runs|sha256 of the pair's fixture "
                     "lines\n" % (OS, SAMPLE))
            for si in range(len(SHAPES)):
                for mode in modes_of(SHAPES[si]):
                    if (si, mode) in results:
                        ls = results[(si, mode)]["fixture"]
                        fh.write("%s|%s|%d|%s\n" % (SHAPES[si].name, mode, len(ls),
                                                    hashlib.sha256("\n".join(ls).encode()).hexdigest()))
    return total_bad, used, results


def observed_orders():
    """v21 (F8; round 20 interface Major 4, V Minor 3, traps m7; CONTRACT.md rule 10): every distinct clean sequence
    of one placement of this machine, every PlaceStep it ran from RecordNamed (v25; RecordClaiming before the strip)
    to RepeatDeletes (a repeated step
    once), its form the capability journaled at RecordRenaming (`Rename`, `CreateCopy`, or `RenameThenCopy` for W70's
    switch; a placement that journaled none, an adopt, takes the shape's): `Form: Step, ...`, one line each. Then
    `Shape: Record: field, ...` per record the clean runs wrote: the contract fields whose CONTRACT_SHAPES key the
    model's writers wrote, and the fields mapped to (None, a reason). (v20 printed RecordNamed to RecordPlaced only,
    the most frequent sequence per form.) v22 (H8; MV round 21 Minors 1, 2): each held shape's restart-mode clean run
    is traced too (a later boot's release, M's HeldRelease job, as the placement's own `[<kind>, release]` line); each
    sequence carries its destination kind (`Form [Kind]: ...`); MUST_PRECEDE is checked on every Network, Virtual and
    Unlisted sequence (a `MustPrecede:` line per failure, none when all hold); and `Use:` lines print the tagged
    comparison call sites (IDENTITY_CALLS), `Use none:` the IDENTITY_USES fields this model never compares."""
    global ORDERS_ON
    ORDERS_ON = True
    seqs, written, uses = set(), {}, set()
    try:
        for si in active_shapes():
            shape = SHAPES[si]
            kind = shape.dkind if shape.staged else "Local"
            for mode in ("crash",) + ((RESTART_MODE,) if shape.held_kind else ()):
                w, _ = run_case(shape, frozenset(FIXES), mode, [None])
                for rk_, keys in w.written.items():
                    written.setdefault(rk_, set()).update(keys)
                uses |= w.uses
                order, steps, caps = [], {}, {}
                for key, item in w.olog:
                    if key is None or (isinstance(key, tuple) and key[:1] in (("release",), ("person",)) and
                                       key[1] is None):
                        continue
                    if key not in steps:
                        order.append(key)
                        steps[key], caps[key] = [], []
                    if item.startswith("cap:"):
                        if not caps[key] or caps[key][-1] != item[4:]:
                            caps[key].append(item[4:])
                    elif not steps[key] or steps[key][-1] != item:
                        steps[key].append(item)
                for key in order:
                    # (v23, J4: a later start's release is `[<kind>, release]`, the person's Delete copy `[<kind>,
                    # person]`; each is its placement's own line, walked alone)
                    tag = key[0] if isinstance(key, tuple) and key[:1] in (("release",), ("person",)) else None
                    cs = (caps.get(key[1]) if tag else caps[key]) or [shape.cap]
                    if cs[0] == "Rename" and "CreateCopy" in cs:
                        form = "RenameThenCopy"
                    else:
                        form = cs[0]
                    if steps[key]:
                        seqs.add("%s [%s]: %s" % (form, kind + (", " + tag if tag else ""), ", ".join(steps[key])))
    finally:
        ORDERS_ON = False
    out = sorted(seqs)
    out += must_precede_check(out)
    for kind, fields in CONTRACT_SHAPES.items():
        have = written.get(kind, set())
        got = [f for f, spec in fields.items() if isinstance(spec, tuple) or spec in have]
        out.append("Shape: %s: %s" % (kind, ", ".join(got)))
    # v22 (H8): every tagged comparison call site, one `Use: predicate: Record.field` line per predicate; an
    # IDENTITY_USES field with no call site in this model is a `Use none:` line with its reason; the sites the traced
    # clean runs reached are `Use reached:` lines (the check reads only `Use:` lines). v23 (J5; MV round 22 Minor 2):
    # the `Use:` lines are the ident_cmp(w, USE_x, ...) call sites themselves (use_sites), so a call replaced by a bare
    # predicate drops its line; a declared tag no call site uses is a `Use declared:` line (a gap to remove)
    sites = use_sites()
    for pred in sorted(sites):
        out.append("Use: %s: %s" % (pred, ", ".join(sorted(sites[pred]))))
    for pred in sorted(IDENTITY_USES):
        for f in IDENTITY_USES[pred]:
            if f not in sites.get(pred, set()):
                # (v23: a field with no call site and no reason prints no reason, so the check fails it; v22 printed
                # "NO REASON (a gap)", which the check's reason rule read as a reason)
                why = IDENTITY_UNCALLED.get(f)
                out.append("Use none: %s: %s: %s" % (pred, f, why) if why else "Use none: %s: %s" % (pred, f))
    for pred in sorted(IDENTITY_CALLS):
        for f in sorted(IDENTITY_CALLS[pred]):
            if f not in sites.get(pred, set()):
                out.append("Use declared: %s: %s (no ident_cmp call site)" % (pred, f))
    for pred, field, site in sorted(uses):
        out.append("Use reached: %s: %s (%s)" % (pred, field, site))
    return out


# v22 (H8, MV round 21 Minor 1): each delete step of our own names and the step that must run before it in every traced
# sequence on these destination kinds (the name listed in a PlaceRecord first). The model checks the stricter form,
# right before; a delete after the sequence's first RecordPlaced (a post-place leftover: DeleteOld, a switch's
# DeleteTarget) is CONTRACT's exception (MV round 21 Minor 5: deleted, then listed by the WritePlaceRecord after it).
# v23 (J4; traps round 22 m2, MV round 22 Minor 1): MUST_PRECEDE means the step right before; DeleteHeld needs
# ReleaseReadBack right before it on a release line of every kind (Local included); the leftover exception counts from
# the latest RecordPlaced with no RecordNamed after it; a person's Delete copy line (`[<kind>, person]`) is exempt; a
# release line starts at ReleaseReadBack; a placement line holds no release step; and `--orders` exits 1 on any
# `MustPrecede:` line (a self-check that only prints is one nobody reads). v24 (K4; MV round 23 Minor 2): v23's "or is
# DropHeldRecord alone" is dropped (the drop J9 withdrew; the traced output never had one); the contract check holds a
# person line to PERSON_STEPS (MV round 23 Minor 1).
MUST_PRECEDE = {"DeleteTarget": ["WritePlaceRecord"], "DeleteHeld": ["ReleaseReadBack"]}   # (v25: DeleteClaim's row
#                                                                                           went with the claim)
MUST_PRECEDE_ON = ["Network", "Virtual", "Unlisted"]
RELEASE_ROWS = ("DeleteHeld",)                      # the MUST_PRECEDE rows a release line is held to, on every kind
RELEASE_STEPS = ("ReleaseReadBack", "DeleteHeld", "DropHeldRecord", "MarkTold")


def must_precede_check(lines):
    """v22 (H8): `MustPrecede:` lines for each traced sequence that runs a listed delete not right after its step.
    v23 (J4): the release and person lines by their own rules (above)."""
    out = []
    for ln in lines:
        head, _, body = ln.partition(": ")
        label = [x.strip() for x in head[head.index("[") + 1:head.index("]")].split(",")] if "[" in head else [""]
        kind, tag = label[0], (label[1] if len(label) > 1 else None)
        seq = body.split(", ")
        if tag == "person":
            continue
        if tag == "release":
            if seq[0] != "ReleaseReadBack":          # (v24, K4: no "DropHeldRecord alone" allowance)
                out.append("MustPrecede: %s starts at %s, not ReleaseReadBack" % (head, seq[0]))
            rows = RELEASE_ROWS
        else:
            held = [s for s in seq if s in RELEASE_STEPS]
            if held:
                out.append("MustPrecede: %s is a placement line holding the release step %s" % (head, held[0]))
            if kind not in MUST_PRECEDE_ON:
                continue
            rows = tuple(s for s in MUST_PRECEDE if s not in RELEASE_ROWS)
        placed = len(seq)
        for i in range(len(seq) - 1, -1, -1):
            if seq[i] == "RecordNamed":
                break
            if seq[i] == "RecordPlaced":
                placed = i
                break
        for i, s in enumerate(seq):
            if s in rows and not (i > placed and s == "DeleteTarget") and \
                    (i == 0 or seq[i - 1] not in MUST_PRECEDE[s]):
                out.append("MustPrecede: %s runs %s after %s, not right after %s" % (
                    head, s, seq[i - 1] if i else "<start>", " or ".join(MUST_PRECEDE[s])))
    return out


def use_sites():
    """v23 (J5; MV round 22 Minor 2): {predicate: {Record.field}} from this model's ident_cmp(w, USE_x, ...) call
    sites, read from its own source by AST (the tag names in each call's second argument, resolved to their
    ident_use declarations). When the source came through standard input (the contract check's plants run so), there
    is no file to parse, and the compiled functions are read instead: each tag name loaded after an ident_cmp load and
    before that call's first CALL."""
    import ast
    names = set()
    path = globals().get("__file__")
    if path and os.path.isfile(path):
        with open(path, encoding="utf-8") as fh:
            tree = ast.parse(fh.read())
        for node in ast.walk(tree):
            if isinstance(node, ast.Call) and isinstance(node.func, ast.Name) and node.func.id == "ident_cmp" and \
                    len(node.args) > 1:
                names |= {n.id for n in ast.walk(node.args[1]) if isinstance(n, ast.Name) and n.id.startswith("USE_")}
    else:
        import dis
        import types

        def codes(co):
            yield co
            for k in co.co_consts:
                if isinstance(k, types.CodeType):
                    yield from codes(k)
        for obj in list(globals().values()):
            if not isinstance(obj, types.FunctionType) or obj.__module__ != __name__:
                continue
            for co in codes(obj.__code__):
                ins = list(dis.get_instructions(co))
                for i, x in enumerate(ins):
                    if x.opname in ("LOAD_GLOBAL", "LOAD_NAME") and x.argval == "ident_cmp":
                        for y in ins[i + 1:]:
                            if y.opname.startswith("CALL"):
                                break
                            if y.opname in ("LOAD_GLOBAL", "LOAD_NAME") and str(y.argval).startswith("USE_"):
                                names.add(y.argval)
    out = {}
    for n in names:
        tag = globals().get(n)
        if isinstance(tag, tuple) and len(tag) == 3:
            out.setdefault(tag[0], set()).add(tag[1])
    return out


def main(argv):
    all_fixes = set(FIXES)
    weak = "--v13-checks" in argv
    if "--help" in argv or "-h" in argv:
        print(__doc__)                   # (V round 15 Minor 7: v15 ran the whole model on --help)
        return 0
    unknown = [a for a in argv if a.startswith("-") and a not in (
        "--without", "--sweep", "--removals", "--no-written", "--v13-checks", "--fixture", "--jobs", "--shapes",
        "--aux", "--trace", "--from", "--os", "--digests", "--sample", "--orders")]
    if unknown:
        print("unknown option " + unknown[0] + "; see --help")
        return 2
    global SAMPLE, DIGESTS
    if "--os" in argv:
        set_os(argv[argv.index("--os") + 1])     # (v19, D8: the Windows profile)
    if "--sample" in argv:
        SAMPLE = int(argv[argv.index("--sample") + 1])
    if "--digests" in argv:
        DIGESTS = argv[argv.index("--digests") + 1]
    jobs = max(1, (os.cpu_count() or 4) - 4)
    if "--jobs" in argv:
        jobs = int(argv[argv.index("--jobs") + 1])
    fixture = argv[argv.index("--fixture") + 1] if "--fixture" in argv else None
    if "--shapes" in argv:
        global SHAPE_FILTER
        SHAPE_FILTER = [int(x) for x in argv[argv.index("--shapes") + 1].split(",")]
    if "--aux" in argv:
        bad = aux_all()
        for name in AUX_FIXES:
            aux_all(fx=frozenset(AUX_FIXES) - {name}, label="without " + name)
        return 1 if bad else 0
    if "--orders" in argv:
        out = observed_orders()
        print("\n".join(out))
        # (v23, J4: the model fails its own run on any MustPrecede line it prints)
        return 1 if any(ln.startswith("MustPrecede:") for ln in out) else 0
    if "--trace" in argv:
        # --trace <shape index> <crash|power> <plan, e.g. 3,12 or n>: the step sequence of one case
        k = argv.index("--trace")
        si, mode, plan = int(argv[k + 1]), argv[k + 2], argv[k + 3]
        plan = [None if x == "n" else int(x) for x in plan.split(",")]
        w, steps = run_case(SHAPES[si], frozenset(FIXES), mode, plan, trace=True)
        print("%s | %s | %s | steps per run %s | %s" % (SHAPES[si].name, mode, plan, steps,
                                                       trace_digest(w.trace)))
        print(" ".join(w.trace))
        print("checks:", check(w) or "all hold")
        return 0
    pool = None
    if jobs > 1:
        import multiprocessing
        pool = multiprocessing.Pool(jobs)
    try:
        if "--without" in argv:
            name = argv[argv.index("--without") + 1]
            names = name.split("+")
            for n in names:
                if n not in FIXES:
                    print("unknown fix " + n)
                    return 2
            bad, _, _ = run_config(pool, all_fixes - set(names), "without " + name, weak)
            return 1 if bad else 0
        if "--no-written" in argv:       # (--removals only, after an as-written run of its own)
            bad, used, aux_bad = 0, set(STEPS), 0
        else:
            bad, used, _ = run_config(pool, all_fixes, "as written" + (" (v13 checks)" if weak else ""), weak,
                                      fixture=fixture)
            aux_bad = aux_all()
        unused = [s for s in STEPS if s not in used and s not in M_ONLY_STEPS and not (
            s in WIN_UNREACHED if win() else s in WIN_ONLY)]
        if SAMPLE > 1:
            unused = []                  # (a sample proves no step is unreached; the full run does)
        if unused:
            print("steps never reached: " + ", ".join(unused))
        if "--sweep" in argv:
            print()
            results = {}
            for name in list(FIXES) + PAIRS:
                names = set(name.split("+"))
                if names & (set(KEPT) | (set(WIN_RETIRED) | WIN_NA if win() else set())):
                    continue                     # (v19, D9)
                b, _, _ = run_config(pool, all_fixes - names, "without " + name, weak, verbose=False)
                results[name] = b
            print()
            for name, b in results.items():
                print("without %-22s %7d runs with a violation" % (name, b))
            print()
            for name in AUX_FIXES:
                aux_all(fx=frozenset(AUX_FIXES) - {name}, label="without " + name)
        if "--removals" in argv:
            # v16: each fix removed alone on the shapes GUARDS names for it (the brief allows removals on the shapes
            # each fix guards); a fix absent from GUARDS runs on every shape
            print()
            order = [n for n in list(FIXES) + PAIRS if not set(n.split("+")) & (
                set(KEPT) | (set(WIN_RETIRED) | WIN_NA if win() else set()))]   # (v19, D9)
            if "--from" in argv:                 # (resume a removal sweep that was cut off, from that fix on)
                order = order[order.index(argv[argv.index("--from") + 1]):]
            for name in order:
                names = set(name.split("+"))
                idx = guarded(names)
                b, _, res = run_config(pool, all_fixes - names, "without " + name, weak, verbose=False, idx=idx)
                firsts = sorted({r["first"][1][0].split(":")[0] for r in res.values() if r["first"]})
                print("without %-22s %7d runs with a violation on %d shapes  %s" % (
                    name, b, len(idx), "; ".join(firsts[:3])), flush=True)
            for name in AUX_FIXES:
                aux_all(fx=frozenset(AUX_FIXES) - {name}, label="without " + name)
        return 1 if bad or unused or aux_bad else 0
    finally:
        if pool:
            pool.close()
            pool.join()


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
