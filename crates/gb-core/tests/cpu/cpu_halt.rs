use super::*;

#[test]
fn ei_halt_with_a_pending_irq_services_once_and_returns_to_halt() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::SkipBoot),
    );

    machine
        .load_cartridge(build_test_rom_with_patches(
            &[0xFB, 0x76, 0x3C, 0x00],
            0x12,
            &[(0x0040, 0xD9)],
        ))
        .expect("NoMBC test ROM should load");

    machine.write_bus(0xFFFF, 0x01);
    machine.write_bus(0xFF0F, 0x01);

    step_machine_t_cycles(&mut machine, 8);

    assert!(!machine.cpu().ime());
    assert_eq!(machine.read_bus(0xFF0F), 0xE1);
    assert_eq!(
        machine.cpu().execution_state(),
        CpuExecutionState::ServiceInterrupt {
            source: gb_core::InterruptSource::VBlank,
            step: 0,
            t_cycle: 0,
        }
    );

    step_machine_t_cycles(&mut machine, 20);

    assert_eq!(machine.cpu().registers().pc, 0x0040);
    assert_eq!(machine.cpu().registers().sp, 0xFFFC);
    assert_eq!(machine.read_bus(0xFFFD), 0x01);
    assert_eq!(machine.read_bus(0xFFFC), 0x01);

    step_machine_t_cycles(&mut machine, 16);

    assert_eq!(machine.cpu().registers().pc, 0x0101);
    assert!(machine.cpu().ime());
    assert_eq!(
        machine.cpu().execution_state(),
        CpuExecutionState::FetchOpcode { t_cycle: 0 }
    );

    step_machine_t_cycles(&mut machine, 4);

    assert_eq!(machine.cpu().registers().pc, 0x0102);
    assert_eq!(machine.cpu().registers().a, 0x01);
    assert_eq!(machine.cpu().execution_state(), CpuExecutionState::Halted);
}

#[test]
fn ei_halt_followed_by_rst_still_returns_to_halt_before_executing_rst() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::SkipBoot),
    );

    machine
        .load_cartridge(build_test_rom_with_patches(
            &[0xFB, 0x76, 0xFF, 0x00],
            0x12,
            &[(0x0040, 0xD9)],
        ))
        .expect("NoMBC test ROM should load");

    machine.write_bus(0xFFFF, 0x01);
    machine.write_bus(0xFF0F, 0x01);

    step_machine_t_cycles(&mut machine, 8);

    assert_eq!(
        machine.cpu().execution_state(),
        CpuExecutionState::ServiceInterrupt {
            source: gb_core::InterruptSource::VBlank,
            step: 0,
            t_cycle: 0,
        }
    );
    assert_eq!(machine.cpu().registers().pc, 0x0101);
    assert_eq!(machine.read_bus(0xFF0F), 0xE1);

    step_machine_t_cycles(&mut machine, 20);

    assert_eq!(machine.cpu().registers().pc, 0x0040);
    assert_eq!(machine.cpu().registers().sp, 0xFFFC);
    assert_eq!(machine.read_bus(0xFFFD), 0x01);
    assert_eq!(machine.read_bus(0xFFFC), 0x01);

    step_machine_t_cycles(&mut machine, 16);

    assert_eq!(machine.cpu().registers().pc, 0x0101);
    assert!(machine.cpu().ime());
    assert_eq!(
        machine.cpu().execution_state(),
        CpuExecutionState::FetchOpcode { t_cycle: 0 }
    );

    step_machine_t_cycles(&mut machine, 4);

    assert_eq!(machine.cpu().registers().pc, 0x0102);
    assert_eq!(machine.cpu().registers().sp, 0xFFFE);
    assert_eq!(machine.cpu().execution_state(), CpuExecutionState::Halted);
}

