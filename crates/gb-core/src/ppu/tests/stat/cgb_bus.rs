use super::super::*;

fn cgb_ppu(revision: HardwareRevision, double_speed: bool, ly: u8) -> Ppu {
    let mut ppu = Ppu::new_with_revision(ConsoleModel::GameBoyColor, revision);
    ppu.apply_startup_state(PpuStartupState {
        lcdc: 0x81,
        stat: 0x00,
        scy: 0x00,
        scx: 0x00,
        ly,
        lyc: 0x00,
        bgp: 0xFC,
        wy: 0x00,
        wx: 0x00,
        obj_palette_read_policy: DmgObjPaletteReadPolicy::ReadAsFfUntilWritten,
    });
    ppu.runtime.stat_state.cpu_double_speed = double_speed;
    ppu
}

fn restart_line_ppu(revision: HardwareRevision, double_speed: bool) -> Ppu {
    let mut ppu = cgb_ppu(revision, double_speed, 0);
    ppu.lcd_restart_phase = PpuLcdRestartPhase::first_line_after_enable();
    ppu
}

fn oam_blocked(state: PpuBusState) -> bool {
    matches!(
        state.mode(),
        PpuAccessMode::OamScan | PpuAccessMode::Drawing
    )
}

fn assert_oam_reads(ppu: &mut Ppu, expected: &[(u16, bool)]) {
    for &(line_dot, blocked) in expected {
        ppu.line_dot = line_dot;
        assert_eq!(
            oam_blocked(ppu.cpu_oam_read_bus_state()),
            blocked,
            "OAM read on line {} at dot {line_dot}",
            ppu.ly
        );
    }
}

fn assert_oam_writes(ppu: &mut Ppu, expected: &[(u16, bool)]) {
    for &(line_dot, blocked) in expected {
        ppu.line_dot = line_dot;
        assert_eq!(
            oam_blocked(ppu.cpu_oam_write_bus_state()),
            blocked,
            "OAM write on line {} at dot {line_dot}",
            ppu.ly
        );
    }
}

#[test]
fn cgb_vram_locks_two_dots_into_mode3_at_normal_speed_and_with_the_mode_at_double_speed() {
    let revision = HardwareRevision::CpuCgbC;
    for (mut ppu, first_blocked_dot) in [
        (cgb_ppu(revision, false, 1), 83),
        (restart_line_ppu(revision, false), 83),
        (cgb_ppu(revision, true, 1), 80),
        (restart_line_ppu(revision, true), 81),
    ] {
        for line_dot in 76..=90 {
            ppu.line_dot = line_dot;
            let read_blocked = ppu.cpu_bus_state().mode() == PpuAccessMode::Drawing;
            let write_blocked = ppu.cpu_write_bus_state().mode() == PpuAccessMode::Drawing;
            assert_eq!(
                read_blocked,
                line_dot >= first_blocked_dot,
                "dot {line_dot}"
            );
            assert_eq!(write_blocked, read_blocked, "dot {line_dot}");
            assert_eq!(ppu.bus_state_snapshot().cpu_read, ppu.cpu_bus_state());
        }
    }
}

#[test]
fn cgb_oam_reads_before_revision_d_follow_the_line_and_mode_edges() {
    for double_speed in [false, true] {
        let mut ppu = cgb_ppu(HardwareRevision::CpuCgbC, double_speed, 1);
        assert_oam_reads(
            &mut ppu,
            &[
                (0, true),
                (MODE0_START_DOT, true),
                (MODE0_START_DOT + 1, false),
                (DOTS_PER_SCANLINE - 1, false),
            ],
        );
    }
}

#[test]
fn cgb_oam_reads_from_revision_d_lock_before_the_line_ends_and_unlock_late_at_normal_speed() {
    let mut normal = cgb_ppu(HardwareRevision::CpuCgbE, false, 1);
    assert_oam_reads(
        &mut normal,
        &[(MODE0_START_DOT + 1, true), (MODE0_START_DOT + 2, false)],
    );

    let mut double = cgb_ppu(HardwareRevision::CpuCgbE, true, 1);
    assert_oam_reads(
        &mut double,
        &[
            (MODE0_START_DOT + 1, false),
            (DOTS_PER_SCANLINE - 3, false),
            (DOTS_PER_SCANLINE - 1, true),
        ],
    );
}

#[test]
fn cgb_oam_writes_lock_before_every_line_that_scans_oam_at_double_speed_only() {
    for revision in [HardwareRevision::CpuCgbC, HardwareRevision::CpuCgbE] {
        for ly in [1, VISIBLE_SCANLINES - 2, TOTAL_SCANLINES - 1] {
            let mut ppu = cgb_ppu(revision, true, ly);
            assert_oam_writes(
                &mut ppu,
                &[
                    (DOTS_PER_SCANLINE - 3, false),
                    (DOTS_PER_SCANLINE - 1, true),
                ],
            );
        }

        for ly in [VISIBLE_SCANLINES - 1, VISIBLE_SCANLINES] {
            let mut ppu = cgb_ppu(revision, true, ly);
            assert_oam_writes(&mut ppu, &[(DOTS_PER_SCANLINE - 1, false)]);
        }

        let mut ppu = cgb_ppu(revision, false, 1);
        assert_oam_writes(
            &mut ppu,
            &[
                (0, true),
                (MODE2_DOTS, true),
                (DOTS_PER_SCANLINE - 1, false),
            ],
        );
    }
}

#[test]
fn cgb_restart_line_locks_oam_writes_one_dot_before_reads() {
    let mut ppu = restart_line_ppu(HardwareRevision::CpuCgbC, true);

    assert_oam_writes(
        &mut ppu,
        &[
            (MODE2_DOTS - 3, false),
            (MODE2_DOTS - 1, true),
            (MODE2_DOTS + 1, true),
            (LCD_REENABLE_LINE0_TOTAL_DOTS - 3, false),
            (LCD_REENABLE_LINE0_TOTAL_DOTS - 1, true),
        ],
    );
    assert_oam_reads(&mut ppu, &[(MODE2_DOTS - 1, false), (MODE2_DOTS + 1, true)]);
}
