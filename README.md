# FamCore

**FamCore** is a planned open-source Famicom / Nintendo Entertainment System emulator, written in Rust.

The project targets Linux first (x86_64 and AArch64), with NTSC and PAL as first-class regions. Its product goals include high emulation accuracy, an accessible interface for new players, extensive controls for experienced emulator users, and adaptive host-side performance for both legacy and modern hardware.

## Project status

Milestone 0 (repository and architecture foundation) is complete: the Rust workspace builds, the
emulation-core strategy is recorded in [ADR-001](docs/architecture/adr/ADR-001-core-strategy.md),
and a headless boundary crate runs deterministic frames and save-state round trips against a
synthetic test ROM. There is no user-facing application yet. Current facts and the next milestone
are tracked in [PROJECT_STATE.md](docs/PROJECT_STATE.md).

## Project documentation

- [Technical specification v0.2](docs/specification/FAMCORE-TECHNICAL-SPECIFICATION.md)
- [DeepSeek API implementation brief](docs/development/DEEPSEEK-IMPLEMENTATION-BRIEF.md)
- [Project state](docs/PROJECT_STATE.md)
- [Architecture overview](docs/architecture/overview.md)
- [ADR-001: core strategy](docs/architecture/adr/ADR-001-core-strategy.md)
- [Local Jenkins CI](docs/development/jenkins.md)

## Building and testing

Requires stable Rust 1.88 or newer.

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
cargo build --workspace --release
```

The headless tests use a synthetic NROM cartridge assembled in the test file; no third-party ROM
or copyrighted fixture is required.

## Build and CI policy

The project's CI, tests, packaging and release builds run on the maintainer's local/self-hosted Jenkins installation. GitHub is used for source control and code review; GitHub Actions are not the CI authority.

## ROMs and copyrighted content

FamCore will not bundle commercial game ROMs, copyrighted firmware/BIOS files, or cheat databases without compatible redistribution rights. Users are responsible for supplying ROM images they are legally entitled to use.

## License

The project license has not yet been selected. Do not assume a license for code or contributions until the repository's LICENSE file and contribution policy are added.
