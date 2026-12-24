use super::*;

fn write_cgb_palette_rgb555(
    ppu: &mut Ppu,
    kind: CgbPaletteKind,
    palette_index: u8,
    color_index: u8,
    rgb555: u16,
) {
    let index_register = match kind {
        CgbPaletteKind::Background => 0xFF68,
        CgbPaletteKind::Object => 0xFF6A,
    };
    let data_register = match kind {
        CgbPaletteKind::Background => 0xFF69,
        CgbPaletteKind::Object => 0xFF6B,
    };
    let address = (palette_index & 0x07) * 8 + (color_index & 0x03) * 2;
    let [low, high] = rgb555.to_le_bytes();

    ppu.write_register(index_register, address);
    ppu.write_register(data_register, low);
    ppu.write_register(index_register, address + 1);
    ppu.write_register(data_register, high);
}

fn enable_cgb_obj_transfer(ppu: &mut Ppu) {
    set_cgb_transfer_lcdc(ppu, LCDC_BG_ENABLE_BIT | LCDC_OBJ_ENABLE_BIT);
}

fn set_cgb_transfer_lcdc(ppu: &mut Ppu, lcdc: u8) {
    let registers = PpuVisibleRegisters {
        lcdc,
        bgp: 0xE4,
        ..PpuVisibleRegisters::default()
    };
    ppu.set_mode3_register_latches(PpuMode3RegisterLatches::from_mmio(registers));
    ppu.bg_pipeline_state.current_transfer_x = 8;
}

fn cgb_obj_pixel(color: u8, attrs: CgbObjAttributes) -> ObjPixel {
    ObjPixel {
        color,
        palette_obp1: false,
        bg_over_obj: attrs.bg_over_obj(),
        cgb_obj_attrs: Some(attrs),
        sprite_x: 8,
        oam_index: 0,
    }
}

fn cgb_compatibility_test_header(
    title_bytes: [u8; 16],
    old_licensee_code: u8,
    new_licensee_code: [u8; 2],
) -> crate::cartridge::CartridgeHeader {
    let mut rom = vec![0; 0x150];
    rom[0x0134..0x0144].copy_from_slice(&title_bytes);
    rom[0x0144..0x0146].copy_from_slice(&new_licensee_code);
    rom[0x014B] = old_licensee_code;
    crate::cartridge::CartridgeHeader::parse(&rom).expect("test header should parse")
}

#[test]
fn cgb_palette_index_registers_force_unused_bit_and_mask_address() {
    let mut ppu = Ppu::new(ConsoleModel::GameBoyColor);

    assert_eq!(ppu.read_register(0xFF68), 0x40);
    assert_eq!(ppu.read_register(0xFF6A), 0x40);

    ppu.write_register(0xFF68, 0x3F);
    assert_eq!(ppu.read_register(0xFF68), 0x7F);

    ppu.write_register(0xFF68, 0xFF);
    assert_eq!(ppu.read_register(0xFF68), 0xFF);

    ppu.write_register(0xFF69, 0x12);
    assert_eq!(ppu.read_register(0xFF68), 0xC0);

    ppu.write_register(0xFF6A, 0x81);
    assert_eq!(ppu.read_register(0xFF6A), 0xC1);

    ppu.write_register(0xFF6B, 0x34);
    assert_eq!(ppu.read_register(0xFF6A), 0xC2);
}

#[test]
fn cgb_palette_data_ports_keep_background_and_object_memory_separate() {
    let mut ppu = Ppu::new(ConsoleModel::GameBoyColor);

    ppu.write_register(0xFF68, 0x02);
    ppu.write_register(0xFF69, 0xAA);
    ppu.write_register(0xFF6A, 0x02);

    assert_eq!(ppu.read_register(0xFF69), 0xAA);
    assert_eq!(ppu.read_register(0xFF6B), 0x00);

    ppu.write_register(0xFF6B, 0x55);

    assert_eq!(ppu.read_register(0xFF69), 0xAA);
    assert_eq!(ppu.read_register(0xFF6B), 0x55);
}

#[test]
fn cgb_palette_reads_do_not_increment_the_selected_address() {
    let mut ppu = Ppu::new(ConsoleModel::GameBoyColor);

    ppu.write_register(0xFF68, 0x80);
    ppu.write_register(0xFF69, 0x11);
    ppu.write_register(0xFF68, 0x80);

    assert_eq!(ppu.read_register(0xFF69), 0x11);
    assert_eq!(ppu.read_register(0xFF68), 0xC0);
    assert_eq!(ppu.read_register(0xFF69), 0x11);
    assert_eq!(ppu.read_register(0xFF68), 0xC0);
}

#[test]
fn cgb_palette_data_access_blocks_in_mode3_but_blocked_writes_still_increment() {
    let mut ppu = Ppu::new(ConsoleModel::GameBoyColor);
    ppu.lcdc = 0x80;
    ppu.lcd_state = PpuLcdState::Enabled;
    ppu.ly = 0;
    ppu.line_dot = MODE2_DOTS + 3;

    ppu.write_register(0xFF68, 0x80);
    assert_eq!(
        ppu.read_register_with_source(0xFF69, PpuRegisterReadSource::CpuBusOperation),
        0x00,
        "palette data locks one dot after VRAM"
    );

    ppu.line_dot = MODE2_DOTS + 4;

    assert_eq!(
        ppu.read_register_with_source(0xFF69, PpuRegisterReadSource::CpuBusOperation),
        0xFF
    );

    ppu.write_register_with_source(0xFF69, 0x12, PpuRegisterWriteSource::CpuMmioCommit);

    assert_eq!(ppu.read_register(0xFF68), 0xC1);

    ppu.lcd_state = PpuLcdState::Disabled;
    ppu.write_register(0xFF68, 0x00);
    assert_eq!(ppu.read_register(0xFF69), 0x00);
}

#[test]
fn cgb_palette_data_unlocks_four_tcycles_after_vram() {
    for (double_speed, unlock_delay) in [(false, 4), (true, 2)] {
        for scx in [0, 5] {
            let mut ppu = Ppu::new(ConsoleModel::GameBoyColor);
            ppu.lcdc = 0x80;
            ppu.lcd_state = PpuLcdState::Enabled;
            ppu.ly = 1;
            ppu.set_cpu_double_speed(double_speed);
            ppu.scx = scx;
            ppu.sync_visible_registers();
            ppu.write_register(0xFF68, 0x00);

            let vram_unlock_dot = MODE0_START_DOT + u16::from(scx) + 1;
            ppu.line_dot = vram_unlock_dot;
            assert_eq!(ppu.cgb_vram_access_mode(), PpuAccessMode::HBlank);

            ppu.line_dot = vram_unlock_dot + unlock_delay - 1;
            ppu.write_register_with_source(0xFF69, 0x12, PpuRegisterWriteSource::CpuMmioCommit);
            assert_eq!(
                ppu.read_register_with_source(0xFF69, PpuRegisterReadSource::CpuBusOperation),
                0xFF,
                "double_speed={double_speed} scx={scx}"
            );

            ppu.line_dot = vram_unlock_dot + unlock_delay;
            assert_eq!(
                ppu.read_register_with_source(0xFF69, PpuRegisterReadSource::CpuBusOperation),
                0x00,
                "the write on the last locked dot must be lost"
            );
            ppu.write_register_with_source(0xFF69, 0x12, PpuRegisterWriteSource::CpuMmioCommit);
            assert_eq!(
                ppu.read_register_with_source(0xFF69, PpuRegisterReadSource::CpuBusOperation),
                0x12
            );
        }
    }
}

