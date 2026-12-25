use super::super::*;
use crate::model::{HardwareRevision, OperatingMode};

const FIRST_SLICE_START_DOT: u16 = MODE2_DOTS + 4;
const SECOND_SLICE_START_DOT: u16 = FIRST_SLICE_START_DOT + 8;
const UNSIGNED_BG_LCDC: u8 = LCDC_ENABLE_BIT | LCDC_BG_ENABLE_BIT | LCDC_BG_WINDOW_TILE_DATA_BIT;
const SIGNED_BG_LCDC: u8 = LCDC_ENABLE_BIT | LCDC_BG_ENABLE_BIT;

fn timeline_ppu(revision: HardwareRevision, lcdc: u8) -> Ppu {
    let mut ppu = Ppu::new_with_revision(ConsoleModel::GameBoyColor, revision);
    ppu.apply_operating_mode_state(OperatingMode::GbCompatible);
    start_timeline_line(ppu, lcdc)
}

fn dmg_timeline_ppu(lcdc: u8) -> Ppu {
    start_timeline_line(Ppu::new(ConsoleModel::GameBoy), lcdc)
}

fn native_cgb_timeline_ppu(lcdc: u8) -> Ppu {
    let mut ppu = Ppu::new(ConsoleModel::GameBoyColor);
    ppu.apply_operating_mode_state(OperatingMode::Cgb);
    start_timeline_line(ppu, lcdc)
}

fn start_timeline_line(mut ppu: Ppu, lcdc: u8) -> Ppu {
    ppu.lcdc = lcdc;
    ppu.lcd_state = PpuLcdState::Enabled;
    ppu.line_dot = MODE2_DOTS;
    ppu.bg_pipeline_state.start_line(0);
    ppu.start_bg_fetch_timeline_line();
    ppu.reload_mode3_register_latches_from_mmio();
    ppu.bg_pipeline_state
        .bg_fetch_timeline
        .current_slice_start_dot = SECOND_SLICE_START_DOT;
    ppu.bg_pipeline_state
        .bg_fetch_timeline
        .current_slice_transfer_x = BG_TILE_WIDTH;
    ppu
}

fn write_at(ppu: &mut Ppu, line_dot: u16, address: u16, value: u8) {
    ppu.line_dot = line_dot;
    ppu.write_register(address, value);
}

fn background_slice(fetch_x: u16) -> BgCachedSlice {
    BgCachedSlice {
        source: PpuBgFetcherSource::Background,
        fetch_x,
        ..BgCachedSlice::default()
    }
}

fn window_slice(fetch_x: u16) -> BgCachedSlice {
    BgCachedSlice {
        source: PpuBgFetcherSource::Window,
        fetch_x,
        tile_map_address: 0x1800 + fetch_x / 8,
        ..BgCachedSlice::default()
    }
}

/// Outputs the first pixel of `slice` at `line_dot`. Returns the planes decoded for it, or none if the FIFO pixel was used as is.
fn output_decoded_slice(
    ppu: &mut Ppu,
    line_dot: u16,
    slice: BgCachedSlice,
    vram: &[(usize, u8)],
) -> Option<BgDecodedSlice> {
    let mut bytes = [0; 0x4000];
    for &(address, value) in vram {
        bytes[address] = value;
    }
    let mut vram = crate::bus::VramDomain::from_bytes_for_model(ConsoleModel::GameBoyColor, &bytes);
    vram.set_acquired(BusMaster::Ppu, true);
    ppu.line_dot = line_dot;
    ppu.bg_pipeline_state.current_transfer_x = slice.fetch_x as u8 + BG_TILE_WIDTH;
    ppu.bg_fetch_timeline_pixel(
        BgFifoPixelCached::new(slice, 0),
        0,
        &VramBusView::new(BusMaster::Ppu, &mut vram),
    );
    ppu.bg_pipeline_state
        .bg_fetch_timeline
        .visible_slice
        .expect("a visible pixel must track its slice")
        .decoded
}

