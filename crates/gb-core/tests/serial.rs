mod common;

use common::machine_driver::{halted_skip_boot_machine, step_machine_t_cycles};
use common::synthetic_cartridge::build_nom_bc_test_rom;
use gb_core::{
    ConsoleModel, ExternalPortAttachmentKind, Machine, MachineConfig, OperatingMode,
    SerialTransferState, StartupMode,
};

fn build_test_rom(program: &[u8], patches: &[(usize, u8)]) -> Vec<u8> {
    let mut rom = build_nom_bc_test_rom(program, 0xFF, &[]);
    for &(address, value) in patches {
        rom[address] = value;
    }
    rom
}

#[test]
fn dmg_master_serial_shifts_every_512_t_cycles_and_completes_on_the_eighth_pulse() {
    let mut machine = halted_skip_boot_machine(ConsoleModel::GameBoy);

    step_machine_t_cycles(&mut machine, 56);
    machine.write_bus(0xFF0F, 0x00);
    machine.write_bus(0xFF01, 0x81);
    machine.write_bus(0xFF02, 0x81);

    step_machine_t_cycles(&mut machine, 511);
    assert_eq!(machine.read_bus(0xFF01), 0x81);
    assert_eq!(machine.read_bus(0xFF02), 0xFF);
    assert_eq!(
        machine.serial().transfer_state(),
        SerialTransferState::TransferRequested { bits_shifted: 0 }
    );
    assert_eq!(machine.read_bus(0xFF0F) & 0x08, 0x00);

    step_machine_t_cycles(&mut machine, 1);
    assert_eq!(machine.read_bus(0xFF01), 0x03);
    assert_eq!(machine.read_bus(0xFF02), 0xFF);
    assert_eq!(
        machine.serial().transfer_state(),
        SerialTransferState::TransferRequested { bits_shifted: 1 }
    );
    assert_eq!(machine.read_bus(0xFF0F) & 0x08, 0x00);

    step_machine_t_cycles(&mut machine, (7 * 512) - 1);
    assert_eq!(machine.read_bus(0xFF02), 0xFF);
    assert_eq!(
        machine.serial().transfer_state(),
        SerialTransferState::TransferRequested { bits_shifted: 7 }
    );
    assert_eq!(machine.read_bus(0xFF0F) & 0x08, 0x00);

    step_machine_t_cycles(&mut machine, 1);
    assert_eq!(machine.read_bus(0xFF01), 0xFF);
    assert_eq!(machine.read_bus(0xFF02), 0x7F);
    assert_eq!(machine.serial().transfer_state(), SerialTransferState::Idle);
    assert_eq!(machine.read_bus(0xFF0F) & 0x08, 0x08);
}

#[test]
fn serial_slave_mode_does_not_advance_without_external_clock_pulses() {
    let mut machine = halted_skip_boot_machine(ConsoleModel::GameBoy);

    machine.write_bus(0xFF0F, 0x00);
    machine.write_bus(0xFF01, 0xA5);
    machine.write_bus(0xFF02, 0x80);

    step_machine_t_cycles(&mut machine, 8 * 512);

    assert_eq!(machine.read_bus(0xFF01), 0xA5);
    assert_eq!(machine.read_bus(0xFF02), 0xFE);
    assert_eq!(
        machine.serial().transfer_state(),
        SerialTransferState::TransferRequested { bits_shifted: 0 }
    );
    assert_eq!(machine.read_bus(0xFF0F) & 0x08, 0x00);
}

#[test]
fn native_cgb_sc1_high_speed_master_shifts_on_the_fast_internal_clock() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoyColor).with_startup_mode(StartupMode::SkipBoot),
    );

    machine.write_bus(0xFF0F, 0x00);
    machine.write_bus(0xFF01, 0x80);
    machine.write_bus(0xFF02, 0x83);

    let first_shift_cycle = (1..=16)
        .find(|_| {
            step_machine_t_cycles(&mut machine, 1);
            matches!(
                machine.serial().transfer_state(),
                SerialTransferState::TransferRequested { bits_shifted: 1 }
            )
        })
        .expect("high-speed CGB serial should shift within one 16-T-cycle period");
    assert!(first_shift_cycle <= 16);
    assert_eq!(machine.read_bus(0xFF01), 0x01);
    assert_eq!(
        machine.serial().transfer_state(),
        SerialTransferState::TransferRequested { bits_shifted: 1 }
    );
    assert_eq!(machine.read_bus(0xFF0F) & 0x08, 0x00);

    step_machine_t_cycles(&mut machine, 15);
    assert_eq!(
        machine.serial().transfer_state(),
        SerialTransferState::TransferRequested { bits_shifted: 1 }
    );

    step_machine_t_cycles(&mut machine, 1);
    assert_eq!(
        machine.serial().transfer_state(),
        SerialTransferState::TransferRequested { bits_shifted: 2 }
    );
}

