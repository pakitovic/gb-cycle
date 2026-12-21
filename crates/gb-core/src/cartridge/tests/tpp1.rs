use super::*;

const TPP1_TEST_RAM_CODE_TWO_BANKS: u8 = 0x02;

/// Builds a TPP1 image with every 16 KiB bank tagged by its bank number at
/// offsets 0x0000 (low byte) and 0x0001 (high byte), plus the extended header.
fn build_tpp1_rom(rom_size_code: u8, ram_size_code: u8, features: u8) -> Vec<u8> {
    let rom_len = NO_MBC_SUPPORTED_ROM_BYTES << rom_size_code;
    let mut rom = build_test_rom(
        rom_len,
        TPP1_CARTRIDGE_TYPE,
        rom_size_code,
        TPP1_RAM_SIZE_SIGNATURE,
    );
    rom[DESTINATION_CODE_ADDRESS] = TPP1_DESTINATION_SIGNATURE;
    for bank in 0..rom_len / ROM_BANK_BYTES {
        let start = bank * ROM_BANK_BYTES;
        rom[start] = bank as u8;
        rom[start + 1] = (bank >> 8) as u8;
    }
    rom[TPP1_MAJOR_VERSION_ADDRESS] = TPP1_SUPPORTED_MAJOR_VERSION;
    rom[TPP1_MINOR_VERSION_ADDRESS] = TPP1_SUPPORTED_MINOR_VERSION;
    rom[TPP1_RAM_SIZE_ADDRESS] = ram_size_code;
    rom[TPP1_FEATURES_ADDRESS] = features;
    rom
}

fn load_tpp1(rom: Vec<u8>, compatibility: &CompatibilityPolicy) -> Tpp1Cartridge {
    let report = CartridgeSlot::load(rom, compatibility).expect("TPP1 should load");
    let Some(CartridgeDevice::Tpp1(cartridge)) = report.cartridge().device.clone() else {
        panic!("expected TPP1 cartridge");
    };
    cartridge
}

fn default_tpp1() -> Tpp1Cartridge {
    load_tpp1(
        build_tpp1_rom(0x02, TPP1_TEST_RAM_CODE_TWO_BANKS, 0x0F),
        &CompatibilityPolicy::strict(),
    )
}

fn load_error(rom: Vec<u8>, compatibility: &CompatibilityPolicy) -> String {
    match CartridgeSlot::load(rom, compatibility) {
        Err(CartridgeLoadError::Rejected { reason, .. }) => reason,
        other => panic!("expected TPP1 rejection, got {other:?}"),
    }
}

fn read_rtc_latch(cartridge: &Tpp1Cartridge) -> [u8; 4] {
    [0xA000, 0xA001, 0xA002, 0xA003].map(|address| cartridge.read_ram(address))
}

#[test]
fn tpp1_is_classified_only_from_the_full_header_signature() {
    let report = CartridgeSlot::load(
        build_tpp1_rom(0x01, 0x00, 0x00),
        &CompatibilityPolicy::strict(),
    )
    .expect("TPP1 should load");
    let classification = report.cartridge().classification().expect("loaded");
    assert_eq!(classification.detected_name(), "TPP1");
    assert_eq!(
        classification.selection(),
        CartridgeSelection::Supported(SupportedCartridgeFamily::Tpp1)
    );
    assert_eq!(report.cartridge().state(), CartridgeSlotState::Tpp1);

    let mut unsigned = build_tpp1_rom(0x01, 0x00, 0x00);
    unsigned[DESTINATION_CODE_ADDRESS] = 0x00;
    let reason = load_error(unsigned, &CompatibilityPolicy::permissive());
    assert!(reason.contains("not recognized"), "{reason}");
}

#[test]
fn tpp1_power_up_maps_bank_one_and_the_control_register_mirror() {
    let cartridge = default_tpp1();

    assert_eq!(cartridge.read_rom(0x0000), 0x00);
    assert_eq!(cartridge.read_rom(0x4000), 0x01);
    // MR0, MR1, MR2 and MR4 mirror every four bytes across A000-BFFF.
    for base in [0xA000, 0xA004, 0xBFFC] {
        assert_eq!(cartridge.read_ram(base), 0x01);
        assert_eq!(cartridge.read_ram(base + 1), 0x00);
        assert_eq!(cartridge.read_ram(base + 2), 0x00);
        assert_eq!(cartridge.read_ram(base + 3), 0x00);
    }
    assert!(!cartridge.rumble_on());
    assert!(cartridge.has_rumble());
}