#[test]
fn dmg_family_ppu_ignores_cgb_palette_registers_directly() {
    let mut ppu = Ppu::new(ConsoleModel::GameBoy);

    assert_eq!(ppu.read_register(0xFF68), 0xFF);

    ppu.write_register(0xFF68, 0x80);
    ppu.write_register(0xFF69, 0x12);

    assert_eq!(ppu.read_register(0xFF68), 0xFF);
    assert_eq!(ppu.read_register(0xFF69), 0xFF);
}

#[test]
fn cgb_compatibility_mode_exposes_palette_index_reads_but_keeps_data_writes_unavailable() {
    let mut ppu = Ppu::new(ConsoleModel::GameBoyColor);

    ppu.apply_operating_mode_state(crate::model::OperatingMode::GbCompatible);

    assert_eq!(ppu.read_register(0xFF68), 0x40);
    assert_eq!(ppu.read_register(0xFF69), 0xFF);

    ppu.write_register(0xFF68, 0x80);
    ppu.write_register(0xFF69, 0x12);

    assert_eq!(ppu.read_register(0xFF68), 0x40);
    assert_eq!(ppu.read_register(0xFF69), 0xFF);
    assert_eq!(
        ppu.cgb_palettes
            .port(CgbPaletteKind::Background)
            .rgb555(0, 0),
        0
    );
}

#[test]
fn cgb_compatibility_palette_seed_uses_nintendo_licensee_and_title_checksum() {
    let mut title = [0; 16];
    title[0] = 0x88;
    let old_licensee = cgb_compatibility_test_header(title, 0x01, *b"00");
    let new_licensee = cgb_compatibility_test_header(title, 0x33, *b"01");
    let non_nintendo = cgb_compatibility_test_header(title, 0x33, *b"02");

    let old_seed = resolve_cgb_compatibility_palette_seed(Some(&old_licensee));
    let new_seed = resolve_cgb_compatibility_palette_seed(Some(&new_licensee));
    let fallback_seed = resolve_cgb_compatibility_palette_seed(Some(&non_nintendo));

    assert_eq!(old_seed.lookup_index, 1);
    assert_eq!(old_seed.palette_index_and_flags, 0x08);
    assert_eq!(old_seed.palette_triplet_index, 8);
    assert_eq!(old_seed.shuffle_flags, 0);
    assert_eq!(
        old_seed.obj_palette0,
        [0x74, 0x7E, 0xFF, 0x03, 0x80, 0x01, 0x00, 0x00]
    );
    assert_eq!(old_seed, new_seed);
    assert_eq!(fallback_seed.lookup_index, 0);
}

#[test]
fn cgb_compatibility_palette_seed_applies_fourth_title_byte_correction() {
    let mut title = [0; 16];
    title[0] = 0x5E;
    title[3] = b'U';
    let header = cgb_compatibility_test_header(title, 0x01, *b"00");
    let seed = resolve_cgb_compatibility_palette_seed(Some(&header));

    assert_eq!(seed.lookup_index, 79);
    assert_eq!(seed.palette_index_and_flags, 0x60);
    assert_eq!(seed.palette_triplet_index, 0);
    assert_eq!(seed.shuffle_flags, 3);
    assert_eq!(
        seed.bg_palette0,
        [0xFF, 0x7F, 0xB5, 0x42, 0xC8, 0x3D, 0x00, 0x00]
    );

    title[0] = 0x5B;
    title[3] = b'X';
    let unmatched = cgb_compatibility_test_header(title, 0x01, *b"00");
    assert_eq!(
        resolve_cgb_compatibility_palette_seed(Some(&unmatched)).lookup_index,
        0
    );
}

#[test]
fn cgb_compatibility_startup_seed_writes_bg0_and_obj0_obj1_palette_ram() {
    let mut ppu = Ppu::new(ConsoleModel::GameBoyColor);
    let mut title = [0; 16];
    title[0] = 0x88;
    let header = cgb_compatibility_test_header(title, 0x01, *b"00");

    let seed = ppu
        .apply_cgb_compatibility_palette_startup_state(
            crate::model::StartupMode::SkipBoot,
            crate::model::OperatingMode::GbCompatible,
            Some(&header),
            0,
        )
        .expect("CGB compatibility skip boot should seed palettes");

    assert_eq!(
        ppu.cgb_palettes
            .port(CgbPaletteKind::Background)
            .rgb555(0, 0),
        seed.bg_rgb555(0)
    );
    assert_eq!(
        ppu.cgb_palettes.port(CgbPaletteKind::Object).rgb555(0, 0),
        seed.obj_rgb555(false, 0)
    );
    assert_eq!(
        ppu.cgb_palettes.port(CgbPaletteKind::Object).rgb555(1, 0),
        seed.obj_rgb555(true, 0)
    );
    assert_eq!(
        ppu.cgb_palettes.port(CgbPaletteKind::Object).rgb555(2, 0),
        0
    );
}

#[test]
fn cgb_native_startup_seed_writes_boot_logo_bg_palette0() {
    let mut ppu = Ppu::new(ConsoleModel::GameBoyColor);

    assert!(ppu.apply_cgb_native_palette_startup_state(
        crate::model::StartupMode::SkipBoot,
        crate::model::OperatingMode::Cgb,
    ));

    let bg = ppu.cgb_palettes.port(CgbPaletteKind::Background);
    assert_eq!(bg.rgb555(0, 0), RGB555_WHITE);
    assert_eq!(bg.rgb555(0, 1), RGB555_WHITE);
    assert_eq!(bg.rgb555(0, 2), 0x0000);
    assert_eq!(bg.rgb555(0, 3), 0x0000);
    assert_eq!(
        ppu.cgb_palettes.port(CgbPaletteKind::Object).rgb555(0, 0),
        0x0000
    );
}

#[test]
fn cgb_compatibility_palette_seed_has_runner_controlled_boot_input_override_seam() {
    let mut title = [0; 16];
    title[0] = 0x88;
    let header = cgb_compatibility_test_header(title, 0x01, *b"00");
    let pressed_mask = crate::joypad::button_mask(crate::joypad::JoypadButton::Up);
    let seed = resolve_cgb_compatibility_palette_seed_with_input(
        Some(&header),
        CgbCompatibilityPaletteBootInput::from_pressed_mask(pressed_mask),
    );

    assert_eq!(seed.lookup_index, 1);
    assert_eq!(seed.boot_input_override_index, Some(0));
    assert_eq!(seed.palette_index_and_flags, 0x12);
    assert_eq!(seed.palette_triplet_index, 18);
    assert_eq!(seed.shuffle_flags, 0);

    let extra_button_mask =
        pressed_mask | crate::joypad::button_mask(crate::joypad::JoypadButton::Start);
    assert_eq!(
        resolve_cgb_compatibility_palette_seed_with_input(
            Some(&header),
            CgbCompatibilityPaletteBootInput::from_pressed_mask(extra_button_mask),
        )
        .boot_input_override_index,
        None
    );
}

#[test]
fn cgb_rgb555_lookup_decodes_little_endian_palette_entries() {
    let mut ppu = Ppu::new(ConsoleModel::GameBoyColor);
    let attrs = CgbBgTileAttributes::new(0x05);

    write_cgb_palette_rgb555(&mut ppu, CgbPaletteKind::Background, 5, 2, 0x9234);

    let pixel = MixedPixel::background_with_cgb_attrs(2, Some(attrs));
    assert_eq!(ppu.map_mixed_pixel_to_cgb_rgb555(pixel), 0x1234);
}