#[test]
fn cgb_compatibility_mode_keeps_sc1_non_functional_like_dmg_serial() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoyColor)
            .with_operating_mode(OperatingMode::GbCompatible)
            .with_startup_mode(StartupMode::SkipBoot),
    );

    machine.write_bus(0xFF01, 0x80);
    machine.write_bus(0xFF02, 0x83);

    step_machine_t_cycles(&mut machine, 16);

    assert_eq!(machine.read_bus(0xFF01), 0x80);
    assert_eq!(machine.read_bus(0xFF02), 0xFF);
    assert_eq!(
        machine.serial().transfer_state(),
        SerialTransferState::TransferRequested { bits_shifted: 0 }
    );
    assert!(!machine.serial().snapshot().cgb_high_speed_clock);
}

#[test]
fn external_serial_clock_pulses_advance_slave_mode_one_shift_each() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::SkipBoot),
    );

    machine.write_bus(0xFF01, 0x81);
    machine.write_bus(0xFF02, 0x80);

    machine.queue_external_serial_clock();
    step_machine_t_cycles(&mut machine, 1);

    assert_eq!(machine.read_bus(0xFF01), 0x03);
    assert_eq!(
        machine.serial().transfer_state(),
        SerialTransferState::TransferRequested { bits_shifted: 1 }
    );

    machine.queue_external_serial_clock();
    step_machine_t_cycles(&mut machine, 1);

    assert_eq!(machine.read_bus(0xFF01), 0x07);
    assert_eq!(
        machine.serial().transfer_state(),
        SerialTransferState::TransferRequested { bits_shifted: 2 }
    );
}

#[test]
fn external_serial_clock_pulses_queued_before_sc7_do_not_replay_into_a_later_transfer() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::SkipBoot),
    );

    machine.queue_external_serial_clock();
    step_machine_t_cycles(&mut machine, 1);

    machine.write_bus(0xFF01, 0x81);
    machine.write_bus(0xFF02, 0x80);
    step_machine_t_cycles(&mut machine, 1);

    assert_eq!(machine.read_bus(0xFF01), 0x81);
    assert_eq!(
        machine.serial().transfer_state(),
        SerialTransferState::TransferRequested { bits_shifted: 0 }
    );

    machine.queue_external_serial_clock();
    step_machine_t_cycles(&mut machine, 1);

    assert_eq!(machine.read_bus(0xFF01), 0x03);
    assert_eq!(
        machine.serial().transfer_state(),
        SerialTransferState::TransferRequested { bits_shifted: 1 }
    );
}

#[test]
fn loopback_peer_returns_the_original_byte_after_eight_internal_shifts() {
    let mut machine = halted_skip_boot_machine(ConsoleModel::GameBoy);

    machine.set_external_port_attachment(ExternalPortAttachmentKind::Loopback);
    machine.write_bus(0xFF0F, 0x00);
    machine.write_bus(0xFF01, 0x96);
    machine.write_bus(0xFF02, 0x81);

    step_machine_t_cycles(&mut machine, 8 * 512);

    assert_eq!(machine.read_bus(0xFF01), 0x96);
    assert_eq!(machine.read_bus(0xFF02), 0x7F);
    assert_eq!(machine.serial().transfer_state(), SerialTransferState::Idle);
    assert_eq!(machine.read_bus(0xFF0F) & 0x08, 0x08);
}

#[test]
fn machine_exposes_completed_serial_output_bytes_for_host_side_capture() {
    let mut machine = halted_skip_boot_machine(ConsoleModel::GameBoy);

    machine.write_bus(0xFF01, 0x41);
    machine.write_bus(0xFF02, 0x81);

    step_machine_t_cycles(&mut machine, 8 * 512);

    assert_eq!(machine.take_serial_output_bytes(), vec![0x41]);
    assert!(machine.take_serial_output_bytes().is_empty());
}

