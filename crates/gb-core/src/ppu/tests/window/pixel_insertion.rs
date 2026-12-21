use super::*;

// DMG disabled-window pixel insertion glitch (SameBoy issue #278, nitro2k01 windesync-validate).

const WINDOW_OFF_LCDC: u8 = LCDC_ENABLE_BIT | LCDC_BG_ENABLE_BIT;

fn make_armed_ppu(model: ConsoleModel, wx: u8, visible_pixels_output: u8) -> Ppu {
    let mut ppu = Ppu::new(model);
    ppu.lcdc = WINDOW_OFF_LCDC;
    ppu.visible_registers.lcdc = WINDOW_OFF_LCDC;
    ppu.pipeline_registers.lcdc = WINDOW_OFF_LCDC;
    ppu.visible_registers.wx = wx;
    ppu.pipeline_registers.wx = wx;
    ppu.window_state.dmg_window_pixel_insertion_armed = true;
    ppu.bg_pipeline_state.visible_pixels_output = visible_pixels_output;
    ppu.bg_pipeline_state.current_transfer_x = visible_pixels_output + 8;
    ppu.bg_pipeline_state.mode0_start_dot = MODE0_START_DOT;
    ppu.bg_pipeline_state.fetcher.stage = PpuBgFetcherStage::Push;
    ppu.bg_pipeline_state.push.pending = true;
    ppu.bg_pipeline_state.push.cached.source = PpuBgFetcherSource::Background;
    ppu.bg_pipeline_state.push.cached.tile_low = 0xFF;
    ppu.bg_pipeline_state.push.cached.tile_high = 0xFF;
    ppu.bg_pipeline_state.push.next_fetch_pixel = u16::from(visible_pixels_output) + 8;
    ppu
}

#[test]
fn disabled_window_push_at_wx_inserts_one_blank_pixel_and_keeps_the_row_pending() {
    let mut ppu = make_armed_ppu(ConsoleModel::GameBoy, 40, 33);

    assert_eq!(
        ppu.advance_bg_push(),
        BgPushDotResult::InsertedDisabledWindowPixel
    );
    assert!(ppu.bg_pipeline_state.push.pending);
    assert!(!ppu.bg_pipeline_state.fill.pending);
    assert_eq!(
        ppu.bg_pipeline_state
            .fifo
            .iter()
            .copied()
            .collect::<Vec<_>>(),
        vec![0]
    );
    assert_eq!(ppu.bg_pipeline_state.mode0_start_dot, MODE0_START_DOT + 1);

    let _ = ppu.bg_pipeline_state.fifo.pop_front();
    ppu.bg_pipeline_state.visible_pixels_output += 1;

    assert_eq!(ppu.advance_bg_push(), BgPushDotResult::QueuedFill);
    ppu.flush_pending_bg_fifo_fill();
    assert_eq!(
        ppu.bg_pipeline_state
            .fifo
            .iter()
            .copied()
            .collect::<Vec<_>>(),
        vec![3; 8]
    );
}

#[test]
fn disabled_window_push_off_wx_pushes_the_row() {
    let mut ppu = make_armed_ppu(ConsoleModel::GameBoy, 41, 33);

    assert_eq!(ppu.advance_bg_push(), BgPushDotResult::QueuedFill);
    assert_eq!(ppu.bg_pipeline_state.mode0_start_dot, MODE0_START_DOT);
}

#[test]
fn pixel_insertion_needs_the_frame_wy_latch_a_clear_window_bit_and_dmg_hardware() {
    let mut unarmed = make_armed_ppu(ConsoleModel::GameBoy, 40, 33);
    unarmed.window_state.dmg_window_pixel_insertion_armed = false;
    assert_eq!(unarmed.advance_bg_push(), BgPushDotResult::QueuedFill);

    let mut window_on = make_armed_ppu(ConsoleModel::GameBoy, 40, 33);
    window_on.lcdc |= LCDC_WINDOW_ENABLE_BIT;
    assert_eq!(window_on.advance_bg_push(), BgPushDotResult::QueuedFill);

    let mut suppressed = make_armed_ppu(ConsoleModel::GameBoy, 40, 33);
    suppressed
        .bg_pipeline_state
        .window_pixel_insertion_disabled_this_line = true;
    assert_eq!(suppressed.advance_bg_push(), BgPushDotResult::QueuedFill);

    let mut cgb = make_armed_ppu(ConsoleModel::GameBoyColor, 40, 33);
    assert_eq!(cgb.advance_bg_push(), BgPushDotResult::QueuedFill);
}

#[test]
fn pixel_insertion_logical_wx_wraps_past_the_right_edge_to_zero() {
    let mut ppu = make_armed_ppu(ConsoleModel::GameBoy, 0, 161);

    assert_eq!(
        ppu.advance_bg_push(),
        BgPushDotResult::InsertedDisabledWindowPixel
    );
}

