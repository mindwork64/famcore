# FamCore

**FamCore** is a planned open-source Famicom / Nintendo Entertainment System emulator, written in Rust.

The project targets Linux first (x86_64 and AArch64), with NTSC and PAL as first-class regions. Its product goals include high emulation accuracy, an accessible interface for new players, extensive controls for experienced emulator users, and adaptive host-side performance for both legacy and modern hardware.

## Project status

Milestone 2 is implemented: NTSC/PAL/Auto region selection, region-specific host pacing, durable
battery-backed cartridge RAM, FamCore-owned versioned save states, ten numbered slots with
previews/backups and an opt-in auto-resume file. The egui window still runs the synthetic demo or
a raw `.nes` file. ZIP loading, the game library, the full settings system, cheats and the debugger
remain unimplemented. Current facts and the next milestone are in
[PROJECT_STATE.md](docs/PROJECT_STATE.md).

## Project documentation

- [Technical specification v0.2](docs/specification/FAMCORE-TECHNICAL-SPECIFICATION.md)
- [DeepSeek API implementation brief](docs/development/DEEPSEEK-IMPLEMENTATION-BRIEF.md)
- [Project state](docs/PROJECT_STATE.md)
- [Architecture overview](docs/architecture/overview.md)
- [ADR-001: core strategy](docs/architecture/adr/ADR-001-core-strategy.md)
- [Local Jenkins CI](docs/development/jenkins.md)

## Building and testing

Requires stable Rust 1.88 or newer (MSRV 1.88.0). On Debian/Ubuntu the native build needs:

```bash
sudo apt install build-essential pkg-config libasound2-dev \
  libx11-dev libxcursor-dev libxrandr-dev libxi-dev \
  libgl1-mesa-dev libegl1-mesa-dev libwayland-dev libxkbcommon-dev
```

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
cargo build --workspace --release
```

The tests use a synthetic NROM cartridge assembled in the test files; no third-party ROM or
copyrighted fixture is required.

## Running

```bash
cargo run --release -p famcore-app -- --demo
cargo run --release -p famcore-app -- /path/to/homebrew.nes
cargo run --release -p famcore-app -- --region pal --demo
cargo run --release -p famcore-app -- --auto-resume /path/to/homebrew.nes
```

`--region` accepts `auto` (default), `ntsc` or `pal`; Dendy is rejected. `--auto-resume` is
opt-in and stores a separate resume file on graceful close. The current slot (0–9) and Save/Load
controls are in the window.

Data lives under `$XDG_DATA_HOME/famcore` or `$HOME/.local/share/famcore`:
`battery/<rom-sha256>.srm`, `states/<rom-sha256>/slot-N.fcs` and `states/<rom-sha256>/auto.fcs`.
Use `--data-dir PATH` to override the root for testing. Files are content-addressed by the SHA-256
of the ROM bytes, written atomically and keep a `.bak` of the previous good file.

With no path, FamCore runs its built-in synthetic demo. On old GPUs or a VM, force Mesa's software
rasteriser:

```bash
LIBGL_ALWAYS_SOFTWARE=1 cargo run --release -p famcore-app -- --demo
```

This is OpenGL on llvmpipe, not a pure-Rust CPU rasteriser. The window shows the actual GL renderer
string.

Player 1 controls: arrows for the D-pad, `Z` for B, `X` for A, `Enter` for Start, `Shift` for
Select (egui 0.33 reports a combined shift modifier, so either Shift works). Released keys are
forwarded, and a focus loss releases every held button.

## Documentation

- [Milestone 2 implementation brief](docs/development/MILESTONE-2-IMPLEMENTATION-TASK.md)
- [Save-state format v1](docs/architecture/save-state-format.md)
- [ADR-004: persistence](docs/architecture/adr/ADR-004-persistence.md)
- [Milestone 1 verification record](docs/development/milestone-1-verification.md)
- [ADR-002: UI shell and renderer](docs/architecture/adr/ADR-002-ui-shell-and-renderer.md)
- [ADR-003: host audio](docs/architecture/adr/ADR-003-host-audio.md)

## Build and CI policy

The project's CI, tests, packaging and release builds run on the maintainer's local/self-hosted Jenkins installation. GitHub is used for source control and code review; GitHub Actions are not the CI authority.

## ROMs and copyrighted content

FamCore will not bundle commercial game ROMs, copyrighted firmware/BIOS files, or cheat databases without compatible redistribution rights. Users are responsible for supplying ROM images they are legally entitled to use.

## License

The project license has not yet been selected. Do not assume a license for code or contributions until the repository's LICENSE file and contribution policy are added.
