use super::super::*;

struct TileSelPhaseCase {
    sprite_x: u8,
    expected: [u8; 24],
}

fn new_dmg_lcdc_tile_sel_replay_ppu(sprite_x: u8) -> PpuTestRig {
    let mut ppu = PpuTestRig::dmg();
    ppu.write_oam_entry(0, 26, sprite_x, 0);
    ppu.apply_startup_state(PpuStartupState {
        lcdc: 0x00,
        stat: 0xA4,
        scy: 0x00,
        scx: 0x00,
        ly: 0,
        lyc: 0x00,
        bgp: 0xE4,
        wy: 0x96,
        wx: 0x00,
        obj_palette_read_policy: DmgObjPaletteReadPolicy::ReadAsFfUntilWritten,
    });
    ppu.write_register(0xFF40, 0x83);
    ppu
}

#[test]
fn sprite_coupled_line10_tile_sel_replay_matches_trace_signature() {
    let mut ppu = new_dmg_lcdc_tile_sel_replay_ppu(1);

    ppu.advance_until_tile_sel_replay_position(10, 85);

    let startup = ppu.snapshot();
    assert_eq!(startup.visible_lcdc, 0x83);
    assert_eq!(startup.pipeline_lcdc, 0x83);
    assert_eq!(startup.visible_pixels_output, 0);
    assert_eq!(startup.bg_current_transfer_x, 1);
    assert!(startup.bg_fill_pending);
    assert_eq!(startup.bg_fill_startup_dummy_pixels, 7);
    assert_eq!(startup.bg_startup_fifo_placeholders, 7);
    assert_eq!(startup.selected_sprites.len(), 1);
    assert_eq!(
        startup.bg_startup_fetch_seam,
        PpuBgStartupFetchSeamSnapshot::PostAlignment {
            first_real_push_skips_entry_delay: true,
            next_startup_continuation_slice: PpuBgStartupContinuationSliceSnapshot::VisibleTile2,
            startup_continuation_visible_tiles_remaining: 2,
            delayed_background_tileindex_read_tiles_remaining: 1,
            delayed_background_tilemap_tiles_remaining: 0,
            delayed_background_tiledata_tiles_remaining: 1,
        }
    );
}

fn dmg_tile_sel_replay_background_row(sprite_x: u8) -> [u8; 24] {
    let mut ppu = new_dmg_lcdc_tile_sel_replay_ppu(sprite_x);

    for row in 0..BG_TILE_WIDTH {
        ppu.write_bg_tile_row(0, row, 0xFF, 0xFF);
        let signed_tile_row = 0x1000 + row as usize * TILE_ROW_BYTES as usize;
        ppu.vram_bytes[signed_tile_row] = 0x00;
        ppu.vram_bytes[signed_tile_row + 1] = 0x00;
    }

    ppu.advance_until_tile_sel_replay_position(10, 85);
    ppu.blank_frame_active = false;
    ppu.refresh_visible_output();
    while !(ppu.snapshot().ly == 10 && ppu.snapshot().visible_pixels_output == 24) {
        apply_tile_sel_line_write_replay(&mut ppu);
        assert!(ppu.t_cycle < 12_000);
        ppu.tick();
    }

    let row = ppu.snapshot().current_scanline_pixels;
    let bg_start = sprite_x as usize;
    let mut sample = [0; 24];
    sample.copy_from_slice(&row[bg_start..bg_start + 24]);
    sample
}

#[test]
fn sprite_coupled_tile_sel_replay_matches_curated_background_windows() {
    let cases = [
        TileSelPhaseCase {
            sprite_x: 5,
            expected: [
                0, 0, 0, 2, 2, 2, 2, 2, 2, 2, 2, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0,
            ],
        },
        TileSelPhaseCase {
            sprite_x: 8,
            expected: [0; 24],
        },
        TileSelPhaseCase {
            sprite_x: 13,
            expected: [
                0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            ],
        },
        TileSelPhaseCase {
            sprite_x: 16,
            expected: [
                3, 3, 3, 3, 3, 3, 3, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            ],
        },
    ];

    for case in cases {
        assert_eq!(
            dmg_tile_sel_replay_background_row(case.sprite_x),
            case.expected,
            "sprite_x={}",
            case.sprite_x,
        );
    }
}
