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
├── crates/
│   └── famcore-core/          # headless emulation boundary (only engine dependency)
│       ├── src/lib.rs         # Machine, Region, RomInfo, Error
│       └── tests/headless_smoke.rs  # synthetic NROM fixtures + determinism tests
├── scripts/
│   └── dependency_inventory.py      # factual dependency licence report
└── docs/
```

Not present yet by design: `famcore-app`, `famcore-frontend`, renderer, audio, persistence,
cheats, debugger crates, reference ROM corpus, binaries. Do not create empty shells for them.

## Documentation

| Path | Purpose |
|---|---|
| `docs/specification/FAMCORE-TECHNICAL-SPECIFICATION.md` | authoritative product contract v0.2 |
| `docs/development/DEEPSEEK-IMPLEMENTATION-BRIEF.md` | implementation constraints and handoff |
| `docs/development/DEEPSEEK-PROMPT-BASE.md` | stable system prefix for DeepSeek sessions |
| `docs/development/jenkins.md` | local Jenkins job, credentials and check publication |
| `docs/development/dependency-inventory.md` | generated licence facts for the locked graph |
| `docs/architecture/adr/ADR-001-core-strategy.md` | adopt pinned `tetanes-core` 1.0.0 |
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
