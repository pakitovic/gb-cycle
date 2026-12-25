use super::*;

pub(in crate::ppu) const fn lcd_state_from_lcdc(lcdc: u8) -> PpuLcdState {
    if lcdc & LCDC_ENABLE_BIT != 0 {
        PpuLcdState::Enabled
    } else {
        PpuLcdState::Disabled
    }
}

pub(in crate::ppu) const fn visible_output_for_lcd_state(
    lcd_state: PpuLcdState,
) -> PpuVisibleOutputState {
    if lcd_state.is_enabled() {
        PpuVisibleOutputState::Driving
    } else {
        PpuVisibleOutputState::ForcedBlank
    }
}

pub(in crate::ppu) const fn access_mode_from_raster(
    ly: u8,
    line_dot: u16,
    mode0_start_dot: u16,
) -> PpuAccessMode {
    if ly >= VISIBLE_SCANLINES {
        PpuAccessMode::VBlank
    } else if line_dot < MODE2_DOTS {
        PpuAccessMode::OamScan
    } else if line_dot < mode0_start_dot {
        PpuAccessMode::Drawing
    } else {
        PpuAccessMode::HBlank
    }
}

pub(in crate::ppu) const fn mode_dot_from_raster_mode(
    mode: PpuAccessMode,
    line_dot: u16,
    mode0_start_dot: u16,
) -> u16 {
    match mode {
        PpuAccessMode::VBlank => line_dot,
        PpuAccessMode::OamScan => line_dot,
        PpuAccessMode::Drawing => line_dot.saturating_sub(MODE2_DOTS),
        PpuAccessMode::HBlank => line_dot.saturating_sub(mode0_start_dot),
    }
}

pub(in crate::ppu) const fn bg_tile_data_base(lcdc: u8, tile_index: u8) -> u16 {
    if lcdc & LCDC_BG_WINDOW_TILE_DATA_BIT != 0 {
        tile_index as u16 * TILE_BYTES
    } else {
        (0x1000_i16 + (tile_index as i8 as i16) * TILE_BYTES as i16) as u16
    }
}

/// VRAM offset of the tile index for a layer row and a tile-map column, in the map that `map_select_bit` of `lcdc` selects.
pub(in crate::ppu) const fn bg_tile_map_address(
    lcdc: u8,
    map_select_bit: u8,
    row: u8,
    column: u16,
) -> u16 {
    let base = if lcdc & map_select_bit != 0 {
        0x1C00
    } else {
        0x1800
    };
    base + (row / BG_TILE_WIDTH) as u16 * BG_TILE_MAP_WIDTH as u16
        + column % BG_TILE_MAP_WIDTH as u16
}

pub(in crate::ppu) const fn bg_tile_plane_address(
    lcdc: u8,
    tile_index: u8,
    attributes: CgbBgTileAttributes,
    row: u8,
    plane: u16,
) -> u16 {
    bg_tile_data_base(lcdc, tile_index)
        + cgb_bg_effective_tile_row((row % BG_TILE_WIDTH) as u16, attributes) * TILE_ROW_BYTES
        + plane
}

pub(in crate::ppu) const fn bg_tile_pixel_value(
    tile_low: u8,
    tile_high: u8,
    pixel_index: u8,
) -> u8 {
    let bit = BG_TILE_WIDTH - 1 - pixel_index;
    let low_bit = (tile_low >> bit) & 0x01;
    let high_bit = (tile_high >> bit) & 0x01;
    (high_bit << 1) | low_bit
}

pub(in crate::ppu) const fn cgb_bg_effective_tile_row(
    tile_row: u16,
    attributes: CgbBgTileAttributes,
) -> u16 {
    if attributes.vertical_flip() {
        (BG_TILE_WIDTH - 1) as u16 - tile_row
    } else {
        tile_row
    }
}

pub(in crate::ppu) const fn cgb_bg_effective_pixel_index(
    pixel_index: u8,
    attributes: CgbBgTileAttributes,
) -> u8 {
    if attributes.horizontal_flip() {
        BG_TILE_WIDTH - 1 - pixel_index
    } else {
        pixel_index
    }
}

pub(in crate::ppu) const fn bg_tile_pixel_value_with_cgb_attrs(
    tile_low: u8,
    tile_high: u8,
    pixel_index: u8,
    attributes: CgbBgTileAttributes,
) -> u8 {
    bg_tile_pixel_value(
        tile_low,
        tile_high,
        cgb_bg_effective_pixel_index(pixel_index, attributes),
    )
}

pub(in crate::ppu) const fn obj_effective_pixel_index(pixel_index: u8, attributes: u8) -> u8 {
    if attributes & CGB_OBJ_ATTR_X_FLIP_BIT != 0 {
        BG_TILE_WIDTH - 1 - pixel_index
    } else {
        pixel_index
    }
}

pub(in crate::ppu) const fn obj_tile_pixel_value(
    tile_low: u8,
    tile_high: u8,
    pixel_index: u8,
    attributes: u8,
) -> u8 {
    bg_tile_pixel_value(
        tile_low,
        tile_high,
        obj_effective_pixel_index(pixel_index, attributes),
    )
}

pub(in crate::ppu) fn read_oam_sprite(
    oam: &OamBusView<'_>,
    oam_index: u8,
) -> Option<PpuSelectedSprite> {
    let entry_start = oam_index as usize * OAM_ENTRY_BYTES;
    Some(PpuSelectedSprite {
        oam_index,
        y: oam.read(entry_start)?,
        x: oam.read(entry_start + 1)?,
        tile_index: oam.read(entry_start + 2)?,
        attributes: oam.read(entry_start + 3)?,
    })
}

