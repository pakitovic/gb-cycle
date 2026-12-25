//! CGB VRAM DMA (`FF51`-`FF55`). See `docs/hardware/DMA.md`.

use crate::ppu::{PpuAccessMode, PpuBusState};
use crate::speed::CgbSpeedMode;

use super::DmaController;

pub(super) const VRAM_DMA_BLOCK_BYTES: u16 = 0x10;
const HDMA5_TRANSFER_LENGTH_MASK: u8 = 0x7F;
const HDMA5_MODE_BIT: u8 = 0x80;
const HDMA5_INACTIVE_READ_BIT: u8 = 0x80;
/// T-cycles that every burst stops the CPU for on top of its copy.
const VRAM_DMA_BUS_HANDOVER_T_CYCLES: u16 = 4;
/// The HBlank check of an `HDMA5` write looks at the next CPU M-cycle.
const HDMA5_WRITE_WINDOW_CHECK_T_CYCLES: u8 = 4;
const OPEN_CARTRIDGE_BUS_VALUE: u8 = 0xFF;
/// CPU T-cycles until the pull-ups of the cartridge bus replace the last ROM byte.
const CARTRIDGE_BUS_DECAY_NORMAL_SPEED_T_CYCLES: u16 = 8;
/// The burst samples an undriven source this many T-cycles into the byte slot.
const UNDRIVEN_SOURCE_SAMPLE_T_CYCLES: u16 = 4;
/// Dots from the start of mode 0 to the T-cycle whose end shows the HBlank to the DMA. Fitted to the Gambatte `dma` ROMs.
const HBLANK_WINDOW_NORMAL_SPEED_DELAY_DOTS: u16 = 3;
const HBLANK_WINDOW_DOUBLE_SPEED_DELAY_DOTS: u16 = 2;
/// Dot of the next line from which the DMA no longer sees the HBlank. At double speed the HBlank closes with its own line (Gambatte `hdma_late_enable_ds_lcdoffset1_2`).
const HBLANK_WINDOW_NORMAL_SPEED_CLOSE_DOT: u16 = 1;
const HBLANK_WINDOW_DOUBLE_SPEED_CLOSE_DOT: u16 = 0;

/// Live source and destination counters. Writes to `HDMA1`-`HDMA4` change them even while an HBlank DMA is active, and every copied block advances them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct VramDmaRegisters {
    source_high: u8,
    source_low: u8,
    destination_high: u8,
    destination_low: u8,
}

impl Default for VramDmaRegisters {
    fn default() -> Self {
        Self {
            source_high: 0xFF,
            source_low: 0xF0,
            destination_high: 0x1F,
            destination_low: 0xF0,
        }
    }
}

impl VramDmaRegisters {
    /// Counters that every CGB and AGB boot ROM leaves behind its last logo transfer.
    pub(crate) const CGB_BOOT_HANDOFF: Self = Self {
        source_high: 0xD4,
        source_low: 0x30,
        destination_high: 0x99,
        destination_low: 0xD0,
    };

    pub const fn source_start(self) -> u16 {
        u16::from_be_bytes([self.source_high, self.source_low])
    }

    /// VRAM address of the next byte. The upper three bits of the counter do not reach VRAM.
    pub const fn destination_start(self) -> u16 {
        vram_address(self.destination_counter())
    }

    /// All sixteen destination bits. A transfer ends when this counter overflows, not when it leaves VRAM.
    const fn destination_counter(self) -> u16 {
        u16::from_be_bytes([self.destination_high, self.destination_low])
    }

    const fn advanced_by(self, bytes: u16) -> Self {
        let [source_high, source_low] = self.source_start().wrapping_add(bytes).to_be_bytes();
        let [destination_high, destination_low] =
            self.destination_counter().wrapping_add(bytes).to_be_bytes();
        Self {
            source_high,
            source_low,
            destination_high,
            destination_low,
        }
    }
}

