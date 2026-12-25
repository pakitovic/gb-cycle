use super::step::{PendingPpuMmioWrite, commit_pending_ppu_mmio_write, cpu_write_targets_ppu_mmio};
use super::*;
use crate::boot::{
    BootRomAssetKind, BootRomAssets, DMG_BOOT_LOGO_MAP_BYTES, DMG_BOOT_LOGO_MAP_VRAM_START,
    DMG_BOOT_LOGO_TILE_BYTES, DMG_BOOT_LOGO_TILE_VRAM_START,
};
use crate::bus::DmaMemoryRegionImpact;
use crate::cartridge::{
    CartridgeSlotState, PersistentCartState, PocketCameraFrame, PocketCameraFrameError,
};
use crate::debugger::BreakpointCondition;
use crate::dma::DmaTransferLifecycle;
use crate::external_port::{ExternalPortAttachmentKind, ExternalPortResetPolicy};
use crate::joypad::JoypadButton;
use crate::model::{
    CompatibilityPolicy, ConsoleModel, ExecutionMode, HardwareRevision, HostPlatform,
    OperatingMode, SgbHostProfile, StartupMode,
};
use crate::ppu::{
    PpuAccessMode, PpuLcdState, PpuStepObserver, PpuStepRegion, PpuVisibleOutputState,
};
use crate::rewind::{MachineRewindBuffer, MachineRewindConfig, MachineRewindSubframeCadence};
use crate::scheduler::{ExternalEvent, SchedulerSideEffect, TCycle};
use crate::serial::{SerialPeer, SerialTransferState};
use crate::speed::CgbSpeedMode;

const HEADER_MINIMUM_ROM_LEN: usize = 0x0150;
const PPU_DOTS_PER_LINE: u32 = 456;
const PPU_LINES_PER_FRAME: u32 = 154;
const CGB_IR_SIGNAL_VISIBLE_T_CYCLES: u64 = 19_900;

fn build_test_rom(program: &[u8]) -> Vec<u8> {
    let mut rom = vec![0xFF; HEADER_MINIMUM_ROM_LEN.max(32 * 1024)];
    for (offset, byte) in program.iter().copied().enumerate() {
        rom[0x0100 + offset] = byte;
    }
    rom[0x0147] = 0x00;
    rom[0x0148] = 0x00;
    rom[0x0149] = 0x00;
    rom
}

fn build_sgb_test_rom(program: &[u8]) -> Vec<u8> {
    let mut rom = build_test_rom(program);
    rom[0x0146] = 0x03;
    rom[0x014B] = 0x33;
    rom
}

fn build_test_rom_with_vector(program: &[u8], vector: u16, handler: &[u8]) -> Vec<u8> {
    let mut rom = build_test_rom(program);
    let vector = usize::from(vector);
    for (offset, byte) in handler.iter().copied().enumerate() {
        rom[vector + offset] = byte;
    }
    rom
}

fn build_cgb_native_test_rom(program: &[u8]) -> Vec<u8> {
    let mut rom = build_test_rom(program);
    rom[0x0143] = 0x80;
    rom
}

fn build_dmg_compatible_test_rom(program: &[u8]) -> Vec<u8> {
    let mut rom = build_test_rom(program);
    rom[0x0143] = 0x00;
    rom
}

fn build_cgb_native_binary_zero_new_licensee_test_rom(program: &[u8]) -> Vec<u8> {
    let mut rom = build_cgb_native_test_rom(program);
    rom[0x0144] = 0x00;
    rom[0x0145] = 0x00;
    rom[0x014B] = 0x33;
    rom
}

fn build_cgb_dmg_ext_test_rom(program: &[u8]) -> Vec<u8> {
    let mut rom = build_test_rom(program);
    rom[0x0143] = 0x88;
    rom
}

fn build_test_rom_with_header(
    program: &[u8],
    cartridge_type: u8,
    rom_size: u8,
    ram_size: u8,
) -> Vec<u8> {
    let mut rom = build_test_rom(program);
    rom[0x0147] = cartridge_type;
    rom[0x0148] = rom_size;
    rom[0x0149] = ram_size;
    rom
}

fn build_banked_test_rom(
    program: &[u8],
    cartridge_type: u8,
    rom_size: u8,
    ram_size: u8,
) -> Vec<u8> {
    let rom_len = match rom_size {
        0x00 => 32 * 1024,
        0x01 => 64 * 1024,
        0x02 => 128 * 1024,
        0x03 => 256 * 1024,
        0x04 => 512 * 1024,
        0x05 => 1024 * 1024,
        _ => 32 * 1024,
    };
    let mut rom = vec![0xFF; HEADER_MINIMUM_ROM_LEN.max(rom_len)];

    for bank in 0..(rom.len() / 0x4000) {
        let start = bank * 0x4000;
        rom[start] = bank as u8;
        rom[start + 0x0100] = bank as u8;
    }

    for (offset, byte) in program.iter().copied().enumerate() {
        rom[0x0100 + offset] = byte;
    }
    rom[0x0147] = cartridge_type;
    rom[0x0148] = rom_size;
    rom[0x0149] = ram_size;
    rom
}

fn build_cgb_banked_test_rom(
    program: &[u8],
    cartridge_type: u8,
    rom_size: u8,
    ram_size: u8,
) -> Vec<u8> {
    let mut rom = build_banked_test_rom(program, cartridge_type, rom_size, ram_size);
    rom[0x0143] = 0x80;
    rom
}

fn build_pocket_camera_rom() -> Vec<u8> {
    let mut rom = vec![0xFF; 1024 * 1024];
    rom[0x0000] = 0x12;
    rom[0x0100..0x0104].copy_from_slice(&[0x31, 0xFE, 0xFF, 0xAF]);
    rom[0x0104..0x0134].fill(0xCE);
    rom[0x0134..0x013C].copy_from_slice(b"CAMTEST!");
    rom[0x0143] = 0x80;
    rom[0x0146] = 0x03;
    rom[0x0147] = 0xFC;
    rom[0x0148] = 0x05;
    rom[0x0149] = 0x04;

    for bank in 0..(rom.len() / 0x4000) {
        let start = bank * 0x4000;
        rom[start] = bank as u8;
        rom[start + 0x0100] = bank as u8;
    }

    rom
}

#[test]
fn timer_startup_state_override_keeps_apu_div_phase_coherent() {
    let mut machine = Machine::new(crate::model::MachineConfig::new(ConsoleModel::GameBoy));
    machine
        .load_cartridge(build_test_rom(&[0x00]))
        .expect("test ROM should load");

    machine.apply_timer_startup_state(crate::timer::TimerStartupState {
        system_counter: 0x2000,
        tima: 0x12,
        tma: 0x34,
        tac: 0xF8,
    });

    let timer = machine.timer().snapshot();
    assert_eq!(timer.system_counter, 0x2000);
    assert_eq!(timer.tima, 0x12);
    assert_eq!(timer.tma, 0x34);
    assert_eq!(timer.tac, 0x00);
    assert_eq!(machine.apu().snapshot().div_apu, 0x01);
}

#[test]
fn cgb_skip_boot_uses_cartridge_entry_timer_and_raster_phase() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoyColor).with_startup_mode(StartupMode::SkipBoot),
    );
    machine
        .load_cartridge(build_cgb_native_binary_zero_new_licensee_test_rom(&[0x00]))
        .expect("CGB native binary-zero-new-licensee test ROM should load");

    assert_eq!(machine.timer().snapshot().system_counter, 0x1E98);
    assert_eq!(machine.ppu().snapshot().ly, 0x90);
    assert_eq!(machine.ppu().snapshot().line_dot, 164);
}

#[test]
fn cgb_and_agb_dmg_compatible_direct_boot_use_model_specific_timer_phase() {
    let mut cgb = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoyColor).with_startup_mode(StartupMode::SkipBoot),
    );
    cgb.load_cartridge(build_dmg_compatible_test_rom(&[0x00]))
        .expect("CGB DMG-compatible test ROM should load");

    let mut agb = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoyAdvance).with_startup_mode(StartupMode::SkipBoot),
    );
    agb.load_cartridge(build_dmg_compatible_test_rom(&[0x00]))
        .expect("AGB DMG-compatible test ROM should load");

    assert_eq!(cgb.timer().snapshot().system_counter, 0x2678);
    assert_eq!(agb.timer().snapshot().system_counter, 0x267C);
    assert_eq!(cgb.read_bus(0xFF04), 0x26);
    assert_eq!(agb.read_bus(0xFF04), 0x26);
}

#[test]
fn dmg_skip_boot_keeps_plain_synthetic_ppu_readback() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::SkipBoot),
    );
    machine
        .load_cartridge(build_test_rom(&[
            0xF0, 0x41, // ldh a,($41)
            0xE0, 0x80, // ldh ($80),a
            0xF0, 0x44, // ldh a,($44)
            0xE0, 0x81, // ldh ($81),a
            0x3E, 0xA5, // ld a,$A5
            0xE0, 0x82, // ldh ($82),a
            0x18, 0xFE, // jr .
        ]))
        .expect("NoMBC test ROM should load");

    let vram = machine.debug_vram_bytes();
    assert_eq!(
        vram[usize::from(DMG_BOOT_LOGO_TILE_VRAM_START - 0x8000)],
        DMG_BOOT_LOGO_TILE_BYTES[0]
    );
    assert_eq!(
        vram[usize::from(DMG_BOOT_LOGO_MAP_VRAM_START - 0x8000)],
        DMG_BOOT_LOGO_MAP_BYTES[0]
    );

    step_until(
        &mut machine,
        512,
        "SkipBoot PPU readback sample",
        |machine| machine.debug_hram_bytes()[0x02] == 0xA5,
    );

    // The boot ROM hands off late on line 153, so the first STAT read still reports VBlank with LY=LYC.
    assert_eq!(machine.debug_hram_bytes()[0x00], 0x85);
    assert_eq!(machine.debug_hram_bytes()[0x01], 0x00);
}

fn step_t_cycles(machine: &mut Machine, t_cycles: u64) {
    for _ in 0..t_cycles {
        machine.step_t_cycle();
    }
}

fn step_until(
    machine: &mut Machine,
    max_t_cycles: u64,
    description: &str,
    predicate: impl Fn(&Machine) -> bool,
) {
    for _ in 0..max_t_cycles {
        if predicate(machine) {
            return;
        }
        machine.step_t_cycle();
    }

    panic!("timed out before reaching save-state hardening point: {description}");
}

fn step_until_cpu_state(
    machine: &mut Machine,
    max_t_cycles: u64,
    description: &str,
    predicate: impl Fn(CpuExecutionState) -> bool,
) {
    for _ in 0..max_t_cycles {
        if predicate(machine.cpu().execution_state()) {
            return;
        }
        machine.step_t_cycle();
    }

    panic!("timed out before reaching CPU state: {description}");
}

#[test]
fn current_cycle_timer_request_can_preempt_the_next_opcode_fetch() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::SkipBoot),
    );
    machine
        .load_cartridge(build_test_rom_with_vector(
            &[
                0x3E, 0x00, // ld a,$00
                0xE0, 0x06, // ldh (TMA),a
                0xE0, 0x04, // ldh (DIV),a
                0x3E, 0x04, // ld a,$04
                0xE0, 0xFF, // ldh (IE),a
                0xAF, // xor a
                0xE0, 0x0F, // ldh (IF),a
                0x3E, 0xFE, // ld a,$FE
                0xE0, 0x05, // ldh (TIMA),a
                0x3E, 0x05, // ld a,$05
                0xE0, 0x07, // ldh (TAC),a
                0xFB, // ei
                0x00, // nop
                0x00, // nop
                0x00, // nop
                0x00, // nop
                0xF3, // di, must be preempted by the timer request
                0x3E, 0x99, // ld a,$99
                0xE0, 0x83, // ldh ($83),a
                0x18, 0xFE, // jr .
            ],
            0x0050,
            &[
                0x3E, 0x42, // ld a,$42
                0xE0, 0x83, // ldh ($83),a
                0x18, 0xFE, // jr .
            ],
        ))
        .expect("NoMBC test ROM should load");

    step_until(
        &mut machine,
        256,
        "timer interrupt handler marker",
        |machine| matches!(machine.debug_hram_bytes()[0x03], 0x42 | 0x99),
    );

    assert_eq!(
        machine.debug_hram_bytes()[0x03],
        0x42,
        "the timer request becomes visible on the same T-cycle as the next opcode slot, so DI must not run before service starts"
    );
}

fn assert_save_state_restores_continuation(
    mut machine: Machine,
    label: &str,
    dirty_t_cycles: u64,
    continuation_t_cycles: u64,
) -> Machine {
    let saved = machine.capture_save_state();
    let mut uninterrupted = machine.clone();

    step_t_cycles(&mut uninterrupted, continuation_t_cycles);
    step_t_cycles(&mut machine, dirty_t_cycles);

    machine
        .restore_save_state(&saved)
        .unwrap_or_else(|error| panic!("{label}: matching save-state restore failed: {error}"));
    assert_eq!(
        machine.capture_save_state(),
        saved,
        "{label}: restore must recreate the captured boundary exactly"
    );

    step_t_cycles(&mut machine, continuation_t_cycles);
    assert_eq!(
        machine.capture_save_state(),
        uninterrupted.capture_save_state(),
        "{label}: restored continuation diverged from uninterrupted execution"
    );

    machine
}

fn assert_rewind_restores_continuation(
    mut machine: Machine,
    label: &str,
    dirty_t_cycles: u64,
    continuation_t_cycles: u64,
) {
    let mut rewind = MachineRewindBuffer::new(
        MachineRewindConfig::default()
            .with_target_history_t_cycles(u64::MAX)
            .with_max_estimated_bytes(usize::MAX)
            .with_subframe_cadence(MachineRewindSubframeCadence::EveryTCycles(1)),
    );
    let expected_rewind_state = machine.capture_save_state();
    let mut uninterrupted = machine.clone();

    assert!(
        rewind.record_subframe(&machine),
        "{label}: rewind should capture the target state"
    );
    step_t_cycles(&mut machine, dirty_t_cycles);
    rewind
        .rewind_one(&mut machine)
        .unwrap_or_else(|error| panic!("{label}: rewind restore failed: {error}"))
        .unwrap_or_else(|| panic!("{label}: rewind buffer unexpectedly empty"));
    assert_eq!(
        machine.capture_save_state(),
        expected_rewind_state,
        "{label}: rewind must restore the captured target exactly"
    );

    step_t_cycles(&mut machine, continuation_t_cycles);
    step_t_cycles(&mut uninterrupted, continuation_t_cycles);
    assert_eq!(
        machine.capture_save_state(),
        uninterrupted.capture_save_state(),
        "{label}: rewind continuation diverged from uninterrupted execution"
    );
}

fn dma_seed_value(seed: u8, byte_index: u16) -> u8 {
    seed.wrapping_mul(17)
        .wrapping_add(byte_index as u8)
        .rotate_left(1)
}

fn seed_dma_source_page(machine: &mut Machine, source_page: u8, seed: u8) {
    let source_start = (source_page as u16) << 8;

    for byte_index in 0..160u16 {
        machine.write_bus(source_start + byte_index, dma_seed_value(seed, byte_index));
    }
}

fn force_cgb_speed_mode(machine: &mut Machine, speed_mode: CgbSpeedMode) {
    match speed_mode {
        CgbSpeedMode::Normal => {
            assert_eq!(machine.speed().current_speed(), CgbSpeedMode::Normal);
        }
        CgbSpeedMode::Double => {
            machine.write_bus(0xFF4D, 0x01);
            assert!(machine.speed.begin_prepared_speed_switch());
            assert_eq!(machine.speed().current_speed(), CgbSpeedMode::Double);
            assert_eq!(machine.read_bus(0xFF4D), 0xFE);
        }
    }
}

fn cgb_dma_speed_test_machine(speed_mode: CgbSpeedMode) -> Machine {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoyColor).with_startup_mode(StartupMode::SkipBoot),
    );
    machine
        .load_cartridge(build_cgb_native_test_rom(&[0x00; 16]))
        .expect("CGB native test ROM should load");
    force_cgb_speed_mode(&mut machine, speed_mode);
    assert_eq!(machine.ppu().snapshot().lcd_state, PpuLcdState::Enabled);
    machine
}

fn cgb_apu_div_event_test_machine(speed_mode: CgbSpeedMode) -> Machine {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoyColor).with_startup_mode(StartupMode::SkipBoot),
    );
    machine
        .load_cartridge(build_cgb_native_test_rom(&[0x00; 16]))
        .expect("CGB native test ROM should load");
    force_cgb_speed_mode(&mut machine, speed_mode);
    machine.write_bus(0xFF26, 0x80);
    machine
}

fn ppu_dot_position(machine: &Machine) -> u32 {
    let snapshot = machine.ppu().snapshot();
    u32::from(snapshot.ly) * PPU_DOTS_PER_LINE + u32::from(snapshot.line_dot)
}

fn ppu_dot_delta(before: u32, after: u32) -> u32 {
    if after >= before {
        after - before
    } else {
        after + PPU_DOTS_PER_LINE * PPU_LINES_PER_FRAME - before
    }
}

#[test]
fn machine_new_starts_on_the_first_t_cycle() {
    let machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::SkipBoot),
    );

    assert_eq!(machine.next_t_cycle(), TCycle::ZERO);
    assert_eq!(machine.config().console_model, ConsoleModel::GameBoy);
    assert_eq!(machine.cpu().console_model(), ConsoleModel::GameBoy);
    assert_eq!(machine.boot().startup_mode(), StartupMode::SkipBoot);
    assert!(machine.cartridge().is_empty());
    assert_eq!(
        machine.external_port().attachment_kind(),
        ExternalPortAttachmentKind::None
    );
}

#[test]
fn key1_mmio_is_live_only_for_native_cgb_mode() {
    let mut cgb = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoyColor).with_startup_mode(StartupMode::SkipBoot),
    );
    assert_eq!(cgb.read_bus(0xFF4D), 0x7E);
    cgb.write_bus(0xFF4D, 0x01);
    assert_eq!(cgb.read_bus(0xFF4D), 0x7F);

    let mut cgb_compat = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoyColor)
            .with_operating_mode(OperatingMode::GbCompatible)
            .with_startup_mode(StartupMode::SkipBoot),
    );
    cgb_compat.write_bus(0xFF4D, 0x01);
    assert_eq!(cgb_compat.read_bus(0xFF4D), 0xFF);
    assert_eq!(
        cgb_compat.speed().current_speed(),
        crate::speed::CgbSpeedMode::Normal
    );

    let mut dmg = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::SkipBoot),
    );
    dmg.write_bus(0xFF4D, 0x01);
    assert_eq!(dmg.read_bus(0xFF4D), 0xFF);
    assert_eq!(
        dmg.speed().current_speed(),
        crate::speed::CgbSpeedMode::Normal
    );
}

