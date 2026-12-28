use crate::bus::{BusMaster, OamBusView, VramBusView};
use crate::cartridge::CartridgeHeader;
use crate::cpu::CpuAnnouncedWrite;
use crate::model::{ConsoleModel, HardwareRevision, OperatingMode, StartupMode};
use crate::scheduler::{CycleContext, InterruptSource};
use std::cell::Cell;
use std::collections::VecDeque;
use std::mem;
use std::ops::{Deref, DerefMut};

mod api;
mod compat_palettes;
mod control;
mod helpers;
mod mode3;
mod palette_conflicts;
mod pipeline;
mod snapshot;
mod state;

use self::compat_palettes::*;
pub(crate) use self::compat_palettes::{
    CgbBootPaletteSearch, cgb_boot_palette_index_and_flags, cgb_boot_palette_search,
};
use self::helpers::*;
pub use self::snapshot::{
    PpuBgFifoCachedPixelSnapshot, PpuBgPushDispositionSnapshot, PpuMode3TransferDotKindSnapshot,
    PpuMode3TransferLaneSnapshot, PpuMode3TransferPhaseSnapshot, PpuMode3TransferReadinessSnapshot,
    PpuSnapshot,
};
pub(crate) use self::state::OamCorruptionEventKind;
use self::state::*;

#[cfg(test)]
use self::snapshot::snapshot_bg_transfer_lane;

const LCDC_ENABLE_BIT: u8 = 0x80;
const LCDC_WINDOW_TILE_MAP_BIT: u8 = 0x40;
const LCDC_WINDOW_ENABLE_BIT: u8 = 0x20;
const LCDC_BG_ENABLE_BIT: u8 = 0x01;
const LCDC_OBJ_ENABLE_BIT: u8 = 0x02;
const LCDC_BG_TILE_MAP_BIT: u8 = 0x08;
const LCDC_BG_WINDOW_TILE_DATA_BIT: u8 = 0x10;
const STAT_WRITABLE_ENABLE_MASK: u8 = 0x78;
const STAT_FORCED_HIGH_BIT: u8 = 0x80;
const STAT_LYC_INTERRUPT_ENABLE_BIT: u8 = 0x40;
const STAT_MODE2_INTERRUPT_ENABLE_BIT: u8 = 0x20;
const STAT_MODE1_INTERRUPT_ENABLE_BIT: u8 = 0x10;
const STAT_MODE0_INTERRUPT_ENABLE_BIT: u8 = 0x08;
const SCREEN_WIDTH: usize = 160;
const SCREEN_HEIGHT: usize = 144;
const FRAMEBUFFER_PIXELS: usize = SCREEN_WIDTH * SCREEN_HEIGHT;
const RGB555_WHITE: u16 = 0x7FFF;
const PANEL_SHADE_BLACK: u8 = 3;
const RGB555_LIGHT_GRAY: u16 = 0x5294;
const RGB555_DARK_GRAY: u16 = 0x294A;
const RGB555_BLACK: u16 = 0x0000;
const DOTS_PER_SCANLINE: u16 = 456;
const CGB_LY_CHANGE_LEAD_DOTS: u16 = 2;
/// The LCD enable enters line `0` at this dot, so Mode `3` starts and ends on the same dots as on every other line.
const LCD_REENABLE_INITIAL_LINE_DOT: u16 = 6;
const LCD_REENABLE_LINE0_TOTAL_DOTS: u16 = DOTS_PER_SCANLINE - 2;
const DMG_MODE0_STAT_IRQ_DELAY_DOTS: u16 = 1;
/// Dots from the last pixel but one to Mode `0` on a line that does not stall its last pixel.
const SECOND_TO_LAST_PIXEL_TO_MODE0_DOTS: u16 = 2;
const CPU_LCDC_ENABLE_EFFECT_DELAY_T_CYCLES: u8 = 5;
/// AGE `stat-mode-ds` and `stat-mode-window-ds` place every CPU access one dot earlier in the frame than an enable at normal speed does.
const DOUBLE_SPEED_CPU_LCDC_ENABLE_EFFECT_DELAY_T_CYCLES: u8 =
    CPU_LCDC_ENABLE_EFFECT_DELAY_T_CYCLES + 1;