fn output_slice(
    ppu: &mut Ppu,
    line_dot: u16,
    slice: BgCachedSlice,
    vram: &[(usize, u8)],
) -> (u8, u8) {
    let decoded = output_decoded_slice(ppu, line_dot, slice, vram)
        .expect("a line with register writes must decode its slices");
    (decoded.tile_low, decoded.tile_high)
}

#[test]
fn scy_write_between_the_two_plane_reads_mixes_rows_only_up_to_cgb_c() {
    let vram = [(0x00, 0x11), (0x01, 0x22), (0x02, 0x33), (0x03, 0x44)];
    for (revision, expected) in [
        (HardwareRevision::CpuCgb0, (0x11, 0x44)),
        (HardwareRevision::CpuCgbC, (0x11, 0x44)),
        (HardwareRevision::CpuCgbD, (0x11, 0x22)),
        (HardwareRevision::CpuCgbE, (0x11, 0x22)),
    ] {
        let mut ppu = timeline_ppu(revision, UNSIGNED_BG_LCDC);
        write_at(&mut ppu, FIRST_SLICE_START_DOT + 4, 0xFF42, 1);

        assert_eq!(
            output_slice(&mut ppu, 92, background_slice(0), &vram),
            expected,
            "{revision:?}"
        );
    }
}

#[test]
fn tile_index_read_sees_writes_up_to_the_dot_after_the_slice_starts() {
    let vram = [(0x1801, 0x01), (0x1C01, 0x02), (0x10, 0x55), (0x20, 0xAA)];
    for (write_dot, expected_low) in [
        (SECOND_SLICE_START_DOT + 1, 0xAA),
        (SECOND_SLICE_START_DOT + 2, 0x55),
    ] {
        let mut ppu = timeline_ppu(HardwareRevision::CpuCgbE, UNSIGNED_BG_LCDC);
        output_decoded_slice(&mut ppu, 92, background_slice(0), &vram);
        write_at(
            &mut ppu,
            write_dot,
            0xFF40,
            UNSIGNED_BG_LCDC | LCDC_BG_TILE_MAP_BIT,
        );

        assert_eq!(
            output_slice(&mut ppu, 100, background_slice(8), &vram).0,
            expected_low,
            "write at dot {write_dot}"
        );
    }
}

#[test]
fn stalled_pixels_do_not_delay_the_fetch_of_the_next_slice() {
    let vram = [(0x1802, 0x01), (0x1C02, 0x02), (0x10, 0x55), (0x20, 0xAA)];
    let mut ppu = timeline_ppu(HardwareRevision::CpuCgbE, UNSIGNED_BG_LCDC);
    output_decoded_slice(&mut ppu, 92, background_slice(0), &vram);
    output_decoded_slice(&mut ppu, 99, background_slice(0), &vram);
    // An object stalls the second slice's first pixel, but the third slice starts its fetch at dot 100 anyway.
    output_decoded_slice(&mut ppu, 111, background_slice(8), &vram);
    write_at(
        &mut ppu,
        112,
        0xFF40,
        UNSIGNED_BG_LCDC | LCDC_BG_TILE_MAP_BIT,
    );

    assert_eq!(
        output_slice(&mut ppu, 119, background_slice(16), &vram).0,
        0x55
    );
}

#[test]
fn first_window_slice_uses_its_own_fetch_start_and_ignores_scroll() {
    let vram = [(0x1800, 0x01), (0x1C00, 0x02), (0x10, 0x55), (0x20, 0xAA)];
    for (write_dot, expected_low) in [(121, 0xAA), (122, 0x55)] {
        let mut ppu = timeline_ppu(HardwareRevision::CpuCgbC, UNSIGNED_BG_LCDC);
        output_decoded_slice(&mut ppu, 92, background_slice(0), &vram);
        write_at(&mut ppu, 110, 0xFF42, 3);
        ppu.line_dot = 120;
        ppu.record_first_window_slice_fetch_start(0);
        write_at(
            &mut ppu,
            write_dot,
            0xFF40,
            UNSIGNED_BG_LCDC | LCDC_WINDOW_TILE_MAP_BIT,
        );

        assert_eq!(
            output_slice(&mut ppu, 126, window_slice(0), &vram).0,
            expected_low
        );
        assert_eq!(
            ppu.bg_pipeline_state
                .bg_fetch_timeline
                .current_slice_start_dot,
            126
        );
    }
}