#[test]
fn cgb_framebuffer_rgb555_uses_bg_and_obj_palette_attributes() {
    let mut ppu = Ppu::new(ConsoleModel::GameBoyColor);
    ppu.runtime.panel.visible_output = PpuVisibleOutputState::Driving;

    write_cgb_palette_rgb555(&mut ppu, CgbPaletteKind::Background, 3, 1, 0x001F);
    write_cgb_palette_rgb555(&mut ppu, CgbPaletteKind::Object, 6, 2, 0x03E0);

    let bg_pixel = MixedPixel::background_with_cgb_attrs(1, Some(CgbBgTileAttributes::new(0x03)));
    let obj_pixel = MixedPixel::object_with_cgb_attrs(2, false, Some(CgbObjAttributes::new(0x06)));

    ppu.write_framebuffer_pixel(0, 0, bg_pixel, 2);
    ppu.write_framebuffer_pixel(0, 1, obj_pixel, 3);

    let rgb555 = ppu
        .cgb_framebuffer_rgb555()
        .expect("CGB model should expose the RGB555 framebuffer");
    assert_eq!(&rgb555[..2], &[0x001F, 0x03E0]);
    assert_eq!(&ppu.framebuffer()[..2], &[2, 3]);
}

#[test]
fn cgb_native_rgb555_ignores_dmg_palette_register_mappings() {
    let mut ppu = Ppu::new(ConsoleModel::GameBoyColor);

    write_cgb_palette_rgb555(&mut ppu, CgbPaletteKind::Background, 0, 3, 0x001F);
    write_cgb_palette_rgb555(&mut ppu, CgbPaletteKind::Background, 3, 1, 0x4210);
    ppu.write_register(0xFF47, 0b0000_1100);

    let pixel = MixedPixel::background_with_cgb_attrs(1, Some(CgbBgTileAttributes::new(0x03)));
    assert_eq!(ppu.map_mixed_pixel_to_cgb_rgb555(pixel), 0x4210);
}

#[test]
fn cgb_compatibility_rgb555_routes_dmg_palettes_through_fixed_cgb_palettes() {
    let mut ppu = Ppu::new(ConsoleModel::GameBoyColor);

    write_cgb_palette_rgb555(&mut ppu, CgbPaletteKind::Background, 0, 3, 0x001F);
    write_cgb_palette_rgb555(&mut ppu, CgbPaletteKind::Background, 7, 1, 0x4210);
    write_cgb_palette_rgb555(&mut ppu, CgbPaletteKind::Object, 0, 2, 0x03E0);
    write_cgb_palette_rgb555(&mut ppu, CgbPaletteKind::Object, 1, 1, 0x7C00);
    write_cgb_palette_rgb555(&mut ppu, CgbPaletteKind::Object, 6, 2, 0x1234);
    ppu.apply_operating_mode_state(crate::model::OperatingMode::GbCompatible);
    ppu.write_register(0xFF47, 0b0000_1100);
    ppu.write_register(0xFF48, 0b0010_0000);
    ppu.write_register(0xFF49, 0b0001_0000);

    let bg_pixel = MixedPixel::background_with_cgb_attrs(1, Some(CgbBgTileAttributes::new(0x07)));
    let obj0_pixel = MixedPixel::object_with_cgb_attrs(2, false, Some(CgbObjAttributes::new(0x06)));
    let obj1_pixel = MixedPixel::object_with_cgb_attrs(2, true, Some(CgbObjAttributes::new(0x06)));

    assert_eq!(ppu.map_mixed_pixel_to_cgb_rgb555(bg_pixel), 0x001F);
    assert_eq!(ppu.map_mixed_pixel_to_cgb_rgb555(obj0_pixel), 0x03E0);
    assert_eq!(ppu.map_mixed_pixel_to_cgb_rgb555(obj1_pixel), 0x7C00);
}

#[test]
fn cgb_dmg_software_lcdc0_forced_white_rgb555_uses_panel_white() {
    for operating_mode in [
        crate::model::OperatingMode::GbCompatible,
        crate::model::OperatingMode::CgbDmgExt,
    ] {
        let mut ppu = Ppu::new(ConsoleModel::GameBoyColor);
        write_cgb_palette_rgb555(&mut ppu, CgbPaletteKind::Background, 0, 3, 0x001F);
        ppu.apply_operating_mode_state(operating_mode);
        ppu.runtime.panel.visible_output = PpuVisibleOutputState::Driving;
        ppu.visible_registers.bgp = 0b0000_1100;
        ppu.pipeline_registers.bgp = 0b0000_1100;

        ppu.current_scanline_dmg_bg_forced_white[0] = true;
        ppu.write_framebuffer_pixel(0, 0, MixedPixel::background(1), 0);
        ppu.write_framebuffer_pixel(0, 1, MixedPixel::background(1), 3);

        let rgb555 = ppu
            .cgb_framebuffer_rgb555()
            .expect("CGB model should expose the RGB555 framebuffer");
        assert_eq!(ppu.framebuffer()[0], 0);
        assert_eq!(ppu.framebuffer()[1], 3);
        assert_eq!(rgb555[0], RGB555_WHITE, "{operating_mode:?}");
        assert_eq!(rgb555[1], 0x001F, "{operating_mode:?}");
    }
}

#[test]
fn cgb_obj_color_zero_remains_transparent_before_rgb555_lookup() {
    let mut ppu = Ppu::new(ConsoleModel::GameBoyColor);
    ppu.runtime.panel.visible_output = PpuVisibleOutputState::Driving;
    enable_cgb_obj_transfer(&mut ppu);

    let bg_attrs = CgbBgTileAttributes::new(0x02);
    let obj_attrs = CgbObjAttributes::new(0x07);
    write_cgb_palette_rgb555(&mut ppu, CgbPaletteKind::Background, 2, 1, 0x4210);
    write_cgb_palette_rgb555(&mut ppu, CgbPaletteKind::Object, 7, 0, 0x001F);

    let obj_pixel = ObjPixel {
        color: 0,
        palette_obp1: false,
        bg_over_obj: false,
        cgb_obj_attrs: Some(obj_attrs),
        sprite_x: 8,
        oam_index: 0,
    };
    let output_pixel = ppu.mix_bg_and_obj(1, Some(bg_attrs), 1, obj_pixel);

    ppu.write_framebuffer_pixel(0, 0, output_pixel, 0);

    assert_eq!(
        output_pixel,
        MixedPixel::background_with_cgb_attrs(1, Some(bg_attrs))
    );
    assert_eq!(
        ppu.cgb_framebuffer_rgb555()
            .expect("CGB model should expose the RGB555 framebuffer")[0],
        0x4210
    );
}

#[test]
fn cgb_bg_obj_priority_uses_lcdc_bg_and_oam_attribute_bits() {
    let mut ppu = Ppu::new(ConsoleModel::GameBoyColor);
    enable_cgb_obj_transfer(&mut ppu);

    let bg_attrs = CgbBgTileAttributes::new(CGB_BG_ATTR_PRIORITY_BIT | 0x02);
    let obj_attrs = CgbObjAttributes::new(0x05);
    let output = ppu.mix_bg_and_obj(1, Some(bg_attrs), 1, cgb_obj_pixel(2, obj_attrs));
    assert_eq!(
        output,
        MixedPixel::background_with_cgb_attrs(1, Some(bg_attrs))
    );

    let bg_attrs = CgbBgTileAttributes::new(0x02);
    let obj_attrs = CgbObjAttributes::new(CGB_OBJ_ATTR_BG_OVER_OBJ_BIT | 0x05);
    let output = ppu.mix_bg_and_obj(1, Some(bg_attrs), 1, cgb_obj_pixel(2, obj_attrs));
    assert_eq!(
        output,
        MixedPixel::background_with_cgb_attrs(1, Some(bg_attrs))
    );

    let bg_attrs = CgbBgTileAttributes::new(0x02);
    let obj_attrs = CgbObjAttributes::new(0x05);
    let output = ppu.mix_bg_and_obj(1, Some(bg_attrs), 1, cgb_obj_pixel(2, obj_attrs));
    assert_eq!(
        output,
        MixedPixel::object_with_cgb_attrs(2, false, Some(obj_attrs))
    );
}