#[test]
fn cgb_stop_with_prepared_key1_switches_speed_and_preserves_lcd_domain_during_pause() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoyColor).with_startup_mode(StartupMode::SkipBoot),
    );
    machine
        .load_cartridge(build_cgb_native_test_rom(&[
            0x3E, 0x01, // LD A,$01
            0xE0, 0x4D, // LDH ($FF4D),A
            0x10, 0x00, // STOP + padding byte
            0x00, // NOP after the speed-switch pause
        ]))
        .expect("CGB native test ROM should load");

    step_until_cpu_state(
        &mut machine,
        128,
        "prepared STOP speed-switch pause",
        |state| matches!(state, CpuExecutionState::SpeedSwitchPause { .. }),
    );

    assert_eq!(machine.read_bus(0xFF4D), 0xFE);
    assert_eq!(
        machine.speed().current_speed(),
        crate::speed::CgbSpeedMode::Double
    );
    assert_eq!(machine.cpu().registers().pc, 0x0106);

    assert_eq!(
        machine.cpu().execution_state(),
        CpuExecutionState::SpeedSwitchPause {
            remaining_t_cycles: crate::speed::CgbSpeedMode::Double.speed_switch_pause_t_cycles(),
        }
    );

    let paused_ppu = machine.ppu().snapshot();
    let divider_hold = crate::speed::CgbSpeedMode::Double.speed_switch_divider_hold_t_cycles();
    assert_eq!(machine.timer().snapshot().system_counter, 0);
    step_t_cycles(&mut machine, u64::from(divider_hold));
    assert_eq!(machine.timer().snapshot().system_counter, 0);
    step_t_cycles(&mut machine, 10);
    assert!(matches!(
        machine.cpu().execution_state(),
        CpuExecutionState::SpeedSwitchPause { .. }
    ));
    assert_eq!(machine.timer().snapshot().system_counter, 10);
    assert_eq!(machine.ppu().snapshot().ly, paused_ppu.ly);
    assert_eq!(
        machine.ppu().snapshot().line_dot,
        paused_ppu.line_dot + (u16::from(divider_hold) + 10) / 2
    );

    step_until_cpu_state(
        &mut machine,
        u64::from(crate::speed::CGB_SPEED_SWITCH_PAUSE_T_CYCLES) + 128,
        "speed-switch pause completion",
        |state| matches!(state, CpuExecutionState::FetchOpcode { .. }),
    );
    assert_eq!(
        machine.speed().current_speed(),
        crate::speed::CgbSpeedMode::Double
    );
    // The clocks keep running for the 131072 T-cycles that follow the divider hold, which wrap the divider twice.
    assert_eq!(machine.timer().snapshot().system_counter, 0);
}

#[test]
fn cgb_speed_switch_pause_freezes_oam_dma() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoyColor).with_startup_mode(StartupMode::SkipBoot),
    );
    machine
        .load_cartridge(build_cgb_native_test_rom(&[
            0x3E, 0x01, // LD A,$01
            0xE0, 0x4D, // LDH ($FF4D),A
            0x3E, 0xC0, // LD A,$C0
            0xE0, 0x46, // LDH ($FF46),A
            0x10, 0x00, // STOP + padding byte
        ]))
        .expect("CGB native test ROM should load");

    step_until_cpu_state(&mut machine, 128, "speed-switch pause", |state| {
        matches!(state, CpuExecutionState::SpeedSwitchPause { .. })
    });
    // The transfer follows the CPU clock one M-cycle late.
    step_t_cycles(&mut machine, 8);
    let paused_dma = machine.dma().snapshot();
    assert_ne!(
        paused_dma.transfer_state,
        crate::dma::DmaTransferState::Idle
    );

    step_t_cycles(&mut machine, 4_096);

    assert!(matches!(
        machine.cpu().execution_state(),
        CpuExecutionState::SpeedSwitchPause { .. }
    ));
    assert_eq!(machine.dma().snapshot(), paused_dma);
}

#[test]
fn cgb_speed_switch_with_a_pending_interrupt_takes_one_byte_and_does_not_pause() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoyColor).with_startup_mode(StartupMode::SkipBoot),
    );
    machine
        .load_cartridge(build_cgb_native_test_rom(&[
            0x3E, 0x01, // LD A,1
            0xE0, 0x4D, // LDH [KEY1],A
            0xE0, 0x0F, // LDH [IF],A
            0xE0, 0xFF, // LDH [IE],A
            0xAF, // XOR A
            0x10, 0x3C, // STOP, whose second byte runs as INC A
            0x3C, // INC A
            0x18, 0xFE, // JR -2
        ]))
        .expect("test ROM should load");

    for _ in 0..200 {
        machine.step_t_cycle();
        assert!(!matches!(
            machine.cpu().execution_state(),
            CpuExecutionState::SpeedSwitchPause { .. }
        ));
    }

    assert_eq!(machine.cpu().registers().a, 2);
    assert_eq!(
        machine.speed().current_speed(),
        crate::speed::CgbSpeedMode::Double
    );
}

fn machine_in_stop(model: ConsoleModel) -> Machine {
    let mut machine =
        Machine::new(MachineConfig::new(model).with_startup_mode(StartupMode::SkipBoot));
    machine
        .load_cartridge(build_test_rom(&[
            0x10, 0x00, // STOP + padding byte
            0x18, 0xFE, // JR $0102 if STOP wakes unexpectedly
        ]))
        .expect("NoMBC STOP test ROM should load");
    step_until_cpu_state(&mut machine, 128, "STOP state", |state| {
        matches!(
            state,
            CpuExecutionState::Stopped | CpuExecutionState::ZombieStopped
        )
    });
    machine
}

#[test]
fn stop_blanks_the_dmg_screen_and_freezes_its_ppu() {
    let mut machine = machine_in_stop(ConsoleModel::GameBoy);
    let stopped = machine.ppu().snapshot();
    assert_eq!(stopped.visible_output, PpuVisibleOutputState::ForcedBlank);
    assert!(machine.ppu().framebuffer().iter().all(|&shade| shade == 0));

    for _ in 0..1_000 {
        machine.step_t_cycle();
    }

    let later = machine.ppu().snapshot();
    assert_eq!((later.ly, later.line_dot), (stopped.ly, stopped.line_dot));
}

#[test]
fn stop_keeps_the_cgb_ppu_running_and_drawing_black() {
    const FRAME_T_CYCLES: u32 = 70_224;

    let mut machine = machine_in_stop(ConsoleModel::GameBoyColor);
    let stopped = machine.ppu().snapshot();
    assert_ne!(stopped.mode, PpuAccessMode::Drawing);
    assert_eq!(stopped.visible_output, PpuVisibleOutputState::Driving);

    for _ in 0..456 {
        machine.step_t_cycle();
    }
    let next_line = machine.ppu().snapshot();
    assert_eq!(next_line.ly, stopped.ly + 1);
    assert_eq!(next_line.line_dot, stopped.line_dot);

    for _ in 456..FRAME_T_CYCLES {
        machine.step_t_cycle();
    }
    assert!(machine.ppu().framebuffer().iter().all(|&shade| shade == 3));
    assert_eq!(
        machine.timer().system_counter(),
        0,
        "the divider stays held"
    );
    assert_eq!(machine.cpu().execution_state(), CpuExecutionState::Stopped);
}

#[test]
fn step_t_cycle_advances_exactly_one_cycle_per_call() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoyPocket)
            .with_execution_mode(ExecutionMode::Permissive),
    );

    let first = machine.step_t_cycle();
    let second = machine.step_t_cycle();

    assert_eq!(first.t_cycle(), TCycle::new(0));
    assert_eq!(second.t_cycle(), TCycle::new(1));
    assert_eq!(machine.next_t_cycle(), TCycle::new(2));
}

#[test]
fn machine_accessors_expose_scheduler_config_and_tracer_without_side_effects() {
    let mut machine = Machine::new_summary(
        MachineConfig::new(ConsoleModel::GameBoyColor).with_startup_mode(StartupMode::SkipBoot),
    );

    assert_eq!(machine.config().console_model, ConsoleModel::GameBoyColor);
    assert_eq!(machine.scheduler().next_t_cycle(), TCycle::ZERO);
    assert_eq!(machine.tracer().next_sequence(), 0);

    machine.tracer_mut().reset();

    assert_eq!(machine.tracer().next_sequence(), 0);
}

#[derive(Default)]
struct RegionCollector {
    regions: Vec<MachineStepRegion>,
    ppu_regions: Vec<PpuStepRegion>,
}

impl MachineStepObserver for RegionCollector {
    fn begin_region(&mut self, region: MachineStepRegion) {
        self.regions.push(region);
    }

    fn begin_ppu_region(&mut self, region: PpuStepRegion) {
        self.ppu_regions.push(region);
    }
}

#[test]
fn step_observer_region_recording_capability_matches_default_and_noop_contracts() {
    let observer = RegionCollector::default();
    assert!(observer.records_regions());
    assert!(MachineStepObserver::records_ppu_regions(&observer));
    assert!(PpuStepObserver::records_ppu_regions(&observer));

    let observer = NoopMachineStepObserver;
    assert!(!observer.records_regions());
    assert!(!MachineStepObserver::records_ppu_regions(&observer));
    assert!(!PpuStepObserver::records_ppu_regions(&observer));

    let mut observer = NoopMachineStepObserver;
    observer.begin_region(MachineStepRegion::Cpu);
    observer.end_region(MachineStepRegion::Cpu);
    MachineStepObserver::begin_ppu_region(&mut observer, PpuStepRegion::Other);
    MachineStepObserver::end_ppu_region(&mut observer, PpuStepRegion::Other);
}

#[test]
fn step_t_cycle_with_observer_reports_regions_in_scheduler_order() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::SkipBoot),
    );
    let mut observer = RegionCollector::default();

    machine.step_t_cycle_with_observer(&mut observer);

    assert_eq!(
        observer.regions,
        vec![
            MachineStepRegion::Timer,
            MachineStepRegion::Apu,
            MachineStepRegion::Ppu,
            MachineStepRegion::Cpu,
            MachineStepRegion::Cpu,
        ]
    );
    assert_eq!(
        observer.ppu_regions,
        vec![
            PpuStepRegion::BusState,
            PpuStepRegion::BusSync,
            PpuStepRegion::BusView,
            PpuStepRegion::Tick,
            PpuStepRegion::ModeTiming,
            PpuStepRegion::RasterAdvance,
            PpuStepRegion::VisiblePrep,
            PpuStepRegion::Mode3Control,
            PpuStepRegion::RasterAdvance,
            PpuStepRegion::ModeTiming,
            PpuStepRegion::StatIrq,
            PpuStepRegion::BusSnapshot,
            PpuStepRegion::BusSnapshot,
            PpuStepRegion::PublishedAccess,
            PpuStepRegion::BusSync,
        ]
    );
}

#[test]
fn step_t_cycle_with_observer_preserves_ppu_state_across_a_frame() {
    let config =
        MachineConfig::new(ConsoleModel::GameBoyColor).with_startup_mode(StartupMode::SkipBoot);
    let mut unobserved = Machine::new_summary(config.clone());
    let mut observed = Machine::new_summary(config);
    let rom = build_cgb_native_test_rom(&[0x00; 16]);
    unobserved
        .load_cartridge(rom.clone())
        .expect("CGB native test ROM should load");
    observed
        .load_cartridge(rom)
        .expect("CGB native test ROM should load");

    let mut observer = RegionCollector::default();
    for _ in 0..(PPU_DOTS_PER_LINE * PPU_LINES_PER_FRAME) {
        unobserved.step_t_cycle();
        observed.step_t_cycle_with_observer(&mut observer);
    }

    assert_eq!(unobserved.next_t_cycle(), observed.next_t_cycle());
    assert_eq!(unobserved.ppu().snapshot(), observed.ppu().snapshot());
}

#[test]
fn machine_can_restore_cartridge_persistent_state_through_a_narrow_host_api() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::SkipBoot),
    );
    machine
        .load_cartridge(build_test_rom_with_header(&[0x00], 0x09, 0x00, 0x02))
        .expect("NoMBC+RAM+BATTERY test ROM should load");

    machine
        .restore_cartridge_persistent_state(&PersistentCartState::NoMbcRam {
            ram: vec![0xAB; 8 * 1024],
        })
        .expect("restoring cartridge RAM should succeed");

    assert_eq!(machine.read_bus(0xA000), 0xAB);
}

#[test]
fn machine_pocket_camera_host_api_is_gated_by_the_loaded_cartridge_family() {
    let frame = PocketCameraFrame {
        width: 1,
        height: 1,
        grayscale_pixels: vec![0x44],
    };

    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::SkipBoot),
    );
    assert!(!machine.has_pocket_camera());
    assert_eq!(
        machine.set_pocket_camera_frame(frame.clone()),
        Err(PocketCameraFrameError::UnsupportedCartridge)
    );
    assert_eq!(
        machine.clear_pocket_camera_frame(),
        Err(PocketCameraFrameError::UnsupportedCartridge)
    );

    machine
        .load_cartridge(build_test_rom_with_header(&[0x00], 0x09, 0x00, 0x02))
        .expect("NoMBC+RAM+BATTERY test ROM should load");
    assert!(!machine.has_pocket_camera());
    assert_eq!(
        machine.set_pocket_camera_frame(frame.clone()),
        Err(PocketCameraFrameError::UnsupportedCartridge)
    );

    machine
        .load_cartridge(build_pocket_camera_rom())
        .expect("Pocket Camera test ROM should load");
    assert!(machine.has_pocket_camera());
    machine
        .set_pocket_camera_frame(frame)
        .expect("Pocket Camera machines should accept host frames");
    machine
        .clear_pocket_camera_frame()
        .expect("Pocket Camera machines should restore the placeholder frame");
}

#[test]
fn machine_parts_keep_the_current_subsystem_boundaries_explicit() {
    let machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoyPocket).with_startup_mode(StartupMode::RealBoot),
    );

    let parts = machine.into_parts();

    assert!(parts.debug_controls.breakpoints().is_empty());
    assert!(parts.debug_controls.watchpoints().is_empty());
    assert_eq!(parts.cpu.console_model(), ConsoleModel::GameBoyPocket);
    assert_eq!(parts.bus.console_model(), ConsoleModel::GameBoyPocket);
    assert_eq!(parts.apu.console_model(), ConsoleModel::GameBoyPocket);
    assert_eq!(parts.ppu.console_model(), ConsoleModel::GameBoyPocket);
    assert_eq!(parts.dma.console_model(), ConsoleModel::GameBoyPocket);
    assert_eq!(parts.timer.console_model(), ConsoleModel::GameBoyPocket);
    assert_eq!(parts.serial.console_model(), ConsoleModel::GameBoyPocket);
    assert_eq!(
        parts.external_port.attachment_kind(),
        ExternalPortAttachmentKind::None
    );
    assert_eq!(parts.boot.console_model(), ConsoleModel::GameBoyPocket);
    assert_eq!(
        parts.interrupts.console_model(),
        ConsoleModel::GameBoyPocket
    );
    assert_eq!(parts.joypad.console_model(), ConsoleModel::GameBoyPocket);
    assert_eq!(parts.boot.startup_mode(), StartupMode::RealBoot);
    assert!(parts.cartridge.is_empty());
}

#[test]
fn machine_snapshot_exposes_scheduler_trace_and_live_phase_1_subsystems() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::SkipBoot),
    );

    machine.step_t_cycle();
    machine.step_t_cycle();

    let snapshot = machine.snapshot();

    assert_eq!(snapshot.config.console_model, ConsoleModel::GameBoy);
    assert_eq!(snapshot.scheduler.next_t_cycle, TCycle::new(2));
    assert_eq!(snapshot.trace.buffered_event_count, 42);
    assert_eq!(snapshot.debug_controls.breakpoint_count, 0);
    assert_eq!(snapshot.debug_controls.watchpoint_count, 0);
    assert_eq!(snapshot.cpu.console_model, ConsoleModel::GameBoy);
    assert_eq!(snapshot.apu.console_model, ConsoleModel::GameBoy);
    assert_eq!(snapshot.serial.console_model, ConsoleModel::GameBoy);
    assert_eq!(
        snapshot.external_port.attachment_kind(),
        ExternalPortAttachmentKind::None
    );
    assert_eq!(snapshot.interrupts.console_model, ConsoleModel::GameBoy);
    assert_eq!(snapshot.joypad.console_model, ConsoleModel::GameBoy);
    assert!(matches!(
        snapshot.cartridge.state,
        crate::CartridgeSlotState::Empty
    ));
}

#[test]
fn save_state_round_trips_exactly_at_a_t_cycle_boundary() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::SkipBoot),
    );
    machine
        .load_cartridge(build_test_rom(&[
            0x3E, 0x12, // ld a,$12
            0xE0, 0x01, // ldh ($01),a
            0x00, // nop
            0x18, 0xFD, // jr $0104
        ]))
        .expect("NoMBC test ROM should load");
    machine.set_external_port_attachment(ExternalPortAttachmentKind::Loopback);
    machine.set_joypad_button_pressed(JoypadButton::A, true);

    for _ in 0..64 {
        machine.step_t_cycle();
    }

    let saved = machine.capture_save_state();

    for _ in 0..37 {
        machine.step_t_cycle();
    }
    machine
        .restore_save_state(&saved)
        .expect("matching machine metadata should restore");

    assert_eq!(machine.capture_save_state(), saved);
}

#[test]
fn save_state_continuation_matches_uninterrupted_execution() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::SkipBoot),
    );
    machine
        .load_cartridge(build_test_rom(&[
            0x00, // nop
            0x3C, // inc a
            0xE0, 0x80, // ldh ($80),a
            0x18, 0xFA, // jr $0100
        ]))
        .expect("NoMBC test ROM should load");

    for _ in 0..91 {
        machine.step_t_cycle();
    }

    let saved = machine.capture_save_state();
    let mut uninterrupted = machine.clone();

    for _ in 0..211 {
        uninterrupted.step_t_cycle();
    }
    for _ in 0..53 {
        machine.step_t_cycle();
    }

    machine
        .restore_save_state(&saved)
        .expect("matching machine metadata should restore");
    for _ in 0..211 {
        machine.step_t_cycle();
    }

    assert_eq!(
        machine.capture_save_state(),
        uninterrupted.capture_save_state()
    );
}

#[test]
fn save_state_restore_rejects_incompatible_model_before_mutating() {
    let source = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::SkipBoot),
    );
    let saved = source.capture_save_state();
    let mut target = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoyPocket).with_startup_mode(StartupMode::SkipBoot),
    );
    let before = target.capture_save_state();

    let error = target
        .restore_save_state(&saved)
        .expect_err("model mismatch must be rejected");

    assert!(matches!(
        error,
        MachineSaveStateRestoreError::ConsoleModelMismatch {
            expected: ConsoleModel::GameBoy,
            actual: ConsoleModel::GameBoyPocket,
        }
    ));
    assert_eq!(target.capture_save_state(), before);
}

