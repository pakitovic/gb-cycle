use super::*;

fn mode2_scan_rig(model: ConsoleModel) -> PpuTestRig {
    PpuTestRig::with_model(model).with_startup_state(PpuStartupState {
        lcdc: 0x80,
        stat: 0x82,
        scy: 0x00,
        scx: 0x00,
        ly: 0x00,
        lyc: 0x00,
        bgp: 0x00,
        wy: 0x00,
        wx: 0x00,
        obj_palette_read_policy: DmgObjPaletteReadPolicy::ReadAsFfUntilWritten,
    })
}

fn dmg_mode2_scan_rig() -> PpuTestRig {
    mode2_scan_rig(ConsoleModel::GameBoy)
}

#[test]
fn mode2_scans_oam_in_order_and_caps_the_selected_list_at_ten_entries() {
    let mut oam_bytes = [0; 160];

    for index in 0..12 {
        let x = match index {
            0 => 0,
            1 => 168,
            _ => 8 + index,
        };
        write_oam_entry(&mut oam_bytes, index, 16, x, 0x20 + index);
    }
    write_oam_entry(&mut oam_bytes, 20, 8, 32, 0x99);

    let mut ppu = dmg_mode2_scan_rig().with_oam(oam_bytes);
    ppu.tick_n(80);

    let snapshot = ppu.snapshot();
    assert_eq!(snapshot.mode2_scanned_entries, 40);
    assert_eq!(snapshot.selected_sprites.len(), 10);
    assert_eq!(
        snapshot
            .selected_sprites
            .iter()
            .map(|sprite| sprite.oam_index)
            .collect::<Vec<_>>(),
        vec![0, 1, 2, 3, 4, 5, 6, 7, 8, 9]
    );
    assert_eq!(snapshot.selected_sprites[0].x, 0);
    assert_eq!(snapshot.selected_sprites[1].x, 168);
}

#[test]
fn mode2_oam_dma_reuses_the_last_latched_word_for_selection() {
    for model in [ConsoleModel::GameBoy, ConsoleModel::GameBoyColor] {
        let mut ppu = mode2_scan_rig(model);
        ppu.write_oam_entry(0, 16, 24, 0x20);
        ppu.write_oam_entry(1, 0, 0, 0x21);
        ppu.tick_n(2);
        ppu.set_dma_active(true);
        ppu.tick_n(2);

        let snapshot = ppu.snapshot();
        assert_eq!(snapshot.mode2_scanned_entries, 2);
        assert_eq!(snapshot.selected_sprites.len(), 2);
        assert_eq!(snapshot.selected_sprites[1].oam_index, 1);
        assert_eq!(snapshot.selected_sprites[1].y, 16);
        assert_eq!(snapshot.selected_sprites[1].x, 24);
    }
}

#[test]
fn a_byte_held_on_the_oam_bus_mixes_into_every_mode2_and_mode3_read() {
    let mut ppu = dmg_mode2_scan_rig()
        .with_dma_active(true)
        .with_dma_conflict(Some(PpuDmaOamConflict::held(0xFE02, 0x1A)));
    ppu.write_oam_entry(0, 0, 0, 0x30);
    ppu.oam_bytes[3] = 0x40;
    ppu.write_oam_entry(1, 0x10, 0x20, 0x21);
    ppu.ly = 0x38 - 16;
    ppu.tick_n(4);

    // `($30 | $1A) & $FC` and `$40 | $1A`, as in Mooneye `madness/mgb_oam_dma_halt_sprites`.
    let snapshot = ppu.snapshot();
    assert_eq!(snapshot.selected_sprites.len(), 2);
    for sprite in &snapshot.selected_sprites {
        assert_eq!((sprite.y, sprite.x), (0x38, 0x5A));
    }

    let sprite = snapshot.selected_sprites[1];
    let mut oam = crate::bus::OamDomain::from_bytes(&ppu.oam_bytes);
    let oam = OamBusView::new(BusMaster::Ppu, &mut oam);
    assert_eq!(
        read_obj_fetch_sprite_metadata(&oam, sprite, ppu.dma_oam_conflict),
        (0x38, 0x5A)
    );
}

