use crate::apu::DivApuSignal;
use crate::model::{ConsoleModel, HardwareRevision};
use crate::scheduler::{CycleContext, DerivedEdge, InterruptSource};
use crate::speed::CgbSpeedMode;

const TIMER_ENABLE_MASK: u8 = 0x04;
const TIMER_CONTROL_MASK: u8 = 0x07;
const TIMER_CLOCK_SELECT_MASK: u8 = 0x03;
const TIMER_RELOAD_DELAY_T_CYCLES: u8 = 4;
const SPEED_SWITCH_LATE_TIMER_RESET_T_CYCLES: u16 = 4;
/// Divider hold of a speed switch that a pending interrupt keeps from pausing the CPU. AGE `spsw-interrupts` allows `5..=8` T-cycles on CPU-CGB-B and CPU-CGB-C, and `1..=4` on CPU-CGB-E. CPU-CGB-D is assumed to follow the older revisions.
const UNPAUSED_SPEED_SWITCH_CGB_D_DIVIDER_HOLD_T_CYCLES: u8 = 6;
const UNPAUSED_SPEED_SWITCH_CGB_E_DIVIDER_HOLD_T_CYCLES: u8 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum TimerStatus {
    Ready,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct TimerStartupState {
    pub system_counter: u16,
    pub tima: u8,
    pub tma: u8,
    pub tac: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Timer {
    console_model: ConsoleModel,
    status: TimerStatus,
    system_counter: u16,
    tima: u8,
    tma: u8,
    tac: u8,
    previous_timer_signal: bool,
    overflow_state: TimerOverflowState,
    reloaded_this_t_cycle: bool,
    apu_fs_offset: u16,
    divider_hold_t_cycles: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TimerSaveState {
    console_model: ConsoleModel,
    status: TimerStatus,
    system_counter: u16,
    tima: u8,
    tma: u8,
    tac: u8,
    previous_timer_signal: bool,
    overflow_state: TimerOverflowState,
    reloaded_this_t_cycle: bool,
    apu_fs_offset: u16,
    #[serde(default)]
    divider_hold_t_cycles: u8,
}

impl TimerSaveState {
    pub(crate) const fn dynamic_payload_bytes(&self) -> usize {
        0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TimerSnapshot {
    pub console_model: ConsoleModel,
    pub status: TimerStatus,
    pub system_counter: u16,
    pub tima: u8,
    pub tma: u8,
    pub tac: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct DividerResetEffects {
    pub apu_frame_sequencer_edge: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DividerResetSource {
    CpuDivWrite,
    StopInstruction,
}

impl Timer {
    pub fn new(console_model: ConsoleModel) -> Self {
        Self {
            console_model,
            status: TimerStatus::Ready,
            system_counter: 0,
            tima: 0,
            tma: 0,
            tac: 0,
            previous_timer_signal: false,
            overflow_state: TimerOverflowState::Idle,
            reloaded_this_t_cycle: false,
            apu_fs_offset: 0,
            divider_hold_t_cycles: 0,
        }
    }

    pub fn console_model(&self) -> ConsoleModel {
        self.console_model
    }

    pub fn status(&self) -> TimerStatus {
        self.status
    }

    pub(crate) fn capture_save_state(&self) -> TimerSaveState {
        TimerSaveState {
            console_model: self.console_model,
            status: self.status,
            system_counter: self.system_counter,
            tima: self.tima,
            tma: self.tma,
            tac: self.tac,
            previous_timer_signal: self.previous_timer_signal,
            overflow_state: self.overflow_state,
            reloaded_this_t_cycle: self.reloaded_this_t_cycle,
            apu_fs_offset: self.apu_fs_offset,
            divider_hold_t_cycles: self.divider_hold_t_cycles,
        }
    }

    pub(crate) fn restore_save_state(&mut self, state: &TimerSaveState) {
        self.console_model = state.console_model;
        self.status = state.status;
        self.system_counter = state.system_counter;
        self.tima = state.tima;
        self.tma = state.tma;
        self.tac = state.tac;
        self.previous_timer_signal = state.previous_timer_signal;
        self.overflow_state = state.overflow_state;
        self.reloaded_this_t_cycle = state.reloaded_this_t_cycle;
        self.apu_fs_offset = state.apu_fs_offset;
        self.divider_hold_t_cycles = state.divider_hold_t_cycles;
    }

    pub(crate) const fn system_counter(&self) -> u16 {
        self.system_counter
    }

    /// Divider value after the next T-cycle.
    pub(crate) const fn next_system_counter(&self) -> u16 {
        if self.divider_hold_t_cycles > 0 {
            self.system_counter
        } else {
            self.system_counter.wrapping_add(1)
        }
    }

    pub fn read_div(&self) -> u8 {
        (self.system_counter >> 8) as u8
    }

    pub fn write_div(&mut self, value: u8) {
        let _ = self.write_div_with_effects(value);
    }

    pub(crate) fn write_div_with_effects(&mut self, _value: u8) -> DividerResetEffects {
        self.write_div_with_effects_for_speed(_value, CgbSpeedMode::Normal)
    }

    pub(crate) fn write_div_with_effects_for_speed(
        &mut self,
        _value: u8,
        speed_mode: CgbSpeedMode,
    ) -> DividerResetEffects {
        self.reset_divider_with_effects_for_speed(speed_mode, DividerResetSource::CpuDivWrite)
    }

    pub(crate) fn stop_reset_divider_with_effects_for_speed(
        &mut self,
        speed_mode: CgbSpeedMode,
    ) -> DividerResetEffects {
        self.reset_divider_with_effects_for_speed(speed_mode, DividerResetSource::StopInstruction)
    }

    fn reset_divider_with_effects_for_speed(
        &mut self,
        speed_mode: CgbSpeedMode,
        source: DividerResetSource,
    ) -> DividerResetEffects {
        let previous_signal = self.current_timer_signal();
        self.reset_divider_from_timer_signal(previous_signal, speed_mode, source)
    }

    /// Resets the divider for a CGB speed switch and holds it there while the clocks change over.
    ///
    /// `TIMA` can see that reset one M-cycle after the rest of the timer does, so it still counts an edge from those T-cycles. AGE `spsw-tima` and `spsw-interrupts` measure this for each clock and revision.
    pub(crate) fn switch_speed_with_effects(
        &mut self,
        selected_speed: CgbSpeedMode,
        revision: HardwareRevision,
        pauses_cpu: bool,
    ) -> DividerResetEffects {
        let late_timer_reset = match self.tac & TIMER_CLOCK_SELECT_MASK {
            0 => false,
            1 => true,
            _ => !pauses_cpu || revision.is_cgb_c_or_older(),
        };
        let previous_signal = self.current_timer_signal()
            || late_timer_reset
                && self.timer_signal_for_counter(
                    self.system_counter
                        .wrapping_add(SPEED_SWITCH_LATE_TIMER_RESET_T_CYCLES),
                );
        let effects = self.reset_divider_from_timer_signal(
            previous_signal,
            selected_speed.toggled(),
            DividerResetSource::StopInstruction,
        );

        self.divider_hold_t_cycles = if pauses_cpu {
            selected_speed.speed_switch_divider_hold_t_cycles()
        } else if revision.is_cgb_c_or_older() || revision == HardwareRevision::CpuCgbD {
            UNPAUSED_SPEED_SWITCH_CGB_D_DIVIDER_HOLD_T_CYCLES
        } else {
            UNPAUSED_SPEED_SWITCH_CGB_E_DIVIDER_HOLD_T_CYCLES
        };
        effects
    }

    fn reset_divider_from_timer_signal(
        &mut self,
        previous_signal: bool,
        speed_mode: CgbSpeedMode,
        source: DividerResetSource,
    ) -> DividerResetEffects {
        let previous_div_apu_signal = self.current_div_apu_signal_for_speed(speed_mode);
        self.system_counter = 0;
        self.apu_fs_offset = match source {
            DividerResetSource::CpuDivWrite => 2,
            DividerResetSource::StopInstruction => 0,
        };
        self.apply_timer_signal_change(previous_signal, TimerSignalChangeOrigin::MmioWrite);
        DividerResetEffects {
            apu_frame_sequencer_edge: previous_div_apu_signal
                && !self.current_div_apu_signal_for_speed(speed_mode),
        }
    }

    pub fn read_tima(&self) -> u8 {
        self.tima
    }

    pub fn write_tima(&mut self, value: u8) {
        if self.reloaded_this_t_cycle {
            return;
        }

        self.tima = value;
        if matches!(self.overflow_state, TimerOverflowState::Pending { .. }) {
            self.overflow_state = TimerOverflowState::Idle;
        }
    }

    pub fn read_tma(&self) -> u8 {
        self.tma
    }

    pub fn write_tma(&mut self, value: u8) {
        self.tma = value;
        if self.reloaded_this_t_cycle {
            self.tima = value;
        }
    }

    pub fn read_tac(&self) -> u8 {
        0xF8 | self.tac
    }

    pub fn write_tac(&mut self, value: u8) {
        let previous_signal = self.current_timer_signal();
        self.tac = value & TIMER_CONTROL_MASK;
        self.apply_timer_signal_change(previous_signal, TimerSignalChangeOrigin::MmioWrite);
    }

    pub fn apply_startup_state(&mut self, startup_state: TimerStartupState) {
        self.system_counter = startup_state.system_counter;
        self.tima = startup_state.tima;
        self.tma = startup_state.tma;
        self.tac = startup_state.tac & TIMER_CONTROL_MASK;
        self.previous_timer_signal = self.current_timer_signal();
        self.overflow_state = TimerOverflowState::Idle;
        self.reloaded_this_t_cycle = false;
        self.apu_fs_offset = 0;
        self.divider_hold_t_cycles = 0;
    }

    pub fn snapshot(&self) -> TimerSnapshot {
        TimerSnapshot {
            console_model: self.console_model,
            status: self.status,
            system_counter: self.system_counter,
            tima: self.tima,
            tma: self.tma,
            tac: self.tac,
        }
    }

    pub fn scheduler_trace_message(&self, context: &CycleContext) -> String {
        format!(
            "t_cycle={} phase={} console_model={:?} status={:?}",
            context.t_cycle().get(),
            context.phase(),
            self.console_model,
            self.status,
        )
    }

    #[cfg(test)]
    pub(crate) fn tick_t_cycle(&mut self, context: &mut CycleContext) {
        self.tick_t_cycle_for_speed(context, CgbSpeedMode::Normal);
    }

    pub(crate) fn tick_t_cycle_for_speed(
        &mut self,
        context: &mut CycleContext,
        speed_mode: CgbSpeedMode,
    ) {
        self.reloaded_this_t_cycle = false;
        if self.divider_hold_t_cycles > 0 {
            self.divider_hold_t_cycles -= 1;
            return;
        }

        self.advance_overflow_pipeline(context);

        let previous_timer_signal = self.current_timer_signal();
        let previous_div_apu_signal = self.current_div_apu_signal_for_speed(speed_mode);
        self.system_counter = self
            .system_counter
            .wrapping_add(speed_mode.timer_increment_per_scheduler_t_cycle());
        context.push_derived_edge(DerivedEdge::DividerTick);
        let current_signal = self.current_timer_signal();
        self.process_timer_signal_edge(
            previous_timer_signal,
            current_signal,
            TimerSignalChangeOrigin::AutonomousTick,
        );
        self.previous_timer_signal = current_signal;

        if previous_timer_signal && !current_signal {
            context.push_derived_edge(DerivedEdge::TimerInputFallingEdge);
        }

        match (
            previous_div_apu_signal,
            self.current_div_apu_signal_for_speed(speed_mode),
        ) {
            (true, false) => context.push_derived_edge(DerivedEdge::ApuFrameSequencerEdge),
            (false, true) => context.push_derived_edge(DerivedEdge::ApuEnvelopeReloadEdge),
            _ => {}
        }
    }

    fn advance_overflow_pipeline(&mut self, context: &mut CycleContext) {
        match self.overflow_state {
            TimerOverflowState::Idle => {}
            TimerOverflowState::Pending { ticks_until_reload } if ticks_until_reload > 1 => {
                self.overflow_state = TimerOverflowState::Pending {
                    ticks_until_reload: ticks_until_reload - 1,
                };
            }
            TimerOverflowState::Pending { .. } => {
                self.tima = self.tma;
                self.overflow_state = TimerOverflowState::Idle;
                self.reloaded_this_t_cycle = true;
                context.queue_interrupt_request(InterruptSource::Timer);
            }
        }
    }

    fn apply_timer_signal_change(
        &mut self,
        previous_signal: bool,
        origin: TimerSignalChangeOrigin,
    ) {
        let current_signal = self.current_timer_signal();
        self.process_timer_signal_edge(previous_signal, current_signal, origin);
        self.previous_timer_signal = current_signal;
    }

    fn process_timer_signal_edge(
        &mut self,
        previous_signal: bool,
        current_signal: bool,
        origin: TimerSignalChangeOrigin,
    ) {
        if previous_signal && !current_signal {
            self.increment_tima_on_falling_edge(origin);
        }
    }

    fn increment_tima_on_falling_edge(&mut self, origin: TimerSignalChangeOrigin) {
        if matches!(self.overflow_state, TimerOverflowState::Pending { .. }) {
            return;
        }

        let (result, overflowed) = self.tima.overflowing_add(1);
        self.tima = result;

        if overflowed {
            self.overflow_state = TimerOverflowState::Pending {
                ticks_until_reload: match origin {
                    TimerSignalChangeOrigin::AutonomousTick => TIMER_RELOAD_DELAY_T_CYCLES,
                    // MMIO writes happen after the timer's autonomous phase for the current
                    // shared T-cycle, so a glitch-driven overflow must not lose an extra full
                    // cycle before entering the documented reload / IRQ window.
                    TimerSignalChangeOrigin::MmioWrite => TIMER_RELOAD_DELAY_T_CYCLES - 1,
                },
            };
        }
    }

    fn current_timer_signal(&self) -> bool {
        self.timer_signal_for_counter(self.system_counter)
    }

    fn timer_signal_for_counter(&self, counter: u16) -> bool {
        self.tac & TIMER_ENABLE_MASK != 0 && counter & (1 << selected_timer_bit(self.tac)) != 0
    }

    pub(crate) fn div_apu_signal(&self, speed_mode: CgbSpeedMode) -> DivApuSignal {
        let high_bit = 1_u16 << speed_mode.div_apu_counter_bit();
        let period = high_bit << 1;
        DivApuSignal {
            t_cycles_to_edge: period
                - (self.system_counter.wrapping_add(self.apu_fs_offset) & (period - 1)),
            high_t_cycles: high_bit,
        }
    }

    fn current_div_apu_signal_for_speed(&self, speed_mode: CgbSpeedMode) -> bool {
        self.system_counter.wrapping_add(self.apu_fs_offset)
            & (1 << speed_mode.div_apu_counter_bit())
            != 0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum TimerOverflowState {
    Idle,
    Pending { ticks_until_reload: u8 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum TimerSignalChangeOrigin {
    AutonomousTick,
    MmioWrite,
}

const fn selected_timer_bit(tac: u8) -> u8 {
    match tac & 0x03 {
        0x00 => 9,
        0x01 => 3,
        0x02 => 5,
        _ => 7,
    }
}

#[cfg(test)]
mod tests;
