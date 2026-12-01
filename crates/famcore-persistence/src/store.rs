//! Per-ROM save-state directory, slots, backups and auto-resume.

use std::path::{Path, PathBuf};

use crate::atomic::{atomic_write, backup_existing, read_optional_bounded};
use crate::state::{MAX_STATE_BYTES, SaveState, SlotId, StateSummary, decode_state, encode_state};
use crate::{Error, RomIdentity};

/// A decoded state plus any recoverable warning from loading it.
#[derive(Debug, Clone)]
pub struct LoadedState {
    /// Decoded and identity-validated state.
    pub state: SaveState,
    /// Set when the primary file was unusable and a backup or alternate path was used.
    pub warning: Option<String>,
}

/// Status of one slot for the UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SlotStatus {
    /// No file exists.
    Empty,
    /// A valid state is present.
    Ready(StateSummary),
    /// A file exists but cannot be used; the message is actionable.
    Corrupt(String),
}

/// Storage for one ROM's numbered slots and auto-resume state.
#[derive(Debug, Clone)]
pub struct StateStore {
    root: PathBuf,
    sha256: [u8; 32],
}

impl StateStore {
    /// Creates a store under `<data_root>/states/<sha256>/`.
    #[must_use]
    pub fn new(data_root: &Path, identity: &RomIdentity) -> Self {
        Self {
            root: data_root.join("states").join(identity.sha256_hex()),
            sha256: identity.sha256,
        }
    }

    /// Directory holding this ROM's states.
    #[must_use]
    pub fn rom_dir(&self) -> &Path {
        &self.root
    }

    /// Path for a slot (manual 0-9 or the separate auto-resume file).
    ///
    /// # Errors
    ///
    /// Returns [`Error::InvalidSlot`] for a manual slot above 9.
    pub fn slot_path(&self, slot: SlotId) -> Result<PathBuf, Error> {
        Ok(match slot {
            SlotId::Manual(number) => {
                if number > 9 {
                    return Err(Error::InvalidSlot(number));
                }
                self.root.join(format!("slot-{number}.fcs"))
            }
            SlotId::Auto => self.root.join("auto.fcs"),
        })
    }

    /// Saves a state atomically, preserving a previous valid file as `.bak` for numbered slots.
    ///
    /// # Errors
    ///
    /// Returns an error for a ROM mismatch, slot mismatch, encoding failure or I/O failure. A
    /// failed save leaves the previous primary and backup untouched.
    pub fn save(&self, state: &SaveState) -> Result<(), Error> {
        if state.rom_sha256 != self.sha256 {
            return Err(Error::RomMismatch);
        }
        let path = self.slot_path(state.summary.slot)?;
        if matches!(state.summary.slot, SlotId::Manual(_)) {
            match read_optional_bounded(&path, STATE_FILE_LIMIT) {
                Ok(Some(existing)) => {
                    if decode_state(&existing, &self.sha256, &state.core_compatibility).is_ok() {
                        backup_existing(&path, STATE_FILE_LIMIT)?;
                    }
                }
                Ok(None) => {}
                // Do not replace a primary that exists but cannot be read/validated for an
                // unexpected reason; it may be the only recoverable copy.
                Err(err) => return Err(err),
            }
        }
        let bytes = encode_state(state)?;
        atomic_write(&path, &bytes)
    }

    /// Loads a state from a slot, falling back to `.bak` once if the primary is unusable.
    ///
    /// # Errors
    ///
    /// Returns the primary error when neither the primary nor a backup can be decoded.
    pub fn load(&self, slot: SlotId, core_compatibility: &str) -> Result<LoadedState, Error> {
        let path = self.slot_path(slot)?;
        let backup = backup_path(&path);
        let mut primary_error = None;
        let primary = match read_optional_bounded(&path, STATE_FILE_LIMIT) {
            Ok(primary) => primary,
            Err(err) => {
                primary_error = Some(err);
                None
            }
        };
        if let Some(bytes) = primary {
            match decode_state(&bytes, &self.sha256, core_compatibility) {
                Ok(state) => {
                    return Ok(LoadedState {
                        state,
                        warning: None,
                    });
                }
                Err(err) => primary_error = Some(err),
            }
        }

        match read_optional_bounded(&backup, STATE_FILE_LIMIT) {
            Ok(Some(bytes)) => match decode_state(&bytes, &self.sha256, core_compatibility) {
                Ok(state) => Ok(LoadedState {
                    state,
                    warning: Some(format!(
                        "primary state was unusable ({}); restored {}",
                        primary_error
                            .as_ref()
                            .map_or_else(|| "missing".to_owned(), ToString::to_string),
                        backup.display()
                    )),
                }),
                Err(backup_error) => Err(primary_error.unwrap_or(backup_error)),
            },
            Ok(None) => Err(primary_error
                .unwrap_or_else(|| Error::Format(format!("no save state at {}", path.display())))),
            Err(backup_error) => Err(primary_error.unwrap_or(backup_error)),
        }
    }

    /// Current status of a slot without mutating anything.
    #[must_use]
    pub fn status(&self, slot: SlotId, core_compatibility: &str) -> SlotStatus {
        match self.load(slot, core_compatibility) {
            Ok(loaded) => SlotStatus::Ready(loaded.state.summary),
            Err(err) => {
                let path = self.slot_path(slot);
                match path {
                    Ok(path) if !path.exists() => SlotStatus::Empty,
                    Ok(_) => SlotStatus::Corrupt(err.to_string()),
                    Err(err) => SlotStatus::Corrupt(err.to_string()),
                }
            }
        }
    }