#[test]
fn mode2_scanline_reset_preserves_the_latched_mode2_yx_word_for_dma_blocked_reads() {
    let mut ppu = dmg_mode2_scan_rig()
        .with_dma_active(true)
        .with_dma_conflict(None);
    ppu.write_oam_entry(0, 0, 0, 0x20);
    ppu.mode2_scan_state.latch_mode2_yx_word(16, 79);
    ppu.mode2_scan_state.reset_scanline();
    ppu.tick_n(2);

    let snapshot = ppu.snapshot();
    assert_eq!(snapshot.mode2_scanned_entries, 1);
    assert_eq!(snapshot.selected_sprites.len(), 1);
    assert_eq!(snapshot.selected_sprites[0].oam_index, 0);
    assert_eq!(snapshot.selected_sprites[0].y, 16);
    assert_eq!(snapshot.selected_sprites[0].x, 79);
}

#[test]
fn late_obj_metadata_fetch_replaces_the_word_that_dma_blocked_scans_reuse() {
    let mut ppu = dmg_mode2_scan_rig();
    ppu.write_oam_entry_with_attributes(0, 0, 0, 16, 0x5A);
    ppu.mode2_scan_state.latch_mode2_yx_word(16, 79);

    let mut oam = crate::bus::OamDomain::from_bytes(&ppu.oam_bytes);
    oam.set_acquired(BusMaster::Ppu, true);
    let resolved = ppu.resolve_obj_fetch_sprite(
        &OamBusView::new(BusMaster::Ppu, &mut oam),
        PpuSelectedSprite {
            oam_index: 0,
            y: 0,
            x: 0,
            tile_index: 0,
            attributes: 0,
        },
        None,
    );

    assert_eq!(resolved.tile_index, 16);
    assert_eq!(resolved.attributes, 0x5A);
    assert_eq!(
        ppu.mode2_scan_state.latched_mode2_yx_word(),
        Some((16, 0x5A))
    );
    assert_eq!(ppu.obj_pipeline_state.late_metadata_word, Some((16, 0x5A)));

    ppu.set_dma_active(true);
    ppu.tick_n(2);

    let snapshot = ppu.snapshot();
    assert_eq!(snapshot.mode2_scanned_entries, 1);
    assert_eq!(snapshot.selected_sprites.len(), 1);
    assert_eq!(snapshot.selected_sprites[0].oam_index, 0);
    assert_eq!(snapshot.selected_sprites[0].y, 16);
    assert_eq!(snapshot.selected_sprites[0].x, 0x5A);
}

#[test]
fn only_the_dmg_family_skips_object_fetches_while_lcdc1_is_clear() {
    let mode0_start_dot = |model: ConsoleModel, lcdc: u8, sprite_y: u8| {
        let mut ppu = PpuTestRig::with_model(model).with_startup_state(PpuStartupState {
            lcdc,
            stat: 0x82,
            scy: 0x00,
            scx: 0x00,
            ly: 0x00,
            lyc: 0x00,
            bgp: 0x00,
            wy: 0x00,
            wx: 0x00,
            obj_palette_read_policy: DmgObjPaletteReadPolicy::ReadAsFfUntilWritten,
        });
        ppu.write_oam_entry(0, sprite_y, 0xA0, 0);
        ppu.advance_until_hblank();
        ppu.snapshot().line_dot
    };

    for (model, fetches_hidden_objects) in [
        (ConsoleModel::GameBoy, false),
        (ConsoleModel::GameBoyColor, true),
    ] {
        let without_object = mode0_start_dot(model, 0x91, 0xA0);
        assert_eq!(
            mode0_start_dot(model, 0x91, 16) > without_object,
            fetches_hidden_objects
        );
        assert!(mode0_start_dot(model, 0x93, 16) > without_object);
    }
}

