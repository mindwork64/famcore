# ADR-001: Emulation core strategy

- **Status:** Accepted for Milestone 0
- **Date:** 2026-12-01
- **Decision owner:** FamCore repository owner (the agent proposes; the owner approved the audit as Milestone 0 scope)
- **Supersedes:** none
- **Related:** specification §0.1, §8, §15 (ADR-001); implementation brief "Mandatory first task"

## Context

FamCore must provide a cycle-accountable 6502 CPU, PPU, APU, bus/DMA/IRQ behaviour, iNES/NES 2.0
cartridge parsing, NTSC and PAL timing, and the six baseline mappers (NROM, MMC1, UxROM, CNROM,
MMC3, AxROM) before it can be a product. Writing that from scratch is a multi-year accuracy effort
and duplicated work if a mature, permissively licensed Rust core already satisfies the contract.

The specification requires a bounded audit of [`lukexor/tetanes`](https://github.com/lukexor/tetanes)
and its published `tetanes-core` crate, compared against adapting/forking it or writing an
independent core. This ADR records that audit. All facts below were checked on 2026-12-01; anything
not measured is marked **unverified** rather than assumed.

## Decision

**Adopt strategy A: pin `tetanes-core` as the emulation engine and build FamCore's own product
layer around it.**

- Dependency: `tetanes-core = { version = "=1.0.0", default-features = false }`.
- Crate checksum (crates.io): `36cc59c9090c75eb9fe4e80c8e7148143d4a2d2c3139af85627f25da2f46b38b`.
- Upstream `main` at audit time: `f90064aa861fb0bb6e76289393f6173bccf288f9` (2026-11-24).
- Release tag `tetanes-core-v1.0.0` resolves to commit `515b40f50af02a0399aac0efc02f86c80e7bf015`.
- All engine access goes through [`crates/famcore-core`](../repository_map.md), which exposes
  FamCore-owned types. Frontends must not depend on `tetanes-core` directly.
- The stable (default-feature) API is used for Milestone 0. The `unstable` feature is reserved for
  debugger and deep-inspection work in a later milestone and, if enabled, must stay on the exact
  `=1.0.0` pin because upstream explicitly excludes it from semantic versioning.
- No upstream source is copied or vendored. Only the published crate is consumed.
- FamCore retains ownership of: UI/UX, settings, library, ZIP handling, ROM identity, the save-state
  container, battery-save policy, cheat manager/search/watch UX, diagnostics, release packaging and
  the Jenkins pipeline.

## Evidence

### 1. Current release, toolchain and build requirements

| Fact | Value | Source |
|---|---|---|
| Latest stable version | 1.0.0 | crates.io API `/api/v1/crates/tetanes-core` |
| Published | 2026-11-24T19:06:22Z | crates.io API |
| Crate size | 1,027,895 bytes | crates.io API |
| Declared MSRV | 1.88.0 | crate `Cargo.toml` |
| Edition | 2024 | crate `Cargo.toml` |
| Licence expression | `MIT OR Apache-2.0` | crate `Cargo.toml`, crates.io |
| Default features | none | crate `Cargo.toml` |
| Built here with | rustc 1.99.1 / cargo 1.99.1 (stable) | `cargo test` in this repository |

The upstream repository's `rust-toolchain.toml` selects nightly for the **application** workspace;
the published core crate declares stable 1.88.0 and built on stable here. FamCore pins no
`rust-toolchain.toml` yet; the CI environment stage records the actual toolchain (ADR-010 remains
open).

Runtime dependencies are modest and contain no GUI, window-system, GPU or audio-device crate:
`bincode`, `bitflags`, `cfg-if`, `dirs`, `flate2`, `rand`, `rmp-serde`, `serde`, `serde_bytes`,
`thiserror`, `tracing`.

### 2. Headless API and stability

`tetanes-core` publishes a documented stable boundary (crate `README.md`, "Stability"):

- `ControlDeck` plus `Config` and `HeadlessMode` (`NO_AUDIO`, `NO_VIDEO`).
- `ControlDeck::load_rom(name, impl Read)`, `load_rom_path`, `unload_rom`.
- `clock_frame()` → `Clocked`, `clock_seconds`, `run_frame` helpers at deck level.
- `frame_buffer()` (RGBA8), `frame_buffer_raw`, `frame_buffer_into`, `audio_samples()`.
- `save_state` / `load_state`, `sram` / `save_sram` / `load_sram`.
- `add_genie_code`, `add_patch` / `remove_patch` / `patches` for read substitution.
- `joypad_mut`, region and mapper-revision setters.

`ControlDeck` fields are private; the stable API is explicitly the default feature set. CPU, PPU,
APU, bus and mapper internals are `pub` only with the `unstable` feature, which is outside semver.

FamCore's integration test (`crates/famcore-core/tests/headless_smoke.rs`) instantiates the deck
through a FamCore type, loads a synthetic NROM through a `Read`-only adapter, clocks 60 frames,
hashes the framebuffer, round-trips a save state and verifies a rejected state does not move the
console. Five tests pass with no GUI, audio device or filesystem access.

### 3. iNES / NES 2.0 and mapper coverage

- `Cart::from_rom` accepts iNES and NES 2.0; `NesHeader`/`NesVariant` distinguish archaic iNES,
  iNES 0.7, iNES and NES 2.0, including submapper and sized PRG-RAM/CHR-RAM fields.
- The `boards!` registry contains **50 board families**. All specified baseline mappers are present:

| FamCore baseline | Mapper numbers handled | Board |
|---|---|---|
| NROM | 0 | `Nrom` |
| MMC1 | 1, 155 | `Sxrom` |
| UxROM | 2 | `Uxrom` |
| CNROM | 3 | `Cnrom` |
| MMC3 | 4, 76, 88, 95, 118, 119, 154, 206 | `Txrom` plus `Mmc3Multicart` |
| AxROM | 7 | `Axrom` |

Additional coverage includes MMC5, MMC2/MMC4, VRC1/2/3/4/6/7, Namco 163, Sunsoft FME-7 and
others. Submapper selection and mapper revisions (MMC3 rev A/B, BF909) are configurable.

### 4. NTSC/PAL timing and accuracy limits

- `NesRegion` includes `Ntsc`, `Pal`, `Dendy` and `Auto`. An explicit non-`Auto` region is honoured
  on load; `Auto` uses header/game-database detection (verified in `ControlDeck::load_rom`).
- The timing model is region-specific master-clock/phase accounting inside the bus, not a single
  hardcoded CPU:PPU ratio.
- Upstream ships 200 test-fixture files (CPU, PPU, APU, input, mapper, save-state) and tests
  PPU dot/scanline behaviour, MMC3 A12/IRQ, sprite-0 hit, overflow and DMC behaviour.
- **Unverified:** independent cycle-level validation against hardware, and PAL/Dendy accuracy.
  Upstream accuracy claims are not FamCore evidence; the regression suites in Milestone 5 must
  establish them. Dendy is not a v1.0 product claim.

### 5. Save states

- `save_state(writer)` / `load_state(reader)` serialise the whole console; format version is `"4"`
  (`fs::SAVE_VERSION`) and `1.x` releases load states written by 0.16 or later.
- Version-3 fixture tests exist in the crate (some require ROMs not shipped with the crate; see §8).
- A failed load is documented to leave the running console untouched, and transactionality is
  asserted by `failed_state_load_leaves_the_machine_unchanged` in this repository.
- Determinism is asserted by `save_state_round_trip_resumes_identically`.
- Upstream's format is upstream-owned. FamCore's versioned container, ROM identity, slots,
  previews and atomic writes are still FamCore work (Milestone 2/ADR-007).

### 6. Cheat interfaces

- `genie::GenieCode` implements 6/8-character Game Genie encoding and decoding, including the
  compare byte; it round-trips and rejects RAM addresses.
- `patch::Patch` / `Patches` implement general read substitution, including a conditional compare
  byte, and are reachable through the stable `ControlDeck::add_patch`, `remove_patch` and
  `patches` — including addresses below `$8000`, which raw cheats need.
- `wram()` / `wram_mut()` expose work RAM for RAM Search and Memory Watch. The debugger
  (`unstable`) adds breakpoints, access hits, PC history and code maps.
- **Gap:** the crate provides primitives, not a cheat manager, search index, watch list, ordering
  policy or import/export. FamCore owns those (Milestone 4/ADR-008).

### 7. ROM and archive boundary

- `load_rom<S: ToString, F: Read>(&mut self, name: S, rom: &mut F)` accepts any reader. A selected
  ZIP entry can be streamed directly; no path is resolved and nothing is extracted.
- `flate2` is present for save-state compression, not for archive browsing. FamCore's ZIP layer
  (bounded decompression, entry validation, no arbitrary paths) remains entirely FamCore's.
- FamCore's smoke test proves loading works through a `Read`-only adapter.

### 8. Tests, provenance, fuzzing and upstream defects

Upstream test result on the published crate (executed locally, `cargo test --all-features --locked`):

- **655 passed, 4 failed, 0 ignored**, 60.43 s.
- The four failures are `a_v3_bnrom_state_resumes`, `a_v3_mmc1_state_resumes`,
  `a_v3_mmc3_state_resumes`, `a_v3_uxrom_state_resumes`. Each opens
  `../tetanes/assets/roms/*.nes` (assimilate, cheril_the_goddess, blade_buster, data_man_demo),
  which the published core crate does not contain because they are application assets. They are
  missing-fixture failures, not demonstrated emulation defects, but they are **not green** and are
  recorded as such.
- The crate ships ~200 binary test fixtures. Their provenance and redistribution terms are not
  documented per file upstream. FamCore does **not** redistribute them and uses its own synthetic
  fixtures.
- **Unverified:** continuous fuzzing. No fuzz target or overnight corpus evidence was found.
- The embedded `game_db.dat` (CRC/region/mapper metadata) has no separate provenance/licence note
  in the crate. It is data, not ROM content, and is consumed as part of the dependency; FamCore
  should confirm its terms before distributing binaries (see Risks).

### 9. Runtime performance and memory

- A `clock_frame` benchmark harness exists (`benches/clock_frame.rs`).
- **Unverified:** no measurement on Core 2 Duo-class x86_64, 2 GiB RAM or integrated graphics was
  possible in this milestone (no such hardware available). No performance claim is made.
- The crate's own comments describe cache-layout tuning and measured deltas, which indicate active
  performance work but are upstream claims, not FamCore measurements.
- Memory: one frame buffer is 256×240×4 = 245,760 bytes; save-state size varies with the cartridge.
  Peak resident memory on the legacy target is unmeasured.

### 10. Licence and attribution

- Crate declares `MIT OR Apache-2.0`; upstream carries `LICENSE-MIT` (Copyright 2021 Luke
  Petherbridge) and `LICENSE-APACHE`. No `NOTICE` file was found at the repository root.
- Both licences permit commercial and non-commercial use, modification and redistribution provided
  copyright/licence notices are preserved. A fork is permissible.
- A factual inventory of all 61 registry packages in this workspace is generated by
  [`scripts/dependency_inventory.py`](../../../scripts/dependency_inventory.py) into
  [`docs/development/dependency-inventory.md`](../../development/dependency-inventory.md).
  One dependency (`option-ext`, reached through `dirs`) declares **MPL-2.0**, a file-level
  copyleft. It is consumed unmodified as a separate crate, so it does not force FamCore's own
  licence, but its notice must be preserved and any modification of its files must be published.
- **Obligation before release:** ship the MIT and Apache-2.0 texts plus upstream copyright notice
  with binary distributions, and complete ADR-011 (project licence) with the owner.
- **Not done in Milestone 0:** no licence file is added for FamCore itself, by instruction.

## Alternatives considered

### A — Adopt (selected)

Use `tetanes-core` as a dependency under a FamCore-owned product layer.

- **Pros:** immediately covers CPU/PPU/APU/timing/mappers/save states/Game Genie; permissive
  licence; active upstream (1.0.0 released 2026-11-24); stable API is exactly the needed surface;
  small dependency set with no GUI coupling; lets FamCore spend its effort on product quality.
- **Cons:** dependent on upstream for accuracy fixes and MSRV; `unstable` surface is not semver;
  upstream tests are not fully self-contained; the embedded game database's terms need checking.

### B — Adapt/fork

- **Pros:** full control over timing, cheats and API.
- **Cons:** inherits maintenance of a large, fast-moving emulator; must track upstream fixes or
  stagnate; MPL/Apache obligations on modified files; no concrete unmet requirement justifies it
  today. Reconsider only if a requirement cannot be met through the stable or pinned `unstable`
  API without patching.

### C — Independent core

- **Pros:** complete control and a clean product identity.
- **Cons:** duplicates years of hardware work; high risk of accuracy regressions; delays every
  product milestone; no evidence that the dependency is inadequate. Rejected.

## Consequences

### Positive

- Milestone 1 can start from a working, tested machine instead of a CPU skeleton.
- FamCore's differentiators (UI, settings, ZIP, persistence policy, cheat UX, diagnostics,
  Jenkins) stay fully owned by FamCore.
