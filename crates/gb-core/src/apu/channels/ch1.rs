use crate::model::{ConsoleModel, HardwareRevision};
use crate::speed::CgbSpeedMode;

use super::super::common::{
    ChannelRuntimeState, DAC_ENABLE_REGISTER_MASK, NR10_FORCED_HIGH_MASK, NR10_WRITABLE_MASK,
    NR11_WRITE_ONLY_MASK, NR13_WRITE_ONLY_READ_VALUE, NR14_FORCED_HIGH_MASK, NR14_READ_MASK,
    NRX4_WRITABLE_MASK, PERIOD_HIGH_MASK, PULSE_DUTY_MASK, PULSE_PERIOD_MAX, SWEEP_PHASE_BOUNDARY,
    SWEEP_PHASE_MASK, SWEEP_TIMER_RELOAD, SWEEP_TRIGGER_TARGET_COUNTER_BASE, begin_nrx4_write,
    pulse_period_from_registers, sweep_decreases_from_nr10, sweep_pace_from_nr10,
    sweep_shift_from_nr10,
};
use super::super::frame_sequencer::FrameSequencerPhase;
use super::super::registers::Channel1Register;
use super::pulse::PulseChannelState;

/// Restart hold left when a trigger reaches the sweep timer and the shadow period. Only the calculation that follows a sweep clock waits for the rest of the hold.
const RESTART_HOLD_AFTER_SWEEP_TIMER: u8 = 2;

/// Hardware model and APU clock position that a CH1 event sees.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::apu) struct Channel1Context {
    pub(in crate::apu) console_model: ConsoleModel,
    pub(in crate::apu) revision: HardwareRevision,
    pub(in crate::apu) speed_mode: CgbSpeedMode,
    /// Phase of the APU clock being ticked or, for a register write and a sweep clock, of the next one.
    ///
    /// One M-cycle is four APU clocks at normal speed, so there every write and sweep clock sees phase `0`. In double speed they can also land halfway.
    pub(in crate::apu) t_cycle_phase: u8,
}

impl Channel1Context {
    fn is_cgb(self) -> bool {
        self.console_model.is_cgb_family()
    }

    fn is_double_speed(self) -> bool {
        self.speed_mode == CgbSpeedMode::Double
    }

    /// Reload ticks left once the increment has been loaded. Double speed loads it one tick before the calculation starts.
    fn reload_ticks_after_increment(self) -> u8 {
        u8::from(self.is_double_speed())
    }

    /// Reload count during which the sweep writeback wins over an `NR13`/`NR14` period write.
    fn period_write_blocking_reload_countdown(self) -> u8 {
        2 + self.reload_ticks_after_increment()
    }

    /// Ticks between a sweep clock and the start of the next calculation. In double speed a clock that lands on an odd phase waits for one more.
    fn reload_ticks(self) -> u8 {
        if self.is_double_speed() {
            3 + (self.t_cycle_phase & 0x01)
        } else {
            2
        }
    }

    /// `2` MHz ticks that a trigger needs to reach every part of the sweep unit.
    ///
    /// SameBoy uses the longer hold on every CGB and AGB revision but CPU-CGB-D. DocBoy (DMG and CPU-CGB-D) and Gambatte `ch1_init_reset_sweep_counter_timing_*` (DMG and CPU-CGB-C) agree with it.
    fn restart_hold_ticks(self) -> u8 {
        if self.is_cgb() && self.revision != HardwareRevision::CpuCgbD {
            7
        } else {
            5
        }
    }

    /// Whether an `NR10` write lands in the second half of a `1` MHz sweep clock, which only double speed can do.
    fn write_is_half_a_sweep_clock_late(self) -> bool {
        self.t_cycle_phase == 2
    }
}

/// The CH1 registers and channel state that the sweep unit reads and drives.
struct SweepPort<'a> {
    nr10: u8,
    nr13: &'a mut u8,
    nr14: &'a mut u8,
    runtime: &'a mut ChannelRuntimeState,
}

