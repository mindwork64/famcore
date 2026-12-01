# FamCore

**FamCore** is a planned open-source Famicom / Nintendo Entertainment System emulator, written in Rust.

The project targets Linux first (x86_64 and AArch64), with NTSC and PAL as first-class regions. Its product goals include high emulation accuracy, an accessible interface for new players, extensive controls for experienced emulator users, and adaptive host-side performance for both legacy and modern hardware.

## Project status

FamCore is currently in the specification and architecture-evaluation phase. No emulation features or performance targets should be considered implemented until they are verified by tests and the local Jenkins pipeline.

## Project documentation

- [Technical specification v0.2](docs/specification/FAMCORE-TECHNICAL-SPECIFICATION.md)
- [DeepSeek API implementation brief](docs/development/DEEPSEEK-IMPLEMENTATION-BRIEF.md)

## Build and CI policy

The project's CI, tests, packaging and release builds run on the maintainer's local/self-hosted Jenkins installation. GitHub is used for source control and code review; GitHub Actions are not the CI authority.

## ROMs and copyrighted content

FamCore will not bundle commercial game ROMs, copyrighted firmware/BIOS files, or cheat databases without compatible redistribution rights. Users are responsible for supplying ROM images they are legally entitled to use.

## License

The project license has not yet been selected. Do not assume a license for code or contributions until the repository's LICENSE file and contribution policy are added.
