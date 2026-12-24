use super::*;

const WINDOW_ON: u8 = 0xF1;
const WINDOW_OFF: u8 = 0xD1;
const LCDC: u16 = 0xFF40;
const WY: u16 = 0xFF4A;
const WINDOW_TILE: u8 = 0x11;

/// Background color 0, window color 3.
fn rig(model: ConsoleModel, lcdc: u8, wy: u8, wx: u8) -> PpuTestRig {
    let mut ppu = PpuTestRig::with_model(model);
    ppu.apply_startup_state(PpuStartupState {
        lcdc,
        stat: 0x80,
        scy: 0,
        scx: 0,
        ly: 0,
        lyc: 0,
        bgp: DMG_WINDOW_TEST_BGP,
        wy,
        wx,
        obj_palette_read_policy: DmgObjPaletteReadPolicy::ReadAsFfUntilWritten,
    });
    for row in 0..8 {
        ppu.write_bg_tile_row(WINDOW_TILE, row, 0xFF, 0xFF);
    }
    for row in 0..32 {
        for column in 0..32 {
            ppu.write_window_tilemap_entry(column, row, WINDOW_TILE);
        }
    }
    ppu
}

/// Runs to the HBlank of `line` with one CPU write that commits at the end of the given dot, announced as on the machine at normal speed.
fn run_to_hblank(ppu: &mut PpuTestRig, line: u8, write: (u8, u16, u16, u8)) {
    let (write_line, write_dot, address, value) = write;
    while ppu.ly != line || ppu.line_dot < MODE2_DOTS {
        step(ppu, write_line, write_dot, address, value);
    }
    while ppu.current_access_mode() != PpuAccessMode::HBlank {
        step(ppu, write_line, write_dot, address, value);
    }
}

fn step(ppu: &mut PpuTestRig, write_line: u8, write_dot: u16, address: u16, value: u8) {
    if (ppu.ly, ppu.line_dot) == (write_line, write_dot) {
        ppu.write_register(address, value);
    }
    let t_cycles_to_commit = write_dot.wrapping_sub(ppu.line_dot + 1);
    let announced = (ppu.ly == write_line && t_cycles_to_commit < 4).then_some(CpuAnnouncedWrite {
        address,
        value,
        t_cycles_to_commit: t_cycles_to_commit as u8,
    });
    ppu.set_announced_cpu_write(announced);
    ppu.tick();
}

/// First window pixel of the line, if the window is on it.
fn window_x(ppu: &PpuTestRig) -> Option<usize> {
    ppu.current_scanline_bg_pixels
        .iter()
        .position(|&pixel| pixel == 3)
}

#[test]
fn wy_frame_latch_samples_the_current_line_on_dot_450() {
    // The write commits 2 dots (DMG) or 1 dot (CGB) after the last sample that still sees it.
    for (model, last_seen_dot) in [
        (ConsoleModel::GameBoy, 452),
        (ConsoleModel::GameBoyColor, 451),
    ] {
        for (write_dot, latched) in [(last_seen_dot, true), (last_seen_dot + 1, false)] {
            let mut ppu = rig(model, WINDOW_ON, 200, 7);
            run_to_hblank(&mut ppu, 6, (5, write_dot, WY, 5));
            assert_eq!(
                ppu.window_state.wy_triggered, latched,
                "{model:?} dot {write_dot}"
            );
            assert_eq!(window_x(&ppu), latched.then_some(0));
        }
    }
}

#[test]
fn cgb_line_0_forgets_a_wy_that_changes_up_to_dot_3() {
    // Gambatte `late_wy_lcdoffset1_1`.
    for (write_dot, latched) in [(3, false), (4, true)] {
        let mut ppu = rig(ConsoleModel::GameBoyColor, WINDOW_ON, 0, 7);
        ppu.advance_until_line_start(1);
        run_to_hblank(&mut ppu, 0, (0, write_dot, WY, 200));
        assert_eq!(ppu.window_state.wy_triggered, latched, "dot {write_dot}");
    }
}

#[test]
fn wy_frame_latch_needs_lcdc5_on_the_matching_line() {
    for model in [ConsoleModel::GameBoy, ConsoleModel::GameBoyColor] {
        let mut ppu = rig(model, WINDOW_OFF, 3, 7);
        run_to_hblank(&mut ppu, 6, (5, 1, LCDC, WINDOW_ON));
        assert_eq!(window_x(&ppu), None, "{model:?}");
    }
}

