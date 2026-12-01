# ADR-002: Desktop shell and renderer for the vertical slice

- **Status:** Accepted for Milestone 1
- **Date:** 2026-12-01
- **Related:** specification §8.1, §9.2, §15 (ADR-002/ADR-003)

## Context

Milestone 1 needs a native Linux window, an egui-based UI and a working OpenGL path on a legacy
software rasteriser. The implementation task asked for `eframe = "=0.37.0"` with Glow only, while
also mandating MSRV 1.88.0 and a build/test gate on Rust 1.88.0.

Those two requirements conflict. crates.io metadata declares:

| eframe | declared `rust-version` |
|---|---|
| 0.33.0 | **1.88** |
| 0.34.0 | 1.92 |
| 0.35.0 | 1.92 |
| 0.36.0 | 1.95 |
| 0.37.0 | **1.95** |
| 0.38.0 | 1.95 |

Cargo refuses to build a package whose `rust-version` is newer than the active compiler, so
eframe 0.37.0 cannot satisfy a Rust 1.88 gate.

## Decision

Use **`eframe = "=0.33.0"`**, the newest release that declares MSRV 1.88:

```toml
eframe = { version = "=0.33.0", default-features = false, features = [
    "default_fonts",
    "glow",
    "wayland",
    "x11",
] }
```

- Explicitly select `eframe::Renderer::Glow`; `wgpu` is not enabled.
- Renderer choice is isolated in `crates/famcore-app/src/main.rs`, so replacing the shell or the
  GL backend does not touch `famcore-core`.
- The UI shows the actual GL renderer and version strings from the live `glow::Context`.
- Mesa's software path is used with `LIBGL_ALWAYS_SOFTWARE=1`; this is OpenGL on llvmpipe, not a
  pure-Rust CPU rasteriser.

## Pacing and VSync

The emulation schedule lives on a dedicated `famcore-emulation` thread. It advances one NTSC
frame per monotonic deadline (1 / 60.0988 Hz = 16,639,267 ns), pushes that frame's APU samples
into the bounded audio queue, and publishes the newest RGBA frame. The egui thread only presents
the latest published frame.

Swap-interval VSync is therefore **disabled**: a 60.000 Hz monitor would otherwise cap the UI
(and, in an earlier single-threaded design, the producer) below 60.0988 Hz and slowly drain the
audio queue. With the producer decoupled, a slow display can skip presentation frames but cannot
slow the console or audio. Presentation pacing is host-only and never changes emulated cycles.

## Consequences

- The workspace compiles and passes all gates on Rust 1.88.0, satisfying the product MSRV.
- The 0.37 compatibility-profile OpenGL fallback is not available; 0.33 Glow works against Mesa
  OpenGL 4.5/4.6 compatibility profiles in both verification environments used here.
- When the owner raises the project MSRV (ADR-010), eframe can be reviewed and upgraded. That is a
  deliberate dependency change, not an incidental bump.
- `eframe 0.33` exposes only a combined shift modifier; the application cannot distinguish left
  from right Shift. Both act as Select until the UI stack exposes separate modifier keys.

## Alternatives

1. **eframe 0.37 + MSRV 1.95** — rejected: directly violates the mandated MSRV and its required
   1.88 gate.
2. **winit + egui_glow without eframe** — more integration code, no product benefit for this
   slice.
3. **wgpu backend** — rejected by the task and a poorer fit for legacy software GL.

## Verification

- `cargo +1.88.0 test --workspace --all-features` and release build (see PROJECT_STATE).
- Local Xvfb + Mesa: `llvmpipe (LLVM 20.1.2, 256 bits)`, OpenGL 4.5 compatibility.
- Legacy VM (`eqvirt`, KVM/Core 2 Duo CPUID profile): `llvmpipe (LLVM 22.1.8, 128 bits)`,
  OpenGL 4.6 compatibility.
