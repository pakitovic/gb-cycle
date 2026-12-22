use super::*;

#[test]
fn no_mbc_loader_builds_rom_only_and_ram_variants() {
    let rom_only = build_test_rom(NO_MBC_SUPPORTED_ROM_BYTES, 0x00, 0x00, 0x00);
    let with_ram = build_test_rom(NO_MBC_SUPPORTED_ROM_BYTES, 0x09, 0x00, 0x02);

    let rom_only_report = CartridgeSlot::load(rom_only, &CompatibilityPolicy::strict())
        .expect("ROM-only NoMBC should load");
    let with_ram_report = CartridgeSlot::load(with_ram, &CompatibilityPolicy::strict())
        .expect("RAM NoMBC should load");

    assert_eq!(
        rom_only_report.cartridge().state(),
        CartridgeSlotState::NoMbc
    );
    assert_eq!(
        with_ram_report.cartridge().state(),
        CartridgeSlotState::NoMbc
    );
    assert_eq!(
        rom_only_report.cartridge().read_ram(0xA000),
        RAM_ABSENT_READ_VALUE
    );
    assert!(with_ram_report.diagnostics().iter().any(|diagnostic| {
        diagnostic
            .message
            .contains("rare but still treated as a valid No MBC variant")
    }));
}

#[test]
fn strict_validation_rejects_invalid_no_mbc_ram_configuration() {
    let rom = build_test_rom(NO_MBC_SUPPORTED_ROM_BYTES, 0x08, 0x00, 0x03);
    let error = CartridgeSlot::load(rom, &CompatibilityPolicy::strict())
        .expect_err("invalid RAM config must fail");

    match error {
        CartridgeLoadError::Rejected {
            classification,
            execution_mode,
            reason,
            ..
        } => {
            assert_eq!(classification.detected_name(), "ROM+RAM");
            assert_eq!(execution_mode, ExecutionMode::Strict);
            assert!(reason.contains("expects RAM size code"));
        }
        other => panic!("unexpected error: {other:?}"),
    }
}

#[test]
fn warn_validation_can_admit_unambiguous_no_mbc_size_mismatches_with_diagnostics() {
    let rom = build_test_rom(64 * 1024, 0x00, 0x01, 0x00);
    let report =
        CartridgeSlot::load(rom, &warn_policy()).expect("warn policy should admit the mismatch");

    assert_eq!(report.cartridge().state(), CartridgeSlotState::NoMbc);
    assert!(
        report
            .diagnostics()
            .iter()
            .any(|diagnostic| diagnostic.message.contains("expects ROM size code 0x00"))
    );
    assert!(
        report
            .diagnostics()
            .iter()
            .any(|diagnostic| diagnostic.message.contains("expects a 32 KiB image"))
    );
}

#[test]
fn warn_validation_admits_2kib_no_mbc_ram_and_mirrors_it_across_the_window() {
    let rom = build_test_rom(NO_MBC_SUPPORTED_ROM_BYTES, 0x08, 0x00, 0x01);
    let report = CartridgeSlot::load(rom, &warn_policy())
        .expect("warn policy should admit the legacy RAM-size mismatch");

    assert_eq!(report.cartridge().state(), CartridgeSlotState::NoMbc);
    assert!(
        report
            .diagnostics()
            .iter()
            .any(|diagnostic| diagnostic.message.contains("expects RAM size code 0x02"))
    );
    assert!(report.diagnostics().iter().any(|diagnostic| {
        diagnostic
            .message
            .contains("mirrors it across 0xA000-0xBFFF")
    }));

    let (mut cartridge, _) = report.into_parts();
    cartridge.write_rom(0x0000, 0x00);
    cartridge.write_ram(0xA000, 0x11);
    cartridge.write_rom(0x0000, 0x0A);
    cartridge.write_ram(0xA800, 0x22);
    cartridge.write_rom(0x0000, 0x00);
    cartridge.write_ram(0xBFFF, 0x33);

    for mirror in [0xA000, 0xA800, 0xB000, 0xB800] {
        assert_eq!(cartridge.read_ram(mirror), 0x22);
        assert_eq!(cartridge.read_ram(mirror + 0x07FF), 0x33);
    }
}

#[test]
fn no_mbc_battery_ram_persists_the_declared_2kib_payload() {
    let rom = build_test_rom(NO_MBC_SUPPORTED_ROM_BYTES, 0x09, 0x00, 0x01);
    let (mut cartridge, _) = CartridgeSlot::load(rom, &warn_policy())
        .expect("warn policy should admit 2 KiB No MBC RAM")
        .into_parts();
    cartridge.write_ram(0xB801, 0x44);

    let PersistentCartState::NoMbcRam { ram } = cartridge.persistent_state() else {
        panic!("battery-backed No MBC RAM should persist");
    };
    assert_eq!(ram.len(), NO_MBC_SMALL_RAM_BYTES);
    assert_eq!(ram[1], 0x44);
}

#[test]
fn warn_validation_keeps_8kib_no_mbc_ram_for_other_header_mismatches() {
    for ram_code in [0x00, 0x03] {
        let rom = build_test_rom(NO_MBC_SUPPORTED_ROM_BYTES, 0x08, 0x00, ram_code);
        let report = CartridgeSlot::load(rom, &warn_policy())
            .expect("warn policy should admit the RAM-size mismatch");
        assert!(report.diagnostics().iter().any(|diagnostic| {
            diagnostic
                .message
                .contains("No MBC baseline with 8 KiB linear external RAM")
        }));

        let (mut cartridge, _) = report.into_parts();
        cartridge.write_ram(0xA000, 0x11);
        cartridge.write_ram(0xA800, 0x22);
        cartridge.write_ram(0xBFFF, 0x33);
        assert_eq!(cartridge.read_ram(0xA000), 0x11);
        assert_eq!(cartridge.read_ram(0xA800), 0x22);
        assert_eq!(cartridge.read_ram(0xBFFF), 0x33);
    }
}
