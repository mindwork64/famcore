# Repository map

Last updated: 2026-12-01 (Milestone 0).

This is the canonical starting point for later milestones. Re-scan only when the structure changes
or this map is demonstrably stale.

## Workspace

```text
famcore/
├── Cargo.toml                 # workspace; pins the engine dependency (ADR-001)
├── Cargo.lock                 # committed, pins the full dependency graph
├── rust-version = 1.88        # declared in Cargo.toml; no rust-toolchain.toml yet
├── .cargo/config.toml         # MSRV-aware dependency resolution (fallback)
├── crates/
│   ├── famcore-core/          # headless emulation boundary (only engine dependency)
│   │   ├── src/lib.rs         # Machine, Region, Button, RomInfo, Error
│   │   └── tests/             # synthetic NROM determinism + input-effect tests
│   ├── famcore-audio/         # CPAL output + bounded rtrb SPSC queue
│   │   └── src/lib.rs
│   ├── famcore-persistence/   # ROM identity, battery files, state container/slots
│   │   └── src/{identity,battery,state,store,preview,atomic,paths}.rs
│   └── famcore-app/           # eframe/Glow window, demo ROM, session, CLI
│       ├── src/main.rs        # argument parsing and eframe startup
│       ├── src/app.rs         # UI, pacing, input, texture, diagnostics
│       ├── src/session.rs     # machine + pause state, ROM loading errors
│       └── src/demo.rs        # synthetic NROM demo generated from source
├── scripts/
│   └── dependency_inventory.py      # factual dependency licence report
└── docs/
```

Not present yet by design: library/settings UI, persistence, ZIP, cheats, debugger and
reference-ROM corpus. Do not create empty shells for them.

## Documentation

| Path | Purpose |
|---|---|
| `docs/specification/FAMCORE-TECHNICAL-SPECIFICATION.md` | authoritative product contract v0.2 |
| `docs/development/DEEPSEEK-IMPLEMENTATION-BRIEF.md` | implementation constraints and handoff |
| `docs/development/DEEPSEEK-PROMPT-BASE.md` | stable system prefix for DeepSeek sessions |
| `docs/development/jenkins.md` | local Jenkins job, credentials and check publication |
| `docs/development/dependency-inventory.md` | generated licence facts for the locked graph |
| `docs/architecture/adr/ADR-001-core-strategy.md` | adopt pinned `tetanes-core` 1.0.0 |
| `docs/architecture/adr/ADR-002-ui-shell-and-renderer.md` | eframe 0.33 + Glow (MSRV 1.88) |
| `docs/architecture/adr/ADR-003-host-audio.md` | CPAL + rtrb real-time boundary |
| `docs/architecture/adr/ADR-004-persistence.md` | battery/state storage, slots, auto-resume |
| `docs/architecture/save-state-format.md` | version-1 container byte layout |
| `docs/architecture/overview.md` | dependency directions and boundary rules |
| `docs/PROJECT_STATE.md` | current milestone, facts, blockers, next task |

## Build and CI

- `Jenkinsfile` — multibranch pipeline; Jenkins is the CI authority.
- Jenkins job: `famcore` (GitHub Branch Source, App credentials, check name `Jenkins / famcore`).
- Local convention: `.env` holds `JENKINS_USERNAME` and `JENKINS_TOKEN` (names only; never values).

## Key facts

- Engine: `tetanes-core = "=1.0.0"`, checksum
  `36cc59c9090c75eb9fe4e80c8e7148143d4a2d2c3139af85627f25da2f46b38b`.
- Only `famcore-core` may name `tetanes-core` types; CI enforces no GUI/audio/window
  dependency in that crate.
- Deterministic execution requires `RamState::AllZeros`; `Config::default()` is randomising.
- Region is resolved to NTSC/PAL at load (Auto or explicit); Dendy is rejected.
- Host frame deadlines: NTSC 16,639,264 ns, PAL 19,997,209 ns (presentation only).
- Persistence root: `$XDG_DATA_HOME/famcore` or `$HOME/.local/share/famcore`.
