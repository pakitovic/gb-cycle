use crate::bus::{DmaBusState, DmaMemoryRegionImpact};
use crate::model::ConsoleModel;
use crate::scheduler::CycleContext;
use crate::speed::CgbSpeedMode;

mod vram;

use vram::VramDmaRuntime;
pub(crate) use vram::{VramDmaBurstStart, VramDmaHBlankWindow, VramDmaWork};
pub use vram::{VramDmaRegisters, VramDmaState};

const OAM_DMA_DESTINATION_START: u16 = 0xFE00;
const OAM_DMA_TRANSFER_BYTES: u16 = 160;
// Mooneye's OAM-DMA start/timing ROMs require one full post-write M-cycle where
// CPU OAM fetches still work. Gambatte `oamdma/late_sp*` places the start of the
// OAM blocking window on the T-cycle that moves the first byte.
const OAM_DMA_FIRST_BYTE_DELAY_T_CYCLES: u8 = 8;
const OAM_DMA_CPU_BUS_RESTRICTION_DELAY_T_CYCLES: u8 = OAM_DMA_FIRST_BYTE_DELAY_T_CYCLES;
const OAM_DMA_T_CYCLES_PER_BYTE: u8 = 4;
const OAM_DMA_TOTAL_T_CYCLES: u16 = 648;
// OAM DMA follows a speed-switch pause four T-cycles late.
const OAM_DMA_PAUSE_REACTION_BIT: u8 = 1 << 3;
const DMG_OAM_DMA_ECHO_ALIAS_OFFSET: u16 = 0x2000;
const OAM_DMA_ECHO_SOURCE_START: u16 = 0xE000;
const CGB_OAM_DMA_UNDRIVEN_SOURCE_READ_VALUE: u8 = 0xFF;
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum DmaStatus {
    Ready,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum DmaTransferKind {
    Oam,
    Gdma,
    Hdma,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum DmaCpuImpactPolicy {
    NoCpuStallButBusRestriction,
    CpuFullyStalledUntilDone,
    CpuStalledPerBlock,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum DmaTransferFamily {
    FullBurst,
    BlockWindowed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum DmaAdvanceCondition {
    EveryTCycle,
    HBlank,
    ExternalGate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct DmaTransferTiming {
    total_t_cycles: u16,
    first_byte_delay_t_cycles: u8,
    cpu_bus_restriction_delay_t_cycles: u8,
    t_cycles_per_byte: u8,
}

impl DmaTransferTiming {
    pub const fn total_t_cycles(self) -> u16 {
        self.total_t_cycles
    }

    pub const fn first_byte_delay_t_cycles(self) -> u8 {
        self.first_byte_delay_t_cycles
    }

    pub const fn cpu_bus_restriction_delay_t_cycles(self) -> u8 {
        self.cpu_bus_restriction_delay_t_cycles
    }

    pub const fn t_cycles_per_byte(self) -> u8 {
        self.t_cycles_per_byte
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct DmaTransfer {
    kind: DmaTransferKind,
    source_start: u16,
    destination_start: u16,
    total_bytes: u16,
    block_size: u16,
    family: DmaTransferFamily,
    timing: DmaTransferTiming,
    #[serde(default = "default_cgb_speed_mode")]
    oam_speed_mode: CgbSpeedMode,
    cpu_impact_policy: DmaCpuImpactPolicy,
    memory_region_impact: DmaMemoryRegionImpact,
    advance_condition: DmaAdvanceCondition,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
struct DmaTransferSpec {
    kind: DmaTransferKind,
    source_start: u16,
    destination_start: u16,
    total_bytes: u16,
    block_size: u16,
    family: DmaTransferFamily,
    timing: DmaTransferTiming,
    oam_speed_mode: CgbSpeedMode,
    cpu_impact_policy: DmaCpuImpactPolicy,
    memory_region_impact: DmaMemoryRegionImpact,
    advance_condition: DmaAdvanceCondition,
}

const fn default_cgb_speed_mode() -> CgbSpeedMode {
    CgbSpeedMode::Normal
}

impl DmaTransfer {
    const fn from_spec(spec: DmaTransferSpec) -> Self {
        Self {
            kind: spec.kind,
            source_start: spec.source_start,
            destination_start: spec.destination_start,
            total_bytes: spec.total_bytes,
            block_size: spec.block_size,
            family: spec.family,
            timing: spec.timing,
            oam_speed_mode: spec.oam_speed_mode,
            cpu_impact_policy: spec.cpu_impact_policy,
            memory_region_impact: spec.memory_region_impact,
            advance_condition: spec.advance_condition,
        }
    }

    #[cfg(test)]
    const fn oam(source_page: u8) -> Self {
        Self::oam_for_speed(source_page, CgbSpeedMode::Normal)
    }

    const fn oam_for_speed(source_page: u8, speed_mode: CgbSpeedMode) -> Self {
        Self::from_spec(DmaTransferSpec {
            kind: DmaTransferKind::Oam,
            source_start: (source_page as u16) << 8,
            destination_start: OAM_DMA_DESTINATION_START,
            total_bytes: OAM_DMA_TRANSFER_BYTES,
            block_size: 1,
            family: DmaTransferFamily::FullBurst,
            timing: DmaTransferTiming {
                total_t_cycles: OAM_DMA_TOTAL_T_CYCLES,
                first_byte_delay_t_cycles: OAM_DMA_FIRST_BYTE_DELAY_T_CYCLES,
                cpu_bus_restriction_delay_t_cycles: OAM_DMA_CPU_BUS_RESTRICTION_DELAY_T_CYCLES,
                t_cycles_per_byte: OAM_DMA_T_CYCLES_PER_BYTE,
            },
            oam_speed_mode: speed_mode,
            cpu_impact_policy: DmaCpuImpactPolicy::NoCpuStallButBusRestriction,
            memory_region_impact: DmaMemoryRegionImpact::Oam,
            advance_condition: DmaAdvanceCondition::EveryTCycle,
        })
    }

    pub const fn kind(self) -> DmaTransferKind {
        self.kind
    }

    pub const fn source_start(self) -> u16 {
        self.source_start
    }

    const fn with_oam_source_page(mut self, source_page: u8) -> Self {
        self.source_start = (source_page as u16) << 8;
        self
    }

    pub const fn source_end_inclusive(self) -> u16 {
        self.source_start + self.total_bytes - 1
    }

    pub const fn destination_start(self) -> u16 {
        self.destination_start
    }

    pub const fn destination_end_inclusive(self) -> u16 {
        self.destination_start + self.total_bytes - 1
    }

    pub const fn total_bytes(self) -> u16 {
        self.total_bytes
    }

    pub const fn block_size(self) -> u16 {
        self.block_size
    }

    pub const fn total_blocks(self) -> u16 {
        self.total_bytes.div_ceil(self.block_size)
    }

    pub const fn family(self) -> DmaTransferFamily {
        self.family
    }

    pub const fn source_address_for_byte(self, byte_index: u16) -> u16 {
        match self.kind {
            DmaTransferKind::Oam => normalize_oam_source_address(self.source_start + byte_index),
            DmaTransferKind::Gdma | DmaTransferKind::Hdma => self.source_start + byte_index,
        }
    }

    pub const fn destination_address_for_byte(self, byte_index: u16) -> u16 {
        self.destination_start + byte_index
    }

    pub const fn timing(self) -> DmaTransferTiming {
        self.timing
    }

    pub const fn oam_speed_mode(self) -> CgbSpeedMode {
        self.oam_speed_mode
    }

    pub const fn lcd_domain_duration_dots(self) -> u16 {
        match (self.kind, self.oam_speed_mode) {
            (
                DmaTransferKind::Oam | DmaTransferKind::Gdma | DmaTransferKind::Hdma,
                CgbSpeedMode::Double,
            ) => self.timing.total_t_cycles().div_ceil(2),
            _ => self.timing.total_t_cycles(),
        }
    }

    /// CGB-family OAM DMA drives no memory for source pages `E0-FF`.
    const fn oam_source_is_undriven(self, console_model: ConsoleModel) -> bool {
        matches!(self.kind, DmaTransferKind::Oam)
            && console_model.is_cgb_family()
            && self.source_start >= OAM_DMA_ECHO_SOURCE_START
    }

    const fn source_bus(self) -> DmaSourceBus {
        match self.source_address_for_byte(0) {
            0x8000..=0x9FFF => DmaSourceBus::VideoRam,
            0xC000..=0xFDFF => DmaSourceBus::WorkRam,
            _ => DmaSourceBus::External,
        }
    }

    pub const fn cpu_impact_policy(self) -> DmaCpuImpactPolicy {
        self.cpu_impact_policy
    }

    pub const fn memory_region_impact(self) -> DmaMemoryRegionImpact {
        self.memory_region_impact
    }

    pub const fn advance_condition(self) -> DmaAdvanceCondition {
        self.advance_condition
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct DmaTransferProgress {
    transfer: DmaTransfer,
    elapsed_t_cycles: u16,
}

impl DmaTransferProgress {
    const fn new(transfer: DmaTransfer) -> Self {
        Self {
            transfer,
            elapsed_t_cycles: 0,
        }
    }

    pub const fn transfer(self) -> DmaTransfer {
        self.transfer
    }

    pub const fn elapsed_t_cycles(self) -> u16 {
        self.elapsed_t_cycles
    }

    pub const fn first_byte_delay_remaining_t_cycles(self) -> u8 {
        let first_byte_delay_t_cycles = self.transfer.timing().first_byte_delay_t_cycles() as u16;

        if self.elapsed_t_cycles >= first_byte_delay_t_cycles {
            0
        } else {
            (first_byte_delay_t_cycles - self.elapsed_t_cycles) as u8
        }
    }

    pub const fn cpu_bus_restriction_delay_remaining_t_cycles(self) -> u8 {
        let cpu_bus_restriction_delay_t_cycles =
            self.transfer.timing().cpu_bus_restriction_delay_t_cycles() as u16;

        if self.elapsed_t_cycles >= cpu_bus_restriction_delay_t_cycles {
            0
        } else {
            (cpu_bus_restriction_delay_t_cycles - self.elapsed_t_cycles) as u8
        }
    }

    pub const fn is_cpu_bus_restriction_active(self) -> bool {
        self.elapsed_t_cycles >= self.transfer.timing().cpu_bus_restriction_delay_t_cycles() as u16
    }

    const fn with_oam_source_page(mut self, source_page: u8) -> Self {
        self.transfer = self.transfer.with_oam_source_page(source_page);
        self
    }

    pub const fn completed_bytes(self) -> u16 {
        let first_byte_delay_t_cycles = self.transfer.timing().first_byte_delay_t_cycles() as u16;

        if self.elapsed_t_cycles < first_byte_delay_t_cycles {
            0
        } else {
            let completed_bytes = 1
                + (self.elapsed_t_cycles - first_byte_delay_t_cycles)
                    / self.transfer.timing().t_cycles_per_byte as u16;
            if completed_bytes > self.transfer.total_bytes() {
                self.transfer.total_bytes()
            } else {
                completed_bytes
            }
        }
    }

    pub const fn remaining_bytes(self) -> u16 {
        self.transfer.total_bytes() - self.completed_bytes()
    }

    pub const fn completed_blocks(self) -> u16 {
        self.completed_bytes() / self.transfer.block_size()
    }

    pub const fn remaining_blocks(self) -> u16 {
        self.transfer.total_blocks() - self.completed_blocks()
    }

    pub const fn byte_phase_t_cycles(self) -> u8 {
        let first_byte_delay_t_cycles = self.transfer.timing().first_byte_delay_t_cycles() as u16;

        if self.elapsed_t_cycles < first_byte_delay_t_cycles {
            self.elapsed_t_cycles as u8
        } else {
            ((self.elapsed_t_cycles - first_byte_delay_t_cycles)
                % self.transfer.timing().t_cycles_per_byte as u16) as u8
        }
    }

    pub const fn is_complete(self) -> bool {
        self.elapsed_t_cycles >= self.transfer.timing().total_t_cycles()
    }

    const fn ends_oam_m_cycle(self) -> bool {
        self.elapsed_t_cycles
            .is_multiple_of(OAM_DMA_T_CYCLES_PER_BYTE as u16)
    }

    /// Returns to the start of the M-cycle whose last T-cycle comes next.
    const fn rewind_oam_m_cycle(self) -> Self {
        Self {
            transfer: self.transfer,
            elapsed_t_cycles: self.elapsed_t_cycles + 1 - OAM_DMA_T_CYCLES_PER_BYTE as u16,
        }
    }

    fn advance_one_t_cycle(self) -> Self {
        Self {
            transfer: self.transfer,
            elapsed_t_cycles: self.elapsed_t_cycles.saturating_add(1),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
enum DmaSourceBus {
    External,
    VideoRam,
    WorkRam,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub enum DmaTransferState {
    #[default]
    Idle,
    Starting(DmaTransferProgress),
    Active(DmaTransferProgress),
    Completed(DmaTransferProgress),
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub enum DmaTransferLifecycle {
    #[default]
    Idle,
    Starting,
    Active,
    Completed,
    Cancelled,
}

impl DmaTransferState {
    pub const fn current_transfer(self) -> Option<DmaTransfer> {
        match self.progress() {
            Some(progress) => Some(progress.transfer()),
            None => None,
        }
    }

    const fn with_oam_source_page(self, source_page: u8) -> Self {
        match self {
            Self::Idle => Self::Idle,
            Self::Starting(progress) => Self::Starting(progress.with_oam_source_page(source_page)),
            Self::Active(progress) => Self::Active(progress.with_oam_source_page(source_page)),
            Self::Completed(progress) => Self::Completed(progress),
        }
    }

    pub const fn progress(self) -> Option<DmaTransferProgress> {
        match self {
            Self::Idle => None,
            Self::Starting(progress) | Self::Active(progress) | Self::Completed(progress) => {
                Some(progress)
            }
        }
    }

    const fn with_progress(self, progress: DmaTransferProgress) -> Self {
        match self {
            Self::Idle => Self::Idle,
            Self::Starting(_) => Self::Starting(progress),
            Self::Active(_) => Self::Active(progress),
            Self::Completed(_) => Self::Completed(progress),
        }
    }

    /// Progress of an OAM DMA that still has T-cycles to run.
    const fn oam_progress(self) -> Option<DmaTransferProgress> {
        match self {
            Self::Starting(progress) | Self::Active(progress)
                if matches!(progress.transfer().kind(), DmaTransferKind::Oam) =>
            {
                Some(progress)
            }
            _ => None,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Idle => "Idle",
            Self::Starting(_) => "Starting",
            Self::Active(_) => "Active",
            Self::Completed(_) => "Completed",
        }
    }

    pub const fn lifecycle(self) -> DmaTransferLifecycle {
        match self {
            Self::Idle => DmaTransferLifecycle::Idle,
            Self::Starting(_) => DmaTransferLifecycle::Starting,
            Self::Active(_) => DmaTransferLifecycle::Active,
            Self::Completed(_) => DmaTransferLifecycle::Completed,
        }
    }

    pub const fn is_in_flight(self) -> bool {
        matches!(self, Self::Starting(_) | Self::Active(_))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct DmaTransferStatusView {
    lifecycle: DmaTransferLifecycle,
    transfer: Option<DmaTransfer>,
    progress: Option<DmaTransferProgress>,
    bus_state: DmaBusState,
}

impl DmaTransferStatusView {
    const fn new(
        lifecycle: DmaTransferLifecycle,
        transfer: Option<DmaTransfer>,
        progress: Option<DmaTransferProgress>,
        bus_state: DmaBusState,
    ) -> Self {
        Self {
            lifecycle,
            transfer,
            progress,
            bus_state,
        }
    }

    pub const fn lifecycle(self) -> DmaTransferLifecycle {
        self.lifecycle
    }

    pub const fn transfer(self) -> Option<DmaTransfer> {
        self.transfer
    }

    pub const fn progress(self) -> Option<DmaTransferProgress> {
        self.progress
    }

    pub const fn bus_state(self) -> DmaBusState {
        self.bus_state
    }

    pub const fn is_in_flight(self) -> bool {
        matches!(
            self.lifecycle,
            DmaTransferLifecycle::Starting | DmaTransferLifecycle::Active
        )
    }
}

/// State of the CPU clock, which also drives OAM DMA.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DmaCpuClock {
    Running,
    Halted,
    SpeedSwitchPause,
}

/// Bytes that both DMA units move on one T-cycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct DmaTickWork {
    pub(crate) oam: Option<DmaTransferWork>,
    pub(crate) vram: Option<VramDmaWork>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct DmaTransferWork {
    transfer: DmaTransfer,
    byte_index: u16,
    source_undriven: bool,
}

impl DmaTransferWork {
    const fn new(transfer: DmaTransfer, byte_index: u16, source_undriven: bool) -> Self {
        Self {
            transfer,
            byte_index,
            source_undriven,
        }
    }

    #[cfg(test)]
    pub(crate) const fn transfer(self) -> DmaTransfer {
        self.transfer
    }

    #[cfg(test)]
    pub(crate) const fn byte_index(self) -> u16 {
        self.byte_index
    }

    pub(crate) const fn source_address(self) -> u16 {
        self.transfer.source_address_for_byte(self.byte_index)
    }

    pub(crate) const fn source_read_value_override(self) -> Option<u8> {
        if self.source_undriven {
            Some(CGB_OAM_DMA_UNDRIVEN_SOURCE_READ_VALUE)
        } else {
            None
        }
    }

    pub(crate) const fn destination_address(self) -> u16 {
        self.transfer.destination_address_for_byte(self.byte_index)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct DmaStartupState {
    pub source_page_latch: u8,
    pub vram_dma_registers: VramDmaRegisters,
}

/// Follows the CPU clock that drives OAM DMA, which stops in `HALT` and in a speed-switch pause. The transfer reacts late at both ends; see `docs/hardware/DMA.md`.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub(crate) struct OamDmaClockGate {
    /// Whether the CPU was halted at the end of the last M-cycle and of the one before.
    halted_m_cycles: [bool; 2],
    /// Speed-switch pause of the last T-cycles, newest in bit `0`. A pause can end off the M-cycle grid that the transfer used before it, so it counts T-cycles.
    paused_t_cycles: u8,
}

impl OamDmaClockGate {
    const fn hold_for_speed_switch_pause(&mut self, paused: bool) -> bool {
        let hold = self.paused_t_cycles & OAM_DMA_PAUSE_REACTION_BIT != 0;
        self.paused_t_cycles = self.paused_t_cycles << 1 | paused as u8;
        hold
    }

    /// Whether the current M-cycle repeats because the CPU is halted.
    const fn holds_m_cycle_for_halt(&self) -> bool {
        self.halted_m_cycles[0] && self.halted_m_cycles[1]
    }

    /// Called on the last T-cycle of an M-cycle. When it returns `true`, the M-cycle moves no byte and repeats.
    const fn hold_m_cycle_for_halt(&mut self, halted: bool) -> bool {
        let hold = self.holds_m_cycle_for_halt();
        self.halted_m_cycles = [halted, self.halted_m_cycles[0]];
        hold
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DmaController {
    console_model: ConsoleModel,
    status: DmaStatus,
    source_page_latch: u8,
    transfer_state: DmaTransferState,
    pending_restart: Option<DmaTransferProgress>,
    #[serde(default)]
    oam_clock_gate: OamDmaClockGate,
    #[serde(default)]
    vram_dma_registers: VramDmaRegisters,
    #[serde(default)]
    vram_dma_state: VramDmaState,
    #[serde(default)]
    vram_dma_last_served_window: VramDmaHBlankWindow,
    #[serde(default)]
    vram_dma_runtime: VramDmaRuntime,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DmaSaveState {
    console_model: ConsoleModel,
    status: DmaStatus,
    source_page_latch: u8,
    transfer_state: DmaTransferState,
    pending_restart: Option<DmaTransferProgress>,
    #[serde(default)]
    oam_clock_gate: OamDmaClockGate,
    #[serde(default)]
    vram_dma_registers: VramDmaRegisters,
    #[serde(default)]
    vram_dma_state: VramDmaState,
    #[serde(default)]
    vram_dma_last_served_window: VramDmaHBlankWindow,
    #[serde(default)]
    vram_dma_runtime: VramDmaRuntime,
}

impl DmaSaveState {
    pub(crate) const fn dynamic_payload_bytes(&self) -> usize {
        0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DmaSnapshot {
    pub console_model: ConsoleModel,
    pub status: DmaStatus,
    pub source_page_latch: u8,
    pub transfer_state: DmaTransferState,
    pub pending_restart: Option<DmaTransferProgress>,
    #[serde(default)]
    pub(crate) oam_clock_gate: OamDmaClockGate,
    #[serde(default)]
    pub vram_dma_registers: VramDmaRegisters,
    #[serde(default)]
    pub vram_dma_state: VramDmaState,
    #[serde(default)]
    pub(crate) vram_dma_last_served_window: VramDmaHBlankWindow,
    #[serde(default)]
    pub(crate) vram_dma_runtime: VramDmaRuntime,
}

impl DmaController {
    pub fn new(console_model: ConsoleModel) -> Self {
        Self {
            console_model,
            status: DmaStatus::Ready,
            source_page_latch: 0,
            transfer_state: DmaTransferState::Idle,
            pending_restart: None,
            oam_clock_gate: OamDmaClockGate::default(),
            vram_dma_registers: VramDmaRegisters::default(),
            vram_dma_state: VramDmaState::default(),
            vram_dma_last_served_window: VramDmaHBlankWindow::default(),
            vram_dma_runtime: VramDmaRuntime::default(),
        }
    }

    pub fn console_model(&self) -> ConsoleModel {
        self.console_model
    }

    pub fn status(&self) -> DmaStatus {
        self.status
    }

    pub(crate) fn capture_save_state(&self) -> DmaSaveState {
        DmaSaveState {
            console_model: self.console_model,
            status: self.status,
            source_page_latch: self.source_page_latch,
            transfer_state: self.transfer_state,
            pending_restart: self.pending_restart,
            oam_clock_gate: self.oam_clock_gate,
            vram_dma_registers: self.vram_dma_registers,
            vram_dma_state: self.vram_dma_state,
            vram_dma_last_served_window: self.vram_dma_last_served_window,
            vram_dma_runtime: self.vram_dma_runtime,
        }
    }

    pub(crate) fn restore_save_state(&mut self, state: &DmaSaveState) {
        self.console_model = state.console_model;
        self.status = state.status;
        self.source_page_latch = state.source_page_latch;
        // Older save states ran VRAM DMA through this state too.
        self.transfer_state = match state.transfer_state.current_transfer() {
            Some(transfer) if !matches!(transfer.kind(), DmaTransferKind::Oam) => {
                DmaTransferState::Idle
            }
            _ => state.transfer_state,
        };
        self.pending_restart = state.pending_restart;
        self.oam_clock_gate = state.oam_clock_gate;
        self.vram_dma_registers = state.vram_dma_registers;
        self.vram_dma_state = state.vram_dma_state;
        self.vram_dma_last_served_window = state.vram_dma_last_served_window;
        self.vram_dma_runtime = state.vram_dma_runtime;
    }

    pub fn source_page_latch(&self) -> u8 {
        self.source_page_latch
    }

    pub fn transfer_state(&self) -> DmaTransferState {
        self.transfer_state
    }

    pub fn current_transfer(&self) -> Option<DmaTransfer> {
        self.transfer_state.current_transfer()
    }

    pub fn transfer_progress(&self) -> Option<DmaTransferProgress> {
        self.transfer_state.progress()
    }

    pub fn transfer_lifecycle(&self) -> DmaTransferLifecycle {
        self.transfer_state.lifecycle()
    }

    pub fn has_in_flight_transfer(&self) -> bool {
        self.transfer_state.is_in_flight()
    }

    pub(crate) fn requires_t_cycle_tick(&self) -> bool {
        self.transfer_state.is_in_flight()
            || self.pending_restart.is_some()
            || self.vram_dma_burst_active()
    }

    pub fn transfer_status(&self) -> DmaTransferStatusView {
        DmaTransferStatusView::new(
            self.transfer_lifecycle(),
            self.current_transfer(),
            self.transfer_progress(),
            self.bus_state(),
        )
    }

    /// Bus restrictions of the running transfer. A VRAM DMA burst stops the CPU, so it hides an OAM DMA that runs at the same time.
    pub fn bus_state(&self) -> DmaBusState {
        if self.vram_dma_burst_active() {
            DmaBusState::video_bus_blocked(Some(DmaMemoryRegionImpact::Vram))
        } else {
            self.oam_bus_state()
        }
    }

    pub(crate) fn oam_bus_state(&self) -> DmaBusState {
        match self.transfer_state {
            DmaTransferState::Idle | DmaTransferState::Completed(_) => DmaBusState::unrestricted(),
            DmaTransferState::Starting(progress) | DmaTransferState::Active(progress)
                if !progress.is_cpu_bus_restriction_active() =>
            {
                DmaBusState::unrestricted()
            }
            DmaTransferState::Starting(progress) | DmaTransferState::Active(progress) => {
                let cpu_conflict_source_address = (progress.completed_bytes() > 0).then(|| {
                    progress
                        .transfer()
                        .source_address_for_byte(progress.completed_bytes() - 1)
                });

                let source_bus = if progress
                    .transfer()
                    .oam_source_is_undriven(self.console_model)
                {
                    DmaSourceBus::External
                } else {
                    progress.transfer().source_bus()
                };

                match source_bus {
                    DmaSourceBus::External if self.console_model.is_cgb_family() => {
                        DmaBusState::external_bus_only_blocked(Some(
                            progress.transfer().memory_region_impact(),
                        ))
                        .with_cpu_conflict_source_address(cpu_conflict_source_address)
                    }
                    DmaSourceBus::External => DmaBusState::external_bus_blocked(Some(
                        progress.transfer().memory_region_impact(),
                    ))
                    .with_cpu_conflict_source_address(cpu_conflict_source_address),
                    DmaSourceBus::VideoRam => DmaBusState::video_bus_blocked(Some(
                        progress.transfer().memory_region_impact(),
                    ))
                    .with_cpu_conflict_source_address(cpu_conflict_source_address),
                    DmaSourceBus::WorkRam if self.console_model.is_cgb_family() => {
                        DmaBusState::wram_bus_blocked(Some(
                            progress.transfer().memory_region_impact(),
                        ))
                        .with_cpu_conflict_source_address(cpu_conflict_source_address)
                    }
                    DmaSourceBus::WorkRam => DmaBusState::external_bus_blocked(Some(
                        progress.transfer().memory_region_impact(),
                    ))
                    .with_cpu_conflict_source_address(cpu_conflict_source_address),
                }
            }
        }
    }

    pub fn read_ff46(&self) -> u8 {
        self.source_page_latch
    }

    pub fn write_ff46(&mut self, value: u8) {
        self.write_ff46_for_speed(value, CgbSpeedMode::Normal);
    }

    pub(crate) fn write_ff46_for_speed(&mut self, value: u8, speed_mode: CgbSpeedMode) {
        self.source_page_latch = value;
        let speed_mode = if self.console_model.is_cgb_family() {
            speed_mode
        } else {
            CgbSpeedMode::Normal
        };
        let restarted_transfer =
            DmaTransferProgress::new(DmaTransfer::oam_for_speed(value, speed_mode));

        if self.transfer_state.is_in_flight() {
            // `FF46` supplies the upper source address byte directly, so the
            // running transfer switches page while its restart is pending.
            self.transfer_state = self.transfer_state.with_oam_source_page(value);
            self.pending_restart = Some(restarted_transfer);
        } else {
            self.transfer_state = DmaTransferState::Starting(restarted_transfer);
            self.pending_restart = None;
        }
    }

    pub fn apply_startup_state(&mut self, startup_state: DmaStartupState) {
        self.source_page_latch = startup_state.source_page_latch;
        self.transfer_state = DmaTransferState::Idle;
        self.pending_restart = None;
        self.oam_clock_gate = OamDmaClockGate::default();
        self.vram_dma_registers = startup_state.vram_dma_registers;
        self.vram_dma_state = VramDmaState::default();
        self.vram_dma_last_served_window = VramDmaHBlankWindow::default();
        self.vram_dma_runtime = VramDmaRuntime::default();
    }

    pub fn snapshot(&self) -> DmaSnapshot {
        DmaSnapshot {
            console_model: self.console_model,
            status: self.status,
            source_page_latch: self.source_page_latch,
            transfer_state: self.transfer_state,
            pending_restart: self.pending_restart,
            oam_clock_gate: self.oam_clock_gate,
            vram_dma_registers: self.vram_dma_registers,
            vram_dma_state: self.vram_dma_state,
            vram_dma_last_served_window: self.vram_dma_last_served_window,
            vram_dma_runtime: self.vram_dma_runtime,
        }
    }

    pub fn scheduler_trace_message(&self, context: &CycleContext) -> String {
        let published_bus_state = self.bus_state();

        match self.transfer_state {
            DmaTransferState::Idle => format!(
                "t_cycle={} phase={} console_model={:?} status={:?} transfer_state={} cpu_access_policy={:?} active_region={:?}",
                context.t_cycle().get(),
                context.phase(),
                self.console_model,
                self.status,
                self.transfer_state.label(),
                published_bus_state.cpu_access_policy(),
                published_bus_state.active_region(),
            ),
            DmaTransferState::Starting(progress)
            | DmaTransferState::Active(progress)
            | DmaTransferState::Completed(progress) => format!(
                "t_cycle={} phase={} console_model={:?} status={:?} transfer_state={} transfer_kind={:?} transfer_family={:?} block_size={} advance_condition={:?} oam_speed_mode={:?} lcd_domain_duration_dots={} first_byte_delay_t_cycles={} first_byte_delay_remaining_t_cycles={} cpu_bus_restriction_delay_t_cycles={} cpu_bus_restriction_delay_remaining_t_cycles={} cpu_bus_restriction_active={} elapsed_t_cycles={} completed_bytes={} remaining_bytes={} completed_blocks={} remaining_blocks={} byte_phase_t_cycles={} total_t_cycles={} cpu_access_policy={:?} active_region={:?}",
                context.t_cycle().get(),
                context.phase(),
                self.console_model,
                self.status,
                self.transfer_state.label(),
                progress.transfer().kind(),
                progress.transfer().family(),
                progress.transfer().block_size(),
                progress.transfer().advance_condition(),
                progress.transfer().oam_speed_mode(),
                progress.transfer().lcd_domain_duration_dots(),
                progress.transfer().timing().first_byte_delay_t_cycles(),
                progress.first_byte_delay_remaining_t_cycles(),
                progress
                    .transfer()
                    .timing()
                    .cpu_bus_restriction_delay_t_cycles(),
                progress.cpu_bus_restriction_delay_remaining_t_cycles(),
                progress.is_cpu_bus_restriction_active(),
                progress.elapsed_t_cycles(),
                progress.completed_bytes(),
                progress.remaining_bytes(),
                progress.completed_blocks(),
                progress.remaining_blocks(),
                progress.byte_phase_t_cycles(),
                progress.transfer().timing().total_t_cycles(),
                published_bus_state.cpu_access_policy(),
                published_bus_state.active_region(),
            ),
        }
    }

    #[cfg(test)]
    pub(crate) fn tick_t_cycle(&mut self, context: &mut CycleContext) -> Option<DmaTransferWork> {
        let _ = context;
        self.tick_t_cycle_with_cpu_clock(DmaCpuClock::Running).oam
    }

    pub(crate) fn tick_t_cycle_with_cpu_clock(&mut self, cpu_clock: DmaCpuClock) -> DmaTickWork {
        DmaTickWork {
            vram: self.tick_vram_dma_burst(),
            oam: self.tick_oam_transfer(cpu_clock),
        }
    }

    fn tick_oam_transfer(&mut self, cpu_clock: DmaCpuClock) -> Option<DmaTransferWork> {
        let held_work = self.oam_work_held_by_halt();
        let work = if self.hold_oam_transfer(cpu_clock) {
            None
        } else {
            self.advance_oam_transfer()
        };

        match (held_work, self.oam_work_held_by_halt()) {
            (_, Some(_)) => None,
            (Some(resumed_work), None) => Some(resumed_work),
            (None, None) => work,
        }
    }

    fn advance_oam_transfer(&mut self) -> Option<DmaTransferWork> {
        if let Some(pending_restart) = self.pending_restart {
            let advanced_restart = pending_restart.advance_one_t_cycle();

            if !advanced_restart.is_cpu_bus_restriction_active() {
                self.pending_restart = Some(advanced_restart);
            } else {
                self.pending_restart = None;
                self.transfer_state = DmaTransferState::Active(advanced_restart);
                return self.transfer_work_for_current_t_cycle(
                    DmaTransferState::Starting(pending_restart),
                    self.transfer_state,
                );
            }
        }

        let previous_state = self.transfer_state;

        self.transfer_state = match self.transfer_state {
            DmaTransferState::Idle => DmaTransferState::Idle,
            DmaTransferState::Completed(progress) => DmaTransferState::Completed(progress),
            DmaTransferState::Starting(progress) => {
                let advanced_progress = progress.advance_one_t_cycle();

                if advanced_progress.is_cpu_bus_restriction_active() {
                    DmaTransferState::Active(advanced_progress)
                } else {
                    DmaTransferState::Starting(advanced_progress)
                }
            }
            DmaTransferState::Active(progress) => {
                let advanced_progress = progress.advance_one_t_cycle();

                if advanced_progress.is_complete() {
                    DmaTransferState::Completed(advanced_progress)
                } else {
                    DmaTransferState::Active(advanced_progress)
                }
            }
        };

        self.transfer_work_for_current_t_cycle(previous_state, self.transfer_state)
    }

    /// Stops a running OAM DMA while the CPU clock is stopped. Returns whether this T-cycle moves nothing.
    fn hold_oam_transfer(&mut self, cpu_clock: DmaCpuClock) -> bool {
        let running = self.transfer_state.oam_progress();
        let Some(grid) = self.pending_restart.or(running) else {
            self.oam_clock_gate = OamDmaClockGate::default();
            return false;
        };

        if self
            .oam_clock_gate
            .hold_for_speed_switch_pause(cpu_clock == DmaCpuClock::SpeedSwitchPause)
        {
            return true;
        }
        if !grid.advance_one_t_cycle().ends_oam_m_cycle()
            || !self
                .oam_clock_gate
                .hold_m_cycle_for_halt(cpu_clock == DmaCpuClock::Halted)
        {
            return false;
        }

        self.pending_restart = self
            .pending_restart
            .map(DmaTransferProgress::rewind_oam_m_cycle);
        if let Some(progress) = running {
            self.transfer_state = self
                .transfer_state
                .with_progress(progress.rewind_oam_m_cycle());
        }
        true
    }

    /// The byte that `HALT` caught in the middle of its copy. OAM keeps the old byte until the transfer resumes, and the PPU reads both at once.
    ///
    /// Only the CPU of the MGB is known to do this, and the Game Boy Light has the same one. The other models finish the copy first.
    pub(crate) fn oam_work_held_by_halt(&self) -> Option<DmaTransferWork> {
        (matches!(
            self.console_model,
            ConsoleModel::GameBoyPocket | ConsoleModel::GameBoyLight
        ) && self.oam_clock_gate.holds_m_cycle_for_halt())
        .then(|| self.last_oam_work())
        .flatten()
    }

    /// The byte that the running transfer moved last.
    fn last_oam_work(&self) -> Option<DmaTransferWork> {
        let progress = self.transfer_state.oam_progress()?;
        let byte_index = progress.completed_bytes().checked_sub(1)?;
        Some(DmaTransferWork::new(
            progress.transfer(),
            byte_index,
            progress
                .transfer()
                .oam_source_is_undriven(self.console_model),
        ))
    }

    fn transfer_work_for_current_t_cycle(
        &self,
        previous_state: DmaTransferState,
        current_state: DmaTransferState,
    ) -> Option<DmaTransferWork> {
        let previous_progress = previous_state.progress()?;
        let current_progress = current_state.progress()?;
        let previous_completed_bytes = previous_progress.completed_bytes();
        let current_completed_bytes = current_progress.completed_bytes();

        if current_completed_bytes <= previous_completed_bytes {
            return None;
        }

        Some(DmaTransferWork::new(
            current_progress.transfer(),
            current_completed_bytes - 1,
            current_progress
                .transfer()
                .oam_source_is_undriven(self.console_model),
        ))
    }
}

const fn normalize_oam_source_address(address: u16) -> u16 {
    if address >= OAM_DMA_ECHO_SOURCE_START {
        address - DMG_OAM_DMA_ECHO_ALIAS_OFFSET
    } else {
        address
    }
}

#[cfg(test)]
mod tests;
