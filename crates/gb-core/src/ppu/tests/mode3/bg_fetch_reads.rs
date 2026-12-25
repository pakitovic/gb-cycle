use super::super::*;
use crate::model::{HardwareRevision, OperatingMode};

const START_DOT: u16 = MODE2_DOTS + 40;
const UNSIGNED_BG_LCDC: u8 = LCDC_ENABLE_BIT | LCDC_BG_ENABLE_BIT | LCDC_BG_WINDOW_TILE_DATA_BIT;
const SIGNED_BG_LCDC: u8 = LCDC_ENABLE_BIT | LCDC_BG_ENABLE_BIT;
const OTHER_MAP_BG_LCDC: u8 = UNSIGNED_BG_LCDC | LCDC_BG_TILE_MAP_BIT;

fn cgb_ppu(revision: HardwareRevision, lcdc: u8) -> Ppu {
    let mut ppu = Ppu::new_with_revision(ConsoleModel::GameBoyColor, revision);
    ppu.apply_operating_mode_state(OperatingMode::GbCompatible);
    fetching_ppu(ppu, lcdc)
}

fn native_cgb_ppu(lcdc: u8) -> Ppu {
    let mut ppu = Ppu::new(ConsoleModel::GameBoyColor);
    ppu.apply_operating_mode_state(OperatingMode::Cgb);
    fetching_ppu(ppu, lcdc)
}

fn dmg_ppu(lcdc: u8) -> Ppu {
    fetching_ppu(Ppu::new(ConsoleModel::GameBoy), lcdc)
}

fn fetching_ppu(mut ppu: Ppu, lcdc: u8) -> Ppu {
    ppu.lcdc = lcdc;
    ppu.lcd_state = PpuLcdState::Enabled;
    ppu.line_dot = START_DOT;
    ppu.bg_pipeline_state.start_line(0);
    ppu.bg_pipeline_state.fetcher.start_background();
    ppu.reload_mode3_register_latches_from_mmio();
    ppu
}

/// Runs the six dots of a tile fetch. Each write commits at the end of its dot, counted from the start of the fetch, and is announced before as on the machine.
fn fetch_tile(ppu: &mut Ppu, writes: &[(u16, u16, u8)], vram: &[(usize, u8)]) -> BgCachedSlice {
    fetch_tile_with_lost_read(ppu, writes, vram, None)
}

fn fetch_tile_with_lost_read(
    ppu: &mut Ppu,
    writes: &[(u16, u16, u8)],
    vram: &[(usize, u8)],
    lost_dot: Option<u16>,
) -> BgCachedSlice {
    let mut bytes = [0; 0x4000];
    for &(address, value) in vram {
        bytes[address] = value;
    }
    let mut vram = crate::bus::VramDomain::from_bytes_for_model(ConsoleModel::GameBoyColor, &bytes);
    vram.set_acquired(BusMaster::Ppu, true);
    for dot in 0..6 {
        ppu.line_dot = START_DOT + dot;
        let announced_write = writes.iter().find_map(|&(write_dot, address, value)| {
            let t_cycles_to_commit = write_dot.checked_sub(dot)?;
            (t_cycles_to_commit < 4).then_some(CpuAnnouncedWrite {
                address,
                value,
                t_cycles_to_commit: t_cycles_to_commit as u8,
            })
        });
        ppu.set_announced_cpu_write(announced_write);
        ppu.bg_pipeline_state.window_read_lost = lost_dot == Some(dot);
        ppu.advance_bg_fetcher(&VramBusView::new(BusMaster::Ppu, &mut vram));
        for &(_, address, value) in writes.iter().filter(|write| write.0 == dot) {
            ppu.write_register(address, value);
        }
    }
    ppu.bg_pipeline_state.push.cached
}

fn planes(tile: BgCachedSlice) -> (u8, u8) {
    (tile.tile_low, tile.tile_high)
}