#[test]
fn startup_seed_push_matches_wx_seven_minus_fine_scx_and_leads_the_row_with_a_blank_pixel() {
    for fine_scx in 0..8u8 {
        let mut ppu = make_armed_ppu(ConsoleModel::GameBoy, 7 - fine_scx, 0);
        ppu.bg_pipeline_state.current_transfer_x = 0;
        ppu.bg_pipeline_state.initial_scx_discard = fine_scx;
        ppu.bg_pipeline_state.push.cached = ppu
            .bg_pipeline_state
            .push
            .cached
            .with_origin(BgCachedSliceOrigin::StartupAlignmentSeed);

        assert_eq!(
            ppu.advance_bg_push(),
            BgPushDotResult::InsertedDisabledWindowPixel,
            "fine scx {fine_scx}"
        );
        assert!(ppu.bg_pipeline_state.fill.pending);
        assert!(ppu.bg_pipeline_state.fill.leading_blank_pixel);
        let placeholders = ppu.bg_pipeline_state.fill.startup_dummy_pixels as usize;
        ppu.flush_pending_bg_fifo_fill();
        let fifo = ppu
            .bg_pipeline_state
            .fifo
            .iter()
            .copied()
            .collect::<Vec<_>>();
        assert_eq!(fifo.len(), placeholders + 1 + 8);
        assert_eq!(fifo[placeholders], 0);
        assert!(fifo[placeholders + 1..].iter().all(|&color| color == 3));
    }
}

#[test]
fn window_pixel_insertion_arms_only_on_the_wy_line_with_the_window_enabled() {
    let mut ppu = Ppu::new(ConsoleModel::GameBoy);
    ppu.visible_registers.wy = 9;
    ppu.pipeline_registers.wy = 9;
    ppu.ly = 8;
    ppu.maybe_arm_dmg_window_pixel_insertion(true);
    assert!(!ppu.window_state.dmg_window_pixel_insertion_armed);

    ppu.ly = 9;
    ppu.maybe_arm_dmg_window_pixel_insertion(false);
    assert!(!ppu.window_state.dmg_window_pixel_insertion_armed);

    ppu.maybe_arm_dmg_window_pixel_insertion(true);
    assert!(ppu.window_state.dmg_window_pixel_insertion_armed);

    ppu.window_state.reset();
    assert!(!ppu.window_state.dmg_window_pixel_insertion_armed);

    let mut cgb = Ppu::new(ConsoleModel::GameBoyColor);
    cgb.visible_registers.wy = 9;
    cgb.pipeline_registers.wy = 9;
    cgb.ly = 9;
    cgb.maybe_arm_dmg_window_pixel_insertion(true);
    assert!(!cgb.window_state.dmg_window_pixel_insertion_armed);
}

#[test]
fn aborting_the_window_before_it_serves_a_pixel_suppresses_insertion_for_the_line() {
    let mut ppu = Ppu::new(ConsoleModel::GameBoy);
    ppu.bg_pipeline_state.current_transfer_x = 17;
    ppu.bg_pipeline_state.window_activation_transfer_x = Some(17);
    ppu.maybe_disable_dmg_window_pixel_insertion_for_line();
    assert!(
        ppu.bg_pipeline_state
            .window_pixel_insertion_disabled_this_line
    );

    let mut served = Ppu::new(ConsoleModel::GameBoy);
    served.bg_pipeline_state.current_transfer_x = 18;
    served.bg_pipeline_state.window_activation_transfer_x = Some(17);
    served.maybe_disable_dmg_window_pixel_insertion_for_line();
    assert!(
        !served
            .bg_pipeline_state
            .window_pixel_insertion_disabled_this_line
    );

    let mut cgb = Ppu::new(ConsoleModel::GameBoyColor);
    cgb.bg_pipeline_state.current_transfer_x = 17;
    cgb.bg_pipeline_state.window_activation_transfer_x = Some(17);
    cgb.maybe_disable_dmg_window_pixel_insertion_for_line();
    assert!(
        !cgb.bg_pipeline_state
            .window_pixel_insertion_disabled_this_line
    );
}

#[test]
fn window_lcdc5_disable_while_fetching_reaches_the_suppression_through_the_fetcher_abort() {
    let mut ppu = dmg_window_startup(16);
    ppu.ly = 20;
    ppu.line_dot = MODE2_DOTS + 40;
    ppu.bg_pipeline_state.current_transfer_x = 17;
    ppu.start_window_fetcher_restart();
    assert_eq!(ppu.bg_pipeline_state.window_activation_transfer_x, Some(17));

    let disabled = DMG_WINDOW_TEST_LCDC & !LCDC_WINDOW_ENABLE_BIT;
    ppu.lcdc = disabled;
    ppu.visible_registers.lcdc = disabled;
    ppu.pipeline_registers.lcdc = disabled;
    ppu.bg_pipeline_state.window_lcdc5_latch = false;
    let mut vram = crate::bus::VramDomain::from_bytes(&[0; 0x2000]);
    vram.set_acquired(BusMaster::Ppu, true);
    ppu.maybe_abort_window_fetcher_to_background(&VramBusView::new(BusMaster::Ppu, &mut vram));

    assert_eq!(
        ppu.bg_pipeline_state.fetcher.source,
        PpuBgFetcherSource::Background
    );
    assert!(
        ppu.bg_pipeline_state
            .window_pixel_insertion_disabled_this_line
    );
}