#[test]
fn resetting_the_obj_pipeline_clears_the_separate_late_metadata_word() {
    let mut ppu = PpuTestRig::dmg();
    ppu.obj_pipeline_state.late_metadata_word = Some((0x12, 0x34));

    ppu.obj_pipeline_state.reset();

    assert_eq!(ppu.obj_pipeline_state.late_metadata_word, None);
}

#[test]
fn mode2_uses_the_live_lcdc2_size_when_each_oam_entry_is_scanned() {
    let mut ppu = dmg_mode2_scan_rig();
    ppu.write_oam_entry(0, 0, 24, 0x10);
    ppu.write_oam_entry(1, 1, 32, 0x11);
    ppu.tick_n(2);
    assert!(ppu.snapshot().selected_sprites.is_empty());

    ppu.write_register(0xFF40, 0x84);
    ppu.tick_n(2);

    let snapshot = ppu.snapshot();
    assert_eq!(snapshot.mode2_scanned_entries, 2);
    assert_eq!(snapshot.selected_sprites.len(), 1);
    assert_eq!(snapshot.selected_sprites[0].oam_index, 1);
    assert_eq!(snapshot.selected_sprites[0].y, 1);
}

#[test]
fn current_mode2_oam_row_tracks_the_live_four_dot_slices() {
    let mut ppu = dmg_mode2_scan_rig();

    assert_eq!(ppu.snapshot().current_oam_scan_row, Some(0));

    ppu.tick_n(5);

    assert_eq!(ppu.snapshot().current_oam_scan_row, Some(1));

    ppu.tick_n(76);

    let drawing = ppu.snapshot();
    assert_eq!(drawing.mode, PpuAccessMode::Drawing);
    assert_eq!(drawing.current_oam_scan_row, None);
}

#[test]
fn first_oam_row_is_immune_to_basic_read_and_write_corruption_patterns() {
    let mut ppu = Ppu::new(ConsoleModel::GameBoy);
    let mut read_oam = [0; 160];
    let mut write_oam = [0; 160];

    write_oam_corruption_row(&mut read_oam, 0, [0x1357, 0x2468, 0xAAAA, 0xBBBB]);
    write_oam_corruption_row(&mut write_oam, 0, [0x1357, 0x2468, 0xAAAA, 0xBBBB]);

    ppu.apply_startup_state(PpuStartupState {
        lcdc: 0x80,
        stat: 0x82,
        scy: 0x00,
        scx: 0x00,
        ly: 0x00,
        lyc: 0x00,
        bgp: 0x00,
        wy: 0x00,
        wx: 0x00,
        obj_palette_read_policy: DmgObjPaletteReadPolicy::ReadAsFfUntilWritten,
    });

    assert!(ppu.apply_oam_corruption_event(OamCorruptionEventKind::Read, &mut read_oam));
    assert_eq!(
        &read_oam[..8],
        &[0x57, 0x13, 0x68, 0x24, 0xAA, 0xAA, 0xBB, 0xBB]
    );

    assert!(ppu.apply_oam_corruption_event(OamCorruptionEventKind::Write, &mut write_oam));
    assert_eq!(
        &write_oam[..8],
        &[0x57, 0x13, 0x68, 0x24, 0xAA, 0xAA, 0xBB, 0xBB]
    );
}

#[test]
fn write_corruption_uses_the_documented_first_word_formula_and_previous_row_tail() {
    let mut ppu = dmg_mode2_scan_rig();
    let mut oam_bytes = [0; 160];

    write_oam_corruption_row(&mut oam_bytes, 0, [0x1357, 0x2468, 0xAAAA, 0xBBBB]);
    write_oam_corruption_row(&mut oam_bytes, 1, [0x0F0F, 0x1111, 0x2222, 0x3333]);
    ppu.tick_n(5);

    assert_eq!(ppu.snapshot().current_oam_scan_row, Some(1));
    assert!(ppu.apply_oam_corruption_event(OamCorruptionEventKind::Write, &mut oam_bytes));

    let expected_first = ((0x0F0F_u16 ^ 0xAAAA) & (0x1357 ^ 0xAAAA)) ^ 0xAAAA;
    assert_eq!(read_oam_word(&oam_bytes, 1, 0), expected_first);
    assert_eq!(read_oam_word(&oam_bytes, 1, 1), 0x2468);
    assert_eq!(read_oam_word(&oam_bytes, 1, 2), 0xAAAA);
    assert_eq!(read_oam_word(&oam_bytes, 1, 3), 0xBBBB);
}

