use crate::interrupts::InterruptController;
use crate::joypad::Joypad;

use super::*;

/// T-cycles between the `IF` sample that ends a speed-switch pause early and the first CPU T-cycle after it.
const CGB_SPEED_SWITCH_WAKE_DELAY_T_CYCLES: u32 = 2;

const INTERRUPT_SERVICE_STEP_INTERNAL_0: u8 = 0;
const INTERRUPT_SERVICE_STEP_INTERNAL_1: u8 = 1;
const INTERRUPT_SERVICE_STEP_PREPARE_STACK_PUSH: u8 = 2;
const INTERRUPT_SERVICE_STEP_PUSH_PC_HIGH: u8 = 3;
const INTERRUPT_SERVICE_STEP_PUSH_PC_LOW_AND_COMMIT_VECTOR: u8 = 4;

const STOP_WAKE_BUGGED_INTERRUPT_STEP_INTERNAL_0: u8 = 0;
const STOP_WAKE_BUGGED_INTERRUPT_STEP_INTERNAL_1: u8 = 1;
const STOP_WAKE_BUGGED_INTERRUPT_STEP_PREPARE_STACK_PUSH: u8 = 2;
const STOP_WAKE_BUGGED_INTERRUPT_STEP_PUSH_PC_HIGH: u8 = 3;
const STOP_WAKE_BUGGED_INTERRUPT_STEP_CORRUPT_STACK_AND_VECTOR: u8 = 4;

impl CpuCore {
    fn is_stop_sleep_state(&self) -> bool {
        matches!(
            self.execution_state,
            CpuExecutionState::Stopped | CpuExecutionState::ZombieStopped
        )
    }

    pub(crate) fn evaluate_wake_and_interrupts(
        &mut self,
        interrupts: &mut InterruptController,
        joypad: &mut Joypad,
        halt_wake_deferred: bool,
    ) {
        let stop_sleep_state = self.is_stop_sleep_state();
        if !(stop_sleep_state
            || joypad.stop_wake_event_pending()
            || matches!(
                self.execution_state,
                CpuExecutionState::DiagnosticTrap { .. }
                    | CpuExecutionState::Halted
                    | CpuExecutionState::SpeedSwitchPause { .. }
            )
            || self.halt_request_pending()
            || self.ime() && self.can_accept_interrupt())
        {
            return;
        }

        if !stop_sleep_state {
            let _ = joypad.consume_stop_wake_event();
        }

        if matches!(
            self.execution_state,
            CpuExecutionState::DiagnosticTrap { .. }
        ) {
            return;
        }

        if stop_sleep_state {
            if joypad.consume_stop_wake_event() {
                if matches!(self.execution_state, CpuExecutionState::Stopped)
                    && self.ime()
                    && interrupts.pending_mask() & InterruptSource::Joypad.mask() != 0
                {
                    interrupts.clear(InterruptSource::Joypad);
                    self.begin_stop_wake_bugged_interrupt_service();
                } else {
                    self.execution_state = CpuExecutionState::fetch_opcode();
                }
            }
            return;
        }

        let pending = interrupts.pending_mask() != 0;

        if let Some(halt_request) = self.take_halt_request() {
            if !halt_request.ime_enabled && pending {
                if halt_request.had_pending_ei && self.ime() {
                    self.registers.pc = self.registers.pc.wrapping_sub(1);
                    self.accept_pending_interrupt(interrupts);
                } else {
                    self.arm_halt_bug();
                    self.execution_state = CpuExecutionState::fetch_opcode();
                }
            } else if pending {
                self.accept_pending_interrupt(interrupts);
            } else {
                self.execution_state = CpuExecutionState::Halted;
                self.halt_idle_t_cycle = 0;
                self.halt_bug_window_t_cycles = if self.console_model.is_dmg_family() {
                    DMG_HALT_BUG_WINDOW_T_CYCLES
                } else {
                    CGB_HALT_BUG_WINDOW_T_CYCLES
                };
            }
            return;
        }

        if let CpuExecutionState::SpeedSwitchPause { remaining_t_cycles } = self.execution_state {
            // A pending interrupt ends the pause early. AGE `spsw-interrupts` and DocBoy `double_speed/interrupts` put both the sample and the wake on the grid of the full pause.
            if pending
                && remaining_t_cycles > CGB_SPEED_SWITCH_WAKE_DELAY_T_CYCLES
                && remaining_t_cycles % 4 == 0
            {
                self.execution_state = CpuExecutionState::SpeedSwitchPause {
                    remaining_t_cycles: CGB_SPEED_SWITCH_WAKE_DELAY_T_CYCLES,
                };
            }
            return;
        }

        if matches!(self.execution_state, CpuExecutionState::Halted) {
            if self.halt_bug_window_t_cycles > 0 {
                self.halt_bug_window_t_cycles -= 1;
                if pending && !self.ime() && !halt_wake_deferred {
                    self.begin_late_halt_bug_fetch();
                    return;
                }
            }

            let wake_sample_open = self.advance_halt_idle_t_cycle();
            if !pending || !wake_sample_open || halt_wake_deferred {
                return;
            }

            // The idle M-cycle that observes the request becomes the first fetch or service M-cycle, so its elapsed T-cycles carry over.
            self.execution_state = self.first_fetch_after_sleep(self.halt_idle_t_cycle);
            if self.ime() && self.can_accept_interrupt() {
                self.accept_pending_interrupt(interrupts);
            }
            return;
        }

        if !self.ime() || !self.can_accept_interrupt() {
            return;
        }

        self.accept_pending_interrupt(interrupts);
    }

