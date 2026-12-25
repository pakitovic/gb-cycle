use super::*;

#[test]
fn object_fetch_reads_tile_and_attributes_from_live_oam_metadata() {
    let sprite = PpuSelectedSprite {
        oam_index: 3,
        y: 16,
        x: 24,
        tile_index: 0x11,
        attributes: 0x22,
    };
    let mut oam_bytes = [0; 160];
    write_oam_entry_with_attributes(
        &mut oam_bytes,
        sprite.oam_index,
        sprite.y,
        sprite.x,
        0x44,
        0xA0,
    );

    let mut oam = crate::bus::OamDomain::from_bytes(&oam_bytes);
    let oam = OamBusView::new(BusMaster::Ppu, &mut oam);

    let (tile_index, attributes) = read_obj_fetch_sprite_metadata(&oam, sprite, None);

    assert_eq!(tile_index, 0x44);
    assert_eq!(attributes, 0xA0);
}

#[test]
fn object_fetch_uses_the_dma_conflict_word_address_for_late_oam_metadata_reads() {
    let sprite = PpuSelectedSprite {
        oam_index: 0,
        y: 16,
        x: 24,
        tile_index: 0x11,
        attributes: 0x22,
    };
    let mut oam_bytes = [0; 160];
    write_oam_entry_with_attributes(
        &mut oam_bytes,
        sprite.oam_index,
        sprite.y,
        sprite.x,
        0x44,
        0xA0,
    );
    write_oam_entry_with_attributes(&mut oam_bytes, 5, 32, 40, 0x99, 0x10);

    let mut oam = crate::bus::OamDomain::from_bytes(&oam_bytes);
    let oam = OamBusView::new(BusMaster::Ppu, &mut oam);

    let (tile_index, attributes) =
        read_obj_fetch_sprite_metadata(&oam, sprite, Some(PpuDmaOamConflict::new(0xFE17)));

    assert_eq!(tile_index, 0x99);
    assert_eq!(attributes, 0x10);
}

#[test]
fn object_fetch_sees_oam_as_it_was_before_the_dma_byte_of_the_same_t_cycle() {
    for console_model in [ConsoleModel::GameBoy, ConsoleModel::GameBoyColor] {
        // The CPU spins in HRAM, so it never touches the buses that OAM DMA owns.
        let mut rom = vec![0; 0x8000];
        rom[0x0100..0x0103].copy_from_slice(&[0xC3, 0x80, 0xFF]);
        let mut machine = Machine::new_summary(
            MachineConfig::new(console_model).with_startup_mode(StartupMode::SkipBoot),
        );
        machine
            .load_cartridge(rom)
            .expect("the spin ROM should load");
        machine.write_bus(0xFF80, 0x18);
        machine.write_bus(0xFF81, 0xFE);
        for _ in 0..64 {
            machine.step_t_cycle();
        }

        machine.write_bus(0xFF40, 0x00);
        for offset in 0..160_u16 {
            machine.write_bus(0xC000 + offset, 0x80 | offset as u8);
        }
        for object in 0..10_u16 {
            for (byte, value) in [32, 80, 0x11, 0x00].into_iter().enumerate() {
                machine.write_bus(0xFE00 + object * 4 + byte as u16, value);
            }
        }
        machine.write_bus(0xFF40, 0x93);
        while (machine.ppu().ly(), machine.ppu().line_dot()) != (16, 100) {
            machine.step_t_cycle();
        }
        machine.write_bus(0xFF46, 0xC0);

        let mut reads_on_a_write = 0;
        while machine.ppu().ly() == 16 {
            let oam_before = machine.debug_oam_bytes().to_vec();
            let fetch_before = machine.ppu().obj_pipeline_state.fetch;
            machine.step_t_cycle();

            let written_byte = (0..160).find(|&i| oam_before[i] != machine.debug_oam_bytes()[i]);
            let object_state = &machine.ppu().obj_pipeline_state;
            let read_metadata = fetch_before.stage == PpuObjFetcherStage::Startup
                && object_state.fetch.stage == PpuObjFetcherStage::TileDataLow;
            if let Some(byte) = written_byte
                && read_metadata
            {
                let word = byte & !1;
                assert_eq!(
                    object_state.late_metadata_word,
                    Some((oam_before[word], oam_before[word + 1])),
                    "{console_model:?} read the word of OAM byte {byte}"
                );
                reads_on_a_write += 1;
            }
        }
        assert!(reads_on_a_write > 0, "{console_model:?} never overlapped");
    }
}

#[test]
fn smaller_raw_obj_x_values_start_fetch_earlier_during_mode3_startup() {
    fn fetch_start_line_dot(sprite_x: u8) -> u16 {
        let mut ppu = dmg_obj_render_rig(ObjRenderRigConfig { lcdc: 0x82, ly: 0 });
        ppu.write_oam_entry(0, 16, sprite_x, 0);
        ppu.write_bg_tile_row(0, 0, 0xFF, 0x00);

        for _ in 0..160 {
            ppu.tick();
            let snapshot = ppu.snapshot();
            if snapshot.obj_fetcher_stage != PpuObjFetcherStage::Idle {
                return snapshot.line_dot;
            }
        }

        panic!("sprite fetch did not begin during early Mode 3");
    }

    let left_edge = fetch_start_line_dot(1);
    let first_visible = fetch_start_line_dot(8);

    assert!(left_edge < first_visible);
    assert!(left_edge >= MODE2_DOTS);
    assert!(first_visible >= MODE2_DOTS + MODE3_FIRST_VISIBLE_PIXEL_DOT - 1);
}

