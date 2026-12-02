//! Battery-backed cartridge RAM storage.
//!
//! Files are content-addressed by ROM SHA-256 and carry their own identity, length and checksum
//! so a renamed or truncated file is rejected instead of being copied into the emulated machine.

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::atomic::{atomic_write, backup_existing, read_optional_bounded};
use crate::{Error, RomIdentity};

const BATTERY_MAGIC: [u8; 8] = *b"FCRAM\0\0\0";
const BATTERY_VERSION: u16 = 1;
const BATTERY_HEADER_LEN: usize = 8 + 2 + 2 + 32 + 4;
const BATTERY_CHECKSUM_LEN: usize = 32;

fn battery_file_limit(expected_len: usize) -> usize {
    BATTERY_HEADER_LEN
        .saturating_add(expected_len)
        .saturating_add(BATTERY_CHECKSUM_LEN)
}

/// Result of loading battery RAM.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatteryLoad {
    /// Validated battery bytes, or `None` when no usable file exists.
    pub data: Option<Vec<u8>>,
    /// Recoverable warning (missing, corrupt primary, backup used, ...).
    pub warning: Option<String>,
}

/// One ROM's battery store.
#[derive(Debug, Clone)]
pub struct BatteryStore {
    path: PathBuf,
    sha256: [u8; 32],
    expected_len: usize,
}

impl BatteryStore {
    /// Creates a store under `<data_root>/battery/<sha256>.srm`.
    #[must_use]
    pub fn new(data_root: &Path, identity: &RomIdentity, expected_len: usize) -> Self {
        Self {
            path: data_root
                .join("battery")
                .join(format!("{}.srm", identity.sha256_hex())),
            sha256: identity.sha256,
            expected_len,
        }
    }

    /// Path of the primary battery file.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Exact payload length this cartridge expects.
    #[must_use]
    pub const fn expected_len(&self) -> usize {
        self.expected_len
    }

    /// Loads validated battery bytes, falling back to `.bak` once on corruption.
    ///
    /// This never returns malformed bytes. Any problem is reported as a warning for the UI while
    /// the machine continues with its current (usually zeroed) battery contents.
    #[must_use]
    pub fn load(&self) -> BatteryLoad {
        let mut warnings = Vec::new();
        match read_optional_bounded(&self.path, battery_file_limit(self.expected_len)) {
            Ok(Some(bytes)) => match decode(&bytes, &self.sha256, self.expected_len) {
                Ok(data) => {
                    return BatteryLoad {
                        data: Some(data),
                        warning: None,
                    };
                }
                Err(err) => warnings.push(format!("battery save is unusable: {err}")),
            },
            Ok(None) => {}
            Err(err) => warnings.push(format!("battery save could not be read: {err}")),
        }

        let backup = self.path.with_extension("srm.bak");
        match read_optional_bounded(&backup, battery_file_limit(self.expected_len)) {
            Ok(Some(bytes)) => match decode(&bytes, &self.sha256, self.expected_len) {
                Ok(data) => {
                    warnings.push(format!("restored battery backup {}", backup.display()));
                    BatteryLoad {
                        data: Some(data),
                        warning: Some(warnings.join("; ")),
                    }
                }
                Err(err) => {
                    warnings.push(format!("battery backup is unusable: {err}"));
                    BatteryLoad {
                        data: None,
                        warning: Some(warnings.join("; ")),
                    }
                }
            },
            Ok(None) => BatteryLoad {
                data: None,
                warning: (!warnings.is_empty()).then(|| warnings.join("; ")),
            },
            Err(err) => {
                warnings.push(format!("battery backup could not be read: {err}"));
                BatteryLoad {
                    data: None,
                    warning: Some(warnings.join("; ")),
                }
            }
        }
    }