    pub(crate) fn evaluate_current_cycle_interrupt_requests(
        &mut self,
        interrupts: &mut InterruptController,
        current_cycle_request_mask: u8,
    ) -> Option<InterruptSource> {
        if current_cycle_request_mask == 0 || !self.ime() || !self.can_accept_interrupt() {
            return None;
        }

        let pending_mask =
            interrupts.pending_mask() | (interrupts.read_ie() & current_cycle_request_mask);
        let source = InterruptSource::highest_priority_from_mask(pending_mask)?;

        // If the source was already present in IF, acknowledge it here. If it
        // only exists as a same-cycle producer request, the machine scheduler
        // will consume that queued request so the later aggregation phase does
        // not re-assert a bit that the CPU has already accepted.
        interrupts.clear(source);
        self.begin_interrupt_service(source);
        Some(source)
    }

    pub(super) fn finish_and_request_halt(&mut self) {
        self.clear_in_flight_instruction_state();
        let ime_enabled = self.ime();
        let had_pending_ei = self.delayed_ime_enable();
        self.advance_delayed_ime_enable();
        self.request_halt_after_current_instruction(ime_enabled, had_pending_ei);
        self.execution_state = CpuExecutionState::fetch_opcode();
    }

    /// Turns the first idle M-cycle into the opcode fetch that the `HALT` bug repeats, because `HALT` already reads the next opcode in it.
    fn begin_late_halt_bug_fetch(&mut self) {
        let elapsed_t_cycles = self.halt_idle_t_cycle + 1;
        self.arm_halt_bug();
        self.execution_state = CpuExecutionState::FetchOpcode {
            t_cycle: elapsed_t_cycles.min(LAST_MACHINE_CYCLE_T),
        };
        // A request on the last T-cycle lets the fetch end one T-cycle late, which the next M-cycle absorbs.
        self.late_halt_bug_fetch = elapsed_t_cycles > LAST_MACHINE_CYCLE_T;
    }

    /// Advances the idle M-cycle of a halted CPU and reports whether this T-cycle samples `IF`. A halted CPU keeps its M-cycle grid, so it samples once per idle M-cycle instead of waking on an arbitrary T-cycle. The DMG family samples on the first T-cycle, and that same M-cycle becomes the first fetch or service M-cycle. The CGB family samples when the idle M-cycle ends, so the wake starts on the next one.
    fn advance_halt_idle_t_cycle(&mut self) -> bool {
        let sample_t_cycle = if self.console_model.is_dmg_family() {
            DMG_HALT_WAKE_SAMPLE_T_CYCLE
        } else {
            CGB_HALT_WAKE_SAMPLE_T_CYCLE
        };
        self.halt_idle_t_cycle = (self.halt_idle_t_cycle + 1) % (LAST_MACHINE_CYCLE_T + 1);
        self.halt_idle_t_cycle == sample_t_cycle
    }

    /// Returns the T-cycles already spent in the opcode fetch that an interrupt dispatch discards. The discarded fetch is the first service M-cycle, so restarting it would move the CPU off the M-cycle grid it shares with the PPU and timer.
    fn discarded_fetch_t_cycle(&self) -> u8 {
        match self.execution_state {
            CpuExecutionState::FetchOpcode { t_cycle } => t_cycle,
            _ => 0,
        }
    }

    fn begin_interrupt_service(&mut self, source: InterruptSource) {
        let t_cycle = self.discarded_fetch_t_cycle();
        if self.prefetched_opcode.take().is_some() {
            self.registers.pc = self.registers.pc.wrapping_sub(1);
        }
        self.set_ime_disabled();
        self.cancel_delayed_ime_enable();
        self.clear_in_flight_instruction_state();
        self.execution_state = CpuExecutionState::ServiceInterrupt {
            source,
            step: 0,
            t_cycle,
        };
    }