#[test]
fn clearing_lcdc4_on_a_plane_read_substitutes_the_byte_per_revision() {
    let low_read_second_dot = FIRST_SLICE_START_DOT + 4;
    for (tile_index, revision, expected_low) in [
        (0x01, HardwareRevision::CpuCgbC, 0x01),
        (0x01, HardwareRevision::CpuCgbD, 0xAA),
        (0x01, HardwareRevision::CpuCgbE, 0x01),
        (0x81, HardwareRevision::CpuCgbC, 0x55),
    ] {
        let vram = [
            (0x1800, tile_index),
            (0x0010, 0x55),
            (0x0810, 0x55),
            (0x1010, 0xAA),
        ];
        let mut ppu = timeline_ppu(revision, UNSIGNED_BG_LCDC);
        write_at(&mut ppu, low_read_second_dot, 0xFF40, SIGNED_BG_LCDC);

        assert_eq!(
            output_slice(&mut ppu, 92, background_slice(0), &vram).0,
            expected_low,
            "{revision:?} tile {tile_index:#04x}"
        );
    }
}

#[test]
fn setting_lcdc4_on_a_plane_read_repeats_the_last_unsigned_tile_data_byte() {
    let mut ppu = timeline_ppu(HardwareRevision::CpuCgbC, SIGNED_BG_LCDC);
    ppu.line_dot = FIRST_SLICE_START_DOT - 1;
    ppu.record_obj_tile_data_read(0x3C);
    // This object read comes after the slice in flight has finished, so it must not reach it.
    ppu.line_dot = FIRST_SLICE_START_DOT + 2;
    ppu.record_obj_tile_data_read(0xFF);
    write_at(
        &mut ppu,
        FIRST_SLICE_START_DOT + 4,
        0xFF40,
        UNSIGNED_BG_LCDC,
    );

    assert_eq!(
        output_slice(&mut ppu, 92, background_slice(0), &[(0x01, 0x77)]),
        (0x3C, 0x77)
    );
}

#[test]
fn hidden_pixel_drops_place_the_second_slice_start() {
    for scx in [0, 3, 7] {
        let mut ppu = timeline_ppu(HardwareRevision::CpuCgbE, UNSIGNED_BG_LCDC);
        ppu.bg_pipeline_state.initial_scx_discard = scx;
        ppu.bg_pipeline_state.scx_discard_remaining = 0;
        ppu.bg_pipeline_state
            .bg_fetch_timeline
            .current_slice_start_dot = 0;
        for dropped in 1..=8 - scx {
            ppu.bg_pipeline_state.current_transfer_x = dropped;
            ppu.line_dot = 90 + u16::from(dropped);
            ppu.record_hidden_pixel_drop();
        }

        assert_eq!(
            ppu.bg_pipeline_state
                .bg_fetch_timeline
                .current_slice_start_dot,
            91 + u16::from(8 - scx)
        );
    }
}

#[test]
fn slices_keep_the_fifo_pixel_on_lines_without_fetch_writes() {
    let mut ppu = dmg_timeline_ppu(UNSIGNED_BG_LCDC);
    // Neither an unchanged value nor a bit that the fetcher ignores counts as a write.
    write_at(&mut ppu, 85, 0xFF42, 0);
    write_at(&mut ppu, 86, 0xFF40, UNSIGNED_BG_LCDC | LCDC_OBJ_ENABLE_BIT);

    assert_eq!(
        output_decoded_slice(&mut ppu, 92, background_slice(0), &[(0x00, 0xFF)]),
        None
    );
}