#[test]
fn save_state_restore_can_replace_runtime_boot_mapping_state() {
    let mut source = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::RealBoot),
    );
    source.write_bus(0xFF50, 0x01);
    assert!(!source.boot().is_boot_rom_mapped());
    let saved = source.capture_save_state();

    let mut target = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::RealBoot),
    );
    assert!(target.boot().is_boot_rom_mapped());

    target
        .restore_save_state(&saved)
        .expect("matching boot ROM identity should restore even when mapping state differs");

    assert_eq!(target.capture_save_state(), saved);
}

#[test]
fn cgb_real_boot_ff50_handoff_applies_boot_selected_compatible_mode() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoyColor).with_startup_mode(StartupMode::RealBoot),
    );

    assert!(machine.boot().is_boot_rom_mapped());
    assert_eq!(machine.config().operating_mode, OperatingMode::Cgb);
    assert_eq!(machine.bus().operating_mode(), OperatingMode::Cgb);
    assert_eq!(machine.speed().operating_mode(), OperatingMode::Cgb);

    machine.write_bus(0xFF4D, 0x01);
    assert!(machine.speed().switch_armed());

    machine.write_bus(0xFF4C, 0x04);
    machine.write_bus(0xFF50, 0x01);

    assert!(!machine.boot().is_boot_rom_mapped());
    assert_eq!(machine.config().operating_mode, OperatingMode::GbCompatible);
    assert_eq!(machine.bus().operating_mode(), OperatingMode::GbCompatible);
    assert_eq!(
        machine.speed().operating_mode(),
        OperatingMode::GbCompatible
    );
    assert!(!machine.speed().switch_armed());
    assert_eq!(machine.read_bus(0xFF4C), 0xFF);
    assert_eq!(machine.read_bus(0xFF4D), 0xFF);
    assert_eq!(machine.read_bus(0xFF4F), 0xFE);

    machine.write_bus(0xFF4C, 0x80);
    assert_eq!(machine.config().operating_mode, OperatingMode::GbCompatible);
    assert_eq!(machine.read_bus(0xFF4F), 0xFE);
}

#[test]
fn cgb_real_boot_ff50_handoff_selects_dmg_ext_only_with_experimental_policy() {
    let mut strict_machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoyColor).with_startup_mode(StartupMode::RealBoot),
    );
    strict_machine.write_bus(0xFF4C, 0x08);
    strict_machine.write_bus(0xFF50, 0x01);
    assert_eq!(strict_machine.config().operating_mode, OperatingMode::Cgb);
    assert_ne!(strict_machine.read_bus(0xFF4D), 0xFF);

    let mut experimental_machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoyColor)
            .with_startup_mode(StartupMode::RealBoot)
            .with_compatibility(CompatibilityPolicy::experimental()),
    );
    experimental_machine.write_bus(0xFF4C, 0x0C);
    experimental_machine.write_bus(0xFF50, 0x01);

    assert!(!experimental_machine.boot().is_boot_rom_mapped());
    assert_eq!(
        experimental_machine.config().operating_mode,
        OperatingMode::CgbDmgExt
    );
    assert_eq!(
        experimental_machine.bus().operating_mode(),
        OperatingMode::CgbDmgExt
    );
    assert_eq!(
        experimental_machine.speed().operating_mode(),
        OperatingMode::CgbDmgExt
    );
    assert_eq!(experimental_machine.read_bus(0xFF4C), 0xFF);
    assert_eq!(experimental_machine.read_bus(0xFF4D), 0x7E);
    assert_eq!(experimental_machine.read_bus(0xFF56), 0x3E);
    assert_eq!(experimental_machine.read_bus(0xFF55), 0xFF);
}

#[test]
fn cgb_real_boot_ff50_handoff_keeps_native_mode_when_boot_selects_cgb() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoyColor).with_startup_mode(StartupMode::RealBoot),
    );

    machine.write_bus(0xFF4C, 0x80);
    machine.write_bus(0xFF50, 0x01);

    assert!(!machine.boot().is_boot_rom_mapped());
    assert_eq!(machine.config().operating_mode, OperatingMode::Cgb);
    assert_eq!(machine.bus().operating_mode(), OperatingMode::Cgb);
    assert_eq!(machine.speed().operating_mode(), OperatingMode::Cgb);
    assert_ne!(machine.read_bus(0xFF4D), 0xFF);
    assert_ne!(machine.read_bus(0xFF4F), 0xFF);
}

#[test]
fn cgb_real_boot_ff50_handoff_keeps_the_boot_rom_timer_and_raster_phase() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoyColor).with_startup_mode(StartupMode::RealBoot),
    );
    machine
        .load_cartridge(build_cgb_native_binary_zero_new_licensee_test_rom(&[0x00]))
        .expect("CGB native binary-zero-new-licensee test ROM should load");

    let timer_before = machine.timer().snapshot().system_counter;
    let ppu_before = machine.ppu().snapshot();

    machine.write_bus(0xFF4C, 0x80);
    machine.write_bus(0xFF50, 0x01);

    let timer_after = machine.timer().snapshot();
    let ppu_after = machine.ppu().snapshot();
    assert!(!machine.boot().is_boot_rom_mapped());
    assert_eq!(timer_after.system_counter, timer_before);
    assert_eq!(ppu_after.ly, ppu_before.ly);
    assert_eq!(ppu_after.line_dot, ppu_before.line_dot);
}

#[test]
fn cgb_dmg_ext_direct_boot_header_requires_experimental_policy() {
    let mut strict_machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoyColor).with_startup_mode(StartupMode::SkipBoot),
    );
    strict_machine
        .load_cartridge(build_cgb_dmg_ext_test_rom(&[0x00]))
        .expect("strict noncanonical CGB header should load with diagnostics");
    assert_eq!(strict_machine.config().operating_mode, OperatingMode::Cgb);
    assert_ne!(strict_machine.read_bus(0xFF4D), 0xFF);

    let mut experimental_machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoyColor)
            .with_startup_mode(StartupMode::SkipBoot)
            .with_compatibility(CompatibilityPolicy::experimental()),
    );
    experimental_machine
        .load_cartridge(build_cgb_dmg_ext_test_rom(&[0x00]))
        .expect("experimental noncanonical CGB header should load");
    assert_eq!(
        experimental_machine.config().operating_mode,
        OperatingMode::CgbDmgExt
    );
    assert_eq!(experimental_machine.read_bus(0xFF4D), 0x7E);
    assert_eq!(experimental_machine.read_bus(0xFF76), 0x00);
    assert_eq!(experimental_machine.read_bus(0xFF69), 0xFF);
    assert_eq!(experimental_machine.read_bus(0xFF55), 0xFF);
}

#[test]
fn cgb_real_boot_overlay_gap_routes_cartridge_header_for_compact_and_sparse_images() {
    for len in [0x0800, 0x0900] {
        let mut boot_image = vec![0xE7; len];
        boot_image[0x0000] = 0x31;
        boot_image[0x00FF] = 0x32;
        boot_image[0x0100] = 0xE1;
        boot_image[0x01FF] = 0xE2;
        if len == 0x0900 {
            boot_image[0x0200] = 0x33;
        }
        let assets = BootRomAssets::none()
            .with_bytes(HardwareRevision::CpuCgbC, boot_image)
            .expect("synthetic CGB boot image should be accepted");

        let mut machine = Machine::new(
            MachineConfig::new(ConsoleModel::GameBoyColor)
                .with_revision(HardwareRevision::CpuCgbC)
                .with_startup_mode(StartupMode::RealBoot)
                .with_boot_rom_assets(assets),
        );
        machine
            .load_cartridge(build_cgb_native_test_rom(&[0xC3, 0x50, 0x01]))
            .expect("NoMBC CGB test ROM should load");

        assert!(machine.boot().is_boot_rom_mapped());
        assert_eq!(machine.read_bus(0x0000), 0x31);
        assert_eq!(machine.read_bus(0x00FF), 0x32);
        assert_eq!(machine.read_bus(0x0100), 0xC3);
        assert_eq!(machine.read_bus(0x0143), 0x80);
        assert_ne!(machine.read_bus(0x0100), 0xE1);
        assert_ne!(machine.read_bus(0x01FF), 0xE2);
    }
}

#[test]
fn save_state_restore_preserves_locked_cgb_real_boot_handoff_state() {
    let mut source = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoyColor).with_startup_mode(StartupMode::RealBoot),
    );
    source.write_bus(0xFF4C, 0x04);
    source.write_bus(0xFF50, 0x01);
    assert_eq!(source.config().operating_mode, OperatingMode::GbCompatible);
    assert!(!source.boot().is_boot_rom_mapped());
    let saved = source.capture_save_state();

    let mut target = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoyColor)
            .with_startup_mode(StartupMode::RealBoot)
            .with_operating_mode(OperatingMode::GbCompatible),
    );
    assert!(target.boot().is_boot_rom_mapped());

    target
        .restore_save_state(&saved)
        .expect("matching CGB boot handoff metadata should restore");

    assert_eq!(target.capture_save_state(), saved);
    assert_eq!(target.config().operating_mode, OperatingMode::GbCompatible);
    assert!(!target.boot().is_boot_rom_mapped());
    assert_eq!(target.read_bus(0xFF4D), 0xFF);
    assert_eq!(target.read_bus(0xFF4F), 0xFE);
}

#[test]
fn save_state_capture_restore_supports_rewind_style_subframe_cadence() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::SkipBoot),
    );
    machine
        .load_cartridge(build_test_rom(&[
            0x3E, 0x80, // ld a,$80
            0xE0, 0x02, // ldh ($02),a
            0x3C, // inc a
            0x18, 0xFB, // jr $0102
        ]))
        .expect("NoMBC test ROM should load");

    for cadence in [1, 7, 57, 113] {
        for _ in 0..cadence {
            machine.step_t_cycle();
        }

        let saved = machine.capture_save_state();

        for _ in 0..cadence {
            machine.step_t_cycle();
        }
        machine
            .restore_save_state(&saved)
            .expect("matching machine metadata should restore");

        assert_eq!(machine.capture_save_state(), saved);
    }
}

#[test]
fn save_state_hardening_preserves_cpu_mid_instruction_halt_and_ime_states() {
    let mut mid_instruction = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::SkipBoot),
    );
    mid_instruction
        .load_cartridge(build_test_rom(&[
            0xEA, 0x34, 0xC1, // ld ($C134),a
            0x18, 0xFE, // jr .
        ]))
        .expect("NoMBC test ROM should load");
    step_until(
        &mut mid_instruction,
        64,
        "CPU mid-instruction execution state",
        |machine| {
            let cpu = machine.cpu().snapshot();
            cpu.current_opcode == Some(0xEA)
                && matches!(
                    cpu.execution_state,
                    CpuExecutionState::Execute { step, .. } if step != 0
                )
        },
    );
    assert_save_state_restores_continuation(mid_instruction, "CPU mid-instruction", 37, 149);

    let mut ime_pending = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::SkipBoot),
    );
    ime_pending
        .load_cartridge(build_test_rom(&[
            0xFB, // ei
            0x00, // nop
            0x18, 0xFE, // jr .
        ]))
        .expect("NoMBC test ROM should load");
    step_until(&mut ime_pending, 64, "CPU pending IME enable", |machine| {
        machine.cpu().snapshot().delayed_ime_enable
    });
    assert_save_state_restores_continuation(ime_pending, "CPU pending IME", 19, 97);

    let mut halted = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::SkipBoot),
    );
    halted
        .load_cartridge(build_test_rom(&[
            0x76, // halt
            0x00, // nop padding
        ]))
        .expect("NoMBC test ROM should load");
    step_until(&mut halted, 64, "CPU HALT state", |machine| {
        machine.cpu().execution_state() == CpuExecutionState::Halted
    });
    assert_save_state_restores_continuation(halted, "CPU HALT", 31, 113);
}

/// A state from a version that cleared `IF` when the dispatch began.
#[test]
fn save_state_restore_completes_a_dispatch_whose_if_bit_was_already_cleared() {
    for dispatch_t_cycles in [0, 7, 17] {
        let mut machine = Machine::new(
            MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::SkipBoot),
        );
        machine
            .load_cartridge(build_test_rom(&[
                0xFB, // ei
                0x00, // nop
                0x18, 0xFE, // jr .
            ]))
            .expect("NoMBC test ROM should load");
        machine.write_bus(0xFFFF, 0x04);
        machine.write_bus(0xFF0F, 0x04);
        step_until(&mut machine, 64, "timer dispatch", |machine| {
            matches!(
                machine.cpu().execution_state(),
                CpuExecutionState::ServiceInterrupt { .. }
            )
        });
        for _ in 0..dispatch_t_cycles {
            let _ = machine.step_t_cycle();
        }

        machine.cpu.forget_dispatch_interrupt_enable_for_test();
        machine.interrupts.clear(crate::InterruptSource::Timer);
        let old_state = machine.capture_save_state();
        machine
            .restore_save_state(&old_state)
            .expect("the state should restore into its own machine");
        for _ in dispatch_t_cycles..20 {
            let _ = machine.step_t_cycle();
        }

        assert_eq!(machine.cpu().registers().pc, 0x0050);
        assert_eq!(machine.read_bus(0xFF0F), 0xE0);
    }
}

#[test]
fn save_state_hardening_preserves_mode3_window_fifo_and_obj_state() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::SkipBoot),
    );
    machine
        .load_cartridge(build_test_rom(&[0x00]))
        .expect("NoMBC test ROM should load");

    machine.write_bus(0xFF40, 0x00);
    machine.write_bus(0xFF42, 0x00);
    machine.write_bus(0xFF43, 0x00);
    machine.write_bus(0xFF4A, 0x00);
    machine.write_bus(0xFF4B, 0x07);
    for offset in 0..16u16 {
        machine.write_bus(0x8000 + offset, 0xFF);
    }
    machine.write_bus(0x9800, 0x00);
    machine.write_bus(0x9C00, 0x00);
    machine.write_bus(0xFE00, 16);
    machine.write_bus(0xFE01, 8);
    machine.write_bus(0xFE02, 0);
    machine.write_bus(0xFE03, 0);
    machine.write_bus(0xFF40, 0xF3);

    step_until(
        &mut machine,
        1_000,
        "PPU Mode 3 window FIFO with selected OBJ",
        |machine| {
            let ppu = machine.ppu().snapshot();
            ppu.mode == PpuAccessMode::Drawing
                && ppu.window_started_this_line
                && !ppu.selected_sprites.is_empty()
                && !ppu.bg_fifo_pixels.is_empty()
        },
    );

    assert_save_state_restores_continuation(machine, "PPU Mode 3 window/OBJ", 83, 367);
}

#[test]
fn save_state_hardening_preserves_active_dma_and_pending_restart() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::SkipBoot),
    );
    machine
        .load_cartridge(build_test_rom(&[0x00]))
        .expect("NoMBC test ROM should load");
    seed_dma_source_page(&mut machine, 0xC0, 0x11);
    seed_dma_source_page(&mut machine, 0xC1, 0x27);

    machine.write_bus(0xFF46, 0xC0);
    step_until(&mut machine, 64, "active OAM DMA transfer", |machine| {
        machine.dma().snapshot().transfer_state.lifecycle() == DmaTransferLifecycle::Active
    });
    machine.write_bus(0xFF46, 0xC1);
    let dma = machine.dma().snapshot();
    assert_eq!(dma.transfer_state.lifecycle(), DmaTransferLifecycle::Active);
    assert!(
        dma.pending_restart.is_some(),
        "second FF46 write during active DMA should be latched as a pending restart"
    );

    assert_save_state_restores_continuation(machine, "active DMA with pending restart", 41, 777);
}

#[test]
fn cgb_gdma_copies_wram_to_vram_and_stalls_cpu_until_complete() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoyColor).with_startup_mode(StartupMode::SkipBoot),
    );
    machine
        .load_cartridge(build_cgb_native_test_rom(&[
            0x04, // INC B
            0x04, // INC B
            0x04, // INC B
        ]))
        .expect("CGB native test ROM should load");
    machine.write_bus(0xFF40, 0x00);

    for offset in 0..0x20u16 {
        machine.write_bus(0xC120 + offset, 0x80 | offset as u8);
        machine.write_bus(0x8800 + offset, 0x00);
    }

    machine.write_bus(0xFF51, 0xC1);
    machine.write_bus(0xFF52, 0x20);
    machine.write_bus(0xFF53, 0x08);
    machine.write_bus(0xFF54, 0x00);
    let before_gdma = machine.cpu().registers();
    machine.write_bus(0xFF55, 0x01);

    step_t_cycles(&mut machine, 16);
    assert!(machine.dma().cpu_stall_active());
    assert_eq!(
        (machine.cpu().registers().pc, machine.cpu().registers().b),
        (before_gdma.pc + 1, before_gdma.b),
        "the burst starts after the opcode fetch and before that opcode executes"
    );

    step_until(&mut machine, 128, "GDMA completion", |machine| {
        machine.dma().read_hdma5() == 0xFF
    });
    step_t_cycles(&mut machine, 8);

    let vram = machine.debug_vram_bytes();
    let expected: Vec<_> = (0x80u8..0xA0).collect();
    assert_eq!(&vram[0x0800..0x0820], expected.as_slice());
    assert_ne!(machine.cpu().registers().b, before_gdma.b);
}

/// Requests a one-block GDMA to `8800` from the seeded page `C0`.
fn request_gdma_block(machine: &mut Machine) {
    machine.write_bus(0xFF51, 0xC0);
    machine.write_bus(0xFF52, 0x00);
    machine.write_bus(0xFF53, 0x08);
    machine.write_bus(0xFF54, 0x00);
    machine.write_bus(0xFF55, 0x00);
}

fn cgb_gdma_test_machine(program: &[u8]) -> Machine {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoyColor).with_startup_mode(StartupMode::SkipBoot),
    );
    machine
        .load_cartridge(build_cgb_native_test_rom(program))
        .expect("CGB native test ROM should load");
    machine.write_bus(0xFF40, 0x00);
    seed_dma_source_page(&mut machine, 0xC0, 0x35);
    for offset in 0..0x10u16 {
        machine.write_bus(0x8800 + offset, 0x00);
    }
    machine
}

fn seeded_vram_block() -> Vec<u8> {
    (0..0x10).map(|index| dma_seed_value(0x35, index)).collect()
}