#[test]
fn cgb_bg_color_zero_and_lcdc0_clear_let_obj_win_priority() {
    let mut ppu = Ppu::new(ConsoleModel::GameBoyColor);
    enable_cgb_obj_transfer(&mut ppu);

    let bg_attrs = CgbBgTileAttributes::new(CGB_BG_ATTR_PRIORITY_BIT | 0x02);
    let obj_attrs = CgbObjAttributes::new(CGB_OBJ_ATTR_BG_OVER_OBJ_BIT | 0x05);
    let output = ppu.mix_bg_and_obj(0, Some(bg_attrs), 0, cgb_obj_pixel(2, obj_attrs));
    assert_eq!(
        output,
        MixedPixel::object_with_cgb_attrs(2, false, Some(obj_attrs))
    );

    set_cgb_transfer_lcdc(&mut ppu, LCDC_OBJ_ENABLE_BIT);
    let output = ppu.mix_bg_and_obj(1, Some(bg_attrs), 0, cgb_obj_pixel(2, obj_attrs));
    assert_eq!(
        output,
        MixedPixel::object_with_cgb_attrs(2, false, Some(obj_attrs))
    );

    let transparent_obj = cgb_obj_pixel(0, obj_attrs);
    let output = ppu.mix_bg_and_obj(1, Some(bg_attrs), 0, transparent_obj);
    assert_eq!(
        output,
        MixedPixel::background_with_cgb_attrs(1, Some(bg_attrs))
    );
}

#[test]
fn framebuffer_applies_bgp_without_changing_logical_scanline_colors() {
    let mut vram_bytes = [0; TEST_VRAM_BYTES];

    write_bg_tile_row(&mut vram_bytes, 0, 0, 0x55, 0x33);
    write_bg_tilemap_entry(&mut vram_bytes, 0, 0, 0);

    let mut ppu = PpuTestRig::dmg()
        .with_oam([0; 160])
        .with_vram(vram_bytes)
        .with_startup_state(PpuStartupState {
            lcdc: 0x91,
            stat: 0x82,
            scy: 0x00,
            scx: 0x00,
            ly: 0x00,
            lyc: 0x00,
            bgp: 0x1B,
            wy: 0x00,
            wx: 0x00,
            obj_palette_read_policy: DmgObjPaletteReadPolicy::ReadAsFfUntilWritten,
        });

    ppu.advance_until_hblank();

    let snapshot = ppu.snapshot();
    assert_eq!(
        &snapshot.current_scanline_pixels[..8],
        &[0, 1, 2, 3, 0, 1, 2, 3]
    );
    assert_eq!(&ppu.framebuffer()[..8], &[3, 2, 1, 0, 3, 2, 1, 0]);
}

#[test]
fn dmg_pixel_output_uses_the_committed_bgp() {
    let mut ppu = Ppu::new(ConsoleModel::GameBoy);
    ppu.apply_startup_state(PpuStartupState {
        lcdc: 0xB1,
        stat: 0x83,
        scy: 0x00,
        scx: 0x00,
        ly: 0x00,
        lyc: 0x00,
        bgp: 0xE4,
        wy: 0x00,
        wx: 0x00,
        obj_palette_read_policy: DmgObjPaletteReadPolicy::ReadAsFfUntilWritten,
    });
    ppu.visible_output = PpuVisibleOutputState::Driving;
    ppu.line_dot = MODE2_DOTS + MODE3_BG_FETCH_PRIMING_DOTS;
    ppu.visible_registers.bgp = 0x1B;
    ppu.pipeline_registers.bgp = 0xE4;
    ppu.bgp = 0xE4;
    ppu.bg_pipeline_state.scx_discard_remaining = 0;
    ppu.bg_pipeline_state.current_transfer_x = 8;
    ppu.bg_pipeline_state.transfer_phase = Mode3TransferPhase::Output;
    ppu.bg_pipeline_state.fifo.push_back(1);

    let _ = ppu.advance_mode3_output_phase();

    assert_eq!(ppu.snapshot().current_scanline_pixels[0], 1);
    assert_eq!(ppu.framebuffer()[0], 2);
}

#[test]
fn first_visible_pixel_uses_live_lcdc_instead_of_the_delayed_copy() {
    let mut ppu = Ppu::new(ConsoleModel::GameBoy);
    ppu.visible_output = PpuVisibleOutputState::Driving;
    ppu.visible_registers.lcdc = 0x93;
    ppu.pipeline_registers.lcdc = 0x91;
    ppu.line_dot = MODE2_DOTS + MODE3_BG_FETCH_PRIMING_DOTS;
    ppu.bg_pipeline_state.current_transfer_x = 8;
    ppu.bg_pipeline_state.transfer_phase = Mode3TransferPhase::Output;
    ppu.bg_pipeline_state.fifo.push_back(1);
    ppu.obj_pipeline_state.fifo.push_back(ObjPixel {
        color: 2,
        palette_obp1: false,
        bg_over_obj: false,
        cgb_obj_attrs: None,
        sprite_x: 8,
        oam_index: 0,
    });

    let _ = ppu.advance_mode3_output_phase();

    assert_eq!(ppu.snapshot().current_scanline_pixels[0], 2);
}

#[test]
fn later_visible_pixels_use_the_delayed_lcdc_copy() {
    let mut ppu = Ppu::new(ConsoleModel::GameBoy);
    ppu.visible_output = PpuVisibleOutputState::Driving;
    ppu.visible_registers.lcdc = 0x93;
    ppu.pipeline_registers.lcdc = 0x91;
    ppu.line_dot = MODE2_DOTS + MODE3_BG_FETCH_PRIMING_DOTS + 1;
    ppu.bg_pipeline_state.current_transfer_x = 9;
    ppu.bg_pipeline_state.visible_pixels_output = 1;
    ppu.bg_pipeline_state.transfer_phase = Mode3TransferPhase::Output;
    ppu.bg_pipeline_state.fifo.push_back(1);
    ppu.obj_pipeline_state.fifo.push_back(ObjPixel {
        color: 2,
        palette_obp1: false,
        bg_over_obj: false,
        cgb_obj_attrs: None,
        sprite_x: 9,
        oam_index: 0,
    });

    let _ = ppu.advance_mode3_output_phase();

    assert_eq!(ppu.snapshot().current_scanline_pixels[1], 1);
}

#[test]
fn later_visible_pixels_use_the_live_lcdc_bg_enable_bit() {
    let mut ppu = Ppu::new(ConsoleModel::GameBoy);
    ppu.visible_output = PpuVisibleOutputState::Driving;
    ppu.visible_registers.lcdc = 0x92;
    ppu.pipeline_registers.lcdc = 0x93;
    ppu.line_dot = MODE2_DOTS + MODE3_BG_FETCH_PRIMING_DOTS + 1;
    ppu.bg_pipeline_state.current_transfer_x = 9;
    ppu.bg_pipeline_state.visible_pixels_output = 1;
    ppu.bg_pipeline_state.transfer_phase = Mode3TransferPhase::Output;
    ppu.bg_pipeline_state.fifo.push_back(1);

    let _ = ppu.advance_mode3_output_phase();

    assert_eq!(ppu.snapshot().current_scanline_pixels[1], 0);
}

