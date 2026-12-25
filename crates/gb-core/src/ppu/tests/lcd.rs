use super::*;

fn lcd_startup_state(lcdc: u8, stat: u8, ly: u8, lyc: u8, bgp: u8) -> PpuStartupState {
    PpuStartupState {
        lcdc,
        stat,
        scy: 0x00,
        scx: 0x00,
        ly,
        lyc,
        bgp,
        wy: 0x00,
        wx: 0x00,
        obj_palette_read_policy: DmgObjPaletteReadPolicy::ReadAsFfUntilWritten,
    }
}

fn dmg_lcd_rig(lcdc: u8, stat: u8, ly: u8, lyc: u8, bgp: u8) -> PpuTestRig {
    PpuTestRig::dmg().with_startup_state(lcd_startup_state(lcdc, stat, ly, lyc, bgp))
}

fn cgb_lcd_rig(lcdc: u8, stat: u8, ly: u8, lyc: u8, bgp: u8) -> PpuTestRig {
    PpuTestRig::with_model(ConsoleModel::GameBoyColor)
        .with_startup_state(lcd_startup_state(lcdc, stat, ly, lyc, bgp))
}

#[test]
fn startup_state_seeds_the_lcd_registers() {
    let ppu = dmg_lcd_rig(0x91, 0x08, 0x00, 0x00, 0xFC);

    assert_eq!(ppu.read_register(0xFF46), 0xFF);
    assert_eq!(ppu.read_register(0xFF40), 0x91);
    assert_eq!(ppu.read_register(0xFF41), 0x8E);
    assert_eq!(ppu.read_register(0xFF42), 0x00);
    assert_eq!(ppu.read_register(0xFF43), 0x00);
    assert_eq!(ppu.read_register(0xFF44), 0x00);
    assert_eq!(ppu.read_register(0xFF45), 0x00);
    assert_eq!(ppu.read_register(0xFF47), 0xFC);
    assert_eq!(ppu.read_register(0xFF4A), 0x00);
    assert_eq!(ppu.read_register(0xFF4B), 0x00);
    assert_eq!(ppu.snapshot().lcd_state, PpuLcdState::Enabled);
    assert_eq!(
        ppu.snapshot().visible_output,
        PpuVisibleOutputState::Driving
    );
    assert_eq!(ppu.snapshot().line_dot, 0);
    assert_eq!(
        ppu.bus_state(),
        PpuBusState::lcd_enabled(PpuAccessMode::OamScan)
    );
}

#[test]
fn startup_state_takes_the_mode_from_the_raster_and_not_from_the_stat_mode_bits() {
    for (ly, expected) in [
        (0x00, PpuAccessMode::OamScan),
        (0x90, PpuAccessMode::VBlank),
    ] {
        for stat_mode in 0..=3 {
            let ppu = dmg_lcd_rig(0x91, stat_mode, ly, 0x00, 0xFC);

            assert_eq!(ppu.snapshot().mode, expected, "LY {ly}, STAT {stat_mode}");
            assert_eq!((ppu.snapshot().line_dot, ppu.snapshot().mode_dot), (0, 0));
        }
    }
}

#[test]
fn tick_advances_the_raster_through_the_baseline_visible_line_modes() {
    let mut ppu = dmg_lcd_rig(0x80, 0x82, 0x00, 0x00, 0x00);
    ppu.tick_n(79);

    assert_eq!(ppu.snapshot().mode, PpuAccessMode::OamScan);
    assert_eq!(ppu.snapshot().line_dot, 79);
    assert_eq!(ppu.snapshot().mode_dot, 79);

    ppu.tick();
    assert_eq!(ppu.snapshot().mode, PpuAccessMode::Drawing);
    assert_eq!(ppu.snapshot().line_dot, 80);
    assert_eq!(ppu.snapshot().mode_dot, 0);

    ppu.tick_n(171);

    assert_eq!(ppu.snapshot().mode, PpuAccessMode::Drawing);
    assert_eq!(ppu.snapshot().line_dot, 251);
    assert_eq!(ppu.snapshot().mode_dot, 171);

    ppu.tick();
    assert_eq!(ppu.snapshot().mode, PpuAccessMode::HBlank);
    assert_eq!(ppu.snapshot().line_dot, 252);
    assert_eq!(ppu.snapshot().mode_dot, 0);

    ppu.tick_n(204);

    assert_eq!(ppu.snapshot().ly, 1);
    assert_eq!(ppu.snapshot().line_dot, 0);
    assert_eq!(ppu.snapshot().mode, PpuAccessMode::OamScan);
    assert_eq!(ppu.snapshot().mode_dot, 0);
}

