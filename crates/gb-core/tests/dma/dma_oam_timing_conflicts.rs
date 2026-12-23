use super::*;

/// Starts OAM DMA and stops right after its first byte reaches OAM.
fn machine_with_first_byte_transferred(
    console_model: ConsoleModel,
    source_page: u8,
    first_byte: u8,
) -> Machine {
    let mut machine = hram_spinning_skip_boot_machine(console_model);
    machine.write_bus(0xFF40, 0x00);
    if source_page >= 0x80 {
        machine.write_bus(u16::from(source_page) << 8, first_byte);
    }
    machine.write_bus(0xC200, 0x55);
    machine.write_bus(0xD200, 0xAA);
    machine.write_bus(0xFF46, source_page);
    for _ in 0..8 {
        machine.step_t_cycle();
    }
    assert_eq!(machine.debug_oam_bytes()[0], first_byte);
    machine
}

fn finish_dma(machine: &mut Machine) {
    for _ in 0..640 {
        machine.step_t_cycle();
    }
    assert_eq!(machine.dma().bus_state(), DmaBusState::unrestricted());
}

#[test]
fn dmg_reads_on_the_dma_bus_return_the_transferred_byte() {
    let mut machine = machine_with_first_byte_transferred(ConsoleModel::GameBoy, 0xC1, 0x33);

    assert_eq!(
        machine.dma().bus_state(),
        DmaBusState::external_bus_blocked(Some(DmaMemoryRegionImpact::Oam))
            .with_cpu_conflict_source_address(Some(0xC100))
    );
    assert_eq!(machine.read_bus(0xC200), 0x33);
    assert_eq!(machine.read_bus(0x0000), 0x33);
}

#[test]
fn dmg_writes_during_wram_source_dma_mask_the_transferred_byte() {
    let mut machine = machine_with_first_byte_transferred(ConsoleModel::GameBoy, 0xC1, 0x3C);

    machine.write_bus(0xC200, 0x99);

    assert_eq!(machine.debug_oam_bytes()[0], 0x3C & 0x99);
    finish_dma(&mut machine);
    assert_eq!(machine.debug_oam_bytes()[0], 0x3C & 0x99);
    assert_eq!(machine.read_bus(0xC100), 0x3C);
    assert_eq!(machine.read_bus(0xC200), 0x55);
}

#[test]
fn dmg_writes_during_cartridge_source_dma_replace_the_transferred_byte() {
    let mut machine = machine_with_first_byte_transferred(ConsoleModel::GameBoy, 0x12, 0xFF);

    machine.write_bus(0xC200, 0x99);

    assert_eq!(machine.debug_oam_bytes()[0], 0x99);
    finish_dma(&mut machine);
    assert_eq!(machine.read_bus(0xC200), 0x55);
}

#[test]
fn dmg_vram_accesses_during_vram_source_dma_use_the_transferred_byte() {
    let mut machine = machine_with_first_byte_transferred(ConsoleModel::GameBoy, 0x81, 0x33);

    assert_eq!(machine.read_bus(0x9000), 0x33);
    machine.write_bus(0x9000, 0x99);
    assert_eq!(machine.debug_oam_bytes()[0], 0x99);
    finish_dma(&mut machine);
    assert_eq!(machine.read_bus(0x9000), 0x00);
}

#[test]
fn cgb_vram_accesses_during_vram_source_dma_clear_the_transferred_byte() {
    let mut machine = machine_with_first_byte_transferred(ConsoleModel::GameBoyColor, 0x81, 0x33);

    assert_eq!(machine.read_bus(0x9000), 0x33);
    assert_eq!(machine.debug_oam_bytes()[0], 0x00);

    let mut machine = machine_with_first_byte_transferred(ConsoleModel::GameBoyColor, 0x81, 0x33);
    machine.write_bus(0x9000, 0x99);
    assert_eq!(machine.debug_oam_bytes()[0], 0x00);
}

#[test]
fn cgb_wram_accesses_during_cartridge_source_dma_follow_the_dma_a12_line() {
    for (source_page, target) in [(0x02, 0xC200), (0x12, 0xD200)] {
        let mut machine =
            machine_with_first_byte_transferred(ConsoleModel::GameBoyColor, source_page, 0xFF);
        let seeded = if target == 0xC200 { 0x55 } else { 0xAA };

        assert_eq!(machine.read_bus(0xC200), seeded);
        assert_eq!(machine.read_bus(0xD200), seeded);
        machine.write_bus(0xC200, 0x99);
        machine.write_bus(0x4000, 0x42);

        assert_eq!(machine.debug_oam_bytes()[0], 0x42);
        finish_dma(&mut machine);
        assert_eq!(machine.read_bus(target), 0x99);
        assert_eq!(
            machine.read_bus(target ^ 0x1000),
            if target == 0xC200 { 0xAA } else { 0x55 }
        );
    }
}

#[test]
fn cgb_writes_during_wram_source_dma_are_lost() {
    let mut machine = machine_with_first_byte_transferred(ConsoleModel::GameBoyColor, 0xC1, 0x33);

    assert_eq!(machine.read_bus(0xD200), 0x33);
    machine.write_bus(0xD200, 0x99);

    assert_eq!(machine.debug_oam_bytes()[0], 0x33);
    finish_dma(&mut machine);
    assert_eq!(machine.read_bus(0xD200), 0xAA);
}

#[test]
fn ff46_writes_switch_the_running_transfer_to_the_new_source_page() {
    let mut machine = machine_with_first_byte_transferred(ConsoleModel::GameBoy, 0xC1, 0x33);

    machine.write_bus(0xFF46, 0x12);
    for _ in 0..4 {
        machine.step_t_cycle();
    }

    assert_eq!(machine.debug_oam_bytes()[..2], [0x33, 0xFF]);
}
