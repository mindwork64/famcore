//! FamCore-owned versioned save-state container.

use sha2::{Digest, Sha256};

use crate::{Error, MAX_PREVIEW_HEIGHT, MAX_PREVIEW_WIDTH, Preview};

/// Save-state container magic.
pub const STATE_MAGIC: [u8; 8] = *b"FCSTATE\0";
/// Current container version. Bump only with a documented migration.
pub const STATE_VERSION: u16 = 1;
/// Hard upper bound for an encoded state file.
pub const MAX_STATE_BYTES: usize = 16 * 1024 * 1024;
/// Chunk id carrying the pinned engine's state bytes.
pub const CORE_STATE_CHUNK: u16 = 1;
const PREVIEW_CHUNK: u16 = 2;
const CHECKSUM_LEN: usize = 32;
const MAX_CHUNKS: usize = 16;
const MAX_CORE_COMPAT_LEN: usize = 64;

/// Console region recorded in a save state. Auto is resolved before saving.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StateRegion {
    /// NTSC.
    Ntsc,
    /// PAL.
    Pal,
}

impl StateRegion {
    /// Stable one-byte encoding.
    #[must_use]
    pub const fn as_u8(self) -> u8 {
        match self {
            Self::Ntsc => 0,
            Self::Pal => 1,
        }
    }

    /// Decodes the one-byte region.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Format`] for an unknown value.
    pub fn from_u8(value: u8) -> Result<Self, Error> {
        match value {
            0 => Ok(Self::Ntsc),
            1 => Ok(Self::Pal),
            _ => Err(Error::Format(
                "save state has an unknown region value".to_owned(),
            )),
        }
    }

    /// Display name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ntsc => "NTSC",
            Self::Pal => "PAL",
        }
    }
}

/// Which state file a save targets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotId {
    /// Numbered quick slot 0-9.
    Manual(u8),
    /// The separate auto-resume state.
    Auto,
}

impl SlotId {
    /// One-byte encoding: 0-9, or 0xFF for auto.
    #[must_use]
    pub const fn as_u8(self) -> u8 {
        match self {
            Self::Manual(slot) => slot,
            Self::Auto => 0xFF,
        }
    }

    /// Decodes a slot byte.
    ///
    /// # Errors
    ///
    /// Returns [`Error::InvalidSlot`] for anything other than 0-9 or 0xFF.
    pub fn from_u8(value: u8) -> Result<Self, Error> {
        match value {
            0..=9 => Ok(Self::Manual(value)),
            0xFF => Ok(Self::Auto),
            other => Err(Error::InvalidSlot(other)),
        }
    }

    /// Validates a numbered slot before use.
    ///
    /// # Errors
    ///
    /// Returns [`Error::InvalidSlot`] when the number is above 9.
    pub const fn manual(slot: u8) -> Result<Self, Error> {
        if slot <= 9 {
            Ok(Self::Manual(slot))
        } else {
            Err(Error::InvalidSlot(slot))
        }
    }
}

/// Header metadata copied out of a decoded state without retaining the core bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StateSummary {
    /// Region the state was saved in.
    pub region: StateRegion,
    /// Mapper number from the ROM header.
    pub mapper: u16,
    /// NES 2.0 submapper.
    pub submapper: u8,
    /// Slot identity.
    pub slot: SlotId,
    /// Frame counter at save time.
    pub frame: u64,
    /// Unix timestamp in seconds.
    pub timestamp: u64,
    /// Bounded preview, if present.
    pub preview: Option<Preview>,
}

/// A decoded FamCore save state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveState {
    /// Schema/header metadata.
    pub summary: StateSummary,
    /// SHA-256 of the ROM this state belongs to.
    pub rom_sha256: [u8; 32],
    /// Pinned core compatibility string.
    pub core_compatibility: String,
    /// Opaque bytes from the pinned engine's stable save-state API.
    pub core_state: Vec<u8>,
}