#[test]
fn tile_map_column_follows_live_scx_plus_the_pipeline_position() {
    // Tile n of the map holds index n, and the low plane of tile n is n.
    let vram: Vec<_> = (0..32)
        .flat_map(|tile| [(0x1800 + tile, tile as u8), (tile * 16, tile as u8)])
        .collect();
    for (scx, transfer_x, cgb_column, dmg_column) in
        [(16, 5, 2, 2), (18, 5, 2, 3), (19, 5, 3, 3), (0xFF, 9, 1, 1)]
    {
        for (mut ppu, column) in [
            (
                timeline_ppu(HardwareRevision::CpuCgbE, UNSIGNED_BG_LCDC),
                cgb_column,
            ),
            (dmg_timeline_ppu(UNSIGNED_BG_LCDC), dmg_column),
        ] {
            output_decoded_slice(&mut ppu, 92, background_slice(0), &vram);
            ppu.bg_pipeline_state
                .bg_fetch_timeline
                .current_slice_transfer_x = transfer_x;
            write_at(&mut ppu, SECOND_SLICE_START_DOT, 0xFF43, scx);

            assert_eq!(
                output_slice(&mut ppu, 100, background_slice(8), &vram).0,
                column,
                "{:?} scx={scx} x={transfer_x}",
                ppu.console_model
            );
        }
    }
}

#[test]
fn first_slice_of_the_line_takes_its_column_from_scx_alone() {
    let vram = [(0x1801, 0x01), (0x1802, 0x02), (0x10, 0x55), (0x20, 0xAA)];
    for mut ppu in [
        timeline_ppu(HardwareRevision::CpuCgbE, UNSIGNED_BG_LCDC),
        dmg_timeline_ppu(UNSIGNED_BG_LCDC),
    ] {
        write_at(&mut ppu, FIRST_SLICE_START_DOT, 0xFF43, 15);

        assert_eq!(
            output_slice(&mut ppu, 92, background_slice(0), &vram).0,
            0x55
        );
    }
}

#[test]
fn dmg_writes_reach_the_fetcher_two_dots_before_their_commit() {
    let vram = [(0x1801, 0x01), (0x1C01, 0x02), (0x10, 0x55), (0x20, 0xAA)];
    for (write_dot, expected_low) in [
        (SECOND_SLICE_START_DOT + 3, 0xAA),
        (SECOND_SLICE_START_DOT + 4, 0x55),
    ] {
        let mut ppu = dmg_timeline_ppu(UNSIGNED_BG_LCDC);
        output_decoded_slice(&mut ppu, 92, background_slice(0), &vram);
        write_at(
            &mut ppu,
            write_dot,
            0xFF40,
            UNSIGNED_BG_LCDC | LCDC_BG_TILE_MAP_BIT,
        );

        assert_eq!(
            output_slice(&mut ppu, 100, background_slice(8), &vram).0,
            expected_low,
            "write at dot {write_dot}"
        );
    }
}

#[test]
fn dmg_plane_reads_follow_live_lcdc4_without_substituting_a_byte() {
    let vram = [(0x1800, 0x01), (0x0010, 0x55), (0x1010, 0xAA)];
    for (write_dot, expected_low) in [
        (FIRST_SLICE_START_DOT + 5, 0xAA),
        (FIRST_SLICE_START_DOT + 6, 0x55),
    ] {
        let mut ppu = dmg_timeline_ppu(UNSIGNED_BG_LCDC);
        write_at(&mut ppu, write_dot, 0xFF40, SIGNED_BG_LCDC);

        assert_eq!(
            output_slice(&mut ppu, 92, background_slice(0), &vram).0,
            expected_low,
            "write at dot {write_dot}"
        );
    }
}

