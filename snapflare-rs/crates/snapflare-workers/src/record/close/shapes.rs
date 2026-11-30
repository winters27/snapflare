//! The crash model's shapes and modes, as the crash test runs them: each
//! shape the Windows build can meet, copied from `V-crash-model.py`'s
//! `SHAPES` with its name, and the shapes and modes the test leaves out,
//! each with its reason. A shape's flags mean what the model's say.
#![allow(dead_code, reason = "the whole shape is copied from the model; the close's crash test reads each flag the close it drives needs")]

use snapflare_core::run::PlaceCap;

use super::Step;

/// What a piece's parts hold.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Frames {
    /// Frames.
    Full,
    /// Video under one frame.
    Short,
    /// No frames at all.
    None,
}

/// How a piece's finish fails.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Fail {
    No,
    /// Once, the stuck child holding its part.
    Once,
    /// Every time: the piece ends raw.
    Always,
}

/// What another program removes, and when.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Vanish {
    No,
    /// The checked part, before its place.
    Place,
    /// The work files, before the finish.
    Wipe,
    /// The work files of a new recording.
    WipeNew,
    /// The work files, after the copy.
    WipeCopied,
    /// The local source, while we are down.
    Restart,
    /// The local source, mid-copy.
    Copy,
    /// A Keeping Copy's source, while we are down.
    RestartKeep,
    /// A Keeping Move's source, while we are down.
    RestartMove,
    /// The work folder, while the run lives.
    WipeLive,
    /// A part, inside a Keeping Move.
    MoveLive,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Piece {
    pub frames: Frames,
    pub parts: u8,
    pub fail: Fail,
    pub vanish: Vanish,
    pub gif: bool,
    pub gif_fail: bool,
    pub no_room: bool,
}

const P: Piece = Piece { frames: Frames::Full, parts: 1, fail: Fail::No, vanish: Vanish::No, gif: false,
    gif_fail: false, no_room: false };
const P2: Piece = Piece { parts: 2, ..P };
const RAW: Piece = Piece { fail: Fail::Always, ..P };

/// The destination's kind.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Dest {
    Local,
    Network,
    Virtual,
    Unlisted,
}

/// What the person does to a final.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Person {
    Moved,
    Deleted,
    Edited,
    /// An edit that keeps the modified time.
    EditedKeep,
    /// Another computer replaces it in its freed slot.
    Replaced,
}

/// The person's click on what Snapflare told them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Click {
    PutBack,
    DeleteCopy,
    TryAgain,
    Discard,
    SaveElsewhere,
}

/// A deterministic crash: at every `at` once per piece, or `times` times.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Poison {
    PerPiece(Step),
    Times(Step, u8),
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Shape {
    pub name: &'static str,
    pub pieces: &'static [Piece],
    /// A second entry in run A's journal.
    pub pieces2: &'static [Piece],
    /// An entry in a third, plainly dead run's journal.
    pub pieces3: &'static [Piece],
    pub birth: bool,
    pub panic: bool,
    pub survivor: bool,
    pub foreign: bool,
    pub plants: bool,
    pub press: bool,
    pub away: bool,
    /// Our own Quit now at these points (the model's words).
    pub quits: &'static [&'static str],
    pub poison: Option<Poison>,
    pub staged: bool,
    pub dest: Dest,
    pub cap: PlaceCap,
    pub unsup: &'static [PlaceCap],
    pub same_volume: bool,
    pub cloud: bool,
    /// The model's `dcomp` where the shape sets it; else a Network or
    /// Virtual destination, or FAT, renumbers its ids.
    pub dcomp: Option<bool>,
    pub fat: bool,
    pub race: &'static [Step],
    pub busy: &'static [Step],
    pub removable: bool,
    pub swap: bool,
    pub person: Option<Person>,
    pub failsync: &'static [Step],
    pub prealloc: bool,
    pub unproven: bool,
    pub person_early: Option<Person>,
    pub rb_error: bool,
    pub click: Option<Click>,
    pub busy_push: &'static [Step],
    pub durable: bool,
    pub reuse_id: bool,
    pub tunnel: bool,
    pub reuse_ctime: bool,
    pub rb_bad: bool,
    pub click_now: Option<Click>,
    pub ctime_moves: bool,
    pub forge: bool,
    pub index_id: bool,
}

