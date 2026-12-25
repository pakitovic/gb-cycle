use super::super::*;

#[test]
fn cpu_stat_read_switches_to_mode3_one_dot_after_mode2_ends() {
    let mut ppu = Ppu::new(ConsoleModel::GameBoy);
    ppu.apply_startup_state(PpuStartupState {
        lcdc: 0x91,
        stat: 0x00,
        scy: 0x00,
        scx: 0x00,
        ly: 0x00,
        lyc: 0x00,
        bgp: 0xFC,
        wy: 0x00,
        wx: 0x00,
        obj_palette_read_policy: DmgObjPaletteReadPolicy::ReadAsFfUntilWritten,
    });

    ppu.ly = 1;
    ppu.lcd_restart_phase = PpuLcdRestartPhase::Inactive;
    ppu.blank_frame_active = false;

    ppu.line_dot = MODE2_DOTS - 1;
    assert_eq!(
        ppu.read_register_with_source(0xFF41, PpuRegisterReadSource::CpuBusOperation) & 0x03,
        0x02
    );

    ppu.line_dot = MODE2_DOTS;
    assert_eq!(
        ppu.read_register_with_source(0xFF41, PpuRegisterReadSource::CpuBusOperation) & 0x03,
        0x02
    );

    ppu.line_dot = MODE2_DOTS + 1;
    assert_eq!(
        ppu.read_register_with_source(0xFF41, PpuRegisterReadSource::CpuBusOperation) & 0x03,
        0x03
    );
}

#[test]
fn cpu_stat_read_switches_to_hblank_one_dot_after_mode0_starts() {
    let mut ppu = Ppu::new(ConsoleModel::GameBoy);
    ppu.apply_startup_state(PpuStartupState {
        lcdc: 0x91,
        stat: 0x08,
        scy: 0x00,
        scx: 0x00,
        ly: 0x00,
        lyc: 0x00,
        bgp: 0xFC,
        wy: 0x00,
        wx: 0x00,
        obj_palette_read_policy: DmgObjPaletteReadPolicy::ReadAsFfUntilWritten,
    });

    ppu.ly = 1;
    ppu.lcd_restart_phase = PpuLcdRestartPhase::Inactive;
    ppu.blank_frame_active = false;

    ppu.line_dot = MODE0_START_DOT - 1;
    assert_eq!(
        ppu.read_register_with_source(0xFF41, PpuRegisterReadSource::CpuBusOperation) & 0x03,
        0x03
    );

    ppu.line_dot = MODE0_START_DOT;
    assert_eq!(
        ppu.read_register_with_source(0xFF41, PpuRegisterReadSource::CpuBusOperation) & 0x03,
        0x03
    );

    ppu.line_dot = MODE0_START_DOT + 1;
    assert_eq!(
        ppu.read_register_with_source(0xFF41, PpuRegisterReadSource::CpuBusOperation) & 0x03,
        0x00
    );
}

#[test]
fn cgb_stat_mode0_readback_lags_one_dot_at_both_speeds() {
    let mut ppu = Ppu::new(ConsoleModel::GameBoyColor);
    ppu.apply_operating_mode_state(OperatingMode::Cgb);
    ppu.apply_startup_state(PpuStartupState {
        lcdc: 0x91,
        stat: 0x08,
        scy: 0x00,
        scx: 0x01,
        ly: 0x00,
        lyc: 0x00,
        bgp: 0xFC,
        wy: 0x00,
        wx: 0x00,
        obj_palette_read_policy: DmgObjPaletteReadPolicy::ReadAsFfUntilWritten,
    });

    ppu.ly = 1;
    ppu.lcd_restart_phase = PpuLcdRestartPhase::Inactive;
    ppu.blank_frame_active = true;

    let mode0_start_dot = ppu.current_mode0_start_dot();
    assert_eq!(mode0_start_dot, MODE0_START_DOT + 1);

    for double_speed in [false, true] {
        ppu.set_cpu_double_speed(double_speed);
        ppu.line_dot = mode0_start_dot;
        assert_eq!(ppu.current_access_mode(), PpuAccessMode::HBlank);
        assert_eq!(
            ppu.read_register_with_source(0xFF41, PpuRegisterReadSource::CpuBusOperation) & 0x03,
            0x03,
            "double_speed={double_speed}"
        );

        ppu.line_dot = mode0_start_dot + 1;
        assert_eq!(
            ppu.read_register_with_source(0xFF41, PpuRegisterReadSource::CpuBusOperation) & 0x03,
            0x00,
            "double_speed={double_speed}"
        );
    }
}