#[test]
fn read_corruption_uses_the_documented_first_word_formula_and_previous_row_tail() {
    let mut ppu = dmg_mode2_scan_rig();
    let mut oam_bytes = [0; 160];

    write_oam_corruption_row(&mut oam_bytes, 0, [0x1357, 0x2468, 0xAAAA, 0xBBBB]);
    write_oam_corruption_row(&mut oam_bytes, 1, [0x0F0F, 0x1111, 0x2222, 0x3333]);
    ppu.tick_n(5);

    assert_eq!(ppu.snapshot().current_oam_scan_row, Some(1));
    assert!(ppu.apply_oam_corruption_event(OamCorruptionEventKind::Read, &mut oam_bytes));

    let expected_first = 0x1357_u16 | (0x0F0F & 0xAAAA);
    assert_eq!(read_oam_word(&oam_bytes, 0, 0), expected_first);
    assert_eq!(read_oam_word(&oam_bytes, 1, 0), expected_first);
    assert_eq!(read_oam_word(&oam_bytes, 1, 1), 0x2468);
    assert_eq!(read_oam_word(&oam_bytes, 1, 2), 0xAAAA);
    assert_eq!(read_oam_word(&oam_bytes, 1, 3), 0xBBBB);
}

#[test]
fn read_corruption_mirrors_the_corrupted_first_word_into_the_previous_row() {
    let mut ppu = dmg_mode2_scan_rig();
    let mut oam_bytes = [0; 160];

    write_oam_corruption_row(&mut oam_bytes, 4, [0xCAFE, 0x1111, 0x1234, 0x2222]);
    write_oam_corruption_row(&mut oam_bytes, 5, [0x00F0, 0x3333, 0x4444, 0x5555]);
    ppu.tick_n(21);

    assert_eq!(ppu.snapshot().current_oam_scan_row, Some(5));
    assert!(ppu.apply_oam_corruption_event(OamCorruptionEventKind::Read, &mut oam_bytes));

    let expected_first = 0xCAFE_u16 | (0x00F0 & 0x1234);
    assert_eq!(read_oam_word(&oam_bytes, 4, 0), expected_first);
    assert_eq!(read_oam_word(&oam_bytes, 5, 0), expected_first);
    assert_eq!(read_oam_word(&oam_bytes, 4, 1), 0x1111);
    assert_eq!(read_oam_word(&oam_bytes, 5, 1), 0x1111);
    assert_eq!(read_oam_word(&oam_bytes, 5, 2), 0x1234);
    assert_eq!(read_oam_word(&oam_bytes, 5, 3), 0x2222);
}

/// Distinct, bit-dense words, so that a formula that reads the wrong word gives a wrong result.
fn patterned_oam() -> [u8; 160] {
    let mut oam_bytes = [0; 160];
    let mut value = 0x1D2B_u16;
    for bytes in oam_bytes.as_chunks_mut::<2>().0 {
        value = value.wrapping_mul(25_173).wrapping_add(13_849);
        *bytes = (value ^ (value >> 7)).to_le_bytes();
    }
    oam_bytes
}

