# Milestone 2 — machine loop and durable persistence

**Status:** implementation task
**Base:** `main` at `f5c26e16319fb274230dc59f5021d332a7b12d6f` (Milestone 1 merge)
**Branch:** `milestone-2-machine-persistence`
**Source contract:** GitHub Issue #4
**Target Rust:** MSRV 1.88.0

Read `README.md`, `docs/PROJECT_STATE.md`, the technical specification (especially §4.3, §4.7,
§6), ADR-001..003, and the current core/session/worker code before changing anything. Issue #4 is
the acceptance contract; this brief records how the implementation maps to it.

## 1. Region-aware machine loop

- `famcore_core::Region` becomes `Auto | Ntsc | Pal`. Dendy is not a product mode: a ROM that
  resolves to Dendy is rejected with an actionable error, never treated as NTSC or PAL.
- `Machine` records both the requested region and the resolved region. Auto uses the pinned
  engine's ROM/game metadata; explicit NTSC/PAL is honoured.
- Host frame deadlines derive from the pinned core's verified clock geometry:
  - NTSC: PPU clock `21_477_272 / 4` Hz, 262 scanlines × 341 dots, one dot skipped on odd
    rendered frames → **16,639,264 ns** (60.0988 Hz).
  - PAL: PPU clock `26_601_712 / 5` Hz, 312 scanlines × 341 dots → **19,997,209 ns**
    (50.0070 Hz).
  Sources: `tetanes-core 1.0.0` `src/cpu.rs` master clocks and `src/ppu.rs` frame geometry.
  These constants are host presentation pacing only; emulated timing is the engine's.
- `Session` and `Worker` carry the resolved region and use its deadline. The app displays the
  resolved region and frame rate, and offers a small Auto/NTSC/PAL control and CLI `--region`.

## 2. Battery-backed cartridge RAM

- New `crates/famcore-persistence` (no `tetanes-core`, egui, eframe, CPAL, or core dependency).
- `identify_rom(bytes)` returns SHA-256 of the exact ROM bytes plus iNES/NES 2.0 mapper,
  submapper and battery metadata. Identity is content, never path or filename.
- Data root: `$XDG_DATA_HOME/famcore` or `$HOME/.local/share/famcore` (documented in README).
  Layout: `battery/<sha256>.srm`, `states/<sha256>/slot-N.fcs`, `states/<sha256>/auto.fcs`.
- Battery file: magic, version, ROM SHA-256, exact data length, payload and SHA-256 checksum.
  Load only when the cartridge is battery-backed and the payload length equals the machine's
  current battery length. Corrupt/truncated/wrong-size primary falls back to `.bak` with a
  warning; never pass bad data to `Machine::set_battery_ram`.
- Writes are atomic: unique temporary file in the same directory, write, sync, rename; the
  previous good file is copied to `.bak` before replacement. Temporary files are removed on
  failure and never replace the last good file before success.
- The emulation thread checks battery contents every 300 frames (~5 s) and on shutdown, skips
  unchanged images, and hands copies to a dedicated saver thread so frame production does not
  perform filesystem I/O.

## 3. FamCore save-state container

- `famcore-persistence::state` owns a versioned, chunked format. No raw Rust struct memory and no
  upstream format exposed as FamCore's file format.
- Header: magic `FCSTATE\0`, version `1`, flags, core compatibility string
  (`tetanes-core=1.0.0`), region, mapper, submapper, slot identity (0–9 or auto), saved frame,
  Unix timestamp, ROM SHA-256, preview dimensions/length, chunk count, SHA-256 checksum.
- Chunks: `1` core state (required, exactly one), `2` bounded RGBA preview (optional), unknown
  chunk IDs are skipped only when their declared length is valid. All lengths are bounds-checked.
- Decode validates magic, version, checksum, identity, core compatibility, region, slot, chunk
  structure and preview bounds before the machine is touched. Future versions, truncation,
  checksum mismatch, ROM mismatch and malformed lengths are actionable errors.
- Transactional load: decode and identity validation first, then `Machine::load_state` (which is
  transactional), then restore the FamCore frame counter from metadata. Any failure leaves the
  running machine, frame counter, SRAM and input unchanged.