fn dmg_mode0_stat_ppu(scx: u8) -> Ppu {
    let mut ppu = Ppu::new(ConsoleModel::GameBoy);
    ppu.apply_startup_state(PpuStartupState {
        lcdc: 0x91,
        stat: 0x08,
        scy: 0x00,
        scx,
        ly: 0x00,
        lyc: 0x00,
        bgp: 0xFC,
        wy: 0x00,
        wx: 0x00,
        obj_palette_read_policy: DmgObjPaletteReadPolicy::ReadAsFfUntilWritten,
    });
    ppu.ly = 1;
    ppu.lcd_restart_phase = PpuLcdRestartPhase::Inactive;
    ppu.blank_frame_active = false;
    ppu.stat_state.irq_line = false;
    ppu
}

fn dmg_mode2_stat_ppu() -> Ppu {
    let mut ppu = Ppu::new(ConsoleModel::GameBoy);
    ppu.apply_startup_state(PpuStartupState {
        lcdc: 0x91,
        stat: 0x20,
        scy: 0x00,
        scx: 0x00,
        ly: 0x00,
        lyc: 0x00,
        bgp: 0xFC,
        wy: 0x00,
        wx: 0x00,
        obj_palette_read_policy: DmgObjPaletteReadPolicy::ReadAsFfUntilWritten,
    });
    ppu.ly = 1;
    ppu.lcd_restart_phase = PpuLcdRestartPhase::Inactive;
    ppu.blank_frame_active = false;
    ppu.stat_state.irq_line = false;
    ppu
}

fn cgb_compat_mode2_stat_ppu() -> Ppu {
    let mut ppu = Ppu::new(ConsoleModel::GameBoyColor);
    ppu.apply_operating_mode_state(OperatingMode::GbCompatible);
    ppu.apply_startup_state(PpuStartupState {
        lcdc: 0x91,
        stat: 0x20,
        scy: 0x00,
        scx: 0x00,
        ly: 0x00,
        lyc: 0x00,
        bgp: 0xFC,
        wy: 0x00,
        wx: 0x00,
        obj_palette_read_policy: DmgObjPaletteReadPolicy::ReadAsFfUntilWritten,
    });
    ppu.ly = 1;
    ppu.lcd_restart_phase = PpuLcdRestartPhase::Inactive;
    ppu.blank_frame_active = false;
    ppu.stat_state.irq_line = false;
    ppu
}

#[test]
fn mode0_stat_request_is_hidden_from_same_cycle_cpu_if_reads() {
    let mut ppu = dmg_mode0_stat_ppu(0);

    ppu.line_dot = MODE0_START_DOT + DMG_MODE0_STAT_IRQ_DELAY_DOTS;
    ppu.refresh_stat_irq_line();

    assert_eq!(
        ppu.pending_interrupt_request_mask(),
        InterruptSource::LcdStat.mask()
    );
    assert_eq!(ppu.cpu_visible_pending_interrupt_request_mask(), 0);
}

#[test]
fn ordinary_mode2_stat_pretrigger_is_hidden_from_same_cycle_cpu_if_reads() {
    let mut ppu = dmg_mode2_stat_ppu();

    ppu.line_dot = ppu.current_scanline_length() - 4;
    ppu.refresh_stat_irq_line();

    assert_eq!(
        ppu.pending_interrupt_request_mask(),
        InterruptSource::LcdStat.mask()
    );
    assert_eq!(ppu.cpu_visible_pending_interrupt_request_mask(), 0);
}

#[test]
fn ordinary_lyc_stat_edge_rises_at_dot0_hidden_from_same_cycle_cpu_if_reads() {
    let mut ppu = PpuTestRig::dmg();
    ppu.apply_startup_state(PpuStartupState {
        lcdc: 0x91,
        stat: STAT_LYC_INTERRUPT_ENABLE_BIT,
        scy: 0x00,
        scx: 0x00,
        ly: 0,
        lyc: 1,
        bgp: 0xFC,
        wy: 0x00,
        wx: 0x00,
        obj_palette_read_policy: DmgObjPaletteReadPolicy::ReadAsFfUntilWritten,
    });
    ppu.lcd_restart_phase = PpuLcdRestartPhase::Inactive;
    ppu.blank_frame_active = false;
    ppu.stat_state.irq_line = false;
    ppu.line_dot = DOTS_PER_SCANLINE - 1;

    ppu.tick();

    assert_eq!(ppu.snapshot().ly, 1);
    assert_eq!(ppu.snapshot().line_dot, 0);
    assert!(!ppu.snapshot().lyc_coincidence);
    assert!(ppu.snapshot().stat_irq_line);
    assert_eq!(
        ppu.pending_interrupt_request_mask(),
        InterruptSource::LcdStat.mask()
    );
    assert_eq!(ppu.cpu_visible_pending_interrupt_request_mask(), 0);

    ppu.tick();

    assert_eq!(ppu.snapshot().line_dot, 1);
    assert!(ppu.snapshot().lyc_coincidence);
    assert!(ppu.snapshot().stat_irq_line);
}

