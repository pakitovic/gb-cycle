use super::super::*;

const M0: u8 = STAT_MODE0_INTERRUPT_ENABLE_BIT;
const M1: u8 = STAT_MODE1_INTERRUPT_ENABLE_BIT;
const M2: u8 = STAT_MODE2_INTERRUPT_ENABLE_BIT;
const LYC: u8 = STAT_LYC_INTERRUPT_ENABLE_BIT;

fn rig_before(model: ConsoleModel, stat: u8, ly: u8, lyc: u8, line_dot: u16) -> PpuTestRig {
    let mut ppu = PpuTestRig::with_model(model);
    ppu.apply_startup_state(PpuStartupState {
        lcdc: 0x91,
        stat,
        scy: 0x00,
        scx: 0x00,
        ly,
        lyc,
        bgp: 0xFC,
        wy: 0x00,
        wx: 0x00,
        obj_palette_read_policy: DmgObjPaletteReadPolicy::ReadAsFfUntilWritten,
    });
    ppu.lcd_restart_phase = PpuLcdRestartPhase::Inactive;
    ppu.blank_frame_active = false;
    ppu.line_dot = line_dot;
    ppu.update_lyc_compare_latch();
    ppu.stat_state.irq_line = ppu.ordinary_stat_irq_line();
    ppu
}

fn requests_stat(ppu: &mut PpuTestRig) -> bool {
    drain_ppu_interrupts(ppu).contains(&InterruptSource::LcdStat)
}

/// Writes `register` right after the PPU reaches `line_dot`, and tells if a STAT request follows within two M-cycles.
fn write_requests_stat(ppu: &mut PpuTestRig, line_dot: u16, (register, value): (u16, u8)) -> bool {
    while ppu.line_dot != line_dot {
        ppu.tick();
        assert!(ppu.line_dot == line_dot || !requests_stat(ppu));
    }
    ppu.write_register_with_source(register, value, PpuRegisterWriteSource::CpuMmioCommit);
    ppu.tick_n(8);
    requests_stat(ppu)
}

#[test]
fn a_line_start_separates_two_sources_that_do_not_overlap() {
    for model in [ConsoleModel::GameBoy, ConsoleModel::GameBoyColor] {
        for (stat, ly, lyc, expected) in [
            // `LYC` ends before Mode 1 starts, but Mode 0 and Mode 2 reach it.
            (LYC | M1, 143, 143, true),
            (LYC | M1 | M0, 143, 143, false),
            (LYC | M1 | M2, 143, 143, false),
            (M0 | M1, 143, 0, false),
            // Mode 0 ends before `LYC` starts.
            (LYC | M0, 10, 11, true),
        ] {
            let mut ppu = rig_before(model, stat, ly, lyc, DOTS_PER_SCANLINE - 1);
            assert!(ppu.stat_state.irq_line, "{model:?} {stat:#04x}");
            ppu.tick_n(3);
            assert_eq!(requests_stat(&mut ppu), expected, "{model:?} {stat:#04x}");
        }
    }
}

#[test]
fn stat_write_hands_the_line_over_as_the_model_orders_the_sources() {
    // Old `STAT`, new `STAT`, `LY`, `LYC`, dot of the write, request on DMG, request on CGB.
    for (old_stat, new_stat, ly, lyc, line_dot, dmg, cgb) in [
        // Mode 1 to `LYC` in the middle of a line never leaves a gap.
        (M1, LYC, 148_u8, 148, 92, false, false),
        // At the start of line 153 it does on DMG.
        (M1, LYC, 153, 153, 0, true, false),
        // Mode 0 to Mode 2 leaves one until the line starts, and on CGB also there.
        (M0, M2, 1, 0, DOTS_PER_SCANLINE - 4, true, true),
        (M0, M2, 1, 0, 0, false, true),
        (M0 | M2, M2, 5, 0, DOTS_PER_SCANLINE - 4, true, true),
        // The Mode 2 source is over four dots into the line.
        (0, M2, 2, 0, 4, false, false),
        // Mode 1 ends later than Mode 2 starts on line 0 of a CGB.
        (M1, M2, 0, 1, 0, true, false),
    ] {
        for (model, expected) in [
            (ConsoleModel::GameBoy, dmg),
            (ConsoleModel::GameBoyColor, cgb),
        ] {
            // Dot 0 needs its own tick, so start on the line before.
            let (start_ly, start_dot) = if line_dot == 0 {
                (
                    ly.checked_sub(1).unwrap_or(TOTAL_SCANLINES - 1),
                    DOTS_PER_SCANLINE - 8,
                )
            } else {
                (ly, line_dot - 1)
            };
            let mut ppu = rig_before(model, old_stat, start_ly, lyc, start_dot);

            assert_eq!(
                write_requests_stat(&mut ppu, line_dot, (0xFF41, new_stat)),
                expected,
                "{model:?} {old_stat:#04x} to {new_stat:#04x} at {ly}:{line_dot}"
            );
        }
    }
}

