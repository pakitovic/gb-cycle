use super::write_phase::rig;
use super::*;

/// Runs a line with a color `3` window that starts at `x = 8`, and moves `WX` to `new_wx` while it is on screen.
fn line_with_moved_wx(model: ConsoleModel, new_wx: u8) -> Vec<u8> {
    let mut ppu = rig(model, 0xF1, 15);
    run_line_with_writes(&mut ppu, 1, &[(108, 0xFF4B, new_wx)])
}

#[test]
fn a_second_wx_match_between_two_window_tiles_inserts_one_blank_pixel() {
    // Mealybug `m3_wx_4_change`, `m3_wx_5_change` and `m3_wx_6_change`.
    for model in [ConsoleModel::GameBoy, ConsoleModel::GameBoyColor] {
        for new_wx in 22..=40 {
            let pixels = line_with_moved_wx(model, new_wx);
            let blank: Vec<usize> = (8..SCREEN_WIDTH).filter(|&x| pixels[x] == 0).collect();
            let expected = if new_wx % 8 == 7 {
                vec![usize::from(new_wx) - 7]
            } else {
                Vec::new()
            };
            assert_eq!(blank, expected, "{model:?} WX={new_wx}");
        }
    }
}

#[test]
fn a_window_start_inherits_the_bytes_of_the_background_tile_it_replaces() {
    let tile = |fetch_x| BgCachedSlice {
        fetch_x,
        tile_index: 0x20 + fetch_x as u8,
        tile_low: 0x0F + fetch_x as u8,
        tile_high: 0xF0,
        ..BgCachedSlice::default()
    };
    for (transfer_x, visible_pixels, expected) in [
        // The high plane of the first tile is read on position `5`.
        (5, 0, (0x20, 0x0F)),
        (6, 0, (0x20, 0xF0)),
        // Once the line is visible, the latches are the ones of the fetcher.
        (12, 4, (0x28, 0xF0)),
    ] {
        let mut ppu = Ppu::new(ConsoleModel::GameBoyColor);
        let state = &mut ppu.bg_pipeline_state;
        state.current_transfer_x = transfer_x;
        state.visible_pixels_output = visible_pixels;
        state.fifo.push_back_pixel(BgFifoPixel::new(
            1,
            Some(BgFifoPixelCached::new(tile(0), 0)),
        ));
        state.fetcher.fetch_x = 8;
        state.fetcher.tile_index = tile(8).tile_index;
        state.fetcher.tile_high = tile(8).tile_high;

        ppu.record_replaced_background_latches();

        let latches = ppu.bg_pipeline_state.bg_fetch_timeline.previous_tile;
        assert_eq!(
            (latches.tile_index, latches.tile_high),
            expected,
            "transfer_x={transfer_x}"
        );
    }
}
