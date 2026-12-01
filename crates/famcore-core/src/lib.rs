//! FamCore's headless emulation boundary.
//!
//! This crate is the only place in the workspace that depends on the emulation engine
//! (`tetanes-core`, see `docs/architecture/adr/ADR-001-core-strategy.md`). It exposes
//! FamCore-owned types so a frontend never links the engine directly and so the engine can be
//! replaced without touching presentation, audio or persistence code.
//!
//! The boundary is deliberately small: load ROM bytes, clock complete frames, read video and
//! audio, and move battery RAM and save states in and out as bytes. It performs no filesystem
//! access and owns no window, audio device or configuration policy. Wall-clock pacing belongs to
//! the caller; nothing here reads or writes host time.

use std::io::Read;

use tetanes_core::input::{JoypadBtn, Player};
use tetanes_core::patch::Patch;
use tetanes_core::prelude::{
    Clocked, Config, ControlDeck, NesRegion, RamState, ResetKind as CoreResetKind,
};
use tetanes_core::video::{Frame, VideoFilter};

/// Visible frame width in pixels.
pub const FRAME_WIDTH: usize = 256;
/// Visible frame height in pixels.
pub const FRAME_HEIGHT: usize = 240;
/// Length of one RGBA8 frame in bytes.
pub const FRAME_RGBA_BYTES: usize = FRAME_WIDTH * FRAME_HEIGHT * 4;

// The engine's frame buffer is the contract this crate presents. If upstream changes it, this
// fails to compile instead of silently resizing frames under a frontend.
const _: () = assert!(Frame::SIZE == FRAME_RGBA_BYTES);

/// Emulated console video standard.
///
/// NTSC and PAL are the supported v1.0 regions. [`Region::Dendy`] exists because the engine
/// reports it for some ROMs; FamCore does not claim Dendy support until it is implemented and
/// tested as a product feature.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Region {
    /// NTSC, the North American and Japanese standard.
    Ntsc,
    /// PAL, the European standard.
    Pal,
    /// Dendy, a PAL variant used by unlicensed hardware. Reported, not yet a product claim.
    Dendy,
}

impl Region {
    const fn as_core(self) -> NesRegion {
        match self {
            Self::Ntsc => NesRegion::Ntsc,
            Self::Pal => NesRegion::Pal,
            Self::Dendy => NesRegion::Dendy,
        }
    }

    fn from_core(region: NesRegion) -> Self {
        match region {
            NesRegion::Ntsc | NesRegion::Auto => Self::Ntsc,
            NesRegion::Pal => Self::Pal,
            NesRegion::Dendy => Self::Dendy,
        }
    }
}

/// What the engine reports about a loaded ROM after its header and game database are applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RomInfo {
    /// Name the ROM was loaded under. Used for diagnostics, not for identity.
    pub name: String,
    /// Region detected from the header/game database. The machine may run a different
    /// explicitly requested region; see [`Machine::set_region`].
    pub region: Region,
    /// Whether the cartridge declares battery-backed RAM.
    pub battery_backed: bool,
}

/// Highest APU output rate this boundary accepts.
///
/// Eight times 48 kHz is comfortably above any consumer output device and keeps the APU's sample
/// buffer allocation bounded if a caller supplies an absurd value.
pub const MAX_AUDIO_SAMPLE_RATE: f32 = 384_000.0;

/// A Player 1 controller button, named by FamCore rather than by the engine.
///
/// The order matches the console's serial shift order, so [`Button::ALL`] is also the order in
/// which a controller transmits its state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Button {
    /// A button.
    A,
    /// B button.
    B,
    /// Select.
    Select,
    /// Start.
    Start,
    /// D-pad up.
    Up,
    /// D-pad down.
    Down,
    /// D-pad left.
    Left,
    /// D-pad right.
    Right,
}

impl Button {
    /// Every Player 1 button, in controller shift order.
    pub const ALL: [Self; 8] = [
        Self::A,
        Self::B,
        Self::Select,
        Self::Start,
        Self::Up,
        Self::Down,
        Self::Left,
        Self::Right,
    ];

    const fn as_core(self) -> JoypadBtn {
        match self {
            Self::A => JoypadBtn::A,
            Self::B => JoypadBtn::B,
            Self::Select => JoypadBtn::Select,
            Self::Start => JoypadBtn::Start,
            Self::Up => JoypadBtn::Up,
            Self::Down => JoypadBtn::Down,
            Self::Left => JoypadBtn::Left,
            Self::Right => JoypadBtn::Right,
        }
    }
}

/// Reset strength.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reset {
    /// Keep RAM and most registers, as the console's reset button does.
    Soft,
    /// Clear RAM and registers, as power-on does.
    Hard,
}

