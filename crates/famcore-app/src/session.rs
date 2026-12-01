//! Emulation session: one machine plus the user's pause state.
//!
//! The session contains no egui types, so pause/resume, input and ROM error behaviour are
//! testable without a window or an audio device.

use std::fs;
use std::path::PathBuf;

use famcore_core::{Button, Machine, Region};
use famcore_persistence::{RomIdentity, identify_rom};

use crate::demo::demo_rom;

/// Largest raw ROM file FamCore will read. The biggest NES images are well under this; the bound
/// prevents a mistyped or hostile path from allocating unbounded memory before validation.
pub const MAX_ROM_BYTES: u64 = 16 * 1024 * 1024;

/// Where a session's ROM comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RomSource {
    /// The built-in synthetic demo cartridge.
    Demo,
    /// A raw `.nes` file supplied on the command line.
    File(PathBuf),
}

impl RomSource {
    /// Human-readable label used in the window and in errors.
    #[must_use]
    pub fn label(&self) -> String {
        match self {
            Self::Demo => crate::demo::DEMO_NAME.to_owned(),
            Self::File(path) => path.display().to_string(),
        }
    }
}

/// Actionable failures from loading a ROM.
#[derive(Debug, thiserror::Error)]
pub enum SessionError {
    /// The file could not be read.
    #[error("could not read ROM {path}: {detail}")]
    Read { path: String, detail: String },
    /// The file exists but is empty.
    #[error("ROM {path} is empty")]
    Empty { path: String },
    /// The file is larger than the raw-ROM limit.
    #[error("ROM {path} is too large ({size} bytes; limit {limit})")]
    TooLarge { path: String, size: u64, limit: u64 },
    /// The engine rejected the header or contents.
    #[error("could not load ROM {name}: {detail}")]
    Load { name: String, detail: String },
    /// The engine rejected a save-state operation.
    #[error("save state error: {0}")]
    State(String),
    /// The ROM header could not be identified for persistence.
    #[error("could not identify ROM {name}: {detail}")]
    Identity { name: String, detail: String },
    /// The selected or detected region is not a supported FamCore mode.
    #[error("unsupported region: {0}")]
    Region(String),
    /// The emulation thread could not be created.
    #[error("could not start the emulation thread: {0}")]
    Thread(String),
}

/// A running (or paused) emulation session.
#[derive(Debug)]
pub struct Session {
    machine: Machine,
    identity: RomIdentity,
    battery_backed: bool,
    paused: bool,
    frames: u64,
    error: Option<String>,
}

impl Session {
    /// Loads a ROM and prepares a stopped-at-frame-zero machine.
    ///
    /// # Errors
    ///
    /// Returns an actionable error when the file is missing, unreadable, empty, or not a valid
    /// iNES/NES 2.0 image.
    pub fn load(source: &RomSource, region: Region) -> Result<Self, SessionError> {
        let name = source.label();
        let rom = match source {
            RomSource::Demo => demo_rom(),
            RomSource::File(path) => {
                let shown = path.display().to_string();
                let metadata = fs::metadata(path).map_err(|err| SessionError::Read {
                    path: shown.clone(),
                    detail: err.to_string(),
                })?;
                if metadata.len() > MAX_ROM_BYTES {
                    return Err(SessionError::TooLarge {
                        path: shown,
                        size: metadata.len(),
                        limit: MAX_ROM_BYTES,
                    });
                }
                let bytes = fs::read(path).map_err(|err| SessionError::Read {
                    path: shown.clone(),
                    detail: err.to_string(),
                })?;
                if bytes.is_empty() {
                    return Err(SessionError::Empty { path: shown });
                }
                bytes
            }
        };

        let identity = identify_rom(&rom).map_err(|err| SessionError::Identity {
            name: name.clone(),
            detail: err.to_string(),
        })?;
        let mut machine = Machine::new(region);
        let mut cursor = rom.as_slice();
        let info = machine
            .load_rom(&name, &mut cursor)
            .map_err(|err| match err {
                famcore_core::Error::UnsupportedRegion(region) => {
                    SessionError::Region(region.to_owned())
                }
                other => SessionError::Load {
                    name: name.clone(),
                    detail: other.to_string(),
                },
            })?;

        Ok(Self {
            machine,
            identity,
            battery_backed: info.battery_backed,
            paused: false,
            frames: 0,
            error: None,
        })
    }

    /// Runs one complete frame. Returns `false` if the engine failed; the error is retained.
    pub fn run_frame(&mut self) -> bool {
        if self.paused || self.error.is_some() {
            return self.error.is_none();
        }
        match self.machine.run_frame() {
            Ok(frames) => {
                self.frames = frames;
                true
            }
            Err(err) => {
                self.error = Some(err.to_string());
                self.paused = true;
                self.machine.release_player_one_buttons();
                false
            }
        }
    }

    /// Runs `count` frames, stopping early on failure.
    #[cfg(test)]
    pub fn run_frames(&mut self, count: u32) -> bool {
        (0..count).all(|_| self.run_frame())
    }