#[test]
fn tpp1_rom_bank_uses_sixteen_bits_without_zero_translation() {
    let mut cartridge = load_tpp1(
        build_tpp1_rom(0x09, 0x00, 0x00),
        &CompatibilityPolicy::strict(),
    );

    // The low two address bits pick the register; the rest are ignored.
    cartridge.write_rom(0x3FFC, 0xFF);
    cartridge.write_rom(0x0001, 0x03);
    assert_eq!(cartridge.read_rom(0x4000), 0xFF);
    assert_eq!(cartridge.read_rom(0x4001), 0x03);
    assert_eq!(cartridge.read_ram(0xA000), 0xFF);
    assert_eq!(cartridge.read_ram(0xA001), 0x03);

    cartridge.write_rom(0x0000, 0x00);
    cartridge.write_rom(0x0001, 0x00);
    assert_eq!(cartridge.read_rom(0x4000), 0x00);

    // Out-of-range banks wrap on the populated address lines, and MR1 keeps
    // all eight bits when read back.
    cartridge.write_rom(0x0000, 0x05);
    cartridge.write_rom(0x0001, 0xF4);
    assert_eq!(cartridge.read_rom(0x4000), 0x05);
    assert_eq!(cartridge.read_rom(0x4001), 0x00);
    assert_eq!(cartridge.read_ram(0xA001), 0xF4);

    // Writes to 4000-7FFF go to the ROM chip and change nothing.
    cartridge.write_rom(0x4000, 0x00);
    assert_eq!(cartridge.read_rom(0x4000), 0x05);
    assert_eq!(cartridge.read_rom(0xFFFF), RAM_ABSENT_READ_VALUE);
}

#[test]
fn tpp1_mapped_rom_window_reports_bank_and_offset() {
    let mut cartridge = default_tpp1();
    cartridge.write_rom(0x0000, 0x0A);

    assert_eq!(
        cartridge.mapped_rom_window(0x1234),
        Some(CartridgeMappedRomWindow::rom(0, 0x4000, 0x1234))
    );
    assert_eq!(
        cartridge.mapped_rom_window(0x5385),
        Some(CartridgeMappedRomWindow::rom(0x0A % 8, 0x4000, 0x1385))
    );
    assert_eq!(cartridge.mapped_rom_window(0x8000), None);
}

#[test]
fn tpp1_sram_modes_gate_writes_and_select_banks_with_mr2() {
    let mut cartridge = default_tpp1();

    // Control-register mode ignores writes.
    cartridge.write_ram(0xA000, 0x55);
    assert_eq!(cartridge.read_ram(0xA000), 0x01);

    cartridge.write_rom(0x0003, 0x03);
    cartridge.write_ram(0xA123, 0x11);
    cartridge.write_rom(0x0002, 0x01);
    cartridge.write_ram(0xA123, 0x22);
    assert_eq!(cartridge.read_ram(0xA123), 0x22);
    cartridge.write_rom(0x0002, 0x00);
    assert_eq!(cartridge.read_ram(0xA123), 0x11);

    // Read-only mode discards writes but still reads the selected bank.
    cartridge.write_rom(0x0003, 0x02);
    cartridge.write_ram(0xA123, 0x99);
    assert_eq!(cartridge.read_ram(0xA123), 0x11);

    // MR2 keeps all eight bits; banks wrap on the populated lines.
    cartridge.write_rom(0x0002, 0x03);
    assert_eq!(cartridge.read_ram(0xA123), 0x22);
    cartridge.write_rom(0x0003, 0x00);
    assert_eq!(cartridge.read_ram(0xA002), 0x03);
}

