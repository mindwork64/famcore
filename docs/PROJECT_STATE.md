# Project state

Last updated: 2026-12-01.

## Milestone

**Milestone 1 — playable desktop vertical slice: implemented and locally verified.** Jenkins and
the GitHub App check are recorded after the pull-request build.

- Base: `main` at `54d65bf3a009fb053d0264b911ac507d50c62247`.
- Branch: `milestone-1-egui-vertical-slice`.
- M0 (ADR-001, core boundary, Jenkins) is merged on `main`.

## Implemented

- `famcore-core`: FamCore-owned `Button` (A/B/Select/Start/Up/Down/Left/Right), Player 1
  press/release, release-all, button state query and a validated APU sample-rate setter.
- `famcore-audio`: CPAL 0.18.2 output, explicit `play()`, a fixed 250 ms `rtrb` SPSC queue
  (12,000 samples at 48 kHz), mono→all-channels conversion, F32/F64/I8/I16/I32/U8/U16 support,
  underrun silence, newest-sample overrun drop, pause silence and relaxed-atomic counters. No
  dependency on the engine or egui.
- `famcore-app`: eframe 0.33.0 with the Glow renderer, 256×240 integer-scaled view, persistent
  texture, Play/Pause/Resume, visible running state, renderer/GL strings, NTSC/frame/audio
  diagnostics, keyboard input, focus-loss release, actionable ROM errors, silent fallback when no
  audio device exists, `--demo`, optional raw `.nes` path and `--smoke-frames` test aid.
- Synthetic NROM demo generated from source. An NMI handler runs once per vblank, animates one
  palette entry every frame and maps D-pad/scroll, A/B palette, Start backdrop and Select
  greyscale. No third-party ROM or artwork.
- Pacing: a dedicated emulation/audio thread advances one NTSC frame (60.0988 Hz) per monotonic
  deadline and publishes the newest frame; the egui thread presents the latest frame and can skip
  presentation frames. VSync is disabled so a 60.000 Hz display cannot starve the producer.

## Not implemented (out of Milestone 1 scope)

ZIP loading, library, settings hierarchy, save slots, cheats, debugger, gamepad mapping, rewind
and the full v1.0 UI.

## Verification

Detailed commands and outputs: [milestone-1-verification.md](development/milestone-1-verification.md).

| Gate | Rust 1.88.0 | Current stable 1.99.1 |
|---|---|---|
| `cargo fmt --all -- --check` | pass | pass |
| `cargo clippy --workspace --all-targets --all-features -- -D warnings` | pass | pass |
| `cargo test --workspace --all-features` | 31 passed | 31 passed |
| `cargo build --workspace --release` | pass | pass |
| `scripts/dependency_inventory.py` | exit 0, 336 registry packages | — |

Software GL: local Xvfb and the legacy VM both render through Mesa llvmpipe (OpenGL 4.5/4.6
compatibility). The VM GUI was captured at 960×720 with the renderer string in the window.

Legacy VM (`eqvirt`, KVM on the Ryzen host, Core 2 Duo T7700 CPUID profile, 1961 MiB RAM):
600-frame smoke exit 0, RSS 121,300 KiB, audio stream opened at 48 kHz stereo F32; pause froze the
frame at 296 and resume continued to 358. Sustained local test: 12,000 frames in 199.80 s with
startup-dominated underruns (1,046) and zero overruns. **Physical Core 2 Duo performance is
unverified; KVM is not evidence for it.** Audible audio output is unverified.

## CI

- Jenkins: `famcore` multibranch pipeline, GitHub Branch Source, credential
  `github-app-mindwork64`, check name `Jenkins / famcore`, PRs built at the head revision.
- Milestone 1 build URL and exact-SHA check result are recorded in the pull request.
- Jenkins now also checks that `famcore-audio` stays free of the engine/UI, that `famcore-app`
  does not depend on `tetanes-core` directly, and that the release binary runs `--help`.

## Decisions

- **ADR-002:** eframe 0.33.0 (not 0.37.0) because 0.37 declares Rust 1.95 and the mandated MSRV is
  1.88. Glow only, no wgpu.
- **ADR-003:** CPAL + rtrb, bounded 250 ms queue, drop-newest overrun, silence on underrun, no
  allocation/locking/logging in the callback.
- The demo is NMI-driven so input and animation update exactly once per frame during vblank.
- Presentation and production are decoupled: the worker thread owns the machine, pacing and audio,
  and the UI thread never blocks it.
- egui 0.33 exposes only a combined Shift modifier, so either Shift acts as Select; splitting
  left/right requires a newer UI stack and is recorded in ADR-002.

## Open items / risks

- Physical Core 2 Duo performance and memory are unmeasured (VM is KVM).
- Audio underruns occur on the VM when frame production is late; the counter makes it visible.
- No resampling is implemented; the APU is retuned to the device rate, never the console clock.
- The 250 ms queue adds latency; tune only with measurements.
- `option-ext` (MPL-2.0) notice obligation remains; see the dependency inventory.
- FamCore licence is still undecided (ADR-011); no licence file is added.

## Next milestone

Milestone 2 — machine loop and persistence: NTSC/PAL handling, battery RAM with atomic writes,
FamCore-owned versioned save states with slots/previews/auto-resume, and deterministic
mid-frame round-trip tests.
