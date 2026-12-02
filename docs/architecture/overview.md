# Architecture overview

Last updated: 2026-12-01 (Milestone 0).

## Dependency direction

```text
famcore-app (eframe/Glow, region/slot UI, worker orchestration)
   ├──► famcore-core        ──► tetanes-core (pinned =1.0.0)
   ├──► famcore-audio       ──► CPAL + rtrb
   └──► famcore-persistence ──► sha2 (no engine/UI/audio dependency)
```

`famcore-core` is the only crate allowed to depend on the emulation engine. It exposes FamCore
types (`Machine`, `Region`, `Button`, `RomInfo`, `Error`) and byte/`Read`-based operations so the
engine can be replaced behind the boundary without touching product code.

`famcore-audio` owns the host audio device and the bounded SPSC queue. It does not depend on the
engine, the UI or `famcore-core`. `famcore-persistence` owns ROM identity (SHA-256), battery files,
the versioned state container and slot/auto-resume storage; it has no engine, GUI or audio
dependency. `famcore-app` owns the window, input mapping, region/slot controls and orchestration;
it reaches the engine only through `famcore-core`.

## Boundary rules

1. **Virtual time is owned by the core.** Nothing in `famcore-core` reads or writes host time.
   Frontends pace presentation and audio against wall-clock time only.
2. **Determinism is explicit.** `Machine::new` fixes `RamState::AllZeros` and an explicit region.
   Constructing a deck with `Config::default()` would randomise work RAM and auto-detect the
   region; that is an upstream default, not a FamCore default.
3. **No host I/O in the core.** Battery files, save-state files, configuration and archives belong
   to later FamCore layers. The engine is configured with `sram_dir = None`.
4. **Streams, not paths.** ROMs enter through `Machine::load_rom(name, &mut impl Read)`, which is
   the ZIP-entry boundary and avoids temporary extraction.
5. **Presentation never computes emulated state.** `frame_rgba()` returns the engine's completed
   frame; a renderer may scale or filter it for display but not produce PPU state.
6. **Cheats are patches.** Raw and Game Genie cheats use the engine's read-substitution API; cheat
   ordering/search/watch policy is FamCore's, not the engine's.
7. **Persistence is two systems.** Battery RAM (`battery_ram`) and save states (`save_state`) are
   separate API surfaces and will be separate FamCore data stores.

## Enforcement

`Jenkinsfile` runs `cargo tree -p famcore-core` and fails if the core boundary pulls in `winit`,
`wgpu`, `eframe`, `egui`, `cpal`, `alsa`, `rodio` or `sdl2`. It also fails if `famcore-audio`
pulls in the engine/UI (`famcore-core`, `tetanes-core`, `egui`, `eframe`, `winit`), if
`famcore-app` names `tetanes-core` as a direct dependency, if `.env` is tracked, or if a GitHub
Actions workflow is added.

## Presentation and audio rules

- A dedicated emulation/audio thread owns virtual time and produces one NTSC frame per monotonic
  deadline; the UI presents the newest frame and may skip presentation frames.
- Swap-interval VSync is disabled so a 60.000 Hz display cannot cap the 60.0988 Hz producer.
- The framebuffer is uploaded to one persistent egui texture only when a frame completes.
- Audio samples cross a fixed 250 ms `rtrb` queue; the callback converts and writes only, and a
  full queue drops the newest samples while an empty one writes silence.
- Region is a session property: Auto resolves from ROM metadata, explicit NTSC/PAL overrides it,
  and Dendy is rejected. The worker derives its deadline from the resolved region.
- Battery and save states are separate stores, both keyed by ROM SHA-256. Numbered slots 0–9 and
  the opt-in auto-resume file cannot overwrite each other; writes are atomic with `.bak` retention.
- Pause stops frame production, releases all inputs and silences audio without destroying state.

## Engine facts that shaped the boundary

- Stable API only for now; CPU/PPU/APU/bus internals require the `unstable` feature.
- `Clocked` distinguishes display frames from console frames; `run_frame` requires `Complete`.
- `save_state`/`load_state` are self-describing and validate the cartridge; a rejected load leaves
  the console untouched.
- `frame_buffer` returns RGBA8 at 256×240; the boundary asserts the size at compile time.