#[test]
fn overlapped_obj_fetch_uses_explicit_one_dot_stage_progression() {
    let mut ppu = PpuTestRig::dmg();
    ppu.write_oam_entry(0, 16, 8, 0);
    ppu.write_bg_tile_row(0, 0, 0x55, 0x33);

    ppu.visible_registers.lcdc = 0x82;
    ppu.lcdc = 0x82;
    ppu.line_dot = MODE2_DOTS + MODE3_FIRST_VISIBLE_PIXEL_DOT;
    ppu.bg_pipeline_state.current_transfer_x = 8;
    ppu.bg_pipeline_state.transfer_phase = Mode3TransferPhase::Output;
    ppu.bg_pipeline_state.fifo.push_back(0);
    push_selected_sprite(&mut ppu, SelectedSpriteSpec::new(0, 16, 8, 0, 0));
    queue_current_obj_hit(&mut ppu, 0);

    assert!(ppu.try_start_object_fetch_from_current_dot(ObjFetchStartSource::FifoBackedTransfer));
    assert_eq!(
        ppu.obj_pipeline_state.fetch.stage,
        PpuObjFetcherStage::Startup
    );
    assert_eq!(ppu.obj_pipeline_state.fetch.stage_dot, 0);
    assert_eq!(
        ppu.obj_pipeline_state.fetch.alignment_stall_remaining,
        OBJ_FETCH_MAX_ALIGNMENT_STALL_DOTS
    );

    for stall_remaining in (0..OBJ_FETCH_MAX_ALIGNMENT_STALL_DOTS).rev() {
        assert!(ppu.advance_object_fetch_with_ppu_video(None));
        assert_eq!(
            ppu.obj_pipeline_state.fetch.stage,
            PpuObjFetcherStage::Startup
        );
        assert_eq!(ppu.obj_pipeline_state.fetch.stage_dot, 0);
        assert_eq!(
            ppu.obj_pipeline_state.fetch.alignment_stall_remaining,
            stall_remaining
        );
    }

    assert!(ppu.advance_object_fetch_with_ppu_video(None));
    assert_eq!(
        ppu.obj_pipeline_state.fetch.stage,
        PpuObjFetcherStage::Startup
    );
    assert_eq!(ppu.obj_pipeline_state.fetch.stage_dot, 1);

    assert!(ppu.advance_object_fetch_with_ppu_video(None));
    assert_eq!(
        ppu.obj_pipeline_state.fetch.stage,
        PpuObjFetcherStage::TileDataLow
    );
    assert_eq!(ppu.obj_pipeline_state.fetch.stage_dot, 0);

    assert!(ppu.advance_object_fetch_with_ppu_video(None));
    assert_eq!(
        ppu.obj_pipeline_state.fetch.stage,
        PpuObjFetcherStage::TileDataLow
    );
    assert_eq!(ppu.obj_pipeline_state.fetch.stage_dot, 1);

    assert!(ppu.advance_object_fetch_with_ppu_video(None));
    assert_eq!(
        ppu.obj_pipeline_state.fetch.stage,
        PpuObjFetcherStage::TileDataHigh
    );
    assert_eq!(ppu.obj_pipeline_state.fetch.stage_dot, 0);

    assert!(ppu.advance_object_fetch_with_ppu_video(None));
    assert_eq!(
        ppu.obj_pipeline_state.fetch.stage,
        PpuObjFetcherStage::TileDataHigh
    );
    assert_eq!(ppu.obj_pipeline_state.fetch.stage_dot, 1);

    assert!(ppu.advance_object_fetch_with_ppu_video(None));
    assert_eq!(ppu.obj_pipeline_state.fetch.stage, PpuObjFetcherStage::Idle);
    assert_eq!(ppu.obj_pipeline_state.fetch.stage_dot, 0);
}

#[test]
fn startup_stage_dot_zero_advances_to_dot_one_before_resolving_metadata() {
    let mut ppu = PpuTestRig::dmg();
    ppu.visible_registers.lcdc = 0x82;
    ppu.lcdc = 0x82;
    ppu.bg_pipeline_state.fifo.push_back(0);
    ppu.obj_pipeline_state.fetch.stage = PpuObjFetcherStage::Startup;
    ppu.obj_pipeline_state.fetch.stage_dot = 0;

    assert!(ppu.advance_object_fetch_with_ppu_video(None));
    assert_eq!(
        ppu.obj_pipeline_state.fetch.stage,
        PpuObjFetcherStage::Startup
    );
    assert_eq!(ppu.obj_pipeline_state.fetch.stage_dot, 1);
}
