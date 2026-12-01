//! Player 1 input and sample-rate boundary tests.
//!
//! The fixture is a synthetic NROM whose program reads the controller at every vblank and writes
//! the 8-bit button state into the top-left nametable tile. Tile `n` is drawn as the binary
//! pattern of `n`, so every distinct button combination changes the rendered frame.

use std::io::Cursor;

use famcore_core::{Button, Error, Machine, Region};

/// Program at `$8000`: palette, clear nametable, enable background, then read the controller and
/// write its byte to `$2000` each vblank.
const PROGRAM: [u8; 125] = [
    0x78, 0xD8, 0xA2, 0xFF, 0x9A, 0x2C, 0x02, 0x20, 0x2C, 0x02, 0x20, 0x2C, 0x02, 0x20, 0x10, 0xFB,
    0xA9, 0x3F, 0x8D, 0x06, 0x20, 0xA9, 0x00, 0x8D, 0x06, 0x20, 0xA9, 0x0F, 0x8D, 0x07, 0x20, 0xA9,
    0x30, 0x8D, 0x07, 0x20, 0xA9, 0x16, 0x8D, 0x07, 0x20, 0xA9, 0x27, 0x8D, 0x07, 0x20, 0xA9, 0x20,
    0x8D, 0x06, 0x20, 0xA9, 0x00, 0x8D, 0x06, 0x20, 0xA9, 0x00, 0xA0, 0x04, 0xA2, 0x00, 0x8D, 0x07,
    0x20, 0xE8, 0xD0, 0xFA, 0x88, 0xD0, 0xF5, 0xA9, 0x0A, 0x8D, 0x01, 0x20, 0xA9, 0x00, 0x8D, 0x00,
    0x20, 0x2C, 0x02, 0x20, 0x10, 0xFB, 0xA9, 0x01, 0x8D, 0x16, 0x40, 0xA9, 0x00, 0x8D, 0x16, 0x40,
    0xA2, 0x08, 0xAD, 0x16, 0x40, 0x4A, 0x26, 0x00, 0xCA, 0xD0, 0xF7, 0xA9, 0x20, 0x8D, 0x06, 0x20,
    0xA9, 0x00, 0x8D, 0x06, 0x20, 0xA5, 0x00, 0x8D, 0x07, 0x20, 0x4C, 0x51, 0x00,
];

const RESET_VECTOR: u16 = 0x8000;
const MAIN_LOOP: u16 = 0x8051;

fn input_rom() -> Vec<u8> {
    let mut rom = Vec::with_capacity(16 + 16 * 1024 + 8 * 1024);
    rom.extend_from_slice(b"NES\x1A");
    rom.push(1);
    rom.push(1);
    rom.extend_from_slice(&[0; 10]);

    let prg = rom.len();
    rom.extend_from_slice(&PROGRAM);
    rom.resize(prg + 16 * 1024, 0xEA);
    let vectors = prg + 0x3FFA;
    rom[vectors..vectors + 2].copy_from_slice(&MAIN_LOOP.to_le_bytes());
    rom[vectors + 2..vectors + 4].copy_from_slice(&RESET_VECTOR.to_le_bytes());
    rom[vectors + 4..vectors + 6].copy_from_slice(&MAIN_LOOP.to_le_bytes());

    // 256 distinct tiles: tile `n` is eight rows of the bits of `n` in colour 1.
    let chr = rom.len();
    rom.resize(chr + 8 * 1024, 0);
    for tile in 0..256u16 {
        let base = chr + tile as usize * 16;
        for row in 0..8 {
            rom[base + row] = tile as u8;
        }
    }
    rom
}

fn machine() -> Machine {
    let rom = input_rom();
    let mut cursor = Cursor::new(rom);
    let mut machine = Machine::new(Region::Ntsc);
    machine
        .load_rom("input-test.nes", &mut cursor)
        .expect("valid");
    machine
}

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn frame(machine: &mut Machine) -> u64 {
    fnv1a(machine.frame_rgba())
}

#[test]
fn every_button_changes_the_frame_and_release_restores_it() {
    let mut machine = machine();
    machine.run_frames(4).expect("frames run");
    let baseline = frame(&mut machine);

    for button in Button::ALL {
        machine.set_player_one_button(button, true);
        assert!(machine.player_one_button(button), "{button:?} reports held");
        machine.run_frames(3).expect("frames run");
        let pressed = frame(&mut machine);
        assert_ne!(pressed, baseline, "{button:?} must change emulated output");

        machine.set_player_one_button(button, false);
        assert!(
            !machine.player_one_button(button),
            "{button:?} reports released"
        );
        machine.run_frames(3).expect("frames run");
        assert_eq!(frame(&mut machine), baseline, "{button:?} release restores");
    }
}

#[test]
fn release_all_clears_every_held_button() {
    let mut machine = machine();
    for button in Button::ALL {
        machine.set_player_one_button(button, true);
    }
    machine.release_player_one_buttons();
    for button in Button::ALL {
        assert!(!machine.player_one_button(button), "{button:?} released");
    }
}

#[test]
fn simultaneous_buttons_compose() {
    let mut machine = machine();
    machine.run_frames(4).expect("frames run");
    let baseline = frame(&mut machine);

    machine.set_player_one_button(Button::A, true);
    machine.run_frames(3).expect("frames run");
    let only_a = frame(&mut machine);

    machine.set_player_one_button(Button::Right, true);
    machine.run_frames(3).expect("frames run");
    let a_and_right = frame(&mut machine);

    assert_ne!(only_a, baseline);
    assert_ne!(
        a_and_right, only_a,
        "the second button must also be visible"
    );
}

#[test]
fn audio_sample_rate_rejects_invalid_values_without_panicking() {
    let mut machine = machine();
    for invalid in [
        0.0,
        -1.0,
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        famcore_core::MAX_AUDIO_SAMPLE_RATE + 1.0,
    ] {
        let error = machine.set_audio_sample_rate(invalid).unwrap_err();
        assert!(
            matches!(error, Error::InvalidSampleRate(_)),
            "got {error:?}"
        );
    }
    machine.set_audio_sample_rate(48_000.0).expect("48 kHz");
    machine.set_audio_sample_rate(44_100.0).expect("44.1 kHz");
}
