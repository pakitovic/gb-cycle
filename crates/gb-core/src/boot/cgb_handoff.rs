//! Header-dependent `FF50` handoff timing of the CGB-family boot ROMs.
//!
//! Before it enables the LCD, the boot ROM checks the licensee, searches the title checksum table, and expands the selected compatibility palettes, also for native CGB cartridges. That work delays the LCD enable, so it moves the divider but not the raster. After the last VBlank wait, DMG-compatible cartridges additionally walk to their palette and may draw a logo tilemap, which moves both.
//!
//! The durations are instruction sums from the canonical `cgbE_boot.bin`; the code involved is identical in `cgb0_boot.bin`, `cgb_boot.bin`, `cgb_agb0_boot.bin`, and `cgb_agb_boot.bin`.

use crate::cartridge::CartridgeHeader;
use crate::model::{ConsoleModel, HardwareRevision};
use crate::ppu::{
    CgbBootPaletteSearch, PpuRasterPosition, cgb_boot_palette_index_and_flags,
    cgb_boot_palette_search,
};

const T_CYCLES_PER_M_CYCLE: u16 = 4;
const T_CYCLES_PER_LINE: u32 = 456;

// Reference header for every counter below: old licensee `$33` with a rejected first new-licensee character, which selects palette `28`. Mooneye `boot_div-cgbABCDE.gb` and Nitro2k01 `whichboot.gb` have such headers.
const REFERENCE_NATIVE_SYSTEM_COUNTER: u16 = 0x1E98;
const REFERENCE_DMG_COMPATIBLE_SYSTEM_COUNTER: u16 = 0x2674;
const REFERENCE_PALETTE_ID: u16 = 28;

// `cgb0_boot.bin` reaches the LCD enable later; Mooneye `boot_div-cgb0.gb` and the CGB0 `whichboot.gb` fingerprint validate the offset.
const CGB0_LCD_ENABLE_DELAY_T_CYCLES: u16 = 0x020C;
// `cgb_agb0_boot.bin` and `cgb_agb_boot.bin` execute one extra M-cycle (`INC B`) before the handoff.
const AGB_HANDOFF_DELAY_T_CYCLES: u16 = 4;

/// Internal raster position at the `FF50` unmap edge for native CGB headers. The last VBlank wait follows all header-dependent work.
const NATIVE_HANDOFF_RASTER_POSITION: PpuRasterPosition = PpuRasterPosition {
    ly: 144,
    line_dot: 164,
};
/// Internal raster position at the `FF50` unmap edge for the DMG-compatible reference header.
const REFERENCE_DMG_COMPATIBLE_HANDOFF_RASTER_POSITION: PpuRasterPosition = PpuRasterPosition {
    ly: 148,
    line_dot: 352,
};

const NATIVE_CHIME_TO_HANDOFF_T_CYCLES: u32 = 6_317_492;
const REFERENCE_DMG_COMPATIBLE_CHIME_TO_HANDOFF_T_CYCLES: u32 = 6_319_496;

// M-cycles from the old-licensee check to the palette selection.
const NEW_LICENSEE_FIRST_CHARACTER_REJECTED_M_CYCLES: u16 = 14;
const NEW_LICENSEE_SECOND_CHARACTER_REJECTED_M_CYCLES: u16 = 23;
const NEW_LICENSEE_ACCEPTED_M_CYCLES: u16 = 20;
const OLD_LICENSEE_REJECTED_M_CYCLES: u16 = 15;
const OLD_LICENSEE_ACCEPTED_M_CYCLES: u16 = 12;
// Title sum over 16 bytes plus the checksum-table search setup.
const TITLE_CHECKSUM_M_CYCLES: u16 = 141;
const TITLE_CHECKSUM_TABLE_MISS_M_CYCLES: u16 = 12;
// Leaving the search after the last table entry, with the default palette.
const TITLE_CHECKSUM_NOT_FOUND_M_CYCLES: u16 = 4;
const TITLE_CHECKSUM_FOUND_M_CYCLES: u16 = 12;
// Net setup cost: the not-taken `JR C` that enters the letter search is one M-cycle shorter than the taken one counted above.
const FOURTH_LETTER_SEARCH_M_CYCLES: u16 = 7;
const FOURTH_LETTER_MISS_M_CYCLES: u16 = 23;
const FOURTH_LETTER_FOUND_M_CYCLES: u16 = 11;
// Leaving the letter search after the last candidate, with the default palette.
const FOURTH_LETTER_NOT_FOUND_M_CYCLES: u16 = 1;