const BASE: Shape = Shape { name: "", pieces: &[], pieces2: &[], pieces3: &[], birth: true, panic: false,
    survivor: false, foreign: false, plants: false, press: false, away: false, quits: &[], poison: None,
    staged: false, dest: Dest::Local, cap: PlaceCap::Rename, unsup: &[], same_volume: false, cloud: false,
    dcomp: None, fat: false, race: &[], busy: &[], removable: false, swap: false, person: None, failsync: &[],
    prealloc: false, unproven: false, person_early: None, rb_error: false, click: None, busy_push: &[],
    durable: false, reuse_id: false, tunnel: false, reuse_ctime: false, rb_bad: false, click_now: None,
    ctime_moves: false, forge: false, index_id: false };
const STAGED: Shape = Shape { staged: true, ..BASE };
const NET: Shape = Shape { dest: Dest::Network, ..STAGED };
const VIRTUAL: Shape = Shape { dest: Dest::Virtual, ..STAGED };
const UNLISTED: Shape = Shape { dest: Dest::Unlisted, ..STAGED };

impl Shape {
    pub(crate) fn network(&self) -> bool { self.staged && self.dest == Dest::Network }

    /// A held copy: Unlisted, or a read-back that cannot prove it bypassed
    /// this computer's cache.
    pub(crate) fn held_kind(&self) -> bool { self.staged && (self.dest == Dest::Unlisted || self.unproven) }

    pub(crate) fn composite(&self) -> bool {
        self.dcomp.unwrap_or(matches!(self.dest, Dest::Network | Dest::Virtual) || self.fat)
    }

    /// The modes the crash test runs this shape in, in the model's order.
    pub(crate) fn modes(&self) -> Vec<Mode> {
        let mut out = vec![Mode::Crash];
        out.extend(POWER.iter().map(|(_, keep)| Mode::Power(*keep)));
        if self.network() { out.push(Mode::Server); }
        if self.held_kind() { out.push(Mode::Restart); }
        out
    }
}

/// Which kinds of name operation not yet durable a power cut keeps.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Keep {
    pub deletes: bool,
    pub creates: bool,
    pub renames: bool,
}

/// How each run of a case ends.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Mode {
    /// The process dies.
    Crash,
    /// The power fails.
    Power(Keep),
    /// The process dies and the Network server loses power with it.
    Server,
    /// The process stops and the computer restarts cleanly, on a later
    /// boot.
    Restart,
}

const fn keep(deletes: bool, creates: bool, renames: bool) -> Keep { Keep { deletes, creates, renames } }

/// The power modes, by the model's names.
pub(crate) const POWER: &[(&str, Keep)] = &[
    ("power", keep(false, false, false)),
    ("power-d", keep(true, false, false)),
    ("power-c", keep(false, true, false)),
    ("power-m", keep(false, false, true)),
    ("power-dc", keep(true, true, false)),
    ("power-dm", keep(true, false, true)),
    ("power-cm", keep(false, true, true)),
    ("power-dcm", keep(true, true, true)),
];

impl Mode {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Mode::Crash => "crash",
            Mode::Power(k) => POWER.iter().find(|(_, x)| *x == k).map(|(n, _)| *n).expect("every subset is named"),
            Mode::Server => "server",
            Mode::Restart => "restart",
        }
    }
}

/// The model's modes the crash test does not run, and why.
pub(crate) const LEFT_OUT_MODES: &[(&str, &str)] = &[
    ("power-first", "a journaled file system keeping an ordered prefix of its pending operations: cut as rare"),
    ("power-prefix", "as power-first"),
    ("power-last", "as power-first"),
    ("server-inode", "a server whose flush commits only that file (Samba on btrfs): cut as rare"),
    ("server-live", "a server cut while our run lives on: cut as rare"),
];