#[test]
fn later_visible_pixels_keep_live_bg_output_when_only_the_delayed_copy_disables_bg() {
    let mut ppu = Ppu::new(ConsoleModel::GameBoy);
    ppu.visible_output = PpuVisibleOutputState::Driving;
    ppu.visible_registers.lcdc = 0x93;
    ppu.pipeline_registers.lcdc = 0x92;
    ppu.line_dot = MODE2_DOTS + MODE3_BG_FETCH_PRIMING_DOTS + 1;
    ppu.bg_pipeline_state.current_transfer_x = 9;
    ppu.bg_pipeline_state.visible_pixels_output = 1;
    ppu.bg_pipeline_state.transfer_phase = Mode3TransferPhase::Output;
    ppu.bg_pipeline_state.fifo.push_back(1);

    let _ = ppu.advance_mode3_output_phase();

    assert_eq!(ppu.snapshot().current_scanline_pixels[1], 1);
}

#[test]
fn bg_disabled_background_pixels_force_white_panel_output_on_dmg() {
    let mut ppu = Ppu::new(ConsoleModel::GameBoy);
    ppu.visible_output = PpuVisibleOutputState::Driving;
    ppu.visible_registers.lcdc = 0x92;
    ppu.pipeline_registers.lcdc = 0x93;
    ppu.visible_registers.bgp = 0x1B;
    ppu.line_dot = MODE2_DOTS + MODE3_BG_FETCH_PRIMING_DOTS;
    ppu.bg_pipeline_state.current_transfer_x = 8;
    ppu.bg_pipeline_state.transfer_phase = Mode3TransferPhase::Output;
    ppu.bg_pipeline_state.fifo.push_back(1);

    let _ = ppu.advance_mode3_output_phase();

    assert_eq!(ppu.snapshot().current_scanline_pixels[0], 0);
    assert_eq!(ppu.framebuffer()[0], 0);
}

#[test]
fn bg_disabled_background_pixels_keep_the_underlying_mixed_bg_color_on_dmg() {
    let mut ppu = Ppu::new(ConsoleModel::GameBoy);
    ppu.visible_output = PpuVisibleOutputState::Driving;
    ppu.visible_registers.lcdc = 0x92;
    ppu.pipeline_registers.lcdc = 0x93;
    ppu.visible_registers.bgp = 0xE4;
    ppu.line_dot = MODE2_DOTS + MODE3_BG_FETCH_PRIMING_DOTS;
    ppu.bg_pipeline_state.current_transfer_x = 8;
    ppu.bg_pipeline_state.transfer_phase = Mode3TransferPhase::Output;
    ppu.bg_pipeline_state.fifo.push_back(2);

    let _ = ppu.advance_mode3_output_phase();

    assert_eq!(
        ppu.current_scanline_mixed_pixels[0],
        MixedPixel::background(2)
    );
    assert_eq!(ppu.snapshot().current_scanline_pixels[0], 0);
    assert_eq!(ppu.framebuffer()[0], 0);
}

#[test]
fn dmg_single_left_sprite_lcdc0_first_write_retroactively_forces_the_expected_left_edge_window() {
    let mut ppu = Ppu::new(ConsoleModel::GameBoy);
    ppu.lcdc = 0x93;
    ppu.lcd_state = PpuLcdState::Enabled;
    ppu.visible_output = PpuVisibleOutputState::Driving;
    ppu.visible_registers.lcdc = 0x93;
    ppu.pipeline_registers.lcdc = 0x93;
    ppu.visible_registers.bgp = 0xE4;
    ppu.line_dot = 104;
    ppu.bg_pipeline_state.visible_pixels_output = 4;
    ppu.bg_pipeline_state.current_transfer_x = 12;
    ppu.mode2_scan_state.selected_sprite_count = 1;
    ppu.mode2_scan_state.selected_sprites[0] = Some(PpuSelectedSprite {
        oam_index: 0,
        y: 16,
        x: 0,
        tile_index: 0,
        attributes: 0,
    });

    for (x, color) in [1, 2, 3, 1].into_iter().enumerate() {
        let pixel = MixedPixel::background(color);
        ppu.current_scanline_mixed_pixels[x] = pixel;
        ppu.current_scanline_pixels[x] = color;
        ppu.current_scanline_dmg_bg_forced_white[x] = false;
        ppu.framebuffer[x] = ppu.map_mixed_pixel_to_panel_shade(pixel);
    }

    ppu.write_register(0xFF40, 0x92);

    assert_eq!(&ppu.current_scanline_pixels[..4], &[0, 0, 0, 0]);
    assert_eq!(&ppu.framebuffer()[..4], &[0, 0, 0, 0]);
    assert!(
        ppu.current_scanline_dmg_bg_forced_white[..4]
            .iter()
            .all(|&dot| dot)
    );
    assert_eq!(
        &ppu.current_scanline_mixed_pixels[..4],
        &[
            MixedPixel::background(1),
            MixedPixel::background(2),
            MixedPixel::background(3),
            MixedPixel::background(1),
        ]
    );
}

#[test]
fn dmg_single_left_sprite_lcdc0_second_write_restores_the_expected_retroactive_window() {
    let mut ppu = Ppu::new(ConsoleModel::GameBoy);
    ppu.lcdc = 0x92;
    ppu.lcd_state = PpuLcdState::Enabled;
    ppu.visible_output = PpuVisibleOutputState::Driving;
    ppu.visible_registers.lcdc = 0x92;
    ppu.pipeline_registers.lcdc = 0x92;
    ppu.visible_registers.bgp = 0xE4;
    ppu.line_dot = 116;
    ppu.bg_pipeline_state.visible_pixels_output = 16;
    ppu.bg_pipeline_state.current_transfer_x = 24;
    ppu.mode2_scan_state.selected_sprite_count = 1;
    ppu.mode2_scan_state.selected_sprites[0] = Some(PpuSelectedSprite {
        oam_index: 0,
        y: 16,
        x: 0,
        tile_index: 0,
        attributes: 0,
    });
    ppu.dmg_panel_live_write_state
        .lcdc0
        .current_line_bg_enable_write_count = 1;

    for x in 0..16 {
        let color = ((x % 3) + 1) as u8;
        let pixel = MixedPixel::background(color);
        ppu.current_scanline_mixed_pixels[x] = pixel;
        ppu.current_scanline_pixels[x] = 0;
        ppu.current_scanline_dmg_bg_forced_white[x] = true;
        ppu.framebuffer[x] = 0;
    }

    ppu.write_register(0xFF40, 0x93);

    assert_eq!(&ppu.current_scanline_pixels[..11], &[0; 11]);
    assert_eq!(&ppu.framebuffer()[..11], &[0; 11]);
    assert!(
        ppu.current_scanline_dmg_bg_forced_white[..11]
            .iter()
            .all(|&dot| dot)
    );

    let expected_restored_pixels = [3, 1, 2, 3, 1];
    assert_eq!(
        &ppu.current_scanline_pixels[11..16],
        &expected_restored_pixels
    );
    assert_eq!(&ppu.framebuffer()[11..16], &expected_restored_pixels);
    assert!(
        ppu.current_scanline_dmg_bg_forced_white[11..16]
            .iter()
            .all(|&dot| !dot)
    );
}