#[test]
fn tpp1_without_sram_reads_open_values_and_ignores_writes() {
    let mut cartridge = load_tpp1(
        build_tpp1_rom(0x01, 0x00, 0x00),
        &CompatibilityPolicy::strict(),
    );
    cartridge.write_rom(0x0003, 0x03);
    cartridge.write_ram(0xA000, 0x42);
    assert_eq!(cartridge.read_ram(0xA000), RAM_ABSENT_READ_VALUE);

    let access = cartridge.describe_external_access(0xA000);
    assert_eq!(access.availability(), CartridgeExternalAvailability::Absent);
    assert_eq!(
        access.read_behavior(),
        CartridgeExternalReadBehavior::FallbackValue(RAM_ABSENT_READ_VALUE)
    );
    assert_eq!(
        access.write_behavior(),
        CartridgeExternalWriteBehavior::Ignored
    );
}

#[test]
fn tpp1_external_access_describes_each_a000_mapping() {
    let mut cartridge = default_tpp1();

    let registers = cartridge.describe_external_access(0xA003);
    assert_eq!(
        registers.target(),
        CartridgeExternalTarget::Tpp1MapperRegister { register: 4 }
    );
    assert_eq!(
        registers.read_behavior(),
        CartridgeExternalReadBehavior::Tpp1MapperRegister
    );
    assert_eq!(
        cartridge.describe_external_access(0xA002).target(),
        CartridgeExternalTarget::Tpp1MapperRegister { register: 2 }
    );

    cartridge.write_rom(0x0002, 0x01);
    cartridge.write_rom(0x0003, 0x02);
    let read_only = cartridge.describe_external_access(0xA000);
    assert_eq!(
        read_only.target(),
        CartridgeExternalTarget::BankedRam { bank: 1 }
    );
    assert_eq!(
        read_only.write_behavior(),
        CartridgeExternalWriteBehavior::Ignored
    );
    cartridge.write_rom(0x0003, 0x03);
    assert_eq!(
        cartridge.describe_external_access(0xA000).write_behavior(),
        CartridgeExternalWriteBehavior::Storage
    );

    cartridge.write_rom(0x0003, 0x05);
    let rtc = cartridge.describe_external_access(0xA001);
    assert_eq!(
        rtc.target(),
        CartridgeExternalTarget::Tpp1RtcLatchRegister { index: 1 }
    );
    assert_eq!(
        rtc.read_behavior(),
        CartridgeExternalReadBehavior::RtcLatched
    );
    assert_eq!(
        rtc.write_behavior(),
        CartridgeExternalWriteBehavior::RtcLatched
    );
}

#[test]
fn tpp1_rtc_latch_set_and_run_controls_follow_mr3_commands() {
    let mut cartridge = default_tpp1();

    // Write a time into the latch registers (RTCW, RTCDH, RTCM, RTCS) and set it.
    cartridge.write_rom(0x0003, 0x05);
    for (offset, value) in [0x12, (3 << 5) | 22, 59, 58].into_iter().enumerate() {
        cartridge.write_ram(0xA000 + offset as u16, value);
    }
    assert_eq!(read_rtc_latch(&cartridge), [0x12, (3 << 5) | 22, 59, 58]);
    cartridge.write_rom(0x0003, 0x11);

    // A stopped clock ignores crystal ticks.
    cartridge.advance_rtc_clock_ticks(TPP1_RTC_CLOCK_TICKS_PER_SECOND * 5);
    cartridge.write_rom(0x0003, 0x10);
    assert_eq!(read_rtc_latch(&cartridge), [0x12, (3 << 5) | 22, 59, 58]);

    cartridge.write_rom(0x0003, 0x19);
    cartridge.write_rom(0x0003, 0x00);
    assert_eq!(cartridge.read_ram(0xA003) & 0x0C, 0x04);

    cartridge.advance_rtc_clock_ticks(0);
    cartridge.advance_rtc_clock_ticks(TPP1_RTC_CLOCK_TICKS_PER_SECOND - 1);
    cartridge.write_rom(0x0003, 0x10);
    cartridge.write_rom(0x0003, 0x05);
    assert_eq!(read_rtc_latch(&cartridge)[3], 58);
    cartridge.advance_rtc_clock_ticks(TPP1_RTC_CLOCK_TICKS_PER_SECOND + 1);
    // The latch holds its value until the next 0x10 command.
    assert_eq!(read_rtc_latch(&cartridge)[3], 58);
    cartridge.write_rom(0x0003, 0x10);
    assert_eq!(read_rtc_latch(&cartridge), [0x12, (3 << 5) | 23, 0, 0]);

    cartridge.write_rom(0x0003, 0x18);
    cartridge.write_rom(0x0003, 0x00);
    assert_eq!(cartridge.read_ram(0xA003) & 0x04, 0x00);
}