#[test]
fn wy_match_on_any_dot_of_the_line_lasts_for_the_frame() {
    // DocBoy `window_trigger_win_disabled_blink_enabled` and `window_trigger_wy_blink_during_oam_scan`.
    for model in [ConsoleModel::GameBoy, ConsoleModel::GameBoyColor] {
        let mut lcdc5_blink = rig(model, WINDOW_OFF, 5, 7);
        run_to_hblank(&mut lcdc5_blink, 5, (5, 1, LCDC, WINDOW_OFF));
        lcdc5_blink.write_register(LCDC, WINDOW_ON);
        lcdc5_blink.tick_n(20);
        lcdc5_blink.write_register(LCDC, WINDOW_OFF);
        run_to_hblank(&mut lcdc5_blink, 6, (6, 1, LCDC, WINDOW_ON));
        assert_eq!(window_x(&lcdc5_blink), Some(0), "{model:?}");

        let mut wy_blink = rig(model, WINDOW_ON, 200, 7);
        wy_blink.advance_until_line_start(5);
        wy_blink.tick_n(37);
        wy_blink.write_register(WY, 5);
        wy_blink.tick_n(20);
        wy_blink.write_register(WY, 200);
        run_to_hblank(&mut wy_blink, 6, (6, 1, WY, 200));
        assert_eq!(window_x(&wy_blink), Some(0), "{model:?}");
    }
}

#[test]
fn live_wy_match_starts_the_window_in_the_middle_of_mode3() {
    for model in [ConsoleModel::GameBoy, ConsoleModel::GameBoyColor] {
        let mut ppu = rig(model, WINDOW_ON, 200, 80);
        run_to_hblank(&mut ppu, 5, (5, 120, WY, 5));
        assert_eq!(window_x(&ppu), Some(73), "{model:?}");
    }
}

#[test]
fn lcdc5_set_one_dot_after_the_match_starts_the_dmg_window_one_pixel_later() {
    // With `WX = 27` the match is on line dot 111. Without the window, pixel 20 goes out on dot 112.
    for (model, starts) in [
        (ConsoleModel::GameBoy, [Some(20), Some(21), None]),
        (ConsoleModel::GameBoyColor, [Some(20), None, None]),
    ] {
        let lead = if model == ConsoleModel::GameBoy { 3 } else { 1 };
        for (dots_late, expected_x) in starts.into_iter().enumerate() {
            let mut ppu = rig(model, WINDOW_ON, 0, 27);
            ppu.advance_until_line_start(4);
            ppu.write_register(LCDC, WINDOW_OFF);
            run_to_hblank(
                &mut ppu,
                4,
                (4, 111 + lead + dots_late as u16, LCDC, WINDOW_ON),
            );
            assert_eq!(
                window_x(&ppu),
                expected_x,
                "{model:?} {dots_late} dots late"
            );
        }
    }
}

#[test]
fn clearing_lcdc5_during_the_cgb_activation_returns_to_the_background_without_window_pixels() {
    let mut ppu = rig(ConsoleModel::GameBoyColor, WINDOW_ON, 0, 27);
    run_to_hblank(&mut ppu, 4, (4, 115, LCDC, WINDOW_OFF));

    assert_eq!(window_x(&ppu), None);
    // Mode 3 keeps only the dots already lost, out of the six of a full activation.
    let extra_dots = ppu.current_mode0_start_dot() - MODE0_START_DOT;
    assert!((1..6).contains(&extra_dots), "{extra_dots}");
}

#[test]
fn dmg_wx_166_costs_two_window_rows_per_line_and_one_more_per_reenable() {
    let row_on_line_3 = |write| {
        let mut ppu = rig(ConsoleModel::GameBoy, WINDOW_ON, 0, 166);
        run_to_hblank(&mut ppu, 3, write);
        ppu.bg_pipeline_state.window_active_line_counter
    };
    let without_write = row_on_line_3((200, 0, LCDC, 0));

    let mut ppu = rig(ConsoleModel::GameBoy, WINDOW_ON, 0, 166);
    run_to_hblank(&mut ppu, 2, (2, 300, LCDC, WINDOW_OFF));
    ppu.write_register(LCDC, WINDOW_OFF);
    run_to_hblank(&mut ppu, 3, (2, 400, LCDC, WINDOW_ON));
    assert_eq!(
        ppu.bg_pipeline_state.window_active_line_counter,
        without_write + 1
    );
}