/// Applies a read on `row` and checks that `rows` end up equal to the previous row with `first_word`, and that no other row changes.
fn assert_read_corruption(
    row: u8,
    rows: &[u8],
    first_word: impl Fn(&dyn Fn(u8, usize) -> u16) -> u16,
) {
    let before = patterned_oam();
    let word = |rows_back: u8, index: usize| read_oam_word(&before, row - rows_back, index);
    let expected_first = first_word(&word);

    for event in [
        OamCorruptionEventKind::Read,
        OamCorruptionEventKind::ReadWithIncDec,
    ] {
        let mut ppu = dmg_mode2_scan_rig();
        ppu.tick_n(u64::from(row) * 4 + 1);
        assert_eq!(ppu.snapshot().current_oam_scan_row, Some(row));

        let mut oam_bytes = before;
        assert!(ppu.apply_oam_corruption_event(event, &mut oam_bytes));

        for checked_row in 0..20 {
            let expected = if rows.contains(&checked_row) {
                [expected_first, word(1, 1), word(1, 2), word(1, 3)]
            } else {
                std::array::from_fn(|index| read_oam_word(&before, checked_row, index))
            };
            let actual: [u16; 4] =
                std::array::from_fn(|index| read_oam_word(&oam_bytes, checked_row, index));
            assert_eq!(
                actual, expected,
                "{event:?} on row {row}, row {checked_row}"
            );
        }
    }
}

#[test]
fn read_corruption_on_odd_rows_mixes_the_current_and_previous_rows() {
    for row in (1..20).step_by(2) {
        assert_read_corruption(row, &[row - 1, row], |word| {
            word(1, 0) | (word(0, 0) & word(1, 2))
        });
    }
}

#[test]
fn read_corruption_on_rows_two_past_a_multiple_of_four_reaches_two_rows_back() {
    for row in (2..20).step_by(4) {
        assert_read_corruption(row, &[row - 2, row - 1, row], |word| {
            let (a, b, c, d) = (word(2, 0), word(1, 0), word(0, 0), word(1, 2));
            (b & (a | c | d)) | (a & c & d)
        });
    }
}

#[test]
fn read_corruption_on_multiples_of_four_reaches_four_rows_back() {
    assert_read_corruption(4, &[0, 2, 3, 4], |word| {
        let (a, b, c, d, e) = (word(0, 0), word(1, 2), word(1, 0), word(2, 0), word(4, 0));
        (c & (a | b | d | e)) | (a & b & d & e)
    });
    assert_read_corruption(12, &[8, 10, 11, 12], |word| {
        let (a, b, c, d, e) = (word(0, 0), word(1, 2), word(1, 0), word(2, 0), word(4, 0));
        (c & (a | b | d | e)) | (b & d & e)
    });
}

#[test]
fn read_corruption_on_row_8_also_mixes_the_second_words_of_the_two_previous_rows() {
    assert_read_corruption(8, &[4, 6, 7, 8], |word| {
        let (b, c, d, e) = (word(0, 0), word(1, 2), word(1, 1), word(1, 0));
        let (f, g, h) = (word(2, 1), word(2, 0), word(4, 0));
        (e & (h | g | (!d & f) | c | b)) | (c & g & h)
    });
}

#[test]
fn read_corruption_on_row_16_also_overwrites_row_0() {
    assert_read_corruption(16, &[0, 12, 14, 15, 16], |word| {
        word(1, 0) | (word(0, 0) & word(1, 2) & word(2, 0) & word(4, 0))
    });
}

#[test]
fn read_plus_incdec_on_the_last_row_leaves_the_row_two_before_intact() {
    let mut ppu = dmg_mode2_scan_rig();
    let mut oam_bytes = [0; 160];

    write_oam_corruption_row(&mut oam_bytes, 18, [0x1234, 0x1111, 0x00FF, 0x2222]);
    write_oam_corruption_row(&mut oam_bytes, 19, [0x0F0F, 0xAAAA, 0xBBBB, 0xCCCC]);
    ppu.tick_n(77);

    assert_eq!(ppu.snapshot().current_oam_scan_row, Some(19));
    assert!(ppu.apply_oam_corruption_event(OamCorruptionEventKind::ReadWithIncDec, &mut oam_bytes));

    let expected_first = 0x1234_u16 | (0x0F0F & 0x00FF);
    assert_eq!(read_oam_word(&oam_bytes, 18, 0), expected_first);
    assert_eq!(read_oam_word(&oam_bytes, 19, 0), expected_first);
    assert_eq!(read_oam_word(&oam_bytes, 19, 1), 0x1111);
    assert_eq!(read_oam_word(&oam_bytes, 19, 2), 0x00FF);
    assert_eq!(read_oam_word(&oam_bytes, 19, 3), 0x2222);
    assert_eq!(read_oam_word(&oam_bytes, 17, 0), 0x0000);
}