#[test]
fn lcd_disabled_state_freezes_the_raster_and_forces_blank_output() {
    let mut ppu = dmg_lcd_rig(0x80, 0x82, 0x44, 0x12, 0xFC);
    ppu.tick_n(32);

    ppu.write_register(0xFF40, 0x00);

    let snapshot = ppu.snapshot();
    assert_eq!(snapshot.lcd_state, PpuLcdState::Disabled);
    assert_eq!(snapshot.visible_output, PpuVisibleOutputState::ForcedBlank);
    assert!(!snapshot.blank_frame_active);
    assert_eq!(snapshot.ly, 0x00);
    assert_eq!(snapshot.line_dot, 0);
    assert_eq!(snapshot.mode, PpuAccessMode::HBlank);
    assert_eq!(ppu.bus_state(), PpuBusState::lcd_disabled());
}

#[test]
fn cgb_system_stop_in_mode3_preserves_visible_framebuffer() {
    let mut ppu = cgb_lcd_rig(0x91, 0x82, 0x00, 0x00, 0xFC);
    ppu.tick_n(80);

    assert_eq!(ppu.snapshot().mode, PpuAccessMode::Drawing);

    ppu.framebuffer.fill(0);
    ppu.framebuffer[0] = 3;
    ppu.framebuffer[17] = 1;

    ppu.set_system_stop_active(true);

    assert_eq!(
        ppu.snapshot().visible_output,
        PpuVisibleOutputState::Driving
    );
    assert_eq!(ppu.framebuffer[0], 3);
    assert_eq!(ppu.framebuffer[17], 1);
}

#[test]
fn cgb_system_stop_outside_mode3_draws_black_rows_until_the_cpu_wakes() {
    // LCDC.0 is clear, so the rows that the PPU can color are white.
    let mut ppu = cgb_lcd_rig(0x90, 0x81, 0x90, 0x00, 0xFC);
    assert_eq!(ppu.snapshot().mode, PpuAccessMode::VBlank);

    ppu.framebuffer.fill(1);
    ppu.set_system_stop_active(true);

    assert_eq!(
        ppu.snapshot().visible_output,
        PpuVisibleOutputState::Driving
    );
    assert!(
        ppu.framebuffer.iter().all(|&shade| shade == 1),
        "the panel keeps its rows until the PPU sends new ones"
    );

    // The rest of VBlank and the first eight rows.
    ppu.tick_n((10 + 8) * 456);
    let (black_rows, old_rows) = ppu.framebuffer.split_at(8 * SCREEN_WIDTH);
    assert!(black_rows.iter().all(|&shade| shade == 3));
    assert!(old_rows.iter().all(|&shade| shade == 1));
    assert!(
        ppu.framebuffer_rgb555[..8 * SCREEN_WIDTH]
            .iter()
            .all(|&color| color == 0x0000)
    );

    ppu.set_system_stop_active(false);
    ppu.tick_n(456);
    assert!(
        ppu.framebuffer[8 * SCREEN_WIDTH..9 * SCREEN_WIDTH]
            .iter()
            .all(|&shade| shade != 3)
    );
}

#[test]
fn dmg_system_stop_in_mode3_still_forces_white_framebuffer() {
    let mut ppu = dmg_lcd_rig(0x91, 0x82, 0x00, 0x00, 0xFC);
    ppu.tick_n(80);

    assert_eq!(ppu.snapshot().mode, PpuAccessMode::Drawing);

    ppu.framebuffer.fill(3);
    ppu.set_system_stop_active(true);

    assert_eq!(
        ppu.snapshot().visible_output,
        PpuVisibleOutputState::ForcedBlank
    );
    assert!(ppu.framebuffer.iter().all(|&shade| shade == 0));
}

