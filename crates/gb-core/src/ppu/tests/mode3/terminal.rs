use super::super::*;

fn dmg_terminal_render_rig(scx: u8) -> PpuTestRig {
    PpuTestRig::dmg().with_startup_state(PpuStartupState {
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
    })
}

#[test]
fn mode3_scx_discard_shifts_visible_pixels_and_delays_hblank_entry() {
    let mut ppu = dmg_terminal_render_rig(0x03);
    ppu.write_bg_tile_row(0, 0, 0x55, 0x33);
    ppu.write_bg_tile_row(1, 0, 0xAA, 0xCC);
    ppu.write_bg_tilemap_entry(0, 0, 0);
    ppu.write_bg_tilemap_entry(1, 0, 1);
    ppu.tick_n(252);

    let extended_drawing = ppu.snapshot();
    assert_eq!(extended_drawing.line_dot, 252);
    assert_eq!(extended_drawing.mode, PpuAccessMode::Drawing);
    assert_eq!(extended_drawing.mode0_start_dot, 255);

    ppu.tick_n(3);

    let hblank = ppu.snapshot();
    assert_eq!(hblank.line_dot, 255);
    assert_eq!(hblank.mode, PpuAccessMode::HBlank);
    assert_eq!(hblank.mode_dot, 0);
    assert_eq!(hblank.visible_pixels_output, 160);
    assert_eq!(
        &hblank.current_scanline_pixels[..8],
        &[3, 0, 1, 2, 3, 3, 2, 1]
    );
}

#[test]
#[ignore = "diagnostic case1 terminal x167 no-obj seam from intr_2_mode0_timing_sprites"]
fn terminal_visible_bg_transfer_without_obj_work_does_not_extend_mode3_past_x167() {
    let mut ppu = PpuTestRig::dmg();
    ppu.visible_registers.lcdc = 0x82;
    ppu.ly = 68;
    ppu.line_dot = MODE0_START_DOT + 16;
    ppu.bg_pipeline_state.mode3_started = true;
    ppu.bg_pipeline_state.mode0_start_dot = MODE0_START_DOT + 15;
    ppu.bg_pipeline_state.startup_source_state = Mode3StartupSourceState::FifoBacked;
    ppu.bg_pipeline_state.current_transfer_x = 167;
    ppu.bg_pipeline_state.visible_pixels_output = 159;
    ppu.bg_pipeline_state.transfer_phase = Mode3TransferPhase::Output;
    ppu.bg_pipeline_state.startup_fifo_placeholders = 4;
    ppu.bg_pipeline_state.fifo.extend(std::iter::repeat_n(0, 9));
    ppu.bg_pipeline_state.fetcher.stage = PpuBgFetcherStage::TileDataLow;
    ppu.bg_pipeline_state.fetcher.stage_dot = 1;

    ppu.mode2_scan_state.push(PpuSelectedSprite {
        oam_index: 0,
        y: 16,
        x: 0,
        tile_index: 0,
        attributes: 0,
    });
    ppu.mode2_scan_state.push(PpuSelectedSprite {
        oam_index: 1,
        y: 16,
        x: 0,
        tile_index: 1,
        attributes: 0,
    });

    let transfer = ppu
        .current_transfer()
        .expect("terminal visible x167 should still expose the live transfer context");
    assert_eq!(transfer.context.lane, Mode3TransferLane::Visible);
    assert_eq!(
        transfer.context.source_window,
        Mode3TransferSourceWindow::FifoBacked
    );
    assert_eq!(ppu.obj_pipeline_state.fetch.stage, PpuObjFetcherStage::Idle);
    assert_eq!(ppu.obj_pipeline_state.pending_match_x, None);
    assert!(ppu.obj_pipeline_state.pending_sprite_slots.is_empty());
    assert_eq!(ppu.current_mode0_start_dot(), MODE0_START_DOT + 16);
}