const fn vram_address(destination_counter: u16) -> u16 {
    0x8000 | (destination_counter & 0x1FFF)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum VramDmaState {
    // Older save states have their own variants for general-purpose DMA.
    #[serde(alias = "GeneralPurposeActive", alias = "GeneralPurposeComplete")]
    Inactive {
        #[serde(default = "completed_hdma5_read_low")]
        hdma5_read_low: u8,
    },
    HBlankActive {
        remaining_blocks: u16,
    },
}

const fn completed_hdma5_read_low() -> u8 {
    HDMA5_TRANSFER_LENGTH_MASK
}

impl Default for VramDmaState {
    fn default() -> Self {
        Self::Inactive {
            hdma5_read_low: completed_hdma5_read_low(),
        }
    }
}

impl VramDmaState {
    pub const fn is_hblank_active(self) -> bool {
        matches!(self, Self::HBlankActive { .. })
    }

    const fn read_hdma5(self) -> u8 {
        match self {
            Self::Inactive { hdma5_read_low } => HDMA5_INACTIVE_READ_BIT | hdma5_read_low,
            Self::HBlankActive { remaining_blocks } => remaining_blocks.saturating_sub(1) as u8,
        }
    }
}

/// HBlank period that the HBlank DMA sees. Each new one requests one block.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub(crate) enum VramDmaHBlankWindow {
    #[default]
    None,
    /// Mode 0 of a disabled LCD. It lasts until the first mode 3 after the LCD is enabled.
    LcdDisabled,
    VisibleHBlank {
        ly: u8,
    },
}

impl VramDmaHBlankWindow {
    pub(crate) fn at_dot(
        ppu: PpuBusState,
        ly: u8,
        line_dot: u16,
        mode0_start_dot: u16,
        speed_mode: CgbSpeedMode,
        lcd_restart_first_line: bool,
    ) -> Self {
        let startup_mode0 = lcd_restart_first_line
            && line_dot < mode0_start_dot
            && matches!(ppu.mode(), PpuAccessMode::HBlank);
        if !ppu.is_lcd_enabled() || startup_mode0 {
            return Self::LcdDisabled;
        }
        let (opening_delay, close_dot) = match speed_mode {
            CgbSpeedMode::Normal => (
                HBLANK_WINDOW_NORMAL_SPEED_DELAY_DOTS,
                HBLANK_WINDOW_NORMAL_SPEED_CLOSE_DOT,
            ),
            CgbSpeedMode::Double => (
                HBLANK_WINDOW_DOUBLE_SPEED_DELAY_DOTS,
                HBLANK_WINDOW_DOUBLE_SPEED_CLOSE_DOT,
            ),
        };
        let hblank_ly = if line_dot < close_dot {
            ly.checked_sub(1)
        } else if line_dot >= mode0_start_dot + opening_delay
            && !matches!(ppu.mode(), PpuAccessMode::Drawing)
        {
            Some(ly)
        } else {
            None
        };
        match hblank_ly {
            Some(ly) if ly < 144 => Self::VisibleHBlank { ly },
            _ => Self::None,
        }
    }

    const fn is_open(self) -> bool {
        !matches!(self, Self::None)
    }

    /// Whether mode 0 starts here after `previous`. Disabling the LCD inside an HBlank only extends it.
    fn opens_after(self, previous: Self) -> bool {
        match self {
            Self::None => false,
            Self::LcdDisabled => !previous.is_open(),
            Self::VisibleHBlank { .. } => self != previous,
        }
    }
}

/// A transfer that waits for the CPU to give up the bus.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
enum VramDmaRequest {
    GeneralPurpose { blocks: u16 },
    HBlankBlock,
}

/// What the HBlank DMA remembers while the CPU sleeps in `HALT` or in a speed-switch pause.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
enum VramDmaCpuSleep {
    #[default]
    Awake,
    /// The CPU fell asleep outside HBlank, so waking up inside one requests a block.
    EnteredOutsideHBlank,
    EnteredInsideHBlank,
    /// A request arrived too late to run before the CPU slept. It runs on wake.
    RequestHeld,
}

