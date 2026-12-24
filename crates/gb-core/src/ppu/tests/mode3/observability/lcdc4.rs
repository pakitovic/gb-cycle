use super::*;

#[test]
fn traced_startup_alignment_fill_keeps_front_visible_pixels_before_visible_tile2_handoff() {
    let mut ppu = dmg_observability_rig(ObservabilityRigConfig::new(0x8B, 36, 0x96));
    ppu.line_dot = 107;
    ppu.bg_pipeline_state.mode3_started = true;
    ppu.bg_pipeline_state.mode0_start_dot = 263;
    ppu.bg_pipeline_state.startup_source_state = Mode3StartupSourceState::FifoBacked;
    ppu.bg_pipeline_state
        .startup_pre_visible_transfer_dots_remaining = 0;
    ppu.bg_pipeline_state.startup_fifo_placeholders = 4;
    ppu.bg_pipeline_state.startup_fetch_seam = BgStartupFetchSeamState::PostAlignment {
        first_real_push_skips_entry_delay: false,
        next_startup_continuation_slice: BgStartupContinuationSlice::VisibleTile3,
        startup_continuation_visible_tiles_remaining: 1,
        delayed_background_tileindex_read_tiles_remaining: 0,
        delayed_background_tilemap_tiles_remaining: 0,
        delayed_background_tiledata_tiles_remaining: 0,
    };
    ppu.bg_pipeline_state.transfer_phase = Mode3TransferPhase::Output;
    ppu.bg_pipeline_state.current_transfer_x = 12;
    ppu.bg_pipeline_state.visible_pixels_output = 4;
    ppu.bg_pipeline_state
        .push_cached_slice_fifo_pixels(BgCachedSlice {
            source: PpuBgFetcherSource::Background,
            origin: BgCachedSliceOrigin::StartupAlignmentFill,
            tile_low: 0x00,
            tile_high: 0x00,
            ..BgCachedSlice::default()
        });
    for _ in 0..4 {
        let _ = ppu.bg_pipeline_state.pop_real_fifo_pixel();
    }
    ppu.bg_pipeline_state.fill.pending = true;
    ppu.bg_pipeline_state.fill.includes_real_tile_pixels = true;
    ppu.bg_pipeline_state.fill.cached = BgCachedSlice {
        source: PpuBgFetcherSource::Background,
        origin: BgCachedSliceOrigin::StartupContinuation(BgStartupContinuationSlice::VisibleTile2),
        fetch_x: BG_TILE_WIDTH as u16,
        tile_map_address: 0x1CA1,
        tile_data_address: 0x1003,
        tile_index: 1,
        tile_low: 0xFF,
        tile_high: 0x00,
        ..BgCachedSlice::default()
    };

    ppu.flush_pending_bg_fifo_fill();

    let front_cached = ppu
        .bg_pipeline_state
        .fifo
        .cached_slot(0)
        .expect("BG FIFO cached slot must exist")
        .expect("startup alignment fill should still be at the FIFO front after the flush");
    assert_eq!(
        front_cached.cached.origin,
        BgCachedSliceOrigin::StartupAlignmentFill
    );
    assert_eq!(front_cached.pixel_index, 4);

    for expected_visible_x in 4..8 {
        let result = ppu.advance_mode3_output_phase_with_ppu_vram();
        assert_eq!(result.kind, Mode3TransferDotKind::ServedVisiblePixel);
        assert_eq!(ppu.current_scanline_pixels[expected_visible_x], 0);
        ppu.line_dot += 1;
    }

    let next_cached = ppu
        .bg_pipeline_state
        .fifo
        .cached_slot(0)
        .expect("BG FIFO cached slot must exist")
        .expect("VisibleTile2 should take ownership once the alignment fill tail is gone");
    assert_eq!(
        next_cached.cached.origin,
        BgCachedSliceOrigin::StartupContinuation(BgStartupContinuationSlice::VisibleTile2)
    );
    assert_eq!(next_cached.pixel_index, 0);

    let result = ppu.advance_mode3_output_phase_with_ppu_vram();
    assert_eq!(result.kind, Mode3TransferDotKind::ServedVisiblePixel);
    assert_eq!(ppu.current_scanline_pixels[8], 1);
}
