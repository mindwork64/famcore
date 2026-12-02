# ADR-004: Battery saves, save-state container and slot policy

- **Status:** Accepted for Milestone 2
- **Date:** 2026-12-01
- **Related:** specification §4.7, §6.1–6.5, §15 (ADR-007/ADR-009)

## Context

FamCore must keep battery-backed cartridge RAM and full save states as separate, durable data
stores. The emulation core must remain filesystem-free, and malformed or foreign files must never
be copied into a live machine. The pinned `tetanes-core` state bytes are an implementation detail;
FamCore needs its own versioned container, identity checks, slots and a separate auto-resume file.

## Decision

Add `famcore-persistence`, a byte/path-oriented crate with no engine, GUI, audio or wall-clock
service dependency. It owns:

1. **ROM identity.** `identify_rom` computes SHA-256 over the exact ROM bytes and reads the
   iNES/NES 2.0 mapper, submapper and battery flag. Filenames and paths are never identity.
2. **Battery files** (`battery/<sha256>.srm`). A header carries magic, version, ROM SHA-256, exact
   payload length and a SHA-256 checksum. Loading validates the length against the machine's
   current battery size before `set_battery_ram` is called. Corrupt primaries fall back to `.bak`
   with a warning; malformed data is never returned.
3. **Save-state container** (`states/<sha256>/slot-N.fcs`, `auto.fcs`). Chunked and explicitly
   versioned; see [save-state-format.md](../save-state-format.md).
4. **Atomic replacement** in the same directory (unique temp file, write, `sync_all`, rename,
   directory sync). A previous valid file is copied to `.bak` before a numbered slot is replaced;
   a failed backup or write leaves the last good file intact.
5. **Ten numbered slots plus a separate auto-resume file.** Auto-resume is opt-in
   (`--auto-resume`, default off), saved only on graceful shutdown, and loaded only for the same
   ROM SHA-256 and region. It never writes a numbered slot.
6. **Battery writer thread.** The emulation thread compares battery contents every 300 frames
   (~5 s) and on shutdown, skips unchanged images, and queues copies to a dedicated writer. The
   audio callback is never involved in filesystem work.

## Save-state compatibility

`STATE_VERSION = 1`, magic `FCSTATE\0`, core compatibility string `tetanes-core=1.0.0`. Decoding
validates magic, version, checksum, ROM SHA-256, core compatibility, region, slot, chunk count,
chunk lengths, preview bounds and trailing bytes before returning any state to the worker. Unknown
**optional** chunk ids are skipped only after their length is bounds-checked; unknown mandatory
flags and future versions are rejected. A migration is written only when every field of the old
version is understood and tested; no cross-core compatibility is claimed.

## Audio and save states

`tetanes-core 1.0.0` skips its band-limited audio synth state in save states. To make post-restore
audio deterministic, `famcore-core` resets the host audio filter immediately before serializing
and retunes the rebuilt synth immediately after restoring. This affects host filtering only; APU
channel state and emulated timing are untouched. The trade-off is a possible audio-filter transient
at the moment of saving.

## Consequences

- Battery and state files are self-describing and reject corruption, truncation, wrong size,
  foreign ROMs and incompatible cores.
- Numbered slots and auto-resume cannot overwrite each other.
- A crash cannot rewrite a numbered slot; auto-resume is only produced on graceful close.
- State files do not compress; compression is deferred until measured (specification §6.3).
- Cross-core state migration remains future work.