/// What the CPU does when a burst starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) enum VramDmaBurstStart {
    /// The CPU just read an opcode, or an interrupt dispatch discarded that read.
    OpcodeFetch,
    /// The CPU just woke with an opcode that it read before it slept, so it would spend no fetch M-cycle. The burst overlaps the M-cycle that the wake takes instead of the one that returns the bus.
    HeldSinceSleep,
    /// A speed-switch pause, not the burst, stops the CPU.
    SpeedSwitchPause,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
struct VramDmaBurst {
    elapsed_t_cycles: u16,
    total_bytes: u16,
    t_cycles_per_byte: u8,
    kind: VramDmaRequest,
    start: VramDmaBurstStart,
    /// Whether the PPU held the VRAM bus since the current byte slot began.
    #[serde(default)]
    ppu_in_byte_slot: bool,
    /// Last ROM byte on the cartridge bus and the elapsed T-cycle that put it there.
    cartridge_bus: Option<(u8, u16)>,
}

impl VramDmaBurst {
    const fn total_t_cycles(self) -> u16 {
        self.total_bytes * self.t_cycles_per_byte as u16 + VRAM_DMA_BUS_HANDOVER_T_CYCLES
    }

    const fn copy_start(self) -> u16 {
        match self.start {
            VramDmaBurstStart::HeldSinceSleep => VRAM_DMA_BUS_HANDOVER_T_CYCLES,
            VramDmaBurstStart::OpcodeFetch | VramDmaBurstStart::SpeedSwitchPause => 0,
        }
    }

    /// Whether the last byte lands after this T-cycle.
    const fn copies_later(self) -> bool {
        self.elapsed_t_cycles < self.copy_start() + self.total_bytes * self.t_cycles_per_byte as u16
    }

    /// The byte that the current T-cycle writes.
    const fn byte_due(self) -> Option<u16> {
        let t_cycles_per_byte = self.t_cycles_per_byte as u16;
        let copy_t_cycles = self.elapsed_t_cycles.saturating_sub(self.copy_start());
        if copy_t_cycles == 0 || !copy_t_cycles.is_multiple_of(t_cycles_per_byte) {
            return None;
        }
        let byte_index = copy_t_cycles / t_cycles_per_byte - 1;
        if byte_index < self.total_bytes {
            Some(byte_index)
        } else {
            None
        }
    }

    /// Whether the current T-cycle is the first one of a byte.
    const fn byte_slot_begins(self) -> bool {
        self.elapsed_t_cycles % self.t_cycles_per_byte as u16 == 1
    }

    const fn byte_slot_start(self, byte_index: u16) -> u16 {
        self.copy_start() + byte_index * self.t_cycles_per_byte as u16
    }

    fn undriven_source_value(self, byte_index: u16) -> u8 {
        let decay = CARTRIDGE_BUS_DECAY_NORMAL_SPEED_T_CYCLES * self.t_cycles_per_byte as u16 / 2;
        let sampled_at = self.byte_slot_start(byte_index) + UNDRIVEN_SOURCE_SAMPLE_T_CYCLES;
        match self.cartridge_bus {
            Some((value, driven_at)) if sampled_at - driven_at < decay => value,
            _ => OPEN_CARTRIDGE_BUS_VALUE,
        }
    }
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub(crate) struct VramDmaRuntime {
    request: Option<VramDmaRequest>,
    burst: Option<VramDmaBurst>,
    cpu_sleep: VramDmaCpuSleep,
    /// Whether this T-cycle copied a byte. The copy clears an HBlank request that arrives with it.
    copied_byte: bool,
    /// T-cycles until the HBlank check of the last `HDMA5` write.
    window_check_delay: u8,
}

/// One byte of a VRAM DMA burst.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct VramDmaWork {
    source_address: u16,
    destination_address: u16,
    undriven_source_value: Option<u8>,
}

impl VramDmaWork {
    pub(crate) const fn source_address(self) -> u16 {
        self.source_address
    }