impl Reset {
    const fn as_core(self) -> CoreResetKind {
        match self {
            Self::Soft => CoreResetKind::Soft,
            Self::Hard => CoreResetKind::Hard,
        }
    }
}

/// Errors surfaced by the emulation boundary.
///
/// The engine's error type stays behind this boundary so callers do not depend on upstream
/// internals. Messages are diagnostic text, not a stable API.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The engine rejected the ROM or could not start emulation.
    #[error("emulation failed: {0}")]
    Emulation(String),
    /// A save state could not be encoded.
    #[error("save state could not be written: {0}")]
    SaveState(String),
    /// A save state could not be decoded or belongs to another cartridge. The running machine is
    /// unchanged when this is returned.
    #[error("save state could not be loaded: {0}")]
    LoadState(String),
    /// The requested APU output sample rate is not finite, not positive, or above
    /// [`MAX_AUDIO_SAMPLE_RATE`].
    #[error("invalid audio sample rate: {0}")]
    InvalidSampleRate(f32),
}

/// A headless FamCore machine.
///
/// One instance is one emulated console including CPU, PPU, APU, bus, cartridge and input. It is
/// not cloneable on purpose: states move through [`Machine::save_state`] so persistence is always
/// explicit and serializable.
#[derive(Debug)]
pub struct Machine {
    deck: ControlDeck,
    frames: u64,
}

impl Machine {
    /// Creates a machine with no cartridge inserted.
    ///
    /// Audio is generated every frame so a frontend can play it; this boundary never opens an
    /// audio device. Headless callers may simply ignore the samples.
    #[must_use]
    pub fn new(region: Region) -> Self {
        let config = Config::default()
            .with_region(region.as_core())
            .with_filter(VideoFilter::Pixellate)
            // `Config::default()` randomises work RAM to imitate power-on hardware, which would
            // make identical runs diverge. FamCore requires deterministic emulation, so the state
            // is fixed and recorded rather than sampled from the host.
            .with_ram_state(RamState::AllZeros)
            // Battery persistence is a FamCore data store, not an engine side effect. `None`
            // keeps every filesystem decision in the product layer.
            .with_sram_dir(None);
        Self {
            deck: ControlDeck::with_config(config),
            frames: 0,
        }
    }

    /// Loads a ROM from any reader.
    ///
    /// This is the archive boundary: a selected ZIP entry can be streamed here without extracting
    /// it to disk. The engine validates the iNES/NES 2.0 header and cartridge sizes.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Emulation`] if the header is malformed, unsupported, or truncated.
    pub fn load_rom<R: Read>(&mut self, name: &str, rom: &mut R) -> Result<RomInfo, Error> {
        let loaded = self
            .deck
            .load_rom(name, rom)
            .map_err(|err| Error::Emulation(err.to_string()))?;
        self.frames = 0;
        Ok(RomInfo {
            name: loaded.name.clone(),
            region: Region::from_core(loaded.region),
            battery_backed: loaded.battery_backed,
        })
    }

    /// Runs one complete display frame.
    ///
    /// Returns the number of frames completed since the ROM was loaded. The machine clock is
    /// virtual: speed changes and host pacing cannot make this skip or repeat emulated cycles.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Emulation`] if no ROM is loaded or the engine reports an error.
    pub fn run_frame(&mut self) -> Result<u64, Error> {
        loop {
            match self
                .deck
                .clock_frame()
                .map_err(|err| Error::Emulation(err.to_string()))?
            {
                Clocked::Complete => {
                    self.frames += 1;
                    return Ok(self.frames);
                }
                Clocked::Continue => {}
                // Both are unreachable at the fixed 1x speed this boundary exposes. Treating them
                // as an error is safer than spinning or silently returning a partial frame.
                Clocked::Idle | Clocked::Stopped => {
                    return Err(Error::Emulation(
                        "engine did not complete a display frame".into(),
                    ));
                }
            }
        }
    }

    /// Runs `count` complete frames and returns the total completed since loading.
    ///
    /// # Errors
    ///
    /// Propagates [`Machine::run_frame`] errors.
    pub fn run_frames(&mut self, count: u32) -> Result<u64, Error> {
        for _ in 0..count {
            self.run_frame()?;
        }
        Ok(self.frames)
    }

    /// The most recently completed frame as RGBA8 pixels.
    #[must_use]
    pub fn frame_rgba(&mut self) -> &[u8] {
        &self.deck.frame_buffer()[..]
    }

    /// Audio samples produced by the most recent frame.
    ///
    /// The engine clears the previous frame's samples on every clock; callers must copy what they
    /// need before clocking again. No allocation, locking or device access happens here.
    #[must_use]
    pub fn audio_samples(&self) -> &[f32] {
        self.deck.audio_samples()
    }