#[test]
fn lcd_disabled_mmio_writes_refresh_visible_and_pipeline_latches_immediately() {
    let mut ppu = dmg_lcd_rig(0x00, 0x80, 0x00, 0x00, 0xFC);

    ppu.visible_registers = PpuVisibleRegisters {
        lcdc: 0x91,
        scy: 0x11,
        scx: 0x22,
        bgp: 0xE4,
        obp0: None,
        obp1: None,
        wy: 0x33,
        wx: 0x44,
    };
    ppu.pipeline_registers = ppu.visible_registers;

    ppu.write_register_with_source(0xFF42, 0x12, PpuRegisterWriteSource::CpuMmioCommit);
    ppu.write_register_with_source(0xFF43, 0x34, PpuRegisterWriteSource::CpuMmioCommit);
    ppu.write_register_with_source(0xFF47, 0x1B, PpuRegisterWriteSource::CpuMmioCommit);
    ppu.write_register_with_source(0xFF4A, 0x56, PpuRegisterWriteSource::CpuMmioCommit);
    ppu.write_register_with_source(0xFF4B, 0x78, PpuRegisterWriteSource::CpuMmioCommit);

    assert_eq!(ppu.scy, 0x12);
    assert_eq!(ppu.scx, 0x34);
    assert_eq!(ppu.bgp, 0x1B);
    assert_eq!(ppu.wy, 0x56);
    assert_eq!(ppu.wx, 0x78);

    assert_eq!(ppu.visible_registers.scy, 0x12);
    assert_eq!(ppu.visible_registers.scx, 0x34);
    assert_eq!(ppu.visible_registers.bgp, 0x1B);
    assert_eq!(ppu.visible_registers.wy, 0x56);
    assert_eq!(ppu.visible_registers.wx, 0x78);

    assert_eq!(ppu.pipeline_registers.scy, 0x12);
    assert_eq!(ppu.pipeline_registers.scx, 0x34);
    assert_eq!(ppu.pipeline_registers.bgp, 0x1B);
    assert_eq!(ppu.pipeline_registers.wy, 0x56);
    assert_eq!(ppu.pipeline_registers.wx, 0x78);
}

#[test]
fn lcd_disable_resets_the_live_pipeline_and_reenable_starts_with_mode0_readback() {
    let mut ppu = dmg_lcd_rig(0x82, 0x82, 0x00, 0x00, 0x00);
    ppu.write_oam_entry(0, 16, 8, 0);
    ppu.write_bg_tile_row(0, 0, 0x00, 0xFF);
    ppu.tick_n(100);

    let drawing = ppu.snapshot();
    assert_eq!(drawing.mode, PpuAccessMode::Drawing);
    assert!(!drawing.bg_fifo_pixels.is_empty());

    ppu.write_register(0xFF40, 0x00);

    let disabled = ppu.snapshot();
    assert_eq!(disabled.lcd_state, PpuLcdState::Disabled);
    assert_eq!(disabled.visible_output, PpuVisibleOutputState::ForcedBlank);
    assert!(!disabled.blank_frame_active);
    assert_eq!(disabled.ly, 0);
    assert_eq!(disabled.line_dot, 0);
    assert!(disabled.bg_fifo_pixels.is_empty());
    assert!(disabled.obj_fifo_pixels.is_empty());
    assert!(disabled.selected_sprites.is_empty());
    assert_eq!(disabled.mode2_scanned_entries, 0);
    assert_eq!(disabled.window_line_counter, 0);

    ppu.write_register(0xFF40, 0x82);

    let reenabled = ppu.snapshot();
    assert_eq!(reenabled.lcd_state, PpuLcdState::Enabled);
    assert_eq!(reenabled.mode, PpuAccessMode::HBlank);
    assert_eq!(reenabled.visible_output, PpuVisibleOutputState::ForcedBlank);
    assert!(reenabled.blank_frame_active);
    assert_eq!(reenabled.ly, 0);
    assert_eq!(reenabled.line_dot, LCD_REENABLE_INITIAL_LINE_DOT);
    assert_eq!(reenabled.mode_dot, 0);
    assert!(reenabled.bg_fifo_pixels.is_empty());
    assert!(reenabled.obj_fifo_pixels.is_empty());
    assert!(reenabled.selected_sprites.is_empty());
    assert_eq!(reenabled.mode2_scanned_entries, 0);
}