#[test]
fn cgb_stat_requests_reach_if_two_dots_after_the_event_and_one_at_double_speed() {
    for (stat, double_speed, event_line_dot) in [
        (STAT_LYC_INTERRUPT_ENABLE_BIT, false, 0),
        (STAT_LYC_INTERRUPT_ENABLE_BIT, true, 0),
        (
            STAT_MODE2_INTERRUPT_ENABLE_BIT,
            false,
            DOTS_PER_SCANLINE - CGB_MODE2_STAT_PRETRIGGER_DOTS,
        ),
        (
            STAT_MODE2_INTERRUPT_ENABLE_BIT,
            true,
            DOTS_PER_SCANLINE - CGB_MODE2_STAT_PRETRIGGER_DOTS,
        ),
    ] {
        let mut ppu = PpuTestRig::with_model(ConsoleModel::GameBoyColor);
        ppu.apply_startup_state(PpuStartupState {
            lcdc: 0x91,
            stat,
            scy: 0x00,
            scx: 0x00,
            ly: 0,
            lyc: 1,
            bgp: 0xFC,
            wy: 0x00,
            wx: 0x00,
            obj_palette_read_policy: DmgObjPaletteReadPolicy::ReadAsFfUntilWritten,
        });
        ppu.set_cpu_double_speed(double_speed);
        ppu.lcd_restart_phase = PpuLcdRestartPhase::Inactive;
        ppu.blank_frame_active = false;
        ppu.stat_state.irq_line = false;
        ppu.line_dot = DOTS_PER_SCANLINE - 8;

        while !ppu.snapshot().stat_irq_line {
            ppu.tick();
        }

        assert_eq!(
            ppu.snapshot().line_dot,
            event_line_dot,
            "{stat:#04X} double_speed={double_speed}"
        );
        for _ in 0..if double_speed { 1 } else { 2 } {
            assert_eq!(
                ppu.pending_interrupt_request_mask(),
                0,
                "{stat:#04X} double_speed={double_speed}"
            );
            ppu.tick();
        }

        assert_eq!(
            ppu.pending_interrupt_request_mask(),
            InterruptSource::LcdStat.mask(),
            "{stat:#04X} double_speed={double_speed}"
        );
    }
}

#[test]
fn dmg_line153_lyc0_stat_pretrigger_can_be_cancelled_by_same_dot_lyc_write() {
    let mut pretrigger = PpuTestRig::dmg();
    pretrigger.apply_startup_state(PpuStartupState {
        lcdc: 0x91,
        stat: STAT_LYC_INTERRUPT_ENABLE_BIT,
        scy: 0x00,
        scx: 0x00,
        ly: TOTAL_SCANLINES - 1,
        lyc: 0,
        bgp: 0xFC,
        wy: 0x00,
        wx: 0x00,
        obj_palette_read_policy: DmgObjPaletteReadPolicy::ReadAsFfUntilWritten,
    });
    pretrigger.lcd_restart_phase = PpuLcdRestartPhase::Inactive;
    pretrigger.blank_frame_active = false;
    pretrigger.stat_state.irq_line = false;
    pretrigger.line_dot = LINE_153_LYC0_STAT_IRQ_PRETRIGGER_DOT - 1;

    pretrigger.tick();

    assert_eq!(
        pretrigger.snapshot().line_dot,
        LINE_153_LYC0_STAT_IRQ_PRETRIGGER_DOT
    );
    assert!(!pretrigger.snapshot().lyc_coincidence);
    assert_eq!(
        pretrigger.read_register(0xFF41) & 0x04,
        0,
        "the internal pretrigger must not publish STAT.2 before the visible LYC=0 window"
    );
    assert_eq!(
        pretrigger.pending_interrupt_request_mask(),
        InterruptSource::LcdStat.mask()
    );
    assert_eq!(pretrigger.cpu_visible_pending_interrupt_request_mask(), 0);

    let mut cancelled = PpuTestRig::dmg();
    cancelled.apply_startup_state(PpuStartupState {
        lcdc: 0x91,
        stat: STAT_LYC_INTERRUPT_ENABLE_BIT,
        scy: 0x00,
        scx: 0x00,
        ly: TOTAL_SCANLINES - 1,
        lyc: 0,
        bgp: 0xFC,
        wy: 0x00,
        wx: 0x00,
        obj_palette_read_policy: DmgObjPaletteReadPolicy::ReadAsFfUntilWritten,
    });
    cancelled.lcd_restart_phase = PpuLcdRestartPhase::Inactive;
    cancelled.blank_frame_active = false;
    cancelled.stat_state.irq_line = false;
    cancelled.line_dot = LINE_153_LYC0_STAT_IRQ_PRETRIGGER_DOT - 1;

    cancelled.tick();
    cancelled.write_register(0xFF45, 0xFF);

    assert_eq!(cancelled.pending_interrupt_request_mask(), 0);
    assert!(!cancelled.snapshot().stat_irq_line);
}

