# Project state

Last updated: 2026-12-01.

## Milestone

**Milestone 0 — repository and architecture foundation: complete** (pending Jenkins build and
GitHub App check verification on the milestone branch; see "CI").

Base: `main` at `7147ccbb26c2a1e410d5bde4e9e2fbf9a6228970`.
Work branch: `milestone-0-foundation`.

## Completed

- Repository and workspace audit; existing docs, `.gitignore` and local `.env` preserved.
- ADR-001: adopt pinned `tetanes-core` 1.0.0 (`=1.0.0`, checksum
  `36cc59c9090c75eb9fe4e80c8e7148143d4a2d2c3139af85627f25da2f46b38b`). Evidence, risks and
  rollback triggers are in `docs/architecture/adr/ADR-001-core-strategy.md`.
- Rust workspace with one real crate: `crates/famcore-core` (headless boundary). Five headless
  tests cover synthetic NROM loading, deterministic frames, save-state round-trip, rejected-state
  atomicity and battery RAM.
- Factual dependency licence inventory (`docs/development/dependency-inventory.md`) generated from
  `Cargo.lock` with `scripts/dependency_inventory.py`.
- Root `Jenkinsfile` and GitHub Branch Source job `famcore`.

## Verification (local)

- `cargo fmt --all -- --check` — pass.
- `cargo clippy --workspace --all-targets --all-features -- -D warnings` — pass.
- `cargo test --workspace --all-features` — 5 passed.
- `cargo build --workspace --release` — pass.
- Upstream publish-crate audit: `cargo test --all-features --locked` in `tetanes-core-1.0.0` —
  655 passed, 4 failed (missing application ROM fixtures, not shipped in the crate).

## CI

- Jenkins: `famcore` multibranch pipeline, GitHub Branch Source, credential
  `github-app-mindwork64`, check name `Jenkins / famcore`, PRs built at the head revision.
- Branch build #1: SUCCESS at `784e9179a08a9e332ad38e7478bb381007e3f83d`
  (<https://jenkins.aeroflot2.ru/job/famcore/job/milestone-0-foundation/1/>).
- PR #1 build #4: SUCCESS at `1d81e32b61c272a3e3b5ad73b7d4a9d0f2d8eaab` (audio-boundary fix
  from review), with the App check `Jenkins / famcore` = `success`
  (<https://jenkins.aeroflot2.ru/job/famcore/job/PR-1/4/>).
- Codex re-review of `1d81e32` completed with no findings.
- The current PR head, including this state update, is verified by its own PR build; the PR
  carries the live URL and check result.

## Decisions

- Engine behind `famcore-core` only; stable `tetanes-core` API for now.
- The boundary always generates audio samples (no device) so a frontend can play them; a
  regression test asserts this.
- `RamState::AllZeros` and an explicit region are set at machine construction. `Config::default()`
  is randomising and must never be used directly.
- No frontend, renderer, audio or persistence crate yet; do not add placeholders.
- No FamCore licence file until the owner decides (ADR-011).

## Open items / risks

- Legacy Core 2 Duo performance is unmeasured.
- Upstream `unstable` API is outside semver; enabling it requires the exact pin.
- Embedded `game_db.dat` and upstream test fixtures have undocumented provenance; do not
  redistribute them.
- `option-ext` (via `dirs`) is MPL-2.0; consumed unmodified, notice must be preserved.

## Next milestone

Milestone 1 — core vertical slice: a minimal `famcore-app` binary and egui shell that opens a
synthetic/homebrew ROM, runs NTSC frames deterministically, presents the framebuffer, pauses and
resumes, and accepts basic input. Audio path follows with a bounded, allocation-free callback.