/// The word that every PPU read of OAM returns while `HALT` holds a transfer in the middle of a byte: the addressed word mixed with the driven byte.
///
/// The low two bits of the even byte read `0`. Nobody knows why; the MGB capture of Mooneye `madness/mgb_oam_dma_halt_sprites` shows it.
pub(in crate::ppu) fn read_held_dma_oam_word(
    oam: &OamBusView<'_>,
    dma_oam_conflict: Option<PpuDmaOamConflict>,
) -> Option<(u8, u8)> {
    let conflict = dma_oam_conflict?;
    let held_byte = conflict.held_byte?;
    let word_offset = usize::from(conflict.word_address().checked_sub(0xFE00)?);
    Some((
        (oam.read(word_offset)? | held_byte) & 0xFC,
        oam.read(word_offset + 1)? | held_byte,
    ))
}

/// Reads the tile index and attributes of an object from live OAM.
///
/// While OAM DMA owns OAM, its destination address replaces the PPU's. On the T-cycle that moves a byte, the PPU still reads the old one, because the write lands after the PPU tick.
pub(in crate::ppu) fn read_obj_fetch_sprite_metadata(
    oam: &OamBusView<'_>,
    sprite: PpuSelectedSprite,
    dma_oam_conflict: Option<PpuDmaOamConflict>,
) -> (u8, u8) {
    if let Some(word) = read_held_dma_oam_word(oam, dma_oam_conflict) {
        return word;
    }

    let nominal_word_address = 0xFE00_u16 + sprite.oam_index as u16 * OAM_ENTRY_BYTES as u16 + 2;
    let word_address = dma_oam_conflict
        .filter(|conflict| (0xFE00..=0xFE9F).contains(&conflict.address))
        .map(PpuDmaOamConflict::word_address)
        .unwrap_or(nominal_word_address);
    let word_offset = word_address.saturating_sub(0xFE00) as usize;
    (
        oam.read(word_offset).unwrap_or(sprite.tile_index),
        oam.read(word_offset + 1).unwrap_or(sprite.attributes),
    )
}

pub(in crate::ppu) fn sprite_matches_line(sprite: PpuSelectedSprite, ly: u8, height: u8) -> bool {
    let current_line = ly as u16 + 16;
    let sprite_y = sprite.y as u16;
    let sprite_bottom = sprite_y + height as u16;

    current_line >= sprite_y && current_line < sprite_bottom
}

pub(in crate::ppu) fn read_oam_row(oam_bytes: &[u8], row: u8) -> [u8; OAM_CORRUPTION_ROW_BYTES] {
    let row_start = row as usize * OAM_CORRUPTION_ROW_BYTES;
    let mut row_bytes = [0; OAM_CORRUPTION_ROW_BYTES];
    row_bytes.copy_from_slice(&oam_bytes[row_start..row_start + OAM_CORRUPTION_ROW_BYTES]);
    row_bytes
}

pub(in crate::ppu) fn write_oam_row(
    oam_bytes: &mut [u8],
    row: u8,
    row_bytes: [u8; OAM_CORRUPTION_ROW_BYTES],
) {
    let row_start = row as usize * OAM_CORRUPTION_ROW_BYTES;
    oam_bytes[row_start..row_start + OAM_CORRUPTION_ROW_BYTES].copy_from_slice(&row_bytes);
}

pub(in crate::ppu) fn read_oam_word(oam_bytes: &[u8], row: u8, word_index: usize) -> u16 {
    let word_start = row as usize * OAM_CORRUPTION_ROW_BYTES + word_index * 2;
    u16::from_le_bytes([oam_bytes[word_start], oam_bytes[word_start + 1]])
}

pub(in crate::ppu) fn write_oam_word(oam_bytes: &mut [u8], row: u8, word_index: usize, value: u16) {
    let word_start = row as usize * OAM_CORRUPTION_ROW_BYTES + word_index * 2;
    let [low, high] = value.to_le_bytes();
    oam_bytes[word_start] = low;
    oam_bytes[word_start + 1] = high;
}

pub(in crate::ppu) fn copy_previous_row_tail(oam_bytes: &mut [u8], current_row: u8) {
    for word_index in 1..OAM_CORRUPTION_ROW_WORDS {
        let previous_word = read_oam_word(oam_bytes, current_row - 1, word_index);
        write_oam_word(oam_bytes, current_row, word_index, previous_word);
    }
}

pub(in crate::ppu) fn sprite_screen_x(sprite: PpuSelectedSprite) -> i16 {
    sprite.x as i16 - 8
}

pub(in crate::ppu) fn sprite_trigger_x(sprite: PpuSelectedSprite) -> Option<u8> {
    if sprite.x >= 168 {
        return None;
    }

    Some(sprite.x)
}

pub(in crate::ppu) fn obj_pixel_has_priority_for_mode(
    priority_mode: CgbObjPriorityMode,
    candidate: ObjPixel,
    current: ObjPixel,
) -> bool {
    if current.is_transparent() {
        return !candidate.is_transparent();
    }
    if candidate.is_transparent() {
        return false;
    }

    match priority_mode {
        CgbObjPriorityMode::CgbOamOrder => candidate.oam_index < current.oam_index,
        CgbObjPriorityMode::DmgXCoordinate => {
            candidate.sprite_x < current.sprite_x
                || (candidate.sprite_x == current.sprite_x
                    && candidate.oam_index < current.oam_index)
        }
    }
}