#[test]
fn cgb_dmg_software_lcdc0_repaint_updates_rgb555_white_and_forced_blank_paths() {
    for operating_mode in [
        crate::model::OperatingMode::GbCompatible,
        crate::model::OperatingMode::CgbDmgExt,
    ] {
        let mut ppu = Ppu::new(ConsoleModel::GameBoyColor);
        ppu.apply_operating_mode_state(operating_mode);
        ppu.lcdc = 0x93;
        ppu.lcd_state = PpuLcdState::Enabled;
        ppu.visible_output = PpuVisibleOutputState::Driving;
        ppu.runtime.panel.visible_output = PpuVisibleOutputState::Driving;
        ppu.visible_registers.lcdc = 0x93;
        ppu.pipeline_registers.lcdc = 0x93;
        ppu.visible_registers.bgp = 0xE4;
        ppu.pipeline_registers.bgp = 0xE4;
        ppu.line_dot = 104;
        ppu.bg_pipeline_state.visible_pixels_output = 4;
        ppu.bg_pipeline_state.current_transfer_x = 12;
        // Only the pixels output on the last two dots are still ahead of the `LCDC.0` lookup.
        ppu.dmg_panel_live_write_state
            .recent_visible_pixel_line_dots = [101, 102, 103, 104];
        for x in 0..4 {
            ppu.current_scanline_mixed_pixels[x] = MixedPixel::background(2);
            ppu.current_scanline_pixels[x] = 2;
            ppu.current_scanline_dmg_bg_forced_white[x] = false;
            ppu.framebuffer[x] = 2;
            ppu.framebuffer_rgb555[x] = 0x03E0;
        }

        ppu.write_register(0xFF40, 0x92);

        assert_eq!(&ppu.current_scanline_pixels[..4], &[2, 2, 0, 0]);
        assert_eq!(&ppu.framebuffer()[..4], &[2, 2, 0, 0]);
        assert_eq!(
            &ppu.current_scanline_dmg_bg_forced_white[..4],
            &[false, false, true, true],
            "{operating_mode:?}"
        );
        assert_eq!(
            &ppu.cgb_framebuffer_rgb555()
                .expect("CGB model should expose the RGB555 framebuffer")[..4],
            &[0x03E0, 0x03E0, RGB555_WHITE, RGB555_WHITE],
            "{operating_mode:?}"
        );
    }
}

#[test]
fn dmg_single_left_sprite_lcdc0_first_write_waits_until_the_modeled_future_onset() {
    let mut ppu = Ppu::new(ConsoleModel::GameBoy);
    ppu.lcdc = 0x93;
    ppu.lcd_state = PpuLcdState::Enabled;
    ppu.visible_output = PpuVisibleOutputState::Driving;
    ppu.visible_registers.lcdc = 0x93;
    ppu.pipeline_registers.lcdc = 0x93;
    ppu.line_dot = 104;
    ppu.bg_pipeline_state.visible_pixels_output = 0;
    ppu.bg_pipeline_state.current_transfer_x = 8;
    ppu.mode2_scan_state.selected_sprite_count = 1;
    ppu.mode2_scan_state.selected_sprites[0] = Some(PpuSelectedSprite {
        oam_index: 0,
        y: 16,
        x: 3,
        tile_index: 0,
        attributes: 0,
    });

    ppu.write_register(0xFF40, 0x92);

    assert_eq!(
        ppu.dmg_panel_live_write_state
            .lcdc0
            .bg_enable_visible_hold
            .override_value,
        Some(true)
    );
    assert_eq!(
        ppu.dmg_panel_live_write_state
            .lcdc0
            .bg_enable_visible_hold
            .pixels_remaining,
        2
    );
    assert!(ppu.pixel_transfer_bg_enabled());

    ppu.consume_dmg_lcdc0_bg_enable_visible_hold();
    assert!(ppu.pixel_transfer_bg_enabled());

    ppu.consume_dmg_lcdc0_bg_enable_visible_hold();
    ppu.sync_visible_registers();
    assert!(!ppu.pixel_transfer_bg_enabled());
}

#[test]
fn dmg_single_left_sprite_lcdc0_second_write_waits_until_the_modeled_future_onset() {
    let mut ppu = Ppu::new(ConsoleModel::GameBoy);
    ppu.lcdc = 0x92;
    ppu.lcd_state = PpuLcdState::Enabled;
    ppu.visible_output = PpuVisibleOutputState::Driving;
    ppu.visible_registers.lcdc = 0x92;
    ppu.pipeline_registers.lcdc = 0x92;
    ppu.line_dot = 116;
    ppu.bg_pipeline_state.visible_pixels_output = 12;
    ppu.bg_pipeline_state.current_transfer_x = 20;
    ppu.mode2_scan_state.selected_sprite_count = 1;
    ppu.mode2_scan_state.selected_sprites[0] = Some(PpuSelectedSprite {
        oam_index: 0,
        y: 16,
        x: 3,
        tile_index: 0,
        attributes: 0,
    });
    ppu.dmg_panel_live_write_state
        .lcdc0
        .current_line_bg_enable_write_count = 1;

    ppu.write_register(0xFF40, 0x93);

    assert_eq!(
        ppu.dmg_panel_live_write_state
            .lcdc0
            .bg_enable_visible_hold
            .override_value,
        Some(false)
    );
    assert_eq!(
        ppu.dmg_panel_live_write_state
            .lcdc0
            .bg_enable_visible_hold
            .pixels_remaining,
        2
    );
    assert!(!ppu.pixel_transfer_bg_enabled());

    ppu.consume_dmg_lcdc0_bg_enable_visible_hold();
    assert!(!ppu.pixel_transfer_bg_enabled());

    ppu.consume_dmg_lcdc0_bg_enable_visible_hold();
    ppu.sync_visible_registers();
    assert!(ppu.pixel_transfer_bg_enabled());
}

#[test]
fn bg_disabled_background_pixels_stay_white_during_retroactive_bgp_repaint() {
    let mut ppu = Ppu::new(ConsoleModel::GameBoy);
    ppu.apply_startup_state(PpuStartupState {
        lcdc: 0x90,
        stat: 0x83,
        scy: 0x00,
        scx: 0x00,
        ly: 0x00,
        lyc: 0x00,
        bgp: 0x11,
        wy: 0x00,
        wx: 0x00,
        obj_palette_read_policy: DmgObjPaletteReadPolicy::ReadAsFfUntilWritten,
    });
    ppu.visible_output = PpuVisibleOutputState::Driving;
    ppu.line_dot = MODE2_DOTS + MODE3_BG_FETCH_PRIMING_DOTS;
    ppu.bg_pipeline_state.current_transfer_x = 8;
    ppu.bg_pipeline_state.transfer_phase = Mode3TransferPhase::Output;
    for _ in 0..4 {
        ppu.bg_pipeline_state.fifo.push_back(0);
        let _ = ppu.advance_mode3_output_phase();
    }

    assert_eq!(&ppu.framebuffer()[..4], &[0, 0, 0, 0]);

    ppu.write_register_with_source(0xFF47, 0x12, PpuRegisterWriteSource::CpuMmioCommit);

    assert_eq!(&ppu.framebuffer()[..4], &[0, 0, 0, 0]);
}

#[test]
fn bg_disabled_does_not_hide_obj_panel_output_on_dmg() {
    let mut ppu = Ppu::new(ConsoleModel::GameBoy);
    ppu.visible_output = PpuVisibleOutputState::Driving;
    ppu.visible_registers.lcdc = 0x92;
    ppu.pipeline_registers.lcdc = 0x93;
    ppu.visible_registers.bgp = 0x1B;
    ppu.visible_registers.obp0 = Some(0xE4);
    ppu.line_dot = MODE2_DOTS + MODE3_BG_FETCH_PRIMING_DOTS;
    ppu.bg_pipeline_state.current_transfer_x = 8;
    ppu.bg_pipeline_state.transfer_phase = Mode3TransferPhase::Output;
    ppu.bg_pipeline_state.fifo.push_back(1);
    ppu.obj_pipeline_state.fifo.push_back(ObjPixel {
        color: 2,
        palette_obp1: false,
        bg_over_obj: false,
        cgb_obj_attrs: None,
        sprite_x: 8,
        oam_index: 0,
    });

    let _ = ppu.advance_mode3_output_phase();

    assert_eq!(ppu.snapshot().current_scanline_pixels[0], 2);
    assert_eq!(ppu.framebuffer()[0], 2);
}