/// Copies four blocks from page `C0` while line 1 is in mode 3, and marks with `x` each byte that VRAM does not receive.
fn gdma_bytes_lost_in_mode3(speed_mode: CgbSpeedMode, sprite: Option<[u8; 2]>) -> String {
    let mut machine = cgb_gdma_test_machine(&[0x18, 0xFE]); // JR -2
    for offset in 0..0xA0u16 {
        machine.write_bus(0xFE00 + offset, 0x00);
    }
    if let Some([y, x]) = sprite {
        machine.write_bus(0xFE00, y);
        machine.write_bus(0xFE01, x);
    }
    for offset in 0..0x40u16 {
        machine.write_bus(0xC000 + offset, 0x80 | offset as u8);
        machine.write_bus(0x8800 + offset, 0x00);
    }
    force_cgb_speed_mode(&mut machine, speed_mode);
    machine.write_bus(0xFFFF, 0x00);
    machine.write_bus(0xFF40, 0x93);
    step_until(&mut machine, 2_000, "line 1", |machine| {
        machine.ppu().ly() == 1 && machine.ppu().line_dot() == 88
    });
    machine.write_bus(0xFF51, 0xC0);
    machine.write_bus(0xFF52, 0x00);
    machine.write_bus(0xFF53, 0x08);
    machine.write_bus(0xFF54, 0x00);
    machine.write_bus(0xFF55, 0x03);
    step_t_cycles(&mut machine, 300);
    assert_eq!(machine.dma().read_hdma5(), 0xFF);

    machine.debug_vram_bytes()[0x0800..0x0840]
        .iter()
        .enumerate()
        .map(|(index, &byte)| match byte {
            0x00 => 'x',
            _ => {
                assert_eq!(byte, 0x80 | index as u8, "byte {index} landed elsewhere");
                '.'
            }
        })
        .collect()
}

#[test]
fn cgb_gdma_loses_the_bytes_that_meet_a_fetcher_read() {
    // Three of the four two-dot slots of a background tile hold a read.
    assert_eq!(
        gdma_bytes_lost_in_mode3(CgbSpeedMode::Normal, None),
        "xxx.xxx.xxx.xxx.xxx.xxx.xxx.xxx.xxx.xxx.xxx.xxx.xxx.xxx.xxx.xxx."
    );
    // An object fetch waits for the tile in flight, leaves the bus free while it reads OAM, and then does two reads of its own.
    assert_eq!(
        gdma_bytes_lost_in_mode3(CgbSpeedMode::Normal, Some([16, 48])),
        "xxx.xxx.xxx.xxx.xxx.xxx.xx...xxx.xxx.xxx.xxx.xxx.xxx.xxx.xxx.xxx"
    );
    // A byte takes two dots at double speed too.
    assert_eq!(
        gdma_bytes_lost_in_mode3(CgbSpeedMode::Double, None),
        ".xxx.xxx.xxx.xxx.xxx.xxx.xxx.xxx.xxx.xxx.xxx.xxx.xxx.xxx.xxx.xxx"
    );
}

#[test]
fn cgb_halt_holds_a_requested_gdma_and_runs_the_next_opcode_twice_after_it() {
    let mut machine = cgb_gdma_test_machine(&[
        0x76, // HALT
        0x04, // INC B
        0x18, 0xFE, // JR -2
    ]);
    machine.write_bus(0xFFFF, 0x04);
    machine.write_bus(0xFF0F, 0x00);
    step_until(&mut machine, 64, "HALT", |machine| {
        machine.cpu().execution_state() == CpuExecutionState::Halted
    });
    request_gdma_block(&mut machine);
    let b_before = machine.cpu().registers().b;

    step_t_cycles(&mut machine, 200);
    assert_eq!(&machine.debug_vram_bytes()[0x0800..0x0810], &[0; 0x10]);

    machine.write_bus(0xFF0F, 0x04);
    step_until(&mut machine, 64, "held GDMA", |machine| {
        machine.debug_vram_bytes()[0x0801] != 0
    });
    assert_eq!(machine.cpu().registers().b, b_before);
    step_t_cycles(&mut machine, 32);

    assert_eq!(
        &machine.debug_vram_bytes()[0x0800..0x0810],
        seeded_vram_block().as_slice()
    );
    assert_eq!(machine.cpu().registers().b, b_before.wrapping_add(2));
}

#[test]
fn cgb_speed_switch_with_a_requested_gdma_executes_the_stop_padding_byte() {
    for (speed_mode, copies_in_pause) in
        [(CgbSpeedMode::Normal, true), (CgbSpeedMode::Double, false)]
    {
        let mut machine = cgb_gdma_test_machine(&[
            0x10, 0x04, // STOP with INC B as its padding byte
            0x18, 0xFE, // JR -2
        ]);
        force_cgb_speed_mode(&mut machine, speed_mode);
        machine.write_bus(0xFFFF, 0x00);
        machine.write_bus(0xFF4D, 0x01);
        let stop_address = machine.cpu().registers().pc;
        step_until(&mut machine, 64, "STOP fetch", |machine| {
            machine.cpu().registers().pc == stop_address + 1
        });
        request_gdma_block(&mut machine);
        let b_before = machine.cpu().registers().b;

        step_until(&mut machine, 64, "speed-switch pause", |machine| {
            machine.cpu().speed_switch_pause_active()
        });
        step_t_cycles(&mut machine, 200);
        assert!(machine.cpu().speed_switch_pause_active());
        assert_eq!(
            machine.debug_vram_bytes()[0x080F] != 0,
            copies_in_pause,
            "{speed_mode:?}"
        );

        // A pending interrupt ends the pause early.
        machine.write_bus(0xFFFF, 0x04);
        machine.write_bus(0xFF0F, 0x04);
        step_t_cycles(&mut machine, 100);
        assert_eq!(
            &machine.debug_vram_bytes()[0x0800..0x0810],
            seeded_vram_block().as_slice()
        );
        assert_eq!(machine.cpu().registers().b, b_before.wrapping_add(1));
    }
}

#[test]
fn cgb_hdma_lcd_off_copies_one_block_and_waits_for_another_window() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoyColor).with_startup_mode(StartupMode::SkipBoot),
    );
    machine
        .load_cartridge(build_cgb_native_test_rom(&[0x00, 0x00, 0x00]))
        .expect("CGB native test ROM should load");
    machine.write_bus(0xFF40, 0x00);

    for offset in 0..0x40u16 {
        machine.write_bus(0xC120 + offset, 0x40 | offset as u8);
        machine.write_bus(0x8800 + offset, 0x00);
    }

    machine.write_bus(0xFF51, 0xC1);
    machine.write_bus(0xFF52, 0x20);
    machine.write_bus(0xFF53, 0x08);
    machine.write_bus(0xFF54, 0x00);
    machine.write_bus(0xFF55, 0x83);

    step_t_cycles(&mut machine, 96);

    let vram = machine.debug_vram_bytes();
    let expected: Vec<_> = (0x40u8..0x50).collect();
    assert_eq!(&vram[0x0800..0x0810], expected.as_slice());
    assert_eq!(&vram[0x0810..0x0840], &[0; 0x30]);
    assert_eq!(machine.dma().read_hdma5(), 0x02);
}

#[test]
fn cgb_stop_hides_the_hblank_periods_of_the_running_ppu_from_hdma() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoyColor).with_startup_mode(StartupMode::SkipBoot),
    );
    machine
        .load_cartridge(build_cgb_native_test_rom(&[0x10, 0x00, 0x18, 0xFE]))
        .expect("CGB native test ROM should load");
    machine.write_bus(0xFF00, 0x10);
    machine.write_bus(0xFF51, 0xC1);
    machine.write_bus(0xFF52, 0x20);
    machine.write_bus(0xFF53, 0x08);
    machine.write_bus(0xFF54, 0x00);
    machine.write_bus(0xFF55, 0x83);

    step_until_cpu_state(&mut machine, 128, "STOP state", |state| {
        state == CpuExecutionState::Stopped
    });
    step_until(&mut machine, 70_224, "line 5 in STOP", |machine| {
        machine.ppu().ly() == 5
    });
    assert_eq!(machine.dma().read_hdma5(), 0x03);

    machine.set_joypad_button_pressed(JoypadButton::A, true);
    step_until(&mut machine, 1_000, "line 6 after STOP", |machine| {
        machine.ppu().ly() == 6
    });
    assert_eq!(machine.dma().read_hdma5(), 0x02);
}

#[test]
fn cgb_hdma_active_block_publishes_video_bus_conflict_to_cpu_vram_access() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoyColor).with_startup_mode(StartupMode::SkipBoot),
    );
    machine
        .load_cartridge(build_cgb_native_test_rom(&[0x18, 0xFE]))
        .expect("CGB native HDMA bus-conflict test ROM should load");

    for offset in 0..0x10u16 {
        machine.write_bus(0xC120 + offset, 0xA0 | offset as u8);
        machine.write_bus(0x8800 + offset, 0x00);
    }

    machine.write_bus(0xFF51, 0xC1);
    machine.write_bus(0xFF52, 0x20);
    machine.write_bus(0xFF53, 0x08);
    machine.write_bus(0xFF54, 0x00);
    machine.write_bus(0xFF55, 0x80);
    assert!(
        !machine.dma().cpu_stall_active(),
        "HDMA must wait for a visible HBlank window before starting its block"
    );

    step_until(
        &mut machine,
        20_000,
        "first visible-HBlank HDMA block",
        |machine| machine.dma().cpu_stall_active(),
    );
    assert_eq!(machine.ppu().snapshot().mode, PpuAccessMode::HBlank);
    assert_eq!(
        machine.read_bus(0x8800),
        0xFF,
        "active HDMA must publish a video-bus conflict to CPU VRAM reads"
    );
    machine.write_bus(0x8800, 0x55);

    step_until(&mut machine, 128, "HDMA block completion", |machine| {
        machine.dma().read_hdma5() == 0xFF
    });

    let expected: Vec<_> = (0xA0u8..0xB0).collect();
    assert_eq!(
        &machine.debug_vram_bytes()[0x0800..0x0810],
        expected.as_slice(),
        "CPU VRAM writes attempted during active HDMA must be ignored in favor of DMA data"
    );
}

#[test]
fn cgb_hdma_uses_live_mbc5_rom_bank_mapping_between_blocks() {
    let mut rom = build_cgb_banked_test_rom(&[0x00; 16], 0x19, 0x01, 0x00);
    for offset in 0..0x10usize {
        rom[0x4000 + offset] = 0x10 | offset as u8;
        rom[0x8000 + 0x10 + offset] = 0x80 | offset as u8;
    }

    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoyColor).with_startup_mode(StartupMode::SkipBoot),
    );
    machine
        .load_cartridge(rom)
        .expect("CGB MBC5 ROM-bank HDMA test ROM should load");
    machine.write_bus(0xFF40, 0x00);
    for offset in 0..0x20u16 {
        machine.write_bus(0x8800 + offset, 0x00);
    }
    machine.write_bus(0x2000, 0x01);
    machine.write_bus(0xFF51, 0x40);
    machine.write_bus(0xFF52, 0x00);
    machine.write_bus(0xFF53, 0x08);
    machine.write_bus(0xFF54, 0x00);
    machine.write_bus(0xFF40, 0x91);
    machine.write_bus(0xFF55, 0x81);

    step_until(
        &mut machine,
        20_000,
        "first ROM-bank HDMA block",
        |machine| machine.dma().read_hdma5() == 0x00 && !machine.dma().cpu_stall_active(),
    );
    machine.write_bus(0x2000, 0x02);
    step_until(
        &mut machine,
        20_000,
        "second ROM-bank HDMA block",
        |machine| machine.dma().read_hdma5() == 0xFF,
    );

    let vram = machine.debug_vram_bytes();
    let expected_bank1: Vec<_> = (0x10u8..0x20).collect();
    let expected_bank2: Vec<_> = (0x80u8..0x90).collect();
    assert_eq!(&vram[0x0800..0x0810], expected_bank1.as_slice());
    assert_eq!(&vram[0x0810..0x0820], expected_bank2.as_slice());
}

#[test]
fn cgb_hdma_uses_live_mbc5_sram_bank_mapping_between_blocks() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoyColor).with_startup_mode(StartupMode::SkipBoot),
    );
    machine
        .load_cartridge(build_cgb_banked_test_rom(&[0x00; 16], 0x1B, 0x01, 0x03))
        .expect("CGB MBC5 SRAM-bank HDMA test ROM should load");
    machine.write_bus(0xFF40, 0x00);
    machine.write_bus(0x0000, 0x0A);
    machine.write_bus(0x4000, 0x00);
    for offset in 0..0x10u16 {
        machine.write_bus(0xA000 + offset, 0x30 | offset as u8);
        machine.write_bus(0x8800 + offset, 0x00);
    }
    machine.write_bus(0x4000, 0x01);
    for offset in 0..0x10u16 {
        machine.write_bus(0xA010 + offset, 0xB0 | offset as u8);
        machine.write_bus(0x8810 + offset, 0x00);
    }
    machine.write_bus(0x4000, 0x00);
    machine.write_bus(0xFF51, 0xA0);
    machine.write_bus(0xFF52, 0x00);
    machine.write_bus(0xFF53, 0x08);
    machine.write_bus(0xFF54, 0x00);
    machine.write_bus(0xFF40, 0x91);
    machine.write_bus(0xFF55, 0x81);

    step_until(
        &mut machine,
        20_000,
        "first SRAM-bank HDMA block",
        |machine| machine.dma().read_hdma5() == 0x00 && !machine.dma().cpu_stall_active(),
    );
    machine.write_bus(0x4000, 0x01);
    step_until(
        &mut machine,
        20_000,
        "second SRAM-bank HDMA block",
        |machine| machine.dma().read_hdma5() == 0xFF,
    );

    let vram = machine.debug_vram_bytes();
    let expected_bank0: Vec<_> = (0x30u8..0x40).collect();
    let expected_bank1: Vec<_> = (0xB0u8..0xC0).collect();
    assert_eq!(&vram[0x0800..0x0810], expected_bank0.as_slice());
    assert_eq!(&vram[0x0810..0x0820], expected_bank1.as_slice());
}

#[test]
fn cgb_model_keeps_existing_mappers_owned_by_cartridge() {
    let mut mbc1 = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoyColor).with_startup_mode(StartupMode::SkipBoot),
    );
    mbc1.load_cartridge(build_cgb_banked_test_rom(&[0x00; 16], 0x03, 0x01, 0x02))
        .expect("CGB MBC1 cartridge should load");
    assert_eq!(mbc1.cartridge().snapshot().state, CartridgeSlotState::Mbc1);
    assert_eq!(mbc1.read_bus(0x4000), 0x01);
    mbc1.write_bus(0x2000, 0x02);
    assert_eq!(mbc1.read_bus(0x4000), 0x02);
    mbc1.write_bus(0x0000, 0x0A);
    mbc1.write_bus(0xA000, 0x5A);
    assert_eq!(mbc1.read_bus(0xA000), 0x5A);

    let mut mbc2 = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoyColor).with_startup_mode(StartupMode::SkipBoot),
    );
    mbc2.load_cartridge(build_cgb_banked_test_rom(&[0x00; 16], 0x06, 0x01, 0x00))
        .expect("CGB MBC2 cartridge should load");
    assert_eq!(mbc2.cartridge().snapshot().state, CartridgeSlotState::Mbc2);
    mbc2.write_bus(0x2100, 0x03);
    assert_eq!(mbc2.read_bus(0x4000), 0x03);
    mbc2.write_bus(0x0000, 0x0A);
    mbc2.write_bus(0xA123, 0xAB);
    assert_eq!(mbc2.read_bus(0xA123) & 0x0F, 0x0B);

    let mut mbc3 = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoyColor).with_startup_mode(StartupMode::SkipBoot),
    );
    mbc3.load_cartridge(build_cgb_banked_test_rom(&[0x00; 16], 0x10, 0x01, 0x03))
        .expect("CGB MBC3 cartridge should load");
    assert_eq!(mbc3.cartridge().snapshot().state, CartridgeSlotState::Mbc3);
    mbc3.write_bus(0x2000, 0x02);
    assert_eq!(mbc3.read_bus(0x4000), 0x02);
    mbc3.write_bus(0x0000, 0x0A);
    mbc3.write_bus(0x4000, 0x00);
    mbc3.write_bus(0xA000, 0x6C);
    assert_eq!(mbc3.read_bus(0xA000), 0x6C);
    mbc3.write_bus(0x4000, 0x08);
    mbc3.write_bus(0xA000, 0x10);
    mbc3.write_bus(0x6000, 0x00);
    mbc3.write_bus(0x6000, 0x01);
    assert_eq!(mbc3.read_bus(0xA000), 0x10);
    mbc3.advance_cartridge_rtc_crystal_ticks(32_768);
    mbc3.write_bus(0x6000, 0x00);
    mbc3.write_bus(0x6000, 0x01);
    assert_eq!(mbc3.read_bus(0xA000), 0x11);

    let mut mbc5 = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoyColor).with_startup_mode(StartupMode::SkipBoot),
    );
    mbc5.load_cartridge(build_cgb_banked_test_rom(&[0x00; 16], 0x1B, 0x01, 0x03))
        .expect("CGB MBC5 cartridge should load");
    assert_eq!(mbc5.cartridge().snapshot().state, CartridgeSlotState::Mbc5);
    mbc5.write_bus(0x2000, 0x03);
    mbc5.write_bus(0x3000, 0x00);
    assert_eq!(mbc5.read_bus(0x4000), 0x03);
    mbc5.write_bus(0x0000, 0x0A);
    mbc5.write_bus(0x4000, 0x00);
    mbc5.write_bus(0xA000, 0x21);
    mbc5.write_bus(0x4000, 0x01);
    mbc5.write_bus(0xA000, 0x43);
    assert_eq!(mbc5.read_bus(0xA000), 0x43);
    mbc5.write_bus(0x4000, 0x00);
    assert_eq!(mbc5.read_bus(0xA000), 0x21);
}

#[test]
fn cgb_hdma_uses_live_destination_vbk_between_blocks() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoyColor).with_startup_mode(StartupMode::SkipBoot),
    );
    machine
        .load_cartridge(build_cgb_native_test_rom(&[0x00; 16]))
        .expect("CGB native HDMA VBK test ROM should load");
    machine.write_bus(0xFF40, 0x00);
    for offset in 0..0x20u16 {
        machine.write_bus(0xC120 + offset, 0x60 | offset as u8);
    }
    for bank in 0..=1 {
        machine.write_bus(0xFF4F, bank);
        for offset in 0..0x20u16 {
            machine.write_bus(0x8800 + offset, 0x00);
        }
    }
    machine.write_bus(0xFF4F, 0x00);
    machine.write_bus(0xFF51, 0xC1);
    machine.write_bus(0xFF52, 0x20);
    machine.write_bus(0xFF53, 0x08);
    machine.write_bus(0xFF54, 0x00);
    machine.write_bus(0xFF40, 0x91);
    machine.write_bus(0xFF55, 0x81);

    step_until(&mut machine, 20_000, "first VBK HDMA block", |machine| {
        machine.dma().read_hdma5() == 0x00 && !machine.dma().cpu_stall_active()
    });
    machine.write_bus(0xFF4F, 0x01);
    step_until(&mut machine, 20_000, "second VBK HDMA block", |machine| {
        machine.dma().read_hdma5() == 0xFF
    });

    let vram = machine.debug_vram_bytes();
    let expected_first: Vec<_> = (0x60u8..0x70).collect();
    let expected_second: Vec<_> = (0x70u8..0x80).collect();
    assert_eq!(&vram[0x0800..0x0810], expected_first.as_slice());
    assert_eq!(&vram[0x0810..0x0820], &[0; 0x10]);
    assert_eq!(&vram[0x2000 + 0x0800..0x2000 + 0x0810], &[0; 0x10]);
    assert_eq!(
        &vram[0x2000 + 0x0810..0x2000 + 0x0820],
        expected_second.as_slice()
    );
}