    pub(crate) const fn destination_address(self) -> u16 {
        self.destination_address
    }

    /// Value of a source that no memory drives. VRAM and `E000-FFFF` only return what is left on the cartridge bus.
    pub(crate) const fn undriven_source_value(self) -> Option<u8> {
        self.undriven_source_value
    }
}

impl DmaController {
    pub fn vram_dma_registers(&self) -> VramDmaRegisters {
        self.vram_dma_registers
    }

    pub fn vram_dma_state(&self) -> VramDmaState {
        self.vram_dma_state
    }

    pub fn read_hdma5(&self) -> u8 {
        self.vram_dma_state.read_hdma5()
    }

    pub fn write_hdma1(&mut self, value: u8) {
        self.vram_dma_registers.source_high = value;
    }

    pub fn write_hdma2(&mut self, value: u8) {
        self.vram_dma_registers.source_low = value & 0xF0;
    }

    pub fn write_hdma3(&mut self, value: u8) {
        self.vram_dma_registers.destination_high = value;
    }

    pub fn write_hdma4(&mut self, value: u8) {
        self.vram_dma_registers.destination_low = value & 0xF0;
    }

    pub fn write_hdma5(&mut self, value: u8) {
        let length_low = value & HDMA5_TRANSFER_LENGTH_MASK;
        let blocks = u16::from(length_low) + 1;
        let hblank_mode = value & HDMA5_MODE_BIT != 0;

        match (self.vram_dma_state.is_hblank_active(), hblank_mode) {
            // Stopping keeps a block that was already requested.
            (true, false) => {
                self.vram_dma_state = VramDmaState::Inactive {
                    hdma5_read_low: length_low,
                };
            }
            (true, true) => {
                self.vram_dma_state = VramDmaState::HBlankActive {
                    remaining_blocks: blocks,
                };
            }
            (false, true) => {
                self.vram_dma_state = VramDmaState::HBlankActive {
                    remaining_blocks: blocks,
                };
                self.vram_dma_last_served_window = VramDmaHBlankWindow::None;
                self.vram_dma_runtime.window_check_delay = HDMA5_WRITE_WINDOW_CHECK_T_CYCLES;
            }
            (false, false) => {
                self.vram_dma_state = VramDmaState::Inactive {
                    hdma5_read_low: length_low,
                };
                self.vram_dma_runtime.request = Some(VramDmaRequest::GeneralPurpose { blocks });
            }
        }
    }

    /// Whether the VRAM DMA has anything to follow on this T-cycle.
    #[inline]
    pub(crate) const fn vram_dma_engaged(&self) -> bool {
        self.vram_dma_state.is_hblank_active()
            || self.vram_dma_runtime.request.is_some()
            || self.vram_dma_runtime.burst.is_some()
            || self.cpu_sleep_tracked()
    }

    pub(crate) const fn vram_dma_requested(&self) -> bool {
        self.vram_dma_runtime.request.is_some()
    }

    #[inline]
    pub(crate) const fn vram_dma_burst_active(&self) -> bool {
        self.vram_dma_runtime.burst.is_some()
    }

    /// Whether a burst, and not a speed-switch pause, keeps the CPU off the bus.
    #[inline]
    pub(crate) const fn cpu_stall_active(&self) -> bool {
        matches!(
            self.vram_dma_runtime.burst,
            Some(VramDmaBurst {
                start: VramDmaBurstStart::OpcodeFetch | VramDmaBurstStart::HeldSinceSleep,
                ..
            })
        )
    }

    /// Whether the CPU gets the bus back on the next T-cycle.
    pub(crate) const fn cpu_stall_ends_next_t_cycle(&self) -> bool {
        match self.vram_dma_runtime.burst {
            Some(burst) => burst.elapsed_t_cycles + 1 == burst.total_t_cycles(),
            None => false,
        }
    }

