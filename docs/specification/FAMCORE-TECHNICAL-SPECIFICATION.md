# FamCore — Software Requirements & Technical Specification

**Version:** 0.2  
**Date:** 2026-12-01  
**Status:** Draft for implementation planning  
**Repository:** [mindwork64/famcore](https://github.com/mindwork64/famcore) — public repository already created  
**Initial target:** Linux x86_64 and Linux AArch64  
**Language:** Rust  
**Desktop UI:** egui  
**CI/build infrastructure:** self-hosted local Jenkins; GitHub Actions are not used for project CI/builds

> **Product principle:** *Modern technology, legacy compatibility.* FamCore must use modern CPU/GPU/audio capabilities where they provide a measurable benefit, while remaining fully usable on old systems such as a Core 2 Duo-class PC with 2 GiB RAM and integrated graphics. Hardware adaptation may change host-side execution paths and optional presentation effects, but must never change emulated console timing or game logic.

---

## 0. Executive summary and implementation direction

FamCore is intended to be a complete, polished NES/Famicom emulator rather than a minimal ROM runner. It must serve two distinct user groups through one coherent product:

1. A newcomer who wants to open a game, connect a controller and play without understanding CPU cycles, mappers, palettes or sample rates.
2. An experienced emulator user, speedrunner, ROM-hacker or developer who expects granular controls, save-state management, cheat search, memory watch, debugger tools, timing diagnostics and detailed per-game overrides.

The UI must therefore use **progressive disclosure**: uncomplicated defaults and guided controls first, with every advanced setting still discoverable through search and an Advanced view. “Beginner mode” may simplify presentation, but it must not remove functionality or make expert features impossible to reach.

The project repository exists and is public, but at the time this specification was prepared it was an empty GitHub repository. The repository must be bootstrapped with documentation, `.gitignore`, a `Jenkinsfile` and the implementation workspace. The implementation is delegated to DeepSeek API; DeepSeek must follow this specification, work in small verifiable milestones, and use the local Jenkins instance as the CI/build authority.

### 0.1 Important research finding: evaluate TetaNES before duplicating a core

A particularly relevant existing project was found: [TetaNES](https://github.com/lukexor/tetanes). It is a Rust NES emulator using wgpu and egui. Its published `tetanes-core` crate is a separately consumable emulator library and documents NTSC/PAL/Dendy support, iNES/NES 2.0 parsing, 30+ mappers, Game Genie codes, save states, battery-backed RAM and egui-based application features. The repository advertises dual Apache-2.0/MIT licensing. The published documentation available during this research identified `tetanes-core` 0.17.0 (2026-09-07); verify the current version and exact build/toolchain requirements before adopting it.

**Required task before implementing a new CPU/PPU/APU:** perform a bounded technical spike and produce an ADR comparing:

- using a pinned `tetanes-core` release as the emulation engine under a FamCore-owned UI/product layer;
- forking/adapting it, if there is a specific justified need and license review permits;
- implementing an independent core.

The spike must verify current API stability, Rust toolchain/MSRV, mapper coverage, NTSC/PAL timing behavior, test coverage, save-state determinism, cheat interfaces, archive loading boundary and performance on the agreed legacy hardware. Do not silently copy source files. Preserve upstream copyright/license notices and document all third-party dependencies. If adoption is rejected, record evidence and the reason in an ADR. The product identity, UI/UX, settings system, archive integration, cheat-search tools, persistence policy and Jenkins pipeline remain FamCore responsibilities regardless of core choice.

---

## 1. Product goals, scope and non-goals

### 1.1 Product goals

1. High compatibility with licensed and homebrew NES/Famicom software, with an honest published compatibility matrix.
2. Correct CPU, PPU, APU, bus, DMA, controller, cartridge, mapper and region timing behavior.
3. NTSC and PAL as first-class configurations. The architecture must allow Dendy and Famicom Disk System support to be added without restructuring the core; their inclusion in 1.0 must be decided by the compatibility/implementation audit.
4. Smooth operation on old x86_64 hardware without a discrete GPU, and effective use of modern CPU/GPU capabilities on newer systems.
5. A polished desktop interface with clear menus and a wide range of novice-to-expert options.
6. Direct ROM loading from disk and direct ROM loading from ZIP archives.
7. Complete persistence: battery-backed cartridge data and full emulator save states are both supported and clearly distinguished.
8. Native cheat tools: Game Genie code support, raw memory cheats, memory search and memory watch.
9. A standalone/headless core for automated tests and future frontends.
10. CI, test runs, release builds and artifact publication are performed by local Jenkins, not GitHub Actions.

### 1.2 v1.0 minimum scope

- Linux x86_64 and AArch64 builds.
- iNES and NES 2.0 ROMs.
- NTSC and PAL timing.
- A documented, tested baseline mapper set. The initially planned set is NROM, MMC1, UxROM, CNROM, MMC3 and AxROM; final P0/P1 priorities must be validated against compatibility data and the adopted-core audit.
- Two standard controller ports, keyboard and common USB gamepads.
- UI library, recent games, favorites, settings, per-game profiles and keyboard/gamepad navigation.
- Direct `.nes`/supported raw ROM loading and `.zip` archive browsing/loading.
- Battery-backed save data and full save states with slots and previews.
- Game Genie codes and native raw-memory cheat creation/search/watch tools.
- Debugger basics, performance diagnostics and visual PPU inspection tools.
- Automatic hardware/backend capability detection with manual overrides and a tested software fallback.
- Jenkins pipeline with PR/branch validation, main-branch integration validation and release builds.

### 1.3 Not required for the first 1.0 milestone unless the core audit shows they are inexpensive and reliable

- Netplay/rollback networking.
- RetroAchievements or third-party online achievement services.
- Browser/WebAssembly build.
- VS System/PlayChoice support.
- Advanced FDS disk emulation and copyrighted BIOS distribution.
- Arbitrary third-party runtime plugins or a public plugin ABI.
- Cloud ROM library, cloud saves or telemetry.
- Bundling commercial ROMs, BIOS files, box art or cheat databases without a clear right to redistribute them.

### 1.4 Product terminology

- **Battery save / SRAM save:** persistent cartridge RAM/NVRAM written by the game itself, analogous to saving progress on a cartridge.
- **Save state:** a snapshot of the entire emulated machine at an arbitrary point in execution, including CPU/PPU/APU/mapper/timing state. It is not the same thing as battery save data.
- **Quick save/load:** user-facing shortcuts to save/load the currently selected save-state slot.
- **Rewind:** optional short-term history buffer in RAM; not a replacement for save states.
- **ROM content identity:** hash of the actual selected ROM bytes after archive selection and any documented patch application, not just the filename.

---

## 2. User profiles and UX principles

### 2.1 User profiles

**New player**
- Wants to open a game in one or two actions.
- Expects clear Play, Pause, Resume, Save and Load actions.
- Does not know mapper IDs, CPU addresses, NTSC clocks or audio buffer terminology.
- Needs sensible defaults, helpful error messages and controller setup guidance.

**Regular player**
- Wants a library, recent games, favorites, per-game settings, save slots, filters, hotkeys, fullscreen and controller profiles.
- Expects settings to persist and games to resume where they were left.

**Advanced emulator user / speedrunner**
- Wants fast-forward, slow motion, frame advance, rewind, run-ahead only if safely supported, detailed hotkeys, Game Genie/raw cheats, memory search/watch, debugger, PPU viewers, region override, frame/audio timing metrics, per-game settings and exact control over presentation.
- Expects keyboard and controller operation without mouse dependence.

**Developer / ROM hacker**
- Wants headless execution, trace logs, breakpoints, memory editor, mapper diagnostics, test ROM harnesses, reproducible state snapshots and machine-readable diagnostic reports.

### 2.2 Non-negotiable usability principles

1. A new user must be able to launch a ROM without reading documentation.
2. The primary game screen must remain visually dominant; advanced tools must not permanently consume screen area.
3. Every setting has a human-readable name, short explanation, current value, default marker and reset action.
4. Settings that can damage a game session or cause instability (memory poke, invalid cheats, force renderer, experimental timing overrides) require clear labels and undo/recovery where practical.
5. Do not overload the main menu with every individual option. Group settings into predictable pages and provide search.
6. All key flows must work with keyboard, mouse and gamepad. Gamepad navigation cannot be an afterthought.
7. Modal dialogs must trap focus, expose a visible cancel action and have predictable Enter/Escape behavior.
8. No hidden surprise actions: destructive operations such as clearing save data, deleting a state or resetting all settings require confirmation.
9. UI text must be concise and consistent. Advanced terminology is allowed in Advanced view, with short explanations.
10. The GUI must remain responsive while ROMs, ZIPs, shaders, states or cheat databases are being read/validated.

### 2.3 Progressive disclosure and experience level

Provide a visible **Settings view** selector:

- **Simple:** recommended options and common controls only.
- **Advanced:** all stable user-facing options, grouped by subsystem.
- **Developer:** diagnostics, debugger, memory editor, trace options and experimental controls.

This selector changes presentation only. It must not delete, reset or make settings inaccessible. Every option is searchable from a single settings search box; search results must reveal the category and whether the option is global, system-specific or game-specific. Experimental features are clearly marked `Experimental`, disabled by default and accompanied by compatibility warnings.

Provide a separate **Performance preset** selector (Auto / Legacy / Standard / Performance / Custom). Do not confuse it with Simple/Advanced/Developer UI view.

---

## 3. Application structure and main navigation

### 3.1 Main application shell

Use a clean desktop application shell with:

- Top menu bar or equivalent application menu.
- Central content area.
- Optional left navigation sidebar for Home, Library, Settings and Tools.
- Persistent status strip when a game is loaded: game title, region, pause/running state, active slot, cheat indicator and performance warning icon when relevant.
- A collapsible in-game overlay/quick menu. The overlay must not obscure the game longer than necessary.

Remember window size, position, maximized/fullscreen state, last selected settings category and open tool-window layout. On systems with multiple monitors, do not reopen windows outside the visible desktop bounds.

### 3.2 Home / Start screen

The Home screen must include:

- **Continue:** reopen the most recent game and offer to load its auto-resume state when enabled.
- **Recently played:** list recent entries with title, region, file/archive path, last-played date and small screenshot thumbnail where available.
- **Favorites:** user-pinned games.
- **Open Game:** file picker supporting raw ROMs and ZIP archives.
- **Open Archive:** opens ZIP and shows the archive contents selector.
- **Library:** opens configured ROM folders and indexed entries.
- **Settings** and **Help** shortcuts.

Empty state: show a clear `Open Game` action, explain accepted formats, and optionally point to a legal homebrew/test-ROM collection page. Never bundle copyrighted game ROMs.

### 3.3 Game Library

Library requirements:

- Add/remove/search/sort ROM folders. Folder scans must be user-initiated or explicitly enabled; never recursively scan the entire home directory by default.
- Recognize raw supported ROM files and ZIP archives. Display an archive as one expandable item or show ROM entries contained in it.
- Show title (parsed metadata when reliable, otherwise filename), region, mapper/submapper, file size, CRC32/SHA-256 (as appropriate), last played, favorite state and compatibility status when known.
- Filters: All, Favorites, Recently played, NTSC, PAL, Unsupported/Needs attention, Archives.
- Sorting: Name, Last played, Recently added, Region, File size.
- Search across title, filename, archive entry and optional tags.
- Context actions: Play, Resume, Add/remove favorite, Open containing folder, View information, Rescan, Remove from library (must not delete the ROM), Delete local metadata only.
- Detect duplicate content by hash but preserve distinct filenames/paths as aliases.
- Library indexing must not modify ROMs or extract archives to arbitrary paths.

### 3.4 In-game quick menu / overlay

Default hotkey: `Esc` opens the pause/quick menu while a game is running. It should pause emulation by default; a setting may allow opening the overlay without pausing.

Primary actions, in this order:

1. Resume.
2. Save State (current slot) / Load State (current slot).
3. Select Save Slot.
4. Reset Game (soft reset) / Power Cycle (separate action).
5. Cheats.
6. Controls.
7. Video and Audio quick options.
8. Screenshot.
9. Tools / Debugger (advanced view).
10. Return to Library / Close Game.

The overlay must show the current slot, whether the slot contains a valid state, active cheat count and whether SRAM has unsaved changes. Actions that can lose progress must be labeled clearly.

### 3.5 Menu map

The application menu must contain the following logical groups. The exact visual arrangement can be refined during prototyping, but these actions must remain discoverable.

**File**
- Open Game…
- Open ZIP Archive…
- Open Recent (submenu)
- Add/Manage Library Folders…
- Close Game
- Open Save/State Folder
- Exit

**Game**
- Pause / Resume
- Soft Reset
- Power Cycle
- Game Information…
- Select Region: Auto / NTSC / PAL (Dendy only when implemented)
- Screenshot

**Emulation**
- Normal Speed
- Increase/Decrease Speed
- Fast Forward (hold/toggle configurable)
- Slow Motion
- Frame Advance
- Rewind (if enabled)
- Frame Pacing / Speed Limiter
- Experimental features in a separate submenu

**Save**
- Quick Save
- Quick Load
- Save State to Slot…
- Load State from Slot…
- Save State Manager…
- Select Active Slot
- Battery Save Manager…
- Export/Import Save State (FamCore format)

**Controls**
- Input Settings…
- Configure Keyboard…
- Configure Controller…
- Controller Profiles…
- Turbo/Autofire…
- Port Assignment…

**Video**
- Fullscreen
- Integer Scaling
- Aspect Ratio
- Renderer: Auto / WGPU / OpenGL-Glow / Software (only list available backends)
- Video Filter
- Shader Preset (only if supported)
- Overscan/Crop
- Show FPS / Frame Time

**Audio**
- Mute
- Audio Device
- Volume
- Latency Preset
- Individual APU Channel Mixer (advanced)

**Cheats**
- Cheat Manager…
- Add Game Genie Code…
- Game Genie Encoder/Decoder…
- Add Raw Memory Cheat…
- Cheat Search…
- Memory Watch…
- Enable/Disable All Cheats
- Import/Export Cheats…

**Tools**
- CPU Debugger…
- Memory Viewer/Editor…
- RAM Search…
- PPU Viewer…
- Nametable Viewer…
- Pattern/CHR Viewer…
- OAM/Sprite Viewer…
- Palette Viewer…
- APU Viewer…
- Mapper Inspector…
- Performance Monitor…
- Diagnostics / Export Report…

**Help**
- Getting Started
- Keyboard Shortcuts
- Controller Setup
- Documentation
- Report a Bug (opens the project issue page)
- About FamCore

### 3.6 Tool windows and layout

Advanced tools should be separate dockable/pinnable windows or tabs, not a maze of modal dialogs. The user must be able to:

- open/close each tool independently;
- reset window layout;
- save a named workspace layout (e.g. Gameplay, Debugging, PPU Analysis);
- keep the game visible while watching memory/PPU tools;
- detach or collapse panels where supported;
- restore default layout after an invalid saved layout.

Debugger tools must not run expensive polling when hidden unless explicitly configured. UI refresh frequency may be lower than emulation FPS.

---

## 4. Settings specification

### 4.1 Settings architecture

Use hierarchical configuration with explicit precedence:

1. built-in defaults;
2. global user settings;
3. system/region profile;
4. per-game override;
5. temporary session override.

The UI must show when a value is overridden and provide `Reset this value`, `Reset this category` and `Reset all settings`. Reset-all requires confirmation and offers an export/backup first.

Configuration must be versioned and migrated safely. Invalid individual settings fall back to defaults with a warning; one bad key must not prevent startup. Prefer TOML for editable configuration. Do not persist transient telemetry counters in the user preferences file.

### 4.2 General / application settings

- UI language (initially English; Russian can be added; design must support localization).
- Theme: System / Dark / Light; optional high-contrast theme.
- UI scale: Auto / 80–150% custom; compact/comfortable density.
- Settings view: Simple / Advanced / Developer.
- Performance preset: Auto / Legacy / Standard / Performance / Custom.
- Show tooltips and beginner hints.
- Confirm before closing a running game.
- Confirm before overwriting a save state (default: show slot preview and concise confirmation; allow expert override).
- Auto-resume last game.
- Restore last window layout.
- Recent games limit and clear recent history.
- Default ROM/library folder paths.
- Portable mode versus XDG user-data mode.
- Logging level and log folder.
- Privacy: no telemetry by default; external metadata/download features are opt-in.

### 4.3 Gameplay and emulation settings

- Region: Auto from ROM metadata / NTSC / PAL; unsupported regions clearly marked.
- Emulation speed: 25%, 50%, 75%, 100%, 125%, 150%, 200%, Custom.
- Fast-forward multiplier and hotkey behavior (hold/toggle).
- Slow-motion multiplier.
- Frame limiter: Auto / On / Off.
- VSync is a presentation setting, not a virtual clock source.
- Frame advance step: one frame / one scanline / one CPU instruction / one CPU cycle (only where the core exposes these correctly).
- Rewind: Off by default on legacy systems; configurable duration and memory budget.
- Auto-save state on game close.
- Auto-load resume state on game launch.
- Reset type: soft reset or power cycle, always exposed as two different commands.
- Power-on RAM initialization: default hardware-compatible policy; advanced options only if documented and tested.
- Run-ahead/latency reduction: Experimental, disabled by default, only when deterministic and compatibility constraints are met.
- Frameskip: Off by default; if enabled, skips presentation only, never emulation cycles.
- Game-specific overrides.

### 4.4 Video settings

- Renderer: Auto / WGPU / Glow / Software; unavailable backends are disabled with explanation.
- Adapter selection when multiple adapters exist.
- VSync: Off / On / Adaptive when supported.
- Output scale: 1×, 2×, 3×, 4×, 5×, 6×, Fit, Custom.
- Integer scaling: On/Off.
- Aspect ratio: Pixel 8:7 / 4:3 display / Stretch / Custom. Explain the difference between pixel aspect and display presentation.
- Window size and fullscreen resolution.
- Fullscreen: exclusive only if safely supported, otherwise borderless.
- Overscan crop: presets plus per-edge custom values; default conservative and region-aware.
- Filter: Nearest / Linear / optional HQx-like filters after licensing/performance review.
- Palette: hardware-inspired presets (NTSC, PAL, composite-inspired, grayscale, custom palette) with accurate names and source attribution if external.
- Scanlines, mask, phosphor/persistence, curvature and other CRT effects: optional GPU shaders; disabled on Legacy by default.
- Shader preset selection and import/export, with shader compatibility info.
- Screenshot source: raw framebuffer or post-processed output.
- Show FPS, frame time, dropped presentation frames and renderer name.

### 4.5 Audio settings

- Output device and automatic default device selection.
- Host backend information (ALSA/PipeWire/PulseAudio where applicable).
- Sample rate: Auto / 44.1 kHz / 48 kHz / supported custom values.
- Buffer/latency: Low / Balanced / Safe / Custom milliseconds.
- Output channels: Mono / Stereo when available.
- Master volume and mute.
- Per-channel APU mixer controls (Pulse 1, Pulse 2, Triangle, Noise, DMC) with mute/volume/pan.
- Resampler quality: Fast / Balanced / High; describe CPU cost.
- Audio sync and underrun indicator.
- Optional host-side EQ/filtering; never modify virtual APU timing.
- Audio diagnostics: callback load, queue depth, underruns/overruns.

### 4.6 Input settings

- Keyboard mapping for every NES button and application hotkey.
- Controller auto-detection and hot-plug.
- Per-device controller profiles and per-game profile overrides.
- Button mapping, analog-to-digital mapping if needed, dead zone, axis threshold, inversion.
- Turbo/autofire per button with configurable rate/duty cycle.
- Input polling and focus behavior.
- Two standard controller ports in v1.0; architecture may support extra peripherals later.
- Input test panel showing detected buttons/axes.
- Conflict detection: do not allow one physical input to trigger a destructive application hotkey and a game button simultaneously without an explicit user choice.
- Disconnect behavior: pause optionally, neutralize input, never leave a button stuck.
- Controller navigation must work in menus and dialogs.

### 4.7 Save and storage settings

- Save data root directory.
- Save states root directory.
- Active save-state slot (0–9 minimum; allow more slots via manager).
- Auto-save on close and auto-load on next open.
- Backup previous slot before overwrite (configurable; default enabled).
- Save-state compression: Auto / Off / Fast / High compression; benchmark before selecting codec.
- Screenshot previews: On by default.
- Maximum automatic states/rotations.
- Periodic SRAM flush interval and flush-on-exit.
- SRAM backup/import/export.
- File naming and per-ROM directory structure.
- Show free disk space and save path.

### 4.8 Cheats and developer tools settings

- Auto-load per-game cheat file.
- Apply cheats on game load: Off by default unless user enabled it per game.
- Warn when importing unknown cheat formats.
- Cheat search region: internal RAM / cartridge PRG RAM / cartridge CHR RAM when supported / selected mapped region.
- Search width: 8-bit and 16-bit initially; 32-bit only if implemented and correct for selected address region.
- Signed/unsigned comparison and little-endian interpretation.
- Memory watch refresh interval.
- Debug trace buffer limit and log destination.
- Breakpoint behavior and whether debugger auto-pauses.
- PPU viewer refresh rate.
- Developer diagnostics visibility.

### 4.9 Search, tooltips and defaults

- Every setting must have an index entry for search.
- Search supports aliases (e.g. `FPS`, `frame rate`, `speed`; `save`, `savestate`, `state slot`).
- Search results jump directly to the option and expose a `Why is this setting unavailable?` explanation where relevant.
- Every advanced option has a one-paragraph explanation, a default, possible values, platform limitations and compatibility/performance implications.
- Do not use unexplained abbreviations in the Simple view.

---

## 5. ROM and archive loading

### 5.1 Supported content

At minimum support raw iNES/NES 2.0 `.nes` files and ZIP archives containing supported ROM entries. The content parser must also be structured for `.unf`/`.unif`; `.fds` must only be advertised when the required FDS hardware/BIOS support is actually implemented.

### 5.2 ZIP workflow

1. The user may select a `.zip` file from Open Game, drag-and-drop it onto the application, or select it from the library.
2. Inspect archive central directory and list supported ROM entries without extracting the entire archive to disk.
3. If exactly one valid supported ROM entry exists, offer to launch it directly. If several exist, show an entry selection dialog.
4. Entry selector columns: entry name/path, extension/type, uncompressed size, compressed size, detected mapper/region after validation, validity state.
5. Allow searching/filtering entries; sort by path or name.
6. The chosen entry is decompressed to a bounded in-memory buffer or a managed temporary file only if required by the core API. The default must not extract arbitrary archive paths into the user's filesystem.
7. ROM identity and save paths must include a stable content hash and selected archive entry identity, not just the outer `.zip` name.
8. The library must remember the selected inner entry for Resume/Recent Games.

### 5.3 ZIP safety and error handling

- Support ZIP Store and Deflate initially; other methods may be rejected with a clear message until implemented.
- Reject encrypted archives unless password support is explicitly implemented; never silently skip validation.
- Verify entry CRC when the archive library supports it.
- Enforce configurable but safe limits on compressed size, uncompressed ROM entry size, total entries and compression ratio to mitigate ZIP bombs.
- Do not trust declared sizes. Use checked arithmetic and bounded decompression.
- Reject path traversal names (`../`, absolute paths, drive prefixes) if any extraction path is ever used.
- Do not execute files or scripts from archives.
- Filter entries by supported ROM extensions but allow a manual `All files` view only in Advanced mode.
- If a ZIP contains a corrupted ROM or multiple ambiguous candidates, display an actionable error/selection dialog rather than crashing.
- Do not automatically recurse into nested ZIPs in v1.0; report nested archives as unsupported or treat them as ordinary files.

### 5.4 UX details

- `Open Game…` accepts raw ROM and ZIP files.
- `Open Archive…` opens the archive-entry picker even if only one file is present.
- Drag-and-drop accepts a ROM or ZIP.
- Recent Games remembers both archive path and inner entry.
- If the archive changes after a recent entry was recorded, recompute its hash and ask the user to select a valid replacement entry when necessary.

---

## 6. Persistence: battery saves and save states

### 6.1 Two separate persistence systems are mandatory

**Battery-backed cartridge memory** stores only the persistent memory the emulated game uses. It must be loaded when the matching cartridge is loaded and written back after changes. Use atomic writes (temporary file + flush/sync where appropriate + rename) and keep a backup/rotation policy. Do not confuse it with a save state.

**Save states** capture the whole virtual machine so a player can return to an arbitrary point. Save states are a first-class product feature and must be available from the UI, hotkeys and CLI where relevant.

### 6.2 Full state contents

A valid state must include all mutable emulated state required for deterministic continuation:

- CPU registers, internal execution phase/microstate, pending interrupt state and cycle position;
- CPU RAM and relevant bus/open-bus state;
- PPU registers/latches, VRAM/name/palette/OAM memory, rendering pipeline state, current dot/scanline and pending NMI state;
- APU registers, channel sequencer/envelope/length/sweep/linear counter state, frame counter, DMC state, IRQ/DMA-related state and audio phase;
- cartridge mapper registers, bank selection, IRQ counters/latches, mirroring and any mapper-specific mutable state;
- PRG RAM/CHR RAM/NVRAM state and FDS disk state if FDS is supported;
- controller shift/strobe state and emulated peripheral state;
- scheduler clock/phase accumulator and region identity;
- active cheat identifiers and the exact applied cheat definitions or a stable reference/hash, so loading a state cannot silently apply a different cheat set;
- any core-specific state documented as required to reproduce execution.

Do not serialize raw Rust struct memory or rely on compiler layout/ABI. Use an explicit, versioned data schema with bounds-checked decoding.

### 6.3 Save-state file format and compatibility

- Define a FamCore-owned state format with magic bytes, format version, core compatibility version, region, mapper/submapper, content SHA-256, optional patch identity, timestamp, slot metadata and checksum.
- Store state sections/chunks so new optional sections can be added and unknown optional sections can be skipped safely.
- Validate identity and all lengths before mutating the live core.
- Load transactionally: decode and validate into a temporary state; only replace the active machine state after complete validation. On failure, the running game remains unchanged.
- A state for a different ROM/content hash must be rejected by default. Allow an explicit unsafe override only in Developer mode, with a warning; do not claim cross-ROM compatibility.
- A state from a future/unsupported version must not be loaded.
- On core updates, state compatibility must be documented. Provide migration only when every required field is understood and tested.
- Support gzip/zstd/LZ4 or another compression only after measuring decompression cost and dependency impact; compression must be optional and bounded.

### 6.4 Slots and state manager

- Minimum of 10 numbered slots per game (0–9) and an unlimited/large named-state manager constrained by storage policy.
- Default active slot is clearly visible in the status bar and overlay.
- Quick Save / Quick Load target the active slot.
- Each populated slot displays thumbnail, timestamp, playtime/frame/region and optional user note.
- Empty slots are visually distinct from corrupted/incompatible states.
- Save State Manager supports create, overwrite, rename, delete, export, import and open containing folder.
- Keep at least one previous backup before overwriting a populated slot by default; expose undo for the most recent save/load operation if reliable.
- Before loading, show a preview and identify the destination game. If the state is incompatible, explain why.
- Deleting a save state requires confirmation. Deleting a game from the library never deletes state or battery data unless the user explicitly requests it.

### 6.5 Auto-resume and autosave

- Optional auto-resume state created on graceful game close.
- Optional auto-load of last auto-resume state at next launch.
- Auto-resume state is separate from the numbered quick-save slots.
- If a game crashes, the last periodic or manual state remains intact. Do not overwrite all backups with a corrupt autosave.
- The UI must clearly communicate when an auto-resume state was loaded.

### 6.6 Rewind (related, not equivalent)

Rewind is optional and should be implemented only after deterministic state snapshots and a memory budget are reliable. Use a bounded ring buffer with configurable duration and compression/delta strategy. Rewind must be disabled by default on Legacy profile until benchmarked. It is not a substitute for disk save states.

---

## 7. Native cheat system and compatibility research

### 7.1 Research conclusion

There are established Famicom/NES cheat implementations worth using as behavioral references:

- **FCEUX** provides active cheat management, RAM search, RAM watch, raw address/value cheats, conditional compare cheats, read substitution and a Game Genie encoder/decoder. Its documented `.cht` line format is `[S][C][:]Address(hex):Value(hex):[Compare value:]Description`; `S` marks read-substitution behavior, `C` marks a compare value and a leading colon disables a cheat. Its search tool supports known value, equal, not equal/changed, greater/increased and less/decreased workflows and can add results to memory watch or an active cheat list.
- **TetaNES** is a directly relevant Rust project: its `tetanes-core` documentation lists Game Genie support and its main application includes egui preference/keybinding menus and save-state functionality. It is an important candidate for the core-adoption spike described in Section 0.1.
- **Mesen** also advertises NES/Famicom cheat codes and save states, but the documented core is GPLv3; do not reuse its code without an explicit project licensing decision.
- **libretro-database** publishes system-specific `.cht` data. Its repository is CC BY-SA 4.0. Treat the database as licensed content, not as public-domain facts. Do not bundle or mirror it in FamCore until the exact redistribution obligations and attribution are reviewed. An opt-in downloader may be considered with source attribution and license display.

Recommended direction: implement a **FamCore-native cheat manager** and Game Genie decoder/encoder, while providing import/export compatibility for documented formats. Do not embed the FCEUX or Mesen executable/UI as a subprocess and do not copy their implementation code merely to obtain cheat functionality.

### 7.2 Cheat types

Support the following types:

1. **NES Game Genie 6-character code** — replacement value at a PRG-ROM CPU address in `$8000–$FFFF`.
2. **NES Game Genie 8-character code** — same plus compare/original-value condition.
3. **Raw RAM freeze/write cheat** — periodic write of a byte value to a selected CPU-visible address/mapped RAM region.
4. **Conditional raw cheat** — apply only when current value equals an expected compare byte (or a documented masked condition).
5. **One-shot poke** — perform one write and do not keep forcing the value every frame.
6. **Optional multi-line/compound cheat** — a named group of multiple operations applied atomically at a documented safe point; defer if it complicates v1.0.

### 7.3 Game Genie decoder/encoder

- Accept codes with or without a hyphen; ignore case and normalize whitespace.
- Validate allowed alphabet `APZLGITYEOXUKSVN` and exact 6/8 character lengths.
- Decode address, replacement value and compare byte using a verified NES Game Genie bit permutation. Do not invent the mapping; include independently verified test vectors and cross-check with a second implementation/reference.
- Encoder accepts CPU PRG address, replacement byte and optional compare byte; generates canonical 6- or 8-character code.
- Show decoded address/value/compare before activation.
- Invalid code must not change active cheats.
- Game Genie is a read-substitution overlay on mapped PRG reads; do not implement it as a blind periodic RAM write.
- Correctly handle mapper bank switching. Match the CPU-visible address and current mapped PRG bank behavior, not an assumed static physical ROM offset.

### 7.4 Raw memory cheats and timing

- Support 8-bit address/value and optional compare condition at minimum.
- Represent operation semantics explicitly: write/freeze, read substitution, one-shot poke. Never conflate them.
- Apply operations through a documented bus/cheat interception point that respects mirroring and mapper mapping.
- Preserve normal reads/writes when a condition fails.
- Define deterministic application timing (e.g. documented emulation frame boundary or specific bus-read path) and include tests. Do not blindly copy FCEUX's pre-vblank patch timing; its own documentation notes potential issues with bank-switched RAM.
- If an address maps to I/O, ROM or an unsupported region, warn or reject rather than corrupt the machine.
- Multiple active cheats must have deterministic priority/order. Detect conflicting writes to the same address and expose a warning.
- Turning a cheat off must restore normal emulation behavior; never attempt an unsafe speculative rollback of arbitrary game state unless the operation explicitly stores a prior value and its semantics are documented.

### 7.5 Cheat manager UI

Cheat Manager must provide:

- Active cheat list with enabled checkbox, name, type, decoded address, value/compare, source and warning status.
- Add Game Genie Code, Add Raw Cheat, Import, Export, Edit, Duplicate, Delete, Enable/Disable, Enable All, Disable All.
- Drag/reorder only if order changes semantics; if order is not meaningful, use stable sorting instead.
- Per-game cheat profile, automatically identified by content hash.
- Optional automatic load of that game's cheat file.
- Display of invalid/inactive/imported/unverified entries and why they are inactive.
- Search/filter by cheat name, type and status.
- A one-click `Disable all cheats` safety action.

### 7.6 Game Genie tool UI

Separate encoder/decoder window with:

- Input field for code.
- Decode action and inline validation.
- Address, replacement value and optional compare value fields.
- Live or explicit encoding preview.
- Add to active list and copy code actions.
- Explain that 6 characters have no compare byte and 8 characters do.

### 7.7 RAM Search

A novice-friendly guided flow plus advanced search controls:

1. Choose search region (safe writable CPU RAM by default; cartridge RAM when present; optional advanced regions).
2. Choose data width (8-bit default, 16-bit; additional widths only when implemented correctly), signed/unsigned, endian mode where relevant.
3. Start with unknown value or known value.
4. Continue by selecting: Equal, Not Equal/Changed, Unchanged, Greater Than/Increased, Less Than/Decreased, Exact Value, Value Range, Increased/Decreased by N.
5. Results table: mapped address, previous value, current value, delta, region and optional symbol/label.
6. Double-click sends result to Memory Watch; context menu sends result to Cheat Builder or Memory Editor.
7. Allow Reset Search, Undo Last Filter (if cheap), freeze candidate and add as cheat.
8. Explain that RAM search is process of elimination: user changes an in-game value, then applies a matching filter.
9. Do not scan I/O registers or unmapped/open-bus space by default. Mark inaccessible or unstable regions.
10. Freeze writes must not block emulation thread with a modal dialog; use queued core commands.

### 7.8 Memory Watch

- Named watches with address, region, width, signedness and display format (hex/decimal/binary).
- Current value, previous value and change indicator.
- Freeze toggle only for valid writable region.
- Optional label/notes and import/export.
- Configurable update rate; no unnecessary high-frequency UI polling.
- Watches persist per ROM content identity.

### 7.9 Cheat formats and databases

- Implement FCEUX `.cht` import/export as a documented compatibility format, including disabled, read-substitution and compare semantics where unambiguous.
- Implement RetroArch/libretro `.cht` parser/export only after documenting the supported dialect and value encoding. The extension is not enough to assume file formats are identical.
- Preserve unsupported lines during import where feasible, or provide a detailed import report instead of silently discarding them.
- Store native cheats in a versioned FamCore format (TOML/JSON or another documented text format) keyed by ROM SHA-256.
- Never automatically download or activate external codes without user consent.
- If integrating libretro cheat data, attribute the source, retain its license, comply with CC BY-SA 4.0 and make its provenance visible. Do not mix its data into FamCore-authored data without clear separation.

---

## 8. Core emulation architecture and correctness

### 8.1 Crate/workspace boundaries

Proposed workspace (adjust only through an ADR):

```text
famcore/
├── Cargo.toml
├── Cargo.lock
├── rust-toolchain.toml            # only if a pinned toolchain is truly required
├── Jenkinsfile
├── .gitignore
├── README.md
├── docs/
│   ├── specification/
│   ├── architecture/adr/
│   ├── user-guide/
│   └── development/
├── crates/
│   ├── famcore-core/              # machine, bus, scheduler, CPU/PPU/APU contracts
│   ├── famcore-cartridge/         # iNES/NES2 parsing and ROM identity
│   ├── famcore-mappers/           # mapper implementations, unless merged into core
│   ├── famcore-cheats/            # code parsing, rule model, search/watch primitives
│   ├── famcore-persistence/       # SRAM, state file format, atomic storage
│   ├── famcore-frontend/          # egui application shell, menus and dialogs
│   ├── famcore-renderer/          # GPU and software presentation paths
│   ├── famcore-audio/             # CPAL integration, ring buffer, resampler
│   ├── famcore-input/             # keyboard/controller mapping
│   ├── famcore-debugger/          # breakpoints, trace, viewers and inspector APIs
│   └── famcore-app/               # CLI, config, app lifecycle, binary
├── tests/
├── benches/
└── scripts/
```

This is a target boundary, not a mandate to create a dozen tiny crates immediately. Start with clear dependency direction and split crates only when it reduces coupling or provides independent testing/reuse.

### 8.2 CPU — Ricoh 2A03/2A07

- 6502-compatible 8-bit CPU with correct A/X/Y/S/P registers and 16-bit PC.
- Official and relevant unofficial opcodes, addressing modes, page-crossing penalties and observable dummy reads/writes.
- Correct flag behavior; decimal arithmetic disabled as on 2A03/2A07 even though the status flag exists.
- IRQ, NMI, reset, BRK and bus-visible interrupt timing.
- OAM DMA and DMC DMA interactions/stalls.
- Core accesses the bus through one defined abstraction; do not bypass observable bus side effects.
- Start with a cycle-accountable interpreter/micro-operation model. JIT/dynarec is not required for v1.0.

### 8.3 Scheduler and bus

- Central deterministic scheduler owns virtual time.
- Region-specific rational clock relationships/phase accumulators; do not hardcode a universal 3:1 ratio.
- Order CPU, PPU, APU, DMA, IRQ/NMI and mapper bus events correctly.
- Wall-clock is used only to pace host presentation/audio, never as the source of virtual CPU/PPU time.
- Test scanline/frame/vblank/odd-frame/DMA boundaries and bus-visible side effects.

### 8.4 PPU

- 256×240 visible output.
- Dot/scanline model with registers, latches, scroll, nametable, attribute, pattern and palette memory.
- Background fetch pipeline, sprite evaluation, OAM, sprite priority, sprite-0 hit and overflow quirks.
- Vblank/NMI timing, pre-render scanline and relevant odd-frame behavior.
- Mapper observation hooks for PPU address/A12 where required (e.g. MMC3 IRQ).
- A reusable framebuffer. GPU is not used to compute emulated PPU state; it presents/scales output.

### 8.5 APU

- Pulse 1/2, Triangle, Noise and DMC.
- Correct frame counter, channel sequencer, envelope/length/sweep/linear counter, DMC fetch/IRQ and DMA interaction.
- Region-specific timing.
- Resample to host audio device outside an unbounded or blocking real-time callback.
- No allocation, logging, file I/O or contended mutex in audio callback.

### 8.6 Cartridge and mappers

- iNES and NES 2.0 parsing with overflow checks, strict length validation and clear errors.
- Mapper/submapper, trainer, PRG/CHR ROM/RAM/NVRAM, mirroring, battery and region/timing metadata.
- First-wave mapper set: NROM, MMC1, UxROM, CNROM, MMC3 and AxROM, then prioritize from test coverage and compatibility evidence.
- Mapper interface must cover CPU/PPU mappings, bus observations, mirroring, IRQ and expansion audio where relevant.
- No public dynamic plugin ABI in v1.0. Use safe enum/specialized dispatch where measured performance requires it.

### 8.7 Controllers

- Two standard NES/Famicom controller ports with correct strobe/serial behavior.
- Keyboard and USB gamepads; hot-plug and profile persistence.
- Turbo/autofire is host-side and must not break deterministic input recording.
- Four Score, Zapper and Famicom expansion devices are future scope unless existing core already supports them cleanly.

---

## 9. Adaptive performance architecture

### 9.1 Hardware capability detection

Detect at startup and expose in Diagnostics:

- OS, kernel and process architecture;
- CPU vendor/model string for display only, core count and supported feature flags;
- relevant SIMD features via runtime detection;
- available memory when reliably queryable;
- GPU adapters, API support and resource limits;
- audio devices, host backend and formats;
- active renderer/audio backend and fallback reason.

Do not assume a GPU is usable merely because one is listed. Attempt actual backend initialization and keep a tested fallback. Do not require AVX/AVX2 for the baseline x86_64 executable; the agreed legacy test class is Core 2 Duo (SSE2 baseline). On AArch64, use NEON only where detected/guaranteed and measured.

### 9.2 Render paths

- Software framebuffer/presenter is a first-class supported path.
- GPU path may use WGPU and/or Glow/OpenGL according to verified adapter support.
- GPU accelerates presentation, scaling, shaders and effects; it does not determine emulated PPU state.
- Automatic renderer selection tries a safe supported path and persists the actual selected backend. If the forced backend fails, show a clear reason and allow fallback.
- Shader effects are disabled on Legacy preset unless explicitly enabled.
- Benchmark full pipeline including framebuffer upload; the GPU path is not automatically faster for a 256×240 source.

### 9.3 CPU/SIMD paths

SIMD is appropriate for measured independent operations such as pixel conversion, scaling, selected filters and audio processing. Do not vectorize the 6502 interpreter just for marketing; branch-heavy instruction execution may favor optimized scalar code. Every optimized path must pass the same correctness suite as baseline and be selected through runtime feature detection.

### 9.4 Threading

- Keep deterministic CPU/PPU/APU scheduling on the emulation thread unless a measured, correctness-preserving partition is proven.
- Audio callback consumes from a bounded SPSC queue.
- UI/event thread must not block on emulation work.
- ROM/archive loading, state compression and file writes may run on workers with explicit hand-off boundaries.
- Bound all queues; if UI is slow, drop stale presentation frames rather than accumulating unbounded latency.

### 9.5 Runtime adaptation

Runtime monitoring may change optional host-side effects: disable expensive shaders, reduce UI animations, switch presentation path when safely reinitializable, adjust audio buffer preset, or enable user-authorized presentation frameskip. It must never change emulated clocks, skip virtual cycles, alter region timing or silently enable overclocking.

### 9.6 Performance targets and measurement

The following are goals pending measurement, not guarantees:

- Stable full-speed NTSC and PAL with sound on Core 2 Duo-class reference hardware.
- Core memory target <=64 MiB where practical; base app target <=128 MiB RSS, measured and reported separately from driver allocations.
- Frame compute p95 target <=8 ms on the legacy reference system for the agreed baseline test set.
- 30-minute audio/gameplay stability test with no recurring underruns.
- Performance benchmarks for baseline renderer and GPU renderer; compare CPU time, presentation time, p95/p99 frame time and RSS.

No release claim may cite these figures until a Jenkins report on actual reference hardware exists. If exact hardware is not available in Jenkins, mark the result `not measured`, never `passed`.

---

## 10. Linux integration and CLI

- Installable Linux desktop app with `.desktop` entry and application icon.
- Optional file associations for supported raw ROM formats and `.zip`; association must not hijack arbitrary ZIP files without user consent.
- CLI entry points for `--help`, `--version`, `--list-backends`, `--diagnostics`, opening a ROM/archive/selected archive entry, region override and headless test execution.
- Headless mode must be usable by automated ROM tests without creating a window or audio device.
- XDG paths for config, data, cache and logs. Support portable mode.
- Keep ROM paths, save data, save states, cheats, screenshots and logs in separate documented folders.
- No network requirement for normal operation.

---

## 11. CI and release engineering — local Jenkins is authoritative

### 11.1 Mandatory infrastructure rule

**All FamCore CI checks, test execution, packaging and release builds run on the user's local/self-hosted Jenkins installation. Do not create or rely on GitHub Actions workflows for CI/builds.** GitHub remains the source-control and review host. Jenkins must report branch/PR commit status back to GitHub so the relevant commit and PR display the Jenkins result.

The repository must contain a `Jenkinsfile` defining the pipeline. The user manages Jenkins and its agent capacity. Pipeline must not attempt to provision external paid runners or trigger GitHub Actions.

### 11.2 Jenkins API credentials in workspace `.env`

The Jenkins login and API token are stored in the user's local workspace `.env` file. This file is secret-bearing and must never be committed.

Required repository hygiene:

```gitignore
# Local secrets and environment files
.env
.env.*
!.env.example
```

Add these rules to the repository-root `.gitignore` (merge with any existing rules; do not overwrite unrelated ignore entries). Add `.env` to the ignore file before any secret values are placed in the workspace. Do not create a real `.env` and do not ask the user to paste its contents into chat or logs.

Expected variable names for scripts that need to call the Jenkins REST API:

- `JENKINS_URL`
- `JENKINS_USER`
- `JENKINS_API_TOKEN`

Before using these names, inspect the existing local `.env` and preserve its established variable names if different. Never print values, never enable shell tracing around secret loading, never dump the whole environment, and never include the token in build artifacts or GitHub comments. Use least privilege for the Jenkins account/token. A token used by an external development agent to query/trigger builds is distinct from credentials Jenkins jobs may require internally; use Jenkins credentials storage for job-side secrets.

If a workspace `.env` is not located at the repository root, the workspace-level ignore file must still prevent that file from being committed. If the `.env` is already tracked, adding it to `.gitignore` is not enough: remove it from the Git index without deleting the local file, and rotate any credentials that may have been exposed.

### 11.3 Pipeline stages

At minimum:

1. **Checkout** — exact commit SHA, clean workspace, record branch and PR metadata.
2. **Environment audit** — Rust toolchain, Linux distribution, CPU architecture, installed system packages; never log secrets.
3. **Format** — `cargo fmt --all -- --check`.
4. **Static analysis** — `cargo clippy --workspace --all-targets --all-features -- -D warnings` (adjust feature matrix only through ADR).
5. **Unit/integration tests** — `cargo test --workspace --all-features` plus dedicated headless ROM/test harness.
6. **Architecture checks** — forbid core -> GUI/audio/window-system dependencies; verify `.env` not tracked; optionally cargo-deny/license audit.
7. **Build debug** — debug build for quick developer feedback.
8. **Build release** — release build and strip/package as appropriate.
9. **Performance tests** — stable benchmark suite, publish reports; do not make noisy performance tests flaky blockers until variance is characterized.
10. **Package** — Linux artifacts for x86_64 and AArch64 when matching agents/toolchains are available.
11. **Artifact fingerprinting** — record SHA-256 checksums, toolchain, commit SHA and build metadata.
12. **GitHub status reporting** — publish Jenkins result on the exact commit/PR.

### 11.4 Triggering and status

- Preferred trigger: GitHub webhook to Jenkins Multibranch Pipeline or the configured Jenkins job.
- Branch and PR builds must be isolated by workspace/commit and must not overwrite each other's artifacts.
- `main` must receive full required checks before release.
- Build status is read from Jenkins and mirrored to GitHub commit/PR status. GitHub Actions are not the CI authority.
- The implementation agent must inspect Jenkins build status and console output before claiming a task is validated.
- If Jenkins is unavailable, state that CI is blocked/unverified; local command success is not a Jenkins pass.

### 11.5 Release pipeline

- Tag-triggered or manually approved release job.
- Clean source checkout at tagged commit.
- Re-run all required tests.
- Produce deterministic/reproducible artifacts where practical.
- Attach checksums, build manifest, changelog and known limitations.
- No release based solely on a developer workstation build.
- No automatic release on every push to `main` unless the owner explicitly configures it.

---

## 12. Testing and quality requirements

### 12.1 Core correctness

- CPU instruction tests including unofficial opcodes and edge cases.
- Bus access and dummy read/write tests.
- Interrupt, DMA and IRQ/NMI timing tests.
- PPU register/scroll/vblank/sprite-0/overflow/odd-frame test ROMs.
- APU channel, frame counter, DMC and audio sample consistency tests.
- Mapper bank switching, IRQ and mirroring tests.
- NTSC/PAL frame and scheduler tests.
- Save-state round-trip at arbitrary mid-frame points, followed by deterministic output/state comparison.
- Cheat decoder/encoder known vectors, conditional and bank-switch tests, cheat search filter tests.
- ZIP parser fuzzing, malformed archive tests, CRC mismatch, size/ratio limits, multi-ROM archive selection tests.

### 12.2 Integration and user flows

Automate where possible:

- launch raw ROM;
- launch the only valid ROM inside ZIP;
- choose one ROM among several in ZIP;
- recover from invalid ROM/invalid archive without crash;
- save/load numbered state and resume state;
- preserve SRAM across restart;
- import/export FCEUX cheat file and enable/disable a cheat;
- decode and encode Game Genie test vectors;
- keyboard/gamepad remap and hot-plug;
- forced unavailable renderer falls back with message;
- Simple/Advanced/Developer settings selector preserves values;
- per-game override does not mutate global settings;
- UI state is restored after restart.

### 12.3 Performance and legacy hardware

- Maintain a named reference hardware inventory. Initially target Core 2 Duo-class x86_64, 2 GiB RAM and integrated graphics; record exact CPU, GPU, distro, kernel and driver for each measured machine.
- Use real hardware tests whenever available. CPU emulation alone or a virtual machine does not prove old-GPU compatibility.
- Benchmark headless core separately from frontend/presentation and full application.
- Record median, p95, p99, CPU%, RSS and audio underruns.
- Use a repeatable reference ROM suite and fixed play sequences.
- Run a modern x86_64 job and an AArch64 job where Jenkins agents are available; distinguish cross-compile from native execution.

### 12.4 Security and robustness

- Fuzz ROM header parser, ZIP parser, cheat file parser and save-state decoder.
- No panic on malformed external input.
- Bounds check every length/offset before allocation or indexing.
- Bounded ZIP decompression and bounded save-state decompression.
- Save writes are atomic; failed writes preserve previous valid data.
- Do not load plugin code or scripts from ROM/archive sources.
- No secrets in repository, artifact metadata, logs, build manifest or diagnostics report.

---

## 13. Documentation and open-source project hygiene

Required repository docs:

- `README.md` — product description, platform status, build/test basics and feature status.
- `docs/specification/FAMCORE-TECHNICAL-SPECIFICATION.md` — this document.
- `docs/architecture/adr/` — accepted/declined architectural decisions.
- `docs/user-guide/` — first launch, library, controls, video/audio, save states, cheats, archives and advanced tools.
- `docs/development/` — workspace architecture, local build, Jenkins pipeline, testing, performance profiling and release process.
- `CONTRIBUTING.md` — PR expectations and coding standards.
- `SECURITY.md` — responsible disclosure and supported versions.
- License file only after the project owner chooses the license. TetaNES may be MIT/Apache, but that does not automatically decide FamCore's own license.

Do not commit commercial ROMs, BIOS images, screenshots/artwork with unclear rights, real `.env` files, API tokens or private build logs.

---

## 14. Roadmap and acceptance gates

### Phase 0 — Repository and architecture foundation

- Bootstrap public repository and root `.gitignore` (including `.env`).
- Add README, docs and Jenkinsfile.
- Read existing workspace `.env` only to identify variable names; never print values.
- Verify Jenkins connectivity and report a harmless test job/status if authorized; do not trigger expensive builds without necessity.
- Complete ADR: TetaNES core adoption versus independent core.
- Complete renderer/software fallback and audio backend spikes.
- Establish reference ROMs and test harness.

**Exit gate:** repository baseline committed, `.env` ignored, no secrets tracked, Jenkins can build and report status, core architecture decision recorded.

### Phase 1 — Core vertical slice

- Load one known-good NROM ROM.
- Deterministic headless execution and CPU/PPU output.
- NTSC scheduler prototype and baseline PPU output.
- Add minimal GUI that can open and run a game.

**Exit gate:** one legal homebrew/test ROM runs repeatably in headless and GUI modes; no unsupported timing claims.

### Phase 2 — Full game loop and persistence

- CPU/PPU/APU synchronization, audio, input.
- Battery-backed SRAM.
- Versioned save states, slot manager and quick actions.
- NTSC/PAL.

**Exit gate:** state round-trip and SRAM persistence tests pass; stable gameplay and audio test.

### Phase 3 — Frontend and settings completion

- Main screen, library, menus, overlay, Simple/Advanced/Developer views.
- Global/per-system/per-game settings.
- Keyboard/gamepad navigation and remapping.
- Video/audio settings and software fallback.

**Exit gate:** first-time user flow and expert flow pass manual acceptance; all settings have default/help/search.

### Phase 4 — Archives, cheats and advanced tools

- ZIP browser and secure in-memory ROM loading.
- Game Genie encoder/decoder and active cheat manager.
- Raw cheats, RAM Search and Memory Watch.
- Debugger and PPU viewers.

**Exit gate:** ZIP adversarial tests pass; cheat known vectors/import-export and memory-search workflow pass.

### Phase 5 — Compatibility and performance hardening

- Expand mapper coverage based on evidence.
- PPU/APU accuracy, diagnostic reports and regression suite.
- Legacy hardware benchmarks and AArch64 native build/test where available.
- Improve performance based on profiling.

**Exit gate:** agreed compatibility set and full-speed requirements are demonstrated, not assumed.

### Phase 6 — Release 1.0

- User documentation complete.
- Release artifacts x86_64 and AArch64 as supported by native Jenkins agents.
- Checksums, build manifest, licensing inventory and known-issues list.
- No P0/P1 defects in agreed scope.

**Exit gate:** Jenkins release pipeline green, legacy target measured, save/cheat/archive workflows stable, license/attribution review complete.

---

## 15. Architecture decisions to record (ADR backlog)

| ADR | Topic | Required evidence |
|---|---|---|
| ADR-001 | TetaNES `tetanes-core` vs own core | API/toolchain/license/mapper/timing/performance spike |
| ADR-002 | UI shell: eframe vs egui+winit | keyboard/gamepad navigation, multi-window tools, Linux integration |
| ADR-003 | Renderer: WGPU/Glow/software | old GPU initialization and framebuffer throughput |
| ADR-004 | Audio: CPAL and Linux backends | ALSA/PipeWire latency and build dependencies |
| ADR-005 | Core execution granularity | bus-cycle accuracy and test results |
| ADR-006 | NTSC/PAL/Dendy model | scheduler traces and regional test ROMs |
| ADR-007 | Save-state schema | stable chunk format, migration, transactional load |
| ADR-008 | Cheat interception model | Game Genie bank mapping, raw RAM timing, deterministic order |
| ADR-009 | ZIP library/limits | fuzzing and decompression benchmarks |
| ADR-010 | Rust dependency/MSRV policy | supported stable toolchain and reproducible Jenkins builds |
| ADR-011 | FamCore license | owner decision; compatibility of dependencies and assets |
| ADR-012 | Legacy performance reference | exact Core 2 Duo-class test machine and repeatable measurements |

---

## 16. DeepSeek API implementation protocol

DeepSeek must treat this specification as the product contract, but must not assume every decision is already technically proven.

1. Inspect the existing GitHub repository and workspace before creating files. Do not assume the repo is empty or replace existing work without checking.
2. Inspect the local Jenkins setup and the workspace `.env` variable names without displaying secret values.
3. Read the upstream TetaNES source/docs and write ADR-001 before beginning an independent CPU/PPU implementation.
4. Implement one coherent milestone at a time. Avoid generating large unreviewed code dumps or unrelated refactors.
5. For each milestone, list changed files, design decisions, tests run, Jenkins job/build URL and result, known gaps and next milestone.
6. Use token-efficient context: inspect only relevant files, request targeted diffs, summarize long logs, avoid re-sending unchanged specification sections, and do not repeatedly dump full source files.
7. Do not invent test results. A local `cargo test` is not a Jenkins pass.
8. Do not add GitHub Actions workflows. Jenkins is the CI/build authority.
9. Do not commit `.env`, credentials, commercial ROMs, BIOS, copyrighted test data or unlicensed cheat databases.
10. Do not claim the Core 2 Duo goal is satisfied until it has been tested on real reference hardware and the result is recorded.
11. Do not weaken tests, suppress clippy warnings broadly or alter emulation timing to make benchmarks pass.
12. Where this document conflicts with actual hardware evidence or a selected dependency's API, stop at the relevant decision boundary, document the discrepancy and propose an ADR rather than quietly inventing behavior.

---

## 17. Research references

These sources were consulted while preparing v0.2. They are references for behavior and feasibility, not permission to copy source code or redistribute assets.

- [FCEUX — Cheat Search](https://fceux.com/web/help/CheatSearch.html): cheat types, Game Genie/read substitution, RAM search and memory watch behavior.
- [FCEUX — Game Genie Encoder/Decoder](https://documentation.help/FCEUX/%7BACA99B5B-9CA3-4E69-B7F7-106D70CF76BF%7D.htm): NES Game Genie 6/8-character codes, PRG address range and compare byte.
- [FCEUX — Save State Format](https://fceux.com/web/help/fcs.html): chunked snapshot structure as a historical design reference; FamCore should own a new versioned format rather than depend on `.fcs` binary compatibility in v1.0.
- [FCEUX — Directories](https://fceux.com/web/help/Directories.html): separation of ROM, battery save, save-state, screenshot and cheat paths.
- [TetaNES repository](https://github.com/lukexor/tetanes): Rust/wgpu/egui project; dual Apache-2.0/MIT licenses are listed in the repository.
- [TetaNES `tetanes-core` docs](https://docs.rs/crate/tetanes-core/latest): standalone core, NTSC/PAL/Dendy, iNES/NES 2.0, mappers, Game Genie, save states and battery-backed RAM.
- [Mesen Libretro documentation](https://docs.libretro.com/library/mesen/): NES/Famicom compatibility, save states, cheats and ZIP/7z capability; lists GPLv3 for the core.
- [Libretro cheat documentation](https://docs.libretro.com/guides/cheat-codes/): frontend-handled versus emulator-handled cheats and user workflow.
- [libretro-database repository](https://github.com/libretro/libretro-database): cheat data repository; GitHub lists CC BY-SA 4.0.
- [NESdev Wiki — 2A03](https://www.nesdev.org/wiki/2A03), [CPU ALL](https://www.nesdev.org/wiki/CPU_ALL), [PPU rendering](https://www.nesdev.org/wiki/PPU_rendering), [NES 2.0](https://www.nesdev.org/wiki/NES_2.0): hardware behavior and region metadata.
- [eframe Renderer API](https://docs.rs/eframe/latest/eframe/enum.Renderer.html): available GUI renderer choices.
- [CPAL](https://github.com/RustAudio/cpal): Rust audio output abstraction.

### 17.1 Research conclusions

- A native NES cheat subsystem is feasible. FCEUX documents the needed cheat/search/watch workflows; Game Genie encoding is small enough to implement and test independently.
- TetaNES is the highest-relevance candidate for avoiding duplicated Rust core work. Adoption must be decided by ADR-001, not assumed.
- ZIP loading is an established emulator capability (Mesen documents 7z/zip support) and is suitable for direct in-archive ROM selection without arbitrary disk extraction.
- Save states and battery-backed saves must remain separate user-facing and technical concepts.
- FCEUX `.fcs` is a chunked, emulator-specific historical format; FamCore should create a new state format and only consider importing/exporting other emulator states as a later compatibility feature.
- Cheat database content has separate licensing obligations from cheat-engine code. Start with user-created cheats and formats; treat external databases as opt-in licensed content.

---

**End of specification — v0.2.**