#[test]
fn cgb_stat_write_that_disables_a_source_on_its_edge_loses_only_modes_1_and_2() {
    for (stat, ly, lyc, expected) in [(LYC, 5, 6, true), (M1, 143, 0, false)] {
        let mut ppu = rig_before(
            ConsoleModel::GameBoyColor,
            stat,
            ly,
            lyc,
            DOTS_PER_SCANLINE - 1,
        );
        assert_eq!(
            write_requests_stat(&mut ppu, 0, (0xFF41, 0)),
            expected,
            "{stat:#04x}"
        );
    }

    let mode0_rise_dot = {
        let mut ppu = rig_before(ConsoleModel::GameBoyColor, M0, 10, 0, MODE2_DOTS);
        ppu.tick();
        while !ppu.stat_state.irq_line {
            ppu.tick();
        }
        ppu.line_dot
    };
    for (lead_dots, expected) in [(2, false), (1, false), (0, true)] {
        let mut ppu = rig_before(ConsoleModel::GameBoyColor, M0, 10, 0, MODE2_DOTS);
        assert_eq!(
            write_requests_stat(&mut ppu, mode0_rise_dot - lead_dots, (0xFF41, 0)),
            expected,
            "{lead_dots} dots before Mode 0"
        );
    }
}

#[test]
fn double_speed_mode2_source_accepts_a_stat_write_on_the_second_dot() {
    for (line_dot, expected) in [(1, true), (3, false)] {
        let mut ppu = rig_before(ConsoleModel::GameBoyColor, 0, 10, 0, 0);
        ppu.set_cpu_double_speed(true);
        assert_eq!(
            write_requests_stat(&mut ppu, line_dot, (0xFF41, M2)),
            expected,
            "dot {line_dot}"
        );
    }
}

#[test]
fn cgb_lyc_write_delays_its_request_and_the_end_of_the_coincidence() {
    let mut ppu = rig_before(ConsoleModel::GameBoyColor, LYC, 10, 0, 100);
    ppu.write_register_with_source(0xFF45, 10, PpuRegisterWriteSource::CpuMmioCommit);
    ppu.tick_n(3);
    assert!(!requests_stat(&mut ppu));
    ppu.tick();
    assert!(requests_stat(&mut ppu));

    ppu.write_register_with_source(0xFF45, 0, PpuRegisterWriteSource::CpuMmioCommit);
    ppu.tick_n(2);
    assert!(ppu.stat_state.irq_line);
    ppu.tick();
    assert!(!ppu.stat_state.irq_line);
}

#[test]
fn an_acknowledge_on_the_vblank_entry_dot_drops_the_acknowledged_source() {
    for model in [ConsoleModel::GameBoy, ConsoleModel::GameBoyColor] {
        for (acknowledged, left) in [
            (InterruptSource::LcdStat, InterruptSource::VBlank),
            (InterruptSource::VBlank, InterruptSource::LcdStat),
        ] {
            let mut ppu = rig_before(model, M1, 143, 0, DOTS_PER_SCANLINE - 1);
            ppu.tick();
            ppu.drop_early_request_on_acknowledge(acknowledged);
            ppu.tick_n(2);
            assert_eq!(drain_ppu_interrupts(&mut ppu), vec![left], "{model:?}");
        }
    }
}

