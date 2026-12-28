use crate::model::ConsoleModel;
use crate::scheduler::InterruptSource;

mod alu;
mod announced_write;
mod api;
mod bus;
mod cycle;
mod decode;
mod execute;
mod interrupt_control;
mod prefetch;
mod registers;
mod state;
mod trace;

pub(crate) use announced_write::CpuAnnouncedWrite;
#[cfg(test)]
use decode::{
    AluOperation, ConditionCode, DecodedOpcode, DirectAddressSource, Register8, Register8Operand,
    Register16, StackRegister16, decode_absolute_jump_condition, decode_alu_operation,
    decode_call_condition, decode_hl_update_direction, decode_register8_operand, decode_register16,
    decode_relative_jump_condition, decode_return_condition, decode_stack_register16,
};
use decode::{CbInstructionKind, CpuInstructionKind, InstructionExecutionGroup};
use trace::CpuTraceBusActivity;

const LAST_MACHINE_CYCLE_T: u8 = 3;
const DMG_HALT_WAKE_SAMPLE_T_CYCLE: u8 = 1;
const CGB_HALT_WAKE_SAMPLE_T_CYCLE: u8 = 0;
/// First idle T-cycles of `HALT` that do not follow the ordinary wake grid. `HALT` reads the next opcode in them, and then a DMG-family CPU misses one wake sample.
const DMG_HALT_ENTRY_T_CYCLES: u8 = DMG_HALT_OPCODE_READ_T_CYCLES + DMG_HALT_MISSED_SAMPLE_T_CYCLES;
const CGB_HALT_ENTRY_T_CYCLES: u8 = 4;
/// T-cycles in which a new request still finds the opcode read of `HALT`, as AGE `halt-m0-interrupt` measures.
const DMG_HALT_OPCODE_READ_T_CYCLES: u8 = 3;
/// T-cycles between that opcode read and the wake sample that the DMG family misses (Gambatte `late_m0int_halt_m0stat_scx3_2b`, `late_m0irq_halt_m0stat_scx3_2b`).
const DMG_HALT_MISSED_SAMPLE_T_CYCLES: u8 = 2;

