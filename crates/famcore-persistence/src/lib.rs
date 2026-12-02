//! FamCore-owned persistence.
//!
//! This crate owns two deliberately separate data stores:
//!
//! - battery-backed cartridge RAM, identified by the SHA-256 of the exact ROM bytes;
//! - FamCore's versioned save-state container, with slots and a separate auto-resume file.
//!
//! It is byte/path oriented: it does not depend on the emulation engine, egui, eframe or CPAL, and
//! it never reads a clock except for save-state timestamps.

mod atomic;
mod battery;
mod identity;
mod paths;
mod preview;
mod state;
mod store;

pub use battery::{BatteryLoad, BatterySaver, BatteryStore};
pub use identity::{RomIdentity, identify_rom, sha256_hex};
pub use paths::default_data_dir;
pub use preview::{MAX_PREVIEW_HEIGHT, MAX_PREVIEW_WIDTH, Preview};
pub use state::{
    CORE_STATE_CHUNK, MAX_STATE_BYTES, STATE_VERSION, SaveState, SlotId, StateRegion, StateSummary,
    decode_state, encode_state,
};
pub use store::{LoadedState, SlotStatus, StateStore};

/// Errors returned by the persistence layer.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// A filesystem operation failed.
    #[error("I/O error at {path}: {detail}")]
    Io {
        /// Path involved in the operation.
        path: String,
        /// Underlying system error.
        detail: String,
    },
    /// Input did not match the expected on-disk schema.
    #[error("invalid persistence data: {0}")]
    Format(String),
    /// The container version is newer than this build understands.
    #[error("unsupported save-state container version {0}")]
    UnsupportedVersion(u16),
    /// The bytes belong to a different ROM.
    #[error("save data belongs to a different ROM (SHA-256 mismatch)")]
    RomMismatch,
    /// The bytes were produced by a different core compatibility version.
    #[error("save state core compatibility mismatch: expected {expected}, found {found}")]
    CoreMismatch {
        /// Compatibility string this build understands.
        expected: String,
        /// Compatibility string stored in the file.
        found: String,
    },
    /// A slot outside 0-9 (or the auto marker) was requested.
    #[error("invalid save-state slot {0}; numbered slots are 0-9")]
    InvalidSlot(u8),
    /// Battery data did not match the machine's current battery length.
    #[error("battery save has {found} bytes; this cartridge expects {expected}")]
    BatterySize {
        /// Bytes found in the file.
        found: usize,
        /// Bytes the machine expects.
        expected: usize,
    },
    /// A bounded input exceeded its limit.
    #[error("{what} is too large: {size} bytes (limit {limit})")]
    TooLarge {
        /// What was too large.
        what: &'static str,
        /// Actual size.
        size: usize,
        /// Allowed size.
        limit: usize,
    },
    /// No usable user-data directory could be determined.
    #[error("no usable data directory: set XDG_DATA_HOME or HOME")]
    NoDataDir,
}

pub(crate) fn io(path: &std::path::Path, error: &std::io::Error) -> Error {
    Error::Io {
        path: path.display().to_string(),
        detail: error.to_string(),
    }
}
