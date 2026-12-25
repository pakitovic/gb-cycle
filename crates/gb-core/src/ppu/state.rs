use super::*;
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum PpuPaletteRegister {
    Bgp,
    Obp0,
    Obp1,
}

impl PpuPaletteRegister {
    pub(super) const fn for_obj_palette(palette_obp1: bool) -> Self {
        if palette_obp1 { Self::Obp1 } else { Self::Obp0 }
    }

    pub(super) const fn affects_obj_palette(self, palette_obp1: bool) -> bool {
        matches!(
            (self, palette_obp1),
            (Self::Obp0, false) | (Self::Obp1, true)
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum PpuRegister {
    Lcdc,
    Stat,
    Scy,
    Scx,
    Ly,
    Lyc,
    Bgp,
    Obp0,
    Obp1,
    Wy,
    Wx,
    Bcps,
    Bcpd,
    Ocps,
    Ocpd,
    Opri,
}

impl PpuRegister {
    pub(super) const fn from_address(address: u16) -> Option<Self> {
        match address {
            0xFF40 => Some(Self::Lcdc),
            0xFF41 => Some(Self::Stat),
            0xFF42 => Some(Self::Scy),
            0xFF43 => Some(Self::Scx),
            0xFF44 => Some(Self::Ly),
            0xFF45 => Some(Self::Lyc),
            0xFF47 => Some(Self::Bgp),
            0xFF48 => Some(Self::Obp0),
            0xFF49 => Some(Self::Obp1),
            0xFF4A => Some(Self::Wy),
            0xFF4B => Some(Self::Wx),
            0xFF68 => Some(Self::Bcps),
            0xFF69 => Some(Self::Bcpd),
            0xFF6A => Some(Self::Ocps),
            0xFF6B => Some(Self::Ocpd),
            0xFF6C => Some(Self::Opri),
            _ => None,
        }
    }

    pub(super) const fn palette_register(self) -> Option<PpuPaletteRegister> {
        match self {
            Self::Bgp => Some(PpuPaletteRegister::Bgp),
            Self::Obp0 => Some(PpuPaletteRegister::Obp0),
            Self::Obp1 => Some(PpuPaletteRegister::Obp1),
            Self::Lcdc
            | Self::Stat
            | Self::Scy
            | Self::Scx
            | Self::Ly
            | Self::Lyc
            | Self::Wy
            | Self::Wx
            | Self::Bcps
            | Self::Bcpd
            | Self::Ocps
            | Self::Ocpd
            | Self::Opri => None,
        }
    }

    pub(super) const fn cgb_palette_register(self) -> Option<CgbPaletteRegister> {
        match self {
            Self::Bcps => Some(CgbPaletteRegister::BgIndex),
            Self::Bcpd => Some(CgbPaletteRegister::BgData),
            Self::Ocps => Some(CgbPaletteRegister::ObjIndex),
            Self::Ocpd => Some(CgbPaletteRegister::ObjData),
            Self::Lcdc
            | Self::Stat
            | Self::Scy
            | Self::Scx
            | Self::Ly
            | Self::Lyc
            | Self::Bgp
            | Self::Obp0
            | Self::Obp1
            | Self::Wy
            | Self::Wx
            | Self::Opri => None,
        }
    }
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub(super) enum CgbObjPriorityMode {
    #[default]
    CgbOamOrder,
    DmgXCoordinate,
}

impl CgbObjPriorityMode {
    pub(super) const fn for_model_and_mode(
        console_model: ConsoleModel,
        operating_mode: OperatingMode,
    ) -> Self {
        if console_model.is_cgb_family() && matches!(operating_mode, OperatingMode::Cgb) {
            Self::CgbOamOrder
        } else {
            Self::DmgXCoordinate
        }
    }

    pub(super) const fn opri_bit(self) -> u8 {
        match self {
            Self::CgbOamOrder => 0,
            Self::DmgXCoordinate => 1,
        }
    }
}

const CGB_PALETTE_RAM_BYTES: usize = 64;
const CGB_PALETTE_INDEX_ADDRESS_MASK: u8 = 0x3F;
const CGB_PALETTE_INDEX_FORCED_READ_BITS: u8 = 0x40;
const CGB_PALETTE_INDEX_AUTO_INCREMENT_BIT: u8 = 0x80;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum CgbPaletteKind {
    Background,
    Object,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum CgbPaletteRegister {
    BgIndex,
    BgData,
    ObjIndex,
    ObjData,
}

const CGB_NATIVE_BOOT_WHITE_PALETTE_BYTES: [u8; 8] =
    [0xFF, 0x7F, 0xFF, 0x7F, 0xFF, 0x7F, 0xFF, 0x7F];

impl CgbPaletteRegister {
    pub(super) const fn kind(self) -> CgbPaletteKind {
        match self {
            Self::BgIndex | Self::BgData => CgbPaletteKind::Background,
            Self::ObjIndex | Self::ObjData => CgbPaletteKind::Object,
        }
    }

    pub(super) const fn is_data(self) -> bool {
        matches!(self, Self::BgData | Self::ObjData)
    }

    pub(super) const fn is_index(self) -> bool {
        matches!(self, Self::BgIndex | Self::ObjIndex)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct CgbPalettePort {
    index: u8,
    #[serde(with = "serde_big_array::BigArray")]
    data: [u8; CGB_PALETTE_RAM_BYTES],
}

impl CgbPalettePort {
    pub(super) const fn new() -> Self {
        Self {
            index: 0,
            data: [0; CGB_PALETTE_RAM_BYTES],
        }
    }

    pub(super) const fn read_index(&self) -> u8 {
        self.index | CGB_PALETTE_INDEX_FORCED_READ_BITS
    }

    pub(super) fn write_index(&mut self, value: u8) {
        self.index =
            value & (CGB_PALETTE_INDEX_AUTO_INCREMENT_BIT | CGB_PALETTE_INDEX_ADDRESS_MASK);
    }

    pub(super) fn read_data(&self, blocked: bool) -> u8 {
        if blocked {
            return 0xFF;
        }

        self.data[self.address()]
    }

    pub(super) fn write_data(&mut self, value: u8, blocked: bool) {
        if !blocked {
            let address = self.address();
            self.data[address] = value;
        }

        if self.index & CGB_PALETTE_INDEX_AUTO_INCREMENT_BIT != 0 {
            let next_address = self.index.wrapping_add(1) & CGB_PALETTE_INDEX_ADDRESS_MASK;
            self.index = CGB_PALETTE_INDEX_AUTO_INCREMENT_BIT | next_address;
        }
    }

    fn address(&self) -> usize {
        usize::from(self.index & CGB_PALETTE_INDEX_ADDRESS_MASK)
    }

    pub(super) fn rgb555(&self, palette_index: u8, color_index: u8) -> u16 {
        let address = usize::from((palette_index & 0x07) * 8 + (color_index & 0x03) * 2);
        u16::from_le_bytes([self.data[address], self.data[address + 1]]) & 0x7FFF
    }

    pub(super) fn write_palette_bytes(&mut self, palette_index: u8, bytes: [u8; 8]) {
        let address = usize::from((palette_index & 0x07) * 8);
        self.data[address..address + 8].copy_from_slice(&bytes);
    }
}

impl Default for CgbPalettePort {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct CgbPaletteState {
    background: CgbPalettePort,
    object: CgbPalettePort,
}

impl CgbPaletteState {
    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }

    pub(super) const fn port(&self, kind: CgbPaletteKind) -> &CgbPalettePort {
        match kind {
            CgbPaletteKind::Background => &self.background,
            CgbPaletteKind::Object => &self.object,
        }
    }

    pub(super) fn port_mut(&mut self, kind: CgbPaletteKind) -> &mut CgbPalettePort {
        match kind {
            CgbPaletteKind::Background => &mut self.background,
            CgbPaletteKind::Object => &mut self.object,
        }
    }

    pub(super) fn apply_cgb_compatibility_palette_seed(
        &mut self,
        seed: CgbCompatibilityPaletteSeed,
    ) {
        self.background.write_palette_bytes(0, seed.bg_palette0);
        self.object.write_palette_bytes(0, seed.obj_palette0);
        self.object.write_palette_bytes(1, seed.obj_palette1);
        self.background.write_index(0xC8);
        self.object.write_index(0xD0);
    }

    pub(super) fn apply_cgb_native_boot_palette_seed(&mut self) {
        for palette_index in 0..8 {
            self.background
                .write_palette_bytes(palette_index, CGB_NATIVE_BOOT_WHITE_PALETTE_BYTES);
        }
        self.background.write_index(0x80);
        self.object.write_index(0x81);
    }
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub(super) struct CgbBgTileAttributes {
    raw: u8,
}

impl CgbBgTileAttributes {
    pub(super) const fn new(raw: u8) -> Self {
        Self { raw }
    }

    #[allow(dead_code)]
    pub(super) const fn raw(self) -> u8 {
        self.raw
    }

    #[allow(dead_code)]
    pub(super) const fn palette_index(self) -> u8 {
        self.raw & CGB_BG_ATTR_PALETTE_MASK
    }

    pub(super) const fn tile_vram_bank(self) -> u8 {
        if self.raw & CGB_BG_ATTR_VRAM_BANK_BIT != 0 {
            1
        } else {
            0
        }
    }

    #[allow(dead_code)]
    pub(super) const fn ignored_bit4(self) -> bool {
        self.raw & CGB_BG_ATTR_IGNORED_BIT != 0
    }

    pub(super) const fn horizontal_flip(self) -> bool {
        self.raw & CGB_BG_ATTR_X_FLIP_BIT != 0
    }

    pub(super) const fn vertical_flip(self) -> bool {
        self.raw & CGB_BG_ATTR_Y_FLIP_BIT != 0
    }

    #[allow(dead_code)]
    pub(super) const fn bg_priority(self) -> bool {
        self.raw & CGB_BG_ATTR_PRIORITY_BIT != 0
    }
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub(super) struct CgbObjAttributes {
    raw: u8,
}

impl CgbObjAttributes {
    pub(super) const fn new(raw: u8) -> Self {
        Self { raw }
    }

    #[allow(dead_code)]
    pub(super) const fn raw(self) -> u8 {
        self.raw
    }

    #[allow(dead_code)]
    pub(super) const fn palette_index(self) -> u8 {
        self.raw & CGB_OBJ_ATTR_PALETTE_MASK
    }

    pub(super) const fn tile_vram_bank(self) -> u8 {
        if self.raw & CGB_OBJ_ATTR_VRAM_BANK_BIT != 0 {
            1
        } else {
            0
        }
    }

    #[allow(dead_code)]
    pub(super) const fn dmg_palette_obp1(self) -> bool {
        self.raw & CGB_OBJ_ATTR_DMG_PALETTE_BIT != 0
    }

    #[allow(dead_code)]
    pub(super) const fn horizontal_flip(self) -> bool {
        self.raw & CGB_OBJ_ATTR_X_FLIP_BIT != 0
    }

    #[allow(dead_code)]
    pub(super) const fn vertical_flip(self) -> bool {
        self.raw & CGB_OBJ_ATTR_Y_FLIP_BIT != 0
    }

    #[allow(dead_code)]
    pub(super) const fn bg_over_obj(self) -> bool {
        self.raw & CGB_OBJ_ATTR_BG_OVER_OBJ_BIT != 0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum Mode3TransferDotKind {
    NotServed,
    ServedPreVisibleTransfer,
    ServedHiddenTransfer,
    ServedVisiblePixel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct Mode3TransferDot {
    pub(super) kind: Mode3TransferDotKind,
    pub(super) consumed_scx_discard: bool,
}

impl Mode3TransferDot {
    pub(super) const fn not_served() -> Self {
        Self {
            kind: Mode3TransferDotKind::NotServed,
            consumed_scx_discard: false,
        }
    }

    pub(super) const fn served(kind: Mode3TransferDotKind, consumed_scx_discard: bool) -> Self {
        Self {
            kind,
            consumed_scx_discard,
        }
    }

    pub(super) fn is_served(self) -> bool {
        !matches!(self.kind, Mode3TransferDotKind::NotServed)
    }

    pub(super) fn can_start_window_after_x0_service(self) -> bool {
        matches!(
            self.kind,
            Mode3TransferDotKind::ServedHiddenTransfer | Mode3TransferDotKind::ServedVisiblePixel
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub(super) enum Mode3TransferPhase {
    #[default]
    Priming,
    Output,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum Mode3TransferLane {
    PreVisible,
    Hidden,
    Visible,
}

impl Mode3TransferLane {
    pub(super) const fn dot_kind(self) -> Mode3TransferDotKind {
        match self {
            Self::PreVisible => Mode3TransferDotKind::ServedPreVisibleTransfer,
            Self::Hidden => Mode3TransferDotKind::ServedHiddenTransfer,
            Self::Visible => Mode3TransferDotKind::ServedVisiblePixel,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct Mode3TransferContext {
    pub(super) lane: Mode3TransferLane,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct Mode3TransferServicePlan {
    pub(super) result_kind: Mode3TransferDotKind,
    pub(super) execution: Mode3TransferServiceExecution,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct Mode3CurrentTransfer {
    pub(super) context: Mode3TransferContext,
    pub(super) readiness: Mode3TransferReadiness,
}

impl Mode3CurrentTransfer {
    pub(super) const fn service_plan(self) -> Mode3TransferServicePlan {
        match self.readiness {
            Mode3TransferReadiness::WaitingForFifo(plan) | Mode3TransferReadiness::Ready(plan) => {
                plan
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum Mode3TransferReadiness {
    WaitingForFifo(Mode3TransferServicePlan),
    Ready(Mode3TransferServicePlan),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum Mode3TransferServiceExecution {
    ConsumeScxDiscard,
    AdvancePreVisibleWithBgPop,
    AdvanceHiddenWithBgAndObjPop,
    EmitVisiblePixel,
}

pub(super) const fn register_affects_pixel(
    register: PpuPaletteRegister,
    pixel: MixedPixel,
) -> bool {
    matches!(
        (register, pixel.source),
        (PpuPaletteRegister::Bgp, MixedPixelSource::Background)
            | (
                PpuPaletteRegister::Obp0,
                MixedPixelSource::Object {
                    palette_obp1: false,
                },
            )
            | (
                PpuPaletteRegister::Obp1,
                MixedPixelSource::Object { palette_obp1: true },
            )
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) enum OamCorruptionEventKind {
    Read,
    Write,
    ReadWithIncDec,
    WriteWithIncDec,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct OamCorruptionController;

impl OamCorruptionController {
    pub(super) fn apply(
        self,
        console_model: ConsoleModel,
        current_row: u8,
        event: OamCorruptionEventKind,
        oam_bytes: &mut [u8],
    ) -> bool {
        if !console_model.is_dmg_family()
            || current_row >= OAM_CORRUPTION_ROW_COUNT
            || oam_bytes.len() < OAM_CORRUPTION_ROW_COUNT as usize * OAM_CORRUPTION_ROW_BYTES
        {
            return false;
        }

        match event {
            OamCorruptionEventKind::Read | OamCorruptionEventKind::ReadWithIncDec => {
                self.apply_read_corruption(current_row, oam_bytes)
            }
            OamCorruptionEventKind::Write | OamCorruptionEventKind::WriteWithIncDec => {
                self.apply_write_corruption(current_row, oam_bytes)
            }
        }

        true
    }

    pub(super) fn apply_write_corruption(self, current_row: u8, oam_bytes: &mut [u8]) {
        if current_row == 0 {
            return;
        }

        let current_first = read_oam_word(oam_bytes, current_row, 0);
        let previous_first = read_oam_word(oam_bytes, current_row - 1, 0);
        let previous_third = read_oam_word(oam_bytes, current_row - 1, 2);
        let corrupted_first =
            ((current_first ^ previous_third) & (previous_first ^ previous_third)) ^ previous_third;
        write_oam_word(oam_bytes, current_row, 0, corrupted_first);
        copy_previous_row_tail(oam_bytes, current_row);
    }

    /// Row `0` takes the last three words of the row that the CPU wrote, and its first word mixes with that row's first word and the written word.
    pub(super) fn apply_row0_accepted_write_corruption(self, address: u16, oam_bytes: &mut [u8]) {
        let Some((written_row, written_word)) = oam_row_and_word(address, oam_bytes) else {
            return;
        };

        let row0_first = read_oam_word(oam_bytes, 0, 0);
        let written_row_first = read_oam_word(oam_bytes, written_row, 0);
        let written = read_oam_word(oam_bytes, written_row, written_word);
        let corrupted_first = ((row0_first ^ written) & (written_row_first ^ written)) ^ written;

        let mut row = read_oam_row(oam_bytes, written_row);
        row[..2].copy_from_slice(&read_oam_row(oam_bytes, 0)[..2]);
        write_oam_row(oam_bytes, 0, row);
        write_oam_word(oam_bytes, 0, 0, corrupted_first);
    }

    /// While the scan drives row `0`, a read mixes it with the row that the CPU addresses, and both rows end up equal.
    pub(super) fn apply_row0_read_corruption(self, address: u16, oam_bytes: &mut [u8]) {
        let Some((addressed_row, addressed_word)) = oam_row_and_word(address, oam_bytes) else {
            return;
        };

        let row0_first = read_oam_word(oam_bytes, 0, 0);
        let first = read_oam_word(oam_bytes, addressed_row, 0);
        let addressed = read_oam_word(oam_bytes, addressed_row, addressed_word);
        write_oam_word(
            oam_bytes,
            addressed_row,
            0,
            first | (row0_first & addressed),
        );

        let row = read_oam_row(oam_bytes, addressed_row);
        write_oam_row(oam_bytes, 0, row);
    }

    /// Once the scan ends, a read mixes the last row, whose third word the PPU read last, with the row that the CPU addresses, and both rows end up equal.
    pub(super) fn apply_scan_end_read_corruption(self, address: u16, oam_bytes: &mut [u8]) {
        let Some((addressed_row, addressed_word)) = oam_row_and_word(address, oam_bytes) else {
            return;
        };

        let last_scanned = read_oam_word(oam_bytes, OAM_LAST_ROW, OAM_LAST_SCANNED_WORD);
        let last_row_word = read_oam_word(oam_bytes, OAM_LAST_ROW, addressed_word);
        let corrupted = if addressed_word == OAM_CORRUPTION_ROW_WORDS - 1 {
            last_row_word | (last_scanned & read_oam_word(oam_bytes, addressed_row, 0))
        } else {
            bitwise_majority(
                read_oam_word(oam_bytes, addressed_row, addressed_word),
                last_row_word,
                last_scanned,
            )
        };
        write_oam_word(oam_bytes, OAM_LAST_ROW, addressed_word, corrupted);

        let row = read_oam_row(oam_bytes, OAM_LAST_ROW);
        write_oam_row(oam_bytes, addressed_row, row);
    }

    /// Once the scan ends, OAM accepts writes again, but the row that the CPU writes also takes the last row.
    ///
    /// The written byte is already in OAM and keeps its value. The other byte of its word mixes the old byte with the last row.
    pub(super) fn apply_scan_end_write_corruption(self, address: u16, oam_bytes: &mut [u8]) {
        let Some((written_row, written_word)) = oam_row_and_word(address, oam_bytes) else {
            return;
        };

        let written_byte = oam_bytes[usize::from(address & 0x00FF)];
        let last_scanned = read_oam_word(oam_bytes, OAM_LAST_ROW, OAM_LAST_SCANNED_WORD);
        let last_row_word = read_oam_word(oam_bytes, OAM_LAST_ROW, written_word);
        let corrupted = bitwise_majority(
            read_oam_word(oam_bytes, written_row, written_word),
            last_row_word,
            last_scanned,
        );
        let third = read_oam_word(oam_bytes, written_row, OAM_LAST_SCANNED_WORD);

        let row = read_oam_row(oam_bytes, OAM_LAST_ROW);
        write_oam_row(oam_bytes, written_row, row);
        write_oam_word(oam_bytes, written_row, written_word, corrupted);
        if written_word == OAM_CORRUPTION_ROW_WORDS - 1 {
            write_oam_word(
                oam_bytes,
                written_row,
                OAM_LAST_SCANNED_WORD,
                last_scanned & (third | last_row_word),
            );
        }
        oam_bytes[usize::from(address & 0x00FF)] = written_byte;
    }

    /// A read drives several OAM rows at once, and which rows depends on the scanned row's position in its group of four.
    ///
    /// Every pattern first settles the previous row's first word and then copies the whole previous row over the other rows involved.
    pub(super) fn apply_read_corruption(self, current_row: u8, oam_bytes: &mut [u8]) {
        if current_row == 0 {
            return;
        }

        let previous_row = current_row - 1;
        let pattern = OamReadCorruptionPattern::for_row(current_row);
        let previous_first = pattern.previous_row_first_word(current_row, oam_bytes);
        write_oam_word(oam_bytes, previous_row, 0, previous_first);

        let row = read_oam_row(oam_bytes, previous_row);
        write_oam_row(oam_bytes, current_row, row);
        match pattern {
            OamReadCorruptionPattern::Adjacent => {}
            OamReadCorruptionPattern::ThreeRows => write_oam_row(oam_bytes, current_row - 2, row),
            OamReadCorruptionPattern::Row4
            | OamReadCorruptionPattern::Row8
            | OamReadCorruptionPattern::Row12
            | OamReadCorruptionPattern::Row16 => {
                write_oam_row(oam_bytes, current_row - 2, row);
                write_oam_row(oam_bytes, current_row - 4, row);
            }
        }
        if pattern == OamReadCorruptionPattern::Row16 {
            write_oam_row(oam_bytes, 0, row);
        }
    }
}

const OAM_LAST_ROW: u8 = OAM_CORRUPTION_ROW_COUNT - 1;
/// The last OAM entry starts at the third word of its row, and the scan only reads the `Y/X` word of each entry.
const OAM_LAST_SCANNED_WORD: usize = 2;

/// Row and word of an OAM address, or `None` for `FEA0-FEFF`, which has no storage.
fn oam_row_and_word(address: u16, oam_bytes: &[u8]) -> Option<(u8, usize)> {
    let offset = usize::from(address & 0x00FF);
    (offset < oam_bytes.len()).then_some((
        (offset / OAM_CORRUPTION_ROW_BYTES) as u8,
        (offset % OAM_CORRUPTION_ROW_BYTES) / 2,
    ))
}

const fn bitwise_majority(a: u16, b: u16, c: u16) -> u16 {
    (a & b) | (a & c) | (b & c)
}

/// Which OAM rows a read mixes while the scan drives a given row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OamReadCorruptionPattern {
    /// Odd rows: the current row and the previous one.
    Adjacent,
    /// Rows `2`, `6`, `10`, `14`, and `18`: also the row two before.
    ThreeRows,
    /// Rows `4`, `8`, `12`, and `16` also reach the row four before, and each has its own formula.
    Row4,
    Row8,
    Row12,
    Row16,
}

impl OamReadCorruptionPattern {
    const fn for_row(current_row: u8) -> Self {
        match current_row {
            4 => Self::Row4,
            8 => Self::Row8,
            12 => Self::Row12,
            16 => Self::Row16,
            row if row % 4 == 2 => Self::ThreeRows,
            _ => Self::Adjacent,
        }
    }

    fn previous_row_first_word(self, current_row: u8, oam_bytes: &[u8]) -> u16 {
        let word =
            |rows_back: u8, index: usize| read_oam_word(oam_bytes, current_row - rows_back, index);
        let current = word(0, 0);
        let previous = word(1, 0);
        let previous_third = word(1, 2);

        match self {
            Self::Adjacent => previous | (current & previous_third),
            Self::ThreeRows => {
                let two_back = word(2, 0);
                (previous & (two_back | current | previous_third))
                    | (two_back & current & previous_third)
            }
            Self::Row4 => {
                let (two_back, four_back) = (word(2, 0), word(4, 0));
                (previous & (current | previous_third | two_back | four_back))
                    | (current & previous_third & two_back & four_back)
            }
            Self::Row8 => {
                let previous_second = word(1, 1);
                let (two_back, two_back_second) = (word(2, 0), word(2, 1));
                let four_back = word(4, 0);
                (previous
                    & (four_back
                        | two_back
                        | (!previous_second & two_back_second)
                        | previous_third
                        | current))
                    | (previous_third & two_back & four_back)
            }
            Self::Row12 => {
                let (two_back, four_back) = (word(2, 0), word(4, 0));
                (previous & (current | previous_third | two_back | four_back))
                    | (previous_third & two_back & four_back)
            }
            Self::Row16 => {
                let (two_back, four_back) = (word(2, 0), word(4, 0));
                previous | (current & previous_third & two_back & four_back)
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct BgFifo {
    entries: VecDeque<BgFifoPixel>,
}

impl BgFifo {
    pub(super) fn clear(&mut self) {
        self.entries.clear();
    }

    pub(super) fn dynamic_payload_bytes(&self) -> usize {
        self.entries
            .len()
            .saturating_mul(std::mem::size_of::<BgFifoPixel>())
    }

    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }

    pub(super) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = &u8> {
        self.entries.iter().map(|pixel| &pixel.color)
    }

    pub(super) fn cached_slots(&self) -> impl Iterator<Item = Option<BgFifoPixelCached>> + '_ {
        self.entries.iter().map(|pixel| pixel.cached)
    }

    pub(super) fn first_cached(&self) -> Option<BgFifoPixelCached> {
        self.entries.iter().find_map(|pixel| pixel.cached)
    }

    pub(super) fn push_back(&mut self, color: u8) {
        self.push_back_pixel(BgFifoPixel::new(color, None));
    }

    pub(super) fn push_front(&mut self, color: u8) {
        self.push_front_pixel(BgFifoPixel::new(color, None));
    }

    #[cfg(test)]
    pub(super) fn push_back_cached_slot(&mut self, cached: Option<BgFifoPixelCached>) {
        if let Some(back) = self.entries.back_mut()
            && back.cached.is_none()
        {
            back.cached = cached;
            return;
        }

        self.push_back_pixel(BgFifoPixel::new(0, cached));
    }

    pub(super) fn push_back_pixel(&mut self, pixel: BgFifoPixel) {
        self.entries.push_back(pixel);
    }

    pub(super) fn push_front_pixel(&mut self, pixel: BgFifoPixel) {
        self.entries.push_front(pixel);
    }

    #[cfg(test)]
    pub(super) fn pop_front(&mut self) -> Option<u8> {
        self.pop_front_pixel().map(|pixel| pixel.color)
    }

    pub(super) fn pop_front_pixel(&mut self) -> Option<BgFifoPixel> {
        self.entries.pop_front()
    }
}

impl Extend<u8> for BgFifo {
    fn extend<T: IntoIterator<Item = u8>>(&mut self, iter: T) {
        self.entries
            .extend(iter.into_iter().map(|color| BgFifoPixel::new(color, None)));
    }
}

impl FromIterator<u8> for BgFifo {
    fn from_iter<T: IntoIterator<Item = u8>>(iter: T) -> Self {
        let mut fifo = Self::default();
        fifo.extend(iter);
        fifo
    }
}

impl std::ops::Index<usize> for BgFifo {
    type Output = u8;

    fn index(&self, index: usize) -> &Self::Output {
        &self.entries[index].color
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct WindowMatch {
    pub(super) window_enabled: bool,
}

/// What the background fetcher and FIFO held when a CGB-family window start replaced them.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct CgbWindowActivationBackground {
    #[serde(default)]
    pub(super) window_start_dot: u16,
    pub(super) fetcher: BgFetcherState,
    pub(super) push: BgPushState,
    pub(super) fill: BgFifoFillState,
    pub(super) fifo: BgFifo,
}

/// A CGB-family window that `LCDC.5` cancelled before its first tile was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct CgbCancelledWindow {
    /// Dots that the window fetcher had run, fewer than one tile fetch.
    pub(super) fetched_dots: u16,
    /// Position of the first pixel after the cancellation, seven before `WX`.
    pub(super) transfer_x: u8,
    pub(super) queued_background_pixels: u8,
    /// Position on the first dot that sees `LCDC.5` set again.
    pub(super) reenable_transfer_x: Option<u8>,
}

impl CgbCancelledWindow {
    /// Whether `LCDC.5` came back right after the pixel at `WX`.
    pub(super) fn reenabled_on_match(self) -> bool {
        self.reenable_transfer_x == Some(self.transfer_x + BG_TILE_WIDTH)
    }
}

/// Finds the pixel that starts the line.
///
/// On every dot before the first pixel the hardware compares the live `SCX & 7` with a column counter, and the line starts on the first match. A write in the meantime can move the match, and if it moves it behind the counter, the counter wraps and the line starts eight dots later. Gambatte `scx_during_m3/scx_*` and `scx_m3_extend*` measure it.
///
/// The modeled pipeline runs [`FINE_SCROLL_COMPARE_DELAY_DOTS`] ahead of the comparator, on the match that it predicts from the current `SCX`, and is realigned when a write changes the prediction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct FineScrollState {
    pub(super) matched: bool,
    /// Columns that did not match, wraps included.
    compared_dots: u16,
    /// Columns that will not match if `SCX` stays as it is.
    pub(super) expected_dots: u16,
    /// Dots that the pipeline has waited for a wrap. The pixels that hardware drops there do not belong to the picture.
    wrap_dots_done: u16,
    /// Whether the pipeline advanced on each of the last dots, newest in bit `0`. An object stalls the comparator too.
    recent_pipeline_dots: u8,
    /// Pixel of the first tile that the pipeline dropped before the match, in case it has to go back. The junk pixels cover all the dots that it runs ahead except the last one.
    dropped_tile_pixel: Option<BgFifoPixel>,
}

impl FineScrollState {
    fn compare(&mut self, scx: u8) -> bool {
        self.recent_pipeline_dots <<= 1;
        let column = (self.compared_dots % 8) as u8;
        let distance = scx.wrapping_sub(column) & 0x07;
        self.expected_dots = self.compared_dots + u16::from(distance);
        if self.recent_pipeline_dots & (1 << FINE_SCROLL_COMPARE_DELAY_DOTS) == 0 {
            return false;
        }
        if distance == 0 {
            self.matched = true;
            return false;
        }
        self.compared_dots += 1;
        self.compared_dots.is_multiple_of(8)
    }

    pub(super) fn record_pipeline_dot(&mut self) {
        self.recent_pipeline_dots |= 1;
    }

    fn wrap_dots(&self) -> u16 {
        self.expected_dots & !0x07
    }

    /// Consumes one of the dots that a wrap adds before the pre-visible pixels.
    pub(super) fn consume_wrap_dot(&mut self) -> bool {
        let waiting = self.wrap_dots_done < self.wrap_dots();
        if waiting {
            self.wrap_dots_done += 1;
        }
        waiting
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct BgPipelineState {
    pub(super) fetcher: BgFetcherState,
    pub(super) push: BgPushState,
    pub(super) fill: BgFifoFillState,
    pub(super) fifo: BgFifo,
    pub(super) mode3_started: bool,
    pub(super) initial_scx_capture_pending: bool,
    pub(super) mode0_start_dot: u16,
    /// Dot that output the last pixel but one, which is what the Mode `0` STAT request follows.
    #[serde(default)]
    pub(super) second_to_last_pixel_dot: Option<u16>,
    pub(super) initial_scx_discard: u8,
    pub(super) scx_discard_remaining: u8,
    #[serde(default)]
    pub(super) fine_scroll: FineScrollState,
    /// Dots left until the fetcher and the pixel output start together.
    #[serde(default)]
    pub(super) startup_delay_dots: u8,
    pub(super) startup_pre_visible_transfer_dots_remaining: u8,
    pub(super) transfer_phase: Mode3TransferPhase,
    pub(super) current_transfer_x: u8,
    pub(super) visible_pixels_output: u8,
    #[serde(default)]
    pub(super) obj_alignment_paid_tile: Option<u16>,
    pub(super) window_wy_latch: bool,
    /// Set when `LCDC.5` is cleared while the window is being fetched, which suppresses the DMG
    /// disabled-window pixel insertion glitch for the rest of the line.
    #[serde(default)]
    pub(super) window_pixel_insertion_disabled_this_line: bool,
    /// `current_transfer_x` when the window last started on this line; while it is unchanged the
    /// window is still being fetched (no pixel served since activation).
    #[serde(default)]
    pub(super) window_activation_transfer_x: Option<u8>,
    /// Outcome of this line's `WX = 0` comparison, which happens seven dots before the window that it starts.
    #[serde(default)]
    pub(super) window_wx0_match: Option<bool>,
    /// A `WX` match on the previous dot, and whether `LCDC.5` was set then. The window starts one dot after its match.
    #[serde(default)]
    pub(super) pending_window_match: Option<WindowMatch>,
    /// Background state that a CGB-family window start replaced, kept while the window is still being activated.
    #[serde(default)]
    pub(super) cgb_window_activation_background: Option<CgbWindowActivationBackground>,
    #[serde(default)]
    pub(super) cgb_cancelled_window: Option<CgbCancelledWindow>,
    pub(super) window_started_this_line: bool,
    pub(super) window_active_line_counter: u8,
    pub(super) window_start_count_this_line: u8,
    pub(super) wx166_armed_this_line: bool,
    #[serde(default)]
    pub(super) tile_data_latches: BgTileDataLatches,
    /// `WX` matches again on this dot under the active window, which makes the CGB family lose the VRAM read of the window tile.
    #[serde(default)]
    pub(super) window_read_lost: bool,
}

impl BgPipelineState {
    pub(super) fn dynamic_payload_bytes(&self) -> usize {
        self.fifo.dynamic_payload_bytes()
    }
}

/// Dots from the start of a BG/window slice fetch to the end of its last read.
pub(super) const BG_SLICE_FETCH_DOTS: u16 = 6;

/// Tile-data bytes that stay on the VRAM bus between reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct BgTileDataLatches {
    /// Last plane that the BG/window fetcher read. A lost read repeats it.
    pub(super) plane: u8,
    /// Last byte read through unsigned addressing, by either the BG/window or the object fetcher.
    pub(super) unsigned_area: u8,
}

impl BgPipelineState {
    pub(super) fn reset(&mut self) {
        self.fetcher.reset();
        self.push.reset();
        self.fill.reset();
        self.fifo.clear();
        self.mode3_started = false;
        self.initial_scx_capture_pending = false;
        self.mode0_start_dot = MODE0_START_DOT;
        self.second_to_last_pixel_dot = None;
        self.initial_scx_discard = 0;
        self.scx_discard_remaining = 0;
        self.fine_scroll = FineScrollState::default();
        self.startup_delay_dots = 0;
        self.startup_pre_visible_transfer_dots_remaining = MODE3_PRE_VISIBLE_TRANSFER_DOTS;
        self.transfer_phase = Mode3TransferPhase::Priming;
        self.current_transfer_x = 0;
        self.visible_pixels_output = 0;
        self.obj_alignment_paid_tile = None;
        self.window_wy_latch = false;
        self.window_wx0_match = None;
        self.pending_window_match = None;
        self.cgb_window_activation_background = None;
        self.cgb_cancelled_window = None;
        self.window_started_this_line = false;
        self.window_active_line_counter = 0;
        self.window_start_count_this_line = 0;
        self.wx166_armed_this_line = false;
        self.window_pixel_insertion_disabled_this_line = false;
        self.window_activation_transfer_x = None;
        self.window_read_lost = false;
    }

    pub(super) fn start_line(&mut self, _scx: u8) {
        self.mode3_started = true;
        self.initial_scx_capture_pending = true;
        self.initial_scx_discard = 0;
        self.mode0_start_dot = MODE0_START_DOT;
        self.second_to_last_pixel_dot = None;
        self.scx_discard_remaining = 0;
        self.fine_scroll = FineScrollState::default();
        self.fifo.clear();
        // Hardware shifts out one tile of junk while it fetches the first one.
        self.fifo.extend([0; BG_TILE_WIDTH as usize]);
        self.startup_delay_dots = MODE3_PIPELINE_START_DOT as u8;
        self.startup_pre_visible_transfer_dots_remaining = MODE3_PRE_VISIBLE_TRANSFER_DOTS;
        self.transfer_phase = Mode3TransferPhase::Priming;
        self.current_transfer_x = 0;
        self.obj_alignment_paid_tile = None;
        self.push.reset();
        self.fill.reset();
        self.fetcher.start_background();
    }

    pub(super) fn capture_initial_scx(&mut self, scx: u8) {
        if !self.initial_scx_capture_pending {
            return;
        }

        self.initial_scx_capture_pending = false;
        self.initial_scx_discard = scx & 0x07;
        self.mode0_start_dot += u16::from(self.initial_scx_discard);
        self.scx_discard_remaining = self.initial_scx_discard;
        self.fine_scroll.expected_dots = u16::from(self.initial_scx_discard);
    }

    /// Runs the fine-scroll comparator for this dot and moves the pipeline to the line start that it now predicts. Returns whether the comparator wrapped, which fetches the first slice again.
    pub(super) fn advance_fine_scroll(&mut self, scx: u8) -> bool {
        if !self.mode3_started || self.initial_scx_capture_pending || self.fine_scroll.matched {
            return false;
        }

        let previous_expected_dots = self.fine_scroll.expected_dots;
        let wrapped = self.fine_scroll.compare(scx);
        if self.fine_scroll.expected_dots != previous_expected_dots {
            self.mode0_start_dot =
                self.mode0_start_dot + self.fine_scroll.expected_dots - previous_expected_dots;
            self.realign_startup_transfer();
        }
        wrapped
    }

    /// Splits the dots that the pipeline has already run into discarded pixels, wrap dots, and pre-visible pixels for the current prediction, and returns to the FIFO the pixels that the new split has not dropped.
    fn realign_startup_transfer(&mut self) {
        let dropped =
            self.initial_scx_discard - self.scx_discard_remaining + self.current_transfer_x;
        let elapsed = u16::from(dropped) + self.fine_scroll.wrap_dots_done;
        let wrap_dots = self.fine_scroll.wrap_dots();
        let discard = (self.fine_scroll.expected_dots - wrap_dots) as u8;

        let discarded = elapsed.min(u16::from(discard));
        let wrap_dots_done = (elapsed - discarded).min(wrap_dots);
        let pre_visible = elapsed - discarded - wrap_dots_done;

        self.initial_scx_discard = discard;
        self.scx_discard_remaining = discard - discarded as u8;
        self.fine_scroll.wrap_dots_done = wrap_dots_done;
        self.current_transfer_x = pre_visible as u8;
        self.startup_pre_visible_transfer_dots_remaining =
            MODE3_PRE_VISIBLE_TRANSFER_DOTS.saturating_sub(self.current_transfer_x);

        let still_dropped = discarded as u8 + self.current_transfer_x;
        for _ in still_dropped..dropped {
            self.return_startup_pixel();
        }
        for _ in dropped..still_dropped {
            if self.drop_fifo_pixel().is_none() {
                // The first tile is still waiting for the FIFO to empty.
                self.push.leading_pixel_skip += 1;
            }
        }
    }

    /// A wrap sends the pipeline back to the start of the line, so the tile fetched so far never reaches the screen and the first one is fetched again. The comparator runs behind the pipeline, so that fetch has already spent a dot.
    pub(super) fn restart_first_tile_after_fine_scroll_wrap(&mut self) {
        let dropped =
            self.initial_scx_discard - self.scx_discard_remaining + self.current_transfer_x;
        self.fine_scroll.dropped_tile_pixel = None;
        self.fill.reset();
        self.push.reset();
        self.fifo.clear();
        self.fifo.extend((dropped..BG_TILE_WIDTH).map(|_| 0));
        self.fetcher.start_background();
        self.fetcher.stage_dot = (FINE_SCROLL_COMPARE_DELAY_DOTS - 1) as u8;
    }

    fn return_startup_pixel(&mut self) {
        if let Some(pixel) = self.fine_scroll.dropped_tile_pixel.take() {
            self.fifo.push_front_pixel(pixel);
            return;
        }
        self.fifo.push_front(0);
    }

    pub(super) fn prepare_window_line(&mut self) {
        self.window_wy_latch = false;
        self.window_wx0_match = None;
        self.pending_window_match = None;
        self.cgb_window_activation_background = None;
        self.cgb_cancelled_window = None;
        self.window_started_this_line = false;
        self.wx166_armed_this_line = false;
        self.window_pixel_insertion_disabled_this_line = false;
        self.window_activation_transfer_x = None;
    }

    pub(super) fn extend_mode3_by_one_dot(&mut self) {
        self.mode0_start_dot += 1;
    }

    pub(super) fn consume_startup_delay_dot(&mut self) -> bool {
        let waiting = self.startup_delay_dots > 0;
        self.startup_delay_dots = self.startup_delay_dots.saturating_sub(1);
        waiting
    }

    pub(super) fn consume_startup_pre_visible_transfer_dot(&mut self) {
        if self.startup_pre_visible_transfer_dots_remaining > 0 {
            self.startup_pre_visible_transfer_dots_remaining -= 1;
        }
    }

    /// Drops one FIFO pixel left of the screen.
    pub(super) fn drop_fifo_pixel(&mut self) -> Option<BgFifoPixel> {
        let pixel = self.pop_fifo_pixel()?;
        if !self.fine_scroll.matched && pixel.cached.is_some() {
            self.fine_scroll.dropped_tile_pixel = Some(pixel);
        }
        Some(pixel)
    }

    pub(super) fn pop_fifo_pixel(&mut self) -> Option<BgFifoPixel> {
        self.fifo.pop_front_pixel()
    }

    #[cfg(test)]
    pub(super) fn push_cached_slice_fifo_pixels(&mut self, cached: BgCachedSlice) {
        self.push_cached_slice_fifo_pixels_with_skip(cached, 0);
    }

    pub(super) fn push_cached_slice_fifo_pixels_with_skip(
        &mut self,
        cached: BgCachedSlice,
        leading_pixel_skip: u8,
    ) {
        for pixel_index in leading_pixel_skip.min(BG_TILE_WIDTH)..BG_TILE_WIDTH {
            self.fifo.push_back_pixel(BgFifoPixel::new(
                cached.pixel_value(pixel_index),
                Some(BgFifoPixelCached::new(cached, pixel_index)),
            ));
        }
    }
}

impl Default for BgPipelineState {
    fn default() -> Self {
        Self {
            fetcher: BgFetcherState::default(),
            push: BgPushState::default(),
            fill: BgFifoFillState::default(),
            fifo: BgFifo::default(),
            mode3_started: false,
            initial_scx_capture_pending: false,
            mode0_start_dot: MODE0_START_DOT,
            second_to_last_pixel_dot: None,
            initial_scx_discard: 0,
            scx_discard_remaining: 0,
            fine_scroll: FineScrollState::default(),
            startup_delay_dots: 0,
            startup_pre_visible_transfer_dots_remaining: MODE3_PRE_VISIBLE_TRANSFER_DOTS,
            transfer_phase: Mode3TransferPhase::Priming,
            current_transfer_x: 0,
            visible_pixels_output: 0,
            obj_alignment_paid_tile: None,
            window_wy_latch: false,
            window_wx0_match: None,
            pending_window_match: None,
            cgb_window_activation_background: None,
            cgb_cancelled_window: None,
            window_started_this_line: false,
            window_active_line_counter: 0,
            window_start_count_this_line: 0,
            wx166_armed_this_line: false,
            window_pixel_insertion_disabled_this_line: false,
            window_activation_transfer_x: None,
            tile_data_latches: BgTileDataLatches::default(),
            window_read_lost: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct BgFetcherState {
    pub(super) source: PpuBgFetcherSource,
    pub(super) stage: PpuBgFetcherStage,
    pub(super) stage_dot: u8,
    /// Line dot in which the current tile-index read became possible.
    pub(super) tile_index_ready_line_dot: u16,
    pub(super) window_tile_waiting_dots: u16,
    /// What the background tile-index read adds to `SCX` to get its tile-map column.
    #[serde(default)]
    pub(super) background_column_offset: u8,
    pub(super) window_tilemap_x: u8,
    pub(super) first_window_tile_after_activation: bool,
    pub(super) first_window_tile_leading_pixel_skip: u8,
    pub(super) tile_map_address: u16,
    pub(super) tile_data_address: u16,
    pub(super) tile_index: u8,
    pub(super) cgb_bg_attrs: Option<CgbBgTileAttributes>,
    /// Row of the layer that the tile-index read used.
    #[serde(default)]
    pub(super) row: u8,
    pub(super) tile_low: u8,
    pub(super) tile_high: u8,
    /// The high plane was read while an object fetch already held the fetcher.
    #[serde(default)]
    pub(super) tile_high_read: bool,
}

impl BgFetcherState {
    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }

    pub(super) fn start_background(&mut self) {
        self.restart(PpuBgFetcherSource::Background, PpuBgFetcherStage::TileIndex);
        self.background_column_offset = 0;
    }

    /// `background_column_offset` is the one of the background tile that the fetcher resumes at if `LCDC.5` cancels the window.
    pub(super) fn start_window(&mut self, background_column_offset: u8) {
        self.restart(
            PpuBgFetcherSource::Window,
            PpuBgFetcherStage::WindowActivating,
        );
        self.background_column_offset = background_column_offset;
        self.first_window_tile_after_activation = true;
    }

    /// The tile index, the attributes and the plane bytes stay in their latches, because a lost read repeats them.
    fn restart(&mut self, source: PpuBgFetcherSource, stage: PpuBgFetcherStage) {
        *self = Self {
            source,
            stage,
            tile_index: self.tile_index,
            cgb_bg_attrs: self.cgb_bg_attrs,
            ..Self::default()
        };
    }

    pub(super) fn abort_window_to_background(&mut self) {
        self.source = PpuBgFetcherSource::Background;
        self.window_tile_waiting_dots = 0;
        self.first_window_tile_after_activation = false;
        self.first_window_tile_leading_pixel_skip = 0;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct BgPushState {
    pub(super) pending: bool,
    pub(super) disposition: BgPushDisposition,
    pub(super) entry_delay_remaining: u8,
    pub(super) just_activated_window_tile: bool,
    pub(super) leading_pixel_skip: u8,
    pub(super) cached: BgCachedSlice,
}

impl BgPushState {
    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }

    pub(super) fn queue_from_fetcher(&mut self, fetcher: BgFetcherState) {
        self.pending = true;
        self.disposition = BgPushDisposition::Ready;
        self.just_activated_window_tile = fetcher.first_window_tile_after_activation;
        self.leading_pixel_skip = if self.just_activated_window_tile {
            fetcher.first_window_tile_leading_pixel_skip
        } else {
            0
        };
        self.entry_delay_remaining = if self.just_activated_window_tile {
            0
        } else {
            1
        };
        self.cached = BgCachedSlice::from_fetcher(fetcher);
    }

    pub(super) fn interrupt_for_object_fetch(&mut self) {
        if !self.pending {
            return;
        }

        self.disposition = BgPushDisposition::InterruptedByObjectFetch;
    }

    pub(super) fn resume_after_object_fetch(&mut self) {
        if self.pending && self.disposition == BgPushDisposition::InterruptedByObjectFetch {
            self.disposition = BgPushDisposition::Ready;
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct BgFifoFillState {
    pub(super) pending: bool,
    pub(super) leading_pixel_skip: u8,
    pub(super) includes_real_tile_pixels: bool,
    pub(super) cached: BgCachedSlice,
    /// DMG disabled-window pixel insertion on the first real tile row: one BG color 0 pixel is
    /// pushed between the startup FIFO and the row.
    #[serde(default)]
    pub(super) leading_blank_pixel: bool,
}

impl BgFifoFillState {
    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }

    pub(super) fn queue_from_push(&mut self, push: BgPushState) {
        self.pending = true;
        self.leading_pixel_skip = push.leading_pixel_skip;
        self.includes_real_tile_pixels = true;
        self.cached = push.cached;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct BgCachedSlice {
    pub(super) source: PpuBgFetcherSource,
    pub(super) tile_map_address: u16,
    pub(super) tile_data_address: u16,
    pub(super) tile_index: u8,
    pub(super) cgb_bg_attrs: Option<CgbBgTileAttributes>,
    pub(super) tile_low: u8,
    pub(super) tile_high: u8,
}

impl BgCachedSlice {
    pub(super) fn from_fetcher(fetcher: BgFetcherState) -> Self {
        Self {
            source: fetcher.source,
            tile_map_address: fetcher.tile_map_address,
            tile_data_address: fetcher.tile_data_address,
            tile_index: fetcher.tile_index,
            cgb_bg_attrs: fetcher.cgb_bg_attrs,
            tile_low: fetcher.tile_low,
            tile_high: fetcher.tile_high,
        }
    }

    pub(super) const fn cgb_bg_attrs_or_default(self) -> CgbBgTileAttributes {
        match self.cgb_bg_attrs {
            Some(attrs) => attrs,
            None => CgbBgTileAttributes::new(0),
        }
    }

    pub(super) const fn pixel_value(self, pixel_index: u8) -> u8 {
        bg_tile_pixel_value_with_cgb_attrs(
            self.tile_low,
            self.tile_high,
            pixel_index,
            self.cgb_bg_attrs_or_default(),
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct BgFifoPixelCached {
    pub(super) cached: BgCachedSlice,
    pub(super) pixel_index: u8,
}

impl BgFifoPixelCached {
    pub(super) const fn new(cached: BgCachedSlice, pixel_index: u8) -> Self {
        Self {
            cached,
            pixel_index,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct BgFifoPixel {
    pub(super) color: u8,
    pub(super) cached: Option<BgFifoPixelCached>,
}

impl BgFifoPixel {
    pub(super) const fn new(color: u8, cached: Option<BgFifoPixelCached>) -> Self {
        Self { color, cached }
    }

    pub(super) const fn cgb_bg_attrs(self) -> Option<CgbBgTileAttributes> {
        match self.cached {
            Some(cached) => cached.cached.cgb_bg_attrs,
            None => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct BgOutputPixel {
    pub(super) color: u8,
    pub(super) cgb_bg_attrs: Option<CgbBgTileAttributes>,
}

impl BgOutputPixel {
    pub(super) const fn new(color: u8, cgb_bg_attrs: Option<CgbBgTileAttributes>) -> Self {
        Self {
            color,
            cgb_bg_attrs,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub(super) enum BgPushDisposition {
    #[default]
    Ready,
    InterruptedByObjectFetch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum BgPushDotResult {
    NotReady,
    EntryDelay,
    WaitingForEmptyFifo,
    HandedOffToObjectFetch,
    QueuedFillAndHandedOffToObjectFetch,
    QueuedFill,
    InsertedDisabledWindowPixel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum BgPushDotOwnership {
    NotReady,
    EntryDelay,
    WaitingForEmptyFifo,
    FifoBackedTransferObjectFetch,
    QueueFill,
    QueueFillThenObjectFetch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct Mode3DotArbitration {
    pub(super) bg_transfer_can_advance: bool,
    pub(super) obj_fetch_can_start_from_fifo_backed_transfer: bool,
    pub(super) obj_fetch_can_start_from_queued_bg_fill: bool,
}

impl Mode3DotArbitration {
    pub(super) const fn can_serve_bg_transfer(self) -> bool {
        self.bg_transfer_can_advance
    }

    pub(super) const fn can_start_obj_fetch(self, start_source: ObjFetchStartSource) -> bool {
        match start_source {
            ObjFetchStartSource::FifoBackedTransfer => {
                self.obj_fetch_can_start_from_fifo_backed_transfer
            }
            ObjFetchStartSource::QueuedBgFill | ObjFetchStartSource::PushCachedBgFetch => {
                self.obj_fetch_can_start_from_queued_bg_fill
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum ObjFetchStartSource {
    FifoBackedTransfer,
    PushCachedBgFetch,
    QueuedBgFill,
}

/// A CPU write in progress to one of the registers that the PPU reads before the write commits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct AnnouncedPpuWrite {
    pub(super) register: PpuRegister,
    pub(super) value: u8,
    /// See [`CpuAnnouncedWrite::t_cycles_to_commit`].
    pub(super) t_cycles_to_commit: u8,
}

impl AnnouncedPpuWrite {
    pub(super) const fn from_cpu_write(write: CpuAnnouncedWrite) -> Option<Self> {
        match PpuRegister::from_address(write.address) {
            Some(
                register @ (PpuRegister::Lcdc
                | PpuRegister::Scy
                | PpuRegister::Scx
                | PpuRegister::Wy
                | PpuRegister::Wx),
            ) => Some(Self {
                register,
                value: write.value,
                t_cycles_to_commit: write.t_cycles_to_commit,
            }),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct WindowState {
    pub(super) wy_triggered: bool,
    pub(super) pending_wx166_next_line: bool,
    pub(super) window_line_counter: u8,
    /// `WY` on the previous dot and on the one before it.
    #[serde(default)]
    pub(super) wy_history: [u8; 2],
    /// Only set while the PPU runs a dot.
    #[serde(skip)]
    pub(super) announced_write: Option<AnnouncedPpuWrite>,
}

impl WindowState {
    pub(super) fn reset(&mut self) {
        self.reset_for_vblank();
        self.pending_wx166_next_line = false;
    }

    /// A `WX = 166` match on line `143` stays pending through VBlank and reaches line `0` of the next frame.
    pub(super) fn reset_for_vblank(&mut self) {
        self.wy_triggered = false;
        self.window_line_counter = 0;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct StatIrqLineDotEdge {
    /// Level that the STAT line has for a CPU write on this dot.
    pub(super) level_for_write: bool,
    /// The dot queued a STAT request that such a write can still withdraw.
    pub(super) request_queued: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct StatState {
    pub(super) irq_line: bool,
    pub(super) lcd_disabled_lyc_coincidence: bool,
    #[serde(default)]
    pub(super) vblank_wrap_line0_stat_delay_active: bool,
    #[serde(default)]
    pub(super) cpu_double_speed: bool,
    /// OAM DMA owns OAM, so `STAT` reads Mode `0` instead of Mode `2`.
    #[serde(default)]
    pub(super) oam_dma_active: bool,
    #[serde(default)]
    pub(super) line_153_lyc0_stat_irq_pretrigger_pending: bool,
    /// How the last dot moved the STAT line, for a CPU write that lands on that same dot.
    #[serde(default)]
    pub(super) irq_line_dot_edge: Option<StatIrqLineDotEdge>,
    /// Enables that replace the current ones on the next dot after a normal-speed CGB `STAT` write.
    #[serde(default)]
    pub(super) pending_interrupt_enable: Option<u8>,
    /// Dots left during which the STAT line still sees the coincidence that a CGB-family `LYC` write ended.
    #[serde(default)]
    pub(super) lyc_coincidence_hold_dots: u8,
    /// Dots left until the STAT request of a normal-speed CGB `LYC` write reaches `IF`, or `0` without one.
    #[serde(default)]
    pub(super) lyc_write_request_delay_dots: u8,
    #[serde(default)]
    pub(super) lyc_compare_latch: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct ObjPipelineState {
    pub(super) fifo: VecDeque<ObjPixel>,
    pub(super) fetched_sprite_slots: [bool; MAX_SELECTED_SPRITES_PER_LINE],
    pub(super) pending_sprite_slots: VecDeque<u8>,
    pub(super) pending_match_x: Option<u8>,
    pub(super) late_metadata_word: Option<(u8, u8)>,
    pub(super) fetch: ObjFetchState,
}

impl ObjPipelineState {
    pub(super) fn dynamic_payload_bytes(&self) -> usize {
        self.fifo
            .len()
            .saturating_mul(std::mem::size_of::<ObjPixel>())
            .saturating_add(
                self.pending_sprite_slots
                    .len()
                    .saturating_mul(std::mem::size_of::<u8>()),
            )
    }
}

impl ObjPipelineState {
    pub(super) fn reset(&mut self) {
        self.fifo.clear();
        self.fetched_sprite_slots.fill(false);
        self.pending_sprite_slots.clear();
        self.pending_match_x = None;
        self.late_metadata_word = None;
        self.fetch = ObjFetchState::default();
    }

    pub(super) fn start_fetch(&mut self, sprite_slot: u8, sprite: PpuSelectedSprite) {
        self.fetch.stage = PpuObjFetcherStage::Startup;
        self.fetch.stage_dot = 0;
        self.fetch.alignment_stall_remaining = 0;
        self.fetch.sprite_slot = sprite_slot;
        self.fetch.sprite = Some(sprite);
        self.fetch.resolved_sprite = None;
        self.fetch.resolved_tile_index = None;
        self.fetch.resolved_tile_row = None;
        self.fetch.tile_low = 0;
        self.fetch.tile_high = 0;
    }

    pub(super) fn mark_fetched(&mut self, sprite_slot: u8) {
        self.fetched_sprite_slots[sprite_slot as usize] = true;
    }

    pub(super) fn has_fetched(&self, sprite_slot: u8) -> bool {
        self.fetched_sprite_slots[sprite_slot as usize]
    }

    pub(super) fn queue_fetch_hit(&mut self, sprite_slot: u8, owner: ObjHitOwnership) {
        if self.has_fetched(sprite_slot)
            || self
                .pending_sprite_slots
                .iter()
                .any(|queued_slot| *queued_slot == sprite_slot)
            || (self.fetch.stage != PpuObjFetcherStage::Idle
                && self.fetch.sprite_slot == sprite_slot)
        {
            return;
        }

        if self.pending_sprite_slots.is_empty() {
            self.pending_match_x = Some(owner.match_x);
        } else {
            debug_assert_eq!(self.pending_match_x, Some(owner.match_x));
        }
        self.pending_sprite_slots.push_back(sprite_slot);
    }

    pub(super) fn pop_pending_fetch_hit(&mut self) -> Option<u8> {
        let sprite_slot = self.pending_sprite_slots.pop_front()?;
        if self.pending_sprite_slots.is_empty() {
            self.pending_match_x = None;
        }
        Some(sprite_slot)
    }

    pub(super) fn pending_hits_own_current_dot(&self, current_owner: ObjHitOwnership) -> bool {
        self.pending_match_x == Some(current_owner.match_x) && !self.pending_sprite_slots.is_empty()
    }

    pub(super) fn clear_pending_fetch_hits(&mut self) {
        self.pending_sprite_slots.clear();
        self.pending_match_x = None;
    }

    pub(super) fn clear_pending_fetch_hits_if_stale(&mut self, current_owner: ObjHitOwnership) {
        if self.fetch.stage != PpuObjFetcherStage::Idle {
            return;
        }

        if self.pending_match_x.is_some() && self.pending_match_x != Some(current_owner.match_x) {
            self.clear_pending_fetch_hits();
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct ObjHitOwnership {
    pub(super) match_x: u8,
    pub(super) phase: ObjHitPhase,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum ObjHitPhase {
    PreVisible,
    Hidden,
    Visible,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct ObjFetchState {
    pub(super) stage: PpuObjFetcherStage,
    pub(super) stage_dot: u8,
    #[serde(default)]
    pub(super) alignment_stall_remaining: u8,
    pub(super) sprite_slot: u8,
    pub(super) sprite: Option<PpuSelectedSprite>,
    pub(super) resolved_sprite: Option<PpuSelectedSprite>,
    /// Tile and row of the last plane read. Each plane resolves its own.
    pub(super) resolved_tile_index: Option<u8>,
    pub(super) resolved_tile_row: Option<u8>,
    pub(super) tile_low: u8,
    pub(super) tile_high: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct ObjPixel {
    pub(super) color: u8,
    pub(super) palette_obp1: bool,
    pub(super) bg_over_obj: bool,
    #[serde(default)]
    pub(super) cgb_obj_attrs: Option<CgbObjAttributes>,
    pub(super) sprite_x: u8,
    pub(super) oam_index: u8,
}

impl ObjPixel {
    pub(super) const fn transparent() -> Self {
        Self {
            color: 0,
            palette_obp1: false,
            bg_over_obj: false,
            cgb_obj_attrs: None,
            sprite_x: u8::MAX,
            oam_index: u8::MAX,
        }
    }

    pub(super) const fn is_transparent(self) -> bool {
        self.color == 0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct MixedPixel {
    pub(super) color: u8,
    pub(super) source: MixedPixelSource,
    #[serde(default)]
    pub(super) cgb_bg_attrs: Option<CgbBgTileAttributes>,
    #[serde(default)]
    pub(super) cgb_obj_attrs: Option<CgbObjAttributes>,
}

impl MixedPixel {
    pub(super) const fn background(color: u8) -> Self {
        Self::background_with_cgb_attrs(color, None)
    }

    pub(super) const fn background_with_cgb_attrs(
        color: u8,
        cgb_bg_attrs: Option<CgbBgTileAttributes>,
    ) -> Self {
        Self {
            color,
            source: MixedPixelSource::Background,
            cgb_bg_attrs,
            cgb_obj_attrs: None,
        }
    }

    #[allow(dead_code)]
    pub(super) const fn object(color: u8, palette_obp1: bool) -> Self {
        Self::object_with_cgb_attrs(color, palette_obp1, None)
    }

    pub(super) const fn object_with_cgb_attrs(
        color: u8,
        palette_obp1: bool,
        cgb_obj_attrs: Option<CgbObjAttributes>,
    ) -> Self {
        Self {
            color,
            source: MixedPixelSource::Object { palette_obp1 },
            cgb_bg_attrs: None,
            cgb_obj_attrs,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum MixedPixelSource {
    Background,
    Object { palette_obp1: bool },
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct Mode2ScanState {
    pub(super) scanned_entries: u8,
    pub(super) selected_sprite_count: u8,
    pub(super) selected_sprites: [Option<PpuSelectedSprite>; MAX_SELECTED_SPRITES_PER_LINE],
    pub(super) latched_mode2_yx_word: Option<(u8, u8)>,
}

impl Mode2ScanState {
    pub(super) fn reset_scanline(&mut self) {
        self.scanned_entries = 0;
        self.selected_sprite_count = 0;
        self.selected_sprites.fill(None);
    }

    pub(super) fn reset(&mut self) {
        self.reset_scanline();
        self.latched_mode2_yx_word = None;
    }

    pub(super) fn scanned_entries(&self) -> u8 {
        self.scanned_entries
    }

    pub(super) fn increment_scanned_entries(&mut self) {
        self.scanned_entries += 1;
    }

    pub(super) fn latch_mode2_yx_word(&mut self, y: u8, x: u8) {
        self.latched_mode2_yx_word = Some((y, x));
    }

    pub(super) fn latched_mode2_yx_word(&self) -> Option<(u8, u8)> {
        self.latched_mode2_yx_word
    }

    pub(super) fn selected_sprite_count(&self) -> u8 {
        self.selected_sprite_count
    }

    pub(super) fn is_full(&self) -> bool {
        self.selected_sprite_count as usize == MAX_SELECTED_SPRITES_PER_LINE
    }

    pub(super) fn push(&mut self, sprite: PpuSelectedSprite) {
        if self.is_full() {
            return;
        }

        let slot = self.selected_sprite_count as usize;
        self.selected_sprites[slot] = Some(sprite);
        self.selected_sprite_count += 1;
    }

    pub(super) fn selected_sprites_snapshot(&self) -> Vec<PpuSelectedSprite> {
        self.selected_sprites
            .iter()
            .take(self.selected_sprite_count as usize)
            .flatten()
            .copied()
            .collect()
    }

    pub(super) fn selected_sprite(&self, slot: u8) -> Option<PpuSelectedSprite> {
        self.selected_sprites
            .get(slot as usize)
            .and_then(|sprite| *sprite)
    }
}

impl Default for Mode2ScanState {
    fn default() -> Self {
        Self {
            scanned_entries: 0,
            selected_sprite_count: 0,
            selected_sprites: [None; MAX_SELECTED_SPRITES_PER_LINE],
            latched_mode2_yx_word: None,
        }
    }
}
