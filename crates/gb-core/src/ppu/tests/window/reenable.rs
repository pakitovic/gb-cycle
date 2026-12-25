use super::*;

#[test]
fn window_fetcher_aborts_to_the_background_tile_at_the_lcd_position_when_win_enable_turns_off() {
    let mut ppu = PpuTestRig::dmg();

    ppu.write_bg_tilemap_entry(1, 0, 0x11);
    ppu.write_window_tilemap_entry(0, 0, 0x22);
    let mut vram = crate::bus::VramDomain::from_bytes(&ppu.vram_bytes);
    vram.set_acquired(BusMaster::Ppu, true);

    ppu.visible_registers.lcdc = 0x91;
    ppu.bg_pipeline_state.fetcher.source = PpuBgFetcherSource::Window;
    ppu.bg_pipeline_state.fetcher.stage = PpuBgFetcherStage::TileIndex;
    ppu.bg_pipeline_state.fetcher.stage_dot = 0;
    ppu.bg_pipeline_state.fetcher.fetch_x = 0;
    ppu.bg_pipeline_state.fetcher.next_fetch_pixel = 0;
    ppu.bg_pipeline_state.visible_pixels_output = 7;

    assert!(!ppu.advance_bg_fetcher(&VramBusView::new(BusMaster::Ppu, &mut vram)));
    assert_eq!(
        ppu.bg_pipeline_state.fetcher.source,
        PpuBgFetcherSource::Background
    );
    assert_eq!(ppu.bg_pipeline_state.fetcher.next_fetch_pixel, 8);
    assert_eq!(ppu.bg_pipeline_state.fetcher.tile_index, 0x11);
    assert_eq!(ppu.bg_pipeline_state.fetcher.tile_map_address, 0x1801);
    assert_eq!(
        ppu.bg_pipeline_state.fetcher.stage,
        PpuBgFetcherStage::TileIndex
    );
    assert_eq!(ppu.bg_pipeline_state.fetcher.stage_dot, 1);
}

#[test]
fn low_wx_window_disable_waits_for_the_current_window_tile_before_aborting() {
    let mut ppu = PpuTestRig::dmg();

    ppu.write_bg_tilemap_entry(1, 0, 0x11);
    ppu.write_bg_tile_row(0x11, 0, 0x12, 0x34);
    let mut vram = crate::bus::VramDomain::from_bytes(&ppu.vram_bytes);
    vram.set_acquired(BusMaster::Ppu, true);

    ppu.visible_registers.lcdc = 0x91;
    ppu.pipeline_registers = ppu.visible_registers;
    ppu.visible_registers.wx = 0x00;
    ppu.pipeline_registers.wx = 0x00;
    ppu.line_dot = 100;
    ppu.bg_pipeline_state.fetcher.tile_index_ready_line_dot = 90;
    ppu.bg_pipeline_state.window_started_this_line = true;
    ppu.bg_pipeline_state.fetcher.source = PpuBgFetcherSource::Window;
    ppu.bg_pipeline_state.fetcher.stage = PpuBgFetcherStage::TileDataLow;
    ppu.bg_pipeline_state.fetcher.stage_dot = 0;
    ppu.bg_pipeline_state.fetcher.fetch_x = 0;
    ppu.bg_pipeline_state.fetcher.next_fetch_pixel = 0;
    ppu.bg_pipeline_state.fetcher.bg_resume_fetch_pixel = 8;
    ppu.bg_pipeline_state.fetcher.tile_index = 0x22;
    ppu.bg_pipeline_state.fetcher.tile_low = 0xAA;
    ppu.bg_pipeline_state.fetcher.tile_high = 0xBB;

    assert!(!ppu.advance_bg_fetcher(&VramBusView::new(BusMaster::Ppu, &mut vram)));
    assert_eq!(
        ppu.bg_pipeline_state.fetcher.source,
        PpuBgFetcherSource::Window
    );
    assert_eq!(
        ppu.bg_pipeline_state.fetcher.stage,
        PpuBgFetcherStage::TileDataLow
    );
    assert_eq!(ppu.bg_pipeline_state.fetcher.stage_dot, 1);
}

#[test]
fn late_window_enable_leaves_the_emitted_pixels_alone() {
    let rows = [(15, 13), (16, 14), (19, 13), (39, 33), (44, 42), (47, 41)];
    for model in [ConsoleModel::GameBoy, ConsoleModel::GameBoyColor] {
        for (wx, visible_pixels_output) in rows {
            let mut ppu = PpuTestRig::with_model(model);
            if model.is_cgb_family() {
                ppu.apply_operating_mode_state(OperatingMode::GbCompatible);
            }
            ppu.visible_output = PpuVisibleOutputState::Driving;
            ppu.ly = 0;
            ppu.visible_registers.lcdc = 0xF1;
            ppu.pipeline_registers.lcdc = 0xD1;
            ppu.visible_registers.wx = wx;
            ppu.pipeline_registers.wx = wx;
            ppu.bg_pipeline_state.window_wy_latch = true;
            ppu.bg_pipeline_state.visible_pixels_output = visible_pixels_output;
            ppu.framebuffer[..SCREEN_WIDTH].fill(3);

            assert!(!ppu.start_window_after(Mode3TransferDot::not_served()));
            assert_eq!(
                &ppu.framebuffer[..SCREEN_WIDTH],
                &[3; SCREEN_WIDTH],
                "{model:?} WX={wx}"
            );
        }
    }
}