    fn advance_interrupt_service(&mut self, source: InterruptSource, next_step: u8) {
        match &mut self.execution_state {
            CpuExecutionState::ServiceInterrupt {
                source: current_source,
                step,
                t_cycle,
            } => {
                *current_source = source;
                *step = next_step;
                *t_cycle = 0;
            }
            _ => {
                self.execution_state = CpuExecutionState::ServiceInterrupt {
                    source,
                    step: next_step,
                    t_cycle: 0,
                };
            }
        }
    }

    fn begin_stop_wake_bugged_interrupt_service(&mut self) {
        self.set_ime_disabled();
        self.cancel_delayed_ime_enable();
        self.clear_in_flight_instruction_state();
        self.execution_state = CpuExecutionState::ServiceStopWakeBuggedInterrupt {
            step: 0,
            t_cycle: 0,
        };
    }

    fn advance_stop_wake_bugged_interrupt_service(&mut self, next_step: u8) {
        match &mut self.execution_state {
            CpuExecutionState::ServiceStopWakeBuggedInterrupt { step, t_cycle } => {
                *step = next_step;
                *t_cycle = 0;
            }
            _ => {
                self.execution_state = CpuExecutionState::ServiceStopWakeBuggedInterrupt {
                    step: next_step,
                    t_cycle: 0,
                };
            }
        }
    }

    fn finish_interrupt_service(&mut self) {
        self.clear_in_flight_instruction_state();
        self.execution_state = CpuExecutionState::fetch_opcode();
    }

    pub(super) fn complete_interrupt_service_machine_cycle(
        &mut self,
        source: InterruptSource,
        step: u8,
        bus_operation: &mut CpuExternalCallback<'_>,
    ) {
        match step {
            INTERRUPT_SERVICE_STEP_INTERNAL_0 | INTERRUPT_SERVICE_STEP_INTERNAL_1 => {
                self.advance_interrupt_service(source, step + 1)
            }
            INTERRUPT_SERVICE_STEP_PREPARE_STACK_PUSH => {
                self.prepare_pc_stack_push();
                self.advance_interrupt_service(source, INTERRUPT_SERVICE_STEP_PUSH_PC_HIGH);
            }
            INTERRUPT_SERVICE_STEP_PUSH_PC_HIGH => {
                self.push_pc_high_at_sp(bus_operation);
                // Hardware only reads `IE & IF` for the vector after this push, so a request of higher priority that arrives during the dispatch takes it over, and a push into `IE` can cancel or retarget it. The accepted source was already acknowledged in `IF` when the service began.
                let pending_mask = self.current_pending_interrupt_mask(bus_operation);
                let current_ie = self.current_interrupt_enable_mask(bus_operation);
                let candidate_mask = pending_mask | (current_ie & source.mask());

                if let Some(next_source) =
                    InterruptSource::highest_priority_from_mask(candidate_mask)
                {
                    if next_source != source {
                        self.request_interrupt(source, bus_operation);
                        self.acknowledge_interrupt(next_source, bus_operation);
                    }
                    self.advance_interrupt_service(
                        next_source,
                        INTERRUPT_SERVICE_STEP_PUSH_PC_LOW_AND_COMMIT_VECTOR,
                    );
                } else {
                    self.request_interrupt(source, bus_operation);
                    self.registers.pc = 0x0000;
                    self.finish_interrupt_service();
                }
            }
            INTERRUPT_SERVICE_STEP_PUSH_PC_LOW_AND_COMMIT_VECTOR => {
                self.push_latched_low_with_decremented_sp(bus_operation);
                // Hardware clears the `IF` bit here, so a second request of the same source during the dispatch is lost (Gambatte `lycint152_lyc0irq_late_retrigger_2`).
                let _ =
                    bus_operation(CpuExternalOperation::CompleteInterruptAcknowledge { source });
                self.registers.pc = source.vector();
                self.finish_interrupt_service();
            }
            _ => self.advance_interrupt_service(source, step),
        }
    }

