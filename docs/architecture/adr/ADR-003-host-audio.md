# ADR-003: Host audio output and the real-time boundary

- **Status:** Accepted for Milestone 1
- **Date:** 2026-12-01
- **Related:** specification §8.5, §9.4, §15 (ADR-004)

## Context

The desktop slice must play APU output without letting the audio device influence emulated
timing, and without allocation, locking, I/O or logging in the real-time callback. The task
specified CPAL 0.18.2 and a documented SPSC queue, preferring rtrb 0.4.1.

## Decision

- `famcore-audio` is a standalone crate: it depends only on `cpal`, `rtrb` and `thiserror`. It
  must not depend on `famcore-core`, the engine, or egui.
- CPAL 0.18.2 opens the default output device; the stream is explicitly started with
  `StreamTrait::play()`.
- A `rtrb::RingBuffer<f32>` transfers **mono** samples from the UI/emulation thread (sole
  producer) to the CPAL callback (sole consumer).
- Capacity is 250 ms at the negotiated rate, clamped to at least 1024 samples (12,000 samples at
  48 kHz). The queue is allocated once when the stream is built.
- The callback converts mono to every device channel and supports `F32`, `F64`, `I8`, `I16`,
  `I32`, `U8` and `U16`. Other formats are rejected before the stream starts; the app then runs
  silently with a visible status.
- Overrun policy: drop the newest sample when the queue is full and count it. Underrun policy:
  write silence for the missing frame and count it. Pause writes silence without counting
  underruns and requests a one-shot queue flush so resuming does not replay samples that were
  produced before the pause.
- Counters are relaxed atomics; the UI reads a snapshot. The callback never touches the
  `Machine`, the filesystem, a mutex, or a logger.
- The APU output rate is set from the negotiated device rate after the machine is created. This
  changes sample production only; the console clock and NTSC frame timing are untouched. No
  resampling is implemented in this milestone (device rates are accepted directly).

## Consequences

- Audio failure (no device, no default config, unsupported format) is non-fatal: the session runs
  silently and reports the reason.
- If the device rate differs from 44.1/48 kHz, the APU is retuned; pitch is correct because the
  console clock is unchanged.
- A host that cannot keep the queue fed will underrun audibly; the counter makes it visible
  instead of hiding it.
- Resampling and device hot-plug remain future work.

## Verification

- Unit tests cover capacity, ordering, overrun drops, underrun silence, pause silence, pause
  flush, channel duplication and integer conversion without requiring a device.
- The VM exposes an Intel HDA playback device; the manual run records whether audio was audible
  or only enumerated.