#[test]
fn an_acknowledge_on_the_same_t_cycle_drops_the_line_153_lyc0_edge_but_not_a_mode2_edge() {
    let request_after_acknowledge = |stat, ly, edge_dot| {
        let mut ppu = PpuTestRig::dmg();
        ppu.apply_startup_state(PpuStartupState {
            lcdc: 0x91,
            stat,
            scy: 0x00,
            scx: 0x00,
            ly,
            lyc: 0,
            bgp: 0xFC,
            wy: 0x00,
            wx: 0x00,
            obj_palette_read_policy: DmgObjPaletteReadPolicy::ReadAsFfUntilWritten,
        });
        ppu.lcd_restart_phase = PpuLcdRestartPhase::Inactive;
        ppu.blank_frame_active = false;
        ppu.stat_state.irq_line = false;
        ppu.line_dot = edge_dot - 1;
        ppu.tick();
        assert_eq!(
            ppu.pending_interrupt_request_mask(),
            InterruptSource::LcdStat.mask()
        );
        ppu.drop_early_request_on_acknowledge(InterruptSource::LcdStat);
        ppu.pending_interrupt_request_mask()
    };

    assert_eq!(
        request_after_acknowledge(
            STAT_LYC_INTERRUPT_ENABLE_BIT,
            TOTAL_SCANLINES - 1,
            LINE_153_LYC0_STAT_IRQ_PRETRIGGER_DOT
        ),
        0
    );
    assert_eq!(
        request_after_acknowledge(0x20, 10, 452),
        InterruptSource::LcdStat.mask()
    );
}

#[test]
fn dmg_line153_lyc0_stat_pretrigger_bridges_to_visible_coincidence_without_retrigger() {
    let mut ppu = PpuTestRig::dmg();
    ppu.apply_startup_state(PpuStartupState {
        lcdc: 0x91,
        stat: STAT_LYC_INTERRUPT_ENABLE_BIT,
        scy: 0x00,
        scx: 0x00,
        ly: TOTAL_SCANLINES - 1,
        lyc: 0,
        bgp: 0xFC,
        wy: 0x00,
        wx: 0x00,
        obj_palette_read_policy: DmgObjPaletteReadPolicy::ReadAsFfUntilWritten,
    });
    ppu.lcd_restart_phase = PpuLcdRestartPhase::Inactive;
    ppu.blank_frame_active = false;
    ppu.stat_state.irq_line = false;
    ppu.line_dot = LINE_153_LYC0_STAT_IRQ_PRETRIGGER_DOT - 1;

    ppu.tick();

    assert_eq!(
        ppu.snapshot().line_dot,
        LINE_153_LYC0_STAT_IRQ_PRETRIGGER_DOT
    );
    assert!(ppu.snapshot().stat_irq_line);
    assert!(!ppu.snapshot().lyc_coincidence);
    assert_eq!(
        drain_ppu_interrupts(&mut ppu.ppu),
        vec![InterruptSource::LcdStat]
    );

    ppu.tick_n(u64::from(
        LINE_153_LYC0_COMPARE_START_DOT - LINE_153_LYC0_STAT_IRQ_PRETRIGGER_DOT,
    ));

    assert_eq!(ppu.snapshot().line_dot, LINE_153_LYC0_COMPARE_START_DOT);
    assert!(ppu.snapshot().stat_irq_line);
    assert!(ppu.snapshot().lyc_coincidence);
    assert!(
        drain_ppu_interrupts(&mut ppu.ppu).is_empty(),
        "the visible LYC=0 seam must continue the pretriggered STAT line instead of creating a second IRQ edge"
    );
}