#[test]
fn halt_with_ime_enabled_wakes_on_a_later_irq_and_services_it() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::SkipBoot),
    );

    machine
        .load_cartridge(build_test_rom(&[0xFB, 0x00, 0x76, 0x00], 0x12))
        .expect("NoMBC test ROM should load");

    machine.write_bus(0xFFFF, 0x01);
    machine.write_bus(0xFF0F, 0x00);
    // Two idle M-cycles past HALT, a request no longer meets its opcode read or the wake sample after it.
    step_machine_t_cycles(&mut machine, 20);

    assert!(machine.cpu().ime());
    assert_eq!(machine.cpu().registers().pc, 0x0103);
    assert_eq!(machine.cpu().execution_state(), CpuExecutionState::Halted);

    machine.write_bus(0xFF0F, 0x01);
    step_machine_t_cycles(&mut machine, 1);

    assert_eq!(machine.read_bus(0xFF0F), 0xE1);
    assert_eq!(
        machine.cpu().execution_state(),
        CpuExecutionState::ServiceInterrupt {
            source: gb_core::InterruptSource::VBlank,
            step: 0,
            t_cycle: 1,
        }
    );

    step_machine_t_cycles(&mut machine, 19);

    assert_eq!(machine.cpu().registers().pc, 0x0040);
    assert_eq!(machine.cpu().registers().sp, 0xFFFC);
    assert_eq!(machine.read_bus(0xFFFD), 0x01);
    assert_eq!(machine.read_bus(0xFFFC), 0x03);
}

/// The Mode `2` request comes after the `HALT` wake sample of the last M-cycle of a line but before that M-cycle ends, so a running CPU takes it there, and a halted one takes it an M-cycle later.
#[test]
fn dmg_mode2_request_reaches_a_running_cpu_one_m_cycle_before_a_halted_one() {
    // JP $0150; from there only NOPs, or HALT first.
    let interrupt_position = |first_opcode: u8, line: u8| {
        let mut patches = vec![(0x0150, first_opcode)];
        patches.extend((0x0151..0x8000).map(|address| (address, 0x00)));
        let mut machine = Machine::new(
            MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::SkipBoot),
        );
        machine
            .load_cartridge(build_test_rom_with_patches(
                &[0xFB, 0xC3, 0x50, 0x01],
                0x12,
                &patches,
            ))
            .expect("NoMBC test ROM should load");
        machine.write_bus(0xFFFF, 0x00);
        machine.write_bus(0xFF41, 0x20);
        while machine.ppu().snapshot().ly != line - 1 || machine.ppu().snapshot().line_dot < 300 {
            step_machine_t_cycles(&mut machine, 1);
        }
        machine.write_bus(0xFF0F, 0x00);
        machine.write_bus(0xFFFF, 0x02);
        loop {
            step_machine_t_cycles(&mut machine, 1);
            if let CpuExecutionState::ServiceInterrupt { t_cycle, .. } =
                machine.cpu().execution_state()
            {
                let ppu = machine.ppu().snapshot();
                let first_dot = u32::from(ppu.ly) * 456 + u32::from(ppu.line_dot);
                return first_dot - u32::from(t_cycle);
            }
        }
    };

    for line in [2, 144] {
        let running = interrupt_position(0x00, line);
        assert_eq!(running, u32::from(line) * 456 - 4);
        assert_eq!(interrupt_position(0x76, line), running + 4);
    }
}

#[test]
fn halt_with_ime_disabled_wakes_without_servicing_the_pending_irq() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::SkipBoot),
    );

    machine
        .load_cartridge(build_test_rom(&[0x76, 0x00], 0x12))
        .expect("NoMBC test ROM should load");

    machine.write_bus(0xFFFF, 0x01);
    machine.write_bus(0xFF0F, 0x00);
    // Two idle M-cycles past HALT, a request no longer meets its opcode read or the wake sample after it.
    step_machine_t_cycles(&mut machine, 12);

    assert!(!machine.cpu().ime());
    assert_eq!(machine.cpu().registers().pc, 0x0101);
    assert_eq!(machine.cpu().execution_state(), CpuExecutionState::Halted);

    machine.write_bus(0xFF0F, 0x01);
    step_machine_t_cycles(&mut machine, 1);

    assert_eq!(machine.read_bus(0xFF0F), 0xE1);
    assert_eq!(
        machine.cpu().execution_state(),
        CpuExecutionState::FetchOpcode { t_cycle: 1 }
    );

    step_machine_t_cycles(&mut machine, 3);

    assert_eq!(machine.cpu().registers().pc, 0x0102);
    assert_eq!(
        machine.cpu().execution_state(),
        CpuExecutionState::FetchOpcode { t_cycle: 0 }
    );
}
