use super::write_phase::{MARK_TILE, rig};
use super::*;

const WINDOW_ON_LCDC: u8 = 0xF1;
const WINDOW_OFF_LCDC: u8 = 0xD1;
/// Line dot of the last `LCDC.5` clear that stops a `WX = 16` window before it starts.
const MATCH_DOT: u16 = 102;

fn color_runs(pixels: &[u8]) -> Vec<(u8, usize)> {
    pixels
        .chunk_by(|left, right| left == right)
        .map(|run| (run[0], run.len()))
        .collect()
}

/// Runs a line with a color `1` background and a color `3` window at `WX = 16`. Clears `LCDC.5` at `clear_dot` and sets it again `reenable_dots` later.
fn cancelled_line(clear_dot: u16, reenable_dots: Option<u16>) -> Vec<(u8, usize)> {
    let mut ppu = rig(ConsoleModel::GameBoyColor, WINDOW_ON_LCDC, 16);
    for column in 0..32 {
        ppu.write_bg_tilemap_entry(column, 0, MARK_TILE);
    }
    let mut writes = vec![(clear_dot, 0xFF40, WINDOW_OFF_LCDC)];
    writes.extend(reenable_dots.map(|dots| (clear_dot + dots, 0xFF40, WINDOW_ON_LCDC)));
    color_runs(&run_line_with_writes(&mut ppu, 1, &writes))
}

#[test]
fn cgb_window_cancelled_before_its_first_tile_leaves_the_trace_of_the_dots_it_ran() {
    // Mealybug `m3_lcdc_win_en_change_multiple_wx`, CGB-C and CGB-D.
    let expected: [&[(u8, usize)]; 6] = [
        &[(1, 9), (0, 7), (1, 144)],
        &[(1, 16), (3, 9), (1, 135)],
        &[(1, 16), (3, 1), (1, 143)],
        &[(1, 16), (3, 1), (0, 8), (1, 135)],
        &[(1, 16), (3, 1), (1, 143)],
        &[(1, 9), (3, 8), (0, 8), (1, 135)],
    ];
    for (fetched_dots, runs) in (0..).zip(expected) {
        assert_eq!(
            cancelled_line(MATCH_DOT + fetched_dots, Some(8)),
            runs,
            "fetched_dots={fetched_dots}"
        );
    }
}

#[test]
fn cgb_cancelled_window_needs_the_reenable_right_after_wx_to_leave_later_pixels() {
    for reenable_dots in [None, Some(4), Some(12)] {
        for fetched_dots in 1..5 {
            assert_eq!(
                cancelled_line(MATCH_DOT + fetched_dots, reenable_dots),
                [(1, 160)],
                "fetched_dots={fetched_dots} reenable_dots={reenable_dots:?}"
            );
        }
        assert_eq!(
            cancelled_line(MATCH_DOT + 5, reenable_dots),
            [(1, 9), (3, 8), (1, 143)],
            "reenable_dots={reenable_dots:?}"
        );
    }
}

#[test]
fn cgb_window_match_with_the_next_background_tile_ready_leaves_no_blank_pixels() {
    let mut ppu = rig(ConsoleModel::GameBoyColor, WINDOW_ON_LCDC, 22);
    for column in 0..32 {
        ppu.write_bg_tilemap_entry(column, 0, MARK_TILE);
    }
    let pixels = run_line_with_writes(&mut ppu, 1, &[(MATCH_DOT + 6, 0xFF40, WINDOW_OFF_LCDC)]);

    assert_eq!(color_runs(&pixels), [(1, 160)]);
}
