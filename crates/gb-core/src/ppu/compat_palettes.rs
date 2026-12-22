use crate::cartridge::CartridgeHeader;
use crate::joypad::{JoypadButton, button_mask};

const CGB_COMPATIBILITY_DEFAULT_LOOKUP_INDEX: u8 = 0;
const TITLE_CHECKSUM_AMBIGUOUS_BASE_INDEX: usize = 65;
const TITLE_FOURTH_LETTER_ROW_BYTES: usize = 14;
const PALETTE_ENTRY_BYTES: usize = 8;

const TITLE_CHECKSUMS: [u8; 79] = [
    0x00, 0x88, 0x16, 0x36, 0xD1, 0xDB, 0xF2, 0x3C, 0x8C, 0x92, 0x3D, 0x5C, 0x58, 0xC9, 0x3E, 0x70,
    0x1D, 0x59, 0x69, 0x19, 0x35, 0xA8, 0x14, 0xAA, 0x75, 0x95, 0x99, 0x34, 0x6F, 0x15, 0xFF, 0x97,
    0x4B, 0x90, 0x17, 0x10, 0x39, 0xF7, 0xF6, 0xA2, 0x49, 0x4E, 0x43, 0x68, 0xE0, 0x8B, 0xF0, 0xCE,
    0x0C, 0x29, 0xE8, 0xB7, 0x86, 0x9A, 0x52, 0x01, 0x9D, 0x71, 0x9C, 0xBD, 0x5D, 0x6D, 0x67, 0x3F,
    0x6B, 0xB3, 0x46, 0x28, 0xA5, 0xC6, 0xD3, 0x27, 0x61, 0x18, 0x66, 0x6A, 0xBF, 0x0D, 0xF4,
];

const TITLE_FOURTH_LETTERS: [u8; 29] = [
    0x42, 0x45, 0x46, 0x41, 0x41, 0x52, 0x42, 0x45, 0x4B, 0x45, 0x4B, 0x20, 0x52, 0x2D, 0x55, 0x52,
    0x41, 0x52, 0x20, 0x49, 0x4E, 0x41, 0x49, 0x4C, 0x49, 0x43, 0x45, 0x20, 0x52,
];

const PALETTE_INDEXES_AND_FLAGS: [u8; 94] = [
    0x7C, 0x08, 0x12, 0xA3, 0xA2, 0x07, 0x87, 0x4B, 0x20, 0x12, 0x65, 0xA8, 0x16, 0xA9, 0x86, 0xB1,
    0x68, 0xA0, 0x87, 0x66, 0x12, 0xA1, 0x30, 0x3C, 0x12, 0x85, 0x12, 0x64, 0x1B, 0x07, 0x06, 0x6F,
    0x6E, 0x6E, 0xAE, 0xAF, 0x6F, 0xB2, 0xAF, 0xB2, 0xA8, 0xAB, 0x6F, 0xAF, 0x86, 0xAE, 0xA2, 0xA2,
    0x12, 0xAF, 0x13, 0x12, 0xA1, 0x6E, 0xAF, 0xAF, 0xAD, 0x06, 0x4C, 0x6E, 0xAF, 0xAF, 0x12, 0x7C,
    0xAC, 0xA8, 0x6A, 0x6E, 0x13, 0xA0, 0x2D, 0xA8, 0x2B, 0xAC, 0x64, 0xAC, 0x6D, 0x87, 0xBC, 0x60,
    0xB4, 0x13, 0x72, 0x7C, 0xB5, 0xAE, 0xAE, 0x7C, 0x7C, 0x65, 0xA2, 0x6C, 0x64, 0x85,
];

const BOOT_INPUT_PALETTE_INDEXES_AND_FLAGS: [u8; 12] = [
    0x12, 0xB0, 0x79, 0xB8, 0xAD, 0x16, 0x17, 0x07, 0xBA, 0x05, 0x7C, 0x13,
];

