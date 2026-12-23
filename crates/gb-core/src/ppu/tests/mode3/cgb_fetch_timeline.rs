use super::super::*;
use crate::model::{HardwareRevision, OperatingMode};

const FIRST_SLICE_START_DOT: u16 = MODE2_DOTS + 4;
const SECOND_SLICE_START_DOT: u16 = FIRST_SLICE_START_DOT + 8;
const UNSIGNED_BG_LCDC: u8 = LCDC_ENABLE_BIT | LCDC_BG_ENABLE_BIT | LCDC_BG_WINDOW_TILE_DATA_BIT;
const SIGNED_BG_LCDC: u8 = LCDC_ENABLE_BIT | LCDC_BG_ENABLE_BIT;

fn timeline_ppu(revision: HardwareRevision, lcdc: u8) -> Ppu {
    let mut ppu = Ppu::new_with_revision(ConsoleModel::GameBoyColor, revision);
    ppu.apply_operating_mode_state(OperatingMode::GbCompatible);
    ppu.lcdc = lcdc;
    ppu.lcd_state = PpuLcdState::Enabled;
    ppu.line_dot = MODE2_DOTS;
    ppu.bg_pipeline_state.start_line(0);
    ppu.start_cgb_fetch_timeline_line();
    ppu.reload_mode3_register_latches_from_mmio();
    ppu.bg_pipeline_state
        .cgb_fetch_timeline
        .current_slice_start_dot = SECOND_SLICE_START_DOT;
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

/// Outputs the first pixel of `slice` at `line_dot` and returns the two planes decoded for it.
fn output_slice(
    ppu: &mut Ppu,
    line_dot: u16,
    slice: BgCachedSlice,
    vram: &[(usize, u8)],
) -> (u8, u8) {
    let mut bytes = [0; 0x2000];
    for &(address, value) in vram {
        bytes[address] = value;
    }
    let mut vram = crate::bus::VramDomain::from_bytes(&bytes);
    vram.set_acquired(BusMaster::Ppu, true);
    ppu.line_dot = line_dot;
    ppu.cgb_fetch_timeline_pixel(slice, 0, &VramBusView::new(BusMaster::Ppu, &mut vram));
    let decoded = ppu
        .bg_pipeline_state
        .cgb_fetch_timeline
        .visible_slice
        .expect("a visible pixel must decode its slice");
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
        output_slice(&mut ppu, 92, background_slice(0), &vram);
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
    output_slice(&mut ppu, 92, background_slice(0), &vram);
    output_slice(&mut ppu, 99, background_slice(0), &vram);
    // An object stalls the second slice's first pixel, but the third slice starts its fetch at dot 100 anyway.
    output_slice(&mut ppu, 111, background_slice(8), &vram);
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
        output_slice(&mut ppu, 92, background_slice(0), &vram);
        write_at(&mut ppu, 110, 0xFF42, 3);
        ppu.line_dot = 120;
        ppu.record_cgb_first_window_slice_fetch_start(0);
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
                .cgb_fetch_timeline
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
    ppu.record_cgb_obj_tile_data_read(0x3C);
    // This object read comes after the slice in flight has finished, so it must not reach it.
    ppu.line_dot = FIRST_SLICE_START_DOT + 2;
    ppu.record_cgb_obj_tile_data_read(0xFF);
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
            .cgb_fetch_timeline
            .current_slice_start_dot = 0;
        for dropped in 1..=8 - scx {
            ppu.bg_pipeline_state.current_transfer_x = dropped;
            ppu.line_dot = 90 + u16::from(dropped);
            ppu.record_cgb_hidden_pixel_drop();
        }

        assert_eq!(
            ppu.bg_pipeline_state
                .cgb_fetch_timeline
                .current_slice_start_dot,
            91 + u16::from(8 - scx)
        );
    }
}