/// Encodes a save state into FamCore's container.
///
/// # Errors
///
/// Returns [`Error::Format`] for an empty core state or invalid metadata, or
/// [`Error::TooLarge`] for a state or preview beyond its bound.
pub fn encode_state(state: &SaveState) -> Result<Vec<u8>, Error> {
    if state.core_state.is_empty() {
        return Err(Error::Format("core save state is empty".to_owned()));
    }
    if state.core_state.len() > MAX_STATE_BYTES {
        return Err(Error::TooLarge {
            what: "core save state",
            size: state.core_state.len(),
            limit: MAX_STATE_BYTES,
        });
    }
    if state.core_compatibility.len() > MAX_CORE_COMPAT_LEN {
        return Err(Error::Format(
            "core compatibility string is too long".to_owned(),
        ));
    }
    if let SlotId::Manual(slot) = state.summary.slot
        && slot > 9
    {
        return Err(Error::InvalidSlot(slot));
    }
    let preview = state.summary.preview.as_ref();
    let (preview_w, preview_h) = preview.map_or((0, 0), |p| (p.width, p.height));
    if let Some(preview) = preview {
        if preview.width == 0 || preview.height == 0 {
            return Err(Error::Format(
                "preview dimensions must be non-zero".to_owned(),
            ));
        }
        if preview.width > MAX_PREVIEW_WIDTH || preview.height > MAX_PREVIEW_HEIGHT {
            return Err(Error::TooLarge {
                what: "preview",
                size: preview.rgba.len(),
                limit: usize::from(MAX_PREVIEW_WIDTH) * usize::from(MAX_PREVIEW_HEIGHT) * 4,
            });
        }
        let expected = usize::from(preview.width) * usize::from(preview.height) * 4;
        if preview.rgba.len() != expected {
            return Err(Error::Format(
                "preview length does not match its dimensions".to_owned(),
            ));
        }
    }

    let mut out = Vec::with_capacity(
        128 + state.core_compatibility.len()
            + state.core_state.len()
            + preview.map_or(0, |p| p.rgba.len())
            + CHECKSUM_LEN,
    );
    out.extend_from_slice(&STATE_MAGIC);
    out.extend_from_slice(&STATE_VERSION.to_le_bytes());
    let flags = u16::from(preview.is_some());
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&(state.core_compatibility.len() as u16).to_le_bytes());
    out.extend_from_slice(state.core_compatibility.as_bytes());
    out.push(state.summary.region.as_u8());
    out.extend_from_slice(&state.summary.mapper.to_le_bytes());
    out.push(state.summary.submapper);
    out.push(state.summary.slot.as_u8());
    out.extend_from_slice(&state.summary.frame.to_le_bytes());
    out.extend_from_slice(&state.summary.timestamp.to_le_bytes());
    out.extend_from_slice(&state.rom_sha256);
    out.extend_from_slice(&preview_w.to_le_bytes());
    out.extend_from_slice(&preview_h.to_le_bytes());
    let chunk_count = if preview.is_some() { 2u16 } else { 1u16 };
    out.extend_from_slice(&chunk_count.to_le_bytes());

    push_chunk(&mut out, CORE_STATE_CHUNK, &state.core_state)?;
    if let Some(preview) = preview {
        push_chunk(&mut out, PREVIEW_CHUNK, &preview.rgba)?;
    }

    if out.len() > MAX_STATE_BYTES {
        return Err(Error::TooLarge {
            what: "save state",
            size: out.len(),
            limit: MAX_STATE_BYTES,
        });
    }
    let checksum = Sha256::digest(&out);
    out.extend_from_slice(&checksum);
    Ok(out)
}

fn push_chunk(out: &mut Vec<u8>, id: u16, data: &[u8]) -> Result<(), Error> {
    let len = u32::try_from(data.len()).map_err(|_| Error::TooLarge {
        what: "state chunk",
        size: data.len(),
        limit: u32::MAX as usize,
    })?;
    out.extend_from_slice(&id.to_le_bytes());
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(data);
    Ok(())
}