#[test]
fn cgb_vram_dma_from_vram_source_copies_the_last_rom_byte_and_then_open_bus() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoyColor).with_startup_mode(StartupMode::SkipBoot),
    );
    machine
        .load_cartridge(build_cgb_native_test_rom(&[0x3C]))
        .expect("CGB native test ROM should load");
    machine.write_bus(0xFF40, 0x00);

    for offset in 0..0x20u16 {
        machine.write_bus(0x8000 + offset, offset as u8);
        machine.write_bus(0x8820 + offset, 0x00);
    }

    machine.write_bus(0xFF51, 0x80);
    machine.write_bus(0xFF52, 0x00);
    machine.write_bus(0xFF53, 0x08);
    machine.write_bus(0xFF54, 0x20);
    machine.write_bus(0xFF55, 0x00);
    step_until(&mut machine, 96, "VRAM-source GDMA completion", |machine| {
        machine.dma().read_hdma5() == 0xFF
    });

    let mut expected = [0xFF; 0x10];
    expected[..2].fill(0x3C); // The opcode that the CPU fetched before the burst.
    assert_eq!(&machine.debug_vram_bytes()[0x0820..0x0830], &expected);
}

#[test]
fn cgb_oam_dma_copy_blocking_and_lcd_duration_are_speed_domain_explicit() {
    for speed_mode in [CgbSpeedMode::Normal, CgbSpeedMode::Double] {
        let mut machine = cgb_dma_speed_test_machine(speed_mode);
        let seed = match speed_mode {
            CgbSpeedMode::Normal => 0x13,
            CgbSpeedMode::Double => 0x27,
        };
        seed_dma_source_page(&mut machine, 0xC0, seed);
        let expected_oam: Vec<_> = (0..160u16)
            .map(|byte_index| dma_seed_value(seed, byte_index))
            .collect();

        let ppu_dot_before = ppu_dot_position(&machine);
        machine.write_bus(0xFF46, 0xC0);
        let transfer = machine
            .dma()
            .current_transfer()
            .expect("FF46 should start CGB OAM DMA");
        let total_t_cycles = u64::from(transfer.timing().total_t_cycles());
        assert_eq!(transfer.oam_speed_mode(), speed_mode);

        step_t_cycles(&mut machine, 7);
        assert_eq!(
            machine.dma().bus_state().active_region(),
            None,
            "the post-write startup seam must remain CPU-visible before OAM DMA blocks the bus"
        );

        step_t_cycles(&mut machine, 1);
        assert_eq!(
            machine.dma().bus_state().active_region(),
            Some(DmaMemoryRegionImpact::Oam)
        );
        machine.write_bus(0xFF80, 0xA0 | u8::from(speed_mode == CgbSpeedMode::Double));
        assert_eq!(
            machine.read_bus(0xFF80),
            0xA0 | u8::from(speed_mode == CgbSpeedMode::Double),
            "HRAM must remain CPU-accessible while CGB OAM DMA owns the source bus and OAM"
        );

        assert_eq!(machine.debug_oam_bytes()[0], expected_oam[0]);
        let pc_during_dma = machine.cpu().registers().pc;
        step_t_cycles(&mut machine, 8);
        assert_ne!(
            machine.cpu().registers().pc,
            pc_during_dma,
            "CGB OAM DMA should restrict the conflicted bus instead of fully stalling CPU execution"
        );

        step_t_cycles(&mut machine, total_t_cycles - 16);
        assert_eq!(
            machine.dma().transfer_lifecycle(),
            DmaTransferLifecycle::Completed
        );
        assert_eq!(&machine.debug_oam_bytes()[..160], expected_oam.as_slice());
        assert_eq!(
            ppu_dot_delta(ppu_dot_before, ppu_dot_position(&machine)),
            u32::from(transfer.lcd_domain_duration_dots()),
            "normal and double speed must differ in LCD-domain dots while preserving the 160 CPU-M-cycle DMA body"
        );
    }
}

#[test]
fn cgb_double_speed_does_not_shorten_hdma_block_timing() {
    let mut machine = cgb_dma_speed_test_machine(CgbSpeedMode::Double);
    machine.write_bus(0xFF40, 0x00);

    for offset in 0..0x10u16 {
        machine.write_bus(0xC120 + offset, 0xE0 | offset as u8);
        machine.write_bus(0x8840 + offset, 0x00);
    }

    machine.write_bus(0xFF51, 0xC1);
    machine.write_bus(0xFF52, 0x20);
    machine.write_bus(0xFF53, 0x08);
    machine.write_bus(0xFF54, 0x40);
    machine.write_bus(0xFF55, 0x80);

    step_until(&mut machine, 16, "HDMA block start", |machine| {
        machine.dma().cpu_stall_active()
    });
    step_t_cycles(&mut machine, 32);
    let first_half_expected: Vec<_> = (0xE0u8..0xE8).collect();
    assert_eq!(
        &machine.debug_vram_bytes()[0x0840..0x0849],
        [first_half_expected.as_slice(), &[0]].concat(),
        "a double-speed block must take 64 T-cycles, not 32"
    );

    step_t_cycles(&mut machine, 32);
    let expected: Vec<_> = (0xE0u8..0xF0).collect();
    assert_eq!(
        &machine.debug_vram_bytes()[0x0840..0x0850],
        expected.as_slice()
    );
    assert_eq!(machine.dma().read_hdma5(), 0x00);
    assert!(machine.dma().cpu_stall_active());

    step_t_cycles(&mut machine, 4);
    assert_eq!(machine.dma().read_hdma5(), 0xFF);
    assert!(!machine.dma().cpu_stall_active());
}

#[test]
fn cgb_double_speed_oam_dma_does_not_gate_lcd_or_apu_domains() {
    let mut with_dma = cgb_dma_speed_test_machine(CgbSpeedMode::Double);
    let mut without_dma = cgb_dma_speed_test_machine(CgbSpeedMode::Double);
    seed_dma_source_page(&mut with_dma, 0xC0, 0x31);

    with_dma.write_bus(0xFF46, 0xC0);
    step_t_cycles(&mut with_dma, 8);
    step_t_cycles(&mut without_dma, 8);
    assert_eq!(
        with_dma.dma().bus_state().active_region(),
        Some(DmaMemoryRegionImpact::Oam)
    );

    for machine in [&mut with_dma, &mut without_dma] {
        machine.apply_timer_startup_state(crate::timer::TimerStartupState {
            system_counter: 0x3FFE,
            tima: 0x00,
            tma: 0x00,
            tac: 0xF8,
        });
    }

    let ppu_with_before = ppu_dot_position(&with_dma);
    let ppu_without_before = ppu_dot_position(&without_dma);
    step_t_cycles(&mut with_dma, 16);
    step_t_cycles(&mut without_dma, 16);

    assert_eq!(
        ppu_dot_delta(ppu_with_before, ppu_dot_position(&with_dma)),
        ppu_dot_delta(ppu_without_before, ppu_dot_position(&without_dma)),
        "active OAM DMA must not gate or multiply the LCD domain"
    );
    assert_eq!(
        with_dma.apu().snapshot().div_apu,
        without_dma.apu().snapshot().div_apu,
        "active OAM DMA must not alter the double-speed APU frame-sequencer domain"
    );
    assert_eq!(with_dma.apu().snapshot().div_apu, 0x02);
    assert_eq!(
        with_dma.timer().snapshot().system_counter,
        without_dma.timer().snapshot().system_counter
    );
    assert_eq!(
        with_dma.dma().bus_state().active_region(),
        Some(DmaMemoryRegionImpact::Oam)
    );
}

#[test]
fn natural_div_apu_edges_advance_the_shared_apu_frame_sequencer() {
    let mut machine = cgb_apu_div_event_test_machine(CgbSpeedMode::Normal);
    machine.apply_timer_startup_state(crate::timer::TimerStartupState {
        system_counter: 0x1FFF,
        tima: 0x00,
        tma: 0x00,
        tac: 0xF8,
    });

    step_t_cycles(&mut machine, 1);

    assert_eq!(
        machine.apu().snapshot().div_apu,
        0x01,
        "natural timer edges must advance the APU only through the central DIV->APU frame-sequencer path"
    );
}

#[test]
fn div_mmio_writes_drive_the_same_shared_apu_event_as_natural_edges() {
    let mut machine = cgb_apu_div_event_test_machine(CgbSpeedMode::Normal);
    machine.apply_timer_startup_state(crate::timer::TimerStartupState {
        system_counter: 0x1000,
        tima: 0x00,
        tma: 0x00,
        tac: 0xF8,
    });

    machine.write_bus(0xFF04, 0x00);

    assert_eq!(
        machine.apu().snapshot().div_apu,
        0x01,
        "DIV writes must feed the same central DIV->APU event instead of a separate channel-specific route"
    );
}

fn write_div_when_visible_div_is_0x10(machine: &mut Machine) {
    while machine.read_bus(0xFF04) != 0x10 {
        machine.step_t_cycle();
    }
    machine.write_bus(0xFF04, 0x00);
}

#[test]
fn nr52_power_on_while_div_apu_signal_is_high_skips_the_first_div_write_length_clock() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoyColor).with_startup_mode(StartupMode::SkipBoot),
    );
    machine
        .load_cartridge(build_cgb_native_test_rom(&[0x00; 16]))
        .expect("CGB native test ROM should load");
    machine.apply_timer_startup_state(crate::timer::TimerStartupState {
        system_counter: 0x1000,
        tima: 0x00,
        tma: 0x00,
        tac: 0xF8,
    });

    machine.write_bus(0xFF26, 0x00);
    machine.write_bus(0xFF26, 0x80);

    assert_eq!(machine.apu().snapshot().div_apu, 0x07);

    machine.write_bus(0xFF13, 0xFF);
    machine.write_bus(0xFF11, 0xBF);
    machine.write_bus(0xFF12, 0xBF);
    machine.write_bus(0xFF14, 0xC1);
    assert_eq!(machine.read_bus(0xFF26) & 0x01, 0x01);

    write_div_when_visible_div_is_0x10(&mut machine);

    assert_eq!(
        machine.read_bus(0xFF26) & 0x01,
        0x01,
        "NR52 power-on during the high DIV-APU half must consume the timer-owned signal and skip the first write-induced length clock"
    );
}

#[test]
fn cgb_double_speed_apu_edges_consume_the_slice2_speed_domain_contract() {
    let mut machine = cgb_apu_div_event_test_machine(CgbSpeedMode::Double);
    machine.apply_timer_startup_state(crate::timer::TimerStartupState {
        system_counter: 0x1FFF,
        tima: 0x00,
        tma: 0x00,
        tac: 0xF8,
    });

    step_t_cycles(&mut machine, 1);
    assert_eq!(
        machine.apu().snapshot().div_apu,
        0x00,
        "double speed must not clock the APU from the normal-speed DIV bit"
    );

    machine.apply_timer_startup_state(crate::timer::TimerStartupState {
        system_counter: 0x3FFF,
        tima: 0x00,
        tma: 0x00,
        tac: 0xF8,
    });
    assert_eq!(machine.apu().snapshot().div_apu, 0x01);

    step_t_cycles(&mut machine, 1);

    assert_eq!(
        machine.apu().snapshot().div_apu,
        0x02,
        "double speed must consume the Slice 2 DIV/APU bit instead of creating a second frame-sequencer route"
    );
}

#[test]
fn save_state_hardening_preserves_timer_overflow_pipeline() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::SkipBoot),
    );
    machine
        .load_cartridge(build_test_rom(&[0x00]))
        .expect("NoMBC test ROM should load");

    machine.write_bus(0xFF0F, 0x00);
    machine.write_bus(0xFF04, 0x00);
    machine.write_bus(0xFF05, 0xFF);
    machine.write_bus(0xFF06, 0x42);
    machine.write_bus(0xFF07, 0x05);
    step_t_cycles(&mut machine, 16);

    assert_eq!(machine.read_bus(0xFF05), 0x00);
    assert_eq!(machine.read_bus(0xFF0F) & 0x04, 0x00);

    assert_save_state_restores_continuation(machine, "timer overflow pipeline", 5, 29);
}

#[test]
fn save_state_hardening_preserves_serial_transfers_in_flight() {
    let mut internal_clock = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::SkipBoot),
    );
    internal_clock
        .load_cartridge(build_test_rom(&[0x00]))
        .expect("NoMBC test ROM should load");
    internal_clock.set_external_port_attachment(ExternalPortAttachmentKind::Loopback);
    internal_clock.write_bus(0xFF01, 0x96);
    internal_clock.write_bus(0xFF02, 0x81);
    step_until(
        &mut internal_clock,
        1_200,
        "internal-clock serial transfer in flight",
        |machine| {
            matches!(
                machine.serial().snapshot().transfer_state,
                SerialTransferState::TransferRequested { bits_shifted } if (1..8).contains(&bits_shifted)
            )
        },
    );
    assert_save_state_restores_continuation(
        internal_clock,
        "internal-clock serial transfer",
        113,
        1_337,
    );

    let mut external_clock = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::SkipBoot),
    );
    external_clock
        .load_cartridge(build_test_rom(&[0x00]))
        .expect("NoMBC test ROM should load");
    external_clock.write_bus(0xFF01, 0xA5);
    external_clock.write_bus(0xFF02, 0x80);
    external_clock.queue_external_serial_clock();
    step_until(
        &mut external_clock,
        32,
        "external-clock serial transfer in flight",
        |machine| {
            matches!(
                machine.serial().snapshot().transfer_state,
                SerialTransferState::TransferRequested { bits_shifted } if bits_shifted == 1
            )
        },
    );
    assert_save_state_restores_continuation(
        external_clock,
        "external-clock serial transfer",
        17,
        89,
    );
}

#[test]
fn save_state_hardening_preserves_cgb_fast_serial_and_rp_latches() {
    let mut serial = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoyColor).with_startup_mode(StartupMode::SkipBoot),
    );
    serial
        .load_cartridge(build_cgb_native_test_rom(&[0x00]))
        .expect("CGB NoMBC test ROM should load");
    serial.set_external_port_attachment(ExternalPortAttachmentKind::Loopback);
    serial.write_bus(0xFF01, 0x96);
    serial.write_bus(0xFF02, 0x83);
    step_until(
        &mut serial,
        64,
        "CGB high-speed internal serial transfer in flight",
        |machine| {
            machine.serial().snapshot().cgb_high_speed_clock
                && matches!(
                    machine.serial().snapshot().transfer_state,
                    SerialTransferState::TransferRequested { bits_shifted } if (1..8).contains(&bits_shifted)
                )
        },
    );
    assert_save_state_restores_continuation(
        serial,
        "CGB high-speed internal serial transfer",
        19,
        257,
    );

    let mut rp = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoyColor).with_startup_mode(StartupMode::SkipBoot),
    );
    rp.load_cartridge(build_cgb_native_test_rom(&[0x00]))
        .expect("CGB NoMBC test ROM should load");
    rp.write_bus(0xFF56, 0xC1);
    assert_eq!(rp.read_bus(0xFF56), 0xFF);

    let saved = rp.capture_save_state();
    let mut uninterrupted = rp.clone();
    step_t_cycles(&mut uninterrupted, 32);

    rp.write_bus(0xFF56, 0x00);
    assert_eq!(rp.read_bus(0xFF56), 0x3E);
    step_t_cycles(&mut rp, 7);
    rp.restore_save_state(&saved)
        .expect("matching CGB RP save-state should restore");
    assert_eq!(rp.read_bus(0xFF56), 0xFF);
    step_t_cycles(&mut rp, 32);
    assert_eq!(rp.capture_save_state(), uninterrupted.capture_save_state());
}

#[test]
fn cgb_infrared_sensor_observes_own_emitter_after_warmup() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoyColor).with_startup_mode(StartupMode::SkipBoot),
    );
    machine
        .load_cartridge(build_cgb_native_test_rom(&[0xC3, 0x00, 0x01]))
        .expect("CGB NoMBC test ROM should load");

    machine.write_bus(0xFF56, 0xC1);
    step_t_cycles(&mut machine, CGB_IR_SIGNAL_VISIBLE_T_CYCLES - 1);

    assert_eq!(machine.read_bus(0xFF56) & 0x02, 0x02);
    assert!(!machine.cgb_infrared_effective_signal_detected());

    machine.step_t_cycle();

    assert!(machine.cgb_infrared_effective_signal_detected());
    assert_eq!(machine.read_bus(0xFF56) & 0x02, 0x00);
}

#[test]
fn agb_model_keeps_cgb_infrared_register_unavailable() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoyAdvance).with_startup_mode(StartupMode::SkipBoot),
    );
    machine
        .load_cartridge(build_cgb_native_test_rom(&[0xC3, 0x00, 0x01]))
        .expect("CGB NoMBC test ROM should load");

    assert_eq!(machine.read_bus(0xFF56), 0xFF);
    machine.write_bus(0xFF56, 0x00);
    assert_eq!(machine.read_bus(0xFF56), 0xFF);
    machine.write_bus(0xFF56, 0xC1);
    step_t_cycles(&mut machine, CGB_IR_SIGNAL_VISIBLE_T_CYCLES);

    assert_eq!(machine.read_bus(0xFF56), 0xFF);
    assert!(!machine.cgb_infrared_effective_signal_detected());
    assert_eq!(machine.cgb_infrared_status(), None);
}

#[test]
fn save_state_hardening_preserves_cgb_infrared_sensor_state() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoyColor).with_startup_mode(StartupMode::SkipBoot),
    );
    machine
        .load_cartridge(build_cgb_native_test_rom(&[0xC3, 0x00, 0x01]))
        .expect("CGB NoMBC test ROM should load");

    machine.write_bus(0xFF56, 0xC1);
    step_t_cycles(&mut machine, CGB_IR_SIGNAL_VISIBLE_T_CYCLES);
    assert_eq!(machine.read_bus(0xFF56) & 0x02, 0x00);

    let saved = machine.capture_save_state();
    let mut uninterrupted = machine.clone();
    step_t_cycles(&mut uninterrupted, 512);

    machine.write_bus(0xFF56, 0x00);
    step_t_cycles(&mut machine, 32);
    machine
        .restore_save_state(&saved)
        .expect("matching CGB IR save-state should restore");

    assert_eq!(machine.read_bus(0xFF56) & 0x02, 0x00);
    step_t_cycles(&mut machine, 512);
    assert_eq!(
        machine.capture_save_state(),
        uninterrupted.capture_save_state()
    );
}

