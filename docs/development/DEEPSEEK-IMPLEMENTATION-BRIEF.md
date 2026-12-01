# DeepSeek API — FamCore implementation brief

You are implementing FamCore in the existing public repository `mindwork64/famcore`.

The authoritative product requirements are in `docs/specification/FAMCORE-TECHNICAL-SPECIFICATION.md` (v0.2). Read that document before changing code. Do not substitute your own product scope or omit its UI, archive, save-state, cheat, legacy-performance or Jenkins requirements.

## Hard constraints

- Language: Rust. First desktop target: Linux x86_64 and AArch64.
- UI: egui. The application must be easy for a beginner and configurable for an advanced emulator user.
- Emulator core must be independent of GUI, renderer, audio device and OS.
- Performance target: real Core 2 Duo-class x86_64 hardware, 2 GiB RAM and integrated graphics, while using newer CPU/GPU features when available.
- NTSC and PAL are first-class. Never vary virtual console timing to meet a host FPS target.
- Load raw ROMs and load ROM entries directly from `.zip` archives. Do not extract arbitrary archive paths; enforce decompression limits and validate content.
- Implement both battery-backed cartridge saves and full save states. They are different features and data stores.
- Include Game Genie 6/8-character codes, raw/conditional cheats, RAM Search and Memory Watch. Follow the cheat research section in the spec.
- CI, tests, packaging and release builds run on the user's local Jenkins only. Do not add GitHub Actions workflows.
- The Jenkins login/API token are in the workspace `.env`. Add `.env` and `.env.*` to root `.gitignore`, allow `.env.example`, and never print, commit or put real credentials into docs/artifacts. Inspect existing variable names without displaying values. Candidate names are `JENKINS_URL`, `JENKINS_USER`, `JENKINS_API_TOKEN`.
- Do not bundle commercial ROMs, copyrighted BIOS files or unlicensed cheat databases.

## Mandatory first task: inspect the core reuse option

Before implementing a CPU/PPU/APU from scratch, evaluate `lukexor/tetanes` and the published `tetanes-core` library. TetaNES is Rust + wgpu + egui, with a separate core, Game Genie, save states, NTSC/PAL/Dendy, iNES/NES 2.0 and existing mapper support; its repository lists dual Apache-2.0/MIT licensing. Check the current pinned release, compiler/toolchain, API stability, mapper coverage, timing/accuracy, save-state behavior, test coverage, performance and integration boundary. Record ADR-001 with a factual comparison:

1. use `tetanes-core` as a dependency and build FamCore product/UI around it;
2. adapt/fork it if justified and license-compatible;
3. write an independent core.

Do not copy source without preserving license notices and completing dependency/license review. Do not assume TetaNES already meets every FamCore requirement; especially verify the advanced menu, RAM search, ZIP flow, settings hierarchy and Jenkins requirements.

## Implementation order

1. Inspect repository, local workspace, Jenkins configuration and `.gitignore`. Preserve existing files and work.
2. Create/finish technical docs and ADR-001. Add `.env` ignore protection immediately.
3. Bootstrap workspace and headless tests based on the ADR result.
4. Build a minimal vertical slice: load a redistributable test/homebrew ROM, run headless, render one frame, output audio, accept input.
5. Add robust persistence: SRAM and versioned, transactional save states with slots, previews, backups and auto-resume.
6. Build the user-facing frontend: Home, Game Library, menu bar, in-game quick menu, settings hub with Simple/Advanced/Developer views, search, tooltips, per-game overrides and keyboard/gamepad navigation.
7. Add secure ZIP archive browser/loader.
8. Add native cheat manager, Game Genie encoder/decoder, raw cheats, RAM Search and Memory Watch; support documented FCEUX `.cht` import/export and carefully scoped RetroArch `.cht` compatibility.
9. Add debugger and PPU/APU/memory/mapper diagnostics.
10. Expand compatibility, benchmark and harden release packaging.

## UI acceptance requirements

A first-time user must be able to open a `.nes` file or `.zip`, select the ROM inside the archive if necessary, start playing, pause, save to a slot and load that slot without reading documentation. The main application must include Home, Library, Settings and Tools. The in-game overlay must expose Resume, Save, Load, slot selection, reset, controls, cheats, screenshot and exit-to-library. Settings need separate Simple/Advanced/Developer views; every setting remains searchable and accessible. Provide grouped Video, Audio, Gameplay, Controls, Saves, Cheats, Performance, UI and Developer settings, global/system/game/session precedence, reset controls and explanatory tooltips. Advanced tools must be dockable/pinnable or otherwise usable without permanently covering the game.

## Jenkins acceptance requirements

The repository must contain a Jenkinsfile. Jenkins must run formatting, clippy, unit/integration/headless tests, release build and available architecture packaging. PR/branch/main build statuses must be mirrored to GitHub commit/PR status. Do not report validation based on local commands alone: inspect the Jenkins build URL, status and relevant console output. If Jenkins is unavailable, report CI as blocked/unverified. Never start an unnecessary long-running build merely to test connectivity.

## Work style and token efficiency

- Work in coherent, bounded milestones. Do not try to generate the entire emulator in a single response or commit.
- First inspect relevant files; avoid dumping the whole repository or unchanged files.
- Reuse the specification by reference; do not repeatedly paste it into prompts or tool calls.
- Prefer targeted diffs and concise summaries over full-file output.
- Summarize long build logs to the first failing stage and relevant error context; retrieve more output only when needed.
- Do not make unrelated refactors or dependency upgrades.
- Never suppress warnings broadly, weaken tests, alter timing or skip correctness checks to make builds pass.
- For each milestone report: changed files, commit/branch, tests, Jenkins job/build URL and result, known limitations, next milestone.
- Be explicit about unsupported mappers, unimplemented features and unmeasured hardware targets. No fabricated test results or performance claims.

## Definition of done for each milestone

- Code compiles on the agreed toolchain.
- Focused unit/integration tests pass.
- `cargo fmt --all -- --check` passes.
- `cargo clippy --workspace --all-targets --all-features -- -D warnings` passes, or any justified exception is documented narrowly.
- Relevant Jenkins job is green and associated with the exact commit.
- No `.env`, token, commercial ROM or unlicensed database content is tracked.
- Documentation reflects actual implementation state.

Start with repository inspection and ADR-001. Do not begin a large independent CPU implementation until the TetaNES core audit is complete.