#[test]
fn late_dmg_write_to_a_window_slice_repaints_its_first_pixels() {
    let vram = [(0x1800, 0x01), (0x0011, 0xFF), (0x1011, 0x00)];
    let mut ppu = dmg_timeline_ppu(UNSIGNED_BG_LCDC);
    ppu.visible_output = PpuVisibleOutputState::Driving;
    output_decoded_slice(&mut ppu, 92, background_slice(0), &vram);
    ppu.line_dot = 120;
    ppu.record_first_window_slice_fetch_start(0);
    // The high plane is read at dot 125 and the first pixel leaves at dot 126.
    output_decoded_slice(&mut ppu, 126, window_slice(0), &vram);
    ppu.bg_pipeline_state.visible_pixels_output = 11;
    ppu.current_scanline_bg_pixels[..11].fill(2);
    ppu.current_scanline_bg_dot_contexts[10] = Some(PpuRecentBgDotContext {
        source: PpuBgFetcherSource::Window,
        fetch_x: 0,
        pixel_index: 0,
        tile_index: 1,
    });

    write_at(&mut ppu, 127, 0xFF40, SIGNED_BG_LCDC);

    assert_eq!(
        output_slice(&mut ppu, 127, window_slice(0), &vram),
        (0x00, 0x00)
    );
    assert_eq!(ppu.current_scanline_bg_pixels[9..11], [2, 0]);
}

#[test]
fn native_cgb_slices_read_attributes_from_the_live_tile_map() {
    let attributes = CGB_BG_ATTR_VRAM_BANK_BIT | CGB_BG_ATTR_Y_FLIP_BIT | 0x05;
    let vram = [
        (0x1C00, 0x01),
        (0x2000 + 0x1C00, attributes),
        (0x2000 + 0x001E, 0x55),
        (0x2000 + 0x001F, 0xAA),
    ];
    let mut ppu = native_cgb_timeline_ppu(UNSIGNED_BG_LCDC);
    write_at(
        &mut ppu,
        FIRST_SLICE_START_DOT,
        0xFF40,
        UNSIGNED_BG_LCDC | LCDC_BG_TILE_MAP_BIT,
    );

    assert_eq!(
        output_decoded_slice(&mut ppu, 92, background_slice(0), &vram),
        Some(BgDecodedSlice {
            tile_index: 1,
            attributes: Some(CgbBgTileAttributes::new(attributes)),
            tile_low: 0x55,
            tile_high: 0xAA,
        })
    );
}

#[test]
fn cgb_window_reads_that_start_on_a_wx_match_keep_the_previous_byte() {
    // Mealybug `m3_wx_4_change`, `m3_wx_5_change` and `m3_wx_6_change` on CGB-D.
    let vram = [
        (0x1800, 0x01),
        (0x10, 0x55),
        (0x11, 0xAA),
        (0x20, 0x0F),
        (0x21, 0x3C),
    ];
    for (rematch_dots, expected) in [
        (None, (0x01, 0x55, 0xAA)),
        (Some(1), (0x02, 0x0F, 0x3C)),
        (Some(2), (0x01, 0x55, 0xAA)),
        (Some(3), (0x01, 0x99, 0xAA)),
        (Some(4), (0x01, 0x55, 0xAA)),
        (Some(5), (0x01, 0x55, 0x55)),
    ] {
        let mut ppu = native_cgb_timeline_ppu(UNSIGNED_BG_LCDC);
        let timeline = &mut ppu.bg_pipeline_state.bg_fetch_timeline;
        timeline.previous_tile = BgFetchLatches {
            tile_index: 0x02,
            attributes: None,
            tile_high: 0x99,
        };
        timeline.first_window_slice = Some(BgFirstWindowSlice {
            fetch_x: 0,
            fetch_start_dot: 100,
        });
        timeline.window_rematch_dots = rematch_dots.map(|dots| 100 + dots).into_iter().collect();
        // Any register write makes the slice decode from its read dots.
        write_at(&mut ppu, 90, 0xFF42, 8);

        let decoded = output_decoded_slice(&mut ppu, 107, window_slice(0), &vram)
            .expect("a line with register writes must decode its slices");

        assert_eq!(
            (decoded.tile_index, decoded.tile_low, decoded.tile_high),
            expected,
            "rematch_dots={rematch_dots:?}"
        );
    }
}
