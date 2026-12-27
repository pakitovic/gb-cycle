use crate::model::{ConsoleModel, OperatingMode};
use crate::scheduler::{CycleContext, InterruptSource};

const SC_TRANSFER_REQUEST_BIT: u8 = 0x80;
const SC_UNUSED_READ_MASK: u8 = 0x7C;
const SC_CGB_HIGH_SPEED_BIT: u8 = 0x02;
const SC_CLOCK_MODE_BIT: u8 = 0x01;
/// Divider bit whose falling edge toggles the internal serial clock. The divider counts CPU T-cycles, so double speed doubles the bit rate without selecting another bit.
const SERIAL_CLOCK_DIVIDER_MASK: u16 = 1 << 7;
/// The same bit for the CGB high-speed clock (`SC.1`).
const SERIAL_HIGH_SPEED_CLOCK_DIVIDER_MASK: u16 = 1 << 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SerialStatus {
    Ready,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub enum SerialClockMode {
    #[default]
    External,
    Internal,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub enum SerialPeer {
    #[default]
    Disconnected,
    Loopback,
    StagedIncomingByte {
        byte: u8,
    },
    /// Level of the other console's `SOUT` line, as a passive cable presents it at `SIN`.
    IncomingLine {
        high: bool,
    },
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub enum SerialTransferState {
    #[default]
    Idle,
    TransferRequested {
        bits_shifted: u8,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct SerialTickTelemetry {
    pub active_t_cycles: u64,
    pub internal_ticks: u64,
    pub external_ticks: u64,
    pub external_wait_ticks: u64,
    pub shift_edges: u64,
    pub completed_bytes: u64,
    pub external_port_ticks: u64,
}

impl SerialTickTelemetry {
    pub const fn external_port_tick() -> Self {
        Self {
            external_port_ticks: 1,
            active_t_cycles: 0,
            internal_ticks: 0,
            external_ticks: 0,
            external_wait_ticks: 0,
            shift_edges: 0,
            completed_bytes: 0,
        }
    }

    pub fn accumulate(&mut self, other: Self) {
        self.active_t_cycles = self.active_t_cycles.saturating_add(other.active_t_cycles);
        self.internal_ticks = self.internal_ticks.saturating_add(other.internal_ticks);
        self.external_ticks = self.external_ticks.saturating_add(other.external_ticks);
        self.external_wait_ticks = self
            .external_wait_ticks
            .saturating_add(other.external_wait_ticks);
        self.shift_edges = self.shift_edges.saturating_add(other.shift_edges);
        self.completed_bytes = self.completed_bytes.saturating_add(other.completed_bytes);
        self.external_port_ticks = self
            .external_port_ticks
            .saturating_add(other.external_port_ticks);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct SerialStartupState {
    pub sb: u8,
    pub clock_mode: SerialClockMode,
    pub cgb_high_speed_clock: bool,
    pub transfer_state: SerialTransferState,
    pub divider: u16,
}

impl SerialStartupState {
    pub const fn from_registers(sb: u8, sc: u8) -> Self {
        Self {
            sb,
            clock_mode: if sc & SC_CLOCK_MODE_BIT != 0 {
                SerialClockMode::Internal
            } else {
                SerialClockMode::External
            },
            cgb_high_speed_clock: sc & SC_CGB_HIGH_SPEED_BIT != 0,
            transfer_state: if sc & SC_TRANSFER_REQUEST_BIT != 0 {
                SerialTransferState::TransferRequested { bits_shifted: 0 }
            } else {
                SerialTransferState::Idle
            },
            divider: 0,
        }
    }

    pub const fn with_divider(mut self, divider: u16) -> Self {
        self.divider = divider;
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Serial {
    console_model: ConsoleModel,
    operating_mode: OperatingMode,
    status: SerialStatus,
    sb: u8,
    clock_mode: SerialClockMode,
    cgb_high_speed_clock: bool,
    transfer_state: SerialTransferState,
    peer: SerialPeer,
    /// Timer divider as of the last T-cycle, kept to find its falling edges. A `DIV` write shows up here one T-cycle later, before any CPU access can observe it.
    divider: u16,
    /// Internal serial clock, inverted with respect to `SCK`: the line is low while this is high. It toggles on each falling edge of the selected divider bit, and its own falling edge shifts one bit. Only an internally clocked transfer follows it, because every `SC` write drives it low.
    internal_clock: bool,
    /// `SCK` input held low by a linked master. Software only sees it through an externally clocked transfer.
    external_clock_low: bool,
    external_clock_pulses_pending: u8,
    /// `SOUT` flip-flop. It samples `SB.7` when the shift clock falls, and drives the line whether or not a transfer is active.
    output_line: bool,
    current_outgoing_byte: u8,
    current_incoming_byte: u8,
    latest_completed_output_byte: Option<u8>,
    completed_output_bytes: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SerialSaveState {
    console_model: ConsoleModel,
    operating_mode: OperatingMode,
    status: SerialStatus,
    sb: u8,
    clock_mode: SerialClockMode,
    cgb_high_speed_clock: bool,
    transfer_state: SerialTransferState,
    peer: SerialPeer,
    #[serde(default)]
    divider: u16,
    #[serde(default)]
    internal_clock: bool,
    #[serde(default)]
    external_clock_low: bool,
    external_clock_pulses_pending: u8,
    #[serde(default)]
    output_line: bool,
    current_outgoing_byte: u8,
    current_incoming_byte: u8,
    latest_completed_output_byte: Option<u8>,
    completed_output_bytes: Vec<u8>,
}

impl SerialSaveState {
    pub(crate) fn dynamic_payload_bytes(&self) -> usize {
        self.completed_output_bytes.len()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SerialSnapshot {
    pub console_model: ConsoleModel,
    pub operating_mode: OperatingMode,
    pub status: SerialStatus,
    pub sb: u8,
    pub clock_mode: SerialClockMode,
    pub cgb_high_speed_clock: bool,
    pub transfer_state: SerialTransferState,
    pub peer: SerialPeer,
}

impl Serial {
    pub fn new(console_model: ConsoleModel) -> Self {
        Self::new_with_operating_mode(console_model, console_model.default_operating_mode())
    }

    pub fn new_with_operating_mode(
        console_model: ConsoleModel,
        operating_mode: OperatingMode,
    ) -> Self {
        Self {
            console_model,
            operating_mode,
            status: SerialStatus::Ready,
            sb: 0,
            clock_mode: SerialClockMode::External,
            cgb_high_speed_clock: false,
            transfer_state: SerialTransferState::Idle,
            peer: SerialPeer::Disconnected,
            divider: 0,
            internal_clock: false,
            external_clock_low: false,
            external_clock_pulses_pending: 0,
            output_line: false,
            current_outgoing_byte: 0,
            current_incoming_byte: 0,
            latest_completed_output_byte: None,
            completed_output_bytes: Vec::new(),
        }
    }

    pub fn console_model(&self) -> ConsoleModel {
        self.console_model
    }

    pub fn operating_mode(&self) -> OperatingMode {
        self.operating_mode
    }

    pub fn status(&self) -> SerialStatus {
        self.status
    }

    pub(crate) fn apply_operating_mode_state(&mut self, operating_mode: OperatingMode) {
        self.operating_mode = operating_mode;
        if !self.cgb_high_speed_serial_enabled() {
            self.cgb_high_speed_clock = false;
        }
    }

    pub(crate) fn capture_save_state(&self) -> SerialSaveState {
        SerialSaveState {
            console_model: self.console_model,
            operating_mode: self.operating_mode,
            status: self.status,
            sb: self.sb,
            clock_mode: self.clock_mode,
            cgb_high_speed_clock: self.cgb_high_speed_clock,
            transfer_state: self.transfer_state,
            peer: self.peer,
            divider: self.divider,
            internal_clock: self.internal_clock,
            external_clock_low: self.external_clock_low,
            external_clock_pulses_pending: self.external_clock_pulses_pending,
            output_line: self.output_line,
            current_outgoing_byte: self.current_outgoing_byte,
            current_incoming_byte: self.current_incoming_byte,
            latest_completed_output_byte: self.latest_completed_output_byte,
            completed_output_bytes: self.completed_output_bytes.clone(),
        }
    }

    pub(crate) fn restore_save_state(&mut self, state: &SerialSaveState) {
        self.console_model = state.console_model;
        self.operating_mode = state.operating_mode;
        self.status = state.status;
        self.sb = state.sb;
        self.clock_mode = state.clock_mode;
        self.cgb_high_speed_clock = state.cgb_high_speed_clock;
        self.transfer_state = state.transfer_state;
        self.peer = state.peer;
        self.divider = state.divider;
        self.internal_clock = state.internal_clock;
        self.external_clock_low = state.external_clock_low;
        self.external_clock_pulses_pending = state.external_clock_pulses_pending;
        self.output_line = state.output_line;
        self.current_outgoing_byte = state.current_outgoing_byte;
        self.current_incoming_byte = state.current_incoming_byte;
        self.latest_completed_output_byte = state.latest_completed_output_byte;
        self.completed_output_bytes = state.completed_output_bytes.clone();
    }

    pub fn clock_mode(&self) -> SerialClockMode {
        self.clock_mode
    }

    pub fn cgb_high_speed_clock(&self) -> bool {
        self.cgb_high_speed_serial_enabled() && self.cgb_high_speed_clock
    }

    pub fn transfer_state(&self) -> SerialTransferState {
        self.transfer_state
    }

    pub fn peer(&self) -> SerialPeer {
        self.peer
    }

    pub fn read_sb(&self) -> u8 {
        self.sb
    }

    pub fn write_sb(&mut self, value: u8) {
        self.sb = value;
    }

    pub fn read_sc(&self) -> u8 {
        SC_UNUSED_READ_MASK
            | self.read_sc_high_speed_bit()
            | match self.transfer_state {
                SerialTransferState::Idle => 0,
                SerialTransferState::TransferRequested { .. } => SC_TRANSFER_REQUEST_BIT,
            }
            | match self.clock_mode {
                SerialClockMode::External => 0,
                SerialClockMode::Internal => SC_CLOCK_MODE_BIT,
            }
    }

    /// Writes `SC`. Every write drives the internal clock low, so the first bit of a transfer ends on the second divider edge after it.
    ///
    /// If that ends the low half of a shift clock, the edge still shifts `SB` once, but it cannot complete the aborted transfer (DocBoy `serial_abort_sb_round2`, `serial_abort_last_bit_interrupt`). An externally clocked transfer only sees that edge when the write stops it or selects the internal clock, because `SCK` itself does not move.
    pub fn write_sc(&mut self, value: u8) {
        let stays_externally_clocked =
            value & (SC_TRANSFER_REQUEST_BIT | SC_CLOCK_MODE_BIT) == SC_TRANSFER_REQUEST_BIT;
        let ends_low_half = match self.clock_mode {
            SerialClockMode::Internal => self.internal_clock,
            SerialClockMode::External => self.external_clock_low && !stays_externally_clocked,
        };
        let starts_low_half =
            stays_externally_clocked && self.external_clock_low && !self.waits_for_external_clock();
        if ends_low_half
            && let SerialTransferState::TransferRequested { bits_shifted } = self.transfer_state
        {
            self.shift_sb(bits_shifted == 0);
        }
        self.internal_clock = false;
        if starts_low_half {
            self.latch_output_line();
        }
        self.clock_mode = if value & SC_CLOCK_MODE_BIT != 0 {
            SerialClockMode::Internal
        } else {
            SerialClockMode::External
        };
        self.cgb_high_speed_clock =
            self.cgb_high_speed_serial_enabled() && value & SC_CGB_HIGH_SPEED_BIT != 0;
        self.transfer_state = if value & SC_TRANSFER_REQUEST_BIT != 0 {
            SerialTransferState::TransferRequested { bits_shifted: 0 }
        } else {
            SerialTransferState::Idle
        };
        self.external_clock_pulses_pending = 0;
        self.current_outgoing_byte = 0;
        self.current_incoming_byte = 0;
        self.latest_completed_output_byte = None;
    }

    pub fn apply_startup_state(&mut self, startup_state: SerialStartupState) {
        self.sb = startup_state.sb;
        self.clock_mode = startup_state.clock_mode;
        self.cgb_high_speed_clock =
            self.cgb_high_speed_serial_enabled() && startup_state.cgb_high_speed_clock;
        self.transfer_state = startup_state.transfer_state;
        self.peer = SerialPeer::Disconnected;
        self.divider = startup_state.divider;
        self.internal_clock = false;
        self.external_clock_low = false;
        self.external_clock_pulses_pending = 0;
        self.output_line = false;
        self.current_outgoing_byte = 0;
        self.current_incoming_byte = 0;
        self.latest_completed_output_byte = None;
        self.completed_output_bytes.clear();
    }

    pub fn set_peer(&mut self, peer: SerialPeer) {
        self.peer = peer;
    }

    /// Level that this console drives on `SOUT`.
    pub(crate) fn output_line(&self) -> bool {
        self.output_line
    }

    /// Whether this console holds `SCK` low once the divider reaches `next_divider`. Only an internally clocked transfer drives the line low.
    pub(crate) fn drives_clock_low(&self, next_divider: u16) -> bool {
        self.has_internal_transfer() && self.internal_clock != self.divider_edge(next_divider)
    }

    pub(crate) fn has_internal_transfer(&self) -> bool {
        self.clock_mode == SerialClockMode::Internal
            && matches!(
                self.transfer_state,
                SerialTransferState::TransferRequested { .. }
            )
    }

    pub(crate) fn external_clock_low(&self) -> bool {
        self.external_clock_low
    }

    /// Pulls the `SCK` input low, which puts the next outgoing bit of an externally clocked transfer on `SOUT`.
    pub(crate) fn pull_external_clock_low(&mut self) {
        if !self.external_clock_low && self.waits_for_external_clock() {
            self.latch_output_line();
        }
        self.external_clock_low = true;
    }

    /// Returns the `SCK` input to high without clocking a transfer, for a rise that no armed transfer sees.
    pub(crate) fn release_external_clock(&mut self) {
        self.external_clock_low = false;
    }

    /// Queues one rising `SCK` edge. A peer that does not model the low half of the clock gets a whole pulse, so the outgoing bit is then latched right before the shift.
    pub fn queue_external_clock_pulse(&mut self) -> bool {
        if !self.waits_for_external_clock() {
            return false;
        }

        let previous_pending = self.external_clock_pulses_pending;
        self.external_clock_pulses_pending = self.external_clock_pulses_pending.saturating_add(1);
        self.external_clock_pulses_pending != previous_pending
    }

    pub fn take_completed_output_bytes(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.completed_output_bytes)
    }

    pub(crate) fn latest_completed_output_byte(&self) -> Option<u8> {
        self.latest_completed_output_byte
    }

    pub(crate) fn requires_full_t_cycle_tick(&self) -> bool {
        matches!(
            self.transfer_state,
            SerialTransferState::TransferRequested { .. }
        ) || self.external_clock_pulses_pending != 0
    }

    pub(crate) fn external_wait_without_pending_clock(&self) -> bool {
        self.clock_mode == SerialClockMode::External
            && matches!(
                self.transfer_state,
                SerialTransferState::TransferRequested { .. }
            )
            && self.external_clock_pulses_pending == 0
    }

    pub(crate) fn tick_external_wait_t_cycle(&mut self, divider: u16) -> SerialTickTelemetry {
        debug_assert!(self.external_wait_without_pending_clock());

        self.latest_completed_output_byte = None;
        self.divider = divider;
        SerialTickTelemetry {
            active_t_cycles: 1,
            external_ticks: 1,
            external_wait_ticks: 1,
            ..Default::default()
        }
    }

    pub(crate) fn tick_idle_t_cycle(&mut self, divider: u16) {
        self.latest_completed_output_byte = None;
        self.divider = divider;
    }

    pub fn snapshot(&self) -> SerialSnapshot {
        SerialSnapshot {
            console_model: self.console_model,
            operating_mode: self.operating_mode,
            status: self.status,
            sb: self.sb,
            clock_mode: self.clock_mode,
            cgb_high_speed_clock: self.cgb_high_speed_clock(),
            transfer_state: self.transfer_state,
            peer: self.peer,
        }
    }

    pub(crate) fn tick_t_cycle(
        &mut self,
        context: &mut CycleContext,
        divider: u16,
    ) -> SerialTickTelemetry {
        self.latest_completed_output_byte = None;

        let SerialTransferState::TransferRequested { .. } = self.transfer_state else {
            self.divider = divider;
            return SerialTickTelemetry::default();
        };

        let mut telemetry = SerialTickTelemetry {
            active_t_cycles: 1,
            ..Default::default()
        };
        match self.clock_mode {
            SerialClockMode::Internal => {
                telemetry.internal_ticks = 1;
                if self.advance_internal_clock(divider) {
                    telemetry.shift_edges = 1;
                    if self.shift_one_bit(context) {
                        telemetry.completed_bytes = 1;
                    }
                }
            }
            SerialClockMode::External => {
                self.divider = divider;
                telemetry.external_ticks = 1;
                if self.external_clock_pulses_pending != 0 {
                    self.external_clock_pulses_pending -= 1;
                    if !self.external_clock_low {
                        self.latch_output_line();
                    }
                    self.external_clock_low = false;
                    telemetry.shift_edges = 1;
                    if self.shift_one_bit(context) {
                        telemetry.completed_bytes = 1;
                    }
                } else {
                    telemetry.external_wait_ticks = 1;
                }
            }
        }
        telemetry
    }

    pub fn scheduler_trace_message(&self, context: &CycleContext) -> String {
        format!(
            "t_cycle={} phase={} console_model={:?} status={:?} sb={:#04X} clock_mode={:?} transfer_state={:?} peer={:?}",
            context.t_cycle().get(),
            context.phase(),
            self.console_model,
            self.status,
            self.sb,
            self.clock_mode,
            self.transfer_state,
            self.peer,
        )
    }

    pub(crate) fn external_event_ingress_trace_message(&self, context: &CycleContext) -> String {
        format!(
            "{} external_clock_pulses_pending={}",
            self.scheduler_trace_message(context),
            self.external_clock_pulses_pending,
        )
    }

    /// Follows the timer divider and returns whether the internal serial clock fell. Its rise is the low half of `SCK`, which puts the next outgoing bit on `SOUT`.
    fn advance_internal_clock(&mut self, divider: u16) -> bool {
        let edge = self.divider_edge(divider);
        self.divider = divider;
        self.internal_clock ^= edge;
        if edge && self.internal_clock {
            self.latch_output_line();
        }
        edge && !self.internal_clock
    }

    fn latch_output_line(&mut self) {
        self.output_line = self.sb & 0x80 != 0;
    }

    fn divider_edge(&self, divider: u16) -> bool {
        let mask = if self.cgb_high_speed_clock() {
            SERIAL_HIGH_SPEED_CLOCK_DIVIDER_MASK
        } else {
            SERIAL_CLOCK_DIVIDER_MASK
        };
        self.divider & !divider & mask != 0
    }

    pub(crate) fn waits_for_external_clock(&self) -> bool {
        self.clock_mode == SerialClockMode::External
            && matches!(
                self.transfer_state,
                SerialTransferState::TransferRequested { .. }
            )
    }

    fn cgb_high_speed_serial_enabled(&self) -> bool {
        self.console_model.is_cgb_family() && self.operating_mode.enables_cgb_high_speed_serial()
    }

    fn read_sc_high_speed_bit(&self) -> u8 {
        if self.cgb_high_speed_serial_enabled() {
            u8::from(self.cgb_high_speed_clock) * SC_CGB_HIGH_SPEED_BIT
        } else {
            SC_CGB_HIGH_SPEED_BIT
        }
    }

    /// Shifts one bit through `SB` without advancing the transfer.
    fn shift_sb(&mut self, first_bit: bool) {
        if first_bit {
            self.current_incoming_byte = staged_incoming_byte_for_peer(self.peer);
        }

        self.current_outgoing_byte = (self.current_outgoing_byte << 1) | u8::from(self.output_line);
        let incoming_bit =
            incoming_bit_from_peer(self.peer, self.output_line, &mut self.current_incoming_byte);
        self.sb = (self.sb << 1) | u8::from(incoming_bit);
    }

    fn shift_one_bit(&mut self, context: &mut CycleContext) -> bool {
        let SerialTransferState::TransferRequested { bits_shifted } = self.transfer_state else {
            return false;
        };

        self.shift_sb(bits_shifted == 0);

        let bits_shifted = bits_shifted + 1;
        if bits_shifted == 8 {
            self.transfer_state = SerialTransferState::Idle;
            self.external_clock_pulses_pending = 0;
            self.completed_output_bytes.push(self.current_outgoing_byte);
            self.latest_completed_output_byte = Some(self.current_outgoing_byte);
            self.current_outgoing_byte = 0;
            self.current_incoming_byte = 0;
            context.queue_interrupt_request(InterruptSource::Serial);
            true
        } else {
            self.transfer_state = SerialTransferState::TransferRequested { bits_shifted };
            false
        }
    }
}

const fn staged_incoming_byte_for_peer(peer: SerialPeer) -> u8 {
    match peer {
        SerialPeer::Disconnected | SerialPeer::Loopback | SerialPeer::IncomingLine { .. } => 0,
        SerialPeer::StagedIncomingByte { byte } => byte,
    }
}

fn incoming_bit_from_peer(
    peer: SerialPeer,
    outgoing_bit: bool,
    current_incoming_byte: &mut u8,
) -> bool {
    match peer {
        SerialPeer::Disconnected => true,
        SerialPeer::Loopback => outgoing_bit,
        SerialPeer::IncomingLine { high } => high,
        SerialPeer::StagedIncomingByte { .. } => {
            let incoming_bit = *current_incoming_byte & 0x80 != 0;
            *current_incoming_byte <<= 1;
            incoming_bit
        }
    }
}

#[cfg(test)]
mod tests;
