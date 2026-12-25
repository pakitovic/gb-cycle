use super::*;

#[test]
fn snapshot_exports_visible_fifo_cached_slice_metadata() {
    let mut ppu = PpuTestRig::dmg();

    ppu.bg_pipeline_state.fifo.push_back(2);
    ppu.bg_pipeline_state
        .fifo
        .push_back_cached_slot(Some(BgFifoPixelCached::new(
            BgCachedSlice {
                source: PpuBgFetcherSource::Background,
                tile_map_address: 0x1802,
                tile_data_address: 0x0001,
                tile_index: 3,
                tile_low: 0x12,
                tile_high: 0x34,
                ..BgCachedSlice::default()
            },
            5,
        )));

    let snapshot = ppu.snapshot();
    let cached = snapshot.bg_fifo_cached_pixels[0]
        .expect("snapshot should export visible FIFO sideband metadata");

    assert_eq!(snapshot.bg_fifo_pixels, vec![2]);
    assert_eq!(cached.pixel_index, 5);
    assert_eq!(cached.tile_map_address, 0x1802);
    assert_eq!(cached.tile_data_address, 0x0001);
    assert_eq!(cached.tile_index, 3);
}

#[test]
fn snapshot_and_trace_export_the_state_of_the_mode3_fetch() {
    let mut ppu = dmg_observability_rig(ObservabilityRigConfig::new(0x91, 0x00, 0x00));
    ppu.line_dot = MODE2_DOTS + MODE3_FIRST_VISIBLE_PIXEL_DOT;
    ppu.bg_pipeline_state.startup_delay_dots = 3;
    ppu.bg_pipeline_state.fetcher.source = PpuBgFetcherSource::Background;
    ppu.bg_pipeline_state.fetcher.stage = PpuBgFetcherStage::TileDataHigh;
    ppu.bg_pipeline_state.fetcher.stage_dot = 1;
    ppu.bg_pipeline_state.push.pending = true;
    ppu.bg_pipeline_state.push.entry_delay_remaining = 1;
    ppu.bg_pipeline_state.fill.pending = true;
    ppu.bg_pipeline_state.fifo.push_back(2);
    ppu.bg_pipeline_state
        .fifo
        .push_back_cached_slot(Some(BgFifoPixelCached::new(
            BgCachedSlice {
                tile_map_address: 0x1802,
                ..BgCachedSlice::default()
            },
            5,
        )));
    ppu.bg_pipeline_state.transfer_phase = Mode3TransferPhase::Output;
    ppu.bg_pipeline_state.current_transfer_x = 12;
    ppu.bg_pipeline_state.visible_pixels_output = 9;

    let snapshot = ppu.snapshot();
    assert_eq!(snapshot.bg_startup_delay_dots, 3);
    assert_eq!(snapshot.bg_push_entry_delay_remaining, 1);
    assert_eq!(
        snapshot.bg_transfer_phase,
        PpuMode3TransferPhaseSnapshot::Output
    );
    assert_eq!(snapshot.bg_current_transfer_x, 12);

    let trace = ppu.scheduler_trace_message(&CycleContext::for_cycle(TCycle::new(123)));
    for field in [
        "t_cycle=123",
        "bg_source=Background",
        "bg_stage=TileDataHigh",
        "bg_stage_dot=1",
        "bg_push_pending=true",
        "bg_push_entry_delay_remaining=1",
        "bg_fill_pending=true",
        "bg_fifo_len=1",
        "bg_fifo_front_cached_tile_map_address=Some(6146)",
        "bg_fifo_front_cached_pixel_index=Some(5)",
        "bg_startup_delay_dots=3",
        "bg_transfer_phase=Output",
        "bg_current_transfer_x=12",
        "visible_pixels_output=9",
    ] {
        assert!(trace.contains(field), "{field}");
    }
}

#[test]
fn snapshot_and_trace_export_current_transfer_context_observability() {
    let mut ppu = PpuTestRig::dmg();
    ppu.visible_registers.lcdc = 0x82;
    ppu.ly = 0;
    ppu.line_dot = MODE2_DOTS + MODE3_FIRST_VISIBLE_PIXEL_DOT;
    ppu.bg_pipeline_state.mode3_started = true;
    ppu.bg_pipeline_state
        .startup_pre_visible_transfer_dots_remaining = 0;
    ppu.bg_pipeline_state.current_transfer_x = 8;
    ppu.bg_pipeline_state.transfer_phase = Mode3TransferPhase::Output;
    ppu.bg_pipeline_state.fifo.push_back(0);

    let snapshot = ppu.snapshot();

    assert_eq!(
        snapshot.bg_current_transfer_lane,
        Some(PpuMode3TransferLaneSnapshot::Visible)
    );
    assert_eq!(
        snapshot.bg_current_transfer_readiness,
        Some(PpuMode3TransferReadinessSnapshot::Ready)
    );
    assert_eq!(
        snapshot.bg_current_transfer_kind,
        Some(PpuMode3TransferDotKindSnapshot::ServedVisiblePixel)
    );

    let trace = ppu.scheduler_trace_message(&CycleContext::for_cycle(TCycle::new(123)));

    assert!(trace.contains("bg_current_transfer_lane=Some(Visible)"));
    assert!(trace.contains("bg_current_transfer_readiness=Some(Ready)"));
    assert!(trace.contains("bg_current_transfer_kind=Some(ServedVisiblePixel)"));
}
