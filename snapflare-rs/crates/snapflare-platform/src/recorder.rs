//! What a recording is asked for. The recorder itself, which starts and
//! stops the encoder, is `snapflare_workers::recorder`, run only by a
//! recording session's worker; the FFmpeg it runs is the bundled one
//! (`child_api::VerifiedFfmpeg`).

/// Which sound sources go into a recording.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RecordingOptions {
    pub mic:          bool,
    pub system_audio: bool,
}

impl RecordingOptions {
    /// Silent.
    pub const NONE: Self = Self { mic: false, system_audio: false };
    pub const MIC_ONLY: Self = Self { mic: true, system_audio: false };
    pub const SYSTEM_ONLY: Self = Self { mic: false, system_audio: true };
    /// Both, mixed into one track.
    pub const MIC_AND_SYS: Self = Self { mic: true, system_audio: true };

    /// Whether any sound source is on.
    pub fn has_audio(self) -> bool {
        self.mic || self.system_audio
    }
}