#[test]
fn cgb_line153_lyc_edges_follow_the_cgb_compare_schedule() {
    let mut lyc153 = PpuTestRig::with_model(ConsoleModel::GameBoyColor);
    lyc153.apply_startup_state(PpuStartupState {
        lcdc: 0x91,
        stat: STAT_LYC_INTERRUPT_ENABLE_BIT,
        scy: 0x00,
        scx: 0x00,
        ly: TOTAL_SCANLINES - 2,
        lyc: TOTAL_SCANLINES - 1,
        bgp: 0xFC,
        wy: 0x00,
        wx: 0x00,
        obj_palette_read_policy: DmgObjPaletteReadPolicy::ReadAsFfUntilWritten,
    });
    lyc153.lcd_restart_phase = PpuLcdRestartPhase::Inactive;
    lyc153.blank_frame_active = false;
    lyc153.stat_state.irq_line = false;
    lyc153.line_dot = DOTS_PER_SCANLINE - 1;

    lyc153.tick();

    assert_eq!(lyc153.snapshot().ly, TOTAL_SCANLINES - 1);
    assert_eq!(lyc153.snapshot().line_dot, 0);
    assert!(!lyc153.snapshot().lyc_coincidence);
    assert_eq!(
        lyc153.pending_interrupt_request_mask() & InterruptSource::LcdStat.mask(),
        0
    );

    lyc153.tick();

    assert_eq!(lyc153.snapshot().line_dot, 1);
    assert!(lyc153.snapshot().lyc_coincidence);
    assert_eq!(
        lyc153.pending_interrupt_request_mask() & InterruptSource::LcdStat.mask(),
        0,
        "CGB requests reach IF two dots after the PPU event"
    );

    lyc153.tick();

    assert_ne!(
        lyc153.pending_interrupt_request_mask() & InterruptSource::LcdStat.mask(),
        0
    );
    assert_ne!(
        lyc153.cpu_visible_pending_interrupt_request_mask() & InterruptSource::LcdStat.mask(),
        0
    );

    let mut lyc0 = PpuTestRig::with_model(ConsoleModel::GameBoyColor);
    lyc0.apply_startup_state(PpuStartupState {
        lcdc: 0x91,
        stat: STAT_LYC_INTERRUPT_ENABLE_BIT,
        scy: 0x00,
        scx: 0x00,
        ly: TOTAL_SCANLINES - 1,
        lyc: 0,
        bgp: 0xFC,
        wy: 0x00,
        wx: 0x00,
        obj_palette_read_policy: DmgObjPaletteReadPolicy::ReadAsFfUntilWritten,
    });
    lyc0.lcd_restart_phase = PpuLcdRestartPhase::Inactive;
    lyc0.blank_frame_active = false;
    lyc0.stat_state.irq_line = false;
    lyc0.line_dot = CGB_LINE_153_LYC0_COMPARE_START_DOT - 1;

    lyc0.tick();

    assert_eq!(
        lyc0.snapshot().line_dot,
        CGB_LINE_153_LYC0_COMPARE_START_DOT
    );
    assert_eq!(lyc0.read_register(0xFF44), 0);
    assert!(!lyc0.snapshot().lyc_coincidence);
    assert_eq!(
        lyc0.pending_interrupt_request_mask(),
        0,
        "the LYC=0 edge on line 153 travels to IF like every other CGB edge"
    );

    lyc0.tick();

    assert!(lyc0.snapshot().lyc_coincidence);
    assert_eq!(lyc0.pending_interrupt_request_mask(), 0);

    lyc0.tick();

    assert_eq!(
        lyc0.pending_interrupt_request_mask(),
        InterruptSource::LcdStat.mask()
    );
}

#[test]
fn ordinary_mode1_stat_edge_is_hidden_from_same_cycle_cpu_if_reads() {
    let mut ppu = PpuTestRig::dmg();
    ppu.apply_startup_state(PpuStartupState {
        lcdc: 0x91,
        stat: STAT_MODE1_INTERRUPT_ENABLE_BIT,
        scy: 0x00,
        scx: 0x00,
        ly: VISIBLE_SCANLINES - 1,
        lyc: 0x00,
        bgp: 0xFC,
        wy: 0x00,
        wx: 0x00,
        obj_palette_read_policy: DmgObjPaletteReadPolicy::ReadAsFfUntilWritten,
    });
    ppu.lcd_restart_phase = PpuLcdRestartPhase::Inactive;
    ppu.blank_frame_active = false;
    ppu.stat_state.irq_line = false;
    ppu.line_dot = DOTS_PER_SCANLINE - 1;

    ppu.tick();

    assert_eq!(ppu.snapshot().ly, VISIBLE_SCANLINES);
    assert_eq!(ppu.snapshot().line_dot, 0);
    assert_eq!(
        ppu.pending_interrupt_request_mask(),
        InterruptSource::VBlank.mask() | InterruptSource::LcdStat.mask()
    );
    assert_eq!(ppu.cpu_visible_pending_interrupt_request_mask(), 0);
}

#[test]
fn dmg_mode2_stat_pretrigger_defers_halt_wake_until_the_line_starts() {
    for blank_frame_active in [true, false] {
        let mut ppu = dmg_mode2_stat_ppu();
        ppu.blank_frame_active = blank_frame_active;

        ppu.line_dot = ppu.current_scanline_length() - 5;
        assert!(!ppu.dmg_mode2_oam_halt_wake_deferred());

        ppu.line_dot = ppu.current_scanline_length() - 4;
        assert!(ppu.dmg_mode2_oam_halt_wake_deferred());

        ppu.ly += 1;
        ppu.line_dot = 0;
        assert!(!ppu.dmg_mode2_oam_halt_wake_deferred());
    }
}