#[test]
fn tpp1_week_overflow_sets_and_clears_the_mr4_flag() {
    let mut cartridge = default_tpp1();
    cartridge.write_rom(0x0003, 0x05);
    for (offset, value) in [0xFF, (6 << 5) | 23, 59, 59].into_iter().enumerate() {
        cartridge.write_ram(0xA000 + offset as u16, value);
    }
    cartridge.write_rom(0x0003, 0x11);
    cartridge.write_rom(0x0003, 0x19);
    cartridge.advance_rtc_seconds(1);

    cartridge.write_rom(0x0003, 0x10);
    cartridge.write_rom(0x0003, 0x05);
    assert_eq!(read_rtc_latch(&cartridge), [0, 0, 0, 0]);
    cartridge.write_rom(0x0003, 0x00);
    assert_eq!(cartridge.read_ram(0xA003), 0x0C);

    cartridge.write_rom(0x0003, 0x14);
    assert_eq!(cartridge.read_ram(0xA003), 0x04);
}

#[test]
fn tpp1_rtc_advance_handles_long_spans_and_out_of_range_fields() {
    let mut registers = Tpp1RtcRegisters::default();
    let one_week_and_a_bit = 7 * 24 * 60 * 60 + 25 * 60 * 60 + 61;
    assert!(!registers.advance_seconds(one_week_and_a_bit));
    assert_eq!(
        registers,
        Tpp1RtcRegisters {
            week: 1,
            day_hour: (1 << 5) | 1,
            minutes: 1,
            seconds: 1,
        }
    );

    assert!(registers.advance_seconds(256 * 7 * 24 * 60 * 60));
    assert_eq!(registers.week, 1);

    // Out-of-range fields count up to their field width and wrap without
    // carrying, as in SameBoy.
    let mut wild = Tpp1RtcRegisters {
        week: 0,
        day_hour: (7 << 5) | 31,
        minutes: 0x3C,
        seconds: 0xFF,
    };
    assert!(!wild.advance_seconds(1));
    assert_eq!(wild.seconds, 0);
    assert_eq!(wild.minutes, 0x3C);
    assert!(!wild.advance_seconds(60 * (256 - 0x3C)));
    assert_eq!(wild.minutes, 0);
    assert_eq!(wild.day_hour, (7 << 5) | 31);
    // Hour 31 wraps to 0 without a day carry, then weekday 7 wraps to 0
    // without a week carry once the hours reach 24.
    assert!(!wild.advance_seconds(25 * 60 * 60));
    assert_eq!(wild.day_hour, 0);
    assert_eq!(wild.week, 0);
    assert!(!wild.advance_seconds(0));

    let mut wrapped_hour = Tpp1RtcRegisters {
        week: 0,
        day_hour: (2 << 5) | 31,
        minutes: 59,
        seconds: 59,
    };
    assert!(!wrapped_hour.advance_seconds(1));
    assert_eq!(wrapped_hour.day_hour, 2 << 5);

    // Seconds 0xFF wrap to 0 without carrying; the remaining minute then
    // rolls the week counter over.
    let mut overflow_while_walking = Tpp1RtcRegisters {
        week: 0xFF,
        day_hour: (6 << 5) | 23,
        minutes: 59,
        seconds: 0xFF,
    };
    assert!(overflow_while_walking.advance_seconds(61));
    assert_eq!(overflow_while_walking.week, 0);
}

#[test]
fn tpp1_rumble_reports_all_three_speeds_in_mr4() {
    let mut cartridge = default_tpp1();
    for (command, speed) in [(0x21, 1), (0x22, 2), (0x23, 3), (0x20, 0)] {
        cartridge.write_rom(0x0003, command);
        assert_eq!(cartridge.read_ram(0xA003) & 0x03, speed);
        assert_eq!(cartridge.rumble_on(), speed != 0);
    }
}

#[test]
fn tpp1_undocumented_mr3_values_are_ignored() {
    let mut cartridge = default_tpp1();
    cartridge.write_rom(0x0003, 0x03);
    for value in [0x01, 0x04, 0x06, 0x12, 0x15, 0x1A, 0x24, 0xFF] {
        cartridge.write_rom(0x0003, value);
        assert_eq!(cartridge.map_mode, Tpp1MapMode::SramReadWrite);
    }
}

