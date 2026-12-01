# Milestone 1 — playable desktop vertical slice

**Status:** implementation task  
**Base:** `main` at `54d65bf3a009fb053d0264b911ac507d50c62247`  
**Working branch:** `milestone-1-egui-vertical-slice`  
**Target Rust:** MSRV 1.88.0 (verified in the constrained VM)

Read the stable prompt in `docs/development/DEEPSEEK-PROMPT-BASE.md`, the authoritative requirements in `docs/specification/FAMCORE-TECHNICAL-SPECIFICATION.md`, and the current architecture/state docs. This task implements only the first playable vertical slice, not the full v1.0 UI or feature set.

## 1. Goal

Produce a launchable Linux desktop binary that demonstrates this complete path:

`keyboard input → FamCore-owned input API → tetanes-core → NTSC frame + audio samples → egui presentation + host audio output`

The app must run a redistributable synthetic/homebrew NROM demo without bundling a commercial ROM. It must also accept an optional raw `.nes` path on the command line for testing real homebrew ROMs. ZIP loading, library management, settings hub, save slots, cheats, debugger, gamepad configuration and polished UI are out of scope.

## 2. Architecture and dependency rules

Add real workspace members (no empty placeholder crates):

- `crates/famcore-audio`: host audio output only; it must not depend on `famcore-core`, egui or the emulator engine.
- `crates/famcore-app`: `famcore-app` executable, egui frontend, orchestration and demo ROM.

The application depends on `famcore-core` and `famcore-audio`. Keep the dependency direction:

`famcore-app → famcore-core → tetanes-core`  
`famcore-app → famcore-audio → CPAL`

Only `famcore-core` may depend on `tetanes-core`. Keep `famcore-core` free of GUI, window-system, GPU, OS-audio, filesystem and wall-clock dependencies. Do not add `tetanes-core` to app/audio crates. Never change emulated timing to follow VSync, an audio callback, the host FPS or a performance target.

### Frontend/backend choice

Use `eframe = 0.37.0` with an exact pin and **only** the `glow`, `default_fonts`, `x11` and `wayland` features needed by the native app; disable default features and do not enable `wgpu`. Explicitly select `eframe::Renderer::Glow`. Use the OpenGL implementation supplied by Mesa; on the legacy VM it should run through `llvmpipe` (software rasterization). Report the actual GL renderer string in the UI/diagnostics. Do not describe this as a pure Rust CPU rasterizer: this is OpenGL on a software Mesa driver. Keep the renderer choice isolated so a true non-GL software backend can be added later if required.

Use `cpal = 0.18.2` for native audio output and a pinned, documented real-time-safe SPSC queue (prefer `rtrb = 0.4.1`) for transfer from the emulation/UI producer to the CPAL callback consumer. Confirm that every selected crate supports Rust 1.88.0 before finalizing the lockfile. CPAL 0.18 requires explicitly starting the stream with `play()`; handle its supported output sample format and channel count correctly. Linux build documentation/CI must list ALSA development headers (`libasound2-dev`) and eframe's required X11/Wayland/OpenGL development packages.

## 3. Core boundary and input

Extend `crates/famcore-core` with a FamCore-owned, stable input type, e.g. `Button::{A, B, Select, Start, Up, Down, Left, Right}`, and a method to set the pressed/released state for Player 1. Map it through the stable `ControlDeck::joypad_mut(Player::One).set_button(JoypadBtn, pressed)` API. Do not expose upstream input types outside `famcore-core`, and do not enable TetaNES's `unstable` feature.

Add tests proving button state affects deterministic emulation output, not merely that the forwarding method can be called. Preserve the current save-state, battery-RAM, ROM-stream and frame-determinism behavior. Add a validated setter for the audio sample rate only if required by the output-device negotiation; reject non-finite, zero or negative values without panicking.

## 4. App behavior

On launch, load the synthetic homebrew NROM demo unless a raw `.nes` path was supplied on the command line. The demo must visibly animate/respond to controller input and must be generated from source or stored as an original homebrew asset with its source; do not include ROM dumps from commercial games.

The first window should provide:

- A dominant 256×240 game view with integer scaling where possible and preserved aspect ratio.
- Clear Play/Pause/Resume controls and a visible running/paused state.
- NTSC region and frame/timing diagnostics.
- Keyboard controls for Player 1: arrows for D-pad, Z/X for B/A, Enter for Start and Right Shift for Select. Key press and release must both be handled. Release all held buttons when focus is lost or the game is paused.
- Actionable ROM load errors and a visible indication when no audio device is available.
- A clean shutdown path that stops audio and the emulation loop.

Do not turn this into the complete product shell. No empty Home/Library/Settings/Tools pages, fake menus, inert controls or placeholder features.

### Frame pacing

Use a host-side monotonic clock only for presentation pacing. Keep the emulation core's frame/cycle timing untouched. A missed repaint may make presentation late; it must never skip emulated cycles or silently advance a variable number of frames to chase VSync. A simple, documented one-frame-per-deadline loop is acceptable for this milestone. Keep the UI responsive and prevent a catch-up spiral. Pause must stop frame production and silence/freeze audio without destroying the machine state; resume continues from the same emulated state.

### Video

Use the RGBA8 framebuffer returned by `Machine::frame_rgba()`. Keep a persistent egui texture and update it only when a new frame is ready. Respect the 256×240 aspect ratio; do not resize or modify the emulated framebuffer. Avoid needless per-frame allocations and do not perform GL calls outside the renderer's valid context.