/// The model's Windows shapes the crash test does not run, and why.
pub(crate) const LEFT_OUT_SHAPES: &[(&str, &str)] = &[
    ("a block copy of the state folder recovers after us", "a block-copied state folder: cut as rare"),
    ("a copied state folder", "a restored state folder: cut as rare"),
    ("S24 staged: a VM clone beside us on the share", "a VM clone: cut as rare"),
    ("S24h staged: the VM clone at half our speed", "a VM clone: cut as rare"),
    ("S24d staged: the VM clone at twice our speed", "a VM clone: cut as rare"),
    ("S24x staged: the VM clone dies mid-run", "a VM clone: cut as rare"),
    ("S25 staged: a block copy recovers after us (own rec-work)", "a block-copied state folder: cut as rare"),
    ("S30 FAT32: a piece over max_file split (InPlace)", "the FAT32 4 GB split: cut (the MKV is kept)"),
    ("S31 FAT32 under a synced folder: TooLarge, split", "the FAT32 4 GB split: cut (the MKV is kept)"),
    ("S47 CreateCopy share: a VM clone beside us", "a VM clone: cut as rare"),
    ("S47h CreateCopy share: the clone at half our speed", "a VM clone: cut as rare"),
    ("S47d CreateCopy share: the clone at twice our speed", "a VM clone: cut as rare"),
    ("S47x CreateCopy share: the clone dies mid-run", "a VM clone: cut as rare"),
    ("S49 replace window: a clone beside a failed post-place sync", "a VM clone: cut as rare"),
    ("S49h replace window: the clone at half our speed", "a VM clone: cut as rare"),
    ("S49d replace window: the clone at twice our speed", "a VM clone: cut as rare"),
    ("S49x replace window: the clone dies mid-run", "a VM clone: cut as rare"),
    ("S50 a live VM clone split from run A", "a VM clone: cut as rare"),
    ("S50r a live split clone drawing our random stream", "a VM clone: cut as rare"),
    ("S51 a clone of another build finishes, its sound differs", "a VM clone: cut as rare"),
    ("S52 a clone at half our speed, a raw second piece", "a VM clone: cut as rare"),
    ("S53 the clone at twice our speed dies mid-run", "a VM clone: cut as rare"),
    ("S53c S53 on a CreateCopy share (Samba over ext4)", "a VM clone: cut as rare"),
    ("S53s S53c, the clone sleeps and wakes", "a VM clone: cut as rare"),
    ("S24L a VM clone beside us, a long copy", "a VM clone: cut as rare"),
    ("Quit now twice during the finish",
     "the killed store for a Quit now whose interrupted write never landed: cut as rare (coordinator 2026-11-27): it \
      costs one counted attempt at most, and two in a row keep the MKV, nothing lost"),
];