const VISIBLE_SCANLINES: u8 = 144;
const TOTAL_SCANLINES: u8 = 154;
const CGB_LINE_153_LY_READ_ZERO_DOT: u16 = 4;
const LINE_153_LY_READ_ZERO_DOT: u16 = 4;
const LINE_153_LYC153_COMPARE_START_DOT: u16 = 3;
const LINE_153_LYC153_COMPARE_END_DOT: u16 = 5;
const LINE_153_LYC0_COMPARE_START_DOT: u16 = 12;
const LINE_153_LYC0_STAT_IRQ_PRETRIGGER_DOT: u16 = LINE_153_LYC0_COMPARE_START_DOT - 4;
/// On the CGB family the `LYC=153` comparison starts with line `153`. At double speed it ends one dot earlier (Gambatte `lyc153_late_ff45_enable_ds_lcdoffset1_2`).
const CGB_LINE_153_LYC153_COMPARE_END_DOT: u16 = 5;
const CGB_LINE_153_LYC0_COMPARE_START_DOT: u16 = 8;
/// At double speed the comparison stops one dot earlier.
const CGB_LINE_END_LYC_COMPARE_BLANK_DOTS: u16 = 3;
/// A STAT interrupt that a normal-speed CGB `LYC` write causes starts one M-cycle later than one from a `STAT` write (Gambatte `lyc_ff45_trigger_delay_2`).
const CGB_LYC_WRITE_STAT_REQUEST_DELAY_DOTS: u8 = 4;
/// The Mode `2` STAT source is a pulse at the line start, not a level for the whole OAM scan (Gambatte `late_ff41_enable_after_m2int`).
const MODE2_STAT_PULSE_DOTS: u16 = 2;
const LINE0_VBLANK_WRAP_STAT_READBACK_DELAY_DOTS: u16 = 4;
/// The Mode `2` STAT source rises this many dots before lines `1` to `144` start, on every model.
///
/// A running CPU takes the request in the M-cycle that ends the old line. A halted DMG-family CPU samples `IF` earlier in that M-cycle, so it wakes with the new line (Mooneye `intr_2_*`, `vblank_stat_intr-GS`). A `STAT` write four dots before the line still comes before the rise (Gambatte `m2enable/late_enable_m0disable_1`, `m1/lyc143_late_m2enable_lycdisable_1`), and AGE `stat-mode-window-ds` pins the lead at double speed.
const MODE2_STAT_PRETRIGGER_DOTS: u16 = 2;
/// Dots during which the STAT line keeps the coincidence that a CGB-family `LYC` write ends (Gambatte `lycdisable_ff45_2`, `lycdisable_ff45_scx1_ds_2`).
const CGB_LYC_COINCIDENCE_HOLD_DOTS: u8 = 3;
const CGB_DOUBLE_SPEED_LYC_COINCIDENCE_HOLD_DOTS: u8 = 1;
const MODE2_DOTS: u16 = 80;
const MODE3_BASELINE_DOTS: u16 = 172;
const OBJ_FETCH_MAX_ALIGNMENT_STALL_DOTS: u8 = 5;
/// Mode `3` dot on which the line starts to fetch its first tile and to shift pixels.
const MODE3_PIPELINE_START_DOT: u16 = 4;
/// Mode `3` dot that checks `LCDC.5` to start the line inside a window that matched `WX = 166` on the previous one.
const MODE3_WINDOW_CARRY_SAMPLE_DOT: u16 = 4;
const MODE3_INITIAL_SCX_CAPTURE_DOT: u16 = MODE3_PIPELINE_START_DOT - 1;
/// Dots by which the modeled pipeline runs ahead of the comparator that ends the fine-scroll discard. Gambatte `scx_during_m3_ds_*` puts the first comparison on dot `86`.
const FINE_SCROLL_COMPARE_DELAY_DOTS: u16 = 2;
/// Pixels left of the screen that go out before the OBJ FIFO starts to shift.
const MODE3_PRE_VISIBLE_TRANSFER_DOTS: u8 = 4;
const MODE0_START_DOT: u16 = MODE2_DOTS + MODE3_BASELINE_DOTS;
/// Dots by which the modeled pixel pipeline runs ahead of the palette lookup, so a palette write still reaches the pixels output within them.
const PALETTE_WRITE_LEAD_DOTS: usize = 4;
/// The modeled pipeline outputs pixels this many dots ahead of the point where CGB hardware running DMG software applies `LCDC.0` and a write that turns `LCDC.1` off. Mealybug `m3_lcdc_bg_en_change`, `m3_lcdc_obj_en_change` and its variant measure it on CPU-CGB-C and CPU-CGB-D.
const CGB_LCDC_PIXEL_LEAD_DOTS: usize = 2;
/// Same lead on DMG-family models. The first pixel of a line stays reachable for `PALETTE_WRITE_LEAD_DOTS`, as it does for a palette write.
const DMG_LCDC_PIXEL_LEAD_DOTS: usize = 3;
const OAM_ENTRY_BYTES: usize = 4;
const OAM_SPRITE_COUNT: u8 = 40;
const MODE2_T_CYCLES_PER_OAM_ENTRY: u16 = 2;
const MAX_SELECTED_SPRITES_PER_LINE: usize = 10;
const LCDC_OBJ_SIZE_BIT: u8 = 0x04;
const BG_TILE_WIDTH: u8 = 8;
const BG_TILE_MAP_WIDTH: u8 = 32;
const TILE_BYTES: u16 = 16;
const TILE_ROW_BYTES: u16 = 2;
const PPU_PENDING_VBLANK_INTERRUPT_BIT: u8 = 0x01;
const PPU_PENDING_LCD_STAT_INTERRUPT_BIT: u8 = 0x02;
const OAM_CORRUPTION_DOTS_PER_ROW: u16 = 4;
const OAM_CORRUPTION_ROW_BYTES: usize = 8;
const OAM_CORRUPTION_ROW_WORDS: usize = 4;
const OAM_CORRUPTION_ROW_COUNT: u8 = 20;
#[allow(dead_code)]
const CGB_BG_ATTR_PALETTE_MASK: u8 = 0x07;
const CGB_BG_ATTR_VRAM_BANK_BIT: u8 = 0x08;
#[allow(dead_code)]
const CGB_BG_ATTR_IGNORED_BIT: u8 = 0x10;
const CGB_BG_ATTR_X_FLIP_BIT: u8 = 0x20;
const CGB_BG_ATTR_Y_FLIP_BIT: u8 = 0x40;
#[allow(dead_code)]
const CGB_BG_ATTR_PRIORITY_BIT: u8 = 0x80;
const CGB_BG_ATTR_BANK: u8 = 1;
#[allow(dead_code)]
const CGB_OBJ_ATTR_PALETTE_MASK: u8 = 0x07;
const CGB_OBJ_ATTR_VRAM_BANK_BIT: u8 = 0x08;
#[allow(dead_code)]
const CGB_OBJ_ATTR_DMG_PALETTE_BIT: u8 = 0x10;
const CGB_OBJ_ATTR_X_FLIP_BIT: u8 = 0x20;
const CGB_OBJ_ATTR_Y_FLIP_BIT: u8 = 0x40;
#[allow(dead_code)]
const CGB_OBJ_ATTR_BG_OVER_OBJ_BIT: u8 = 0x80;

