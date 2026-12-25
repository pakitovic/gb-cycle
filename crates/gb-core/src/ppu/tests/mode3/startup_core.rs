use super::super::*;

#[test]
fn visible_mode3_registers_lag_enabled_writes_until_the_next_t_cycle() {
    let mut ppu = PpuTestRig::dmg();

    ppu.apply_startup_state(PpuStartupState {
        lcdc: 0x80,
        stat: 0x82,
        scy: 0x00,
        scx: 0x00,
        ly: 0x00,
        lyc: 0x00,
        bgp: 0xFC,
        wy: 0x00,
        wx: 0x00,
        obj_palette_read_policy: DmgObjPaletteReadPolicy::ReadAsFfUntilWritten,
    });

    ppu.tick_n(80);

    let before = ppu.snapshot();
    assert_eq!(before.mode, PpuAccessMode::Drawing);
    assert_eq!(before.visible_lcdc, 0x80);
    assert_eq!(before.visible_scy, 0x00);
    assert_eq!(before.visible_scx, 0x00);
    assert_eq!(before.visible_bgp, 0xFC);
    assert_eq!(before.visible_wy, 0x00);
    assert_eq!(before.visible_wx, 0x00);

    ppu.write_register(0xFF40, 0x91);
    ppu.write_register(0xFF42, 0x12);
    ppu.write_register(0xFF43, 0x34);
    ppu.write_register(0xFF47, 0x1B);
    ppu.write_register(0xFF4A, 0x56);
    ppu.write_register(0xFF4B, 0x78);

    let pending = ppu.snapshot();
    assert_eq!(pending.lcdc, 0x91);
    assert_eq!(pending.scy, 0x12);
    assert_eq!(pending.scx, 0x34);
    assert_eq!(pending.bgp, 0x1B);
    assert_eq!(pending.wy, 0x56);
    assert_eq!(pending.wx, 0x78);
    assert_eq!(pending.visible_lcdc, 0x80);
    assert_eq!(pending.visible_scy, 0x00);
    assert_eq!(pending.visible_scx, 0x00);
    assert_eq!(pending.visible_bgp, 0xFC);
    assert_eq!(pending.visible_wy, 0x00);
    assert_eq!(pending.visible_wx, 0x00);

    ppu.tick();

    let after = ppu.snapshot();
    assert_eq!(after.visible_lcdc, 0x91);
    assert_eq!(after.visible_scy, 0x12);
    assert_eq!(after.visible_scx, 0x34);
    assert_eq!(after.visible_bgp, 0x1B);
    assert_eq!(after.visible_wy, 0x56);
    assert_eq!(after.visible_wx, 0x78);
}

#[test]
fn mode3_initial_scx_capture_uses_the_visible_scx_after_startup_dummy_dots() {
    let mut ppu = PpuTestRig::dmg();

    ppu.apply_startup_state(PpuStartupState {
        lcdc: 0x91,
        stat: 0x82,
        scy: 0x00,
        scx: 0x00,
        ly: 0x00,
        lyc: 0x00,
        bgp: 0xFC,
        wy: 0x00,
        wx: 0x00,
        obj_palette_read_policy: DmgObjPaletteReadPolicy::ReadAsFfUntilWritten,
    });

    ppu.tick_n(80);
    assert_eq!(ppu.snapshot().line_dot, 80);
    assert!(ppu.bg_pipeline_state.initial_scx_capture_pending);
    assert_eq!(ppu.bg_pipeline_state.initial_scx_discard, 0);
    assert_eq!(ppu.bg_pipeline_state.scx_discard_remaining, 0);
    assert_eq!(ppu.bg_pipeline_state.mode0_start_dot, MODE0_START_DOT);

    ppu.tick_n(2);
    assert_eq!(ppu.snapshot().line_dot, 82);
    assert_eq!(ppu.snapshot().visible_scx, 0x00);
    ppu.write_register(0xFF43, 0x05);
    assert_eq!(ppu.bg_pipeline_state.mode0_start_dot, MODE0_START_DOT);

    ppu.tick();
    assert_eq!(ppu.snapshot().line_dot, 83);
    assert_eq!(ppu.snapshot().visible_scx, 0x05);
    assert!(!ppu.bg_pipeline_state.initial_scx_capture_pending);
    assert_eq!(ppu.bg_pipeline_state.initial_scx_discard, 0x05);
    assert_eq!(ppu.bg_pipeline_state.scx_discard_remaining, 0x05);
    assert_eq!(ppu.bg_pipeline_state.mode0_start_dot, MODE0_START_DOT + 5);
}