#[test]
fn scy_write_between_the_two_plane_reads_mixes_rows_on_dmg_and_up_to_cgb_c() {
    let vram = [(0x00, 0x11), (0x01, 0x22), (0x02, 0x33), (0x03, 0x44)];
    for (revision, expected) in [
        (HardwareRevision::CpuCgb0, (0x11, 0x44)),
        (HardwareRevision::CpuCgbC, (0x11, 0x44)),
        (HardwareRevision::CpuCgbD, (0x11, 0x22)),
        (HardwareRevision::CpuCgbE, (0x11, 0x22)),
    ] {
        let mut ppu = cgb_ppu(revision, UNSIGNED_BG_LCDC);

        assert_eq!(
            planes(fetch_tile(&mut ppu, &[(4, 0xFF42, 1)], &vram)),
            expected,
            "{revision:?}"
        );
    }

    let mut dmg = dmg_ppu(UNSIGNED_BG_LCDC);
    assert_eq!(
        planes(fetch_tile(&mut dmg, &[(6, 0xFF42, 1)], &vram)),
        (0x11, 0x44)
    );
}

#[test]
fn tile_index_read_sees_writes_up_to_its_own_dot_on_cgb_and_two_dots_later_on_dmg() {
    let vram = [(0x1800, 0x01), (0x1C00, 0x02), (0x10, 0x55), (0x20, 0xAA)];
    let cgb = || cgb_ppu(HardwareRevision::CpuCgbE, UNSIGNED_BG_LCDC);
    let dmg = || dmg_ppu(UNSIGNED_BG_LCDC);
    for (mut ppu, write_dot, expected_low) in [
        (cgb(), 1, 0xAA),
        (cgb(), 2, 0x55),
        (dmg(), 3, 0xAA),
        (dmg(), 4, 0x55),
    ] {
        let tile = fetch_tile(&mut ppu, &[(write_dot, 0xFF40, OTHER_MAP_BG_LCDC)], &vram);

        assert_eq!(
            tile.tile_low, expected_low,
            "{:?} write at dot {write_dot}",
            ppu.console_model
        );
    }
}

#[test]
fn dmg_plane_reads_follow_live_lcdc4_without_substituting_a_byte() {
    let vram = [(0x1800, 0x01), (0x0010, 0x55), (0x1010, 0xAA)];
    for (write_dot, expected_low) in [(5, 0xAA), (6, 0x55)] {
        let mut ppu = dmg_ppu(UNSIGNED_BG_LCDC);

        assert_eq!(
            fetch_tile(&mut ppu, &[(write_dot, 0xFF40, SIGNED_BG_LCDC)], &vram).tile_low,
            expected_low,
            "write at dot {write_dot}"
        );
    }
}

#[test]
fn clearing_lcdc4_on_a_plane_read_substitutes_the_byte_per_revision() {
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
        let mut ppu = cgb_ppu(revision, UNSIGNED_BG_LCDC);

        assert_eq!(
            fetch_tile(&mut ppu, &[(4, 0xFF40, SIGNED_BG_LCDC)], &vram).tile_low,
            expected_low,
            "{revision:?} tile {tile_index:#04x}"
        );
    }
}

#[test]
fn setting_lcdc4_on_a_plane_read_repeats_the_last_unsigned_tile_data_byte() {
    let mut ppu = cgb_ppu(HardwareRevision::CpuCgbC, SIGNED_BG_LCDC);
    ppu.bg_pipeline_state.tile_data_latches.unsigned_area = 0x3C;

    assert_eq!(
        planes(fetch_tile(
            &mut ppu,
            &[(4, 0xFF40, UNSIGNED_BG_LCDC)],
            &[(0x01, 0x77)]
        )),
        (0x3C, 0x77)
    );
    assert_eq!(
        ppu.bg_pipeline_state.tile_data_latches.unsigned_area, 0x77,
        "an unsigned read refreshes the latch"
    );
}

#[test]
fn tile_map_column_follows_live_scx_plus_the_pipeline_position() {
    // Tile n of the map holds index n, and the low plane of tile n is n.
    let vram: Vec<_> = (0..32)
        .flat_map(|tile| [(0x1800 + tile, tile as u8), (tile * 16, tile as u8)])
        .collect();
    for (scx, position, cgb_column, dmg_column) in
        [(16, 5, 2, 2), (18, 5, 2, 3), (19, 5, 3, 3), (0xFF, 9, 1, 1)]
    {
        for (mut ppu, column) in [
            (
                cgb_ppu(HardwareRevision::CpuCgbE, UNSIGNED_BG_LCDC),
                cgb_column,
            ),
            (dmg_ppu(UNSIGNED_BG_LCDC), dmg_column),
        ] {
            ppu.bg_pipeline_state.fetcher.background_column_offset =
                ppu.background_column_offset(position);

            assert_eq!(
                fetch_tile(&mut ppu, &[(0, 0xFF43, scx)], &vram).tile_low,
                column,
                "{:?} scx={scx} x={position}",
                ppu.console_model
            );
        }
    }
}

