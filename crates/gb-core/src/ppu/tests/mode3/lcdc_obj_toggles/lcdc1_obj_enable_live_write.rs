use super::super::super::fixtures::run_line_with_writes;
use super::fixtures::*;
use super::*;

const LINE: u8 = 1;

fn dmg_rig_with_sprites(sprite_xs: &[u8]) -> PpuTestRig {
    let mut ppu = PpuTestRig::dmg();
    ppu.apply_startup_state(dmg_mode3_startup_state(0x83, 0, 0));
    ppu.write_bg_tile_row(1, LINE, 0xFF, 0x00);
    for (index, &x) in sprite_xs.iter().enumerate() {
        ppu.write_oam_entry(index as u8, 16, x, 1);
    }
    ppu
}

#[test]
fn dmg_disabling_lcdc1_reaches_the_pixels_output_within_the_last_three_dots() {
    // Any sprite position and any number of sprites follow the same rule.
    for sprite_xs in [&[16][..], &[21], &[16, 40], &[16, 24, 90]] {
        let dots = record_obj_line_dots(&mut dmg_rig_with_sprites(sprite_xs), LINE);
        for write_dot in dots.pixel_outputs[8]..=dots.pixel_outputs[15] + 4 {
            let mut ppu = dmg_rig_with_sprites(&sprite_xs[..1]);
            for (index, &x) in sprite_xs.iter().enumerate() {
                ppu.write_oam_entry(index as u8, 16, x, 1);
            }
            run_line_with_writes(&mut ppu, LINE, &[(write_dot, 0xFF40, 0x81)]);

            let first = usize::from(sprite_xs[0] - 8);
            for x in first..16 {
                if dots.pixel_outputs[first] > write_dot {
                    // The write can still abort the object fetch itself.
                    continue;
                }
                assert_eq!(
                    ppu.current_scanline_pixels[x] != 0,
                    dots.pixel_outputs[x] + 3 <= write_dot,
                    "sprites={sprite_xs:?} write_dot={write_dot} x={x}",
                );
            }
        }
    }
}

#[test]
fn dmg_disabling_lcdc1_reaches_the_first_pixel_of_the_line_for_one_dot_more() {
    let dots = record_obj_line_dots(&mut dmg_rig_with_sprites(&[8]), LINE);
    for (lead, visible) in [(2, false), (3, false), (4, true)] {
        let mut ppu = dmg_rig_with_sprites(&[8]);
        let write_dot = dots.pixel_outputs[0] + lead;
        run_line_with_writes(&mut ppu, LINE, &[(write_dot, 0xFF40, 0x81)]);

        assert_eq!(ppu.current_scanline_pixels[0] != 0, visible, "lead={lead}");
    }
}

#[test]
fn native_cgb_does_not_repaint_pixels_on_an_lcdc1_write() {
    let mut ppu = PpuTestRig::with_model(ConsoleModel::GameBoyColor);
    ppu.apply_startup_state(dmg_mode3_startup_state(0x83, 0, 0));
    ppu.visible_output = PpuVisibleOutputState::Driving;
    ppu.line_dot = 100;
    ppu.bg_pipeline_state.visible_pixels_output = 1;
    ppu.recent_visible_pixel_line_dots[0] = 100;
    ppu.current_scanline_mixed_pixels[0] = MixedPixel::object(1, false);

    ppu.apply_dmg_lcdc1_live_obj_enable_write(lcdc_write_context(0x83, 0x81));

    assert_eq!(
        ppu.current_scanline_mixed_pixels[0],
        MixedPixel::object(1, false)
    );
}