#[test]
fn cpu_mmio_scx_write_during_fine_scroll_compare_retunes_the_current_line_discard_budget() {
    let mut ppu = PpuTestRig::dmg();

    ppu.apply_startup_state(PpuStartupState {
        lcdc: 0x91,
        stat: 0x82,
        scy: 0x00,
        scx: 0x00,
        ly: 0x00,
        lyc: 0x00,
        bgp: 0xFC,
        wy: 0x00,
        wx: 0x00,
        obj_palette_read_policy: DmgObjPaletteReadPolicy::ReadAsFfUntilWritten,
    });

    ppu.tick_n(84);

    let before = ppu.snapshot();
    assert_eq!(before.mode, PpuAccessMode::Drawing);
    assert_eq!(before.visible_scx, 0x00);
    assert_eq!(before.bg_current_transfer_x, 1);
    assert_eq!(before.visible_pixels_output, 0);
    assert_eq!(before.mode0_start_dot, MODE0_START_DOT);

    ppu.write_register_with_source(0xFF43, 0x02, PpuRegisterWriteSource::CpuMmioCommit);

    let pending = ppu.snapshot();
    assert_eq!(pending.visible_scx, 0x00);
    assert_eq!(pending.mode0_start_dot, MODE0_START_DOT);
    assert_eq!(pending.scx_discard_remaining, 0);

    ppu.tick();

    let after = ppu.snapshot();
    assert_eq!(after.line_dot, 85);
    assert_eq!(after.visible_scx, 0x02);
    assert_eq!(after.bg_current_transfer_x, 0);
    assert_eq!(after.visible_pixels_output, 0);
    assert_eq!(after.mode0_start_dot, MODE0_START_DOT + 2);
    assert_eq!(after.scx_discard_remaining, 0);
}

#[test]
fn cgb_scx_write_during_fine_scroll_compare_retunes_the_current_line_discard_budget() {
    for operating_mode in [
        crate::model::OperatingMode::Cgb,
        crate::model::OperatingMode::GbCompatible,
        crate::model::OperatingMode::CgbDmgExt,
    ] {
        let mut ppu = PpuTestRig::with_model(ConsoleModel::GameBoyColor);
        ppu.apply_operating_mode_state(operating_mode);
        ppu.apply_startup_state(PpuStartupState {
            lcdc: 0x91,
            stat: 0x82,
            scy: 0x00,
            scx: 0x00,
            ly: 0x00,
            lyc: 0x00,
            bgp: 0xFC,
            wy: 0x00,
            wx: 0x00,
            obj_palette_read_policy: DmgObjPaletteReadPolicy::ReadAsFfUntilWritten,
        });

        ppu.tick_n(84);
        ppu.write_register_with_source(0xFF43, 0x02, PpuRegisterWriteSource::CpuMmioCommit);
        ppu.tick();

        let after = ppu.snapshot();
        assert_eq!(after.line_dot, 85, "{operating_mode:?}");
        assert_eq!(after.visible_scx, 0x02, "{operating_mode:?}");
        assert_eq!(after.bg_current_transfer_x, 0, "{operating_mode:?}");
        assert_eq!(
            after.mode0_start_dot,
            MODE0_START_DOT + 2,
            "{operating_mode:?}"
        );
        assert_eq!(after.scx_discard_remaining, 0, "{operating_mode:?}");
    }
}

#[test]
fn cpu_mmio_scx_write_after_fine_scroll_compare_does_not_retune_the_current_line_discard_budget() {
    let mut ppu = PpuTestRig::dmg();

    ppu.apply_startup_state(PpuStartupState {
        lcdc: 0x91,
        stat: 0x82,
        scy: 0x00,
        scx: 0x00,
        ly: 0x00,
        lyc: 0x00,
        bgp: 0xFC,
        wy: 0x00,
        wx: 0x00,
        obj_palette_read_policy: DmgObjPaletteReadPolicy::ReadAsFfUntilWritten,
    });

    ppu.tick_n(88);

    let before = ppu.snapshot();
    assert_eq!(before.mode, PpuAccessMode::Drawing);
    assert_eq!(before.visible_scx, 0x00);
    assert_eq!(before.bg_current_transfer_x, 5);
    assert_eq!(before.visible_pixels_output, 0);
    assert_eq!(before.mode0_start_dot, MODE0_START_DOT);

    ppu.write_register_with_source(0xFF43, 0x02, PpuRegisterWriteSource::CpuMmioCommit);
    ppu.tick();

    let after = ppu.snapshot();
    assert_eq!(after.line_dot, 89);
    assert_eq!(after.visible_scx, 0x02);
    assert_eq!(after.bg_current_transfer_x, 6);
    assert_eq!(after.visible_pixels_output, 0);
    assert_eq!(after.mode0_start_dot, MODE0_START_DOT);
    assert_eq!(after.scx_discard_remaining, 0);
}

