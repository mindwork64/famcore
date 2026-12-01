//! Emulation session: one machine plus the user's pause state.
//!
//! The session contains no egui types, so pause/resume, input and ROM error behaviour are
//! testable without a window or an audio device.

use std::fs;
use std::path::PathBuf;

use famcore_core::{Button, Machine, Region};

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
}

/// A running (or paused) emulation session.
#[derive(Debug)]
pub struct Session {
    machine: Machine,
    rom_name: String,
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
    pub fn load(source: &RomSource) -> Result<Self, SessionError> {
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

        let mut machine = Machine::new(Region::Ntsc);
        let mut cursor = rom.as_slice();
        machine
            .load_rom(&name, &mut cursor)
            .map_err(|err| SessionError::Load {
                name: name.clone(),
                detail: err.to_string(),
            })?;

        Ok(Self {
            machine,
            rom_name: name,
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

    /// The loaded ROM's label.
    #[must_use]
    pub fn rom_name(&self) -> &str {
        &self.rom_name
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
        let mut paused = Session::load(&RomSource::Demo).expect("demo loads");
        assert!(paused.run_frames(10));
        paused.pause();
        let frozen = hash(&mut paused);
        assert!(paused.run_frame(), "paused frame is a no-op, not an error");
        assert_eq!(paused.frames(), 10);
        assert_eq!(hash(&mut paused), frozen, "paused state must not move");

        paused.resume();
        assert!(paused.run_frames(5));

        let mut control = Session::load(&RomSource::Demo).expect("demo loads");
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
        let error = Session::load(&RomSource::File(path)).unwrap_err();
        let message = error.to_string();
        assert!(message.contains("famcore-test-missing.nes"), "{message}");
        assert!(message.contains("could not read ROM"), "{message}");
    }

    #[test]
    fn invalid_rom_bytes_are_reported_with_the_rom_name() {
        let path = std::env::temp_dir().join(format!("famcore-invalid-{}.nes", std::process::id()));
        fs::write(&path, [0u8; 16]).expect("write fixture");
        let error = Session::load(&RomSource::File(path.clone())).unwrap_err();
        let _ = fs::remove_file(&path);
        let message = error.to_string();
        assert!(message.contains("could not load ROM"), "{message}");
        assert!(message.contains("famcore-invalid"), "{message}");
    }

    #[test]
    fn oversized_rom_is_rejected_before_reading_it() {
        let path = std::env::temp_dir().join(format!("famcore-large-{}.nes", std::process::id()));
        let file = fs::File::create(&path).expect("create fixture");
        file.set_len(MAX_ROM_BYTES + 1).expect("sparse size");
        drop(file);
        let error = Session::load(&RomSource::File(path.clone())).unwrap_err();
        let _ = fs::remove_file(&path);
        assert!(matches!(error, SessionError::TooLarge { .. }), "{error}");
    }

    #[test]
    fn empty_rom_is_rejected() {
        let path = std::env::temp_dir().join(format!("famcore-empty-{}.nes", std::process::id()));
        fs::write(&path, []).expect("write fixture");
        let error = Session::load(&RomSource::File(path.clone())).unwrap_err();
        let _ = fs::remove_file(&path);
        assert!(matches!(error, SessionError::Empty { .. }), "{error}");
    }
}