#[test]
fn save_state_hardening_preserves_active_apu_channels_and_output_path() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::SkipBoot),
    );
    machine
        .load_cartridge(build_test_rom(&[0x00]))
        .expect("NoMBC test ROM should load");

    machine.write_bus(0xFF26, 0x80);
    machine.write_bus(0xFF24, 0x77);
    machine.write_bus(0xFF25, 0x11);
    machine.write_bus(0xFF11, 0x80);
    machine.write_bus(0xFF12, 0xF3);
    machine.write_bus(0xFF13, 0x00);
    machine.write_bus(0xFF14, 0x87);

    step_until(
        &mut machine,
        512,
        "active APU channel and HPF path",
        |machine| {
            let apu = machine.apu().snapshot();
            apu.powered
                && apu.channel_active_mask & 0x01 != 0
                && apu.channel_dac_mask & 0x01 != 0
                && (apu.output.hpf_capacitor.left != 0
                    || apu.output.hpf_capacitor.right != 0
                    || apu.output.hpf_output.left != 0
                    || apu.output.hpf_output.right != 0)
        },
    );

    assert_save_state_restores_continuation(machine, "active APU output path", 191, 1_024);
}

fn assert_mapper_save_state_restores_continuation(
    label: &str,
    rom: Vec<u8>,
    expected_state: CartridgeSlotState,
    configure: impl FnOnce(&mut Machine),
) {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::SkipBoot),
    );
    machine
        .load_cartridge(rom)
        .unwrap_or_else(|error| panic!("{label}: cartridge should load: {error:?}"));
    configure(&mut machine);
    assert_eq!(machine.cartridge().snapshot().state, expected_state);

    assert_save_state_restores_continuation(machine, label, 61, 389);
}

#[test]
fn save_state_hardening_preserves_representative_mapper_runtime_state() {
    assert_mapper_save_state_restores_continuation(
        "NoMBC RAM runtime",
        build_test_rom_with_header(&[0x00], 0x09, 0x00, 0x02),
        CartridgeSlotState::NoMbc,
        |machine| {
            machine.write_bus(0xA000, 0x5A);
            assert_eq!(machine.read_bus(0xA000), 0x5A);
        },
    );

    assert_mapper_save_state_restores_continuation(
        "MBC1 bank/RAM runtime",
        build_banked_test_rom(&[0x00], 0x03, 0x01, 0x02),
        CartridgeSlotState::Mbc1,
        |machine| {
            machine.write_bus(0x0000, 0x0A);
            machine.write_bus(0x2000, 0x02);
            machine.write_bus(0x6000, 0x01);
            machine.write_bus(0x4000, 0x01);
            machine.write_bus(0xA000, 0x66);
            assert_eq!(machine.read_bus(0xA000), 0x66);
        },
    );

    assert_mapper_save_state_restores_continuation(
        "MBC2 bank/nibble runtime",
        build_banked_test_rom(&[0x00], 0x06, 0x01, 0x00),
        CartridgeSlotState::Mbc2,
        |machine| {
            machine.write_bus(0x0000, 0x0A);
            machine.write_bus(0x2100, 0x03);
            machine.write_bus(0xA000, 0xAB);
            assert_eq!(machine.read_bus(0xA000) & 0x0F, 0x0B);
        },
    );

    assert_mapper_save_state_restores_continuation(
        "MBC3 RAM/RTC runtime",
        build_banked_test_rom(&[0x00], 0x10, 0x01, 0x02),
        CartridgeSlotState::Mbc3,
        |machine| {
            machine.write_bus(0x0000, 0x0A);
            machine.write_bus(0x2000, 0x02);
            machine.write_bus(0x4000, 0x00);
            machine.write_bus(0xA000, 0x77);
            machine.write_bus(0x4000, 0x08);
            machine.write_bus(0xA000, 0x12);
            machine.write_bus(0x6000, 0x00);
            machine.write_bus(0x6000, 0x01);
            machine.advance_cartridge_rtc_seconds(5);
            assert!(machine.cartridge().snapshot().rtc_access_ready_at.is_some());
        },
    );

    assert_mapper_save_state_restores_continuation(
        "MBC5 bank/RAM runtime",
        build_banked_test_rom(&[0x00], 0x1B, 0x01, 0x02),
        CartridgeSlotState::Mbc5,
        |machine| {
            machine.write_bus(0x0000, 0x0A);
            machine.write_bus(0x2000, 0x03);
            machine.write_bus(0x3000, 0x00);
            machine.write_bus(0x4000, 0x01);
            machine.write_bus(0xA000, 0x99);
            assert_eq!(machine.read_bus(0xA000), 0x99);
        },
    );

    assert_mapper_save_state_restores_continuation(
        "Pocket Camera capture runtime",
        build_pocket_camera_rom(),
        CartridgeSlotState::PocketCamera,
        |machine| {
            machine
                .set_pocket_camera_frame(PocketCameraFrame {
                    width: 128,
                    height: 112,
                    grayscale_pixels: vec![0x80; 128 * 112],
                })
                .expect("Pocket Camera frame should normalize");
            machine.write_bus(0x0000, 0x0A);
            machine.write_bus(0x4000, 0x10);
            machine.write_bus(0xA000, 0x01);
            let snapshot = machine.cartridge().snapshot();
            assert!(snapshot.camera_registers_selected);
            assert!(snapshot.camera_capture_ready_at.is_some());
        },
    );
}

#[test]
fn rewind_preserves_cpu_mid_instruction_halt_and_ime_states() {
    let mut mid_instruction = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::SkipBoot),
    );
    mid_instruction
        .load_cartridge(build_test_rom(&[
            0xEA, 0x34, 0xC1, // ld ($C134),a
            0x18, 0xFE, // jr .
        ]))
        .expect("NoMBC test ROM should load");
    step_until(
        &mut mid_instruction,
        64,
        "rewind CPU mid-instruction execution state",
        |machine| {
            let cpu = machine.cpu().snapshot();
            cpu.current_opcode == Some(0xEA)
                && matches!(
                    cpu.execution_state,
                    CpuExecutionState::Execute { step, .. } if step != 0
                )
        },
    );
    assert_rewind_restores_continuation(mid_instruction, "rewind CPU mid-instruction", 37, 149);

    let mut ime_pending = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::SkipBoot),
    );
    ime_pending
        .load_cartridge(build_test_rom(&[
            0xFB, // ei
            0x00, // nop
            0x18, 0xFE, // jr .
        ]))
        .expect("NoMBC test ROM should load");
    step_until(
        &mut ime_pending,
        64,
        "rewind CPU pending IME enable",
        |machine| machine.cpu().snapshot().delayed_ime_enable,
    );
    assert_rewind_restores_continuation(ime_pending, "rewind CPU pending IME", 19, 97);

    let mut halted = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::SkipBoot),
    );
    halted
        .load_cartridge(build_test_rom(&[
            0x76, // halt
            0x00, // nop padding
        ]))
        .expect("NoMBC test ROM should load");
    step_until(&mut halted, 64, "rewind CPU HALT state", |machine| {
        machine.cpu().execution_state() == CpuExecutionState::Halted
    });
    assert_rewind_restores_continuation(halted, "rewind CPU HALT", 31, 113);
}

#[test]
fn rewind_preserves_mode3_window_fifo_and_obj_state() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::SkipBoot),
    );
    machine
        .load_cartridge(build_test_rom(&[0x00]))
        .expect("NoMBC test ROM should load");

    machine.write_bus(0xFF40, 0x00);
    machine.write_bus(0xFF42, 0x00);
    machine.write_bus(0xFF43, 0x00);
    machine.write_bus(0xFF4A, 0x00);
    machine.write_bus(0xFF4B, 0x07);
    for offset in 0..16u16 {
        machine.write_bus(0x8000 + offset, 0xFF);
    }
    machine.write_bus(0x9800, 0x00);
    machine.write_bus(0x9C00, 0x00);
    machine.write_bus(0xFE00, 16);
    machine.write_bus(0xFE01, 8);
    machine.write_bus(0xFE02, 0);
    machine.write_bus(0xFE03, 0);
    machine.write_bus(0xFF40, 0xF3);

    step_until(
        &mut machine,
        1_000,
        "rewind PPU Mode 3 window FIFO with selected OBJ",
        |machine| {
            let ppu = machine.ppu().snapshot();
            ppu.mode == PpuAccessMode::Drawing
                && ppu.window_started_this_line
                && !ppu.selected_sprites.is_empty()
                && !ppu.bg_fifo_pixels.is_empty()
        },
    );

    assert_rewind_restores_continuation(machine, "rewind PPU Mode 3 window/OBJ", 83, 367);
}

#[test]
fn rewind_preserves_active_dma_and_pending_restart() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::SkipBoot),
    );
    machine
        .load_cartridge(build_test_rom(&[0x00]))
        .expect("NoMBC test ROM should load");
    seed_dma_source_page(&mut machine, 0xC0, 0x11);
    seed_dma_source_page(&mut machine, 0xC1, 0x27);

    machine.write_bus(0xFF46, 0xC0);
    step_until(
        &mut machine,
        64,
        "rewind active OAM DMA transfer",
        |machine| {
            machine.dma().snapshot().transfer_state.lifecycle() == DmaTransferLifecycle::Active
        },
    );
    machine.write_bus(0xFF46, 0xC1);
    assert!(
        machine.dma().snapshot().pending_restart.is_some(),
        "second FF46 write during active DMA should be latched as a pending restart"
    );

    assert_rewind_restores_continuation(machine, "rewind active DMA with pending restart", 41, 777);
}

#[test]
fn rewind_preserves_timer_overflow_pipeline() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::SkipBoot),
    );
    machine
        .load_cartridge(build_test_rom(&[0x00]))
        .expect("NoMBC test ROM should load");

    machine.write_bus(0xFF0F, 0x00);
    machine.write_bus(0xFF04, 0x00);
    machine.write_bus(0xFF05, 0xFF);
    machine.write_bus(0xFF06, 0x42);
    machine.write_bus(0xFF07, 0x05);
    step_t_cycles(&mut machine, 16);

    assert_eq!(machine.read_bus(0xFF05), 0x00);
    assert_eq!(machine.read_bus(0xFF0F) & 0x04, 0x00);

    assert_rewind_restores_continuation(machine, "rewind timer overflow pipeline", 5, 29);
}

#[test]
fn rewind_preserves_serial_transfers_in_flight() {
    let mut internal_clock = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::SkipBoot),
    );
    internal_clock
        .load_cartridge(build_test_rom(&[0x00]))
        .expect("NoMBC test ROM should load");
    internal_clock.set_external_port_attachment(ExternalPortAttachmentKind::Loopback);
    internal_clock.write_bus(0xFF01, 0x96);
    internal_clock.write_bus(0xFF02, 0x81);
    step_until(
        &mut internal_clock,
        1_200,
        "rewind internal-clock serial transfer in flight",
        |machine| {
            matches!(
                machine.serial().snapshot().transfer_state,
                SerialTransferState::TransferRequested { bits_shifted } if (1..8).contains(&bits_shifted)
            )
        },
    );
    assert_rewind_restores_continuation(
        internal_clock,
        "rewind internal-clock serial transfer",
        113,
        1_337,
    );

    let mut external_clock = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::SkipBoot),
    );
    external_clock
        .load_cartridge(build_test_rom(&[0x00]))
        .expect("NoMBC test ROM should load");
    external_clock.write_bus(0xFF01, 0xA5);
    external_clock.write_bus(0xFF02, 0x80);
    external_clock.queue_external_serial_clock();
    step_until(
        &mut external_clock,
        32,
        "rewind external-clock serial transfer in flight",
        |machine| {
            matches!(
                machine.serial().snapshot().transfer_state,
                SerialTransferState::TransferRequested { bits_shifted } if bits_shifted == 1
            )
        },
    );
    assert_rewind_restores_continuation(
        external_clock,
        "rewind external-clock serial transfer",
        17,
        89,
    );
}

#[test]
fn rewind_preserves_active_apu_channels_and_output_path() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::SkipBoot),
    );
    machine
        .load_cartridge(build_test_rom(&[0x00]))
        .expect("NoMBC test ROM should load");

    machine.write_bus(0xFF26, 0x80);
    machine.write_bus(0xFF24, 0x77);
    machine.write_bus(0xFF25, 0x11);
    machine.write_bus(0xFF11, 0x80);
    machine.write_bus(0xFF12, 0xF3);
    machine.write_bus(0xFF13, 0x00);
    machine.write_bus(0xFF14, 0x87);

    step_until(
        &mut machine,
        512,
        "rewind active APU channel and HPF path",
        |machine| {
            let apu = machine.apu().snapshot();
            apu.powered
                && apu.channel_active_mask & 0x01 != 0
                && apu.channel_dac_mask & 0x01 != 0
                && (apu.output.hpf_capacitor.left != 0
                    || apu.output.hpf_capacitor.right != 0
                    || apu.output.hpf_output.left != 0
                    || apu.output.hpf_output.right != 0)
        },
    );

    assert_rewind_restores_continuation(machine, "rewind active APU output path", 191, 1_024);
}

fn assert_mapper_rewind_restores_continuation(
    label: &str,
    rom: Vec<u8>,
    expected_state: CartridgeSlotState,
    configure: impl FnOnce(&mut Machine),
) {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::SkipBoot),
    );
    machine
        .load_cartridge(rom)
        .unwrap_or_else(|error| panic!("{label}: cartridge should load: {error:?}"));
    configure(&mut machine);
    assert_eq!(machine.cartridge().snapshot().state, expected_state);

    assert_rewind_restores_continuation(machine, label, 61, 389);
}

#[test]
fn rewind_preserves_representative_mapper_runtime_state() {
    assert_mapper_rewind_restores_continuation(
        "rewind NoMBC RAM runtime",
        build_test_rom_with_header(&[0x00], 0x09, 0x00, 0x02),
        CartridgeSlotState::NoMbc,
        |machine| {
            machine.write_bus(0xA000, 0x5A);
            assert_eq!(machine.read_bus(0xA000), 0x5A);
        },
    );

    assert_mapper_rewind_restores_continuation(
        "rewind MBC1 bank/RAM runtime",
        build_banked_test_rom(&[0x00], 0x03, 0x01, 0x02),
        CartridgeSlotState::Mbc1,
        |machine| {
            machine.write_bus(0x0000, 0x0A);
            machine.write_bus(0x2000, 0x02);
            machine.write_bus(0x6000, 0x01);
            machine.write_bus(0x4000, 0x01);
            machine.write_bus(0xA000, 0x66);
            assert_eq!(machine.read_bus(0xA000), 0x66);
        },
    );

    assert_mapper_rewind_restores_continuation(
        "rewind MBC2 bank/nibble runtime",
        build_banked_test_rom(&[0x00], 0x06, 0x01, 0x00),
        CartridgeSlotState::Mbc2,
        |machine| {
            machine.write_bus(0x0000, 0x0A);
            machine.write_bus(0x2100, 0x03);
            machine.write_bus(0xA000, 0xAB);
            assert_eq!(machine.read_bus(0xA000) & 0x0F, 0x0B);
        },
    );

    assert_mapper_rewind_restores_continuation(
        "rewind MBC3 RAM/RTC runtime",
        build_banked_test_rom(&[0x00], 0x10, 0x01, 0x02),
        CartridgeSlotState::Mbc3,
        |machine| {
            machine.write_bus(0x0000, 0x0A);
            machine.write_bus(0x2000, 0x02);
            machine.write_bus(0x4000, 0x00);
            machine.write_bus(0xA000, 0x77);
            machine.write_bus(0x4000, 0x08);
            machine.write_bus(0xA000, 0x12);
            machine.write_bus(0x6000, 0x00);
            machine.write_bus(0x6000, 0x01);
            machine.advance_cartridge_rtc_seconds(5);
            assert!(machine.cartridge().snapshot().rtc_access_ready_at.is_some());
        },
    );

    assert_mapper_rewind_restores_continuation(
        "rewind MBC5 bank/RAM runtime",
        build_banked_test_rom(&[0x00], 0x1B, 0x01, 0x02),
        CartridgeSlotState::Mbc5,
        |machine| {
            machine.write_bus(0x0000, 0x0A);
            machine.write_bus(0x2000, 0x03);
            machine.write_bus(0x3000, 0x00);
            machine.write_bus(0x4000, 0x01);
            machine.write_bus(0xA000, 0x99);
            assert_eq!(machine.read_bus(0xA000), 0x99);
        },
    );

    assert_mapper_rewind_restores_continuation(
        "rewind Pocket Camera capture runtime",
        build_pocket_camera_rom(),
        CartridgeSlotState::PocketCamera,
        |machine| {
            machine
                .set_pocket_camera_frame(PocketCameraFrame {
                    width: 128,
                    height: 112,
                    grayscale_pixels: vec![0x80; 128 * 112],
                })
                .expect("Pocket Camera frame should normalize");
            machine.write_bus(0x0000, 0x0A);
            machine.write_bus(0x4000, 0x10);
            machine.write_bus(0xA000, 0x01);
            let snapshot = machine.cartridge().snapshot();
            assert!(snapshot.camera_registers_selected);
            assert!(snapshot.camera_capture_ready_at.is_some());
        },
    );
}

#[test]
fn staged_ppu_mmio_write_leaves_ppu_storage_unchanged_until_commit_phase() {
    let mut ppu = Ppu::new(ConsoleModel::GameBoy);
    let mut pending = Some(PendingPpuMmioWrite {
        address: 0xFF42,
        value: 0x12,
        commit_delay_t_cycles: 0,
    });

    assert_eq!(ppu.read_register(0xFF42), 0x00);

    commit_pending_ppu_mmio_write(&mut ppu, &mut pending);

    assert_eq!(ppu.read_register(0xFF42), 0x12);
    assert!(pending.is_none());
}

#[test]
fn cgb_palette_ppu_mmio_commit_route_is_native_cgb_only() {
    let native =
        crate::bus::Bus::new_with_operating_mode(ConsoleModel::GameBoyColor, OperatingMode::Cgb);
    let cgb_dmg_ext = crate::bus::Bus::new_with_operating_mode(
        ConsoleModel::GameBoyColor,
        OperatingMode::CgbDmgExt,
    );
    let compatible = crate::bus::Bus::new_with_operating_mode(
        ConsoleModel::GameBoyColor,
        OperatingMode::GbCompatible,
    );
    let dmg = crate::bus::Bus::new(ConsoleModel::GameBoy);

    assert!(cpu_write_targets_ppu_mmio(&native, 0xFF68));
    assert!(cpu_write_targets_ppu_mmio(&native, 0xFF69));
    assert!(cpu_write_targets_ppu_mmio(&cgb_dmg_ext, 0xFF68));
    assert!(!cpu_write_targets_ppu_mmio(&cgb_dmg_ext, 0xFF69));
    assert!(cpu_write_targets_ppu_mmio(&cgb_dmg_ext, 0xFF6A));
    assert!(!cpu_write_targets_ppu_mmio(&cgb_dmg_ext, 0xFF6B));
    assert!(cpu_write_targets_ppu_mmio(&cgb_dmg_ext, 0xFF6C));
    assert!(!cpu_write_targets_ppu_mmio(&compatible, 0xFF68));
    assert!(!cpu_write_targets_ppu_mmio(&compatible, 0xFF69));
    assert!(!cpu_write_targets_ppu_mmio(&dmg, 0xFF68));
    assert!(!cpu_write_targets_ppu_mmio(&dmg, 0xFF69));
}