const FLAG_Z: u8 = 0x80;
const FLAG_N: u8 = 0x40;
const FLAG_H: u8 = 0x20;
const FLAG_C: u8 = 0x10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) enum CpuBusOperation {
    Read { address: u16 },
    Write { address: u16, value: u8 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) enum CpuExternalOperation {
    Bus(CpuBusOperation),
    PendingInterruptMask,
    InterruptEnableMask,
    StopWakeLineAsserted,
    CgbSpeedSwitchPrepared,
    /// The `IF` requests that a dispatch sees when it selects its vector.
    DispatchInterruptFlags,
    /// Clears the `IF` bit of the interrupt that a dispatch takes, when it commits the vector.
    CompleteInterruptAcknowledge {
        source: InterruptSource,
    },
}

type CpuExternalCallback<'a> = dyn FnMut(CpuExternalOperation) -> Option<u8> + 'a;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum CpuStatus {
    Ready,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum CpuAddressEventKind {
    Read,
    Write,
    IncDec,
    ReadWithIncDec,
    WriteWithIncDec,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum CpuAddressUpdateDirection {
    Increment,
    Decrement,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum CpuBusAccessKind {
    OpcodeFetch,
    OperandRead,
    DataRead,
    DataWrite,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct CpuBusActivitySnapshot {
    pub kind: CpuBusAccessKind,
    pub address: u16,
    pub value: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct CpuAddressEvent {
    pub kind: CpuAddressEventKind,
    pub access_address: Option<u16>,
    pub idu_address: Option<u16>,
    pub update_direction: Option<CpuAddressUpdateDirection>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct CpuStartupState {
    pub a: u8,
    pub f: u8,
    pub b: u8,
    pub c: u8,
    pub d: u8,
    pub e: u8,
    pub h: u8,
    pub l: u8,
    pub sp: u16,
    pub pc: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct CpuRegisters {
    pub a: u8,
    pub f: u8,
    pub b: u8,
    pub c: u8,
    pub d: u8,
    pub e: u8,
    pub h: u8,
    pub l: u8,
    pub sp: u16,
    pub pc: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum CpuExecutionState {
    FetchOpcode {
        t_cycle: u8,
    },
    Execute {
        step: u8,
        t_cycle: u8,
    },
    ServiceInterrupt {
        source: InterruptSource,
        step: u8,
        t_cycle: u8,
    },
    ServiceStopWakeBuggedInterrupt {
        step: u8,
        t_cycle: u8,
    },
    SpeedSwitchPause {
        remaining_t_cycles: u32,
    },
    DiagnosticTrap {
        trap: CpuDiagnosticTrap,
    },
    Halted,
    ZombieStopped,
    Stopped,
}

impl CpuExecutionState {
    /// Whether the CPU is in `STOP`, with or without the PPU still running behind it.
    pub const fn is_stopped(self) -> bool {
        matches!(self, Self::Stopped | Self::ZombieStopped)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum CpuDiagnosticTrap {
    InvalidOpcode { opcode: u8, address: u16 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum StopEntryResolution {
    CompleteOnCurrentMachineCycle,
    EnterStoppedAfterPaddingFetch,
    EnterZombieStopped,
    EnterHaltAfterPaddingFetch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
struct InFlightInstruction {
    opcode: Option<u8>,
    kind: Option<CpuInstructionKind>,
    execution_group: Option<InstructionExecutionGroup>,
    cb_instruction_kind: Option<CbInstructionKind>,
    operand8_latch: u8,
    operand16_latch: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
enum ImeState {
    #[default]
    Disabled,
    DisabledPendingEnable {
        instructions_remaining: u8,
    },
    Enabled,
    EnabledPendingEnable {
        instructions_remaining: u8,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct HaltRequestContext {
    ime_enabled: bool,
    /// Whether an interrupt that `HALT` finds pending returns to the `HALT` opcode instead of the one after it.
    #[serde(alias = "had_pending_ei")]
    returns_to_opcode: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
enum HaltControlState {
    #[default]
    Idle,
    PendingRequest(HaltRequestContext),
    HaltBugPending,
}

/// An opcode that the CPU already read but has not executed yet, because VRAM DMA took the bus or the CPU slept in between.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct CpuPrefetchedOpcode {
    opcode: u8,
    /// Whether the CPU executes it on wake before it takes any interrupt. Otherwise an interrupt discards it.
    committed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CpuCore {
    console_model: ConsoleModel,
    status: CpuStatus,
    startup_state: CpuStartupState,
    registers: CpuRegisters,
    execution_state: CpuExecutionState,
    in_flight: InFlightInstruction,
    ime_state: ImeState,
    halt_control: HaltControlState,
    #[serde(default)]
    halt_idle_t_cycle: u8,
    #[serde(default)]
    halt_bug_window_t_cycles: u8,
    #[serde(default)]
    halt_returns_to_opcode: bool,
    #[serde(default)]
    late_halt_bug_fetch: bool,
    /// `IE` as an interrupt dispatch read it after the upper-byte `PC` push.
    #[serde(default)]
    dispatch_interrupt_enable: Option<u8>,
    #[serde(default)]
    prefetched_opcode: Option<CpuPrefetchedOpcode>,
    last_bus_activity: Option<CpuTraceBusActivity>,
    last_address_event: Option<CpuAddressEvent>,
    stop_div_reset_requested: bool,
    cgb_speed_switch_requested: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CpuSaveState {
    console_model: ConsoleModel,
    status: CpuStatus,
    startup_state: CpuStartupState,
    registers: CpuRegisters,
    execution_state: CpuExecutionState,
    in_flight: InFlightInstruction,
    ime_state: ImeState,
    halt_control: HaltControlState,
    #[serde(default)]
    halt_idle_t_cycle: u8,
    #[serde(default)]
    halt_bug_window_t_cycles: u8,
    #[serde(default)]
    halt_returns_to_opcode: bool,
    #[serde(default)]
    late_halt_bug_fetch: bool,
    /// `IE` as an interrupt dispatch read it after the upper-byte `PC` push.
    #[serde(default)]
    dispatch_interrupt_enable: Option<u8>,
    #[serde(default)]
    prefetched_opcode: Option<CpuPrefetchedOpcode>,
    last_bus_activity: Option<CpuTraceBusActivity>,
    last_address_event: Option<CpuAddressEvent>,
    stop_div_reset_requested: bool,
    cgb_speed_switch_requested: bool,
}

impl CpuSaveState {
    pub(crate) const fn dynamic_payload_bytes(&self) -> usize {
        0
    }
}

impl CpuCore {
    pub(crate) fn capture_save_state(&self) -> CpuSaveState {
        CpuSaveState {
            console_model: self.console_model,
            status: self.status,
            startup_state: self.startup_state,
            registers: self.registers,
            execution_state: self.execution_state,
            in_flight: self.in_flight,
            ime_state: self.ime_state,
            halt_control: self.halt_control,
            halt_idle_t_cycle: self.halt_idle_t_cycle,
            halt_bug_window_t_cycles: self.halt_bug_window_t_cycles,
            halt_returns_to_opcode: self.halt_returns_to_opcode,
            late_halt_bug_fetch: self.late_halt_bug_fetch,
            dispatch_interrupt_enable: self.dispatch_interrupt_enable,
            prefetched_opcode: self.prefetched_opcode,
            last_bus_activity: self.last_bus_activity,
            last_address_event: self.last_address_event,
            stop_div_reset_requested: self.stop_div_reset_requested,
            cgb_speed_switch_requested: self.cgb_speed_switch_requested,
        }
    }

    pub(crate) fn restore_save_state(&mut self, state: &CpuSaveState) {
        self.console_model = state.console_model;
        self.status = state.status;
        self.startup_state = state.startup_state;
        self.registers = state.registers;
        self.execution_state = state.execution_state;
        self.in_flight = state.in_flight;
        self.ime_state = state.ime_state;
        self.halt_control = state.halt_control;
        self.halt_idle_t_cycle = state.halt_idle_t_cycle;
        self.halt_bug_window_t_cycles = state.halt_bug_window_t_cycles;
        self.halt_returns_to_opcode = state.halt_returns_to_opcode;
        self.late_halt_bug_fetch = state.late_halt_bug_fetch;
        self.dispatch_interrupt_enable = state.dispatch_interrupt_enable;
        self.prefetched_opcode = state.prefetched_opcode;
        self.last_bus_activity = state.last_bus_activity;
        self.last_address_event = state.last_address_event;
        self.stop_div_reset_requested = state.stop_div_reset_requested;
        self.cgb_speed_switch_requested = state.cgb_speed_switch_requested;
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CpuSnapshot {
    pub console_model: ConsoleModel,
    pub status: CpuStatus,
    pub startup_state: CpuStartupState,
    pub registers: CpuRegisters,
    pub execution_state: CpuExecutionState,
    pub current_opcode: Option<u8>,
    pub ime: bool,
    pub delayed_ime_enable: bool,
    pub last_bus_activity: Option<CpuBusActivitySnapshot>,
    pub last_address_event: Option<CpuAddressEvent>,
}

#[cfg(test)]
mod tests;