#[test]
fn lcd_reenable_first_line_skips_mode2_and_enters_mode3_late() {
    let mut ppu = dmg_lcd_rig(0x00, 0x80, 0x00, 0x00, 0x00);

    ppu.write_register(0xFF40, 0x82);

    let restart = ppu.snapshot();
    assert_eq!(restart.mode, PpuAccessMode::HBlank);
    assert_eq!(restart.line_dot, LCD_REENABLE_INITIAL_LINE_DOT);
    assert_eq!(restart.mode_dot, 0);
    assert_eq!(restart.mode2_scanned_entries, 0);

    ppu.tick_n(u64::from(MODE2_DOTS - 1 - LCD_REENABLE_INITIAL_LINE_DOT));

    let line0_mode0_tail = ppu.snapshot();
    assert_eq!(line0_mode0_tail.line_dot, MODE2_DOTS - 1);
    assert_eq!(line0_mode0_tail.mode, PpuAccessMode::HBlank);
    assert_eq!(
        line0_mode0_tail.mode_dot,
        MODE2_DOTS - 1 - LCD_REENABLE_INITIAL_LINE_DOT
    );
    assert_eq!(line0_mode0_tail.mode2_scanned_entries, 0);

    ppu.tick();

    let first_mode3_dot = ppu.snapshot();
    assert_eq!(first_mode3_dot.line_dot, MODE2_DOTS);
    assert_eq!(first_mode3_dot.mode, PpuAccessMode::Drawing);
    assert_eq!(first_mode3_dot.mode_dot, 0);
    assert_eq!(first_mode3_dot.mode2_scanned_entries, 0);

    while !(ppu.snapshot().ly == 1 && ppu.snapshot().line_dot == 2) {
        assert!(ppu.t_cycle < 2 * DOTS_PER_SCANLINE as u64);
        ppu.tick();
    }

    let first_normal_mode2_dot = ppu.snapshot();
    assert_eq!(first_normal_mode2_dot.mode, PpuAccessMode::OamScan);
    assert_eq!(first_normal_mode2_dot.mode_dot, 2);
    assert_eq!(first_normal_mode2_dot.mode2_scanned_entries, 1);
}

#[test]
fn lcd_off_retains_the_lyc_bit_and_ignores_lyc_writes_until_lcd_restarts() {
    let mut ppu = dmg_lcd_rig(0x80, 0x40, 0x90, 0x90, 0x00);

    ppu.write_register(0xFF40, 0x00);
    assert_eq!(ppu.read_register(0xFF41), 0xC4);
    assert!(drain_ppu_interrupts(&mut ppu).is_empty());

    ppu.write_register(0xFF45, 0x01);
    assert_eq!(ppu.read_register(0xFF41), 0xC4);
    assert!(drain_ppu_interrupts(&mut ppu).is_empty());

    ppu.write_register(0xFF40, 0x80);
    assert_eq!(ppu.read_register(0xFF41), 0xC0);
    assert!(drain_ppu_interrupts(&mut ppu).is_empty());
}

#[test]
fn lcd_reenable_requests_lcd_stat_only_when_the_retained_lyc_result_rises() {
    let mut unchanged_true = dmg_lcd_rig(0x80, 0x40, 0x90, 0x90, 0x00);

    unchanged_true.write_register(0xFF40, 0x00);
    unchanged_true.write_register(0xFF45, 0x00);
    drain_ppu_interrupts(&mut unchanged_true);

    unchanged_true.write_register(0xFF40, 0x80);

    assert_eq!(unchanged_true.read_register(0xFF41), 0xC4);
    assert!(drain_ppu_interrupts(&mut unchanged_true).is_empty());

    let mut rising = dmg_lcd_rig(0x80, 0x40, 0x90, 0x00, 0x00);

    rising.write_register(0xFF40, 0x00);
    assert_eq!(rising.read_register(0xFF41), 0xC0);
    drain_ppu_interrupts(&mut rising);

    rising.write_register(0xFF40, 0x80);

    assert_eq!(rising.read_register(0xFF41), 0xC4);
    assert_eq!(
        drain_ppu_interrupts(&mut rising),
        vec![InterruptSource::LcdStat]
    );
}

#[test]
fn lcd_disable_preserves_pending_vblank_from_the_same_t_cycle() {
    let mut ppu = dmg_lcd_rig(0x80, 0x80, 143, 0x00, 0x00);
    ppu.line_dot = DOTS_PER_SCANLINE - 1;

    ppu.tick();
    assert_eq!(ppu.snapshot().ly, 144);
    assert_eq!(ppu.snapshot().mode, PpuAccessMode::VBlank);

    ppu.write_register(0xFF40, 0x00);

    assert_eq!(ppu.snapshot().lcd_state, PpuLcdState::Disabled);
    assert_eq!(
        drain_ppu_interrupts(&mut ppu),
        vec![InterruptSource::VBlank]
    );
}

