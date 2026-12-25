use super::*;

const LINE: u8 = 1;
const LIGHT_TILE: u8 = 0x10;
const DARK_TILE: u8 = 0x11;
pub(super) const MARK_TILE: u8 = 0x12;

pub(super) fn rig(model: ConsoleModel, lcdc: u8, wx: u8) -> PpuTestRig {
    let mut ppu = PpuTestRig::with_model(model);
    ppu.apply_startup_state(PpuStartupState {
        lcdc,
        stat: 0x80,
        scy: 0,
        scx: 0,
        ly: 0,
        lyc: 0,
        bgp: DMG_WINDOW_TEST_BGP,
        wy: 0,
        wx,
        obj_palette_read_policy: DmgObjPaletteReadPolicy::ReadAsFfUntilWritten,
    });
    for row in 0..8 {
        ppu.write_bg_tile_row(DARK_TILE, row, 0xFF, 0xFF);
        ppu.write_bg_tile_row(MARK_TILE, row, 0xFF, 0x00);
    }
    for column in 0..32 {
        ppu.write_bg_tilemap_entry(column, 0, LIGHT_TILE);
        ppu.write_window_tilemap_entry(column, 0, DARK_TILE);
    }
    ppu
}

fn first_x(pixels: &[u8], color: u8) -> Option<usize> {
    pixels.iter().position(|&pixel| pixel == color)
}

#[test]
fn dmg_window_tilemap_write_reaches_a_tile_index_read_up_to_four_dots_earlier() {
    // DocBoy `change_win_map_wx15` to `wx22`: LCDC.6 is set for eight dots and switches exactly one window tile.
    for (wx, expected_x) in (15..=22).zip([24, 25, 26, 27, 28, 29, 30, 23]) {
        let mut ppu = rig(ConsoleModel::GameBoy, 0xB1, wx);
        let pixels =
            run_line_with_writes(&mut ppu, LINE, &[(116, 0xFF40, 0xF1), (124, 0xFF40, 0xB1)]);

        assert_eq!(first_x(&pixels, 3), Some(expected_x), "wx={wx}");
        assert_eq!(
            pixels.iter().filter(|&&pixel| pixel == 3).count(),
            8,
            "wx={wx}"
        );
    }
}

#[test]
fn dmg_window_disable_keeps_a_committed_tile_and_resumes_at_the_lcd_column() {
    // DocBoy `window_bg_reprise_wx8` to `wx25`.
    let expected = [
        25, 26, 27, 28, 29, 30, 23, 24, 25, 26, 27, 28, 29, 30, 23, 24, 25, 26,
    ];
    for (wx, expected_x) in (8..=25).zip(expected) {
        let mut ppu = rig(ConsoleModel::GameBoy, 0xF1, wx);
        ppu.write_bg_tilemap_entry(3, 0, MARK_TILE);
        let pixels = run_line_with_writes(&mut ppu, LINE, &[(116, 0xFF40, 0xD1)]);

        assert_eq!(first_x(&pixels, 1), Some(expected_x), "wx={wx}");
        assert_eq!(pixels[expected_x - 1], 3, "wx={wx}");
        assert!(
            pixels[expected_x + 8..].iter().all(|&pixel| pixel == 0),
            "wx={wx}"
        );
    }
}

#[test]
fn cgb_wx_write_that_lands_right_after_the_match_dot_cancels_the_window() {
    // The match is on dot 91. Double speed comes from Gambatte `window/on_screen/late_wx_ds_1` and `_ds_2`.
    for (double_speed, write_dot, starts) in [
        (true, 91, false),
        (true, 93, true),
        (false, 92, false),
        (false, 93, true),
    ] {
        let mut ppu = rig(ConsoleModel::GameBoyColor, 0xF1, 7);
        ppu.set_cpu_double_speed(double_speed);
        let pixels = run_line_with_writes(&mut ppu, LINE, &[(write_dot, 0xFF4B, 0xFF)]);

        let expected = if starts { 3 } else { 0 };
        assert!(
            pixels.iter().all(|&pixel| pixel == expected),
            "double_speed={double_speed} write_dot={write_dot}"
        );
    }
}