    /// Follows the HBlank periods and requests a block when a new one opens. A sleeping CPU hides them.
    pub(crate) fn observe_hblank_window(&mut self, window: VramDmaHBlankWindow) {
        let runtime = &mut self.vram_dma_runtime;
        if runtime.window_check_delay > 0 {
            runtime.window_check_delay -= 1;
            if runtime.window_check_delay > 0 {
                return;
            }
        }

        let opened = window.opens_after(self.vram_dma_last_served_window);
        self.vram_dma_last_served_window = window;
        let copying = std::mem::take(&mut runtime.copied_byte)
            || runtime.burst.is_some_and(VramDmaBurst::copies_later);
        if opened
            && !copying
            && self.vram_dma_state.is_hblank_active()
            && matches!(runtime.cpu_sleep, VramDmaCpuSleep::Awake)
        {
            runtime.request = Some(VramDmaRequest::HBlankBlock);
        }
    }

    /// The CPU stops its clock. Returns whether it holds a request until the wake.
    pub(crate) fn enter_cpu_sleep(&mut self) -> bool {
        let runtime = &mut self.vram_dma_runtime;
        if runtime.request.take().is_some() {
            runtime.cpu_sleep = VramDmaCpuSleep::RequestHeld;
            return true;
        }
        runtime.cpu_sleep = if self.vram_dma_last_served_window.is_open() {
            VramDmaCpuSleep::EnteredInsideHBlank
        } else {
            VramDmaCpuSleep::EnteredOutsideHBlank
        };
        false
    }

    pub(crate) const fn cpu_sleep_tracked(&self) -> bool {
        !matches!(self.vram_dma_runtime.cpu_sleep, VramDmaCpuSleep::Awake)
    }

    pub(crate) const fn cpu_sleep_holds_request(&self) -> bool {
        matches!(
            self.vram_dma_runtime.cpu_sleep,
            VramDmaCpuSleep::RequestHeld
        )
    }

    /// The CPU clock runs again. A block that the sleep held back, or an HBlank that opened during the sleep, becomes a request.
    pub(crate) fn leave_cpu_sleep(&mut self) {
        let runtime = &mut self.vram_dma_runtime;
        let requests_block = match std::mem::take(&mut runtime.cpu_sleep) {
            VramDmaCpuSleep::RequestHeld => true,
            VramDmaCpuSleep::EnteredOutsideHBlank => {
                self.vram_dma_state.is_hblank_active() && self.vram_dma_last_served_window.is_open()
            }
            VramDmaCpuSleep::Awake | VramDmaCpuSleep::EnteredInsideHBlank => false,
        };
        if requests_block {
            runtime.request = Some(VramDmaRequest::HBlankBlock);
        }
    }

    /// Starts the requested transfer on the T-cycle that ends the current CPU M-cycle.
    ///
    /// `fetched_rom_byte` is the opcode that the CPU read on this T-cycle, if it came from ROM.
    pub(crate) fn begin_vram_dma_burst(
        &mut self,
        speed_mode: CgbSpeedMode,
        fetched_rom_byte: Option<u8>,
        start: VramDmaBurstStart,
    ) {
        let Some(kind) = self.vram_dma_runtime.request.take() else {
            return;
        };
        let requested_bytes = VRAM_DMA_BLOCK_BYTES
            * match kind {
                VramDmaRequest::GeneralPurpose { blocks } => blocks,
                VramDmaRequest::HBlankBlock => 1,
            };
        self.vram_dma_runtime.burst = Some(VramDmaBurst {
            elapsed_t_cycles: 0,
            total_bytes: match self.bytes_until_destination_overflow() {
                Some(bytes) if bytes < requested_bytes => bytes,
                _ => requested_bytes,
            },
            t_cycles_per_byte: match speed_mode {
                CgbSpeedMode::Normal => 2,
                CgbSpeedMode::Double => 4,
            },
            kind,
            start,
            ppu_in_byte_slot: false,
            cartridge_bus: fetched_rom_byte.map(|value| (value, 0)),
        });
    }

    /// `None` when the whole counter range is left.
    const fn bytes_until_destination_overflow(&self) -> Option<u16> {
        match self.vram_dma_registers.destination_counter() {
            0 => None,
            counter => Some(counter.wrapping_neg()),
        }
    }

