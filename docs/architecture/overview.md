# Architecture overview

Last updated: 2026-12-01 (Milestone 0).

## Dependency direction

```text
future famcore-app / famcore-frontend / famcore-renderer / famcore-audio
        │
        ▼
   famcore-core  ──►  tetanes-core (pinned =1.0.0)
        │
        ▼
   (no host services: no filesystem, window, GPU or audio device)
```

`famcore-core` is the only crate allowed to depend on the emulation engine. It exposes FamCore
types (`Machine`, `Region`, `RomInfo`, `Error`) and byte/`Read`-based operations so the engine can
be replaced behind the boundary without touching product code.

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
`wgpu`, `eframe`, `egui`, `cpal`, `alsa`, `rodio` or `sdl2`. It also fails if `.env` is tracked or
if a GitHub Actions workflow is added.

## Engine facts that shaped the boundary

- Stable API only for now; CPU/PPU/APU/bus internals require the `unstable` feature.
- `Clocked` distinguishes display frames from console frames; `run_frame` requires `Complete`.
- `save_state`/`load_state` are self-describing and validate the cartridge; a rejected load leaves
  the console untouched.
- `frame_buffer` returns RGBA8 at 256×240; the boundary asserts the size at compile time.