    /// Pauses frame production and releases every held button.
    pub fn pause(&mut self) {
        self.paused = true;
        self.machine.release_player_one_buttons();
    }

    /// Resumes from the exact emulated state that was paused.
    pub fn resume(&mut self) {
        if self.error.is_none() {
            self.paused = false;
        }
    }

    /// Whether frame production is paused.
    #[must_use]
    pub const fn is_paused(&self) -> bool {
        self.paused
    }

    /// Completed frames since the ROM was loaded.
    #[must_use]
    pub const fn frames(&self) -> u64 {
        self.frames
    }

    /// A fatal emulation error, if one occurred.
    #[must_use]
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Presses or releases a Player 1 button. Ignored while paused.
    pub fn set_button(&mut self, button: Button, pressed: bool) {
        if !self.paused {
            self.machine.set_player_one_button(button, pressed);
        }
    }

    /// Releases every Player 1 button.
    pub fn release_all(&mut self) {
        self.machine.release_player_one_buttons();
    }

    /// The most recently completed frame as RGBA8.
    #[must_use]
    pub fn frame_rgba(&mut self) -> &[u8] {
        self.machine.frame_rgba()
    }

    /// Mono audio samples from the most recent frame.
    #[must_use]
    pub fn audio_samples(&self) -> &[f32] {
        self.machine.audio_samples()
    }

    /// Content identity (SHA-256, mapper, submapper, header battery flag).
    #[must_use]
    pub const fn identity(&self) -> &RomIdentity {
        &self.identity
    }

    /// Whether the pinned engine loaded this cartridge as battery-backed.
    ///
    /// This is the engine/game-database answer, which can differ from the raw header bit.
    #[must_use]
    pub const fn battery_backed(&self) -> bool {
        self.battery_backed
    }

    /// Resolved NTSC/PAL region.
    #[must_use]
    pub fn region(&self) -> Option<Region> {
        self.machine.region()
    }

    /// Changes the emulated region.
    ///
    /// # Errors
    ///
    /// Returns an error when Auto resolves to Dendy or the machine rejects it.
    pub fn set_region(&mut self, region: Region) -> Result<(), SessionError> {
        self.machine
            .set_region(region)
            .map_err(|err| SessionError::Region(err.to_string()))
    }

    /// Serializes the complete machine state with FamCore's audio-normalization rule.
    ///
    /// # Errors
    ///
    /// Propagates engine state errors.
    pub fn save_state(&mut self) -> Result<Vec<u8>, SessionError> {
        self.machine
            .save_state()
            .map_err(|err| SessionError::State(err.to_string()))
    }

    /// Restores a state produced by [`Session::save_state`], transactionally.
    ///
    /// # Errors
    ///
    /// Propagates an actionable error; the machine is unchanged on failure.
    pub fn load_state(&mut self, bytes: &[u8]) -> Result<(), SessionError> {
        self.machine
            .load_state(bytes)
            .map_err(|err| SessionError::State(err.to_string()))
    }

    /// Restores the FamCore frame counter from container metadata.
    pub const fn set_frame_counter(&mut self, frames: u64) {
        self.frames = frames;
        self.machine.set_frame_counter(frames);
    }

    /// Steps one CPU instruction (test helper for mid-frame container round-trips).
    ///
    /// # Errors
    ///
    /// Propagates engine errors.
    #[cfg(test)]
    pub fn clock_instr(&mut self) -> Result<(), SessionError> {
        self.machine
            .clock_instr()
            .map_err(|err| SessionError::State(err.to_string()))
    }

    /// Raw battery RAM, empty for a non-battery cartridge.
    #[must_use]
    pub fn battery_ram(&mut self) -> &[u8] {
        self.machine.battery_ram()
    }

    /// Replaces battery RAM after exact-length validation by the persistence layer.
    pub fn set_battery_ram(&mut self, data: &[u8]) {
        self.machine.set_battery_ram(data);
    }