#[test]
fn dmg_line144_mode2_stat_source_is_hidden_and_does_not_lock_oam() {
    let mut ppu = dmg_mode2_stat_ppu();
    ppu.ly = VISIBLE_SCANLINES - 1;
    ppu.line_dot = ppu.current_scanline_length() - 4;
    ppu.refresh_stat_irq_line();

    assert_eq!(ppu.current_access_mode(), PpuAccessMode::HBlank);
    assert_eq!(ppu.current_bus_access_mode(), PpuAccessMode::HBlank);
    assert_eq!(
        ppu.pending_interrupt_request_mask(),
        InterruptSource::LcdStat.mask()
    );
    assert_eq!(ppu.cpu_visible_pending_interrupt_request_mask(), 0);
}

#[test]
fn cgb_compat_line144_mode2_stat_source_is_hidden() {
    let mut ppu = cgb_compat_mode2_stat_ppu();
    ppu.ly = VISIBLE_SCANLINES - 1;
    ppu.line_dot = ppu.current_scanline_length() - 4;
    ppu.refresh_stat_irq_line();

    assert_eq!(ppu.current_access_mode(), PpuAccessMode::HBlank);
    assert_eq!(ppu.current_bus_access_mode(), PpuAccessMode::HBlank);
    assert_eq!(
        ppu.pending_interrupt_request_mask(),
        InterruptSource::LcdStat.mask()
    );
    assert_eq!(ppu.cpu_visible_pending_interrupt_request_mask(), 0);
}

#[test]
fn mode2_stat_write_requests_only_on_the_oam_start_dot() {
    let mut oam_start = dmg_mode2_stat_ppu();
    oam_start.stat_interrupt_enable = 0;
    oam_start.stat_state.irq_line = false;
    oam_start.ly = 2;
    oam_start.line_dot = 0;
    oam_start.write_stat(
        STAT_MODE2_INTERRUPT_ENABLE_BIT,
        PpuRegisterWriteSource::CpuMmioCommit,
    );
    assert_eq!(
        oam_start.pending_interrupt_request_mask(),
        InterruptSource::LcdStat.mask()
    );

    let mut already_in_oam = dmg_mode2_stat_ppu();
    already_in_oam.stat_interrupt_enable = 0;
    already_in_oam.stat_state.irq_line = false;
    already_in_oam.ly = 2;
    already_in_oam.line_dot = 4;
    already_in_oam.write_stat(
        STAT_MODE2_INTERRUPT_ENABLE_BIT,
        PpuRegisterWriteSource::CpuMmioCommit,
    );
    assert_eq!(already_in_oam.pending_interrupt_request_mask(), 0);
    assert!(
        !already_in_oam.stat_state.irq_line,
        "the Mode 2 source is over by then"
    );
}

#[test]
fn dmg_mode0_stat_request_follows_mode0_by_one_dot_for_every_scx() {
    for scx in 0..=7 {
        let mut ppu = dmg_mode0_stat_ppu(scx);
        let request_dot = ppu.current_mode0_start_dot() + DMG_MODE0_STAT_IRQ_DELAY_DOTS;

        ppu.line_dot = request_dot - 1;
        ppu.refresh_stat_irq_line();
        assert_eq!(ppu.pending_interrupt_request_mask(), 0, "SCX {scx}");

        ppu.line_dot = request_dot;
        ppu.refresh_stat_irq_line();
        assert_eq!(
            ppu.pending_interrupt_request_mask(),
            InterruptSource::LcdStat.mask(),
            "SCX {scx}"
        );
    }
}

/// Dots of the Mode `0` STAT requests on line `2` and the Mode `0` start of that line, with one object on the line for each entry of `sprite_xs`.
fn mode0_requests_with_objects(
    model: ConsoleModel,
    lcdc: u8,
    wx: u8,
    sprite_xs: &[u8],
) -> (Vec<u16>, u16) {
    let mut ppu = PpuTestRig::with_model(model).with_startup_state(PpuStartupState {
        lcdc,
        stat: 0x08,
        scy: 0x00,
        scx: 0x00,
        ly: 0x00,
        lyc: 0x00,
        bgp: 0xFC,
        wy: 0x00,
        wx,
        obj_palette_read_policy: DmgObjPaletteReadPolicy::ReadAsFfUntilWritten,
    });
    for (index, &x) in (0..).zip(sprite_xs) {
        ppu.write_oam_entry(index, 18, x, 0);
    }
    ppu.advance_until_line_start(2);
    drain_ppu_interrupts(&mut ppu.ppu);

    let mut request_dots = Vec::new();
    for _ in 0..DOTS_PER_SCANLINE - 1 {
        ppu.tick();
        if !drain_ppu_interrupts(&mut ppu.ppu).is_empty() {
            request_dots.push(ppu.line_dot);
        }
    }
    (request_dots, ppu.snapshot().mode0_start_dot)
}