#[test]
fn cgb_models_do_not_apply_dmg_family_oam_corruption() {
    let mut ppu = mode2_scan_rig(ConsoleModel::GameBoyColor);
    let mut oam_bytes = [0; 160];

    write_oam_corruption_row(&mut oam_bytes, 0, [0x1357, 0x2468, 0xAAAA, 0xBBBB]);
    write_oam_corruption_row(&mut oam_bytes, 1, [0x0F0F, 0x1111, 0x2222, 0x3333]);
    ppu.tick_n(4);

    let before = oam_bytes;
    assert!(!ppu.apply_oam_corruption_event(OamCorruptionEventKind::Write, &mut oam_bytes));
    assert_eq!(oam_bytes, before);
}

/// Scans a line with `LY` in the lower half of a tall sprite `1` while `LCDC.2` changes at the end of `write_dot`, and returns whether the scan selected the sprite.
fn scan_selects_tall_sprite_1(model: ConsoleModel, from: u8, to: u8, write_dot: u16) -> bool {
    let mut ppu = mode2_scan_rig(model);
    ppu.write_oam_entry(1, 9, 8, 0);
    ppu.write_register(0xFF40, from);
    let _ = run_line_with_writes(&mut ppu, 1, &[(write_dot, 0xFF40, to)]);
    ppu.snapshot()
        .selected_sprites
        .iter()
        .any(|sprite| sprite.oam_index == 1)
}

#[test]
fn mode2_scan_sees_an_obj_size_write_that_commits_on_the_same_dot() {
    const SMALL: u8 = 0x81;
    const TALL: u8 = 0x85;
    const SPRITE_1_SCAN_DOT: u16 = 4;

    for model in [ConsoleModel::GameBoy, ConsoleModel::GameBoyColor] {
        let selected = |from, to, dot| scan_selects_tall_sprite_1(model, from, to, dot);

        assert!(selected(SMALL, TALL, SPRITE_1_SCAN_DOT));
        assert!(!selected(SMALL, TALL, SPRITE_1_SCAN_DOT + 1));
        assert!(!selected(TALL, SMALL, SPRITE_1_SCAN_DOT - 1));
        // The CGB family still sees the old tall size on the dot of the write.
        assert_eq!(
            selected(TALL, SMALL, SPRITE_1_SCAN_DOT),
            model.is_cgb_family()
        );
        assert!(selected(TALL, SMALL, SPRITE_1_SCAN_DOT + 1));
    }
}

#[test]
fn dmg_object_fetcher_sees_an_enable_write_before_its_commit() {
    let line_length = |write_dot| {
        let mut ppu = mode2_scan_rig(ConsoleModel::GameBoy);
        ppu.write_register(0xFF40, 0x91);
        ppu.write_oam_entry(0, 16, 24, 0);
        let _ = run_line_with_writes(&mut ppu, 1, &[(write_dot, 0xFF40, 0x93)]);
        ppu.bg_pipeline_state.mode0_start_dot
    };
    // Without a fine scroll, the pipeline reaches the object's position on this dot.
    let match_dot = MODE2_DOTS + 4 + 24;

    assert!(line_length(match_dot + 3) > MODE0_START_DOT);
    assert_eq!(line_length(match_dot + 4), MODE0_START_DOT);
}
