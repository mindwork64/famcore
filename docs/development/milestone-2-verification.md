# Milestone 2 verification record

Date: 2026-12-01. Branch `milestone-2-machine-persistence`.
Base `main`: `f5c26e16319fb274230dc59f5021d332a7b12d6f`.

Only commands and observations actually performed are recorded. Items not exercised are marked
**unverified**.

## Toolchains

| Toolchain | rustc | cargo |
|---|---|---|
| MSRV | 1.88.0 | 1.88.0 |
| Current stable | 1.99.1 | 1.99.1 |

`cargo +1.88.0` uses a workspace-local `RUSTUP_HOME` because `$HOME` is read-only in this
environment.

## Gates

```bash
cargo +1.88.0 fmt --all -- --check
cargo +1.88.0 clippy --workspace --all-targets --all-features -- -D warnings
cargo +1.88.0 test --workspace --all-features
cargo +1.88.0 build --workspace --release
python3 scripts/dependency_inventory.py
```

Result: all exit 0 on both toolchains. **71 tests pass, 0 failed.**

| Target | Tests |
|---|---:|
| `famcore-app` unit tests (CLI, region, worker, slots, auto-resume, battery, container, preview selection, async slot scan) | 26 |
| `famcore-audio` | 7 |
| `famcore-core` headless smoke | 5 |
| `famcore-core` input boundary | 4 |
| `famcore-core` region/stepping | 4 |
| `famcore-persistence` | 25 |

Dependency inventory: 343 registry packages, all with declared licence expressions. New direct
dependency `sha2 0.11.3` (MIT OR Apache-2.0), MSRV 1.88. `option-ext` MPL-2.0 remains via `dirs`
and is consumed unmodified.

## Automated coverage added

- Region Auto/NTSC/PAL resolution, explicit override, Dendy rejection, exact frame deadlines.
- `clock_instr` does not advance the frame counter; mid-frame raw-state and FamCore-container
  round-trips produce identical subsequent frames and audio.
- State container checksum/truncation/future-version/ROM/core mismatch/malformed chunk/preview
  bounds/slot range; a corrupt container is rejected before touching a machine.
- Battery identity, exact length, checksum, corrupt-primary backup fallback, failed-write
  preservation, overwrite backup, content-addressed path.
- Slot 0–9 and auto-resume separation; auto-resume restored on a second worker start; worker
  save/load slot; startup slot summaries published asynchronously from `famcore-slot-index`;
  per-slot dirty tracking prevents late scan results overwriting Save/Load updates; battery writes
  flushed through the writer thread; PAL worker deadline/region switch.
- CLI parsing for `--region`, `--auto-resume`, `--data-dir`, `--smoke-frames`, and invalid input.

## VM — `eqvirt`

Ubuntu 26.10, 2 vCPU, Intel Core 2 Duo T7700 **CPUID profile**, 1961 MiB RAM, Mesa llvmpipe
`LLVM 22.1.8`, OpenGL 4.6 Core, `LIBGL_ALWAYS_SOFTWARE=1`. **KVM on a Ryzen host; not evidence
for physical Core 2 Duo performance.**

Smoke runs (120 frames each, data root `~/famcore-m2-data`):

| Run | Region | Renderer | RSS | Audio | Notes |
|---|---|---|---:|---|---|
| `--demo` | NTSC | llvmpipe 4.6 | 122,664 KiB | 48 kHz stereo F32 | exit 0 |
| `--demo --region pal` | PAL | llvmpipe 4.6 | 122,996 KiB | 48 kHz stereo F32 | exit 0 |
| `--demo --auto-resume` (1st) | NTSC | llvmpipe 4.6 | 123,016 KiB | 48 kHz stereo F32 | auto file written on close |
| `--demo --auto-resume` (2nd) | NTSC | llvmpipe 4.6 | 106,868 KiB | 48 kHz stereo F32 | `Auto-resume restored (frame 122, NTSC)`; started at frame 123 |
| battery ROM | NTSC | llvmpipe 4.6 | 122,796 KiB | 48 kHz stereo F32 | exit 0 |

- VM RAM before/after the battery run: 509 MiB used both times.
- Battery file: `battery/6c68…e453.srm`, 8,272 bytes, payload byte 0 = `0x5A` (the synthetic
  program's SRAM write), decoded with the expected 8,192-byte length.
- Auto-resume file: `states/25e2…981a90/auto.fcs`, separate from numbered slots.
- GUI (Xvfb inside the VM): slot 1 selected, Save created `slot-1.fcs`, Load reported
  `Loaded slot 1: frame 370, NTSC` with preview/timestamp; region combo switched to PAL and the
  window showed `PAL / 50.0070 Hz` and `19997209 ns/frame`.
- A demo slot copied into the battery ROM's state directory was rejected with
  `Corrupt: save data belongs to a different ROM (SHA-256 mismatch)` and the running machine kept
  producing frames (363 at the time of the screenshot).
- Audible audio output was not verified (remote session; no listening test).

Evidence images:

- [PAL region](evidence/milestone-2-vm-pal.png)
- [Slot 1 loaded](evidence/milestone-2-vm-slot1-loaded.png)
- [ROM mismatch rejected](evidence/milestone-2-vm-rom-mismatch.png)

## Not verified

- Physical Core 2 Duo performance/memory.
- Audible audio, gamepads, long-duration battery/state soak.
- Cross-core migration (intentionally unsupported).
- A hard-crash battery-loss window (periodic flush is ~5 s; `.bak` retention is tested).
- Native AArch64 execution.

## Codex review follow-up

Codex reviewed `80dedb2` and raised four P2 findings, all fixed before the final head:

1. Battery snapshots are now acknowledged by the writer thread; a full queue or failed write
   leaves the image dirty and the next 5 s check retries it. `BatterySaver::drain_acks` is covered
   by a read-only-directory failure/retry test.
2. Writer errors are propagated to the UI-facing error slot from acknowledgements while the
   worker is running, not only during shutdown.
3. `--data-dir`/`--help` no longer require `HOME` or `XDG_DATA_HOME`; the default root is resolved
   only after argument parsing and only when no explicit path was supplied.
4. If an existing primary cannot be read for an unexpected reason, battery and state saves now
   propagate that error instead of replacing a possibly recoverable primary.
5. Battery acknowledgements are drained while paused, so a failed write is reported without
   waiting for play to resume.
6. A successful retry clears the UI-facing battery warning.
7. Selecting another slot refreshes the preview from that slot's own metadata (or clears it).
8. A failure to create the battery writer thread is published as a battery warning instead of
   presenting persistence as active.
9. `--smoke-frames` counts frames for the current invocation, not the auto-resumed total; a
   restored frame count can no longer produce a false successful smoke run.
10. Persistence files are size-checked before `fs::read`, so an oversized corrupt/replaced file
    cannot allocate past the format bound (covered for battery and state files).
11. Slot status is served from a worker-maintained cache; the egui draw path no longer reads and
    checksums state files when the active slot changes.
12. The initial ten-slot scan runs on `famcore-slot-index` after the UI worker is created. Its
    results are published through the worker command channel, and per-slot dirty tracking protects
    a Save/Load completed before the scan result arrives.

The earlier Jenkins PR-5 build #1 failure was a test-only race: it asserted the live frame counter
against the moment after save rather than the slot's recorded frame. The test now pauses before
load and asserts against `SlotStatus::Ready.summary.frame`; it passed repeated local runs.
