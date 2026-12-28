use super::*;
use crate::debugger::TraceSummaryBuffer;
use crate::model::{ConsoleModel, MachineConfig, StartupMode};
use crate::rewind::DMG_T_CYCLES_PER_FRAME;
use crate::speed::CgbSpeedMode;

const LCDC: u16 = 0xFF40;

fn machine(model: ConsoleModel, program: &[u8]) -> Machine<TraceSummaryBuffer> {
    let mut rom = vec![0; 32 * 1024];
    rom[0x0100..0x0100 + program.len()].copy_from_slice(program);
    if model.is_cgb_family() {
        rom[0x0143] = 0x80;
    }
    let mut machine =
        Machine::new_summary(MachineConfig::new(model).with_startup_mode(StartupMode::SkipBoot));
    machine.load_cartridge(rom).expect("test ROM should load");
    machine
}

/// Steps one frame and returns how it ended, how long it took and how often the hook ran.
fn frame(machine: &mut Machine<TraceSummaryBuffer>) -> (FrameEnd, u64, u64) {
    let start = machine.next_t_cycle().get();
    let mut calls = 0;
    let end = machine.step_frame(|_, t_cycle| {
        assert_eq!(t_cycle, start + calls);
        calls += 1;
    });
    (end, machine.next_t_cycle().get() - start, calls)
}

#[test]
fn a_frame_ends_on_the_first_dot_of_line_0() {
    // JR to itself.
    let mut machine = machine(ConsoleModel::GameBoy, &[0x18, 0xFE]);
    frame(&mut machine);
    for _ in 0..3 {
        assert_eq!(
            frame(&mut machine),
            (
                FrameEnd::Boundary,
                DMG_T_CYCLES_PER_FRAME,
                DMG_T_CYCLES_PER_FRAME
            )
        );
        assert_eq!((machine.ppu().ly(), machine.ppu().line_dot()), (0, 0));
    }
}

#[test]
fn a_double_speed_frame_takes_twice_the_t_cycles() {
    // LD A,1; LDH (KEY1),A; STOP; JR to itself.
    let mut machine = machine(
        ConsoleModel::GameBoyColor,
        &[0x3E, 0x01, 0xE0, 0x4D, 0x10, 0x00, 0x18, 0xFE],
    );
    for _ in 0..4 {
        frame(&mut machine);
    }
    assert_eq!(machine.speed().current_speed(), CgbSpeedMode::Double);
    let (end, t_cycles, _) = frame(&mut machine);
    assert_eq!(
        (end, t_cycles),
        (FrameEnd::Boundary, 2 * DMG_T_CYCLES_PER_FRAME)
    );
}

#[test]
fn frames_keep_ending_while_the_lcd_is_off() {
    let mut machine = machine(ConsoleModel::GameBoy, &[0x18, 0xFE]);
    frame(&mut machine);
    machine.write_bus(LCDC, 0x00);
    for _ in 0..3 {
        let (end, t_cycles, _) = frame(&mut machine);
        assert_eq!(
            (end, t_cycles),
            (FrameEnd::WithoutPicture, DMG_T_CYCLES_PER_FRAME)
        );
    }

    machine.write_bus(LCDC, 0x91);
    let (end, t_cycles, _) = frame(&mut machine);
    assert_eq!(end, FrameEnd::Boundary);
    assert!(t_cycles < 2 * DMG_T_CYCLES_PER_FRAME, "{t_cycles}");
}

#[test]
fn stop_ends_its_frame_at_once_and_the_next_ones_after_a_whole_frame() {
    // STOP with no button held.
    let mut machine = machine(ConsoleModel::GameBoy, &[0x10, 0x00, 0x18, 0xFE]);
    let (end, t_cycles, _) = std::iter::repeat_with(|| frame(&mut machine))
        .take(2)
        .find(|(end, ..)| *end != FrameEnd::Boundary)
        .expect("STOP should end a frame");
    assert_eq!(end, FrameEnd::StopForcedBlank);
    assert!(t_cycles < DMG_T_CYCLES_PER_FRAME, "{t_cycles}");

    let (end, t_cycles, _) = frame(&mut machine);
    assert_eq!(
        (end, t_cycles),
        (FrameEnd::WithoutPicture, DMG_T_CYCLES_PER_FRAME)
    );
}

#[test]
fn a_restored_older_state_ends_an_lcd_off_frame() {
    let mut machine = machine(ConsoleModel::GameBoy, &[0x18, 0xFE]);
    machine.write_bus(LCDC, 0x00);
    let now = machine.next_t_cycle().get();
    assert!(!lcd_off_for_a_whole_frame(&machine, now));
    assert!(lcd_off_for_a_whole_frame(&machine, now + 1));
}