#[test]
fn double_speed_window_match_keeps_its_mode3_length_without_a_write() {
    let mode0_start_dot = |double_speed| {
        let mut ppu = rig(ConsoleModel::GameBoyColor, 0xF1, 7);
        ppu.set_cpu_double_speed(double_speed);
        let pixels = run_line_with_writes(&mut ppu, LINE, &[]);
        assert!(pixels.iter().all(|&pixel| pixel == 3));
        ppu.current_mode0_start_dot()
    };
    assert_eq!(mode0_start_dot(true), mode0_start_dot(false));
}

#[test]
fn double_speed_scx_write_reaches_the_tile_that_hardware_has_not_read_yet() {
    // Gambatte `scx_during_m3/old/revoffset_3/scx_during_m3_ds_3` to `_ds_7`.
    for (write_dot, scx, expected_x) in [
        (87, 0xA0, 8),
        (93, 0xA0, 8),
        (95, 0xA0, 16),
        (229, 0x10, 144),
        (231, 0x10, 152),
        (237, 0x10, 152),
    ] {
        let mut ppu = rig(ConsoleModel::GameBoyColor, 0x91, 7);
        ppu.set_cpu_double_speed(true);
        for column in 20..32 {
            ppu.write_bg_tilemap_entry(column, 0, DARK_TILE);
        }
        let pixels = run_line_with_writes(&mut ppu, LINE, &[(write_dot, 0xFF43, scx)]);

        assert_eq!(
            first_x(&pixels, 3),
            Some(expected_x),
            "write_dot={write_dot}"
        );
    }
}

#[test]
fn dmg_window_at_wx_0_discards_scx_from_its_own_first_tile() {
    // DocBoy `window_wx0_scx0` to `scx7`.
    for (scx, expected_x) in (0..8).zip([9, 7, 6, 5, 4, 3, 2, 2]) {
        let mut ppu = rig(ConsoleModel::GameBoy, 0xF1, 0);
        ppu.write_window_tilemap_entry(2, 0, MARK_TILE);
        let pixels = run_line_with_writes(&mut ppu, LINE, &[(60, 0xFF43, scx)]);

        assert_eq!(first_x(&pixels, 1), Some(expected_x), "scx={scx}");
        assert!(
            pixels[..expected_x].iter().all(|&pixel| pixel == 3),
            "scx={scx}"
        );
    }
}

#[test]
fn dmg_window_disable_before_the_first_tile_index_read_repeats_the_next_background_column() {
    let mut ppu = rig(ConsoleModel::GameBoy, 0xF1, 15);
    ppu.write_bg_tilemap_entry(2, 0, MARK_TILE);
    let pixels = run_line_with_writes(&mut ppu, LINE, &[(103, 0xFF40, 0xD1)]);

    let mark_columns: Vec<_> = (0..pixels.len()).filter(|&x| pixels[x] == 1).collect();
    assert_eq!(mark_columns, (8..24).collect::<Vec<_>>());
}

#[test]
fn dmg_window_disable_inside_a_tile_fetch_leaves_a_background_row_in_the_remaining_reads() {
    // The window row reads `$F0`/`$0F` and the background row `$FF`/`$FF`.
    for (write_dot, expected) in [
        (104, [3, 3, 3, 3, 3, 3, 3, 3]),
        (106, [3, 3, 3, 3, 2, 2, 2, 2]),
        (108, [1, 1, 1, 1, 2, 2, 2, 2]),
    ] {
        let mut ppu = rig(ConsoleModel::GameBoy, 0xF1, 15);
        ppu.write_bg_tile_row(DARK_TILE, LINE, 0xF0, 0x0F);
        let pixels = run_line_with_writes(
            &mut ppu,
            LINE,
            &[(60, 0xFF42, 1), (write_dot, 0xFF40, 0xD1)],
        );

        assert_eq!(pixels[8..16], expected, "write_dot={write_dot}");
    }
}