    /// Atomically replaces the battery file, preserving the previous valid file as `.bak`.
    ///
    /// # Errors
    ///
    /// Returns [`Error::BatterySize`] when `data` is not the exact expected length, or an I/O
    /// error. A failure leaves the previous primary and backup files untouched.
    pub fn save(&self, data: &[u8]) -> Result<(), Error> {
        if data.len() != self.expected_len {
            return Err(Error::BatterySize {
                found: data.len(),
                expected: self.expected_len,
            });
        }

        // Only back up a primary that is still valid. Copying a corrupt primary over a good
        // backup would destroy the last known good image. An unexpected read error means we
        // cannot prove the primary is safe to replace, so refuse to write over it.
        let limit = battery_file_limit(self.expected_len);
        match read_optional_bounded(&self.path, limit) {
            Ok(Some(existing)) => {
                if decode(&existing, &self.sha256, self.expected_len).is_ok() {
                    backup_existing(&self.path, limit)?;
                }
            }
            Ok(None) => {}
            Err(err) => return Err(err),
        }

        atomic_write(&self.path, &encode(data, &self.sha256)?)
    }
}

fn encode(data: &[u8], sha256: &[u8; 32]) -> Result<Vec<u8>, Error> {
    let len = u32::try_from(data.len()).map_err(|_| Error::TooLarge {
        what: "battery image",
        size: data.len(),
        limit: u32::MAX as usize,
    })?;
    let mut out = Vec::with_capacity(8 + 2 + 2 + 32 + 4 + data.len() + 32);
    out.extend_from_slice(&BATTERY_MAGIC);
    out.extend_from_slice(&BATTERY_VERSION.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(sha256);
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(data);
    let checksum = Sha256::digest(&out);
    out.extend_from_slice(&checksum);
    Ok(out)
}

fn decode(bytes: &[u8], expected_sha: &[u8; 32], expected_len: usize) -> Result<Vec<u8>, Error> {
    const HEADER: usize = BATTERY_HEADER_LEN;
    const CHECKSUM: usize = BATTERY_CHECKSUM_LEN;
    if bytes.len() < HEADER + CHECKSUM {
        return Err(Error::Format("battery save is truncated".to_owned()));
    }
    if bytes[0..8] != BATTERY_MAGIC {
        return Err(Error::Format(
            "battery save magic does not match".to_owned(),
        ));
    }
    let version = u16::from_le_bytes([bytes[8], bytes[9]]);
    if version != BATTERY_VERSION {
        return Err(Error::Format(format!(
            "unsupported battery save version {version}"
        )));
    }
    let stored_sha = &bytes[12..44];
    if stored_sha != expected_sha {
        return Err(Error::RomMismatch);
    }
    let len = u32::from_le_bytes([bytes[44], bytes[45], bytes[46], bytes[47]]) as usize;
    if len != expected_len {
        return Err(Error::BatterySize {
            found: len,
            expected: expected_len,
        });
    }
    let payload_end = HEADER
        .checked_add(len)
        .ok_or_else(|| Error::Format("battery length overflows".to_owned()))?;
    if payload_end + CHECKSUM != bytes.len() {
        return Err(Error::Format(
            "battery save length does not match its header".to_owned(),
        ));
    }
    let expected_checksum = Sha256::digest(&bytes[..payload_end]);
    if expected_checksum.as_slice() != &bytes[payload_end..] {
        return Err(Error::Format(
            "battery save checksum does not match".to_owned(),
        ));
    }
    Ok(bytes[HEADER..payload_end].to_vec())
}

/// A dedicated writer thread for battery images.
///
/// The emulation thread queues copies and never performs filesystem I/O; a full queue drops the
/// newest image (the next periodic check retries), and graceful shutdown sends the final image.
pub struct BatterySaver {
    tx: Option<std::sync::mpsc::SyncSender<Vec<u8>>>,
    join: Option<std::thread::JoinHandle<()>>,
    errors: std::sync::Arc<std::sync::Mutex<Option<String>>>,
    acks: Option<std::sync::mpsc::Receiver<Result<(), String>>>,
}

impl BatterySaver {
    /// Starts a writer thread for `store`.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Io`] when the OS cannot create the writer thread; the caller can publish
    /// that warning instead of pretending battery persistence is active.
    pub fn spawn(store: BatteryStore) -> Result<Self, Error> {
        let (tx, rx) = std::sync::mpsc::sync_channel::<Vec<u8>>(4);
        let (ack_tx, ack_rx) = std::sync::mpsc::channel::<Result<(), String>>();
        let errors = std::sync::Arc::new(std::sync::Mutex::new(None));
        let thread_errors = std::sync::Arc::clone(&errors);
        let join = std::thread::Builder::new()
            .name("famcore-battery".to_owned())
            .spawn(move || {
                while let Ok(data) = rx.recv() {
                    let result = store.save(&data);
                    if let Ok(mut slot) = thread_errors.lock() {
                        *slot = result.as_ref().err().map(ToString::to_string);
                    }
                    let _ = ack_tx.send(result.map_err(|err| err.to_string()));
                }
            })
            .map_err(|err| Error::Io {
                path: "battery writer thread".to_owned(),
                detail: err.to_string(),
            })?;
        Ok(Self {
            tx: Some(tx),
            join: Some(join),
            errors,
            acks: Some(ack_rx),
        })
    }

    /// Queues an image without blocking. Returns `false` when the queue was full.
    pub fn queue(&self, data: Vec<u8>) -> bool {
        self.tx.as_ref().is_some_and(|tx| tx.try_send(data).is_ok())
    }

    /// Drains writer acknowledgements. Each result corresponds to one queued image.
    pub fn drain_acks(&mut self) -> Vec<Result<(), String>> {
        self.acks
            .as_ref()
            .map(|acks| acks.try_iter().collect())
            .unwrap_or_default()
    }

    /// Sends the final image (blocking only during shutdown) and joins the writer.
    pub fn finish(&mut self, final_data: Option<Vec<u8>>) {
        if let Some(tx) = self.tx.take()
            && let Some(data) = final_data
        {
            let _ = tx.send(data);
        }
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }

    /// Last write error reported by the writer thread.
    #[must_use]
    pub fn last_error(&self) -> Option<String> {
        self.errors.lock().ok().and_then(|error| error.clone())
    }
}

impl Drop for BatterySaver {
    fn drop(&mut self) {
        self.finish(None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identify_rom;

    fn identity(battery: bool) -> RomIdentity {
        let mut rom = vec![0u8; 16 + 16 * 1024];
        rom[0..4].copy_from_slice(b"NES\x1A");
        rom[4] = 1;
        if battery {
            rom[6] |= 0x02;
        }
        identify_rom(&rom).expect("identity")
    }

    fn temp_root(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "famcore-battery-{name}-{}-{}",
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
    fn round_trip_is_identity_and_length_checked() {
        let root = temp_root("roundtrip");
        let store = BatteryStore::new(&root, &identity(true), 8192);
        assert!(store.load().data.is_none());
        store.save(&vec![0x5A; 8192]).expect("save");
        let loaded = store.load();
        assert_eq!(loaded.data, Some(vec![0x5A; 8192]));
        assert!(loaded.warning.is_none());

        let other = BatteryStore::new(&root, &identity(false), 8192);
        assert!(other.load().data.is_none(), "different ROM identity");

        assert!(matches!(
            store.save(&[0; 100]),
            Err(Error::BatterySize { .. })
        ));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn corrupt_primary_falls_back_to_backup() {
        let root = temp_root("backup");
        let store = BatteryStore::new(&root, &identity(true), 32);
        store.save(&[1; 32]).expect("save1");
        store.save(&[2; 32]).expect("save2");
        assert_eq!(store.load().data, Some(vec![2; 32]));
        let backup = store.path().with_extension("srm.bak");
        assert_eq!(std::fs::read(&backup).expect("backup"), {
            let mut expected = Vec::new();
            expected.extend_from_slice(&BATTERY_MAGIC);
            expected.extend_from_slice(&BATTERY_VERSION.to_le_bytes());
            expected.extend_from_slice(&0u16.to_le_bytes());
            expected.extend_from_slice(&store.sha256);
            expected.extend_from_slice(&32u32.to_le_bytes());
            expected.extend_from_slice(&[1; 32]);
            let checksum = Sha256::digest(&expected);
            expected.extend_from_slice(&checksum);
            expected
        });
        std::fs::write(store.path(), b"truncated").expect("corrupt");
        let loaded = store.load();
        assert_eq!(loaded.data, Some(vec![1; 32]));
        assert!(loaded.warning.unwrap_or_default().contains("backup"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn oversized_battery_file_is_rejected_before_allocation() {
        let root = temp_root("oversized");
        let store = BatteryStore::new(&root, &identity(true), 32);
        std::fs::create_dir_all(store.path().parent().expect("parent")).expect("dirs");
        let limit = battery_file_limit(32);
        let file = std::fs::File::create(store.path()).expect("create");
        file.set_len((limit + 1) as u64).expect("sparse size");
        drop(file);

        let loaded = store.load();
        assert!(loaded.data.is_none());
        assert!(loaded.warning.unwrap_or_default().contains("too large"));
        assert!(
            store.save(&[1; 32]).is_err(),
            "oversized primary must not be replaced"
        );
        assert_eq!(
            std::fs::metadata(store.path()).expect("metadata").len(),
            (limit + 1) as u64
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn saver_acknowledges_failures_so_the_worker_can_retry() {
        let root = temp_root("saver-ack");
        let store = BatteryStore::new(&root, &identity(true), 32);
        let dir = store.path().parent().expect("parent").to_path_buf();
        std::fs::create_dir_all(&dir).expect("dir");
        let mut perms = std::fs::metadata(&dir).expect("meta").permissions();
        std::os::unix::fs::PermissionsExt::set_mode(&mut perms, 0o500);
        std::fs::set_permissions(&dir, perms).expect("chmod");

        let mut saver = BatterySaver::spawn(store.clone()).expect("writer starts");
        assert!(saver.queue(vec![1; 32]));
        let failure = loop {
            if let Some(result) = saver.drain_acks().into_iter().next() {
                break result;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        assert!(failure.is_err(), "read-only directory must fail");

        let mut perms = std::fs::metadata(&dir).expect("meta").permissions();
        std::os::unix::fs::PermissionsExt::set_mode(&mut perms, 0o700);
        std::fs::set_permissions(&dir, perms).expect("chmod back");
        assert!(saver.queue(vec![2; 32]));
        let success = loop {
            if let Some(result) = saver.drain_acks().into_iter().next() {
                break result;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        assert!(success.is_ok(), "retry must succeed: {success:?}");
        assert_eq!(store.load().data, Some(vec![2; 32]));
        saver.finish(None);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn failed_write_preserves_the_previous_file() {
        let root = temp_root("readonly");
        let store = BatteryStore::new(&root, &identity(true), 32);
        store.save(&[7; 32]).expect("save");
        let battery_dir = store.path().parent().expect("parent").to_path_buf();
        let mut perms = std::fs::metadata(&battery_dir).expect("meta").permissions();
        std::os::unix::fs::PermissionsExt::set_mode(&mut perms, 0o500);
        std::fs::set_permissions(&battery_dir, perms.clone()).expect("chmod");
        assert!(store.save(&[8; 32]).is_err(), "write must fail");
        let mut perms = std::fs::metadata(&battery_dir).expect("meta").permissions();
        std::os::unix::fs::PermissionsExt::set_mode(&mut perms, 0o700);
        std::fs::set_permissions(&battery_dir, perms).expect("chmod back");
        assert_eq!(store.load().data, Some(vec![7; 32]));
        let _ = std::fs::remove_dir_all(root);
    }
}