#[test]
fn a_dmg_acknowledge_drops_every_same_dot_stat_edge() {
    for (stat, ly, lyc, line_dot) in [
        (LYC, 152, 153, DOTS_PER_SCANLINE - 1),
        (LYC, 10, 11, DOTS_PER_SCANLINE - 1),
        (M2, 153, 7, DOTS_PER_SCANLINE - 1),
    ] {
        for (acknowledged, expected) in [
            (InterruptSource::LcdStat, false),
            (InterruptSource::VBlank, true),
        ] {
            let mut ppu = rig_before(ConsoleModel::GameBoy, stat, ly, lyc, line_dot);
            ppu.tick();
            ppu.drop_early_request_on_acknowledge(acknowledged);
            assert_eq!(
                requests_stat(&mut ppu),
                expected,
                "{stat:#04x} line {ly} {acknowledged:?}"
            );
        }
    }
}

#[test]
fn a_dmg_acknowledge_in_the_last_m_cycle_of_a_line_comes_before_the_mode2_edge() {
    let mut ppu = rig_before(ConsoleModel::GameBoy, M2, 10, 0, DOTS_PER_SCANLINE - 5);
    ppu.tick();
    ppu.drop_early_request_on_acknowledge(InterruptSource::LcdStat);
    ppu.tick_n(2);
    assert_eq!(ppu.line_dot, DOTS_PER_SCANLINE - 2);
    assert!(requests_stat(&mut ppu));
}

#[test]
fn a_dmg_lyc_write_leaves_a_gap_only_before_the_mode2_pretrigger() {
    // `STAT`, `LY` before the write, old `LYC`, new `LYC`, dot of the write, request.
    for (stat, ly, old_lyc, new_lyc, line_dot, expected) in [
        (LYC | M2, 1, 1, 0xFF, DOTS_PER_SCANLINE - 4, true),
        (LYC, 5, 5, 6, 0, false),
        (LYC, 152, 152, 153, 0, false),
    ] {
        let mut ppu = rig_before(
            ConsoleModel::GameBoy,
            stat,
            ly,
            old_lyc,
            DOTS_PER_SCANLINE - 8,
        );
        assert_eq!(
            write_requests_stat(&mut ppu, line_dot, (0xFF45, new_lyc)),
            expected,
            "LYC {old_lyc} to {new_lyc}"
        );
    }
    let mode0_rise_dot = {
        let mut ppu = rig_before(ConsoleModel::GameBoy, M0, 10, 0, MODE2_DOTS);
        while !ppu.stat_state.irq_line {
            ppu.tick();
        }
        ppu.line_dot
    };
    let mut ppu = rig_before(ConsoleModel::GameBoy, LYC | M0, 10, 10, MODE2_DOTS);
    assert!(!write_requests_stat(
        &mut ppu,
        mode0_rise_dot,
        (0xFF45, 0xFF)
    ));
}

#[test]
fn stat_write_with_the_lcd_off_sees_the_retained_coincidence() {
    for model in [ConsoleModel::GameBoy, ConsoleModel::GameBoyColor] {
        for (lyc, expected) in [(10, true), (11, false)] {
            let mut ppu = rig_before(model, 0, 10, lyc, 100);
            ppu.write_register(0xFF40, 0x11);
            ppu.write_register_with_source(0xFF41, LYC, PpuRegisterWriteSource::CpuMmioCommit);
            assert_eq!(requests_stat(&mut ppu), expected, "{model:?} LYC {lyc}");
        }
    }
}

#[test]
fn only_a_mode0_edge_counts_as_a_pending_mode0_request() {
    let request_is_mode0 = |model, stat, line_dot| {
        let mut ppu = rig_before(model, stat, 10, 0, line_dot);
        for _ in 0..DOTS_PER_SCANLINE {
            ppu.tick();
            if ppu.pending_interrupt_request_mask() != 0 {
                return ppu.mode0_stat_request_pending();
            }
        }
        panic!("{model:?} raised no STAT request");
    };

    for model in [ConsoleModel::GameBoy, ConsoleModel::GameBoyColor] {
        assert!(request_is_mode0(model, M0, 100), "{model:?}");
        assert!(
            !request_is_mode0(model, STAT_MODE2_INTERRUPT_ENABLE_BIT, 300),
            "{model:?}"
        );
    }
}

