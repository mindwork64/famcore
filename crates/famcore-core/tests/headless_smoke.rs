//! Headless smoke tests proving the FamCore boundary drives the pinned engine.
//!
//! The fixture is a synthetic NROM cartridge assembled byte by byte in this file. It contains no
//! third-party ROM data: it draws a striped background from an in-memory program so a real PPU
//! frame can be observed, hashed and restored.

use std::collections::HashSet;
use std::io::{Cursor, Read};

use famcore_core::{Error, FRAME_HEIGHT, FRAME_RGBA_BYTES, FRAME_WIDTH, Machine, Region};

/// Program bytes for the synthetic cartridge, executing at `$8000`.
///
/// Waits for vblank, writes a four-colour background palette, fills the nametable with tile 1,
/// clears the attribute table, enables background rendering, then loops forever. The final
/// `JMP` operand is patched to the label address by the assembler used to produce this array.
const PROGRAM: [u8; 112] = [
    0x78, 0xD8, 0xA2, 0xFF, 0x9A, 0x2C, 0x02, 0x20, 0x2C, 0x02, 0x20, 0x2C, 0x02, 0x20, 0x10, 0xFB,
    0xA9, 0x3F, 0x8D, 0x06, 0x20, 0xA9, 0x00, 0x8D, 0x06, 0x20, 0xA9, 0x0F, 0x8D, 0x07, 0x20, 0xA9,
    0x30, 0x8D, 0x07, 0x20, 0xA9, 0x16, 0x8D, 0x07, 0x20, 0xA9, 0x27, 0x8D, 0x07, 0x20, 0xA9, 0x20,
    0x8D, 0x06, 0x20, 0xA9, 0x00, 0x8D, 0x06, 0x20, 0xA9, 0x01, 0xA0, 0x03, 0xA2, 0x00, 0x8D, 0x07,
    0x20, 0xE8, 0xD0, 0xFA, 0x88, 0xD0, 0xF5, 0xA2, 0xC0, 0x8D, 0x07, 0x20, 0xCA, 0xD0, 0xFA, 0xA9,
    0x23, 0x8D, 0x06, 0x20, 0xA9, 0xC0, 0x8D, 0x06, 0x20, 0xA9, 0x00, 0xA2, 0x40, 0x8D, 0x07, 0x20,
    0xCA, 0xD0, 0xFA, 0xA9, 0x0A, 0x8D, 0x01, 0x20, 0xA9, 0x00, 0x8D, 0x00, 0x20, 0x4C, 0x6D, 0x00,
];

const RESET_VECTOR: u16 = 0x8000;
const IDLE_LOOP: u16 = 0x806D;

/// Builds a valid iNES NROM image: one 16 KiB PRG bank and one 8 KiB CHR bank.
fn synthetic_nrom(battery: bool) -> Vec<u8> {
    let mut rom = Vec::with_capacity(16 + 16 * 1024 + 8 * 1024);
    rom.extend_from_slice(b"NES\x1A");
    rom.push(1); // 1 x 16 KiB PRG ROM
    rom.push(1); // 1 x 8 KiB CHR ROM
    rom.push(if battery { 0x02 } else { 0x00 }); // horizontal mirroring, optional battery
    rom.extend_from_slice(&[0; 9]);

    let prg = rom.len();
    rom.extend_from_slice(&PROGRAM);
    rom.resize(prg + 16 * 1024, 0xEA); // NOP padding
    let vectors = prg + 0x3FFA;
    rom[vectors..vectors + 2].copy_from_slice(&IDLE_LOOP.to_le_bytes()); // NMI
    rom[vectors + 2..vectors + 4].copy_from_slice(&RESET_VECTOR.to_le_bytes());
    rom[vectors + 4..vectors + 6].copy_from_slice(&IDLE_LOOP.to_le_bytes()); // IRQ

    // Tile 1: alternating dots on the first bit plane, blank second plane, so background
    // pixels use palette index 1.
    let chr = rom.len();
    rom.resize(chr + 8 * 1024, 0);
    rom[chr + 16..chr + 24].copy_from_slice(&[0xAA, 0x55, 0xAA, 0x55, 0xAA, 0x55, 0xAA, 0x55]);
    rom
}

/// A `Read`-only view of ROM bytes. Loading through this proves the boundary needs no seeking or
/// filesystem access, which is what a selected ZIP entry provides.
struct ReadOnlyBytes<'a>(&'a [u8]);