#[test]
fn first_visible_pixel_with_bg_disabled_still_consumes_the_bg_fifo() {
    let mut ppu = Ppu::new(ConsoleModel::GameBoy);
    ppu.visible_output = PpuVisibleOutputState::Driving;
    ppu.visible_registers.lcdc = 0x92;
    ppu.pipeline_registers.lcdc = 0x93;
    ppu.line_dot = MODE2_DOTS + MODE3_BG_FETCH_PRIMING_DOTS;
    ppu.bg_pipeline_state.current_transfer_x = 8;
    ppu.bg_pipeline_state.transfer_phase = Mode3TransferPhase::Output;
    ppu.bg_pipeline_state.fifo.push_back(1);
    ppu.bg_pipeline_state
        .fifo
        .push_back_cached_slot(Some(BgFifoPixelCached::new(
            BgCachedSlice {
                source: PpuBgFetcherSource::Background,
                fetch_x: BG_TILE_WIDTH as u16,
                tile_low: 0xFF,
                tile_high: 0x00,
                ..BgCachedSlice::default()
            },
            0,
        )));
    ppu.obj_pipeline_state.fifo.push_back(ObjPixel {
        color: 2,
        palette_obp1: false,
        bg_over_obj: false,
        cgb_obj_attrs: None,
        sprite_x: 8,
        oam_index: 0,
    });

    let _ = ppu.advance_mode3_output_phase();

    assert_eq!(ppu.snapshot().current_scanline_pixels[0], 2);
    assert_eq!(ppu.bg_pipeline_state.current_transfer_x, 9);
    assert_eq!(ppu.bg_pipeline_state.visible_pixels_output, 1);
    assert!(ppu.bg_pipeline_state.fifo.is_empty());
    assert!(ppu.bg_pipeline_state.fifo.is_empty());
}

#[test]
fn later_visible_pixel_with_bg_disabled_still_consumes_the_bg_fifo() {
    let mut ppu = Ppu::new(ConsoleModel::GameBoy);
    ppu.visible_output = PpuVisibleOutputState::Driving;
    ppu.visible_registers.lcdc = 0x93;
    ppu.pipeline_registers.lcdc = 0x92;
    ppu.line_dot = MODE2_DOTS + MODE3_BG_FETCH_PRIMING_DOTS + 1;
    ppu.bg_pipeline_state.current_transfer_x = 9;
    ppu.bg_pipeline_state.visible_pixels_output = 1;
    ppu.bg_pipeline_state.transfer_phase = Mode3TransferPhase::Output;
    ppu.bg_pipeline_state.fifo.push_back(1);
    ppu.bg_pipeline_state
        .fifo
        .push_back_cached_slot(Some(BgFifoPixelCached::new(
            BgCachedSlice {
                source: PpuBgFetcherSource::Background,
                fetch_x: BG_TILE_WIDTH as u16,
                tile_low: 0xFF,
                tile_high: 0x00,
                ..BgCachedSlice::default()
            },
            0,
        )));
    ppu.obj_pipeline_state.fifo.push_back(ObjPixel {
        color: 2,
        palette_obp1: false,
        bg_over_obj: false,
        cgb_obj_attrs: None,
        sprite_x: 9,
        oam_index: 0,
    });

    let _ = ppu.advance_mode3_output_phase();

    assert_eq!(ppu.snapshot().current_scanline_pixels[1], 2);
    assert_eq!(ppu.bg_pipeline_state.current_transfer_x, 10);
    assert_eq!(ppu.bg_pipeline_state.visible_pixels_output, 2);
    assert!(ppu.bg_pipeline_state.fifo.is_empty());
    assert!(ppu.bg_pipeline_state.fifo.is_empty());
}

#[test]
fn framebuffer_applies_obj_palette_selection_without_changing_logical_obj_colors() {
    let mut ppu = PpuTestRig::dmg();
    ppu.write_oam_entry_with_attributes(0, 16, 8, 0, 0x10);
    ppu.write_bg_tile_row(0, 0, 0xFF, 0x00);
    ppu.apply_startup_state(PpuStartupState {
        lcdc: 0x92,
        stat: 0x82,
        scy: 0x00,
        scx: 0x00,
        ly: 0x00,
        lyc: 0x00,
        bgp: 0xE4,
        wy: 0x00,
        wx: 0x00,
        obj_palette_read_policy: DmgObjPaletteReadPolicy::ReadAsFfUntilWritten,
    });
    ppu.write_register(0xFF48, 0xE4);
    ppu.write_register(0xFF49, 0x0C);

    ppu.advance_until_hblank();

    let snapshot = ppu.snapshot();
    assert_eq!(&snapshot.current_scanline_pixels[..8], &[1; 8]);
    assert_eq!(&ppu.framebuffer()[..8], &[3; 8]);
}

/// Builds a DMG line that has just output `ages.len()` pixels of color 1, the newest `ages[last]` dots ago. `BGP` and `OBP0` map color 1 to shade 1.
fn dmg_palette_lead_ppu(line_dot: u16, first_x: usize, ages: &[u16], pixel: MixedPixel) -> Ppu {
    let mut ppu = Ppu::new(ConsoleModel::GameBoy);
    ppu.apply_startup_state(PpuStartupState {
        lcdc: 0x93,
        stat: 0x83,
        scy: 0x00,
        scx: 0x00,
        ly: 0x00,
        lyc: 0x00,
        bgp: 0x04,
        wy: 0x00,
        wx: 0x00,
        obj_palette_read_policy: DmgObjPaletteReadPolicy::ReadAsFfUntilWritten,
    });
    ppu.obp0 = Some(0x04);
    ppu.visible_registers.obp0 = Some(0x04);
    ppu.visible_output = PpuVisibleOutputState::Driving;
    ppu.line_dot = line_dot;
    ppu.bg_pipeline_state.visible_pixels_output = (first_x + ages.len()) as u8;
    for (x, age) in (first_x..).zip(ages) {
        ppu.current_scanline_mixed_pixels[x] = pixel;
        ppu.framebuffer[x] = 1;
        ppu.dmg_panel_live_write_state
            .recent_visible_pixel_line_dots[x % PALETTE_WRITE_LEAD_DOTS] = line_dot - age;
    }
    ppu
}

#[test]
fn dmg_palette_write_reaches_the_pixels_of_the_last_four_dots_and_mixes_the_oldest() {
    // 0x04 | 0x08 maps color 1 to shade 3 for the pixel output three dots before the write.
    for (ages, expected) in [
        (&[4, 3, 2, 1, 0][..], &[1, 3, 2, 2, 2][..]),
        (&[4, 2, 1, 0], &[1, 2, 2, 2]),
        (&[9, 8, 7], &[1, 1, 1]),
    ] {
        for (address, pixel) in [
            (0xFF47, MixedPixel::background(1)),
            (0xFF48, MixedPixel::object(1, false)),
        ] {
            let mut ppu = dmg_palette_lead_ppu(200, 20, ages, pixel);
            ppu.write_register(address, 0x08);

            assert_eq!(
                &ppu.framebuffer()[20..20 + ages.len()],
                expected,
                "{address:#06x} {ages:?}"
            );
        }
    }
}

#[test]
fn dmg_palette_write_leaves_pixels_of_other_palettes_alone() {
    let mut ppu = dmg_palette_lead_ppu(200, 20, &[3, 2, 1, 0], MixedPixel::background(1));
    ppu.current_scanline_mixed_pixels[21] = MixedPixel::object(1, false);

    ppu.write_register(0xFF48, 0x08);

    assert_eq!(&ppu.framebuffer()[20..24], &[1, 2, 1, 1]);
}