    /// Status for all ten numbered slots.
    #[must_use]
    pub fn numbered_statuses(&self, core_compatibility: &str) -> [SlotStatus; 10] {
        std::array::from_fn(|slot| self.status(SlotId::Manual(slot as u8), core_compatibility))
    }
}

const STATE_FILE_LIMIT: usize = MAX_STATE_BYTES + 32;

fn backup_path(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .map_or_else(|| "save".into(), |name| name.to_string_lossy().into_owned());
    path.with_file_name(format!("{name}.bak"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Preview;
    use crate::state::StateRegion;

    fn identity() -> RomIdentity {
        RomIdentity {
            sha256: [7u8; 32],
            mapper: 0,
            submapper: 0,
            battery_backed: false,
        }
    }

    fn state(slot: SlotId, frame: u64, core: &[u8]) -> SaveState {
        SaveState {
            summary: StateSummary {
                region: StateRegion::Ntsc,
                mapper: 0,
                submapper: 0,
                slot,
                frame,
                timestamp: 1234,
                preview: Some(Preview::new(2, 2, vec![9; 16]).expect("preview")),
            },
            rom_sha256: [7u8; 32],
            core_compatibility: "tetanes-core=1.0.0".to_owned(),
            core_state: core.to_vec(),
        }
    }

    fn temp_root(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "famcore-states-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("root");
        root
    }

    #[test]
    fn numbered_slots_and_auto_are_separate() {
        let root = temp_root("slots");
        let store = StateStore::new(&root, &identity());
        for slot in 0..=9u8 {
            store
                .save(&state(SlotId::Manual(slot), u64::from(slot), &[slot]))
                .expect("save slot");
        }
        assert!(store.save(&state(SlotId::Manual(10), 0, &[0])).is_err());
        store
            .save(&state(SlotId::Auto, 99, &[0xAA]))
            .expect("save auto");
        assert_ne!(
            store.slot_path(SlotId::Manual(3)).expect("slot"),
            store.slot_path(SlotId::Auto).expect("auto")
        );
        for slot in 0..=9u8 {
            let loaded = store
                .load(SlotId::Manual(slot), "tetanes-core=1.0.0")
                .expect("load");
            assert_eq!(loaded.state.summary.frame, u64::from(slot));
        }
        assert_eq!(
            store
                .load(SlotId::Auto, "tetanes-core=1.0.0")
                .expect("auto")
                .state
                .summary
                .frame,
            99
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn overwrite_preserves_previous_state_as_backup() {
        let root = temp_root("backup");
        let store = StateStore::new(&root, &identity());
        store
            .save(&state(SlotId::Manual(1), 1, &[1]))
            .expect("first");
        store
            .save(&state(SlotId::Manual(1), 2, &[2]))
            .expect("second");
        assert_eq!(
            store
                .load(SlotId::Manual(1), "tetanes-core=1.0.0")
                .expect("primary")
                .state
                .summary
                .frame,
            2
        );
        let path = store.slot_path(SlotId::Manual(1)).expect("path");
        std::fs::write(&path, b"corrupt").expect("corrupt");
        let recovered = store
            .load(SlotId::Manual(1), "tetanes-core=1.0.0")
            .expect("backup");
        assert_eq!(recovered.state.summary.frame, 1);
        assert!(recovered.warning.is_some());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn statuses_distinguish_empty_ready_and_corrupt() {
        let root = temp_root("status");
        let store = StateStore::new(&root, &identity());
        assert_eq!(
            store.status(SlotId::Manual(0), "tetanes-core=1.0.0"),
            SlotStatus::Empty
        );
        store
            .save(&state(SlotId::Manual(0), 5, &[5]))
            .expect("save");
        assert!(matches!(
            store.status(SlotId::Manual(0), "tetanes-core=1.0.0"),
            SlotStatus::Ready(_)
        ));
        let path = store.slot_path(SlotId::Manual(1)).expect("path");
        std::fs::create_dir_all(path.parent().expect("parent")).expect("dirs");
        std::fs::write(&path, b"bad").expect("write");
        assert!(matches!(
            store.status(SlotId::Manual(1), "tetanes-core=1.0.0"),
            SlotStatus::Corrupt(_)
        ));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn oversized_state_file_is_rejected_before_allocation() {
        let root = temp_root("oversized-state");
        let store = StateStore::new(&root, &identity());
        let path = store.slot_path(SlotId::Manual(0)).expect("path");
        std::fs::create_dir_all(path.parent().expect("parent")).expect("dirs");
        let file = std::fs::File::create(&path).expect("create");
        file.set_len((STATE_FILE_LIMIT + 1) as u64)
            .expect("sparse size");
        drop(file);

        assert!(matches!(
            store.status(SlotId::Manual(0), "tetanes-core=1.0.0"),
            SlotStatus::Corrupt(_)
        ));
        assert!(store.save(&state(SlotId::Manual(0), 1, &[1])).is_err());
        assert_eq!(
            std::fs::metadata(&path).expect("metadata").len(),
            (STATE_FILE_LIMIT + 1) as u64
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn wrong_rom_and_core_are_rejected() {
        let root = temp_root("mismatch");
        let store = StateStore::new(&root, &identity());
        let mut wrong_rom = state(SlotId::Manual(0), 1, &[1]);
        wrong_rom.rom_sha256 = [8u8; 32];
        assert!(matches!(store.save(&wrong_rom), Err(Error::RomMismatch)));
        store
            .save(&state(SlotId::Manual(0), 1, &[1]))
            .expect("save");
        assert!(matches!(
            store.load(SlotId::Manual(0), "other-core=9"),
            Err(Error::CoreMismatch { .. })
        ));
        let _ = std::fs::remove_dir_all(root);
    }
}