#[test]
fn tpp1_persistence_covers_sram_and_rtc() {
    let mut cartridge = default_tpp1();
    assert_eq!(
        cartridge.persistence_metadata(),
        CartridgePersistenceMetadata {
            has_battery: true,
            has_rtc: true,
            profile: CartridgePersistenceProfile::PersistentRamAndRtc {
                ram: CartridgeRamPayloadKind::Linear {
                    byte_len: 2 * TPP1_RAM_BANK_BYTES,
                },
            },
        }
    );

    cartridge.write_rom(0x0003, 0x03);
    cartridge.write_ram(0xA000, 0x5A);
    cartridge.write_rom(0x0003, 0x19);
    cartridge.advance_rtc_seconds(90);
    let saved = cartridge.persistent_state();
    let PersistentCartState::Tpp1 { ram, rtc } = &saved else {
        panic!("expected TPP1 persistent state");
    };
    assert_eq!(ram.len(), 2 * TPP1_RAM_BANK_BYTES);
    assert_eq!(ram[0], 0x5A);
    assert_eq!((rtc.minutes, rtc.seconds, rtc.running), (1, 30, true));

    let mut restored = default_tpp1();
    restored
        .restore_persistent_state(&saved)
        .expect("matching TPP1 state should restore");
    assert_eq!(restored.persistent_state(), saved);

    assert_eq!(
        restored.restore_persistent_state(&PersistentCartState::None),
        Err(CartridgePersistentStateError::KindMismatch {
            expected: "Tpp1",
            actual: "None",
        })
    );
    assert_eq!(
        restored.restore_persistent_state(&PersistentCartState::Tpp1 {
            ram: vec![0; 3],
            rtc: *rtc,
        }),
        Err(CartridgePersistentStateError::RamLengthMismatch {
            expected: 2 * TPP1_RAM_BANK_BYTES,
            actual: 3,
        })
    );
}

#[test]
fn tpp1_without_sram_persists_only_the_rtc() {
    let mut cartridge = load_tpp1(
        build_tpp1_rom(0x01, 0x00, 0x00),
        &CompatibilityPolicy::strict(),
    );
    assert_eq!(
        cartridge.persistence_metadata().profile,
        CartridgePersistenceProfile::PersistentRtc
    );
    let saved = cartridge.persistent_state();
    assert!(matches!(&saved, PersistentCartState::Tpp1 { ram, .. } if ram.is_empty()));
    cartridge
        .restore_persistent_state(&saved)
        .expect("RTC-only TPP1 state should restore");
}

#[test]
fn tpp1_persistent_rtc_applies_off_session_time_only_while_running() {
    let mut running = Tpp1RtcPersistentState {
        week: 0xFF,
        day_hour: (6 << 5) | 23,
        minutes: 59,
        seconds: 59,
        running: true,
        overflow: false,
    };
    running.apply_elapsed_seconds(2);
    assert_eq!(
        (
            running.week,
            running.day_hour,
            running.seconds,
            running.overflow
        ),
        (0, 0, 1, true)
    );

    let mut stopped = Tpp1RtcPersistentState {
        running: false,
        ..running
    };
    let before = stopped;
    stopped.apply_elapsed_seconds(10_000);
    assert_eq!(stopped, before);
}