impl SweepPort<'_> {
    fn decreases(&self) -> bool {
        sweep_decreases_from_nr10(self.nr10)
    }

    fn shift(&self) -> u8 {
        sweep_shift_from_nr10(self.nr10)
    }

    fn pace(&self) -> u8 {
        sweep_pace_from_nr10(self.nr10)
    }

    fn period(&self) -> u16 {
        pulse_period_from_registers(*self.nr13, *self.nr14)
    }

    fn write_period(&mut self, period: u16) {
        *self.nr13 = period as u8;
        *self.nr14 = (*self.nr14 & !PERIOD_HIGH_MASK) | ((period >> 8) as u8 & PERIOD_HIGH_MASK);
    }

    /// The value that the sweep adder takes for `increment`: its ones' complement while decreasing.
    fn addend(&self, increment: u16) -> u16 {
        if self.decreases() {
            !increment & PULSE_PERIOD_MAX
        } else {
            increment
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub(in crate::apu) struct Ch1SweepRecalculation {
    /// `1` MHz clocks left until the shifter finishes, one for each shift step.
    #[serde(default)]
    pub(in crate::apu) countdown: u16,
    #[serde(default)]
    pub(in crate::apu) target_trigger_counter: u8,
    #[serde(default)]
    pub(in crate::apu) trigger_counter: u8,
    #[serde(default)]
    pub(in crate::apu) increment: u16,
    #[serde(default)]
    pub(in crate::apu) from_trigger: bool,
    /// `2` MHz ticks left until the calculation that follows a sweep clock starts.
    #[serde(default)]
    pub(in crate::apu) reload_countdown: u8,
    #[serde(default)]
    pub(in crate::apu) reload_period_reloaded: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub(in crate::apu) struct Channel1SweepState {
    pub(in crate::apu) timer: u8,
    phase: u8,
    pub(in crate::apu) enabled: bool,
    pub(in crate::apu) shadow_period: u16,
    completed_addend: u16,
    #[serde(default)]
    completed_shadow_period: u16,
    pub(in crate::apu) negate_calculated_since_trigger: bool,
    #[serde(default)]
    pub(in crate::apu) recalculation: Ch1SweepRecalculation,
    /// `2` MHz ticks left until the last trigger has fully reached the sweep unit.
    #[serde(default)]
    pub(in crate::apu) restart_hold_ticks: u8,
    #[serde(default)]
    pub(in crate::apu) period_increment: u16,
}

impl Channel1SweepState {
    fn clear(&mut self) {
        *self = Self::default();
    }

    fn apply_powered_startup(&mut self, nr10: u8, period_value: u16, active: bool) {
        self.clear();
        let pace = sweep_pace_from_nr10(nr10);
        self.shadow_period = period_value;
        self.reload_pace(pace);
        self.enabled = active && (pace != 0 || sweep_shift_from_nr10(nr10) != 0);
    }

    fn write_nr10(&mut self, context: Channel1Context, old_nr10: u8, port: &mut SweepPort) {
        if sweep_decreases_from_nr10(old_nr10)
            && !port.decreases()
            && self.negate_calculated_since_trigger
        {
            port.runtime.active = false;
        }

        if port.runtime.active {
            self.enabled = port.pace() != 0 || port.shift() != 0;
            if self.nr10_write_overflows(context, old_nr10, port) {
                port.runtime.active = false;
            } else {
                self.apply_nr10_write_to_pending_calculation(context, old_nr10, port);
            }
        }

        self.fire_sweep_if_due(context, port);
    }

    /// An `NR10` write that leaves negate clear feeds the adder again and disables the channel when the sum overflows.
    ///
    /// CGB adds the operands of the last completed calculation, and the carry comes from the old negate bit. CPU-CGB-C and older always carry, as if the old value held the negate bit. DMG adds the live operands and carries in every calculation but the one that a trigger starts.
    fn nr10_write_overflows(
        &self,
        context: Channel1Context,
        old_nr10: u8,
        port: &SweepPort,
    ) -> bool {
        if port.decreases() {
            return false;
        }

        let sum = if context.is_cgb() {
            let carry = context.revision.is_cgb_c_or_older() || sweep_decreases_from_nr10(old_nr10);
            self.completed_shadow_period + self.completed_addend + u16::from(carry)
        } else {
            self.shadow_period
                + self.recalculation.increment
                + u16::from(!self.recalculation.from_trigger)
        };
        sum > PULSE_PERIOD_MAX
    }

    fn apply_nr10_write_to_pending_calculation(
        &mut self,
        context: Channel1Context,
        old_nr10: u8,
        port: &mut SweepPort,
    ) {
        let old_shift = sweep_shift_from_nr10(old_nr10);
        let new_shift = port.shift();
        let shift_starts = old_shift == 0 && new_shift != 0;
        let shift_stops = old_shift != 0 && new_shift == 0;

        if self.recalculation.target_trigger_counter > 0 && self.recalculation.trigger_counter < 2 {
            self.recalculation.countdown = u16::from(new_shift);
            if new_shift == 0 {
                self.recalculation.trigger_counter = 0;
                self.recalculation.target_trigger_counter = 0;
            }
        } else if shift_starts && (!context.is_cgb() || context.write_is_half_a_sweep_clock_late())
        {
            self.step_countdown(context, port);
        }

        if !context.is_cgb() {
            return;
        }

        if self.recalculation.reload_countdown > context.reload_ticks_after_increment() {
            self.reload_pace(port.pace());
            if shift_starts {
                self.write_back_period(port);
            }
        }

        // The last shift step is already under way half a clock before it ends, so stopping the shifter no longer cancels it.
        if shift_stops
            && context.write_is_half_a_sweep_clock_late()
            && !self.trigger_calculation_is_waiting()
            && self.recalculation.countdown == 1
        {
            self.step_countdown(context, port);
        }
    }

    fn trigger(&mut self, context: Channel1Context, nr10: u8, period_value: u16) {
        self.reload_pace(sweep_pace_from_nr10(nr10));
        self.enabled = sweep_pace_from_nr10(nr10) != 0 || sweep_shift_from_nr10(nr10) != 0;
        self.completed_addend = 0;
        self.completed_shadow_period = 0;
        self.negate_calculated_since_trigger = false;
        // The unit loads the shadow period when the calculation finishes.
        self.shadow_period = 0;
        self.start_trigger_calculation(context, sweep_shift_from_nr10(nr10), period_value);
    }

    fn start_trigger_calculation(&mut self, context: Channel1Context, shift: u8, period: u16) {
        let Ch1SweepRecalculation {
            countdown,
            target_trigger_counter,
            trigger_counter,
            ..
        } = self.recalculation;

        self.recalculation.from_trigger = true;
        self.recalculation.increment = 0;
        self.period_increment = 0;

        if !self.trigger_calculation_is_waiting() {
            self.restart_hold_ticks = context.restart_hold_ticks();
        }

        if shift == 0 {
            return;
        }

        self.period_increment = period >> shift;
        if target_trigger_counter == 0 || trigger_counter >= 2 {
            let mut target = SWEEP_TRIGGER_TARGET_COUNTER_BASE;
            if countdown < 2 {
                target += 1;
            }
            if trigger_counter == 2 && countdown == u16::from(shift) {
                target += 1;
            }
            self.recalculation.target_trigger_counter = target;
            self.recalculation.trigger_counter = 0;
        }
        self.recalculation.countdown = u16::from(shift);
    }

    const fn trigger_calculation_is_waiting(&self) -> bool {
        self.recalculation.trigger_counter < self.recalculation.target_trigger_counter
    }

    fn tick(&mut self, context: Channel1Context, apu_clock: u8, port: &mut SweepPort) {
        if context.t_cycle_phase & 0x01 == 0 {
            return;
        }

        // Both events can meet on one tick, and the ROMs show a different winner for each CPU speed.
        if context.is_double_speed() {
            self.tick_reload(context, port);
            self.tick_calculation(context, apu_clock, port);
        } else {
            self.tick_calculation(context, apu_clock, port);
            self.tick_reload(context, port);
        }
    }

    fn tick_calculation(&mut self, context: Channel1Context, apu_clock: u8, port: &mut SweepPort) {
        if apu_clock & 0x01 == 0 {
            return;
        }

        if self.trigger_calculation_is_waiting() {
            self.recalculation.trigger_counter += 1;
        } else if port.shift() != 0 {
            self.step_countdown(context, port);
        }
    }

    fn step_countdown(&mut self, context: Channel1Context, port: &mut SweepPort) {
        if self.recalculation.countdown == 0 {
            return;
        }
        self.recalculation.countdown -= 1;
        if self.recalculation.countdown == 0 {
            self.finish_calculation(context, port);
        }
    }

    fn tick_reload(&mut self, context: Channel1Context, port: &mut SweepPort) {
        self.restart_hold_ticks = self.restart_hold_ticks.saturating_sub(1);
        if self.recalculation.reload_countdown == 0 {
            return;
        }

        self.recalculation.reload_countdown -= 1;
        if self.recalculation.reload_countdown == context.reload_ticks_after_increment() {
            self.period_increment = port.period() >> port.shift();
            self.recalculation.increment = port.addend(self.period_increment);
        }
        if self.recalculation.reload_countdown == 0 {
            self.finish_reload(context, port);
        }
    }

    fn finish_reload(&mut self, context: Channel1Context, port: &mut SweepPort) {
        if self.restart_hold_ticks == 0 {
            self.recalculation.countdown = u16::from(port.shift());
            if port.shift() == 0 {
                // With no shift there is nothing to wait for: Gambatte `ch1_init_reset_sweep_counter_timing_nr52_2` reads the channel already off here.
                self.finish_calculation(context, port);
            }
        }
        self.recalculation.reload_period_reloaded = false;
    }

    fn finish_calculation(&mut self, context: Channel1Context, port: &mut SweepPort) {
        let period = port.period();
        let addend = port.addend(self.period_increment);
        self.shadow_period = period;
        self.recalculation.increment = addend;
        self.completed_addend = addend;
        if self.restart_hold_ticks <= RESTART_HOLD_AFTER_SWEEP_TIMER {
            self.completed_shadow_period = period;
        }

        if port.decreases() {
            self.negate_calculated_since_trigger = true;
        } else {
            // DMG adds an extra carry in every calculation but the one that a trigger starts.
            let carry = !context.is_cgb() && !self.recalculation.from_trigger;
            if period + addend + u16::from(carry) > PULSE_PERIOD_MAX {
                port.runtime.active = false;
            }
        }

        self.recalculation.from_trigger = false;
    }

    fn clock(&mut self, context: Channel1Context, port: &mut SweepPort) {
        if self.restart_hold_ticks > RESTART_HOLD_AFTER_SWEEP_TIMER {
            return;
        }

        self.set_phase((self.phase + 1) & SWEEP_PHASE_MASK);
        self.fire_sweep_if_due(context, port);
    }

    fn fire_sweep_if_due(&mut self, context: Channel1Context, port: &mut SweepPort) {
        if self.phase != SWEEP_PHASE_BOUNDARY || port.pace() == 0 || !self.enabled {
            return;
        }

        self.reload_pace(port.pace());
        self.negate_calculated_since_trigger |= port.decreases();
        if self.recalculation.countdown > 0 {
            // The shifter is still busy, so the adder has no increment to take.
            self.recalculation.increment = 0;
            self.period_increment = 0;
        }

        let writes_back = port.shift() != 0;
        if writes_back {
            self.write_back_period(port);
        }
        // During the first ticks of the reload, NR13/NR14 period writes lose to the writeback; after them, they still feed the next increment.
        self.recalculation.reload_countdown = context.reload_ticks();
        self.recalculation.reload_period_reloaded = writes_back;
    }

    fn write_back_period(&mut self, port: &mut SweepPort) {
        let sum =
            self.shadow_period + port.addend(self.period_increment) + u16::from(port.decreases());
        self.shadow_period = sum & PULSE_PERIOD_MAX;
        port.write_period(self.shadow_period);
    }

    fn blocks_period_write(&self, context: Channel1Context) -> bool {
        self.recalculation.reload_period_reloaded
            && self.recalculation.reload_countdown
                == context.period_write_blocking_reload_countdown()
    }

    fn reload_pace(&mut self, pace: u8) {
        self.set_phase(pace ^ SWEEP_PHASE_MASK);
    }

    pub(in crate::apu) fn set_phase(&mut self, phase: u8) {
        self.phase = phase;
        self.timer = if phase == SWEEP_PHASE_BOUNDARY {
            SWEEP_TIMER_RELOAD
        } else {
            SWEEP_PHASE_BOUNDARY - phase
        };
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub(in crate::apu) struct Channel1State {
    nr10: u8,
    nr11: u8,
    nr12: u8,
    nr13: u8,
    nr14: u8,
    pub(in crate::apu) pulse: PulseChannelState,
    pub(in crate::apu) sweep: Channel1SweepState,
    /// Test-only mirror of the global Apu sub-cycle scheduler. The unit tests
    /// drive `tick_fast_timer()` directly without going through `Apu::tick_t_cycle`,
    /// so the channel needs its own copy of `apu_clock` and `t_cycle_phase` to
    /// keep the canonical recalc pipeline ticking with sub-M-cycle precision.
    #[cfg(test)]
    #[serde(default)]
    test_apu_clock: u8,
    #[cfg(test)]
    #[serde(default)]
    test_t_cycle_phase: u8,
}

impl Channel1State {
    pub(in crate::apu) fn read_register(&self, register: Channel1Register) -> u8 {
        match register {
            Channel1Register::Nr10 => self.read_nr10(),
            Channel1Register::Nr11 => self.read_nr11(),
            Channel1Register::Nr12 => self.nr12,
            Channel1Register::Nr13 => NR13_WRITE_ONLY_READ_VALUE,
            Channel1Register::Nr14 => self.read_nr14(),
        }
    }

    pub(in crate::apu) fn write_register(
        &mut self,
        register: Channel1Register,
        value: u8,
        context: Channel1Context,
        frame_sequencer_phase: FrameSequencerPhase,
    ) {
        match register {
            Channel1Register::Nr10 => self.write_nr10(value, context),
            Channel1Register::Nr11 => self.write_nr11(value),
            Channel1Register::Nr12 => {
                self.write_nr12(value, context.console_model, context.revision);
            }
            Channel1Register::Nr13 => self.write_nr13(value, context),
            Channel1Register::Nr14 => self.write_nr14(value, context, frame_sequencer_phase),
        }
    }

    pub(in crate::apu) fn write_powered_off_register(
        &mut self,
        register: Channel1Register,
        value: u8,
        console_model: ConsoleModel,
    ) {
        if !console_model.is_dmg_family() {
            return;
        }

        if matches!(register, Channel1Register::Nr11) {
            self.write_length_while_powered_off(value);
        }
    }

    fn read_nr10(&self) -> u8 {
        self.nr10 | NR10_FORCED_HIGH_MASK
    }

    fn read_nr11(&self) -> u8 {
        (self.nr11 & PULSE_DUTY_MASK) | NR11_WRITE_ONLY_MASK
    }

    fn read_nr14(&self) -> u8 {
        (self.nr14 & NR14_READ_MASK) | NR14_FORCED_HIGH_MASK
    }

    /// Splits the channel into its sweep unit and the state that the unit drives.
    fn sweep_with_port(&mut self) -> (&mut Channel1SweepState, SweepPort<'_>) {
        (
            &mut self.sweep,
            SweepPort {
                nr10: self.nr10,
                nr13: &mut self.nr13,
                nr14: &mut self.nr14,
                runtime: &mut self.pulse.runtime,
            },
        )
    }

    fn write_nr10(&mut self, value: u8, context: Channel1Context) {
        let old_nr10 = self.nr10;
        self.nr10 = value & NR10_WRITABLE_MASK;
        let (sweep, mut port) = self.sweep_with_port();
        sweep.write_nr10(context, old_nr10, &mut port);
    }

    fn write_nr11(&mut self, value: u8) {
        self.nr11 = value;
        self.pulse.apply_length_duty_write(value);
    }

    fn write_nr12(&mut self, value: u8, console_model: ConsoleModel, revision: HardwareRevision) {
        self.pulse
            .apply_live_envelope_write_effect(console_model, revision, value);
        self.nr12 = value;
        self.pulse.apply_dac_enabled(self.derived_dac_enabled());
    }

    fn write_nr13(&mut self, value: u8, context: Channel1Context) {
        if self.sweep.blocks_period_write(context) {
            return;
        }
        self.nr13 = value;
        if context.is_cgb() {
            self.pulse
                .reload_period_after_write_if_just_sampled(context.revision, self.period_value());
        }
    }

    fn write_nr14(
        &mut self,
        value: u8,
        context: Channel1Context,
        frame_sequencer_phase: FrameSequencerPhase,
    ) {
        let effective_value = if self.sweep.blocks_period_write(context) {
            (value & !PERIOD_HIGH_MASK) | (self.nr14 & PERIOD_HIGH_MASK)
        } else {
            value
        };

        let mut write_plan = begin_nrx4_write(
            &mut self.nr14,
            effective_value,
            NRX4_WRITABLE_MASK,
            frame_sequencer_phase,
            self.pulse.length_enabled,
        );

        if write_plan.context.trigger {
            write_plan.observe_trigger_reloaded_zero_length(
                self.trigger(context, write_plan.context.next_step_clocks_envelope),
            );
            write_plan.observe_length_enabled_after_trigger(self.pulse.length_enabled);
        } else {
            let (sweep, port) = self.sweep_with_port();
            if sweep.recalculation.reload_countdown > 0
                && sweep.recalculation.reload_period_reloaded
            {
                let increment = match port.shift() {
                    0 => 0,
                    shift => port.period() >> shift,
                };
                sweep.recalculation.increment = port.addend(increment);
            }
            if context.is_cgb() {
                self.pulse.reload_period_after_write_if_just_sampled(
                    context.revision,
                    self.period_value(),
                );
            }
        }

        self.pulse.length_enabled = write_plan.context.length_enabled;
        self.pulse.apply_extra_length_clocking_on_nrx4_write(
            context.revision,
            write_plan.was_length_enabled,
            write_plan.context.next_step_clocks_length,
            write_plan.context.trigger,
            write_plan.trigger_reloaded_zero_length,
        );
    }

    pub(in crate::apu) fn apply_powered_startup(
        &mut self,
        nr10: u8,
        nr11: u8,
        nr12: u8,
        nr13: u8,
        nr14: u8,
        active: bool,
    ) {
        self.nr10 = nr10 & NR10_WRITABLE_MASK;
        self.nr11 = nr11;
        self.nr12 = nr12;
        self.nr13 = nr13;
        self.nr14 = nr14 & NRX4_WRITABLE_MASK;
        self.pulse.apply_channel_startup(
            self.nr11,
            self.nr12,
            self.nr14,
            self.period_value(),
            self.derived_dac_enabled(),
            active,
        );
        self.sweep
            .apply_powered_startup(self.nr10, self.period_value(), self.pulse.runtime.active);
    }

    pub(in crate::apu) fn write_length_while_powered_off(&mut self, value: u8) {
        self.pulse.write_length_counter_while_powered_off(value);
    }

    pub(in crate::apu) fn power_off_registers(&mut self, console_model: ConsoleModel) {
        self.nr10 = 0;
        self.nr11 = 0;
        self.nr12 = 0;
        self.nr13 = 0;
        self.nr14 = 0;
        self.pulse.power_off(console_model);
        self.sweep.clear();
    }

    fn derived_dac_enabled(&self) -> bool {
        self.nr12 & DAC_ENABLE_REGISTER_MASK != 0
    }

    pub(in crate::apu) fn period_value(&self) -> u16 {
        pulse_period_from_registers(self.nr13, self.nr14)
    }

    pub(in crate::apu) fn runtime_state(&self) -> ChannelRuntimeState {
        self.pulse.runtime_state()
    }

    pub(in crate::apu) fn current_digital_output(&self) -> u8 {
        self.pulse.current_digital_output()
    }

    pub(in crate::apu) fn mark_powered_on(&mut self) {
        self.pulse.mark_powered_on();
    }

    fn trigger(&mut self, context: Channel1Context, next_step_clocks_envelope: bool) -> bool {
        let period_value = self.period_value();
        let trigger_reloaded_zero_length = self.pulse.trigger(
            context.revision,
            context.speed_mode,
            period_value,
            self.nr12,
            next_step_clocks_envelope,
        );
        self.sweep.trigger(context, self.nr10, period_value);
        trigger_reloaded_zero_length
    }

    #[cfg(test)]
    fn dmg_test_context(t_cycle_phase: u8) -> Channel1Context {
        Channel1Context {
            console_model: ConsoleModel::GameBoy,
            revision: ConsoleModel::GameBoy.default_revision(),
            speed_mode: CgbSpeedMode::Normal,
            t_cycle_phase,
        }
    }

    /// Clocks the sweep of a DMG channel that the test drives with `tick_fast_timer`.
    #[cfg(test)]
    pub(in crate::apu) fn clock_dmg_sweep(&mut self) {
        self.clock_sweep(Self::dmg_test_context(self.test_t_cycle_phase));
    }

    #[cfg(test)]
    pub(in crate::apu) fn tick_fast_timer(&mut self) {
        // Simulate the global APU sub-cycle scheduler the same way
        // `Apu::tick_t_cycle_for_speed` would: increment t_cycle_phase per
        // call, and increment apu_clock on the even sub-phases. The channel
        // owns its own copy of these counters so the unit tests can drive the
        // pipeline without wiring in the global APU.
        let t_cycle_phase = self.test_t_cycle_phase;
        if t_cycle_phase & 0x01 == 0 {
            self.test_apu_clock = (self.test_apu_clock + 1) & 0x03;
        }
        self.test_t_cycle_phase = (t_cycle_phase + 1) & 0x03;
        self.tick_fast_timer_with_clock_gate(
            Self::dmg_test_context(t_cycle_phase),
            true,
            self.test_apu_clock,
        );
    }

    pub(in crate::apu) fn tick_fast_timer_with_clock_gate(
        &mut self,
        context: Channel1Context,
        clock_period_timer: bool,
        apu_clock: u8,
    ) {
        if clock_period_timer {
            let (sweep, mut port) = self.sweep_with_port();
            sweep.tick(context, apu_clock, &mut port);
        }
        self.pulse
            .tick_fast_timer_with_clock_gate(self.period_value(), clock_period_timer);
    }

    pub(in crate::apu) fn clock_length(&mut self) {
        self.pulse.clock_length();
    }

    pub(in crate::apu) fn clock_envelope(&mut self) {
        self.pulse.clock_envelope();
    }

    pub(in crate::apu) fn clock_cgb_live_write_pending_even_envelope_tick(&mut self) {
        self.pulse.clock_cgb_live_write_pending_even_envelope_tick();
    }

    pub(in crate::apu) fn clock_sweep(&mut self, context: Channel1Context) {
        let (sweep, mut port) = self.sweep_with_port();
        sweep.clock(context, &mut port);
    }
}