### Audio and real-time safety

The emulation thread produces samples; the CPAL callback consumes them through a bounded SPSC queue.

The CPAL callback must not allocate, lock a mutex, wait/block, log, perform filesystem access, or call into the emulator. On queue underrun, write silence and increment a cheap atomic counter. On overrun, apply a documented non-blocking drop policy and increment a counter. Handle mono/stereo device channels and the supported CPAL sample formats explicitly. If no output device or supported format exists, the app must continue silently with a clear status instead of crashing. The queue capacity must be fixed and sized/documented (a few hundred milliseconds, not unbounded). Set the emulated APU output sample rate to the negotiated device rate when supported; do not change the console clock or frame timing to synchronize audio. If resampling is needed, keep it host-side and test it separately.

The callback must only touch its consumer endpoint and atomics. The emulation side is the sole producer. Do not share the `Machine` with the audio callback.

## 5. Tests and validation

Add focused automated tests for:

- All eight FamCore Player 1 button mappings and press/release behavior.
- Deterministic demo ROM execution and visible framebuffer changes in response to input.
- Pause/resume preserving machine state.
- Audio queue capacity, order, underrun silence, overrun policy and counters; test the callback's sample conversion without requiring a physical audio device.
- Invalid ROM paths/bytes producing actionable errors.

Required checks on the final commit:

```bash
cargo +1.88.0 fmt --all -- --check
cargo +1.88.0 clippy --workspace --all-targets --all-features -- -D warnings
cargo +1.88.0 test --workspace --all-features
cargo +1.88.0 build --workspace --release
python3 scripts/dependency_inventory.py
```

Also build with the currently installed stable toolchain. Test the GUI manually in the legacy VM with software GL forced:

```bash
LIBGL_ALWAYS_SOFTWARE=1 cargo run --release -p famcore-app -- --demo
```

Then test pause/resume, keyboard press/release, renderer identification, close/shutdown, and (where the VM exposes an audio device) audible output. Record actual results; a VM with no audio device must be reported as such, not counted as an audio playback pass. Capture VM RAM before/after and app RSS. Do not claim physical Core 2 Duo performance: KVM runs on the Ryzen host despite the Core 2 Duo CPUID profile.

## 6. Jenkins and GitHub Checks

Jenkins remains authoritative. Update the Jenkins pipeline so the new workspace members build/test and add any necessary Linux system-package setup to the Jenkins agent provisioning documentation. Do not add GitHub Actions. Verify a Jenkins build on the exact PR head commit and verify that the GitHub App Check Run `Jenkins / famcore` is completed/success on that exact SHA. A local pass is not a Jenkins pass. Do not create synthetic/dummy GitHub Checks or use a PAT fallback.

## 7. Documentation/state

Update `docs/PROJECT_STATE.md`, `docs/architecture/repository_map.md` and `docs/architecture/overview.md` to describe only what is implemented and tested. Update dependency inventory and document the new third-party dependencies and their licenses. Document manual legacy-VM results with the KVM/CPU-performance caveat. Keep physical Core 2 Duo performance marked unverified.

## 8. Workflow and token efficiency

- Work only on `milestone-1-egui-vertical-slice`, created from the stated `main` commit. Do not create another branch unless this one becomes unusable.
- Inspect only relevant files and current crate docs; do not dump the full repository or history.
- Keep `tetanes-core = "=1.0.0"` pinned; do not modify ADR-001's core choice.
- Make the smallest cohesive implementation that satisfies the acceptance criteria. No broad refactors, speculative abstractions, unrelated UI, or extra dependencies without a concrete reason.
- Keep the diff reviewable. Do not hide warnings, weaken CI, skip the MSRV check, add `#[allow]` broadly, or commit build outputs.
- Never access or expose secrets, `.env` values, tokens or private keys.
- Commit and push the implementation to this branch, open one PR to `main`, then request `@codex review`. Do not merge. Fix review findings in the same PR/branch.
- Final report must include status, changed paths, commit SHA, exact test commands/results, Jenkins build URL/result, GitHub Check Run name/conclusion/SHA, VM runtime/audio availability, measured RSS, known limitations and next milestone. Mark anything not verified as unverified.

## Technical references checked for this milestone

- eframe 0.37.0 documentation: https://docs.rs/eframe/0.37.0/eframe/ — eframe defaults to wgpu, but offers an explicit Glow renderer feature; pin Glow and disable wgpu for this target.
- egui/eframe 0.37 changelog: https://github.com/emilk/egui/blob/main/crates/eframe/CHANGELOG.md — 0.37.0 includes a compatibility-profile OpenGL fallback.
- tetanes-core 1.0.0 stable input API: https://docs.rs/tetanes-core/latest/tetanes_core/input/struct.Joypad.html and https://docs.rs/tetanes-core/latest/tetanes_core/input/enum.JoypadBtn.html.
- CPAL 0.18.2: https://docs.rs/cpal/latest/cpal/ — Linux ALSA development headers are required; call `StreamTrait::play()` explicitly after stream creation.
- rtrb 0.4.1: https://docs.rs/rtrb/0.4.1/rtrb/ — fixed-capacity, wait-free SPSC transfer, suitable for a real-time callback boundary.