#[test]
fn lcd_disable_preserves_pending_lcd_stat_requests() {
    let mut ppu = dmg_lcd_rig(0x80, 0x80, 0x00, 0x00, 0x00);

    ppu.queue_interrupt_request(InterruptSource::LcdStat);
    ppu.write_register(0xFF40, 0x00);

    assert_eq!(ppu.snapshot().lcd_state, PpuLcdState::Disabled);
    assert_eq!(
        drain_ppu_interrupts(&mut ppu),
        vec![InterruptSource::LcdStat]
    );
}

#[test]
fn first_frame_after_lcd_reenable_stays_visibly_blank_while_the_raster_runs() {
    let mut ppu = dmg_lcd_rig(0x00, 0x80, 0x00, 0x00, 0x00);
    ppu.write_bg_tile_row(0, 0, 0x00, 0xFF);
    ppu.write_bg_tilemap_entry(0, 0, 0);
    ppu.write_register(0xFF40, 0x91);

    while ppu.snapshot().mode == PpuAccessMode::HBlank {
        assert!(ppu.t_cycle < DOTS_PER_SCANLINE as u64);
        ppu.tick();
    }

    ppu.advance_until_hblank();
    let first_blank_line = ppu.snapshot();
    assert_eq!(
        first_blank_line.visible_output,
        PpuVisibleOutputState::ForcedBlank
    );
    assert!(first_blank_line.blank_frame_active);
    assert_eq!(first_blank_line.visible_pixels_output, 160);
    assert_eq!(&first_blank_line.current_scanline_pixels[..8], &[0; 8]);

    ppu.advance_until_next_frame_start();
    let second_frame_start = ppu.snapshot();
    assert_eq!(second_frame_start.ly, 0);
    assert_eq!(second_frame_start.line_dot, 0);
    assert_eq!(
        second_frame_start.visible_output,
        PpuVisibleOutputState::Driving
    );
    assert!(!second_frame_start.blank_frame_active);

    ppu.advance_until_hblank();
    let visible_line = ppu.snapshot();
    assert_eq!(visible_line.visible_output, PpuVisibleOutputState::Driving);
    assert_eq!(&visible_line.current_scanline_pixels[..8], &[2; 8]);
}

#[test]
fn lcd_enable_takes_effect_one_dot_later_at_double_speed() {
    for (double_speed, delay_t_cycles) in [
        (false, CPU_LCDC_ENABLE_EFFECT_DELAY_T_CYCLES),
        (true, DOUBLE_SPEED_CPU_LCDC_ENABLE_EFFECT_DELAY_T_CYCLES),
    ] {
        let mut ppu = cgb_lcd_rig(0x11, 0x00, 0x00, 0x00, 0xFC);
        ppu.set_cpu_double_speed(double_speed);
        ppu.write_register_with_source(0xFF40, 0x91, PpuRegisterWriteSource::CpuMmioCommit);

        ppu.tick_n(u64::from(delay_t_cycles) - 1);
        assert!(!ppu.is_lcd_enabled(), "double_speed={double_speed}");

        ppu.tick();
        assert!(ppu.is_lcd_enabled(), "double_speed={double_speed}");
    }
}

#[test]
fn the_vblank_shortcut_agrees_with_the_access_mode_on_every_dot() {
    const FRAME_DOTS: u32 = 154 * 456;

    for model in [ConsoleModel::GameBoy, ConsoleModel::GameBoyColor] {
        let mut ppu = PpuTestRig::with_model(model);
        let mut vblank_dots = 0;
        // The LCD enable at the start covers the shortened first line, and the disable in the middle of VBlank covers the LCD-off answer.
        ppu.write_register(0xFF40, 0x91);
        for dot in 0..3 * FRAME_DOTS {
            if dot == FRAME_DOTS + 146 * 456 {
                ppu.write_register(0xFF40, 0x11);
            } else if dot == FRAME_DOTS + 150 * 456 {
                ppu.write_register(0xFF40, 0x91);
            }
            let in_vblank = ppu.current_access_mode() == PpuAccessMode::VBlank;
            assert_eq!(
                ppu.current_access_mode_is_vblank(),
                in_vblank,
                "{model:?} line {} dot {}",
                ppu.ly,
                ppu.line_dot
            );
            vblank_dots += u32::from(in_vblank);
            ppu.tick();
        }
        assert!(vblank_dots > FRAME_DOTS / 154);
    }
}