impl Read for ReadOnlyBytes<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let copied = self.0.read(buf)?;
        Ok(copied)
    }
}

fn load(machine: &mut Machine, rom: &[u8]) -> famcore_core::RomInfo {
    let mut reader = ReadOnlyBytes(rom);
    machine
        .load_rom("synthetic-nrom.nes", &mut reader)
        .expect("synthetic NROM is valid")
}

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn distinct_colors(frame: &[u8]) -> HashSet<u32> {
    frame
        .as_chunks::<4>()
        .0
        .iter()
        .map(|pixel| u32::from_be_bytes([0, pixel[0], pixel[1], pixel[2]]))
        .collect()
}

#[test]
fn synthetic_nrom_runs_headless_and_is_deterministic() {
    let rom = synthetic_nrom(false);

    let mut first = Machine::new(Region::Ntsc);
    let info = load(&mut first, &rom);
    assert_eq!(info.name, "synthetic-nrom.nes");
    assert_eq!(info.region, Region::Ntsc);
    assert!(!info.battery_backed, "header declares no battery");

    let frames = first.run_frames(60).expect("frames run");
    assert_eq!(frames, 60);
    assert!(
        !first.audio_samples().is_empty(),
        "the boundary must generate samples for a frontend to play"
    );

    let frame = first.frame_rgba();
    assert_eq!(frame.len(), FRAME_RGBA_BYTES);
    assert_eq!(FRAME_RGBA_BYTES, FRAME_WIDTH * FRAME_HEIGHT * 4);
    assert!(
        distinct_colors(frame).len() >= 2,
        "a real PPU frame should not be one flat colour"
    );
    let hash = fnv1a(frame);

    let mut second = Machine::new(Region::Ntsc);
    load(&mut second, &rom);
    second.run_frames(60).expect("frames run");
    assert_eq!(
        hash,
        fnv1a(second.frame_rgba()),
        "identical machine and input must render identically"
    );
}

#[test]
fn save_state_round_trip_resumes_identically() {
    let rom = synthetic_nrom(false);

    let mut reference = Machine::new(Region::Ntsc);
    load(&mut reference, &rom);
    reference.run_frames(10).expect("frames run");
    let state = reference.save_state().expect("state serializes");
    assert!(!state.is_empty(), "state carries the machine");
    reference.run_frames(20).expect("frames run");
    let expected = fnv1a(reference.frame_rgba());

    let mut restored = Machine::new(Region::Ntsc);
    load(&mut restored, &rom);
    restored.run_frames(10).expect("frames run");
    restored.load_state(&state).expect("state loads");
    restored.run_frames(20).expect("frames run");
    assert_eq!(
        expected,
        fnv1a(restored.frame_rgba()),
        "a restored machine follows the same path"
    );
}

#[test]
fn failed_state_load_leaves_the_machine_unchanged() {
    let rom = synthetic_nrom(false);

    let mut expected = Machine::new(Region::Ntsc);
    load(&mut expected, &rom);
    expected.run_frames(10).expect("frames run");
    expected.run_frame().expect("frame runs");
    let expected = fnv1a(expected.frame_rgba());

    let mut machine = Machine::new(Region::Ntsc);
    load(&mut machine, &rom);
    machine.run_frames(10).expect("frames run");
    let error = machine.load_state(b"not a save state").unwrap_err();
    assert!(matches!(error, Error::LoadState(_)), "got {error:?}");
    machine.run_frame().expect("frame runs");
    assert_eq!(
        expected,
        fnv1a(machine.frame_rgba()),
        "a rejected state must not move the console"
    );
}

#[test]
fn battery_ram_is_exposed_separately_from_save_states() {
    let rom = synthetic_nrom(true);

    let mut machine = Machine::new(Region::Ntsc);
    let info = load(&mut machine, &rom);
    assert!(info.battery_backed, "header declares a battery");

    let len = machine.battery_ram().len();
    assert!(len > 0, "a battery-backed NROM allocates PRG-RAM");
    machine.set_battery_ram(&vec![0xA5; len]);
    assert_eq!(machine.battery_ram(), vec![0xA5; len].as_slice());
}

#[test]
fn rom_can_be_loaded_from_a_cursor_like_any_archive_entry() {
    let rom = synthetic_nrom(false);
    let mut machine = Machine::new(Region::Ntsc);
    let mut cursor = Cursor::new(rom);
    machine
        .load_rom("entry.nes", &mut cursor)
        .expect("cursor loads");
    machine.run_frame().expect("frame runs");
}