/// Decodes and validates a save state.
///
/// Nothing here touches a live machine. Identity and checksum are checked before any bytes are
/// returned for restoration.
///
/// # Errors
///
/// Returns an actionable error for a bad checksum, truncation, unsupported version, ROM/core
/// mismatch, invalid metadata or malformed chunk lengths.
pub fn decode_state(
    bytes: &[u8],
    expected_sha: &[u8; 32],
    expected_core: &str,
) -> Result<SaveState, Error> {
    if bytes.len() < 8 + 2 + 2 + 2 + 1 + 2 + 1 + 1 + 8 + 8 + 32 + 2 + 2 + 2 + CHECKSUM_LEN {
        return Err(Error::Format("save state is truncated".to_owned()));
    }
    if bytes.len() > MAX_STATE_BYTES + CHECKSUM_LEN {
        return Err(Error::TooLarge {
            what: "save state",
            size: bytes.len(),
            limit: MAX_STATE_BYTES + CHECKSUM_LEN,
        });
    }
    let payload_end = bytes.len() - CHECKSUM_LEN;
    let checksum = Sha256::digest(&bytes[..payload_end]);
    if checksum.as_slice() != &bytes[payload_end..] {
        return Err(Error::Format(
            "save state checksum does not match".to_owned(),
        ));
    }
    if bytes[0..8] != STATE_MAGIC {
        return Err(Error::Format("save state magic does not match".to_owned()));
    }
    let mut cursor = Cursor::new(&bytes[..payload_end]);
    cursor.skip(8)?;
    let version = cursor.u16()?;
    if version != STATE_VERSION {
        return Err(Error::UnsupportedVersion(version));
    }
    let flags = cursor.u16()?;
    let compat_len = usize::from(cursor.u16()?);
    if compat_len > MAX_CORE_COMPAT_LEN {
        return Err(Error::Format(
            "core compatibility string is too long".to_owned(),
        ));
    }
    let compatibility = std::str::from_utf8(cursor.take(compat_len)?)
        .map_err(|_| Error::Format("core compatibility string is not UTF-8".to_owned()))?
        .to_owned();
    if compatibility != expected_core {
        return Err(Error::CoreMismatch {
            expected: expected_core.to_owned(),
            found: compatibility,
        });
    }
    let region = StateRegion::from_u8(cursor.u8()?)?;
    let mapper = cursor.u16()?;
    let submapper = cursor.u8()?;
    let slot = SlotId::from_u8(cursor.u8()?)?;
    let frame = cursor.u64()?;
    let timestamp = cursor.u64()?;
    let rom_sha256: [u8; 32] = cursor
        .take(32)?
        .try_into()
        .map_err(|_| Error::Format("ROM hash is truncated".to_owned()))?;
    if &rom_sha256 != expected_sha {
        return Err(Error::RomMismatch);
    }
    let preview_w = cursor.u16()?;
    let preview_h = cursor.u16()?;
    if flags & 1 == 0 && (preview_w != 0 || preview_h != 0) {
        return Err(Error::Format(
            "save state has preview dimensions but no preview flag".to_owned(),
        ));
    }
    let chunk_count = usize::from(cursor.u16()?);
    if chunk_count == 0 || chunk_count > MAX_CHUNKS {
        return Err(Error::Format(format!(
            "save state declares {chunk_count} chunks"
        )));
    }

    let mut core_state: Option<Vec<u8>> = None;
    let mut preview: Option<Preview> = None;
    for _ in 0..chunk_count {
        let id = cursor.u16()?;
        let len = cursor.u32()? as usize;
        let data = cursor.take(len)?;
        match id {
            CORE_STATE_CHUNK => {
                if core_state.is_some() {
                    return Err(Error::Format("duplicate core state chunk".to_owned()));
                }
                if data.is_empty() || data.len() > MAX_STATE_BYTES {
                    return Err(Error::TooLarge {
                        what: "core save state",
                        size: data.len(),
                        limit: MAX_STATE_BYTES,
                    });
                }
                core_state = Some(data.to_vec());
            }
            PREVIEW_CHUNK => {
                if preview.is_some() {
                    return Err(Error::Format("duplicate preview chunk".to_owned()));
                }
                if preview_w == 0
                    || preview_h == 0
                    || preview_w > MAX_PREVIEW_WIDTH
                    || preview_h > MAX_PREVIEW_HEIGHT
                {
                    return Err(Error::Format(
                        "preview chunk dimensions are outside 1..=64x1..=60".to_owned(),
                    ));
                }
                let expected = usize::from(preview_w) * usize::from(preview_h) * 4;
                if data.len() != expected {
                    return Err(Error::Format(
                        "preview chunk does not match its declared dimensions".to_owned(),
                    ));
                }
                preview = Some(Preview::new(preview_w, preview_h, data.to_vec())?);
            }
            _ => {
                // Unknown optional chunk: its declared length was already bounds-checked and
                // consumed, so a future version can add data without breaking this reader.
            }
        }
    }
    if cursor.remaining() != 0 {
        return Err(Error::Format("save state has trailing bytes".to_owned()));
    }
    if flags & !1 != 0 {
        return Err(Error::Format(
            "save state has unknown mandatory flags".to_owned(),
        ));
    }
    if flags & 1 == 0 && preview.is_some() {
        return Err(Error::Format(
            "save state flags do not declare a preview".to_owned(),
        ));
    }
    if flags & 1 == 1 && preview.is_none() {
        return Err(Error::Format(
            "save state declares a missing preview".to_owned(),
        ));
    }
    let core_state =
        core_state.ok_or_else(|| Error::Format("missing core state chunk".to_owned()))?;

    Ok(SaveState {
        summary: StateSummary {
            region,
            mapper,
            submapper,
            slot,
            frame,
            timestamp,
            preview,
        },
        rom_sha256,
        core_compatibility: compatibility,
        core_state,
    })
}