    /// Serializes the complete machine state.
    ///
    /// The bytes are the engine's versioned state and are validated by [`Machine::load_state`].
    /// Battery RAM is part of the state; the FamCore save-state container adds identity and
    /// metadata in the persistence layer.
    ///
    /// # Errors
    ///
    /// Returns [`Error::SaveState`] if no ROM is loaded or encoding fails.
    pub fn save_state(&mut self) -> Result<Vec<u8>, Error> {
        let mut bytes = Vec::new();
        self.deck
            .save_state(&mut bytes)
            .map_err(|err| Error::SaveState(err.to_string()))?;
        Ok(bytes)
    }

    /// Restores a state produced by [`Machine::save_state`].
    ///
    /// A failed load leaves the running machine unchanged.
    ///
    /// # Errors
    ///
    /// Returns [`Error::LoadState`] for truncated, malformed, newer-version or wrong-cartridge
    /// states.
    pub fn load_state(&mut self, bytes: &[u8]) -> Result<(), Error> {
        self.deck
            .load_state(bytes)
            .map_err(|err| Error::LoadState(err.to_string()))
    }

    /// Presses or releases a Player 1 button.
    ///
    /// This is the product-facing input API; engine input types stay inside this crate.
    pub fn set_player_one_button(&mut self, button: Button, pressed: bool) {
        self.deck
            .joypad_mut(Player::One)
            .set_button(button.as_core(), pressed);
    }

    /// Reports whether a Player 1 button is currently held.
    #[must_use]
    pub fn player_one_button(&self, button: Button) -> bool {
        self.deck
            .joypad(Player::One)
            .button(button.as_core().into())
    }

    /// Releases every Player 1 button. Call on focus loss and when pausing so no input sticks.
    pub fn release_player_one_buttons(&mut self) {
        for button in Button::ALL {
            self.set_player_one_button(button, false);
        }
    }

    /// Sets the APU output sample rate to the rate negotiated with the audio device.
    ///
    /// This changes how many samples a frame produces, never the console clock or frame timing.
    ///
    /// # Errors
    ///
    /// Returns [`Error::InvalidSampleRate`] for NaN, infinities, zero, negative values and rates
    /// above [`MAX_AUDIO_SAMPLE_RATE`]. The machine is unchanged in that case.
    pub fn set_audio_sample_rate(&mut self, sample_rate: f32) -> Result<(), Error> {
        if !sample_rate.is_finite() || sample_rate <= 0.0 || sample_rate > MAX_AUDIO_SAMPLE_RATE {
            return Err(Error::InvalidSampleRate(sample_rate));
        }
        self.deck.set_sample_rate(sample_rate);
        Ok(())
    }

    /// The cartridge's battery-backed RAM, empty when the cartridge has no battery.
    #[must_use]
    pub fn battery_ram(&mut self) -> &[u8] {
        self.deck.sram()
    }

    /// Replaces battery-backed RAM with `data`.
    ///
    /// The persistence layer is responsible for validating length and provenance before calling
    /// this. The engine copies `min(data.len(), battery size)` bytes: short input leaves the
    /// remaining bytes unchanged and extra bytes are ignored.
    pub fn set_battery_ram(&mut self, data: &[u8]) {
        self.deck.set_sram(data);
    }

    /// Applies a read-substitution patch (raw cheat).
    ///
    /// `compare` makes the substitution conditional on the byte currently at `address`, matching
    /// Game Genie compare semantics. Patches belong to the session and survive state restores.
    pub fn add_patch(&mut self, address: u16, value: u8, compare: Option<u8>) {
        self.deck.add_patch(Patch::new(address, value, compare));
    }

    /// Removes the patch at `address`, if one is applied.
    pub fn remove_patch(&mut self, address: u16) {
        self.deck.remove_patch(address);
    }

    /// Removes every applied patch.
    pub fn clear_patches(&mut self) {
        let addresses: Vec<u16> = self.deck.patches().map(|patch| patch.addr).collect();
        for address in addresses {
            self.deck.remove_patch(address);
        }
    }

    /// Resets the console without changing the loaded cartridge.
    pub fn reset(&mut self, kind: Reset) {
        self.deck.reset(kind.as_core());
        self.frames = 0;
    }

    /// Changes the emulated region. Applies to the running machine; the caller decides when.
    pub fn set_region(&mut self, region: Region) {
        self.deck.set_region(region.as_core());
    }

    /// Frames completed since the current ROM was loaded or the machine was reset.
    #[must_use]
    pub const fn frames(&self) -> u64 {
        self.frames
    }
}