    pub(super) fn tick_vram_dma_burst(&mut self) -> Option<VramDmaWork> {
        let burst = self.vram_dma_runtime.burst.as_mut()?;
        burst.elapsed_t_cycles += 1;
        let burst = *burst;

        let work = burst
            .byte_due()
            .map(|byte_index| self.vram_dma_work(burst, byte_index));
        self.vram_dma_runtime.copied_byte = work.is_some();
        if burst.elapsed_t_cycles >= burst.total_t_cycles() {
            self.finish_vram_dma_burst(burst);
        }
        work
    }

    /// Follows the VRAM bus during a burst. Returns whether a fetcher has held it since the current byte slot began, so the byte that ends there does not reach VRAM.
    pub(crate) fn vram_dma_loses_byte(&mut self, ppu_holds_vram_bus: bool) -> bool {
        let Some(burst) = self.vram_dma_runtime.burst.as_mut() else {
            return false;
        };
        let slot_begins = burst.byte_slot_begins();
        burst.ppu_in_byte_slot = ppu_holds_vram_bus || (burst.ppu_in_byte_slot && !slot_begins);
        burst.ppu_in_byte_slot
    }

    fn vram_dma_work(&self, burst: VramDmaBurst, byte_index: u16) -> VramDmaWork {
        let source_address = self
            .vram_dma_registers
            .source_start()
            .wrapping_add(byte_index);
        VramDmaWork {
            source_address,
            destination_address: vram_address(
                self.vram_dma_registers
                    .destination_counter()
                    .wrapping_add(byte_index),
            ),
            undriven_source_value: matches!(source_address, 0x8000..=0x9FFF | 0xE000..=0xFFFF)
                .then(|| burst.undriven_source_value(byte_index)),
        }
    }

    /// Records the ROM byte that the burst left on the cartridge bus.
    pub(crate) fn record_vram_dma_source_byte(&mut self, work: VramDmaWork, value: u8) {
        if let Some(burst) = self.vram_dma_runtime.burst.as_mut()
            && work.source_address < 0x8000
        {
            burst.cartridge_bus = Some((
                value,
                burst.elapsed_t_cycles - u16::from(burst.t_cycles_per_byte),
            ));
        }
    }

    fn finish_vram_dma_burst(&mut self, burst: VramDmaBurst) {
        self.vram_dma_runtime.burst = None;
        let overflowed = self.bytes_until_destination_overflow() == Some(burst.total_bytes);
        self.vram_dma_registers = self.vram_dma_registers.advanced_by(burst.total_bytes);

        let blocks_before = match (burst.kind, self.vram_dma_state) {
            (VramDmaRequest::GeneralPurpose { blocks }, _) => blocks,
            (VramDmaRequest::HBlankBlock, VramDmaState::HBlankActive { remaining_blocks }) => {
                remaining_blocks
            }
            (VramDmaRequest::HBlankBlock, VramDmaState::Inactive { hdma5_read_low }) => {
                u16::from(hdma5_read_low) + 1
            }
        };
        if burst.start == VramDmaBurstStart::SpeedSwitchPause {
            // The block that runs into a speed-switch pause ends the transfer and is not counted.
            self.vram_dma_state = VramDmaState::Inactive {
                hdma5_read_low: (blocks_before - 1) as u8,
            };
            return;
        }

        let remaining_blocks = blocks_before - burst.total_bytes / VRAM_DMA_BLOCK_BYTES;
        self.vram_dma_state =
            if remaining_blocks > 0 && !overflowed && self.vram_dma_state.is_hblank_active() {
                VramDmaState::HBlankActive { remaining_blocks }
            } else {
                VramDmaState::Inactive {
                    hdma5_read_low: (remaining_blocks.wrapping_sub(1) as u8)
                        & HDMA5_TRANSFER_LENGTH_MASK,
                }
            };
    }
}

#[cfg(test)]
mod tests;