#[test]
fn cpu_ppu_mmio_writes_commit_during_phase_7_of_the_same_t_cycle() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::SkipBoot),
    );
    machine
        .load_cartridge(build_test_rom(&[
            0x3E, 0x00, // ld a,$00
            0xE0, 0x40, // ldh ($40),a
            0x18, 0xFE, // jr .
        ]))
        .expect("NoMBC test ROM should load");

    let mut commit_context = None;
    for _ in 0..32 {
        let context = machine.step_t_cycle();
        if machine.read_bus(0xFF40) == 0x00 {
            commit_context = Some(context);
            break;
        }
    }

    let context = commit_context.expect("CPU LCDC write should commit within 32 T-cycles");
    assert!(
        context
            .queued_side_effects()
            .contains(&SchedulerSideEffect::CommitMmioWrite)
    );
    assert_eq!(machine.ppu().snapshot().lcd_state, PpuLcdState::Disabled);
}

#[test]
fn cgb_delayed_lyc_write_survives_a_back_to_back_ppu_mmio_write() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoyColor).with_startup_mode(StartupMode::SkipBoot),
    );
    machine
        .load_cartridge(build_test_rom(&[
            0x31, 0x46, 0xFF, // ld sp,$FF46
            0x01, 0x00, 0x77, // ld bc,$7700
            0xC5, // push bc -> writes $77 to $FF45, then $00 to $FF44
            0x18, 0xFE, // jr .
        ]))
        .expect("NoMBC test ROM should load");

    for _ in 0..128 {
        machine.step_t_cycle();
    }

    assert_eq!(machine.read_bus(0xFF45), 0x77);
}

#[test]
fn joypad_host_input_is_ingested_during_external_event_ingress() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::SkipBoot),
    );

    machine.write_bus(0xFF00, 0x10);
    machine.set_joypad_button_pressed(JoypadButton::A, true);

    assert_eq!(machine.read_bus(0xFF00), 0xDF);
    assert_eq!(machine.joypad().pressed_mask(), 0x00);

    let context = machine.step_t_cycle();

    assert_eq!(
        context.phase(),
        crate::scheduler::SchedulerPhase::CpuWakeInterruptEvaluation
    );
    assert_eq!(
        context.external_events(),
        &[ExternalEvent::HostInputChanged]
    );
    assert_eq!(machine.joypad().pressed_mask(), 0x10);
    assert_eq!(machine.read_bus(0xFF00), 0xDE);
}

#[test]
fn external_serial_clock_is_ingested_during_external_event_ingress() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::SkipBoot),
    );

    machine.write_bus(0xFF01, 0x81);
    machine.write_bus(0xFF02, 0x80);
    machine.queue_external_serial_clock();

    let context = machine.step_t_cycle();

    assert_eq!(
        context.external_events(),
        &[ExternalEvent::ExternalSerialClock]
    );
    assert_eq!(machine.read_bus(0xFF01), 0x03);
}

#[test]
fn external_serial_clock_is_dropped_while_cpu_stop_is_active() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::SkipBoot),
    );

    machine
        .load_cartridge(build_test_rom(&[0x10, 0x00, 0x00]))
        .expect("NoMBC test ROM should load");

    machine.write_bus(0xFF00, 0x10);
    machine.write_bus(0xFF01, 0x81);
    machine.write_bus(0xFF02, 0x80);

    for _ in 0..8 {
        machine.step_t_cycle();
    }

    assert_eq!(
        machine.cpu().execution_state(),
        crate::cpu::CpuExecutionState::Stopped
    );

    machine.queue_external_serial_clock();
    let context = machine.step_t_cycle();

    assert!(context.external_events().is_empty());
    assert_eq!(machine.read_bus(0xFF01), 0x81);
    assert_eq!(
        machine.serial().transfer_state(),
        crate::serial::SerialTransferState::TransferRequested { bits_shifted: 0 }
    );
}

#[test]
fn load_cartridge_restarts_skip_boot_runtime_from_cycle_zero() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::SkipBoot),
    );
    let mut first_rom = build_test_rom(&[0x00]);
    let mut second_rom = build_test_rom(&[0x00]);
    first_rom[0x014D] = 0x7F;
    second_rom[0x014D] = 0x00;

    machine
        .load_cartridge(first_rom)
        .expect("supported NoMBC image should load");
    machine
        .debug_controls_mut()
        .add_breakpoint(BreakpointCondition::ProgramCounter(0x0100));
    machine.set_external_port_attachment(ExternalPortAttachmentKind::Loopback);
    machine.set_joypad_button_pressed(JoypadButton::A, true);
    machine.step_t_cycle();
    machine.step_t_cycle();

    assert_eq!(machine.next_t_cycle(), TCycle::new(2));
    assert_eq!(machine.joypad().pressed_mask(), 0x10);
    assert!(machine.tracer().snapshot().buffered_event_count > 0);

    machine
        .load_cartridge(second_rom)
        .expect("reloading a supported NoMBC image should succeed");

    assert_eq!(machine.next_t_cycle(), TCycle::ZERO);
    assert_eq!(machine.cpu().startup_state().pc, 0x0100);
    assert_eq!(machine.cpu().startup_state().f, 0x80);
    assert_eq!(machine.joypad().pressed_mask(), 0x00);
    assert_eq!(
        machine.external_port().attachment_kind(),
        ExternalPortAttachmentKind::Loopback
    );
    assert_eq!(machine.serial().peer(), SerialPeer::Loopback);
    assert_eq!(machine.tracer().next_sequence(), 0);
    assert_eq!(machine.tracer().snapshot().buffered_event_count, 0);
    assert_eq!(machine.debug_controls().breakpoints().len(), 1);

    let context = machine.step_t_cycle();

    assert_eq!(
        context.external_events(),
        &[ExternalEvent::HostInputChanged]
    );
    assert_eq!(machine.joypad().pressed_mask(), 0x10);
}

#[test]
fn external_port_attachment_selection_updates_the_serial_peer_boundary() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::SkipBoot),
    );

    machine.set_external_port_attachment(ExternalPortAttachmentKind::Loopback);

    assert_eq!(
        machine.external_port().attachment_kind(),
        ExternalPortAttachmentKind::Loopback
    );
    assert_eq!(machine.serial().peer(), SerialPeer::Loopback);
}

#[test]
fn sgb_profiles_gate_physical_external_port_attachments() {
    let mut sgb = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy)
            .with_sgb_profile(SgbHostProfile::SgbPal)
            .with_startup_mode(StartupMode::SkipBoot),
    );
    let mut sgb2 = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy)
            .with_host_platform(HostPlatform::Sgb2)
            .with_startup_mode(StartupMode::SkipBoot),
    );

    assert!(!sgb.supports_external_port_attachment(ExternalPortAttachmentKind::GameLinkDmg04));
    assert!(sgb2.supports_external_port_attachment(ExternalPortAttachmentKind::GameLinkDmg04));

    sgb.set_external_port_attachment(ExternalPortAttachmentKind::GameLinkDmg04);
    sgb2.set_external_port_attachment(ExternalPortAttachmentKind::GameLinkDmg04);

    assert_eq!(
        sgb.external_port().attachment_kind(),
        ExternalPortAttachmentKind::None
    );
    assert_eq!(
        sgb.serial().peer(),
        SerialPeer::Disconnected,
        "original SGB has no physical serial/link connector"
    );
    assert_eq!(
        sgb2.external_port().attachment_kind(),
        ExternalPortAttachmentKind::GameLinkDmg04
    );
}

#[test]
fn machine_exposes_external_port_reset_policy_configuration() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::SkipBoot),
    );

    machine.set_external_port_reset_policy(ExternalPortResetPolicy::PreserveAttachmentKind);

    assert_eq!(
        machine.external_port().reset_policy(),
        ExternalPortResetPolicy::PreserveAttachmentKind
    );
}

#[test]
fn load_cartridge_restarts_real_boot_from_power_on_state() {
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::RealBoot),
    );

    machine
        .load_cartridge(build_test_rom(&[0x00]))
        .expect("supported NoMBC image should load");

    for _ in 0..16 {
        machine.step_t_cycle();
    }
    machine.write_bus(0xFF50, 0x01);

    assert_ne!(machine.next_t_cycle(), TCycle::ZERO);
    assert_ne!(machine.cpu().registers().pc, 0x0000);
    assert!(!machine.boot().is_boot_rom_mapped());

    machine
        .load_cartridge(build_test_rom(&[0x00]))
        .expect("reloading a supported NoMBC image should succeed");

    assert_eq!(machine.next_t_cycle(), TCycle::ZERO);
    assert_eq!(machine.cpu().startup_state().pc, 0x0000);
    assert_eq!(machine.cpu().registers().pc, 0x0000);
    assert!(machine.boot().is_boot_rom_mapped());
}

#[test]
fn load_cartridge_preserves_sgb_real_boot_asset_profile() {
    let assets = BootRomAssets::none()
        .with_bytes(HardwareRevision::DmgCpuC, vec![0xD0; 0x100])
        .expect("dmg boot ROM image should validate")
        .with_asset_bytes(BootRomAssetKind::Sgb, vec![0x51; 0x100])
        .expect("sgb boot ROM image should validate");
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy)
            .with_sgb_profile(SgbHostProfile::SgbPal)
            .with_startup_mode(StartupMode::RealBoot)
            .with_boot_rom_assets(assets),
    );

    machine
        .load_cartridge(build_sgb_test_rom(&[0x00]))
        .expect("supported SGB NoMBC image should load");
    assert_eq!(machine.boot().sgb_profile(), Some(SgbHostProfile::SgbPal));
    assert_eq!(machine.boot().boot_rom_asset(), BootRomAssetKind::Sgb);
    assert_eq!(machine.read_bus(0x0000), 0x51);

    machine.write_bus(0xFF50, 0x01);
    assert!(!machine.boot().is_boot_rom_mapped());

    machine
        .load_cartridge(build_sgb_test_rom(&[0x00]))
        .expect("reloading a supported SGB NoMBC image should succeed");

    assert_eq!(machine.next_t_cycle(), TCycle::ZERO);
    assert_eq!(machine.boot().sgb_profile(), Some(SgbHostProfile::SgbPal));
    assert_eq!(machine.boot().boot_rom_asset(), BootRomAssetKind::Sgb);
    assert!(machine.boot().is_boot_rom_mapped());
    assert_eq!(machine.read_bus(0x0000), 0x51);
}

#[test]
fn sgb_real_boot_handoff_does_not_let_boot_packets_absorb_cartridge_commands() {
    fn sgb_command_packet(command_id: u8, packet_count: u8) -> [u8; 16] {
        let mut bytes = [0; 16];
        bytes[0] = (command_id << 3) | (packet_count & 0x07);
        bytes
    }

    fn write_sgb_packet(machine: &mut Machine, bytes: [u8; 16]) {
        machine.write_bus(0xFF00, 0x00);
        machine.write_bus(0xFF00, 0x30);
        for byte in bytes {
            for bit_index in 0..8 {
                machine.write_bus(
                    0xFF00,
                    if byte & (1 << bit_index) == 0 {
                        0x20
                    } else {
                        0x10
                    },
                );
                machine.write_bus(0xFF00, 0x30);
            }
        }
        machine.write_bus(0xFF00, 0x20);
        machine.write_bus(0xFF00, 0x30);
    }

    let assets = BootRomAssets::none()
        .with_asset_bytes(BootRomAssetKind::Sgb, vec![0x51; 0x100])
        .expect("sgb boot ROM image should validate");
    let mut machine = Machine::new(
        MachineConfig::new(ConsoleModel::GameBoy)
            .with_sgb_profile(SgbHostProfile::SgbNtsc)
            .with_startup_mode(StartupMode::RealBoot)
            .with_boot_rom_assets(assets),
    );

    machine
        .load_cartridge(build_sgb_test_rom(&[0x00]))
        .expect("supported SGB NoMBC image should load");
    write_sgb_packet(&mut machine, sgb_command_packet(0x1F, 3));
    assert_eq!(
        machine.snapshot().sgb_host.command.active_command_id,
        Some(0x1F)
    );

    machine.write_bus(0xFF50, 0x01);

    let snapshot = machine.snapshot().sgb_host;
    assert!(!machine.boot().is_boot_rom_mapped());
    assert_eq!(snapshot.command.active_command_id, None);
    assert_eq!(snapshot.command.expected_packet_count, 0);
    assert_eq!(snapshot.command.received_packet_count, 0);

    let mut mlt_req = sgb_command_packet(0x11, 1);
    mlt_req[1] = 0x01;
    write_sgb_packet(&mut machine, mlt_req);

    let snapshot = machine.snapshot().sgb_host;
    assert_eq!(snapshot.command.last_command_id, Some(0x11));
    assert_eq!(snapshot.multiplayer.mlt_req_count, 1);
    assert_eq!(snapshot.multiplayer.player_count, 2);
}

#[test]
fn sgb_real_boot_handoff_reads_follow_the_live_raster() {
    // Firmware is not committed, so this synthetic image reproduces only the SGB handoff phase: enable the LCD, wait for line 153, and unmap through `FF50` near the dot range measured with the verified `sgb_boot.bin`.
    let mut boot_rom = vec![0x00; 0x100];
    boot_rom[..0x12].copy_from_slice(&[
        0x3E, 0x91, // ld a, $91
        0xE0, 0x40, // ldh [$FF40], a
        0xF0, 0x44, // ldh a, [$FF44]
        0xFE, 0x98, // cp 152
        0x20, 0xFA, // jr nz, -6
        0x06, 0x21, // ld b, 33
        0x05, // dec b
        0x20, 0xFD, // jr nz, -3
        0xC3, 0xFC, 0x00, // jp $00FC
    ]);
    boot_rom[0xFC..].copy_from_slice(&[
        0x3E, 0x01, // ld a, 1
        0xE0, 0x50, // ldh [$FF50], a
    ]);

    for ((profile, asset), nops) in [
        (SgbHostProfile::SgbNtsc, BootRomAssetKind::Sgb),
        (SgbHostProfile::Sgb2Ntsc, BootRomAssetKind::Sgb2),
    ]
    .into_iter()
    .flat_map(|profile| (0..3).map(move |nops| (profile, nops)))
    {
        // The publication table only affects CPU bus reads, so the cartridge polls `LY` itself: xor a, then an unrolled run of ldh a, [$FF44]. Each poll takes three M-cycles, so three phases cover every M-cycle.
        let mut rom = build_sgb_test_rom(&[0xC3, 0x50, 0x01]); // jp $0150
        rom[0x0150] = 0xAF;
        rom[0x0151..][..nops].fill(0x00);
        for poll in rom[0x0151 + nops..].as_chunks_mut::<2>().0[..160].iter_mut() {
            *poll = [0xF0, 0x44];
        }

        let assets = BootRomAssets::none()
            .with_asset_bytes(asset, boot_rom.clone())
            .expect("synthetic SGB boot ROM image should validate");
        let mut machine = Machine::new_summary(
            MachineConfig::new(ConsoleModel::GameBoy)
                .with_sgb_profile(profile)
                .with_startup_mode(StartupMode::RealBoot)
                .with_boot_rom_assets(assets),
        );
        machine
            .load_cartridge(rom)
            .expect("supported SGB NoMBC image should load");

        for _ in 0..200_000 {
            if !machine.boot().is_boot_rom_mapped() {
                break;
            }
            machine.step_t_cycle();
        }
        assert!(!machine.boot().is_boot_rom_mapped());
        let handoff = machine.ppu().snapshot();
        assert_eq!(handoff.ly, 153, "{profile:?}");
        assert!(
            (132..=160).contains(&handoff.line_dot),
            "{profile:?} handoff dot {}",
            handoff.line_dot
        );

        // Skip the jump and xor a, then stop inside the unrolled polls, before the raster reaches line 4.
        for _ in 0..24 {
            machine.step_t_cycle();
        }
        let mut published = Vec::new();
        for _ in 0..456 * 4 {
            machine.step_t_cycle();
            let ly = machine.cpu().snapshot().registers.a;
            if published.last() != Some(&ly) {
                published.push(ly);
            }
        }
        assert_eq!(published, [0, 1, 2, 3], "{profile:?} phase {nops}");
    }
}

/// Returns the T-cycle of the first three Mode `0` STAT dispatches at line `72`, one per frame.
fn mode0_stat_dispatch_t_cycles(
    model: ConsoleModel,
    scx: u8,
    restart_lcd: bool,
    halt: bool,
) -> Vec<u64> {
    let mut program = vec![0xF3]; // di
    if restart_lcd {
        program.extend_from_slice(&[
            0xF0, 0x44, // ldh a, [$FF44]
            0xFE, 0x91, // cp 145
            0x20, 0xFA, // jr nz, -6
            0xAF, // xor a
            0xE0, 0x40, // ldh [$FF40], a
            0x3E, 0x91, // ld a, $91
            0xE0, 0x40, // ldh [$FF40], a
        ]);
    }
    program.extend_from_slice(&[
        0x3E, scx, // ld a, scx
        0xE0, 0x43, // ldh [$FF43], a
        0x3E, 0x08, // ld a, STAT Mode 0 source
        0xE0, 0x41, // ldh [$FF41], a
        0x3E, 0x02, // ld a, LCD STAT
        0xE0, 0xFF, // ldh [$FFFF], a
    ]);
    let frame_loop = 0x0150 + u16::try_from(program.len()).expect("program should fit");
    program.extend_from_slice(&[
        0xF0, 0x44, // ldh a, [$FF44]
        0xFE, 72, // cp 72
        0x20, 0xFA, // jr nz, -6
        0xAF, // xor a
        0xE0, 0x0F, // ldh [$FF0F], a
        0xFB, // ei
    ]);
    program.extend(std::iter::repeat_n(if halt { 0x76 } else { 0x00 }, 100));

    let mut rom = build_test_rom(&[0xC3, 0x50, 0x01]); // jp $0150
    rom[0x0150..][..program.len()].copy_from_slice(&program);
    let [low, high] = frame_loop.to_le_bytes();
    // pop hl, then wait for line 73 before the next frame
    rom[0x0048..0x0052].copy_from_slice(&[0xE1, 0xF0, 0x44, 0xFE, 73, 0x20, 0xFA, 0xC3, low, high]);

    let mut machine =
        Machine::new_summary(MachineConfig::new(model).with_startup_mode(StartupMode::SkipBoot));
    machine
        .load_cartridge(rom)
        .expect("synthetic Mode 0 STAT ROM should load");

    let mut dispatches = Vec::new();
    let mut previous_pc = 0;
    for t_cycle in 0..70_224 * 6 {
        machine.step_t_cycle();
        let pc = machine.cpu().snapshot().registers.pc;
        if pc == 0x0048 && previous_pc != pc {
            dispatches.push(t_cycle);
            if dispatches.len() == 3 {
                break;
            }
        }
        previous_pc = pc;
    }
    assert_eq!(dispatches.len(), 3, "SCX {scx}");
    dispatches
}

