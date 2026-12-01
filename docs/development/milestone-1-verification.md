# Milestone 1 verification record

Date: 2026-12-01. Branch `milestone-1-egui-vertical-slice`.

This record contains only commands actually run and observed results. Anything not exercised is
marked **unverified**.

## Toolchains

| Toolchain | rustc | cargo |
|---|---|---|
| MSRV | 1.88.0 (873a06493) | 1.88.0 |
| Current stable | 1.99.1 (58cf8f9c3) | 1.99.1 |

`cargo +1.88.0` uses a workspace-local `RUSTUP_HOME` because the home directory is read-only in
this environment.

## Gates on Rust 1.88.0

```bash
cargo +1.88.0 fmt --all -- --check
cargo +1.88.0 clippy --workspace --all-targets --all-features -- -D warnings
cargo +1.88.0 test --workspace --all-features
cargo +1.88.0 build --workspace --release
```

Result: all exit 0. Tests: 31 passed, 0 failed.

| Target | Tests |
|---|---:|
| `famcore-app` unit tests (CLI, key map, session, demo, worker) | 15 |
| `famcore-audio` unit tests (queue, overrun, underrun, pause, flush, conversion) | 7 |
| `famcore-core` headless smoke | 5 |
| `famcore-core` input/audio-rate boundary | 4 |

`python3 scripts/dependency_inventory.py` exits 0 and reports 336 registry packages, all with a
declared licence expression.

Smoke status check under Xvfb:

- `famcore --smoke-frames 5 /nonexistent/famcore-missing.nes` prints `FAMCORE_SMOKE failed ...`
  and exits **1**.
- `famcore --demo --smoke-frames 10` prints `FAMCORE_SMOKE ...` and exits **0**.

### New third-party dependencies

| Crate | Version | Licence |
|---|---|---|
| eframe | 0.33.0 | MIT OR Apache-2.0 |
| cpal | 0.18.2 | Apache-2.0 |
| rtrb | 0.4.1 | MIT OR Apache-2.0 |

The full inventory is in [dependency-inventory.md](dependency-inventory.md). It still contains
`option-ext` 0.2.0 (MPL-2.0, reached through `dirs`, consumed unmodified) and `r-efi`
(MIT/Apache-2.0/LGPL-2.1-or-later, UEFI target only, not built on Linux). No GPL dependency is
present in the Linux graph. FamCore's own licence remains undecided and no licence file is added.

## Gates on current stable

Same four commands on rustc 1.99.1; all exit 0 and the same 31 tests pass.

## Sustained pacing and audio queue (owner review)

Single-threaded presentation previously produced exactly one frame per UI update. With VSync and
a 60.000 Hz display this capped production below NTSC 60.0988 Hz and slowly drained the audio
queue. Presentation and production are now decoupled: a dedicated emulation/audio thread owns the
monotonic deadline and the UI only presents the newest frame.

Local Xvfb, 12,000 frames (well beyond the ~150 s drain window cited in review):

```text
FAMCORE_SMOKE frames=12000 updates=11995 ... underruns=1046 overruns=0 rss_kb=129340
elapsed=199.80 s
```

- Expected 12,000 × 16,639,267 ns = 199.67 s, plus ~0.13 s startup: pacing is on target.
- Underruns are startup-dominated and do not grow with session length (600 frames: 165;
  1,200: 782; 12,000: 1,046). Overruns: 0.
- The display skipped 5 of 12,000 published frames; emulation was unaffected.

## Software GL smoke — local Xvfb

```bash
LIBGL_ALWAYS_SOFTWARE=1 ./target/release/famcore --demo --smoke-frames 600
```

with Xvfb and Mesa's EGL vendor file forced:

```text
FAMCORE_SMOKE renderer="llvmpipe (LLVM 20.1.2, 256 bits)"
  gl="4.5 (Core Profile) Mesa 25.2.8-0ubuntu0.24.04.5"
  frames=600 updates=597 rom="FamCore demo (synthetic NROM)" paused=false
  audio="Audio: 48000 Hz, 2 ch, F32" rate=48000 underruns=165 overruns=0 rss_kb=129436
```

## Legacy VM — `eqvirt`

Host facts reported by the VM: Ubuntu 26.10, Linux 7.3.0-11-generic x86_64, 2 vCPU, Intel Core 2
Duo T7700 CPUID profile, 1961 MiB RAM. **KVM guest on the Ryzen host; this is not physical Core 2
Duo hardware and proves nothing about physical legacy performance.**

GL: `llvmpipe (LLVM 22.1.8, 128 bits)`, OpenGL `4.6 (Core Profile) Mesa 26.2.4-1ubuntu1`, with
`LIBGL_ALWAYS_SOFTWARE=1`.

### Headless smoke

Final worker-thread binary copied to the VM and run against its X server:

```text
FAMCORE_SMOKE renderer="llvmpipe (LLVM 22.1.8, 128 bits)"
  gl="4.6 (Core Profile) Mesa 26.2.4-1ubuntu1"
  frames=600 updates=563 rom="FamCore demo (synthetic NROM)" paused=false
  audio="Audio: 48000 Hz, 2 ch, F32" rate=48000 underruns=2772 overruns=0 rss_kb=121300
```

- Exit status: 0. The window closed through `ViewportCommand::Close`.
- VM RAM before: 509 MiB used; after: 509 MiB used.
- App RSS: 121,300 KiB ≈ 118 MiB.
- The display skipped 37 of 600 published frames (`updates=563`); emulation and audio production
  were unaffected.
- Audio device: CPAL opened Intel HDA at 48 kHz, stereo F32. **Audible output was not verified**
  (remote session; no listening test).

### GUI interaction (Xvfb inside the VM)

Because the VM's lightdm session was locked and its password is not available, the GUI was run on
a private `:99` Xvfb display *inside the VM*, still using the VM's Mesa llvmpipe. Screenshots were
taken with `xwd` and input driven with `xdotool`.

- Running state: NTSC 60.0988 Hz, queue 12000, audio 48 kHz/stereo.
- Click Pause: label changes to **Resume**, state **Paused**, frame freezes at **296**.
- Click Resume: state **Running**, frame advances to **358** — resume continues from the paused
  state rather than restarting.
- Key `X` (A button) press/release was delivered to the window; unit tests independently prove all
  eight mappings change deterministic output.

Evidence images:

- [running](evidence/milestone-1-vm-running.png)
- [paused](evidence/milestone-1-vm-paused.png)

### Not verified on the VM

- Physical Core 2 Duo performance (the VM is KVM on a Ryzen host).
- Audible audio output.
- Gamepad input.
- Long-duration stability beyond the smoke and interaction runs above.