// The palette expansion runs one shuffle step per compatibility palette triplet.
const PALETTE_EXPANSION_STEPS: u16 = 30;
const PALETTE_FIRST_FLAG_CLEAR_M_CYCLES: u16 = 6;
const PALETTE_SECOND_FLAG_CLEAR_M_CYCLES: u16 = 6;
const PALETTE_THIRD_FLAG_SET_M_CYCLES: u16 = 9;

// Post-VBlank work of DMG-compatible cartridges.
const PALETTE_WALK_STEP_T_CYCLES: u16 = 32;
// The logo tilemap routine clobbers the `C` counter of the two-entry checksum loop that calls it, so the loop then runs 11 more times over VRAM. A match on the second entry has already spent one iteration more than a match on the first.
const LOGO_TILEMAP_FIRST_TITLE_CHECKSUM: u8 = 0x58;
const LOGO_TILEMAP_FIRST_TITLE_T_CYCLES: u16 = 1400;
const LOGO_TILEMAP_SECOND_TITLE_CHECKSUM: u8 = 0x43;
const LOGO_TILEMAP_SECOND_TITLE_T_CYCLES: u16 = 1440;

pub(super) fn cgb_direct_start_system_counter(
    console_model: ConsoleModel,
    revision: HardwareRevision,
    header: Option<&CartridgeHeader>,
) -> u16 {
    let reference = if is_cgb_native_cartridge(header) {
        REFERENCE_NATIVE_SYSTEM_COUNTER
    } else {
        REFERENCE_DMG_COMPATIBLE_SYSTEM_COUNTER
    };
    let pre_lcd_t_cycles = (palette_selection_m_cycles(header)
        - NEW_LICENSEE_FIRST_CHARACTER_REJECTED_M_CYCLES
        + palette_expansion_m_cycles(header))
        * T_CYCLES_PER_M_CYCLE;
    let revision_delay = if revision == HardwareRevision::CpuCgb0 {
        CGB0_LCD_ENABLE_DELAY_T_CYCLES
    } else {
        0
    };

    reference
        .wrapping_add(pre_lcd_t_cycles)
        .wrapping_add(revision_delay)
        .wrapping_add_signed(post_vblank_offset_t_cycles(header))
        .wrapping_add(agb_handoff_delay_t_cycles(console_model))
}

pub(super) fn cgb_direct_start_raster_position(
    console_model: ConsoleModel,
    header: Option<&CartridgeHeader>,
) -> PpuRasterPosition {
    let reference = if is_cgb_native_cartridge(header) {
        NATIVE_HANDOFF_RASTER_POSITION
    } else {
        REFERENCE_DMG_COMPATIBLE_HANDOFF_RASTER_POSITION
    };
    let frame_dot = (u32::from(reference.ly) * T_CYCLES_PER_LINE + u32::from(reference.line_dot))
        .wrapping_add_signed(i32::from(post_vblank_offset_t_cycles(header)))
        + u32::from(agb_handoff_delay_t_cycles(console_model));

    PpuRasterPosition {
        ly: (frame_dot / T_CYCLES_PER_LINE) as u8,
        line_dot: (frame_dot % T_CYCLES_PER_LINE) as u16,
    }
}

/// Distance from the second boot-chime note, triggered while the logo animation still runs, to the handoff.
pub(super) fn cgb_boot_chime_to_handoff_t_cycles(
    console_model: ConsoleModel,
    header: Option<&CartridgeHeader>,
) -> u32 {
    let reference = if is_cgb_native_cartridge(header) {
        NATIVE_CHIME_TO_HANDOFF_T_CYCLES
    } else {
        REFERENCE_DMG_COMPATIBLE_CHIME_TO_HANDOFF_T_CYCLES
    };

    reference.wrapping_add_signed(i32::from(post_vblank_offset_t_cycles(header)))
        + u32::from(agb_handoff_delay_t_cycles(console_model))
}

pub(super) fn is_cgb_native_cartridge(header: Option<&CartridgeHeader>) -> bool {
    header.is_some_and(|header| header.cgb_flag.enables_cgb_native_mode())
}

const fn agb_handoff_delay_t_cycles(console_model: ConsoleModel) -> u16 {
    match console_model {
        ConsoleModel::GameBoyAdvance => AGB_HANDOFF_DELAY_T_CYCLES,
        _ => 0,
    }
}