#[test]
fn first_tile_of_the_line_takes_its_column_from_scx_alone() {
    let vram = [(0x1801, 0x01), (0x1802, 0x02), (0x10, 0x55), (0x20, 0xAA)];
    for mut ppu in [
        cgb_ppu(HardwareRevision::CpuCgbE, UNSIGNED_BG_LCDC),
        dmg_ppu(UNSIGNED_BG_LCDC),
    ] {
        assert_eq!(
            fetch_tile(&mut ppu, &[(0, 0xFF43, 15)], &vram).tile_low,
            0x55
        );
    }
}

#[test]
fn native_cgb_tile_takes_its_attributes_from_the_live_tile_map() {
    let attributes = CGB_BG_ATTR_VRAM_BANK_BIT | CGB_BG_ATTR_Y_FLIP_BIT | 0x05;
    let vram = [
        (0x1C00, 0x01),
        (0x2000 + 0x1C00, attributes),
        (0x2000 + 0x001E, 0x55),
        (0x2000 + 0x001F, 0xAA),
    ];
    let mut ppu = native_cgb_ppu(UNSIGNED_BG_LCDC);

    let tile = fetch_tile(&mut ppu, &[(0, 0xFF40, OTHER_MAP_BG_LCDC)], &vram);

    assert_eq!(tile.tile_index, 1);
    assert_eq!(
        tile.cgb_bg_attrs,
        Some(CgbBgTileAttributes::new(attributes))
    );
    assert_eq!(planes(tile), (0x55, 0xAA));
}

#[test]
fn cgb_window_reads_that_end_on_a_wx_match_keep_the_previous_byte() {
    // Mealybug `m3_wx_4_change`, `m3_wx_5_change` and `m3_wx_6_change` on CGB-D.
    let vram = [
        (0x1800, 0x01),
        (0x10, 0x55),
        (0x11, 0xAA),
        (0x20, 0x0F),
        (0x21, 0x3C),
    ];
    for (lost_dot, expected) in [
        (None, (0x01, 0x55, 0xAA)),
        (Some(1), (0x02, 0x0F, 0x3C)),
        (Some(2), (0x01, 0x55, 0xAA)),
        (Some(3), (0x01, 0x99, 0xAA)),
        (Some(4), (0x01, 0x55, 0xAA)),
        (Some(5), (0x01, 0x55, 0x55)),
    ] {
        let mut ppu = native_cgb_ppu(UNSIGNED_BG_LCDC);
        // The bytes of the background tile that the window replaces stay on the bus.
        ppu.bg_pipeline_state.fetcher.tile_index = 0x02;
        ppu.bg_pipeline_state.tile_data_latches.plane = 0x99;
        ppu.bg_pipeline_state.fetcher.start_window(8);
        ppu.bg_pipeline_state.fetcher.stage = PpuBgFetcherStage::TileIndex;

        let tile = fetch_tile_with_lost_read(&mut ppu, &[], &vram, lost_dot);

        assert_eq!(
            (tile.tile_index, tile.tile_low, tile.tile_high),
            expected,
            "lost_dot={lost_dot:?}"
        );
    }
}

#[test]
fn object_fetch_that_freezes_the_last_dot_does_not_delay_the_high_plane_read() {
    let mut bytes = [0; 0x2000];
    bytes[0x01] = 0x22;
    bytes[0x03] = 0x44;
    let mut vram = crate::bus::VramDomain::from_bytes(&bytes);
    vram.set_acquired(BusMaster::Ppu, true);
    let mut ppu = dmg_ppu(UNSIGNED_BG_LCDC);
    for _ in 0..5 {
        ppu.advance_bg_fetcher(&VramBusView::new(BusMaster::Ppu, &mut vram));
    }

    ppu.finish_tile_data_high_read(&VramBusView::new(BusMaster::Ppu, &mut vram));
    ppu.write_register(0xFF42, 1);
    ppu.advance_bg_fetcher(&VramBusView::new(BusMaster::Ppu, &mut vram));

    assert_eq!(ppu.bg_pipeline_state.push.cached.tile_high, 0x22);
    assert!(!ppu.bg_pipeline_state.fetcher.tile_high_read);
}
