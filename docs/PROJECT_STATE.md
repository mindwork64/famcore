# Project state

Last updated: 2026-12-01.

## Milestone

**Milestone 2 — NTSC/PAL machine loop and durable persistence: implemented; VM and Jenkins
verification recorded below after the final head.**

- Base: `main` at `f5c26e16319fb274230dc59f5021d332a7b12d6f`.
- Branch: `milestone-2-machine-persistence`.
- Milestones 0–1 are merged on `main`.

## Implemented

### Region and pacing

- `Region::{Auto, Ntsc, Pal}` is a session property carried from `Session` to `Worker`. Auto uses
  the pinned engine's ROM/game metadata; explicit NTSC/PAL is honoured.
- Dendy is rejected with an actionable error; it is never presented as NTSC or PAL.
- Host deadlines derive from the pinned core's clock geometry: NTSC 16,639,264 ns, PAL
  19,997,209 ns. Emulated timing is unchanged; the worker owns the deadline and VSync is disabled.
- Window and CLI expose Auto/NTSC/PAL, and diagnostics show the resolved region, frame rate and
  per-frame emulation time.

### Battery RAM (`famcore-persistence`)

- ROM identity is SHA-256 over the exact ROM bytes, plus iNES/NES 2.0 mapper/submapper/battery
  metadata. Paths/filenames are never identity.
- `battery/<sha256>.srm` carries magic, version, ROM hash, exact length and a SHA-256 checksum.
  Loading validates the exact expected length before `set_battery_ram`; corrupt primaries fall
  back to `.bak` with a warning, and malformed data is never returned.
- Writes are atomic (same-directory temp file, write, sync, rename, directory sync); the previous
  valid file is retained as `.bak`. A failed write leaves the last good file untouched.
- The emulation thread checks battery contents every 300 frames and on shutdown, skips unchanged
  images, and queues copies to a dedicated writer thread. The CPAL callback never does I/O.

### Save states, slots and auto-resume

- FamCore-owned versioned chunked container (`FCSTATE\0`, version 1) with core compatibility
  `tetanes-core=1.0.0`, region, mapper/submapper, slot, frame counter, Unix timestamp, ROM SHA-256,
  bounded 64×60 preview and SHA-256 checksum. Exact layout:
  [save-state-format.md](architecture/save-state-format.md).
- Decode validates magic, version, checksum, identity, core, region, slot, chunk count/lengths,
  preview bounds and trailing bytes before the machine is touched. Failed loads leave the live
  machine, frame counter, SRAM and input unchanged.
- Ten numbered slots 0–9 with an explicit active slot, Save/Load controls, preview, timestamp,
  frame and region display, and empty/ready/corrupt states. Overwriting a valid slot preserves
  `.bak`; a corrupt primary can fall back to it. Initial slot metadata is scanned by a short-lived
  `famcore-slot-index` background thread and published into the worker cache; the UI creator does
  not synchronously read/checksum the ten files. Per-slot dirty tracking prevents a late scan from
  overwriting a Save/Load result.
- Auto-resume is a separate file, enabled with `--auto-resume` (default off), written only on
  graceful shutdown and loaded only for the same ROM SHA-256 and region. It never writes a slot.
- `Machine::save_state` normalizes the host audio filter and `load_state` retunes the rebuilt
  synth, because `tetanes-core` skips the band-limited synth state. This makes post-restore audio
  deterministic without changing APU or console timing.
- `Machine::clock_instr` is backed by the stable `ControlDeck::clock_instr`; `set_frame_counter`
  restores the container's frame metadata. Mid-frame round-trip tests compare frames and audio.

## Not implemented (out of Milestone 2 scope)

ZIP loading, library, full settings hierarchy, cheats, debugger, gamepad configuration, rewind,
state compression, named states, cross-core migration and unsafe cross-ROM override.

## Verification

Detailed commands/results: [milestone-2-verification.md](development/milestone-2-verification.md)
(to be completed with VM results).

| Gate | Rust 1.88.0 | Current stable |
|---|---|---|
| fmt / clippy `-D warnings` | pass | pass |
| `cargo test --workspace --all-features` | 71 passed | 71 passed |
| `cargo build --workspace --release` | pass | pass |
| `scripts/dependency_inventory.py` | 343 packages | — |

VM smoke: NTSC and PAL both resolved and paced correctly on llvmpipe 4.6; auto-resume restored
frame 122 on the second launch; battery file 8,272 bytes with payload `0x5A`; slot 1 save/load
worked in the GUI; a demo state copied into another ROM's directory was rejected with a SHA-256
mismatch. Full details and screenshots: [milestone-2-verification.md](development/milestone-2-verification.md).

## CI

- Jenkins job `famcore`, GitHub Branch Source, credential `github-app-mindwork64`, check name
  `Jenkins / famcore`, PRs built at the exact head revision.
- Milestone 2 build URL and exact-SHA check are recorded in the pull request. Do not trigger
  Jenkins builds manually.

## Known limitations / risks

- Physical Core 2 Duo performance is unverified; the VM is KVM on Ryzen.
- Save-state compatibility is tied to `tetanes-core=1.0.0`; no migration exists yet.
- Saving resets the host audio filter (possible transient) for deterministic restored audio.
- Battery writes are periodic (~5 s) and on graceful shutdown; a hard crash may lose up to that
  window, while the previous `.bak` remains.
- Auto-resume loading is region- and ROM-identity checked; a region change rejects the state.
- `option-ext` (MPL-2.0) notice obligation remains; no FamCore licence chosen (ADR-011).

## Next milestone

Milestone 3 — frontend, library and settings: Home/library/recent/favorites, menu and overlay,
Simple/Advanced/Developer settings with precedence and search, keyboard/gamepad navigation,
video/audio settings with software fallback, and responsive non-blocking file/state operations.