#[test]
fn dmg_first_pixel_of_the_line_takes_the_new_palette_without_mixing() {
    // AGE `m3-bg-bgp-dmgC`, rows 9 and 21.
    let mut ppu = dmg_palette_lead_ppu(200, 0, &[3, 2, 1, 0], MixedPixel::background(1));

    ppu.write_register(0xFF47, 0x08);

    assert_eq!(&ppu.framebuffer()[..4], &[2, 2, 2, 2]);
}

#[test]
fn dmg_palette_write_in_early_hblank_still_reaches_the_last_pixels() {
    let mut ppu = dmg_palette_lead_ppu(
        MODE0_START_DOT + 1,
        156,
        &[5, 4, 3, 2],
        MixedPixel::background(1),
    );

    ppu.write_register(0xFF47, 0x08);

    assert_eq!(&ppu.framebuffer()[156..160], &[1, 1, 3, 2]);
}

#[test]
fn cgb_dmg_software_bgp_cpu_commit_recolors_recent_bg_pixels_through_cgb_adapter() {
    for operating_mode in [
        crate::model::OperatingMode::GbCompatible,
        crate::model::OperatingMode::CgbDmgExt,
    ] {
        let mut ppu = Ppu::new(ConsoleModel::GameBoyColor);
        ppu.apply_startup_state(PpuStartupState {
            lcdc: 0x91,
            stat: 0x83,
            scy: 0x00,
            scx: 0x00,
            ly: 0x00,
            lyc: 0x00,
            bgp: 0x01,
            wy: 0x00,
            wx: 0x00,
            obj_palette_read_policy: DmgObjPaletteReadPolicy::ReadAsFfUntilWritten,
        });
        let [color2_low, color2_high] = 0x03E0_u16.to_le_bytes();
        let [color3_low, color3_high] = 0x7C00_u16.to_le_bytes();
        ppu.cgb_palettes
            .port_mut(CgbPaletteKind::Background)
            .write_palette_bytes(
                0,
                [0, 0, 0, 0, color2_low, color2_high, color3_low, color3_high],
            );
        ppu.apply_operating_mode_state(operating_mode);
        ppu.visible_output = PpuVisibleOutputState::Driving;
        ppu.line_dot = MODE2_DOTS + MODE3_BG_FETCH_PRIMING_DOTS + 25;
        ppu.visible_registers.bgp = 0x01;
        ppu.pipeline_registers.bgp = 0x01;
        ppu.bg_pipeline_state.visible_pixels_output = 25;
        ppu.bg_pipeline_state.current_transfer_x = 33;
        ppu.current_scanline_mixed_pixels[21..25].fill(MixedPixel::background(0));
        ppu.framebuffer[21..25].fill(1);
        ppu.framebuffer_rgb555[21..25].fill(0x1111);
        // An object stall separates the first pixel from the rest, so it is already past the palette lookup.
        let line_dot = ppu.line_dot;
        for (x, age) in [(21, 5), (22, 2), (23, 1), (24, 0)] {
            ppu.dmg_panel_live_write_state
                .recent_visible_pixel_line_dots[x % PALETTE_WRITE_LEAD_DOTS] = line_dot - age;
        }

        ppu.write_register_with_source(0xFF47, 0x02, PpuRegisterWriteSource::CpuMmioCommit);

        assert_eq!(ppu.bgp, 0x02);
        assert_eq!(&ppu.framebuffer()[21..25], &[1, 2, 2, 2]);
        assert_eq!(
            &ppu.cgb_framebuffer_rgb555()
                .expect("CGB model should expose the RGB555 framebuffer")[21..25],
            &[0x1111, 0x03E0, 0x03E0, 0x03E0]
        );
    }
}

#[test]
fn cgb_native_obp0_write_during_mode3_does_not_retroactively_recolor_recent_obj_pixels() {
    let mut ppu = Ppu::new(ConsoleModel::GameBoyColor);
    ppu.apply_startup_state(PpuStartupState {
        lcdc: 0x82,
        stat: 0x83,
        scy: 0x00,
        scx: 0x00,
        ly: 0x00,
        lyc: 0x00,
        bgp: 0xE4,
        wy: 0x00,
        wx: 0x00,
        obj_palette_read_policy: DmgObjPaletteReadPolicy::ReadAsFfUntilWritten,
    });
    ppu.visible_output = PpuVisibleOutputState::Driving;
    ppu.line_dot = 200;
    ppu.bg_pipeline_state.visible_pixels_output = 10;
    ppu.obp0 = Some(0x08);
    ppu.visible_registers.obp0 = Some(0x08);
    ppu.current_scanline_mixed_pixels[2..6].fill(MixedPixel::object(1, false));
    ppu.framebuffer[2..6].fill(2);

    ppu.write_register(0xFF48, 0x04);

    assert_eq!(ppu.obp0, Some(0x04));
    assert_eq!(&ppu.framebuffer()[2..6], &[2, 2, 2, 2]);
}

#[test]
fn cgb_dmg_software_obp0_write_during_mode3_recolors_recent_obj_pixels_through_cgb_adapter() {
    for operating_mode in [
        crate::model::OperatingMode::GbCompatible,
        crate::model::OperatingMode::CgbDmgExt,
    ] {
        let mut ppu = Ppu::new(ConsoleModel::GameBoyColor);
        ppu.apply_startup_state(PpuStartupState {
            lcdc: 0x82,
            stat: 0x83,
            scy: 0x00,
            scx: 0x00,
            ly: 0x00,
            lyc: 0x00,
            bgp: 0xE4,
            wy: 0x00,
            wx: 0x00,
            obj_palette_read_policy: DmgObjPaletteReadPolicy::ReadAsFfUntilWritten,
        });
        let [color1_low, color1_high] = 0x03E0_u16.to_le_bytes();
        let [color2_low, color2_high] = 0x7C00_u16.to_le_bytes();
        ppu.cgb_palettes
            .port_mut(CgbPaletteKind::Object)
            .write_palette_bytes(
                0,
                [0, 0, color1_low, color1_high, color2_low, color2_high, 0, 0],
            );
        ppu.apply_operating_mode_state(operating_mode);
        ppu.visible_output = PpuVisibleOutputState::Driving;
        ppu.line_dot = 200;
        ppu.bg_pipeline_state.visible_pixels_output = 6;
        ppu.obp0 = Some(0x08);
        ppu.visible_registers.obp0 = Some(0x08);
        ppu.current_scanline_mixed_pixels[2..6].fill(MixedPixel::object(1, false));
        ppu.framebuffer[2..6].fill(2);
        ppu.framebuffer_rgb555[2..6].fill(0x1111);
        for (x, output_line_dot) in [(2, 197), (3, 198), (4, 199), (5, 200)] {
            ppu.dmg_panel_live_write_state
                .recent_visible_pixel_line_dots[x % PALETTE_WRITE_LEAD_DOTS] = output_line_dot;
        }

        ppu.write_register(0xFF48, 0x04);

        assert_eq!(ppu.obp0, Some(0x04));
        assert_eq!(&ppu.framebuffer()[2..6], &[1, 1, 1, 1]);
        assert_eq!(
            &ppu.cgb_framebuffer_rgb555()
                .expect("CGB model should expose the RGB555 framebuffer")[2..6],
            &[0x03E0, 0x03E0, 0x03E0, 0x03E0]
        );
    }
}

#[test]
fn mixed_pixel_override_keeps_background_palette_when_an_obj_register_is_overridden() {
    let visible = PpuVisibleRegisters {
        bgp: 0xE4,
        obp0: Some(0x39),
        ..PpuVisibleRegisters::default()
    };

    assert_eq!(
        visible.palette_for_mixed_pixel_with_override(
            MixedPixel::background(2),
            PpuPaletteRegister::Obp0,
            0x1B,
            0xE4,
            DmgObjPaletteReadPolicy::ReadAsFfUntilWritten,
        ),
        0xE4
    );
}
