# FamCore save-state container, version 1

File magic: `FCSTATE\0` (8 bytes). All integers are little-endian.

## Header

| Offset | Type | Field |
|---|---|---|
| 0 | `[u8;8]` | magic `FCSTATE\0` |
| 8 | `u16` | container version (`1`) |
| 10 | `u16` | flags: bit 0 = preview chunk present |
| 12 | `u16` | core compatibility string length (<= 64) |
| 14 | bytes | core compatibility string (`tetanes-core=1.0.0`) |
| +0 | `u8` | region: 0 NTSC, 1 PAL |
| +1 | `u16` | mapper |
| +3 | `u8` | NES 2.0 submapper |
| +4 | `u8` | slot: 0–9, 0xFF auto-resume |
| +5 | `u64` | FamCore frame counter at save |
| +13 | `u64` | Unix timestamp (seconds) |
| +21 | `[u8;32]` | ROM SHA-256 |
| +53 | `u16` | preview width (0 when absent, <= 64) |
| +55 | `u16` | preview height (0 when absent, <= 60) |
| +57 | `u16` | chunk count (1–16) |
| +59 | chunks | see below |

## Chunks

Each chunk: `u16 id`, `u32 length`, `length` bytes.

| Id | Meaning |
|---|---|
| 1 | Pinned core state (required, exactly one, 1..=16 MiB) |
| 2 | Preview RGBA8, exactly `width * height * 4` bytes (optional, exactly one when flagged) |
| other | Unknown optional chunk; skipped after bounds check |

## Trailer

32-byte SHA-256 over every byte before the trailer.

## Validation order

Magic, version, size bound, checksum, core compatibility, ROM SHA-256, region, slot, chunk count,
chunk lengths, preview dimensions/data, required core chunk, trailing bytes, unknown mandatory
flags. A `famcore-persistence` decoder returns a fully validated `SaveState`; `famcore-core` then
performs its transactional restore. Failure at any stage leaves the live machine unchanged.

## Compatibility policy

- Version 1 is the only version this build writes or reads.
- A future version is rejected with `unsupported save-state container version N`.
- Core state compatibility is the literal string `tetanes-core=1.0.0`; an engine upgrade requires a
  new tested migration or a new container version.
- Unknown optional chunks may be skipped; changing the meaning of existing fields requires a new
  container version.
