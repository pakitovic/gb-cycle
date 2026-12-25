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
