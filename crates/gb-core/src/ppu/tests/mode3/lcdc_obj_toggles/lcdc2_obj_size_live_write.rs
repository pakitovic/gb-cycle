use super::super::super::fixtures::run_line_with_writes;
use super::fixtures::*;
use super::*;

const LINE: u8 = 9;
const TALL: u8 = 0x87;
const SMALL: u8 = 0x83;

/// One sprite on `LINE`, which crosses its lower half or, when it is flipped, its upper one. Every plane read as `8x16` sets its bit of the pixel color and every one read as `8x8` clears it.
fn rig(model: ConsoleModel, sprite_x: u8, attributes: u8, lcdc: u8) -> PpuTestRig {
    let mut ppu = PpuTestRig::with_model(model);
    ppu.apply_startup_state(dmg_mode3_startup_state(lcdc, 0, 0));
    let (sprite_y, tall_row) = if attributes & CGB_OBJ_ATTR_Y_FLIP_BIT != 0 {
        (24, 6)
    } else {
        (16, 1)
    };
    ppu.write_oam_entry_with_attributes(0, sprite_y, sprite_x, 0x10, attributes);
    ppu.write_bg_tile_row(0x11, tall_row, 0xFF, 0xFF);
    ppu
}

#[test]
fn each_obj_plane_read_uses_the_lcdc2_of_its_own_dot() {
    for (model, lead) in [(ConsoleModel::GameBoy, 3), (ConsoleModel::GameBoyColor, 0)] {
        for sprite_x in [16, 19, 24, 33] {
            for attributes in [0x00, CGB_OBJ_ATTR_Y_FLIP_BIT] {
                let dots = record_obj_line_dots(&mut rig(model, sprite_x, attributes, TALL), LINE);
                let [low_read, high_read] = dots.plane_reads;
                assert_eq!(high_read, low_read + 2);
                for write_dot in low_read - 1..=high_read + 5 {
                    let mut ppu = rig(model, sprite_x, attributes, TALL);
                    run_line_with_writes(&mut ppu, LINE, &[(write_dot, 0xFF40, SMALL)]);

                    let low_is_tall = u8::from(write_dot > low_read + lead);
                    let high_is_tall = u8::from(write_dot > high_read + lead);
                    let first = usize::from(sprite_x - 8);
                    assert_eq!(
                        ppu.current_scanline_pixels[first..first + 8],
                        [low_is_tall | high_is_tall << 1; 8],
                        "{model:?} x={sprite_x} attributes={attributes:#04X} write={write_dot} reads={low_read},{high_read}",
                    );
                }
            }
        }
    }
}

#[test]
fn a_size_change_undone_before_the_obj_fetch_leaves_the_sprite_as_selected() {
    let dots = record_obj_line_dots(&mut rig(ConsoleModel::GameBoy, 33, 0, TALL), LINE);
    let mut ppu = rig(ConsoleModel::GameBoy, 33, 0, TALL);
    run_line_with_writes(
        &mut ppu,
        LINE,
        &[
            (dots.plane_reads[0] - 12, 0xFF40, SMALL),
            (dots.plane_reads[0] - 4, 0xFF40, TALL),
        ],
    );

    assert_eq!(ppu.current_scanline_pixels[25..33], [3; 8]);
}

#[test]
fn obj_fetch_wraps_the_row_to_the_current_height() {
    let mut ppu = PpuTestRig::dmg();
    ppu.apply_startup_state(dmg_mode3_startup_state(TALL, 12, 0));
    let sprite = obj_toggle_sprite(0, 16, 24, 0x11, 0x00);
    let y_flipped = obj_toggle_sprite(0, 16, 24, 0x11, CGB_OBJ_ATTR_Y_FLIP_BIT);

    assert_eq!(ppu.obj_fetch_tile_index_and_row(sprite, 8), (0x11, 4));
    assert_eq!(ppu.obj_fetch_tile_index_and_row(y_flipped, 8), (0x11, 3));
    assert_eq!(ppu.obj_fetch_tile_index_and_row(sprite, 16), (0x11, 4));
    assert_eq!(ppu.obj_fetch_tile_index_and_row(y_flipped, 16), (0x10, 3));
}

#[test]
fn obj_pipeline_state_queues_each_sprite_once_and_resets_its_fetch() {
    let sprite = obj_toggle_sprite(2, 16, 24, 0x11, 0x20);
    let owner = ObjHitOwnership {
        match_x: 24,
        phase: ObjHitPhase::Visible,
    };
    let mut state = ObjPipelineState::default();

    state.queue_fetch_hit(2, owner);
    state.queue_fetch_hit(2, owner);
    assert!(state.pending_hits_own_current_dot(owner));
    assert_eq!(state.pop_pending_fetch_hit(), Some(2));
    assert!(!state.pending_hits_own_current_dot(owner));

    state.start_fetch(2, sprite);
    assert_eq!(state.fetch.stage, PpuObjFetcherStage::Startup);
    assert_eq!(state.fetch.sprite_slot, 2);
    assert_eq!(state.fetch.sprite, Some(sprite));
    assert_eq!(state.fetch.resolved_tile_index, None);
    assert_eq!(state.fetch.resolved_tile_row, None);

    state.queue_fetch_hit(2, owner);
    assert_eq!(state.pending_sprite_slots.len(), 0);

    state.mark_fetched(2);
    assert!(state.has_fetched(2));
    state.mode3_line_start_obj_height = 16;
    state.late_metadata_word = Some((0x11, 0x20));
    state.reset();
    assert!(!state.has_fetched(2));
    assert_eq!(state.pending_match_x, None);
    assert_eq!(state.mode3_line_start_obj_height, 8);
    assert_eq!(state.late_metadata_word, None);
}