#[test]
fn dmg_mode0_stat_dispatch_keeps_the_m_cycle_grid_on_every_frame() {
    // M-cycle delay per SCX low bits, as SameBoy 1.0.2 reports it. Mooneye and Wilbertpol `hblank_ly_scx_timing` pin the same groups.
    const INSTRUCTION_BOUNDARY: [u64; 8] = [0, 0, 0, 1, 1, 1, 1, 2];
    const HALT_WAKE: [u64; 8] = [0, 1, 1, 1, 1, 2, 2, 2];

    for restart_lcd in [false, true] {
        for (halt, expected) in [(false, INSTRUCTION_BOUNDARY), (true, HALT_WAKE)] {
            let base = mode0_stat_dispatch_t_cycles(ConsoleModel::GameBoy, 0, restart_lcd, halt);
            for (scx, delay_m_cycles) in (0..).zip(expected) {
                let first = base[0] + delay_m_cycles * 4;
                assert_eq!(
                    mode0_stat_dispatch_t_cycles(ConsoleModel::GameBoy, scx, restart_lcd, halt),
                    [first, first + 70_224, first + 70_224 * 2],
                    "SCX {scx} restart {restart_lcd} halt {halt}"
                );
            }
        }
    }
}

#[test]
fn cgb_mode0_stat_dispatch_keeps_the_m_cycle_grid_on_every_frame() {
    // Wilbertpol `hblank_ly_scx_timing-C` and `hblank_ly_scx_timing_nops` pin these M-cycle groups for both kinds of dispatch.
    const DELAY: [u64; 8] = [0, 0, 0, 1, 1, 1, 1, 2];

    for restart_lcd in [false, true] {
        for halt in [false, true] {
            let dispatches = |scx| {
                mode0_stat_dispatch_t_cycles(ConsoleModel::GameBoyColor, scx, restart_lcd, halt)
            };
            let base = dispatches(0);
            for (scx, delay_m_cycles) in (0..).zip(DELAY) {
                let first = base[0] + delay_m_cycles * 4;
                assert_eq!(
                    dispatches(scx),
                    [first, first + 70_224, first + 70_224 * 2],
                    "SCX {scx} restart {restart_lcd} halt {halt}"
                );
            }
        }
    }
}

#[test]
fn sgb_skip_boot_divider_phase_matches_real_boot_handoff_for_varied_headers() {
    // Expected counters were measured at the `FF50` unmap edge by running these same images through `RealBoot` with the verified `sgb_boot.bin`; firmware is not committed, so the results are pinned here.
    type HeaderByte = fn(u16) -> u8;
    let cases: [(HeaderByte, u8, u8, u16); 7] = [
        (|_| 0x00, 0x00, 0xFF, 0xD84C),
        (|_| 0x17, 0x17, 0xE8, 0xD85C),
        (|_| 0x80, 0x80, 0x7F, 0xD84C),
        (|_| 0xFF, 0xFF, 0x00, 0xD848),
        (|a| a.wrapping_mul(37).wrapping_add(4) as u8, 4, 124, 0xD858),
        (|a| a.wrapping_mul(91).wrapping_add(5) as u8, 5, 155, 0xD84C),
        (
            |a| a.wrapping_mul(151).wrapping_add(6) as u8,
            6,
            186,
            0xD850,
        ),
    ];

    for profile in [SgbHostProfile::SgbNtsc, SgbHostProfile::Sgb2Ntsc] {
        for (index, (header_byte, checksum_high, checksum_low, expected)) in
            cases.into_iter().enumerate()
        {
            let mut rom = build_sgb_test_rom(&[0x00]);
            for address in 0x0104..0x0144_u16 {
                rom[usize::from(address)] = header_byte(address);
            }
            rom[0x014E] = checksum_high;
            rom[0x014F] = checksum_low;

            let mut machine = Machine::new(
                MachineConfig::new(ConsoleModel::GameBoy)
                    .with_sgb_profile(profile)
                    .with_startup_mode(StartupMode::SkipBoot),
            );
            machine
                .load_cartridge(rom)
                .expect("supported SGB NoMBC image should load");

            assert_eq!(
                machine.timer().snapshot().system_counter,
                expected,
                "{profile:?} header case {index}"
            );
        }
    }
}

#[test]
fn sgb_skip_boot_enters_line_153_with_the_real_boot_raster_phase() {
    // `RealBoot` with the verified `sgb_boot.bin` reaches the `FF50` unmap edge on line 153, at the dot 72 past the low byte of its divider counter, for every header measured.
    for profile in [SgbHostProfile::SgbNtsc, SgbHostProfile::Sgb2Ntsc] {
        for checksum in [[0x00, 0x00], [0x34, 0x12], [0x96, 0xA7], [0xFF, 0xFF]] {
            let mut rom = build_sgb_test_rom(&[0x18, 0xFE]);
            rom[0x014E..=0x014F].copy_from_slice(&checksum);

            let mut machine = Machine::new(
                MachineConfig::new(ConsoleModel::GameBoy)
                    .with_sgb_profile(profile)
                    .with_startup_mode(StartupMode::SkipBoot),
            );
            machine
                .load_cartridge(rom)
                .expect("supported SGB NoMBC image should load");

            let counter = machine.timer().snapshot().system_counter;
            let ppu = machine.ppu().snapshot();
            assert_eq!(ppu.ly, 153, "{profile:?} checksum {checksum:02X?}");
            assert_eq!(ppu.line_dot, (counter & 0x00FF) + 72);
            assert_eq!(ppu.mode, PpuAccessMode::VBlank);
            assert_eq!(machine.read_bus(0xFF44), 0x00);
            assert_eq!(machine.read_bus(0xFF41), 0x85);
            assert_eq!(machine.read_bus(0xFF0F), 0xE1);

            // The rest of line 153 still elapses before the first visible scanline starts.
            for _ in 0..456 - ppu.line_dot {
                machine.step_t_cycle();
            }
            let ppu = machine.ppu().snapshot();
            assert_eq!((ppu.ly, ppu.line_dot), (0, 0));
        }
    }
}

#[test]
fn dmg_and_mgb_skip_boot_enter_line_153_at_the_real_boot_raster_position() {
    // `RealBoot` with the verified `dmg_boot.bin` and `mgb_boot.bin` reaches the `FF50` unmap edge at this position with the same divider counter.
    for (console_model, revision) in [
        (ConsoleModel::GameBoy, HardwareRevision::DmgCpuA),
        (ConsoleModel::GameBoy, HardwareRevision::DmgCpuB),
        (ConsoleModel::GameBoy, HardwareRevision::DmgCpuC),
        (ConsoleModel::GameBoyPocket, HardwareRevision::CpuMgb),
    ] {
        let mut machine = Machine::new(
            MachineConfig::new(console_model)
                .with_revision(revision)
                .with_startup_mode(StartupMode::SkipBoot),
        );
        machine
            .load_cartridge(build_test_rom(&[0x18, 0xFE]))
            .expect("NoMBC test ROM should load");

        let ppu = machine.ppu().snapshot();
        assert_eq!((ppu.ly, ppu.line_dot), (153, 396), "{revision:?}");
        assert_eq!(ppu.mode, PpuAccessMode::VBlank);
        assert_eq!(machine.timer().snapshot().system_counter, 0xABC8);
        assert_eq!(machine.read_bus(0xFF44), 0x00);
        assert_eq!(machine.read_bus(0xFF41), 0x85);
        assert_eq!(machine.read_bus(0xFF0F), 0xE1);

        step_t_cycles(&mut machine, 60);
        let ppu = machine.ppu().snapshot();
        assert_eq!((ppu.ly, ppu.line_dot), (0, 0));
    }
}

#[test]
fn cgb_family_skip_boot_enters_vblank_at_the_real_boot_raster_position() {
    // Measured at the `FF50` unmap edge of the verified `cgb0_boot.bin`, `cgb_boot.bin`, `cgbE_boot.bin`, and `cgb_agb*_boot.bin` images.
    for (console_model, revision, extra_dots) in [
        (ConsoleModel::GameBoyColor, HardwareRevision::CpuCgb0, 0),
        (ConsoleModel::GameBoyColor, HardwareRevision::CpuCgbC, 0),
        (ConsoleModel::GameBoyColor, HardwareRevision::CpuCgbE, 0),
        (ConsoleModel::GameBoyAdvance, HardwareRevision::CpuAgb0, 4),
        (ConsoleModel::GameBoyAdvance, HardwareRevision::CpuAgbA, 4),
    ] {
        for (rom, line, dot) in [
            (build_cgb_native_test_rom(&[0x18, 0xFE]), 144, 164),
            (
                build_cgb_native_binary_zero_new_licensee_test_rom(&[0x18, 0xFE]),
                144,
                164,
            ),
            (build_dmg_compatible_test_rom(&[0x18, 0xFE]), 148, 352),
        ] {
            let mut machine = Machine::new(
                MachineConfig::new(console_model)
                    .with_revision(revision)
                    .with_startup_mode(StartupMode::SkipBoot),
            );
            machine.load_cartridge(rom).expect("test ROM should load");

            let ppu = machine.ppu().snapshot();
            assert_eq!(
                (ppu.ly, ppu.line_dot),
                (line, dot + extra_dots),
                "{revision:?}"
            );
            assert_eq!(ppu.mode, PpuAccessMode::VBlank);
            assert_eq!(machine.read_bus(0xFF44), line);
            assert_eq!(machine.read_bus(0xFF41), 0x81);
            assert_eq!(machine.read_bus(0xFF0F), 0xE1);
        }
    }
}

#[test]
fn cgb_family_direct_boot_matches_the_real_boot_handoff_for_varied_headers() {
    // Divider and raster measured at the `FF50` unmap edge by running these same headers through `RealBoot` with the verified boot ROM of each revision; firmware is not committed, so the results are pinned here. Columns: revision, CGB flag, old licensee, new licensee, first and fourth title bytes, system counter, raster line and dot.
    type HeaderCase = (HardwareRevision, u8, u8, [u8; 2], [u8; 2], u16, (u8, u16));
    #[rustfmt::skip]
    let cases: [HeaderCase; 29] = [
        (HardwareRevision::CpuCgbE, 0x00, 0x01, [0x00, 0x00], [0xBF, 0x41], 0x28D0, (148, 352)),
        (HardwareRevision::CpuCgbE, 0x00, 0x01, [0x00, 0x00], [0xD5, 0x41], 0x2D90, (148, 32)),
        (HardwareRevision::CpuCgbE, 0x00, 0x01, [0x00, 0x00], [0x17, 0x41], 0x3568, (151, 192)),
        (HardwareRevision::CpuCgbE, 0x00, 0x01, [0x00, 0x00], [0x02, 0x41], 0x34B0, (151, 8)),
        (HardwareRevision::CpuCgbE, 0x00, 0x01, [0x00, 0x00], [0x01, 0x45], 0x3338, (147, 232)),
        (HardwareRevision::CpuCgbE, 0x00, 0x01, [0x00, 0x00], [0xF4, 0x52], 0x3BDC, (148, 96)),
        (HardwareRevision::CpuCgbE, 0x00, 0x01, [0x00, 0x00], [0xCC, 0x7A], 0x3608, (148, 352)),
        (HardwareRevision::CpuCgbE, 0x00, 0x01, [0x00, 0x00], [0x81, 0x52], 0x3728, (147, 328)),
        (HardwareRevision::CpuCgbE, 0x00, 0x01, [0x00, 0x00], [0xC7, 0x2D], 0x3EC0, (148, 352)),
        (HardwareRevision::CpuCgbE, 0x00, 0x01, [0x00, 0x00], [0xC1, 0x41], 0x3780, (148, 352)),
        (HardwareRevision::CpuCgbE, 0x00, 0x33, [0x30, 0x31], [0x02, 0x41], 0x34D0, (151, 8)),
        (HardwareRevision::CpuCgbE, 0x80, 0x33, [0x30, 0x31], [0x47, 0x2D], 0x3704, (144, 164)),
        (HardwareRevision::CpuCgbE, 0xC0, 0x01, [0x00, 0x00], [0x57, 0x41], 0x28D4, (144, 164)),
        (HardwareRevision::CpuCgb0, 0x00, 0x00, [0x00, 0x00], [0x00, 0x00], 0x2884, (148, 352)),
        (HardwareRevision::CpuCgb0, 0x00, 0x01, [0x00, 0x00], [0x17, 0x41], 0x3774, (151, 192)),
        (HardwareRevision::CpuCgb0, 0x80, 0x33, [0x30, 0x39], [0x80, 0x00], 0x20C8, (144, 164)),
        (HardwareRevision::CpuCgb0, 0x80, 0x01, [0x00, 0x00], [0x81, 0x45], 0x2FA8, (144, 164)),
        (HardwareRevision::CpuCgbC, 0x00, 0x00, [0x00, 0x00], [0x00, 0x00], 0x2678, (148, 352)),
        (HardwareRevision::CpuCgbC, 0x00, 0x01, [0x00, 0x00], [0x17, 0x41], 0x3568, (151, 192)),
        (HardwareRevision::CpuCgbC, 0x80, 0x33, [0x30, 0x39], [0x80, 0x00], 0x1EBC, (144, 164)),
        (HardwareRevision::CpuCgbC, 0x80, 0x01, [0x00, 0x00], [0x81, 0x45], 0x2D9C, (144, 164)),
        (HardwareRevision::CpuAgb0, 0x00, 0x00, [0x00, 0x00], [0x00, 0x00], 0x267C, (148, 356)),
        (HardwareRevision::CpuAgb0, 0x00, 0x01, [0x00, 0x00], [0x17, 0x41], 0x356C, (151, 196)),
        (HardwareRevision::CpuAgb0, 0x80, 0x33, [0x30, 0x39], [0x80, 0x00], 0x1EC0, (144, 168)),
        (HardwareRevision::CpuAgb0, 0x80, 0x01, [0x00, 0x00], [0x81, 0x45], 0x2DA0, (144, 168)),
        (HardwareRevision::CpuAgbA, 0x00, 0x00, [0x00, 0x00], [0x00, 0x00], 0x267C, (148, 356)),
        (HardwareRevision::CpuAgbA, 0x00, 0x01, [0x00, 0x00], [0x17, 0x41], 0x356C, (151, 196)),
        (HardwareRevision::CpuAgbA, 0x80, 0x33, [0x30, 0x39], [0x80, 0x00], 0x1EC0, (144, 168)),
        (HardwareRevision::CpuAgbA, 0x80, 0x01, [0x00, 0x00], [0x81, 0x45], 0x2DA0, (144, 168)),
    ];

    for (index, (revision, cgb_flag, old_licensee, new_licensee, title, counter, raster)) in
        cases.into_iter().enumerate()
    {
        let console_model = match revision {
            HardwareRevision::CpuAgb0 | HardwareRevision::CpuAgbA => ConsoleModel::GameBoyAdvance,
            _ => ConsoleModel::GameBoyColor,
        };
        let mut rom = build_dmg_compatible_test_rom(&[0x18, 0xFE]);
        rom[0x0134..0x0144].fill(0x00);
        rom[0x0134] = title[0];
        rom[0x0137] = title[1];
        rom[0x0143] = cgb_flag;
        rom[0x0144..0x0146].copy_from_slice(&new_licensee);
        rom[0x014B] = old_licensee;

        let mut machine = Machine::new(
            MachineConfig::new(console_model)
                .with_revision(revision)
                .with_startup_mode(StartupMode::SkipBoot),
        );
        machine.load_cartridge(rom).expect("test ROM should load");

        let ppu = machine.ppu().snapshot();
        let case = format!("header case {index}");
        assert_eq!(
            (
                machine.timer().snapshot().system_counter,
                (ppu.ly, ppu.line_dot)
            ),
            (counter, raster),
            "{case}"
        );
        assert_eq!(machine.read_bus(0xFF44), raster.0, "{case}");
        assert_eq!(machine.read_bus(0xFF41), 0x81, "{case}");
    }
}

#[test]
fn dmg_skip_boot_enters_at_the_boot_rom_handoff_position() {
    for (revision, raster) in [
        (HardwareRevision::DmgCpuC, (153, 396)),
        (HardwareRevision::DmgCpu0, (145, 92)),
    ] {
        let mut machine = Machine::new(
            MachineConfig::new(ConsoleModel::GameBoy)
                .with_revision(revision)
                .with_startup_mode(StartupMode::SkipBoot),
        );
        machine
            .load_cartridge(build_dmg_compatible_test_rom(&[0x00]))
            .expect("DMG test ROM should load");

        let ppu = machine.ppu().snapshot();
        assert_eq!((ppu.ly, ppu.line_dot), raster, "{revision:?}");
    }
}

#[test]
fn dmg_palette_writes_commit_one_t_cycle_later_only_up_to_cgb_c_at_normal_speed() {
    use super::step::ppu_mmio_commit_delay_t_cycles;
    use crate::model::HardwareRevision;

    let delay = |address, revision, speed| {
        ppu_mmio_commit_delay_t_cycles(address, revision, ConsoleModel::GameBoyColor, speed)
    };
    for address in 0xFF47..=0xFF49 {
        for (revision, expected) in [
            (HardwareRevision::CpuCgb0, 1),
            (HardwareRevision::CpuCgbC, 1),
            (HardwareRevision::CpuCgbD, 0),
            (HardwareRevision::CpuCgbE, 0),
        ] {
            assert_eq!(delay(address, revision, CgbSpeedMode::Normal), expected);
            assert_eq!(delay(address, revision, CgbSpeedMode::Double), 0);
        }
        assert_eq!(
            ppu_mmio_commit_delay_t_cycles(
                address,
                HardwareRevision::DmgCpuC,
                ConsoleModel::GameBoy,
                CgbSpeedMode::Normal,
            ),
            0
        );
    }
    assert_eq!(
        delay(0xFF45, HardwareRevision::CpuCgbE, CgbSpeedMode::Normal),
        1
    );
    assert_eq!(
        delay(0xFF40, HardwareRevision::CpuCgbC, CgbSpeedMode::Normal),
        0
    );
}