const PALETTE_INDEXES: [u8; 87] = [
    0x80, 0xB0, 0x40, 0x88, 0x20, 0x68, 0xDE, 0x00, 0x70, 0xDE, 0x20, 0x78, 0x20, 0x20, 0x38, 0x20,
    0xB0, 0x90, 0x20, 0xB0, 0xA0, 0xE0, 0xB0, 0xC0, 0x98, 0xB6, 0x48, 0x80, 0xE0, 0x50, 0x1E, 0x1E,
    0x58, 0x20, 0xB8, 0xE0, 0x88, 0xB0, 0x10, 0x20, 0x00, 0x10, 0x20, 0xE0, 0x18, 0xE0, 0x18, 0x00,
    0x18, 0xE0, 0x20, 0xA8, 0xE0, 0x20, 0x18, 0xE0, 0x00, 0x20, 0x18, 0xD8, 0xC8, 0x18, 0xE0, 0x00,
    0xE0, 0x40, 0x28, 0x28, 0x28, 0x18, 0xE0, 0x60, 0x20, 0x18, 0xE0, 0x00, 0x00, 0x08, 0xE0, 0x18,
    0x30, 0xD0, 0xD0, 0xD0, 0x20, 0xE0, 0xE8,
];

const PALETTE_BYTES: [u8; 240] = [
    0xFF, 0x7F, 0xBF, 0x32, 0xD0, 0x00, 0x00, 0x00, 0x9F, 0x63, 0x79, 0x42, 0xB0, 0x15, 0xCB, 0x04,
    0xFF, 0x7F, 0x31, 0x6E, 0x4A, 0x45, 0x00, 0x00, 0xFF, 0x7F, 0xEF, 0x1B, 0x00, 0x02, 0x00, 0x00,
    0xFF, 0x7F, 0x1F, 0x42, 0xF2, 0x1C, 0x00, 0x00, 0xFF, 0x7F, 0x94, 0x52, 0x4A, 0x29, 0x00, 0x00,
    0xFF, 0x7F, 0xFF, 0x03, 0x2F, 0x01, 0x00, 0x00, 0xFF, 0x7F, 0xEF, 0x03, 0xD6, 0x01, 0x00, 0x00,
    0xFF, 0x7F, 0xB5, 0x42, 0xC8, 0x3D, 0x00, 0x00, 0x74, 0x7E, 0xFF, 0x03, 0x80, 0x01, 0x00, 0x00,
    0xFF, 0x67, 0xAC, 0x77, 0x13, 0x1A, 0x6B, 0x2D, 0xD6, 0x7E, 0xFF, 0x4B, 0x75, 0x21, 0x00, 0x00,
    0xFF, 0x53, 0x5F, 0x4A, 0x52, 0x7E, 0x00, 0x00, 0xFF, 0x4F, 0xD2, 0x7E, 0x4C, 0x3A, 0xE0, 0x1C,
    0xED, 0x03, 0xFF, 0x7F, 0x5F, 0x25, 0x00, 0x00, 0x6A, 0x03, 0x1F, 0x02, 0xFF, 0x03, 0xFF, 0x7F,
    0xFF, 0x7F, 0xDF, 0x01, 0x12, 0x01, 0x00, 0x00, 0x1F, 0x23, 0x5F, 0x03, 0xF2, 0x00, 0x09, 0x00,
    0xFF, 0x7F, 0xEA, 0x03, 0x1F, 0x01, 0x00, 0x00, 0x9F, 0x29, 0x1A, 0x00, 0x0C, 0x00, 0x00, 0x00,
    0xFF, 0x7F, 0x7F, 0x02, 0x1F, 0x00, 0x00, 0x00, 0xFF, 0x7F, 0xE0, 0x03, 0x06, 0x02, 0x20, 0x01,
    0xFF, 0x7F, 0xEB, 0x7E, 0x1F, 0x00, 0x00, 0x7C, 0xFF, 0x7F, 0xFF, 0x3F, 0x00, 0x7E, 0x1F, 0x00,
    0xFF, 0x7F, 0xFF, 0x03, 0x1F, 0x00, 0x00, 0x00, 0xFF, 0x03, 0x1F, 0x00, 0x0C, 0x00, 0x00, 0x00,
    0xFF, 0x7F, 0x3F, 0x03, 0x93, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x42, 0x7F, 0x03, 0xFF, 0x7F,
    0xFF, 0x7F, 0x8C, 0x7E, 0x00, 0x7C, 0x00, 0x00, 0xFF, 0x7F, 0xEF, 0x1B, 0x80, 0x61, 0x00, 0x00,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CgbCompatibilityPaletteSeed {
    pub(crate) lookup_index: u8,
    pub(crate) boot_input_override_index: Option<u8>,
    pub(crate) palette_index_and_flags: u8,
    pub(crate) palette_triplet_index: u8,
    pub(crate) shuffle_flags: u8,
    pub(crate) obj_palette0: [u8; PALETTE_ENTRY_BYTES],
    pub(crate) obj_palette1: [u8; PALETTE_ENTRY_BYTES],
    pub(crate) bg_palette0: [u8; PALETTE_ENTRY_BYTES],
}

impl CgbCompatibilityPaletteSeed {
    #[cfg(test)]
    pub(crate) fn bg_rgb555(self, color_index: u8) -> u16 {
        rgb555_from_palette_bytes(&self.bg_palette0, color_index)
    }

    #[cfg(test)]
    pub(crate) fn obj_rgb555(self, palette_obp1: bool, color_index: u8) -> u16 {
        let palette = if palette_obp1 {
            &self.obj_palette1
        } else {
            &self.obj_palette0
        };
        rgb555_from_palette_bytes(palette, color_index)
    }
}

#[cfg(test)]
pub(crate) fn resolve_cgb_compatibility_palette_seed(
    header: Option<&CartridgeHeader>,
) -> CgbCompatibilityPaletteSeed {
    resolve_cgb_compatibility_palette_seed_with_input(
        header,
        CgbCompatibilityPaletteBootInput::none(),
    )
}

pub(crate) fn resolve_cgb_compatibility_palette_seed_with_input(
    header: Option<&CartridgeHeader>,
    boot_input: CgbCompatibilityPaletteBootInput,
) -> CgbCompatibilityPaletteSeed {
    let lookup_index = resolve_lookup_index(header);
    let boot_input_override_index = boot_input.override_index();
    let palette_index_and_flags = boot_input_override_index.map_or_else(
        || PALETTE_INDEXES_AND_FLAGS[usize::from(lookup_index)],
        |index| BOOT_INPUT_PALETTE_INDEXES_AND_FLAGS[index],
    );
    let palette_triplet_index = palette_index_and_flags & 0x1F;
    let shuffle_flags = palette_index_and_flags >> 5;
    let base = usize::from(palette_triplet_index) * 3;
    let first = PALETTE_INDEXES[base];
    let second = PALETTE_INDEXES[base + 1];
    let third = PALETTE_INDEXES[base + 2];
    let obj0_offset = if shuffle_flags & 0x01 != 0 {
        first
    } else {
        third
    };
    let obj1_offset = if shuffle_flags & 0x04 != 0 {
        second
    } else if shuffle_flags & 0x02 != 0 {
        first
    } else {
        third
    };
    let bg_offset = third;

    CgbCompatibilityPaletteSeed {
        lookup_index,
        boot_input_override_index: boot_input_override_index.map(|index| index as u8),
        palette_index_and_flags,
        palette_triplet_index,
        shuffle_flags,
        obj_palette0: palette_bytes(obj0_offset),
        obj_palette1: palette_bytes(obj1_offset),
        bg_palette0: palette_bytes(bg_offset),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CgbCompatibilityPaletteBootInput {
    pressed_mask: u8,
}

impl CgbCompatibilityPaletteBootInput {
    #[cfg(test)]
    pub(crate) const fn none() -> Self {
        Self { pressed_mask: 0 }
    }

    pub(crate) const fn from_pressed_mask(pressed_mask: u8) -> Self {
        Self { pressed_mask }
    }

    fn override_index(self) -> Option<usize> {
        match self.pressed_mask {
            mask if mask == button_mask(JoypadButton::Up) => Some(0),
            mask if mask == (button_mask(JoypadButton::Up) | button_mask(JoypadButton::A)) => {
                Some(1)
            }
            mask if mask == (button_mask(JoypadButton::Up) | button_mask(JoypadButton::B)) => {
                Some(2)
            }
            mask if mask == button_mask(JoypadButton::Left) => Some(3),
            mask if mask == (button_mask(JoypadButton::Left) | button_mask(JoypadButton::A)) => {
                Some(4)
            }
            mask if mask == (button_mask(JoypadButton::Left) | button_mask(JoypadButton::B)) => {
                Some(5)
            }
            mask if mask == button_mask(JoypadButton::Down) => Some(6),
            mask if mask == (button_mask(JoypadButton::Down) | button_mask(JoypadButton::A)) => {
                Some(7)
            }
            mask if mask == (button_mask(JoypadButton::Down) | button_mask(JoypadButton::B)) => {
                Some(8)
            }
            mask if mask == button_mask(JoypadButton::Right) => Some(9),
            mask if mask == (button_mask(JoypadButton::Right) | button_mask(JoypadButton::A)) => {
                Some(10)
            }
            mask if mask == (button_mask(JoypadButton::Right) | button_mask(JoypadButton::B)) => {
                Some(11)
            }
            _ => None,
        }
    }
}

/// Palette id in bits `0..=4` and shuffle flags in bits `5..=7`, as the boot ROM selects them without held buttons.
pub(crate) fn cgb_boot_palette_index_and_flags(header: Option<&CartridgeHeader>) -> u8 {
    PALETTE_INDEXES_AND_FLAGS[usize::from(resolve_lookup_index(header))]
}

/// Steps of the boot ROM's title search, whose duration reaches the cartridge through `DIV`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CgbBootPaletteSearch {
    pub(crate) checksum_misses: u16,
    pub(crate) checksum_found: bool,
    /// Rejected fourth-letter candidates, only for checksums that several titles share.
    pub(crate) fourth_letter_misses: Option<u16>,
    pub(crate) entry_index: Option<u8>,
}

/// Replays the title search. Returns `None` when the licensee check skips it.
pub(crate) fn cgb_boot_palette_search(header: &CartridgeHeader) -> Option<CgbBootPaletteSearch> {
    let checksum = header.cgb_compatibility_title_checksum()?;
    let Some(index) = TITLE_CHECKSUMS
        .iter()
        .position(|candidate| *candidate == checksum)
    else {
        return Some(CgbBootPaletteSearch {
            checksum_misses: TITLE_CHECKSUMS.len() as u16,
            checksum_found: false,
            fourth_letter_misses: None,
            entry_index: None,
        });
    };

    let mut search = CgbBootPaletteSearch {
        checksum_misses: index as u16,
        checksum_found: true,
        fourth_letter_misses: None,
        entry_index: Some(index as u8),
    };
    if let Some(column) = index.checked_sub(TITLE_CHECKSUM_AMBIGUOUS_BASE_INDEX) {
        let mut candidates = (column..TITLE_FOURTH_LETTERS.len())
            .step_by(TITLE_FOURTH_LETTER_ROW_BYTES)
            .enumerate();
        let candidate_count = candidates.len();
        let found =
            candidates.find(|&(_, offset)| TITLE_FOURTH_LETTERS[offset] == header.title_bytes[3]);
        search.fourth_letter_misses = Some(found.map_or(candidate_count, |(row, _)| row) as u16);
        search.entry_index =
            found.map(|(_, offset)| (TITLE_CHECKSUM_AMBIGUOUS_BASE_INDEX + offset) as u8);
    }

    Some(search)
}

fn resolve_lookup_index(header: Option<&CartridgeHeader>) -> u8 {
    header
        .and_then(cgb_boot_palette_search)
        .and_then(|search| search.entry_index)
        .unwrap_or(CGB_COMPATIBILITY_DEFAULT_LOOKUP_INDEX)
}

fn palette_bytes(offset: u8) -> [u8; PALETTE_ENTRY_BYTES] {
    let offset = usize::from(offset);
    let mut bytes = [0; PALETTE_ENTRY_BYTES];
    bytes.copy_from_slice(&PALETTE_BYTES[offset..offset + PALETTE_ENTRY_BYTES]);
    bytes
}

#[cfg(test)]
fn rgb555_from_palette_bytes(palette: &[u8; PALETTE_ENTRY_BYTES], color_index: u8) -> u16 {
    let address = usize::from((color_index & 0x03) * 2);
    u16::from_le_bytes([palette[address], palette[address + 1]]) & 0x7FFF
}
