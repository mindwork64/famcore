//! ROM content identity and iNES/NES 2.0 header metadata.

use sha2::{Digest, Sha256};

use crate::Error;

/// SHA-256 content identity and verified header metadata for one ROM.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RomIdentity {
    /// SHA-256 of the exact ROM bytes.
    pub sha256: [u8; 32],
    /// iNES/NES 2.0 mapper number.
    pub mapper: u16,
    /// NES 2.0 submapper number (0 for iNES).
    pub submapper: u8,
    /// Whether the header declares battery-backed cartridge RAM.
    pub battery_backed: bool,
}

impl RomIdentity {
    /// Lower-case hexadecimal SHA-256, used in filenames.
    #[must_use]
    pub fn sha256_hex(&self) -> String {
        hex(&self.sha256)
    }
}

/// Computes the SHA-256 of arbitrary bytes.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// Identifies a ROM and reads mapper/submapper/battery metadata from an iNES or NES 2.0 header.
///
/// # Errors
///
/// Returns [`Error::Format`] for a missing/short header, a non-iNES magic, or an iNES/NES 2.0
/// header whose mapper bits cannot be read.
pub fn identify_rom(bytes: &[u8]) -> Result<RomIdentity, Error> {
    if bytes.len() < 16 {
        return Err(Error::Format(format!(
            "ROM is too short for an iNES header ({} bytes)",
            bytes.len()
        )));
    }
    if &bytes[0..4] != b"NES\x1A" {
        return Err(Error::Format(
            "ROM does not start with the iNES magic".to_owned(),
        ));
    }

    let flags6 = bytes[6];
    let flags7 = bytes[7];
    let flags8 = bytes[8];
    let nes2 = flags7 & 0x0C == 0x08;

    let mut mapper = u16::from(flags6 >> 4) | u16::from(flags7 & 0xF0);
    let mut submapper = 0u8;
    if nes2 {
        mapper |= u16::from(flags8 & 0x0F) << 8;
        submapper = flags8 >> 4;
    }

    Ok(RomIdentity {
        sha256: Sha256::digest(bytes).into(),
        mapper,
        submapper,
        battery_backed: flags6 & 0x02 != 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nrom(battery: bool, nes2: bool, mapper: u16, submapper: u8) -> Vec<u8> {
        let mut rom = vec![0u8; 16 + 16 * 1024];
        rom[0..4].copy_from_slice(b"NES\x1A");
        rom[4] = 1;
        rom[5] = 1;
        if battery {
            rom[6] |= 0x02;
        }
        if nes2 {
            rom[7] |= 0x08;
            rom[8] = ((submapper & 0x0F) << 4) | ((mapper >> 8) as u8 & 0x0F);
        }
        rom[6] |= ((mapper & 0x0F) as u8) << 4;
        rom[7] |= (mapper & 0xF0) as u8;
        rom
    }

    #[test]
    fn identity_is_content_not_name() {
        let a = nrom(false, false, 0, 0);
        let mut b = a.clone();
        b[16] ^= 0xFF;
        let ida = identify_rom(&a).expect("valid");
        let idb = identify_rom(&b).expect("valid");
        assert_ne!(ida.sha256, idb.sha256);
        assert_eq!(ida.mapper, 0);
        assert!(!ida.battery_backed);
    }

    #[test]
    fn nes2_mapper_and_submapper_are_read() {
        let identity = identify_rom(&nrom(true, true, 0x123, 3)).expect("valid");
        assert_eq!(identity.mapper, 0x123);
        assert_eq!(identity.submapper, 3);
        assert!(identity.battery_backed);
        assert_eq!(identity.sha256_hex().len(), 64);
    }

    #[test]
    fn malformed_headers_are_rejected() {
        assert!(identify_rom(&[]).is_err());
        assert!(identify_rom(&[0u8; 16]).is_err());
    }
}