#[test]
fn boot_aligned_serial_irq_matches_the_mooneye_interrupt_window() {
    let program = vec![
        0x3E, 0x08, // ld a, $08
        0xE0, 0xFF, // ldh ($FF), a
        0xAF, // xor a
        0xE0, 0x0F, // ldh ($0F), a
        0xAF, // xor a
        0x47, // ld b, a
        0x4F, // ld c, a
        0x57, // ld d, a
        0x5F, // ld e, a
        0x67, // ld h, a
        0x6F, // ld l, a
        0x3E, 0x81, // ld a, $81
        0xE0, 0x02, // ldh ($02), a
        0xFB, // ei
    ];

    let mut body = program;
    for _ in 0..2000 {
        body.extend_from_slice(&[0x3C, 0x04, 0x0C, 0x14, 0x1C, 0x24, 0x2C]);
    }

    let mut patches = Vec::with_capacity(body.len());
    for (offset, byte) in body.iter().copied().enumerate() {
        patches.push((0x0150 + offset, byte));
    }

    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::SkipBoot),
    );

    machine
        .load_cartridge(build_test_rom(&[0x00, 0xC3, 0x50, 0x01], &patches))
        .expect("NoMBC test ROM should load");

    for _ in 0..20_000 {
        machine.step_t_cycle();
        if matches!(
            machine.cpu().execution_state(),
            gb_core::CpuExecutionState::ServiceInterrupt {
                source: gb_core::InterruptSource::Serial,
                ..
            }
        ) {
            let registers = machine.cpu().registers();
            assert_eq!(registers.a, 0x12);
            assert_eq!(registers.b, 0x91);
            assert_eq!(registers.c, 0x90);
            assert_eq!(registers.d, 0x90);
            assert_eq!(registers.e, 0x90);
            assert_eq!(registers.h, 0x90);
            assert_eq!(registers.l, 0x90);
            return;
        }
    }

    panic!("serial interrupt was not accepted within the debug window");
}

/// Runs a transfer that starts right after a `DIV` write, pads it with `nops`, runs `tail`, and returns `A` once the program parks on its final `JR`.
fn run_div_aligned_transfer(console_model: ConsoleModel, nops: usize, tail: &[u8]) -> u8 {
    let mut body = vec![
        0xAF, // xor a
        0xE0, 0x04, // ldh ($04), a
        0xE0, 0x0F, // ldh ($0F), a
        0xE0, 0x01, // ldh ($01), a
        0x3E, 0x81, // ld a, $81
        0xE0, 0x02, // ldh ($02), a
    ];
    body.resize(body.len() + nops, 0x00);
    body.extend_from_slice(tail);
    let parked_pc = 0x0150 + body.len() as u16;
    body.extend_from_slice(&[0x18, 0xFE]); // jr -2

    let patches: Vec<_> = body
        .iter()
        .enumerate()
        .map(|(offset, &byte)| (0x0150 + offset, byte))
        .collect();
    let mut machine =
        Machine::new(MachineConfig::new(console_model).with_startup_mode(StartupMode::SkipBoot));
    machine
        .load_cartridge(build_test_rom(&[0x00, 0xC3, 0x50, 0x01], &patches))
        .expect("NoMBC test ROM should load");

    for _ in 0..20_000 {
        machine.step_t_cycle();
        let registers = machine.cpu().registers();
        if registers.pc == parked_pc + 1 {
            return registers.a;
        }
    }
    panic!("the test program never parked");
}

#[test]
fn div_write_sets_the_phase_of_the_internal_serial_clock() {
    let read_if = [0xF0, 0x0F]; // ldh a, ($0F)

    for console_model in [ConsoleModel::GameBoy, ConsoleModel::GameBoyColor] {
        // The eighth bit ends 1024 M-cycles after the `DIV` write, and the `IF` read is the third M-cycle of its `LDH`.
        assert_eq!(
            run_div_aligned_transfer(console_model, 1009, &read_if),
            0xE0
        );
        assert_eq!(
            run_div_aligned_transfer(console_model, 1010, &read_if),
            0xE8
        );
    }
}

#[test]
fn a_late_div_write_clocks_the_serial_transfer_early() {
    // `ldh ($04), a` with divider bit 7 set ends the eighth bit 128 M-cycles before its time; with bit 7 clear it only delays it.
    let late_reset = [0xE0, 0x04, 0xF0, 0x0F]; // ldh ($04), a ; ldh a, ($0F)

    assert_eq!(
        run_div_aligned_transfer(ConsoleModel::GameBoy, 1000, &late_reset),
        0xE8
    );
    assert_eq!(
        run_div_aligned_transfer(ConsoleModel::GameBoy, 960, &late_reset),
        0xE0
    );
}

#[test]
fn an_if_write_wins_over_a_serial_request_on_the_same_m_cycle() {
    let clear_if = [0xAF, 0xE0, 0x0F, 0xF0, 0x0F]; // xor a ; ldh ($0F), a ; ldh a, ($0F)

    for console_model in [ConsoleModel::GameBoy, ConsoleModel::GameBoyColor] {
        assert_eq!(
            run_div_aligned_transfer(console_model, 1008, &clear_if),
            0xE8,
            "a request after the write must stay pending"
        );
        assert_eq!(
            run_div_aligned_transfer(console_model, 1009, &clear_if),
            0xE0
        );
    }
}