## 4. Slots, previews and auto-resume

- Ten numbered slots 0–9 per ROM, plus a separate auto-resume file. Active slot is visible in the
  window and changeable with a minimal control; Save/Load act on it.
- Initial summaries for all ten slots are scanned by a short-lived background thread after worker
  creation and published through the worker command channel. `Worker::spawn` does not synchronously
  read/checksum slot files on the eframe UI startup path. Per-slot dirty tracking protects Save/Load
  updates from a scan result that arrives later; slots remain unresolved in the UI until published.
- Each save stores a bounded 64×60 RGBA preview, timestamp, slot, resolved region and frame
  count. Empty, ready and corrupt slot states are distinct in the UI.
- Overwriting a populated slot first preserves the previous file as `.bak`; a failed write never
  destroys it. Loading a corrupt primary falls back to `.bak` with a warning.
- Auto-resume is opt-in with `--auto-resume` (default off), stored separately, written only on a
  graceful close, and loaded only for the same ROM SHA-256. The UI states when it was restored.
  A crash never touches numbered slots.

## 5. Mid-frame determinism

- Add `Machine::clock_instr()` backed by the stable `ControlDeck::clock_instr()` (no `unstable`).
- Add `Machine::set_frame_counter()` so a restored container's frame count is authoritative.
- Tests step into a frame, save, restore into a second machine with the same ROM, and compare the
  following frames and audio samples byte-for-byte.
- Keep and extend failed-load atomicity tests for checksum, truncation, ROM mismatch, unsupported
  version and malformed chunk lengths.

## 6. Boundaries and non-goals

- Only `famcore-core` depends on `tetanes-core`. `famcore-core` has no filesystem, GUI, host
  audio or wall-clock dependencies. The persistence crate has no UI/engine/audio dependency.
- No filesystem, locks, allocation or logging in the CPAL callback; no emulated timing change
  for FPS/VSync/audio/benchmarks.
- Out of scope: ZIP, library, settings hierarchy, cheats, debugger, gamepad, rewind, compression,
  unsafe cross-ROM override, named-state manager.

## 7. Verification

Focused first, then:

```bash
cargo +1.88.0 fmt --all -- --check
cargo +1.88.0 clippy --workspace --all-targets --all-features -- -D warnings
cargo +1.88.0 test --workspace --all-features
cargo +1.88.0 build --workspace --release
python3 scripts/dependency_inventory.py
```

Repeat the Rust gates on current stable. Add tests for region selection/override/Dendy rejection,
deadlines, battery identity/size/corruption/atomic-write failure/backup, container
version/checksum/chunk bounds/preview bounds, slot indexing, auto-resume isolation, mid-frame
determinism, and transactional failure. Manually verify NTSC and PAL, slot save/load/switch,
restart plus auto-resume, mismatched ROM, and battery data with a synthetic battery-backed ROM on
the legacy VM; record RAM/RSS, renderer and audio observations. KVM on Ryzen is not physical Core 2
Duo evidence.

Jenkins must build the exact PR head and publish a completed/success `Jenkins / famcore` check for
that SHA. Do not start Jenkins builds manually; let normal PR discovery run. Do not merge.

## Implementation outcome (2026-12-01)

- Region Auto/NTSC/PAL, Dendy rejection, exact NTSC/PAL host deadlines and a region-aware worker.
- `crates/famcore-persistence` with SHA-256 ROM identity, checksummed battery files, atomic writes,
  `.bak` retention, the versioned chunked save-state container and slot/auto-resume storage.
- Ten numbered slots with active-slot control, preview/timestamp/frame/region display and
  empty/ready/corrupt states; opt-in auto-resume separate from numbered slots. Startup slot
  metadata loads on `famcore-slot-index`, independently of the UI creator and emulation thread.
- Mid-frame `clock_instr()` container round-trips compare frames and audio; failed loads are
  transactional.
- Verification: 71 tests pass on Rust 1.88.0 and current stable; VM NTSC/PAL, slot save/load,
  auto-resume, battery payload and ROM-mismatch rejection recorded in
  `docs/development/milestone-2-verification.md`.