#[test]
fn the_first_tile_is_fetched_from_dot_84_while_one_tile_of_junk_leaves_the_fifo() {
    let mut ppu = PpuTestRig::dmg();
    ppu.write_bg_tile_row(0, 0, 0x55, 0x33);
    ppu.apply_startup_state(PpuStartupState {
        lcdc: 0x91,
        stat: 0x82,
        scy: 0x00,
        scx: 0x00,
        ly: 0x00,
        lyc: 0x00,
        bgp: 0x00,
        wy: 0x00,
        wx: 0x00,
        obj_palette_read_policy: DmgObjPaletteReadPolicy::ReadAsFfUntilWritten,
    });

    ppu.tick_n(83);
    let waiting = ppu.snapshot();
    assert_eq!(waiting.mode, PpuAccessMode::Drawing);
    assert_eq!(waiting.bg_fetcher_stage, PpuBgFetcherStage::TileIndex);
    assert_eq!(waiting.bg_fetcher_stage_dot, 0);
    assert_eq!(waiting.bg_fifo_pixels, vec![0; 8]);

    for (line_dot, stage, stage_dot, fifo_len) in [
        (84, PpuBgFetcherStage::TileIndex, 1, 7),
        (85, PpuBgFetcherStage::TileDataLow, 0, 6),
        (87, PpuBgFetcherStage::TileDataHigh, 0, 4),
        (89, PpuBgFetcherStage::Push, 0, 2),
    ] {
        while ppu.line_dot < line_dot {
            ppu.tick();
        }
        let snapshot = ppu.snapshot();
        assert_eq!(
            (
                snapshot.bg_fetcher_stage,
                snapshot.bg_fetcher_stage_dot,
                snapshot.bg_fifo_pixels.len()
            ),
            (stage, stage_dot, fifo_len),
            "dot {line_dot}"
        );
    }

    ppu.tick_n(3);
    let first_visible = ppu.snapshot();
    assert_eq!(first_visible.line_dot, 92);
    assert_eq!(first_visible.visible_pixels_output, 1);
    assert_eq!(first_visible.bg_fifo_pixels, vec![1, 2, 3, 0, 1, 2, 3]);
}

#[test]
fn mode3_startup_fetches_the_first_three_visible_background_tiles_in_order() {
    let mut ppu = PpuTestRig::dmg();

    ppu.write_bg_tile_row(0, 0, 0x00, 0x00);
    ppu.write_bg_tile_row(1, 0, 0xFF, 0x00);
    ppu.write_bg_tile_row(2, 0, 0x00, 0xFF);
    ppu.write_bg_tilemap_entry(0, 0, 0);
    ppu.write_bg_tilemap_entry(1, 0, 1);
    ppu.write_bg_tilemap_entry(2, 0, 2);

    ppu.apply_startup_state(PpuStartupState {
        lcdc: 0x91,
        stat: 0x82,
        scy: 0x00,
        scx: 0x00,
        ly: 0x00,
        lyc: 0x00,
        bgp: 0x00,
        wy: 0x00,
        wx: 0x00,
        obj_palette_read_policy: DmgObjPaletteReadPolicy::ReadAsFfUntilWritten,
    });

    while ppu.snapshot().visible_pixels_output != 24 {
        assert!(ppu.t_cycle < 140);
        ppu.tick();
    }

    let snapshot = ppu.snapshot();
    assert_eq!(snapshot.visible_pixels_output, 24);
    assert_eq!(snapshot.current_scanline_pixels[..8], [0; 8]);
    assert_eq!(snapshot.current_scanline_pixels[8..16], [1; 8]);
    assert_eq!(snapshot.current_scanline_pixels[16..24], [2; 8]);
}