/// HBlank waits for the object matches at `X = 167`, so the request keeps its distance to Mode `0` whatever the last pixel fetches.
#[test]
fn mode0_stat_request_waits_for_objects_on_the_last_pixel() {
    let layouts: [&[u8]; 6] = [
        &[166],
        &[167],
        &[167, 167],
        &[0, 167],
        &[160, 166, 167],
        &[167; 10],
    ];
    for model in [ConsoleModel::GameBoy, ConsoleModel::GameBoyColor] {
        let (without_objects, plain_mode0) = mode0_requests_with_objects(model, 0x93, 0, &[]);
        let distance = without_objects[0] - plain_mode0;

        for lcdc in [0x93, 0x97] {
            for sprite_xs in layouts {
                let (requests, mode0) = mode0_requests_with_objects(model, lcdc, 0, sprite_xs);
                assert!(mode0 > plain_mode0);
                assert_eq!(
                    requests,
                    [mode0 + distance],
                    "{model:?} LCDC={lcdc:02X} {sprite_xs:?}"
                );
            }
        }
    }
}

/// A window start on the last pixel delays Mode `0` but not the request (Gambatte `m2int_wxA6_m0irq_*`), unless an object match on that pixel still waits for its fetch (`m2int_wxA6_spxA7_m0irq_*`).
#[test]
fn cgb_window_start_on_the_last_pixel_holds_the_request_only_with_an_object() {
    let requests = |wx, sprite_xs| {
        mode0_requests_with_objects(ConsoleModel::GameBoyColor, 0xB3, wx, sprite_xs)
    };
    let (plain_requests, plain_mode0) = requests(200, &[]);

    let (window_requests, window_mode0) = requests(166, &[]);
    assert_eq!(window_requests, plain_requests);
    assert_eq!(window_mode0, plain_mode0 + 6);

    let (object_requests, object_mode0) = requests(166, &[167]);
    assert!(object_mode0 > window_mode0);
    assert_eq!(object_requests.len(), 1);
    assert!(object_requests[0] > plain_requests[0]);
}

#[test]
fn if_write_on_the_mode0_request_dot_cancels_only_that_dmg_request() {
    let mut ppu = dmg_mode0_stat_ppu(3);
    ppu.line_dot = ppu.current_mode0_start_dot() + DMG_MODE0_STAT_IRQ_DELAY_DOTS;
    ppu.refresh_stat_irq_line();
    ppu.cancel_requests_overwritten_by_if_write();
    assert_eq!(ppu.pending_interrupt_request_mask(), 0);

    let mut mode2 = dmg_mode2_stat_ppu();
    mode2.line_dot = mode2.current_scanline_length() - 4;
    mode2.refresh_stat_irq_line();
    mode2.cancel_requests_overwritten_by_if_write();
    assert_eq!(
        mode2.pending_interrupt_request_mask(),
        InterruptSource::LcdStat.mask()
    );
}

/// One frame is a whole number of M-cycles, so frames after an `LCDC.7` enable, after the boot handoff, and after VBlank all publish Mode `0` on the same dots.
#[test]
fn dmg_mode0_publication_dots_do_not_depend_on_how_the_lcd_started() {
    let mode0_dots = |mut ppu: PpuTestRig| {
        ppu.stat_interrupt_enable = STAT_MODE0_INTERRUPT_ENABLE_BIT;
        ppu.advance_until_line_start(2);
        drain_ppu_interrupts(&mut ppu.ppu);

        let mut request_dot = None;
        let mut stat_dot = None;
        for _ in 0..DOTS_PER_SCANLINE - 1 {
            ppu.tick();
            if request_dot.is_none() && !drain_ppu_interrupts(&mut ppu.ppu).is_empty() {
                request_dot = Some(ppu.line_dot);
            }
            let stat =
                ppu.read_register_with_source(0xFF41, PpuRegisterReadSource::CpuBusOperation);
            if stat_dot.is_none() && ppu.line_dot > MODE2_DOTS + 1 && stat & 0x03 == 0 {
                stat_dot = Some(ppu.line_dot);
            }
        }
        (request_dot, stat_dot)
    };
    let expected = (Some(MODE0_START_DOT + 1), Some(MODE0_START_DOT + 1));

    let mut enabled = PpuTestRig::dmg();
    enabled.ppu = dmg_mode0_stat_ppu(0);
    enabled.enter_lcd_enabled_restart_state();
    assert_eq!(mode0_dots(enabled), expected, "after an LCD enable");

    let mut second_frame = PpuTestRig::dmg();
    second_frame.ppu = dmg_mode0_stat_ppu(0);
    second_frame.enter_lcd_enabled_restart_state();
    second_frame.advance_until_next_frame_start();
    assert_eq!(mode0_dots(second_frame), expected, "in the next frame");

    let mut handoff = PpuTestRig::dmg();
    handoff.ppu = dmg_mode0_stat_ppu(0);
    handoff.apply_skip_boot_raster_position(PpuRasterPosition {
        ly: 153,
        line_dot: 396,
    });
    assert_eq!((handoff.ly, handoff.line_dot), (153, 396));
    assert_eq!(mode0_dots(handoff), expected, "after the boot handoff");
}

