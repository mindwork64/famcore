//! Region resolution and mid-frame determinism at the FamCore boundary.

use std::io::Cursor;

use famcore_core::{Button, Error, Machine, Region};

fn rom(tv_mode: u8, nes2: bool) -> Vec<u8> {
    let mut rom = vec![0u8; 16 + 16 * 1024 + 8 * 1024];
    rom[0..4].copy_from_slice(b"NES\x1A");
    rom[4] = 1; // 16 KiB PRG
    rom[5] = 1; // 8 KiB CHR
    if nes2 {
        rom[7] = 0x08;
        rom[12] = tv_mode;
    }
    // Reset: JMP $8000; NMI/IRQ also point at the idle loop.
    rom[16..19].copy_from_slice(&[0x4C, 0x00, 0x80]);
    let vectors = 16 + 0x3FFA;
    rom[vectors..vectors + 2].copy_from_slice(&0x8000u16.to_le_bytes());
    rom[vectors + 2..vectors + 4].copy_from_slice(&0x8000u16.to_le_bytes());
    rom[vectors + 4..vectors + 6].copy_from_slice(&0x8000u16.to_le_bytes());
    rom
}

fn load(machine: &mut Machine, bytes: &[u8]) -> famcore_core::RomInfo {
    let mut cursor = Cursor::new(bytes.to_vec());
    machine
        .load_rom("region-test.nes", &mut cursor)
        .expect("load")
}

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[test]
fn auto_resolves_from_rom_and_explicit_override_wins() {
    let ntsc = rom(0, true);
    let pal = rom(1, true);

    let mut auto = Machine::new(Region::Auto);
    let info = load(&mut auto, &ntsc);
    assert_eq!(info.region, Region::Ntsc);
    assert_eq!(auto.region(), Some(Region::Ntsc));
    assert_eq!(auto.frame_nanos(), Some(16_639_264));

    let mut pal_auto = Machine::new(Region::Auto);
    let info = load(&mut pal_auto, &pal);
    assert_eq!(info.region, Region::Pal);
    assert_eq!(pal_auto.region(), Some(Region::Pal));
    assert_eq!(pal_auto.frame_nanos(), Some(19_997_209));

    let mut forced_pal = Machine::new(Region::Pal);
    let info = load(&mut forced_pal, &ntsc);
    assert_eq!(info.region, Region::Ntsc, "header is still reported");
    assert_eq!(
        forced_pal.region(),
        Some(Region::Pal),
        "explicit override wins"
    );
    assert_eq!(forced_pal.frame_nanos(), Some(19_997_209));

    let mut forced_ntsc = Machine::new(Region::Ntsc);
    load(&mut forced_ntsc, &pal);
    assert_eq!(forced_ntsc.region(), Some(Region::Ntsc));
    assert_eq!(forced_ntsc.frame_nanos(), Some(16_639_264));
}

#[test]
fn dendy_is_rejected_instead_of_being_treated_as_ntsc_or_pal() {
    let mut machine = Machine::new(Region::Auto);
    let error = load_err(&mut machine, &rom(3, true));
    assert!(
        matches!(error, Error::UnsupportedRegion("Dendy")),
        "{error:?}"
    );
    assert_eq!(machine.region(), None);
}

fn load_err(machine: &mut Machine, bytes: &[u8]) -> Error {
    let mut cursor = Cursor::new(bytes.to_vec());
    machine.load_rom("dendy.nes", &mut cursor).unwrap_err()
}

#[test]
fn clock_instr_steps_without_advancing_the_frame_counter() {
    let mut machine = Machine::new(Region::Ntsc);
    load(&mut machine, &rom(0, true));
    let before = machine.frames();
    for _ in 0..100 {
        machine.clock_instr().expect("instruction");
    }
    assert_eq!(machine.frames(), before);
}

#[test]
fn mid_frame_state_round_trip_continues_deterministically() {
    let bytes = rom(0, true);

    let mut first = Machine::new(Region::Ntsc);
    load(&mut first, &bytes);
    first.run_frames(2).expect("frames");
    for _ in 0..500 {
        first.clock_instr().expect("step");
    }
    let saved_frames = first.frames();
    let state = first.save_state().expect("state");

    // Continuing the source machine and restoring the same point must produce the same frames and
    // audio from here on.
    first.run_frames(3).expect("frames");
    let expected_frame = fnv1a(first.frame_rgba());
    let expected_audio = first.audio_samples().to_vec();

    let mut second = Machine::new(Region::Ntsc);
    load(&mut second, &bytes);
    second.load_state(&state).expect("state loads");
    second.set_frame_counter(saved_frames);
    assert_eq!(second.frames(), saved_frames);
    second.run_frames(3).expect("frames");
    assert_eq!(fnv1a(second.frame_rgba()), expected_frame);
    assert_eq!(second.audio_samples(), expected_audio);

    // Input state after restore is unchanged by a failed load (existing behaviour).
    let before = second.frames();
    let expected = fnv1a(second.frame_rgba());
    assert!(second.load_state(b"not a state").is_err());
    assert_eq!(second.frames(), before);
    assert_eq!(fnv1a(second.frame_rgba()), expected);
    let _ = Button::ALL;
}