#[test]
fn tpp1_save_state_round_trips_mapper_and_rtc_state() {
    let report = CartridgeSlot::load(
        build_tpp1_rom(0x02, TPP1_TEST_RAM_CODE_TWO_BANKS, 0x0F),
        &CompatibilityPolicy::strict(),
    )
    .expect("TPP1 should load");
    let (mut slot, _) = report.into_parts();
    slot.write_rom(0x0000, 0x02);
    slot.write_rom(0x0002, 0x01);
    slot.write_rom(0x0003, 0x03);
    slot.write_ram(0xA010, 0x77);
    slot.write_rom(0x0003, 0x19);
    slot.write_rom(0x0003, 0x22);
    slot.advance_rtc_crystal_ticks(TPP1_RTC_CLOCK_TICKS_PER_SECOND * 3 + 7);

    let saved = slot.capture_save_state();
    assert_eq!(saved.slot_state(), CartridgeSlotState::Tpp1);
    assert_eq!(saved.dynamic_payload_bytes(), 2 * TPP1_RAM_BANK_BYTES);

    let mut fresh = CartridgeSlot::load(
        build_tpp1_rom(0x02, TPP1_TEST_RAM_CODE_TWO_BANKS, 0x0F),
        &CompatibilityPolicy::strict(),
    )
    .expect("TPP1 should load")
    .into_parts()
    .0;
    fresh.validate_save_state(&saved).expect("shapes match");
    fresh.restore_save_state(&saved);
    assert_eq!(fresh.capture_save_state(), saved);
    assert_eq!(fresh.read_ram(0xA010), 0x77);
    assert_eq!(fresh.read_rom(0x4000), 0x02);
    assert!(fresh.rumble_on());
    assert!(fresh.has_rumble());

    let no_sram = CartridgeSlot::load(
        build_tpp1_rom(0x02, 0x00, 0x00),
        &CompatibilityPolicy::strict(),
    )
    .expect("TPP1 should load")
    .into_parts()
    .0;
    assert!(matches!(
        no_sram.validate_save_state(&saved),
        Err(CartridgeRuntimeSaveStateError::RamShapeMismatch { .. })
    ));
}

#[test]
fn tpp1_validation_checks_the_extended_header() {
    let strict = CompatibilityPolicy::strict();
    let permissive = CompatibilityPolicy::permissive();

    let mut major = build_tpp1_rom(0x01, 0x00, 0x00);
    major[TPP1_MAJOR_VERSION_ADDRESS] = 2;
    assert!(load_error(major, &permissive).contains("major version"));

    let mut minor = build_tpp1_rom(0x01, 0x00, 0x00);
    minor[TPP1_MINOR_VERSION_ADDRESS] = 1;
    assert!(load_error(minor.clone(), &strict).contains("version 1.1"));
    let report = CartridgeSlot::load(minor, &permissive).expect("minor bump is degradable");
    assert!(
        report
            .diagnostics()
            .iter()
            .any(|diagnostic| diagnostic.message.contains("version 1.1"))
    );

    let mut ram_code = build_tpp1_rom(0x01, 0x00, 0x00);
    ram_code[TPP1_RAM_SIZE_ADDRESS] = 0x0A;
    assert!(load_error(ram_code, &permissive).contains("SRAM size code"));

    let mut rom_code = build_tpp1_rom(0x01, 0x00, 0x00);
    rom_code[ROM_SIZE_ADDRESS] = 0x10;
    assert!(load_error(rom_code, &permissive).contains("ROM size code"));

    let mut features = build_tpp1_rom(0x01, 0x00, 0x00);
    features[TPP1_FEATURES_ADDRESS] = 0x30;
    assert!(load_error(features.clone(), &strict).contains("undefined feature bits"));
    CartridgeSlot::load(features, &permissive).expect("undefined feature bits are degradable");

    let mut short = build_tpp1_rom(0x01, 0x00, 0x00);
    short.truncate(TPP1_FEATURES_ADDRESS);
    assert!(load_error(short, &permissive).contains("extended header"));
}

#[test]
fn tpp1_rom_size_mismatch_is_rejected_strictly_and_padded_permissively() {
    let mut truncated = build_tpp1_rom(0x02, 0x00, 0x00);
    truncated.truncate(3 * ROM_BANK_BYTES);
    assert!(
        load_error(truncated.clone(), &CompatibilityPolicy::strict()).contains("131072-byte image")
    );

    let cartridge = load_tpp1(truncated, &CompatibilityPolicy::permissive());
    assert_eq!(cartridge.rom.len(), 8 * ROM_BANK_BYTES);
    assert_eq!(
        cartridge.rom_layout.source,
        CartridgeRomLayoutSource::PermissiveRoundedActual
    );
    let mut cartridge = cartridge;
    cartridge.write_rom(0x0000, 0x05);
    assert_eq!(cartridge.read_rom(0x4000), RAM_ABSENT_READ_VALUE);

    let mut oversized = build_tpp1_rom(0x01, 0x00, 0x00);
    oversized.extend(std::iter::repeat_n(0, ROM_BANK_BYTES));
    assert!(load_error(oversized, &CompatibilityPolicy::permissive()).contains("65536-byte image"));
}