#[test]
fn cgb_if_write_cancels_the_requests_that_arrive_until_the_next_dot() {
    // The Mode 2 source rises two dots before the line, `dots_after` counts from there.
    for (double_speed, dots_after, expected) in [
        (false, 0, true),
        (false, 1, false),
        (false, 2, false),
        (true, 0, false),
        (true, 1, false),
    ] {
        let mut ppu = rig_before(
            ConsoleModel::GameBoyColor,
            M2,
            10,
            0,
            DOTS_PER_SCANLINE - 10,
        );
        ppu.set_cpu_double_speed(double_speed);
        while !ppu.stat_state.irq_line {
            ppu.tick();
        }
        ppu.tick_n(dots_after);
        ppu.cancel_requests_overwritten_by_if_write();
        ppu.tick_n(2);
        assert_eq!(
            requests_stat(&mut ppu),
            expected,
            "{dots_after} dots after the edge, double_speed={double_speed}"
        );
    }
}

#[test]
fn cgb_acknowledge_drops_a_request_that_is_still_on_its_way_to_if() {
    for double_speed in [false, true] {
        let mut ppu = rig_before(
            ConsoleModel::GameBoyColor,
            M2,
            10,
            0,
            DOTS_PER_SCANLINE - 10,
        );
        ppu.set_cpu_double_speed(double_speed);
        while !ppu.stat_state.irq_line {
            ppu.tick();
        }
        ppu.drop_early_request_on_acknowledge(InterruptSource::LcdStat);
        ppu.tick_n(2);
        assert!(!requests_stat(&mut ppu), "double_speed={double_speed}");
    }
}

#[test]
fn cgb_line_153_reads_the_coincidence_of_lyc_153_and_then_of_lyc_0() {
    use HardwareRevision::{CpuCgbC, CpuCgbE};
    // (revision, double speed, LYC, dots that read the coincidence bit set)
    for (revision, double_speed, lyc, set_dots) in [
        (CpuCgbC, false, 153, 1..=7),
        (CpuCgbE, false, 153, 1..=8),
        (CpuCgbC, false, 0, 9..=20),
        (CpuCgbE, false, 0, 9..=20),
        (CpuCgbC, true, 153, 0..=7),
        (CpuCgbE, true, 0, 8..=20),
    ] {
        let mut ppu = rig_before(
            ConsoleModel::GameBoyColor,
            0,
            152,
            lyc,
            DOTS_PER_SCANLINE - 1,
        );
        ppu.hardware_revision = revision;
        ppu.set_cpu_double_speed(double_speed);
        for line_dot in 0..=20 {
            ppu.tick();
            assert_eq!(ppu.line_dot, line_dot);
            let stat =
                ppu.read_register_with_source(0xFF41, PpuRegisterReadSource::CpuBusOperation);
            assert_eq!(
                stat & 0x04 != 0,
                set_dots.contains(&line_dot),
                "{revision:?} LYC {lyc} dot {line_dot} double_speed={double_speed}"
            );
        }
    }
}

#[test]
fn cgb_lyc_write_on_dot_0_continues_the_old_coincidence_only_at_normal_speed() {
    for (double_speed, expected) in [(false, false), (true, true)] {
        let mut ppu = rig_before(ConsoleModel::GameBoyColor, LYC, 5, 5, 100);
        ppu.set_cpu_double_speed(double_speed);
        ppu.tick();
        assert_eq!(
            write_requests_stat(&mut ppu, 0, (0xFF45, 6)),
            expected,
            "double_speed={double_speed}"
        );
    }
}

#[test]
fn cgb_visible_mode_changes_on_the_first_dot_only_at_double_speed() {
    use PpuAccessMode::{Drawing, HBlank, OamScan, VBlank};
    // (line, first dot, modes read from that dot on at normal speed, the same at double speed)
    for (ly, first_dot, normal, double) in [
        (1, 0, [HBlank, OamScan], [OamScan, OamScan]),
        (0, 0, [VBlank, OamScan], [OamScan, OamScan]),
        (1, 80, [OamScan, Drawing], [Drawing, Drawing]),
        (144, 0, [HBlank, HBlank], [HBlank, VBlank]),
    ] {
        for (double_speed, expected) in [(false, normal), (true, double)] {
            let mut ppu = rig_before(ConsoleModel::GameBoyColor, 0, ly, 200, first_dot);
            ppu.set_cpu_double_speed(double_speed);
            ppu.stat_state.vblank_wrap_line0_stat_delay_active = ly == 0;
            let modes = [first_dot, first_dot + 1].map(|line_dot| {
                ppu.line_dot = line_dot;
                ppu.current_published_stat_access_mode()
            });
            assert_eq!(
                modes, expected,
                "{ly}.{first_dot} double_speed={double_speed}"
            );
        }
    }
}