#[test]
fn mode3_startup_scx_low_bits_shift_the_first_visible_background_pixels() {
    fn patterned_startup(scx: u8) -> PpuTestRig {
        let mut ppu = PpuTestRig::dmg();
        ppu.write_bg_tile_row(0, 0, 0x55, 0x33);
        for tile_x in 0..32 {
            ppu.write_bg_tilemap_entry(tile_x, 0, 0);
        }
        ppu.apply_startup_state(PpuStartupState {
            lcdc: 0x91,
            stat: 0x82,
            scy: 0x00,
            scx,
            ly: 0x00,
            lyc: 0x00,
            bgp: 0x00,
            wy: 0x00,
            wx: 0x00,
            obj_palette_read_policy: DmgObjPaletteReadPolicy::ReadAsFfUntilWritten,
        });
        ppu
    }

    let mut scx0 = patterned_startup(0x00);
    while scx0.snapshot().visible_pixels_output != 8 {
        assert!(scx0.t_cycle < 140);
        scx0.tick();
    }

    let mut scx2 = patterned_startup(0x02);
    while scx2.snapshot().visible_pixels_output != 8 {
        assert!(scx2.t_cycle < 140);
        scx2.tick();
    }

    assert_eq!(
        scx0.snapshot().current_scanline_pixels[..8],
        [0, 1, 2, 3, 0, 1, 2, 3]
    );
    assert_eq!(
        scx2.snapshot().current_scanline_pixels[..8],
        [2, 3, 0, 1, 2, 3, 0, 1]
    );
}

#[test]
fn cpu_mmio_scx_write_during_fine_scroll_compare_matches_startup_scx2_pixel_phase() {
    fn patterned_startup(scx: u8) -> PpuTestRig {
        let mut ppu = PpuTestRig::dmg();
        ppu.write_bg_tile_row(0, 0, 0x55, 0x33);
        for tile_x in 0..32 {
            ppu.write_bg_tilemap_entry(tile_x, 0, 0);
        }
        ppu.apply_startup_state(PpuStartupState {
            lcdc: 0x91,
            stat: 0x82,
            scy: 0x00,
            scx,
            ly: 0x00,
            lyc: 0x00,
            bgp: 0x00,
            wy: 0x00,
            wx: 0x00,
            obj_palette_read_policy: DmgObjPaletteReadPolicy::ReadAsFfUntilWritten,
        });
        ppu
    }

    let mut startup = patterned_startup(0x02);
    while startup.snapshot().visible_pixels_output != 8 {
        assert!(startup.t_cycle < 140);
        startup.tick();
    }

    let mut live = patterned_startup(0x00);
    live.tick_n(84);
    live.write_register_with_source(0xFF43, 0x02, PpuRegisterWriteSource::CpuMmioCommit);
    while live.snapshot().visible_pixels_output != 8 {
        assert!(live.t_cycle < 140);
        live.tick();
    }

    assert_eq!(
        live.snapshot().current_scanline_pixels[..8],
        startup.snapshot().current_scanline_pixels[..8]
    );
}

#[test]
fn mode3_started_keeps_an_explicit_previsible_lane_before_hidden_transfer() {
    let mut ppu = Ppu::new(ConsoleModel::GameBoy);
    ppu.visible_registers.lcdc = 0x82;
    ppu.ly = 0;
    ppu.line_dot = MODE2_DOTS + MODE3_FIRST_VISIBLE_PIXEL_DOT;
    ppu.bg_pipeline_state.mode3_started = true;
    ppu.bg_pipeline_state
        .startup_pre_visible_transfer_dots_remaining = 1;
    ppu.bg_pipeline_state.current_transfer_x = 5;
    ppu.bg_pipeline_state.fifo.push_back(0);

    assert_eq!(
        ppu.current_transfer_service_plan(),
        Some(Mode3TransferServicePlan {
            result_kind: Mode3TransferDotKind::ServedPreVisibleTransfer,
            execution: Mode3TransferServiceExecution::AdvancePreVisibleWithBgPop,
        })
    );

    let transfer_dot = ppu.advance_mode3_output_phase();
    assert_eq!(
        transfer_dot.kind,
        Mode3TransferDotKind::ServedPreVisibleTransfer
    );
    assert_eq!(
        ppu.bg_pipeline_state
            .startup_pre_visible_transfer_dots_remaining,
        0
    );

    ppu.bg_pipeline_state.fifo.push_back(0);
    assert_eq!(
        ppu.current_transfer_service_plan(),
        Some(Mode3TransferServicePlan {
            result_kind: Mode3TransferDotKind::ServedHiddenTransfer,
            execution: Mode3TransferServiceExecution::AdvanceHiddenWithBgAndObjPop,
        })
    );
}