/// The shapes the crash test runs, in the model's order.
pub(crate) const SHAPES: &[Shape] = &[
    Shape { name: "one piece of two parts", pieces: &[P2], ..BASE },
    Shape { name: "two pieces", pieces: &[P, P], ..BASE },
    Shape { name: "three pieces", pieces: &[P, P2, P], ..BASE },
    Shape { name: "empty first piece", pieces: &[Piece { frames: Frames::None, ..P }, P], ..BASE },
    Shape { name: "empty last piece", pieces: &[P, Piece { frames: Frames::Short, ..P }], ..BASE },
    Shape { name: "all empty, one short", pieces: &[Piece { frames: Frames::None, ..P },
        Piece { frames: Frames::Short, ..P }], ..BASE },
    Shape { name: "all empty, no frames", pieces: &[Piece { frames: Frames::None, ..P },
        Piece { frames: Frames::None, ..P }], ..BASE },
    Shape { name: "checked part vanishes, parts kept", pieces: &[Piece { vanish: Vanish::Place, ..P }, P], ..BASE },
    Shape { name: "undeleted retry (stuck child)", pieces: &[Piece { fail: Fail::Once, ..P }, P], ..BASE },
    Shape { name: "raw MKV second piece (Keeping Move)", pieces: &[P, RAW], ..BASE },
    Shape { name: "two pieces, no birth time", pieces: &[P, P], birth: false, ..BASE },
    Shape { name: "panic after the closing write", pieces: &[P], panic: true, ..BASE },
    Shape { name: "N1 raw MKV of two parts (Keeping Move)", pieces: &[Piece { parts: 2, ..RAW }], ..BASE },
    Shape { name: "N4 two pieces each lose their checked part", pieces: &[Piece { vanish: Vanish::Place, ..P },
        Piece { vanish: Vanish::Place, ..P }], ..BASE },
    Shape { name: "N7 Keeping Move, source gone at restart", pieces: &[Piece { vanish: Vanish::RestartMove, ..RAW }],
        ..BASE },
    Shape { name: "two entries, the writer still live", pieces: &[P, P], pieces2: &[P], pieces3: &[P], survivor: true,
        ..BASE },
    Shape { name: "a survivor still writing the last part", pieces: &[P2], survivor: true, ..BASE },
    Shape { name: "names taken on another computer (removable drive)", pieces: &[P, P, RAW], foreign: true, ..BASE },
    Shape { name: "claim listing: set-aside, temp, newer version", pieces: &[P], plants: true, ..BASE },
    Shape { name: "a press before recovery's merge", pieces: &[P, P], press: true, ..BASE },
    Shape { name: "the recordings volume away at restart", pieces: &[P, P], away: true, ..BASE },
    Shape { name: "a crash in each piece of three", pieces: &[P, P, P], poison: Some(Poison::PerPiece(Step::RecordRenamed)),
        ..BASE },
    Shape { name: "every send crashes four times", pieces: &[P], poison: Some(Poison::Times(Step::SendAnswer, 4)), ..BASE },
    Shape { name: "GIF placed", pieces: &[Piece { gif: true, ..P }], ..BASE },
    Shape { name: "GIF fails, kept as MP4", pieces: &[Piece { gif: true, gif_fail: true, ..P }], ..BASE },
    Shape { name: "no room: the free-space end", pieces: &[Piece { no_room: true, ..P2 }], ..BASE },
    Shape { name: "N8 a name taken inside MovePart", pieces: &[P, P], race: &[Step::MovePart], ..BASE },
    Shape { name: "N9 a name taken inside KeepMove", pieces: &[P, Piece { parts: 2, ..RAW }], race: &[Step::KeepMove],
        ..BASE },
    // (the model's third busy step, ClaimShared, is not a Windows step)
    Shape { name: "N10 busy moves (MovePart, KeepMove, a claim)", pieces: &[P, RAW],
        busy: &[Step::MovePart, Step::KeepMove], ..BASE },
    // (the model's DeletePlaceholder: Windows deletes the placeholder by DeleteChecked)
    Shape { name: "N11 a placeholder swapped inside its delete", pieces: &[P, P], race: &[Step::DeleteChecked], ..BASE },
    Shape { name: "N12 a removable drive unplugged, plugged back", pieces: &[P, RAW], removable: true, ..BASE },
    Shape { name: "S1 staged onto an SMB share (Rename), two parts", pieces: &[P2], ..NET },
    Shape { name: "S3 staged, the local source gone at restart", pieces: &[Piece { vanish: Vanish::Restart, ..P }],
        ..NET },
    Shape { name: "S4 staged: rule (b), the work files wiped", pieces: &[Piece { vanish: Vanish::WipeNew, ..P }], ..NET },
    Shape { name: "S5 staged: rule (b), middle of three wiped", pieces: &[P, Piece { vanish: Vanish::Wipe, ..P }, P],
        cap: PlaceCap::CreateCopy, ..VIRTUAL },
    Shape { name: "S6 staged raw MKV onto a CreateCopy destination", pieces: &[RAW], cap: PlaceCap::CreateCopy,
        ..VIRTUAL },
    Shape { name: "S7 staged Keeping Copy, source gone at restart", pieces: &[Piece { vanish: Vanish::RestartKeep, ..RAW }],
        cap: PlaceCap::CreateCopy, ..UNLISTED },
    Shape { name: "S8 staged, the local source gone mid-copy", pieces: &[Piece { vanish: Vanish::Copy, ..P }], ..NET },
    Shape { name: "S11 a cloud folder on the work volume, names synced down", pieces: &[P, RAW], cloud: true,
        same_volume: true, race: &[Step::PlaceTarget], foreign: true, ..STAGED },
    Shape { name: "S12 staged, the share offline at the restart", pieces: &[P, P], away: true, ..NET },
    Shape { name: "S13 staged: busy target renames", pieces: &[P, RAW], busy: &[Step::PlaceTarget], ..NET },
    Shape { name: "S14a a built-in FAT stick (InPlace, ids renumbered)", pieces: &[P, RAW], fat: true, ..BASE },
    Shape { name: "S14b staged onto a FUSE stick (Virtual), read back", pieces: &[P, RAW], ..VIRTUAL },
    Shape { name: "S15 staged: bad input crashes every recovery", pieces: &[Piece { vanish: Vanish::Restart, ..P }],
        cap: PlaceCap::CreateCopy, poison: Some(Poison::Times(Step::CheckTarget, 99)), ..VIRTUAL },
    Shape { name: "S16 staged GIF onto a share", pieces: &[Piece { gif: true, ..P }], ..NET },
    Shape { name: "S17 staged: the work files wiped after the copy", pieces: &[Piece { vanish: Vanish::WipeCopied, ..P }],
        ..NET },
    Shape { name: "S18 a cloud folder on another volume (the Local sync form)", pieces: &[P], cloud: true, ..STAGED },
    Shape { name: "S19 staged: Rename and LinkUnlink Unsupported at run time", pieces: &[P, RAW],
        unsup: &[PlaceCap::Rename, PlaceCap::LinkUnlink], ..NET },
    Shape { name: "S20 same volume: the rename Unsupported, the copy form", pieces: &[P], unsup: &[PlaceCap::Rename],
        same_volume: true, cloud: true, ..STAGED },
    Shape { name: "S22 staged: a failed post-place sync", pieces: &[P], failsync: &[Step::PostPlaceSync],
        busy: &[Step::SetAsideOld], ..NET },
    Shape { name: "S23 staged: another drive under the same letter", pieces: &[P, P], swap: true, ..UNLISTED },
    Shape { name: "S26 the final moved by the person after verified", pieces: &[P], person: Some(Person::Moved), ..NET },
    Shape { name: "S27 the final deleted by the person after verified", pieces: &[P], person: Some(Person::Deleted),
        ..VIRTUAL },
    Shape { name: "S28 the final edited by the person after verified", pieces: &[P], person: Some(Person::Edited), ..NET },
    Shape { name: "S34 staged: rec-work wiped while the run lives", pieces: &[Piece { vanish: Vanish::WipeLive, ..P2 }],
        ..NET },
    Shape { name: "S35 staged CreateCopy onto a share, names taken", pieces: &[P, RAW], cap: PlaceCap::CreateCopy,
        foreign: true, ..NET },
    Shape { name: "S38 a cloud folder: a preallocating copy, the work files wiped",
        pieces: &[Piece { vanish: Vanish::WipeCopied, ..P }], cloud: true, prealloc: true, ..STAGED },
    Shape { name: "S39 staged onto Unlisted (Rename), two pieces, held", pieces: &[P, P], click: Some(Click::PutBack),
        ..UNLISTED },
    Shape { name: "S40 staged raw MKV of two parts onto Unlisted, held", pieces: &[Piece { parts: 2, ..RAW }],
        click: Some(Click::DeleteCopy), ..UNLISTED },
    Shape { name: "S41 staged onto SMB, the read-back unproven (held)", pieces: &[P], unproven: true, ..NET },
    Shape { name: "S42 the final moved by the person before verified", pieces: &[P], person_early: Some(Person::Moved),
        ..NET },
    Shape { name: "S43 the final deleted by the person before verified", pieces: &[P],
        person_early: Some(Person::Deleted), ..VIRTUAL },
    Shape { name: "S44 the final edited by the person before verified", pieces: &[P], person_early: Some(Person::Edited),
        ..NET },
    Shape { name: "S45 staged: a read error at the read-back", pieces: &[P], rb_error: true, ..NET },
    Shape { name: "S46 S15 with the person's Try again", pieces: &[Piece { vanish: Vanish::Restart, ..P }],
        cap: PlaceCap::CreateCopy, poison: Some(Poison::Times(Step::CheckTarget, 99)), click: Some(Click::TryAgain),
        ..VIRTUAL },
    Shape { name: "S39f S39 with names taken on another computer", pieces: &[P, P], foreign: true,
        click: Some(Click::PutBack), reuse_id: true, ..UNLISTED },
    Shape { name: "S35u staged CreateCopy onto Unlisted, names taken", pieces: &[P, RAW], cap: PlaceCap::CreateCopy,
        foreign: true, ..UNLISTED },
    Shape { name: "S54 a power cut holding the target: a durable handle answers 32", pieces: &[P, P], durable: true,
        ..NET },
    // (the model's DeletePlaceholder: Windows deletes the placeholder by DeleteChecked)
    Shape { name: "N13 a holder busy for a whole push at the placeholder's DeleteChecked", pieces: &[P, P],
        busy_push: &[Step::DeleteChecked], ..BASE },
    Shape { name: "N7w a part gone inside KeepMove (the hold closed, before the DELETE open)",
        pieces: &[Piece { parts: 2, vanish: Vanish::MoveLive, ..RAW }], ..BASE },
    Shape { name: "S39e S39, the person edits a held final", pieces: &[P], person: Some(Person::Edited),
        click: Some(Click::PutBack), ..UNLISTED },
    Shape { name: "S39t S39 with names taken, creation times tunnelled", pieces: &[P, P], foreign: true, tunnel: true,
        click: Some(Click::PutBack), ..UNLISTED },
    Shape { name: "S41r S41 on a FAT stick behind Samba, the held final replaced in its slot", pieces: &[P],
        unproven: true, person: Some(Person::Replaced), reuse_id: true, reuse_ctime: true, dcomp: Some(false), ..NET },
    Shape { name: "S45t a read-back unequal until the person acts; Try again in the same run", pieces: &[P],
        rb_bad: true, click_now: Some(Click::TryAgain), ..NET },
    Shape { name: "S45d a read-back unequal until the person acts; Discard in the same run", pieces: &[P],
        rb_bad: true, click_now: Some(Click::Discard), ..NET },
    Shape { name: "S45s a read-back unequal until the person acts; Save to another folder in the same run",
        pieces: &[P], rb_bad: true, click_now: Some(Click::SaveElsewhere), ..NET },
    Shape { name: "S45w a read-back unequal until the person acts; Discard a week later", pieces: &[P], rb_bad: true,
        click: Some(Click::Discard), ..NET },
    Shape { name: "S23w staged onto a Samba share whose creation time moves at the first write", pieces: &[P, P],
        ctime_moves: true, dcomp: Some(false), ..NET },
    Shape { name: "S35w S35 on a share whose creation time moves at the first write", pieces: &[P, RAW],
        cap: PlaceCap::CreateCopy, ctime_moves: true, dcomp: Some(false), ..NET },
    Shape { name: "S35v S35 on a vfat stick behind Samba: no creation time, a freed index reused", pieces: &[P, RAW],
        cap: PlaceCap::CreateCopy, foreign: true, birth: false, dcomp: Some(false), reuse_id: true, ..NET },
    Shape { name: "S41p S41r with the person's Put it back", pieces: &[P], unproven: true,
        person: Some(Person::Replaced), reuse_id: true, reuse_ctime: true, dcomp: Some(false),
        click: Some(Click::PutBack), ..NET },
    Shape { name: "S41u an Unlisted index id, the held final replaced in its slot; Put it back", pieces: &[P],
        person: Some(Person::Replaced), reuse_id: true, reuse_ctime: true, index_id: true, click: Some(Click::PutBack),
        ..UNLISTED },
    Shape { name: "S41c an Unlisted volume with no creation time, the held final replaced in its slot; Put it back",
        pieces: &[P], person: Some(Person::Replaced), reuse_id: true, reuse_ctime: true, birth: false,
        click: Some(Click::PutBack), ..UNLISTED },
    Shape { name: "S39k S39e, the edit keeps the modified time", pieces: &[P], person: Some(Person::EditedKeep),
        click: Some(Click::PutBack), ..UNLISTED },
    Shape { name: "S41f S41r, the slot file with its own later modified time", pieces: &[P], unproven: true,
        person: Some(Person::Replaced), reuse_id: true, reuse_ctime: true, forge: true, dcomp: Some(false), ..NET },
];

/// The model's name for every mode it runs a shape in on Windows, the left
/// out ones among them: the server modes on a Network destination, the
/// restart where a held copy is.
pub(crate) fn model_modes(shape: &Shape) -> Vec<&'static str> {
    let mut out = vec!["crash"];
    out.extend(POWER.iter().map(|(n, _)| *n));
    out.extend(["power-first", "power-prefix", "power-last"]);
    if shape.network() { out.extend(["server", "server-inode", "server-live"]); }
    if shape.held_kind() { out.push("restart"); }
    out
}
