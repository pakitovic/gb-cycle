use super::*;

const SCREEN_WIDTH: usize = 160;
const FRAME_T_CYCLES: u32 = 70_224;
/// Every fourth pixel is color `0`, so a pixel taken from its neighbor shows up. `ashiepaws/scribbltests` draws the same pattern.
const TILE_ROW_PATTERN: u8 = 0xBB;

#[test]
fn dmg_background_follows_a_scx_value_that_never_changes_during_mode3() {
    let mut machine = halted_skip_boot_machine(ConsoleModel::GameBoy);
    machine.write_bus(0xFF40, 0x00);
    machine.step_t_cycle();
    for address in 0x8000..0x8010 {
        machine.write_bus(address, TILE_ROW_PATTERN);
    }
    for address in 0x9800..0x9C00 {
        machine.write_bus(address, 0x00);
    }
    machine.write_bus(0xFF47, 0xE4);
    machine.write_bus(0xFF40, 0x91);

    // The first frame after the LCD turns on is blank, so the second one is checked. Each line gets `SCX = LY` at the start of Mode 2.
    let mut current_ly = None;
    for _ in 0..2 * FRAME_T_CYCLES {
        machine.step_t_cycle();
        let ly = machine.ppu().snapshot().ly;
        if current_ly != Some(ly) {
            current_ly = Some(ly);
            machine.write_bus(0xFF43, ly);
        }
    }

    let (rows, _) = machine.ppu().framebuffer().as_chunks::<SCREEN_WIDTH>();
    for (scx, row) in rows.iter().enumerate() {
        let expected: [u8; SCREEN_WIDTH] =
            std::array::from_fn(|x| ((TILE_ROW_PATTERN >> (7 - (x + scx) % 8)) & 1) * 3);
        assert_eq!(row, &expected, "SCX = LY = {scx}");
    }
}