#[test]
#[ignore = "diagnostic direct-read experiment for offscreen-right mode0 publication"]
fn cpu_stat_read_switches_to_hblank_one_dot_before_mode0_start_for_offscreen_right_sprites() {
    let mut ppu = Ppu::new(ConsoleModel::GameBoy);
    ppu.apply_startup_state(PpuStartupState {
        lcdc: 0x91,
        stat: 0x85,
        scy: 0x00,
        scx: 0x00,
        ly: 0x00,
        lyc: 0x00,
        bgp: 0xFC,
        wy: 0x00,
        wx: 0x00,
        obj_palette_read_policy: DmgObjPaletteReadPolicy::ReadAsFfUntilWritten,
    });

    ppu.ly = 68;
    ppu.lcd_restart_phase = PpuLcdRestartPhase::Inactive;
    ppu.blank_frame_active = false;
    ppu.bg_pipeline_state.mode3_started = true;
    ppu.bg_pipeline_state.mode0_start_dot = MODE0_START_DOT;
    for oam_index in 0..10 {
        ppu.mode2_scan_state.push(PpuSelectedSprite {
            oam_index,
            y: 16,
            x: 168,
            tile_index: 0,
            attributes: 0,
        });
    }

    ppu.line_dot = MODE0_START_DOT - 1;
    assert_eq!(
        ppu.read_register_with_source(0xFF41, PpuRegisterReadSource::CpuBusOperation) & 0x03,
        0x00
    );
}

#[test]
fn cpu_stat_read_drops_lyc_coincidence_on_the_first_dot_of_a_new_line() {
    let mut ppu = Ppu::new(ConsoleModel::GameBoy);
    ppu.apply_startup_state(PpuStartupState {
        lcdc: 0x91,
        stat: 0x85,
        scy: 0x00,
        scx: 0x00,
        ly: 0x00,
        lyc: 0x00,
        bgp: 0xFC,
        wy: 0x00,
        wx: 0x00,
        obj_palette_read_policy: DmgObjPaletteReadPolicy::ReadAsFfUntilWritten,
    });

    ppu.ly = 1;
    ppu.lyc = 1;
    ppu.line_dot = 0;
    ppu.lcd_restart_phase = PpuLcdRestartPhase::Inactive;
    ppu.blank_frame_active = false;

    assert_eq!(
        ppu.read_register_with_source(0xFF41, PpuRegisterReadSource::CpuBusOperation) & 0x07,
        0x00
    );

    ppu.line_dot = 4;
    assert_eq!(
        ppu.read_register_with_source(0xFF41, PpuRegisterReadSource::CpuBusOperation) & 0x07,
        0x06
    );
}

#[test]
fn cpu_stat_read_shows_mode0_instead_of_mode2_while_oam_dma_runs() {
    for console_model in [ConsoleModel::GameBoy, ConsoleModel::GameBoyColor] {
        let mut ppu = Ppu::new(console_model);
        ppu.apply_startup_state(PpuStartupState {
            lcdc: 0x91,
            stat: 0x00,
            scy: 0x00,
            scx: 0x00,
            ly: 0x00,
            lyc: 0x00,
            bgp: 0xFC,
            wy: 0x00,
            wx: 0x00,
            obj_palette_read_policy: DmgObjPaletteReadPolicy::ReadAsFfUntilWritten,
        });
        ppu.ly = 1;
        ppu.lcd_restart_phase = PpuLcdRestartPhase::Inactive;
        ppu.blank_frame_active = false;

        for (oam_dma_active, line_dot, expected_mode) in [
            (false, MODE2_DOTS / 2, 2),
            (true, MODE2_DOTS / 2, 0),
            (true, MODE2_DOTS + 2, 3),
        ] {
            ppu.runtime.stat_state.oam_dma_active = oam_dma_active;
            ppu.line_dot = line_dot;
            assert_eq!(
                ppu.read_register_with_source(0xFF41, PpuRegisterReadSource::CpuBusOperation)
                    & 0x03,
                expected_mode,
                "{console_model:?} dma={oam_dma_active} dot={line_dot}"
            );
        }
    }
}