#[test]
fn cgb_dmg_software_disabling_lcdc1_reaches_the_pixels_output_within_the_last_two_dots() {
    // The pixels before `first_repainted` keep the object, for any number of selected sprites.
    let cases = [
        ([101, 102, 103, 104], 104, 3),
        // The pipeline stalled on an object fetch after the last pixel.
        ([101, 102, 103, 104], 105, 4),
        ([101, 102, 103, 104], 106, 5),
    ];

    for operating_mode in [
        crate::model::OperatingMode::GbCompatible,
        crate::model::OperatingMode::CgbDmgExt,
    ] {
        for sprite_count in [1, 2] {
            for (output_dots, line_dot, first_repainted) in cases {
                let mut ppu = PpuTestRig::with_model(ConsoleModel::GameBoyColor);
                ppu.apply_operating_mode_state(operating_mode);
                ppu.apply_startup_state(dmg_mode3_startup_state(0x83, 0, 0));
                let [color2_low, color2_high] = 0x03E0_u16.to_le_bytes();
                ppu.cgb_palettes
                    .port_mut(CgbPaletteKind::Background)
                    .write_palette_bytes(0, [0, 0, 0, 0, color2_low, color2_high, 0, 0]);
                ppu.visible_output = PpuVisibleOutputState::Driving;
                ppu.visible_registers.bgp = 0xE4;
                ppu.pipeline_registers.bgp = 0xE4;
                for index in 0..sprite_count {
                    ppu.mode2_scan_state
                        .push(obj_toggle_sprite(index, 16, 9, 0, 0));
                }
                // Visible pixels 1..=4 left the pipeline on `output_dots`.
                ppu.line_dot = line_dot;
                ppu.bg_pipeline_state.visible_pixels_output = 5;
                for x in 1..5 {
                    ppu.recent_visible_pixel_line_dots[x % PALETTE_WRITE_LEAD_DOTS] =
                        output_dots[x - 1];
                    ppu.current_scanline_bg_pixels[x] = 2;
                    ppu.current_scanline_bg_dot_contexts[x] = Some(PpuRecentBgDotContext {
                        source: PpuBgFetcherSource::Window,
                        fetch_x: 0,
                        pixel_index: x as u8,
                        tile_index: 0,
                    });
                    ppu.current_scanline_mixed_pixels[x] = MixedPixel::object(1, false);
                    ppu.framebuffer_rgb555[x] = 0x1111;
                    ppu.framebuffer_layer_sources[x] = PpuFramebufferLayerSource::Object;
                }

                ppu.apply_dmg_lcdc1_live_obj_enable_write(lcdc_write_context(0x83, 0x81));

                let case = format!("{operating_mode:?} sprites={sprite_count} dot={line_dot}");
                for x in 1..5 {
                    let (pixel, rgb555, layer) = if x >= first_repainted {
                        (
                            MixedPixel::background(2),
                            0x03E0,
                            PpuFramebufferLayerSource::Window,
                        )
                    } else {
                        (
                            MixedPixel::object(1, false),
                            0x1111,
                            PpuFramebufferLayerSource::Object,
                        )
                    };
                    assert_eq!(ppu.current_scanline_mixed_pixels[x], pixel, "{case} x={x}");
                    assert_eq!(ppu.framebuffer_rgb555[x], rgb555, "{case} x={x}");
                    assert_eq!(ppu.framebuffer_layer_sources[x], layer, "{case} x={x}");
                }
            }
        }
    }
}

#[test]
fn disabling_lcdc1_before_the_first_visible_dot_hides_the_queued_obj_pixels() {
    let mut ppu = PpuTestRig::dmg();
    ppu.apply_startup_state(PpuStartupState {
        lcdc: 0x83,
        stat: 0x82,
        scy: 0x00,
        scx: 0x00,
        ly: 0,
        lyc: 0x00,
        bgp: 0xE4,
        wy: 0x00,
        wx: 0x00,
        obj_palette_read_policy: DmgObjPaletteReadPolicy::ReadAsFfUntilWritten,
    });
    ppu.write_oam_entry(0, 16, 3, 25);
    ppu.write_bg_tile_row(25, 0, 0x3C, 0x00);

    let start_t_cycle = ppu.t_cycle;
    while !(ppu.snapshot().mode == PpuAccessMode::Drawing
        && ppu.snapshot().visible_pixels_output == 0
        && ppu.snapshot().bg_current_transfer_x == 8)
    {
        ppu.tick();
        assert!(ppu.t_cycle - start_t_cycle < 200);
    }

    assert_eq!(ppu.snapshot().obj_fifo_pixels, vec![Some(1), None, None]);

    ppu.write_register(0xFF40, 0x81);
    ppu.advance_until_hblank();

    let snapshot = ppu.snapshot();
    assert_eq!(&snapshot.current_scanline_pixels[..8], &[0; 8]);
}