const PANEL_TEST_COLOR: u16 = 0x001F;

/// A CGB rig whose whole screen shows one color, at the start of a frame.
fn cgb_panel_rig() -> PpuTestRig {
    let mut ppu = cgb_lcd_rig(0x91, 0x82, 0x00, 0x00, 0xFC);
    write_lcdc(&mut ppu, 0x11);
    ppu.write_register(0xFF68, 0x80);
    let [low, high] = PANEL_TEST_COLOR.to_le_bytes();
    ppu.write_register(0xFF69, low);
    ppu.write_register(0xFF69, high);
    write_lcdc(&mut ppu, 0x91);
    // The first frame is blank, and the image of the second one is complete.
    for _ in 0..2 {
        ppu.tick_n(DOTS_PER_SCANLINE as u64);
        ppu.advance_until_next_frame_start();
    }
    assert_eq!(panel_pixels_per_row(&ppu), [160; 144]);
    ppu
}

fn write_lcdc(ppu: &mut PpuTestRig, value: u8) {
    ppu.write_register_with_source(0xFF40, value, PpuRegisterWriteSource::CpuMmioCommit);
}

fn panel_pixels_per_row(ppu: &Ppu) -> [usize; 144] {
    std::array::from_fn(|row| {
        ppu.framebuffer_rgb555[row * SCREEN_WIDTH..][..SCREEN_WIDTH]
            .iter()
            .filter(|&&color| color == PANEL_TEST_COLOR)
            .count()
    })
}

#[test]
fn cgb_lcd_disable_keeps_the_rows_above_and_clears_the_rest_one_by_one() {
    let mut ppu = cgb_panel_rig();
    ppu.tick_n(42 * 456 + 200);
    let output = usize::from(ppu.bg_pipeline_state.visible_pixels_output);
    write_lcdc(&mut ppu, 0x11);

    let mut expected = [160; 144];
    expected[42] = output - PALETTE_WRITE_LEAD_DOTS;
    assert_eq!(panel_pixels_per_row(&ppu), expected);

    ppu.tick_n(3 * 456);
    expected[43..46].fill(0);
    assert_eq!(panel_pixels_per_row(&ppu), expected);

    ppu.tick_n(98 * 456);
    expected[46..].fill(0);
    assert_eq!(panel_pixels_per_row(&ppu), expected);

    ppu.tick_n(148 * 456);
    assert_eq!(panel_pixels_per_row(&ppu), [0; 144]);
}

#[test]
fn cgb_lcd_enable_before_the_panel_ends_its_frame_repeats_the_image() {
    for (model, off_dots, image_stays) in [
        (ConsoleModel::GameBoyColor, 3 * 456, true),
        (ConsoleModel::GameBoyColor, 4 * 456 + 4, false),
        (ConsoleModel::GameBoyAdvance, 6 * 456, true),
        (ConsoleModel::GameBoyAdvance, 7 * 456, false),
    ] {
        let mut ppu = cgb_panel_rig();
        ppu.console_model = model;
        ppu.tick_n(144 * 456);
        write_lcdc(&mut ppu, 0x11);
        ppu.tick_n(off_dots);
        write_lcdc(&mut ppu, 0x91);
        ppu.tick_n(144 * 456);

        assert!(ppu.is_blank_frame_active());
        let expected = if image_stays { 160 } else { 0 };
        assert_eq!(panel_pixels_per_row(&ppu), [expected; 144], "{model:?}");

        ppu.advance_until_next_frame_start();
        ppu.tick_n(144 * 456);
        assert_eq!(panel_pixels_per_row(&ppu), [160; 144], "{model:?}");
    }
}

#[test]
fn cgb_lcd_toggles_faster_than_the_row_clock_hold_the_panel_on_one_row() {
    for (period, cleared_rows) in [(252, 1), (256, 60)] {
        let mut ppu = cgb_panel_rig();
        ppu.tick_n(50 * 456 + 10);
        write_lcdc(&mut ppu, 0x11);
        for _ in 0..60 {
            ppu.tick_n(period - 40);
            write_lcdc(&mut ppu, 0x91);
            ppu.tick_n(40);
            write_lcdc(&mut ppu, 0x11);
        }

        let mut expected = [160; 144];
        expected[50..=50 + cleared_rows].fill(0);
        assert_eq!(panel_pixels_per_row(&ppu), expected, "{period}");
    }
}