/// Duration of the licensee check and the title search. A missing header follows the reference path.
fn palette_selection_m_cycles(header: Option<&CartridgeHeader>) -> u16 {
    let Some(header) = header else {
        return NEW_LICENSEE_FIRST_CHARACTER_REJECTED_M_CYCLES;
    };

    let search = cgb_boot_palette_search(header);
    let licensee_m_cycles = match (header.old_licensee_code, &search) {
        (0x33, Some(_)) => NEW_LICENSEE_ACCEPTED_M_CYCLES,
        (0x33, None) if header.new_licensee_code[0] == b'0' => {
            NEW_LICENSEE_SECOND_CHARACTER_REJECTED_M_CYCLES
        }
        (0x33, None) => NEW_LICENSEE_FIRST_CHARACTER_REJECTED_M_CYCLES,
        (_, Some(_)) => OLD_LICENSEE_ACCEPTED_M_CYCLES,
        (_, None) => OLD_LICENSEE_REJECTED_M_CYCLES,
    };

    licensee_m_cycles + search.map_or(0, title_search_m_cycles)
}

fn title_search_m_cycles(search: CgbBootPaletteSearch) -> u16 {
    let mut m_cycles =
        TITLE_CHECKSUM_M_CYCLES + search.checksum_misses * TITLE_CHECKSUM_TABLE_MISS_M_CYCLES;
    if !search.checksum_found {
        return m_cycles + TITLE_CHECKSUM_NOT_FOUND_M_CYCLES;
    }

    m_cycles += TITLE_CHECKSUM_FOUND_M_CYCLES;
    if let Some(fourth_letter_misses) = search.fourth_letter_misses {
        m_cycles +=
            FOURTH_LETTER_SEARCH_M_CYCLES + fourth_letter_misses * FOURTH_LETTER_MISS_M_CYCLES;
        m_cycles += if search.entry_index.is_some() {
            FOURTH_LETTER_FOUND_M_CYCLES
        } else {
            FOURTH_LETTER_NOT_FOUND_M_CYCLES
        };
    }

    m_cycles
}

/// Extra duration of the palette expansion over the reference palette, whose shuffle flags take the shortest path.
fn palette_expansion_m_cycles(header: Option<&CartridgeHeader>) -> u16 {
    let flags = cgb_boot_palette_index_and_flags(header) >> 5;
    let mut step_m_cycles = 0;
    if flags & 0x01 == 0 {
        step_m_cycles += PALETTE_FIRST_FLAG_CLEAR_M_CYCLES;
    }
    if flags & 0x02 == 0 {
        step_m_cycles += PALETTE_SECOND_FLAG_CLEAR_M_CYCLES;
    }
    if flags & 0x04 != 0 {
        step_m_cycles += PALETTE_THIRD_FLAG_SET_M_CYCLES;
    }

    step_m_cycles * PALETTE_EXPANSION_STEPS
}

/// Offset of the post-VBlank work from the reference header. Native cartridges skip that work.
fn post_vblank_offset_t_cycles(header: Option<&CartridgeHeader>) -> i16 {
    if is_cgb_native_cartridge(header) {
        return 0;
    }

    let palette_id = u16::from(cgb_boot_palette_index_and_flags(header) & 0x1F);
    let logo_t_cycles = match header.and_then(CartridgeHeader::cgb_compatibility_title_checksum) {
        Some(LOGO_TILEMAP_FIRST_TITLE_CHECKSUM) => LOGO_TILEMAP_FIRST_TITLE_T_CYCLES,
        Some(LOGO_TILEMAP_SECOND_TITLE_CHECKSUM) => LOGO_TILEMAP_SECOND_TITLE_T_CYCLES,
        _ => 0,
    };

    (palette_id * PALETTE_WALK_STEP_T_CYCLES + logo_t_cycles) as i16
        - (REFERENCE_PALETTE_ID * PALETTE_WALK_STEP_T_CYCLES) as i16
}

/// Whether the boot ROM draws the logo tilemap for this cartridge before it hands off.
pub(super) fn cgb_boot_draws_logo_tilemap(header: Option<&CartridgeHeader>) -> bool {
    !is_cgb_native_cartridge(header)
        && matches!(
            header.and_then(CartridgeHeader::cgb_compatibility_title_checksum),
            Some(LOGO_TILEMAP_FIRST_TITLE_CHECKSUM | LOGO_TILEMAP_SECOND_TITLE_CHECKSUM)
        )
}