struct Cursor<'a> {
    data: &'a [u8],
    offset: usize,
}

impl<'a> Cursor<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, offset: 0 }
    }

    fn take(&mut self, len: usize) -> Result<&'a [u8], Error> {
        let end = self
            .offset
            .checked_add(len)
            .ok_or_else(|| Error::Format("length overflow".to_owned()))?;
        if end > self.data.len() {
            return Err(Error::Format("save state is truncated".to_owned()));
        }
        let slice = &self.data[self.offset..end];
        self.offset = end;
        Ok(slice)
    }

    fn skip(&mut self, len: usize) -> Result<(), Error> {
        self.take(len).map(|_| ())
    }

    fn u8(&mut self) -> Result<u8, Error> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, Error> {
        let bytes = self.take(2)?;
        Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
    }

    fn u32(&mut self) -> Result<u32, Error> {
        let bytes = self.take(4)?;
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn u64(&mut self) -> Result<u64, Error> {
        let bytes = self.take(8)?;
        Ok(u64::from_le_bytes([
            bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
        ]))
    }

    fn remaining(&self) -> usize {
        self.data.len() - self.offset
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Preview;

    const CORE: &str = "tetanes-core=1.0.0";

    fn state() -> SaveState {
        SaveState {
            summary: StateSummary {
                region: StateRegion::Ntsc,
                mapper: 1,
                submapper: 2,
                slot: SlotId::Manual(3),
                frame: 123_456,
                timestamp: 1_700_000_000,
                preview: Some(Preview::new(2, 2, vec![0x11; 16]).expect("preview")),
            },
            rom_sha256: [0x42; 32],
            core_compatibility: CORE.to_owned(),
            core_state: vec![1, 2, 3, 4, 5],
        }
    }

    fn rechecksum(bytes: &mut [u8]) {
        let end = bytes.len() - CHECKSUM_LEN;
        let checksum = Sha256::digest(&bytes[..end]);
        bytes[end..].copy_from_slice(&checksum);
    }

    #[test]
    fn round_trip_preserves_every_field() {
        let encoded = encode_state(&state()).expect("encode");
        let decoded = decode_state(&encoded, &[0x42; 32], CORE).expect("decode");
        assert_eq!(decoded, state());
        assert_eq!(decoded.summary.region, StateRegion::Ntsc);
        assert_eq!(decoded.summary.slot, SlotId::Manual(3));
        assert_eq!(
            decoded
                .summary
                .preview
                .as_ref()
                .expect("preview")
                .rgba
                .len(),
            16
        );
    }

    #[test]
    fn checksum_and_truncation_are_rejected() {
        let encoded = encode_state(&state()).expect("encode");
        let mut bad = encoded.clone();
        bad[20] ^= 0xFF;
        assert!(decode_state(&bad, &[0x42; 32], CORE).is_err());

        for cut in [0, 1, encoded.len() / 2, encoded.len() - 1] {
            assert!(decode_state(&encoded[..cut], &[0x42; 32], CORE).is_err());
        }
    }

    #[test]
    fn future_version_is_rejected_with_its_number() {
        let mut encoded = encode_state(&state()).expect("encode");
        encoded[8..10].copy_from_slice(&2u16.to_le_bytes());
        rechecksum(&mut encoded);
        assert!(matches!(
            decode_state(&encoded, &[0x42; 32], CORE),
            Err(Error::UnsupportedVersion(2))
        ));
    }

    #[test]
    fn rom_and_core_mismatches_are_rejected() {
        let encoded = encode_state(&state()).expect("encode");
        assert!(matches!(
            decode_state(&encoded, &[0x43; 32], CORE),
            Err(Error::RomMismatch)
        ));
        assert!(matches!(
            decode_state(&encoded, &[0x42; 32], "tetanes-core=0.0.0"),
            Err(Error::CoreMismatch { .. })
        ));
    }

    #[test]
    fn malformed_chunk_lengths_are_rejected() {
        let mut encoded = encode_state(&state()).expect("encode");
        let compat_len = usize::from(u16::from_le_bytes([encoded[12], encoded[13]]));
        let chunk = 8 + 2 + 2 + 2 + compat_len + 1 + 2 + 1 + 1 + 8 + 8 + 32 + 2 + 2 + 2;
        encoded[chunk + 2..chunk + 6].copy_from_slice(&(MAX_STATE_BYTES as u32).to_le_bytes());
        rechecksum(&mut encoded);
        assert!(decode_state(&encoded, &[0x42; 32], CORE).is_err());
    }

    #[test]
    fn invalid_preview_and_slot_are_rejected_at_encode() {
        let mut invalid = state();
        invalid.summary.preview = Some(Preview {
            width: 2,
            height: 2,
            rgba: vec![0; 15],
        });
        assert!(encode_state(&invalid).is_err());

        let mut invalid_slot = state();
        invalid_slot.summary.slot = SlotId::Manual(10);
        assert!(matches!(
            encode_state(&invalid_slot),
            Err(Error::InvalidSlot(10))
        ));
        assert!(SlotId::from_u8(10).is_err());
        assert!(SlotId::from_u8(0xFF).is_ok());
    }

    #[test]
    fn unknown_optional_chunks_are_skipped_after_bounds_checking() {
        let encoded = encode_state(&state()).expect("encode");
        let compat_len = usize::from(u16::from_le_bytes([encoded[12], encoded[13]]));
        let chunk_count_offset = 12 + 2 + compat_len + 1 + 2 + 1 + 1 + 8 + 8 + 32 + 2 + 2;
        let mut payload = encoded[..encoded.len() - CHECKSUM_LEN].to_vec();
        let count =
            u16::from_le_bytes([payload[chunk_count_offset], payload[chunk_count_offset + 1]]) + 1;
        payload[chunk_count_offset..chunk_count_offset + 2].copy_from_slice(&count.to_le_bytes());
        payload.extend_from_slice(&0x7777u16.to_le_bytes());
        payload.extend_from_slice(&4u32.to_le_bytes());
        payload.extend_from_slice(&[9, 8, 7, 6]);
        let checksum = Sha256::digest(&payload);
        payload.extend_from_slice(&checksum);
        let decoded = decode_state(&payload, &[0x42; 32], CORE).expect("unknown chunk skipped");
        assert_eq!(decoded.core_state, vec![1, 2, 3, 4, 5]);
    }

    #[test]
    fn missing_core_state_is_rejected() {
        let mut invalid = state();
        invalid.core_state.clear();
        assert!(encode_state(&invalid).is_err());
    }
}