    pub(super) fn complete_stop_wake_bugged_interrupt_service_machine_cycle(
        &mut self,
        step: u8,
        bus_operation: &mut CpuExternalCallback<'_>,
    ) {
        match step {
            STOP_WAKE_BUGGED_INTERRUPT_STEP_INTERNAL_0
            | STOP_WAKE_BUGGED_INTERRUPT_STEP_INTERNAL_1 => {
                self.advance_stop_wake_bugged_interrupt_service(step + 1)
            }
            STOP_WAKE_BUGGED_INTERRUPT_STEP_PREPARE_STACK_PUSH => {
                self.prepare_pc_stack_push();
                self.advance_stop_wake_bugged_interrupt_service(
                    STOP_WAKE_BUGGED_INTERRUPT_STEP_PUSH_PC_HIGH,
                );
            }
            STOP_WAKE_BUGGED_INTERRUPT_STEP_PUSH_PC_HIGH => {
                self.push_pc_high_at_sp(bus_operation);
                self.advance_stop_wake_bugged_interrupt_service(
                    STOP_WAKE_BUGGED_INTERRUPT_STEP_CORRUPT_STACK_AND_VECTOR,
                );
            }
            STOP_WAKE_BUGGED_INTERRUPT_STEP_CORRUPT_STACK_AND_VECTOR => {
                // Hardware research describes STOP wake with IME=1 as a bugged
                // interrupt that vectors to 0x0000 and often corrupts the stack.
                // The current repo baseline makes that corruption deterministic
                // by dropping the final push-side SP decrement, so the low byte
                // overwrites the previously written high-byte slot.
                self.write_byte_at_sp(self.in_flight.operand8_latch, bus_operation);
                self.registers.pc = 0x0000;
                self.finish_interrupt_service();
            }
            _ => self.advance_stop_wake_bugged_interrupt_service(step),
        }
    }

    fn can_accept_interrupt(&self) -> bool {
        matches!(self.execution_state, CpuExecutionState::FetchOpcode { .. })
            && self.in_flight.opcode.is_none()
            && !self.has_committed_opcode()
    }

    fn accept_pending_interrupt(&mut self, interrupts: &mut InterruptController) {
        let Some(source) = interrupts.highest_pending() else {
            return;
        };

        // Pan Docs documents the IF acknowledge at interrupt acceptance. The
        // accepted source stays latched in ServiceInterrupt so IE@FFFF can
        // still cancel or retarget later in the push sequence.
        interrupts.clear(source);
        self.begin_interrupt_service(source);
    }

    fn request_interrupt(
        &mut self,
        source: InterruptSource,
        bus_operation: &mut CpuExternalCallback<'_>,
    ) {
        let _ = bus_operation(CpuExternalOperation::RequestInterrupt { source });
    }

    fn acknowledge_interrupt(
        &mut self,
        source: InterruptSource,
        bus_operation: &mut CpuExternalCallback<'_>,
    ) {
        let _ = bus_operation(CpuExternalOperation::AcknowledgeInterrupt { source });
    }

    pub(super) fn current_pending_interrupt_mask(
        &mut self,
        bus_operation: &mut CpuExternalCallback<'_>,
    ) -> u8 {
        bus_operation(CpuExternalOperation::PendingInterruptMask).unwrap_or(0)
    }

    pub(super) fn current_highest_pending_interrupt(
        &mut self,
        bus_operation: &mut CpuExternalCallback<'_>,
    ) -> Option<InterruptSource> {
        InterruptSource::highest_priority_from_mask(
            self.current_pending_interrupt_mask(bus_operation),
        )
    }

    pub(super) fn current_interrupt_enable_mask(
        &mut self,
        bus_operation: &mut CpuExternalCallback<'_>,
    ) -> u8 {
        bus_operation(CpuExternalOperation::InterruptEnableMask).unwrap_or(0)
    }

    pub(super) fn schedule_delayed_ime_enable(&mut self) {
        if self.delayed_ime_enable() {
            return;
        }

        self.ime_state = if self.ime() {
            ImeState::EnabledPendingEnable {
                instructions_remaining: 2,
            }
        } else {
            ImeState::DisabledPendingEnable {
                instructions_remaining: 2,
            }
        };
    }

    pub(super) fn cancel_delayed_ime_enable(&mut self) {
        self.ime_state = if self.ime() {
            ImeState::Enabled
        } else {
            ImeState::Disabled
        };
    }

    pub(super) fn advance_delayed_ime_enable(&mut self) {
        match self.ime_state {
            ImeState::DisabledPendingEnable {
                instructions_remaining,
            } if instructions_remaining > 1 => {
                self.ime_state = ImeState::DisabledPendingEnable {
                    instructions_remaining: instructions_remaining - 1,
                };
            }
            ImeState::EnabledPendingEnable {
                instructions_remaining,
            } if instructions_remaining > 1 => {
                self.ime_state = ImeState::EnabledPendingEnable {
                    instructions_remaining: instructions_remaining - 1,
                };
            }
            ImeState::DisabledPendingEnable { .. } | ImeState::EnabledPendingEnable { .. } => {
                self.set_ime_enabled();
            }
            _ => {}
        }
    }
}