    /// Sets the APU output rate to the device rate.
    ///
    /// # Errors
    ///
    /// Propagates [`famcore_core::Error::InvalidSampleRate`].
    pub fn set_audio_sample_rate(&mut self, rate: f32) -> Result<(), famcore_core::Error> {
        self.machine.set_audio_sample_rate(rate)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fnv1a(bytes: &[u8]) -> u64 {
        bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        })
    }

    fn hash(session: &mut Session) -> u64 {
        fnv1a(session.frame_rgba())
    }

    #[test]
    fn pause_freezes_the_machine_and_resume_continues_it() {
        let mut paused = Session::load(&RomSource::Demo, Region::Ntsc).expect("demo loads");
        assert!(paused.run_frames(10));
        paused.pause();
        let frozen = hash(&mut paused);
        assert!(paused.run_frame(), "paused frame is a no-op, not an error");
        assert_eq!(paused.frames(), 10);
        assert_eq!(hash(&mut paused), frozen, "paused state must not move");

        paused.resume();
        assert!(paused.run_frames(5));

        let mut control = Session::load(&RomSource::Demo, Region::Ntsc).expect("demo loads");
        assert!(control.run_frames(15));
        assert_eq!(
            hash(&mut paused),
            hash(&mut control),
            "resume must continue from the paused state, not restart"
        );
    }

    #[test]
    fn missing_rom_is_reported_with_its_path() {
        let path = PathBuf::from("/nonexistent/famcore-test-missing.nes");
        let error = Session::load(&RomSource::File(path), Region::Ntsc).unwrap_err();
        let message = error.to_string();
        assert!(message.contains("famcore-test-missing.nes"), "{message}");
        assert!(message.contains("could not read ROM"), "{message}");
    }

    #[test]
    fn invalid_rom_bytes_are_reported_with_the_rom_name() {
        let path = std::env::temp_dir().join(format!("famcore-invalid-{}.nes", std::process::id()));
        fs::write(&path, [0u8; 16]).expect("write fixture");
        let error = Session::load(&RomSource::File(path.clone()), Region::Ntsc).unwrap_err();
        let _ = fs::remove_file(&path);
        let message = error.to_string();
        assert!(
            message.contains("could not identify ROM") || message.contains("could not load ROM"),
            "{message}"
        );
        assert!(message.contains("famcore-invalid"), "{message}");
    }

    #[test]
    fn oversized_rom_is_rejected_before_reading_it() {
        let path = std::env::temp_dir().join(format!("famcore-large-{}.nes", std::process::id()));
        let file = fs::File::create(&path).expect("create fixture");
        file.set_len(MAX_ROM_BYTES + 1).expect("sparse size");
        drop(file);
        let error = Session::load(&RomSource::File(path.clone()), Region::Ntsc).unwrap_err();
        let _ = fs::remove_file(&path);
        assert!(matches!(error, SessionError::TooLarge { .. }), "{error}");
    }

    #[test]
    fn empty_rom_is_rejected() {
        let path = std::env::temp_dir().join(format!("famcore-empty-{}.nes", std::process::id()));
        fs::write(&path, []).expect("write fixture");
        let error = Session::load(&RomSource::File(path.clone()), Region::Ntsc).unwrap_err();
        let _ = fs::remove_file(&path);
        assert!(matches!(error, SessionError::Empty { .. }), "{error}");
    }

    #[test]
    fn container_round_trip_continues_a_mid_frame_state_deterministically() {
        use famcore_core::CORE_COMPATIBILITY;
        use famcore_persistence::{
            Preview, SaveState, SlotId, StateRegion, StateSummary, decode_state, encode_state,
        };

        let mut source = Session::load(&RomSource::Demo, Region::Ntsc).expect("demo");
        assert!(source.run_frames(2));
        for _ in 0..250 {
            source.clock_instr().expect("step");
        }
        let saved_frame = source.frames();
        let core_state = source.save_state().expect("state");
        let preview = Preview::from_frame(source.frame_rgba(), 256, 240).ok();
        let state = SaveState {
            summary: StateSummary {
                region: StateRegion::Ntsc,
                mapper: source.identity().mapper,
                submapper: source.identity().submapper,
                slot: SlotId::Manual(4),
                frame: saved_frame,
                timestamp: 1,
                preview,
            },
            rom_sha256: source.identity().sha256,
            core_compatibility: CORE_COMPATIBILITY.to_owned(),
            core_state,
        };
        let encoded = encode_state(&state).expect("encode");
        let decoded =
            decode_state(&encoded, &state.rom_sha256, CORE_COMPATIBILITY).expect("decode");

        source.run_frames(3);
        let expected_frame = hash(&mut source);
        let expected_audio = source.audio_samples().to_vec();

        let mut restored = Session::load(&RomSource::Demo, Region::Ntsc).expect("demo");
        restored.load_state(&decoded.core_state).expect("restore");
        restored.set_frame_counter(decoded.summary.frame);
        assert_eq!(restored.frames(), saved_frame);
        restored.run_frames(3);
        assert_eq!(hash(&mut restored), expected_frame);
        assert_eq!(restored.audio_samples(), expected_audio);
    }

    #[test]
    fn a_corrupt_container_is_rejected_before_touching_a_machine() {
        use famcore_core::CORE_COMPATIBILITY;
        use famcore_persistence::{SaveState, SlotId, StateRegion, StateSummary, decode_state};

        let mut session = Session::load(&RomSource::Demo, Region::Ntsc).expect("demo");
        assert!(session.run_frames(2));
        let state = SaveState {
            summary: StateSummary {
                region: StateRegion::Ntsc,
                mapper: session.identity().mapper,
                submapper: session.identity().submapper,
                slot: SlotId::Manual(0),
                frame: session.frames(),
                timestamp: 0,
                preview: None,
            },
            rom_sha256: session.identity().sha256,
            core_compatibility: CORE_COMPATIBILITY.to_owned(),
            core_state: session.save_state().expect("state"),
        };
        let mut bytes = famcore_persistence::encode_state(&state).expect("encode");
        bytes[30] ^= 0xFF;
        assert!(decode_state(&bytes, &state.rom_sha256, CORE_COMPATIBILITY).is_err());

        let before = hash(&mut session);
        assert!(session.load_state(b"not a state").is_err());
        assert_eq!(hash(&mut session), before);
    }
}