- The `famcore-core` boundary is small enough to replace or fork behind it later.

### Negative and risks

1. **Default configuration is not deterministic.** `Config::default()` sets
   `ram_state: RamState::Random` and `region: NesRegion::Auto`. FamCore sets `RamState::AllZeros`
   and an explicit region in `Machine::new`; any new construction path must do the same or
   determinism tests will fail. This is a real trap for future code.
2. **`unstable` API drift.** Debugger/cheat-depth work must keep `=1.0.0` or re-audit.
3. **Accuracy is upstream's claim until measured.** No hardware validation yet.
4. **Save-state compatibility** is tied to upstream's format version. FamCore's own container,
   ROM identity and migration policy are still required.
5. **Legacy performance unverified.** tetanes-core may exceed the Core 2 Duo budget; this is the
   main technical risk to the product target.
6. **Game database provenance.** `game_db.dat` is embedded in the dependency; confirm its terms
   before shipping binaries.
7. **Missing upstream fixtures.** Four upstream tests cannot run from the published crate. CI for
   FamCore must not claim to run the upstream suite as-is.

## Rollback / reconsideration triggers

Re-open this ADR if any of the following occurs:

- upstream stops maintaining the crate, changes licence, or makes a breaking 2.0 release;
- a required capability (e.g. hardware-accurate PAL, a mapper, deterministic rewind) cannot be met
  through the stable API or a pinned `unstable` API without a fork;
- measured performance on the legacy reference machine misses the full-speed target after
  optimisation;
- a security defect in the dependency cannot be fixed upstream in time;
- the owner chooses a licence incompatible with the dependency set (the inventory must then be
  re-reviewed).

Rollback is contained: replace the implementation behind `crates/famcore-core`; frontends and
product code do not link `tetanes-core`.

## Unverified items (explicit)

- Core 2 Duo-class performance and memory use.
- Independent CPU/PPU/APU timing validation against hardware.
- PAL and Dendy accuracy.
- Fuzzing coverage.
- Full licence text capture for every transitive package (only declared expressions are recorded).
- Redistribution terms of the embedded game database and upstream test fixtures.