const fn panel_shade_to_rgb555(shade: u8) -> u16 {
    match shade {
        0 => RGB555_WHITE,
        1 => RGB555_LIGHT_GRAY,
        2 => RGB555_DARK_GRAY,
        _ => RGB555_BLACK,
    }
}

/// Expands a little-endian CGB/SNES color (`0bBBBBB_GGGGG_RRRRR`, bit 15
/// ignored) to 8 bits per channel. Each channel repeats its top bits in the
/// low ones, so 0 stays 0 and 31 becomes 255. This is a plain expansion, not a
/// model of how the CGB panel mixes colors.
#[inline]
pub const fn rgb555_to_rgb888(color: u16) -> [u8; 3] {
    const fn expand(component: u16) -> u8 {
        let component = (component & 0x1F) as u8;
        (component << 3) | (component >> 2)
    }
    [expand(color), expand(color >> 5), expand(color >> 10)]
}

const fn normalize_ppu_operating_mode(
    console_model: ConsoleModel,
    operating_mode: OperatingMode,
) -> OperatingMode {
    if console_model.supports_operating_mode(operating_mode) {
        operating_mode
    } else {
        console_model.default_operating_mode()
    }
}

fn normalize_saved_ppu_operating_mode(
    console_model: ConsoleModel,
    operating_mode: OperatingMode,
    cgb_obj_priority_mode: CgbObjPriorityMode,
) -> OperatingMode {
    if console_model.supports_operating_mode(operating_mode) {
        return operating_mode;
    }

    if console_model.is_cgb_family()
        && operating_mode == OperatingMode::Dmg
        && cgb_obj_priority_mode == CgbObjPriorityMode::DmgXCoordinate
    {
        return OperatingMode::GbCompatible;
    }

    console_model.default_operating_mode()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum PpuStepRegion {
    Other,
    BusSync,
    BusState,
    BusView,
    BusSnapshot,
    PublishedAccess,
    Tick,
    ModeTiming,
    RasterAdvance,
    RasterPublication,
    StatIrq,
    VisiblePrep,
    Mode0Or1,
    Mode2Scan,
    Mode3Control,
    Mode3Startup,
    Mode3BgFetch,
    Mode3BgEdge,
    Mode3WindowFetch,
    Mode3WindowEdge,
    Mode3Push,
    Mode3ObjEdge,
    Mode3ObjFetch,
    Mode3PixelTransfer,
}

pub trait PpuStepObserver {
    fn records_ppu_regions(&self) -> bool {
        true
    }

    fn begin_ppu_region(&mut self, _region: PpuStepRegion) {}

    fn end_ppu_region(&mut self, _region: PpuStepRegion) {}
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub struct NoopPpuStepObserver;

impl PpuStepObserver for NoopPpuStepObserver {
    fn records_ppu_regions(&self) -> bool {
        false
    }
}

fn observe_ppu_step_region<O, R>(
    observer: &mut O,
    region: PpuStepRegion,
    observe: impl FnOnce() -> R,
) -> R
where
    O: PpuStepObserver,
{
    observe_ppu_step_region_when(observer, observer.records_ppu_regions(), region, observe)
}

fn observe_ppu_step_region_when<O, R>(
    observer: &mut O,
    enabled: bool,
    region: PpuStepRegion,
    observe: impl FnOnce() -> R,
) -> R
where
    O: PpuStepObserver,
{
    if !enabled {
        return observe();
    }

    observer.begin_ppu_region(region);
    let result = observe();
    observer.end_ppu_region(region);
    result
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub enum PpuAccessMode {
    #[default]
    HBlank,
    VBlank,
    OamScan,
    Drawing,
}

impl PpuAccessMode {
    pub const fn stat_bits(self) -> u8 {
        match self {
            Self::HBlank => 0,
            Self::VBlank => 1,
            Self::OamScan => 2,
            Self::Drawing => 3,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct PpuBusState {
    lcd_enabled: bool,
    mode: PpuAccessMode,
}

impl PpuBusState {
    pub const fn lcd_enabled(mode: PpuAccessMode) -> Self {
        Self {
            lcd_enabled: true,
            mode,
        }
    }

    pub const fn lcd_disabled() -> Self {
        Self {
            lcd_enabled: false,
            mode: PpuAccessMode::HBlank,
        }
    }

    pub const fn is_lcd_enabled(self) -> bool {
        self.lcd_enabled
    }

    pub const fn mode(self) -> PpuAccessMode {
        self.mode
    }
}

impl Default for PpuBusState {
    fn default() -> Self {
        Self::lcd_disabled()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct PpuBusStateSnapshot {
    pub(crate) owner: PpuBusState,
    pub(crate) cpu_read: PpuBusState,
    pub(crate) cpu_write: PpuBusState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct PpuDmaOamConflict {
    address: u16,
    held_byte: Option<u8>,
}

impl PpuDmaOamConflict {
    pub(crate) const fn new(address: u16) -> Self {
        Self {
            address,
            held_byte: None,
        }
    }

    /// A transfer that `HALT` stopped while it drives `byte` onto `address`.
    pub(crate) const fn held(address: u16, byte: u8) -> Self {
        Self {
            address,
            held_byte: Some(byte),
        }
    }

    const fn word_address(self) -> u16 {
        self.address & !0x0001
    }
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub enum PpuLcdState {
    Enabled,
    #[default]
    Disabled,
}

impl PpuLcdState {
    pub const fn is_enabled(self) -> bool {
        matches!(self, Self::Enabled)
    }
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub enum PpuVisibleOutputState {
    Driving,
    #[default]
    ForcedBlank,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub enum PpuBgFetcherStage {
    #[default]
    Idle,
    WindowActivating,
    TileIndex,
    TileDataLow,
    TileDataHigh,
    Push,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub enum PpuBgFetcherSource {
    #[default]
    Background,
    Window,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub enum PpuFramebufferLayerSource {
    #[default]
    Backdrop,
    Background,
    Window,
    Object,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub enum PpuObjFetcherStage {
    #[default]
    Idle,
    Startup,
    TileDataLow,
    TileDataHigh,
    Push,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct PpuSelectedSprite {
    pub oam_index: u8,
    pub y: u8,
    pub x: u8,
    pub tile_index: u8,
    pub attributes: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum PpuStatus {
    RegistersReady,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) enum PpuRegisterWriteSource {
    Immediate,
    CpuMmioCommit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) enum PpuRegisterReadSource {
    Immediate,
    CpuBusOperation,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub enum DmgObjPaletteReadPolicy {
    #[default]
    ReadAsFfUntilWritten,
}

impl DmgObjPaletteReadPolicy {
    pub const fn default_read_value(self) -> u8 {
        match self {
            Self::ReadAsFfUntilWritten => 0xFF,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct PpuStartupState {
    pub lcdc: u8,
    pub stat: u8,
    pub scy: u8,
    pub scx: u8,
    pub ly: u8,
    pub lyc: u8,
    pub bgp: u8,
    pub wy: u8,
    pub wx: u8,
    pub obj_palette_read_policy: DmgObjPaletteReadPolicy,
}

/// Internal raster coordinates, which differ from the CPU-visible `LY` on line 153.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PpuRasterPosition {
    pub(crate) ly: u8,
    pub(crate) line_dot: u16,
}

#[doc(hidden)]
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PpuPanelState {
    visible_output: PpuVisibleOutputState,
    /// Line dot at which each of the last visible pixels left the pipeline, indexed by `visible_x` modulo the array length.
    #[serde(default)]
    recent_visible_pixel_line_dots: [u16; PALETTE_WRITE_LEAD_DOTS],
    /// BG attributes and OBJ pixel behind each of the last native CGB pixels, indexed like the dots above. An `LCDC.0` write mixes them again.
    #[serde(default)]
    recent_cgb_pixel_layers: [Option<CgbPixelLayers>; CGB_LCDC_PIXEL_LEAD_DOTS],
    #[serde(with = "serde_big_array::BigArray")]
    current_scanline_pixels: [u8; SCREEN_WIDTH],
    #[serde(with = "serde_big_array::BigArray")]
    current_scanline_bg_pixels: [u8; SCREEN_WIDTH],
    #[serde(with = "serde_big_array::BigArray")]
    current_scanline_mixed_pixels: [MixedPixel; SCREEN_WIDTH],
    #[serde(
        default = "default_scanline_bg_sources",
        with = "serde_big_array::BigArray"
    )]
    current_scanline_bg_sources: [Option<PpuBgFetcherSource>; SCREEN_WIDTH],
    #[serde(with = "serde_big_array::BigArray")]
    current_scanline_dmg_bg_forced_white: [bool; SCREEN_WIDTH],
    framebuffer: Vec<u8>,
    #[serde(default = "default_framebuffer_rgb555")]
    framebuffer_rgb555: Vec<u16>,
    framebuffer_layer_sources: Vec<PpuFramebufferLayerSource>,
    framebuffer_bgwin_colors: Vec<u8>,
    framebuffer_bgwin_forced_white: Vec<bool>,
    framebuffer_bgwin_panel_shades: Vec<u8>,
    framebuffer_backdrop_panel_shades: Vec<u8>,
    framebuffer_bgwin_layer_sources: Vec<PpuFramebufferLayerSource>,
    #[serde(default)]
    cgb_row_clock: Option<CgbPanelRowClock>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct CgbPixelLayers {
    bg_attrs: Option<CgbBgTileAttributes>,
    obj: ObjPixel,
}

/// Row selector of the CGB panel while it runs out of step with the PPU, from an LCD disable to the frame in which both meet again.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct CgbPanelRowClock {
    row: u8,
    row_dots: u16,
    /// Dots until the panel ends its frame, or `0` once it has.
    dots_to_frame_end: u32,
    /// Whether the panel stands on its first row until the PPU starts a frame.
    waits_for_frame: bool,
    /// Whether an LCD disable also moves the panel to its next row.
    disable_advances_row: bool,
    /// Pixels that the PPU has output and the panel has not copied yet, as a panel shade and a color.
    row_pixels: Vec<(u8, u16)>,
}

const fn default_scanline_bg_sources() -> [Option<PpuBgFetcherSource>; SCREEN_WIDTH] {
    [None; SCREEN_WIDTH]
}

impl Default for PpuPanelState {
    fn default() -> Self {
        Self {
            visible_output: PpuVisibleOutputState::ForcedBlank,
            recent_visible_pixel_line_dots: [0; PALETTE_WRITE_LEAD_DOTS],
            recent_cgb_pixel_layers: [None; CGB_LCDC_PIXEL_LEAD_DOTS],
            current_scanline_pixels: [0; SCREEN_WIDTH],
            current_scanline_bg_pixels: [0; SCREEN_WIDTH],
            current_scanline_mixed_pixels: [MixedPixel::background(0); SCREEN_WIDTH],
            current_scanline_bg_sources: [None; SCREEN_WIDTH],
            current_scanline_dmg_bg_forced_white: [false; SCREEN_WIDTH],
            framebuffer: vec![0; FRAMEBUFFER_PIXELS],
            framebuffer_rgb555: vec![RGB555_WHITE; FRAMEBUFFER_PIXELS],
            framebuffer_layer_sources: vec![
                PpuFramebufferLayerSource::Backdrop;
                FRAMEBUFFER_PIXELS
            ],
            framebuffer_bgwin_colors: vec![0; FRAMEBUFFER_PIXELS],
            framebuffer_bgwin_forced_white: vec![false; FRAMEBUFFER_PIXELS],
            framebuffer_bgwin_panel_shades: vec![0; FRAMEBUFFER_PIXELS],
            framebuffer_backdrop_panel_shades: vec![0; FRAMEBUFFER_PIXELS],
            framebuffer_bgwin_layer_sources: vec![
                PpuFramebufferLayerSource::Backdrop;
                FRAMEBUFFER_PIXELS
            ],
            cgb_row_clock: None,
        }
    }
}

fn default_framebuffer_rgb555() -> Vec<u16> {
    vec![RGB555_WHITE; FRAMEBUFFER_PIXELS]
}

impl PpuPanelState {
    fn dynamic_payload_bytes(&self) -> usize {
        self.framebuffer
            .len()
            .saturating_add(
                self.framebuffer_rgb555
                    .len()
                    .saturating_mul(mem::size_of::<u16>()),
            )
            .saturating_add(
                self.framebuffer_layer_sources
                    .len()
                    .saturating_mul(mem::size_of::<PpuFramebufferLayerSource>()),
            )
            .saturating_add(self.framebuffer_bgwin_colors.len())
            .saturating_add(self.framebuffer_bgwin_forced_white.len())
            .saturating_add(self.framebuffer_bgwin_panel_shades.len())
            .saturating_add(self.framebuffer_backdrop_panel_shades.len())
            .saturating_add(
                self.framebuffer_bgwin_layer_sources
                    .len()
                    .saturating_mul(mem::size_of::<PpuFramebufferLayerSource>()),
            )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PpuScanlineLengthCacheEntry {
    restart_phase: PpuLcdRestartPhase,
    ly: u8,
    value: u16,
}

#[derive(Debug, Default)]
struct PpuModeTimingCache {
    scanline_length: Cell<Option<PpuScanlineLengthCacheEntry>>,
}

impl Clone for PpuModeTimingCache {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl PartialEq for PpuModeTimingCache {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

impl Eq for PpuModeTimingCache {}

#[doc(hidden)]
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PpuRuntimeState {
    visible_registers: PpuVisibleRegisters,
    pipeline_registers: PpuVisibleRegisters,
    stat_state: StatState,
    pending_interrupts: u8,
    pending_interrupts_hidden_from_cpu_if: u8,
    /// CGB-family requests on their way to `IF`: the first set arrives on the next dot and the second one a dot later.
    interrupts_awaiting_dots: [u8; 2],
    blank_frame_active: bool,
    system_stop_active: bool,
    /// `STOP` caught a CGB PPU outside mode `3`, so the PPU reads every palette color as black until the CPU wakes.
    cgb_stop_blocks_palettes: bool,
    oam_corruption_controller: OamCorruptionController,
    mode2_scan_state: Mode2ScanState,
    window_state: WindowState,
    bg_pipeline_state: BgPipelineState,
    obj_pipeline_state: ObjPipelineState,
    panel: PpuPanelState,
    #[serde(skip, default)]
    mode_timing_cache: PpuModeTimingCache,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct PpuRuntimeSaveState {
    visible_registers: PpuVisibleRegisters,
    pipeline_registers: PpuVisibleRegisters,
    stat_state: StatState,
    pending_interrupts: u8,
    #[serde(default)]
    pending_interrupts_hidden_from_cpu_if: u8,
    #[serde(default)]
    interrupts_awaiting_dots: [u8; 2],
    blank_frame_active: bool,
    system_stop_active: bool,
    #[serde(default)]
    cgb_stop_blocks_palettes: bool,
    oam_corruption_controller: OamCorruptionController,
    mode2_scan_state: Mode2ScanState,
    window_state: WindowState,
    bg_pipeline_state: BgPipelineState,
    obj_pipeline_state: ObjPipelineState,
    panel: PpuPanelState,
}

impl PpuRuntimeState {
    fn capture_save_state(&self) -> PpuRuntimeSaveState {
        PpuRuntimeSaveState {
            visible_registers: self.visible_registers,
            pipeline_registers: self.pipeline_registers,
            stat_state: self.stat_state.clone(),
            pending_interrupts: self.pending_interrupts,
            pending_interrupts_hidden_from_cpu_if: self.pending_interrupts_hidden_from_cpu_if,
            interrupts_awaiting_dots: self.interrupts_awaiting_dots,
            blank_frame_active: self.blank_frame_active,
            system_stop_active: self.system_stop_active,
            cgb_stop_blocks_palettes: self.cgb_stop_blocks_palettes,
            oam_corruption_controller: self.oam_corruption_controller,
            mode2_scan_state: self.mode2_scan_state.clone(),
            window_state: self.window_state.clone(),
            bg_pipeline_state: self.bg_pipeline_state.clone(),
            obj_pipeline_state: self.obj_pipeline_state.clone(),
            panel: self.panel.clone(),
        }
    }

    fn restore_save_state(&mut self, state: &PpuRuntimeSaveState) {
        self.visible_registers = state.visible_registers;
        self.pipeline_registers = state.pipeline_registers;
        self.stat_state = state.stat_state.clone();
        self.pending_interrupts = state.pending_interrupts;
        self.pending_interrupts_hidden_from_cpu_if = state.pending_interrupts_hidden_from_cpu_if;
        self.interrupts_awaiting_dots = state.interrupts_awaiting_dots;
        self.blank_frame_active = state.blank_frame_active;
        self.system_stop_active = state.system_stop_active;
        self.cgb_stop_blocks_palettes = state.cgb_stop_blocks_palettes;
        self.oam_corruption_controller = state.oam_corruption_controller;
        self.mode2_scan_state = state.mode2_scan_state.clone();
        self.window_state = state.window_state.clone();
        self.bg_pipeline_state = state.bg_pipeline_state.clone();
        self.obj_pipeline_state = state.obj_pipeline_state.clone();
        self.panel = state.panel.clone();
        self.mode_timing_cache = PpuModeTimingCache::default();
    }
}

impl Default for PpuRuntimeState {
    fn default() -> Self {
        Self {
            visible_registers: PpuVisibleRegisters::default(),
            pipeline_registers: PpuVisibleRegisters::default(),
            stat_state: StatState::default(),
            pending_interrupts: 0,
            pending_interrupts_hidden_from_cpu_if: 0,
            interrupts_awaiting_dots: [0; 2],
            blank_frame_active: false,
            system_stop_active: false,
            cgb_stop_blocks_palettes: false,
            oam_corruption_controller: OamCorruptionController,
            mode2_scan_state: Mode2ScanState::default(),
            window_state: WindowState::default(),
            bg_pipeline_state: BgPipelineState::default(),
            obj_pipeline_state: ObjPipelineState::default(),
            panel: PpuPanelState::default(),
            mode_timing_cache: PpuModeTimingCache::default(),
        }
    }
}

impl Deref for PpuRuntimeState {
    type Target = PpuPanelState;

    fn deref(&self) -> &Self::Target {
        &self.panel
    }
}

impl DerefMut for PpuRuntimeState {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.panel
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Ppu {
    console_model: ConsoleModel,
    hardware_revision: HardwareRevision,
    #[serde(default)]
    operating_mode: OperatingMode,
    #[serde(default)]
    cgb_obj_priority_mode: CgbObjPriorityMode,
    #[serde(default)]
    cgb_opri_latch: u8,
    status: PpuStatus,
    lcdc: u8,
    stat_interrupt_enable: u8,
    lcd_state: PpuLcdState,
    lcd_enable_pending_delay_tcycles: u8,
    scy: u8,
    scx: u8,
    ly: u8,
    line_dot: u16,
    lcd_restart_phase: PpuLcdRestartPhase,
    lyc: u8,
    bgp: u8,
    obp0: Option<u8>,
    obp1: Option<u8>,
    wy: u8,
    wx: u8,
    cgb_palettes: CgbPaletteState,
    obj_palette_read_policy: DmgObjPaletteReadPolicy,
    runtime: PpuRuntimeState,
    #[serde(default)]
    vram_bus_use: PpuVramBusUse,
}

/// Dots on which a fetcher holds the VRAM bus. A VRAM DMA byte that meets one is lost.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
struct PpuVramBusUse {
    on_this_dot: bool,
    on_next_dot: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PpuSaveState {
    console_model: ConsoleModel,
    #[serde(default)]
    operating_mode: OperatingMode,
    #[serde(default)]
    cgb_obj_priority_mode: CgbObjPriorityMode,
    #[serde(default)]
    cgb_opri_latch: u8,
    status: PpuStatus,
    lcdc: u8,
    stat_interrupt_enable: u8,
    lcd_state: PpuLcdState,
    lcd_enable_pending_delay_tcycles: u8,
    scy: u8,
    scx: u8,
    ly: u8,
    line_dot: u16,
    lcd_restart_phase: PpuLcdRestartPhase,
    lyc: u8,
    bgp: u8,
    obp0: Option<u8>,
    obp1: Option<u8>,
    wy: u8,
    wx: u8,
    #[serde(default)]
    cgb_palettes: CgbPaletteState,
    obj_palette_read_policy: DmgObjPaletteReadPolicy,
    runtime: PpuRuntimeSaveState,
    #[serde(default)]
    vram_bus_use: PpuVramBusUse,
}

impl PpuSaveState {
    pub(crate) fn dynamic_payload_bytes(&self) -> usize {
        self.runtime.dynamic_payload_bytes()
    }
}

impl PpuRuntimeSaveState {
    fn dynamic_payload_bytes(&self) -> usize {
        self.bg_pipeline_state
            .dynamic_payload_bytes()
            .saturating_add(self.obj_pipeline_state.dynamic_payload_bytes())
            .saturating_add(self.panel.dynamic_payload_bytes())
    }
}

impl Ppu {
    pub(crate) fn capture_save_state(&self) -> PpuSaveState {
        PpuSaveState {
            console_model: self.console_model,
            operating_mode: self.operating_mode,
            cgb_obj_priority_mode: self.cgb_obj_priority_mode,
            cgb_opri_latch: self.cgb_opri_latch,
            status: self.status,
            lcdc: self.lcdc,
            stat_interrupt_enable: self.stat_interrupt_enable,
            lcd_state: self.lcd_state,
            lcd_enable_pending_delay_tcycles: self.lcd_enable_pending_delay_tcycles,
            scy: self.scy,
            scx: self.scx,
            ly: self.ly,
            line_dot: self.line_dot,
            lcd_restart_phase: self.lcd_restart_phase,
            lyc: self.lyc,
            bgp: self.bgp,
            obp0: self.obp0,
            obp1: self.obp1,
            wy: self.wy,
            wx: self.wx,
            cgb_palettes: self.cgb_palettes.clone(),
            obj_palette_read_policy: self.obj_palette_read_policy,
            runtime: self.runtime.capture_save_state(),
            vram_bus_use: self.vram_bus_use,
        }
    }

    pub(crate) fn restore_save_state(&mut self, state: &PpuSaveState) {
        self.console_model = state.console_model;
        self.operating_mode = normalize_saved_ppu_operating_mode(
            state.console_model,
            state.operating_mode,
            state.cgb_obj_priority_mode,
        );
        self.cgb_obj_priority_mode = state.cgb_obj_priority_mode;
        self.cgb_opri_latch = state.cgb_opri_latch & 0x01;
        self.status = state.status;
        self.lcdc = state.lcdc;
        self.stat_interrupt_enable = state.stat_interrupt_enable;
        self.lcd_state = state.lcd_state;
        self.lcd_enable_pending_delay_tcycles = state.lcd_enable_pending_delay_tcycles;
        self.scy = state.scy;
        self.scx = state.scx;
        self.ly = state.ly;
        self.line_dot = state.line_dot;
        self.lcd_restart_phase = state.lcd_restart_phase;
        self.lyc = state.lyc;
        self.bgp = state.bgp;
        self.obp0 = state.obp0;
        self.obp1 = state.obp1;
        self.wy = state.wy;
        self.wx = state.wx;
        self.cgb_palettes = state.cgb_palettes.clone();
        self.obj_palette_read_policy = state.obj_palette_read_policy;
        self.runtime.restore_save_state(&state.runtime);
        self.vram_bus_use = state.vram_bus_use;
    }
}

impl Deref for Ppu {
    type Target = PpuRuntimeState;

    fn deref(&self) -> &Self::Target {
        &self.runtime
    }
}

impl DerefMut for Ppu {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.runtime
    }
}

#[cfg(test)]
mod tests;
