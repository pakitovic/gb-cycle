use crate::model::{ConsoleModel, HardwareRevision};
use crate::speed::CgbSpeedMode;

use super::frame_sequencer::FrameSequencerPhase;

pub(super) const CHANNEL_COUNT: usize = 4;
pub(super) const CHANNEL_ACTIVE_CH1: u8 = 0x01;
pub(super) const CHANNEL_ACTIVE_CH2: u8 = 0x02;
pub(super) const CHANNEL_ACTIVE_CH3: u8 = 0x04;
pub(super) const CHANNEL_ACTIVE_CH4: u8 = 0x08;
pub(super) const CHANNEL_ACTIVE_MASK: u8 = 0x0F;
pub(super) const CHANNEL_MASKS: [u8; CHANNEL_COUNT] = [
    CHANNEL_ACTIVE_CH1,
    CHANNEL_ACTIVE_CH2,
    CHANNEL_ACTIVE_CH3,
    CHANNEL_ACTIVE_CH4,
];
pub(super) const APU_UNMAPPED_READ_VALUE: u8 = 0xFF;
pub(super) const NR10_FORCED_HIGH_MASK: u8 = 0x80;
pub(super) const NR10_WRITABLE_MASK: u8 = !NR10_FORCED_HIGH_MASK;
pub(super) const NR11_WRITE_ONLY_MASK: u8 = 0x3F;
pub(super) const NR13_WRITE_ONLY_READ_VALUE: u8 = 0xFF;
pub(super) const NR23_WRITE_ONLY_READ_VALUE: u8 = 0xFF;
pub(super) const NR14_READ_MASK: u8 = 0x40;
pub(super) const NR14_FORCED_HIGH_MASK: u8 = 0xBF;
pub(super) const NR30_FORCED_HIGH_MASK: u8 = 0x7F;
pub(super) const NR31_WRITE_ONLY_READ_VALUE: u8 = 0xFF;
pub(super) const NR32_READ_MASK: u8 = 0x60;
pub(super) const NR32_FORCED_HIGH_MASK: u8 = 0x9F;
pub(super) const NR33_WRITE_ONLY_READ_VALUE: u8 = 0xFF;
pub(super) const NR41_WRITE_ONLY_READ_VALUE: u8 = 0xFF;
pub(super) const NR44_READ_MASK: u8 = 0x40;
pub(super) const NR44_FORCED_HIGH_MASK: u8 = 0xBF;
pub(super) const NR52_FORCED_HIGH_MASK: u8 = 0x70;
pub(super) const NR52_MASTER_POWER_BIT: u8 = 0x80;
pub(super) const NR30_DAC_POWER_BIT: u8 = 0x80;
pub(super) const CHANNEL_TRIGGER_BIT: u8 = 0x80;
pub(super) const LENGTH_ENABLE_BIT: u8 = 0x40;
pub(super) const NR50_VIN_LEFT_BIT: u8 = 0x80;
pub(super) const NR50_VIN_RIGHT_BIT: u8 = 0x08;
pub(super) const NR51_RIGHT_ROUTE_CH1_BIT: u8 = 0x01;
pub(super) const NR51_RIGHT_ROUTE_CH2_BIT: u8 = 0x02;
pub(super) const NR51_RIGHT_ROUTE_CH3_BIT: u8 = 0x04;
pub(super) const NR51_RIGHT_ROUTE_CH4_BIT: u8 = 0x08;
pub(super) const NR51_LEFT_ROUTE_CH1_BIT: u8 = 0x10;
pub(super) const NR51_LEFT_ROUTE_CH2_BIT: u8 = 0x20;
pub(super) const NR51_LEFT_ROUTE_CH3_BIT: u8 = 0x40;
pub(super) const NR51_LEFT_ROUTE_CH4_BIT: u8 = 0x80;
pub(super) const NR51_LEFT_ROUTE_BITS: [u8; CHANNEL_COUNT] = [
    NR51_LEFT_ROUTE_CH1_BIT,
    NR51_LEFT_ROUTE_CH2_BIT,
    NR51_LEFT_ROUTE_CH3_BIT,
    NR51_LEFT_ROUTE_CH4_BIT,
];
pub(super) const NR51_RIGHT_ROUTE_BITS: [u8; CHANNEL_COUNT] = [
    NR51_RIGHT_ROUTE_CH1_BIT,
    NR51_RIGHT_ROUTE_CH2_BIT,
    NR51_RIGHT_ROUTE_CH3_BIT,
    NR51_RIGHT_ROUTE_CH4_BIT,
];
pub(super) const NRX4_WRITABLE_MASK: u8 = 0x47;
pub(super) const NR44_WRITABLE_MASK: u8 = 0x40;
pub(super) const PERIOD_HIGH_MASK: u8 = 0x07;
pub(super) const PULSE_DUTY_MASK: u8 = 0xC0;
pub(super) const PULSE_DUTY_SHIFT: u8 = 6;
pub(super) const PULSE_DUTY_STEP_MASK: u8 = 0x07;
/// The pulse generators step on a `1` MHz clock: four APU clocks.
pub(super) const CGB_PULSE_GENERATOR_PHASE_MASK: u8 = 0x03;
pub(super) const PULSE_INACTIVE_TRIGGER_DELAY_BASE_T_CYCLES: u16 = 8;
pub(super) const PULSE_ACTIVE_RETRIGGER_DELAY_BASE_T_CYCLES: u16 = 4;
/// Extra APU clocks before an inactive pulse channel starts in double speed on CPU-CGB-C and older.
const EARLY_CGB_DOUBLE_SPEED_PULSE_START_CLOCKS: u16 = 4;
pub(super) const PULSE_LENGTH_LOAD_MASK: u8 = 0x3F;
pub(super) const PULSE_PERIOD_TIMER_LOW_BITS_MASK: u16 = 0x03;
const HALF_PULSE_GENERATOR_CLOCK: u16 = 2;
pub(super) const SWEEP_PACE_MASK: u8 = 0x70;
pub(super) const SWEEP_PACE_SHIFT: u8 = 4;
pub(super) const SWEEP_DIRECTION_BIT: u8 = 0x08;
pub(super) const SWEEP_SHIFT_MASK: u8 = 0x07;
pub(super) const SWEEP_PHASE_MASK: u8 = 0x07;
pub(super) const SWEEP_PHASE_BOUNDARY: u8 = 7;
pub(super) const SWEEP_TIMER_RELOAD: u8 = 8;
pub(super) const POWER_ON_DIV_APU_SIGNAL_HIGH_PHASE: u8 = 7;
#[cfg(test)]
pub(super) const DMG_SWEEP_RECALC_TICK_T_CYCLES: u16 = 4;
pub(super) const SWEEP_TRIGGER_TARGET_COUNTER_BASE: u8 = 2;
pub(super) const DAC_ENABLE_REGISTER_MASK: u8 = 0xF8;
pub(super) const DAC_DIGITAL_OUTPUT_MASK: u8 = 0x0F;
pub(super) const ENVELOPE_INITIAL_VOLUME_MASK: u8 = 0xF0;
pub(super) const ENVELOPE_INITIAL_VOLUME_SHIFT: u8 = 4;
pub(super) const ENVELOPE_DIRECTION_BIT: u8 = 0x08;
pub(super) const ENVELOPE_PACE_MASK: u8 = 0x07;
pub(super) const NR50_VOLUME_MASK: u8 = 0x07;
pub(super) const NR50_LEFT_VOLUME_SHIFT: u8 = 4;
pub(super) const NR50_VOLUME_BIAS: i32 = 1;
pub(super) const NR50_MAX_VOLUME_FACTOR: i32 = NR50_VOLUME_MASK as i32 + NR50_VOLUME_BIAS;
#[cfg(test)]
pub(super) const NR50_MAX_VOLUME_BOTH: u8 =
    (NR50_VOLUME_MASK << NR50_LEFT_VOLUME_SHIFT) | NR50_VOLUME_MASK;
pub(super) const PULSE_LENGTH_COUNTER_RELOAD: u8 = 64;
pub(super) const WAVE_LENGTH_COUNTER_RELOAD: u16 = 256;
pub(super) const PULSE_PERIOD_MAX: u16 = 0x07FF;
pub(super) const MAX_ENVELOPE_VOLUME: u8 = 0x0F;
pub(super) const WAVE_RAM_LEN: usize = 0x10;
pub(super) const WAVE_SAMPLE_COUNT: u8 = 32;
pub(super) const WAVE_RAM_INACCESSIBLE_READ_VALUE: u8 = 0xFF;

pub(super) const WAVE_TRIGGER_STARTUP_DELAY_T_CYCLES: u16 = 6;
pub(super) const WAVE_SAMPLE_BYTE_SHIFT: u8 = 1;
pub(super) const WAVE_SAMPLE_LOW_BIT: u8 = 0x01;
pub(super) const WAVE_SAMPLE_NIBBLE_MASK: u8 = 0x0F;
pub(super) const WAVE_HIGH_NIBBLE_SHIFT: u8 = 4;
pub(super) const WAVE_RETRIGGER_CORRUPTION_BLOCK_MASK: usize = 0x03;
pub(super) const WAVE_RETRIGGER_CORRUPTION_BLOCK_LEN: usize = 4;
pub(super) const WAVE_FETCH_DUE_WINDOW_T_CYCLES: u16 = 2;
pub(super) const WAVE_OUTPUT_LEVEL_SHIFT: u8 = 5;
pub(super) const WAVE_OUTPUT_LEVEL_HALF_SHIFT: u8 = 1;
pub(super) const WAVE_OUTPUT_LEVEL_QUARTER_SHIFT: u8 = 2;
pub(super) const NOISE_LFSR_INITIAL_STATE: u16 = 0x0000;
pub(super) const NOISE_CLOCK_SHIFT_SHIFT: u8 = 4;
pub(super) const NOISE_CLOCK_SHIFT_MASK: u8 = 0x0F;
pub(super) const NOISE_SHORT_WIDTH_BIT: u8 = 0x08;
pub(super) const NOISE_DIVIDER_CODE_MASK: u8 = 0x07;
pub(super) const NOISE_COUNTER_MASK: u16 = 0x3FFF;
pub(super) const NOISE_LFSR_OUTPUT_BIT: u8 = 0;
pub(super) const NOISE_LFSR_TAP_BIT: u8 = 1;
pub(super) const NOISE_LFSR_FEEDBACK_BIT: u8 = 14;
pub(super) const NOISE_LFSR_SHORT_WIDTH_FEEDBACK_BIT: u8 = 6;
pub(super) const ANALOG_ONE: i32 = 15_000_000;
pub(super) const DAC_ANALOG_STEP: i32 = 2_000_000;
pub(super) const DMG_FAMILY_HPF_CHARGE_FACTOR_NUMERATOR: i64 = 999_958;
pub(super) const MGB_CGB_HPF_CHARGE_FACTOR_NUMERATOR: i64 = 998_943;
pub(super) const HPF_CHARGE_FACTOR_DENOMINATOR: i64 = 1_000_000;
pub const DMG_FAMILY_APU_CAPTURE_CLOCK_HZ: u32 = 4_194_304;
pub(super) const MAX_ROUTED_CHANNELS_PER_OUTPUT_BUS: i32 = CHANNEL_COUNT as i32;
pub(super) const APU_INTERNAL_MAX_ABS_OUTPUT_SAMPLE: i32 =
    ANALOG_ONE * MAX_ROUTED_CHANNELS_PER_OUTPUT_BUS * NR50_MAX_VOLUME_FACTOR;
const APU_HOST_PCM_REFERENCE_MAX_ABS_I16: i32 = 16_320;
pub const APU_HOST_MAX_ABS_SAMPLE: i32 = ((APU_INTERNAL_MAX_ABS_OUTPUT_SAMPLE as i64
    * i16::MAX as i64)
    / APU_HOST_PCM_REFERENCE_MAX_ABS_I16 as i64) as i32;
pub(super) const DMG_FAMILY_APU_CAPTURE_CLOCK_HZ_U64: u64 = DMG_FAMILY_APU_CAPTURE_CLOCK_HZ as u64;

pub(super) const PULSE_DUTY_PATTERNS: [[bool; 8]; 4] = [
    [false, false, false, false, false, false, false, true],
    [true, false, false, false, false, false, false, true],
    [true, false, false, false, false, true, true, true],
    [false, true, true, true, true, true, true, false],
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum WaveRamMmioPolicy {
    DmgCurrentByteDuringFetchOnly,
    CgbCurrentByteWhileActive,
    AgbInaccessibleWhileActive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum ExtraLengthClockingPolicy {
    RequiresLengthEnable,
    IgnoresWrittenLengthEnable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct Nrx4WriteContext {
    pub(super) trigger: bool,
    pub(super) length_enabled: bool,
    pub(super) next_step_clocks_length: bool,
    pub(super) next_step_clocks_envelope: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct Nrx4WritePlan {
    pub(super) context: Nrx4WriteContext,
    pub(super) was_length_enabled: bool,
    pub(super) trigger_reloaded_zero_length: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct ExtraLengthClockingContext {
    pub(super) revision: HardwareRevision,
    pub(super) length_enabled: bool,
    pub(super) was_length_enabled: bool,
    pub(super) next_step_clocks_length: bool,
    pub(super) trigger: bool,
    pub(super) trigger_reloaded_zero_length: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub(in crate::apu) struct EnvelopeState {
    initial_volume: u8,
    increase: bool,
    pace: u8,
    pub(in crate::apu) automatic_updates_enabled: bool,
    pub(in crate::apu) timer: u8,
    pub(in crate::apu) current_volume: u8,
    #[serde(default)]
    cgb_live_write_short_reload: bool,
    #[serde(default)]
    cgb_live_write_pending_even_tick: bool,
}

impl EnvelopeState {
    pub(in crate::apu) fn apply_write(&mut self, value: u8) {
        decode_envelope_register(
            value,
            &mut self.initial_volume,
            &mut self.increase,
            &mut self.pace,
        );
    }

    pub(in crate::apu) fn apply_live_write_effect(
        &mut self,
        console_model: ConsoleModel,
        revision: HardwareRevision,
        active: bool,
        value: u8,
    ) {
        if !active {
            return;
        }

        if console_model.is_cgb_family() {
            let old_value = encode_envelope_register(self.initial_volume, self.increase, self.pace);
            let old_pace = self.pace;
            let old_increase = self.increase;
            let volume_updates_locked = self.pace != 0 && !self.automatic_updates_enabled;
            for (from, to) in cgb_envelope_write_steps(revision, old_value, value) {
                apply_cgb_zombie_mode_write(
                    &mut self.current_volume,
                    to,
                    from,
                    volume_updates_locked,
                );
            }
            self.apply_write(value);
            self.cgb_live_write_short_reload = false;
            self.cgb_live_write_pending_even_tick = false;
            self.automatic_updates_enabled = self.pace != 0 && !volume_updates_locked;
            if old_pace == 0 && self.pace != 0 && !volume_updates_locked {
                // Native CGB treats the enable-side live write as a normal envelope timer reload
                // unless the zombie-mode write also flips direction. Direction flips keep the
                // short first reload observed by the CGB NRx2 glitch tests, while same-direction
                // enables let the pending even DIV-APU tick consume the newly selected pace.
                self.timer = if old_increase == self.increase {
                    self.pace
                } else {
                    1
                };
                self.cgb_live_write_short_reload = true;
                self.cgb_live_write_pending_even_tick = true;
            }
        } else {
            apply_consistent_zombie_mode_increment(&mut self.current_volume, self.pace, value);
            // The running envelope reads its direction and pace live, so a pace of `0` freezes the volume without a trigger. Whether a non-zero pace restarts an envelope that was triggered with pace `0` is still open.
            self.increase = value & ENVELOPE_DIRECTION_BIT != 0;
            self.pace = value & ENVELOPE_PACE_MASK;
        }
    }

    pub(in crate::apu) fn reload(&mut self, next_step_clocks_envelope: bool) {
        self.automatic_updates_enabled = self.pace != 0;
        self.timer = envelope_timer_reload(self.pace) + u8::from(next_step_clocks_envelope);
        self.current_volume = self.initial_volume;
        self.cgb_live_write_short_reload = false;
        self.cgb_live_write_pending_even_tick = false;
    }

    /// State of a decreasing envelope that has already reached volume `0`.
    pub(in crate::apu) fn finish_decay(&mut self) {
        self.current_volume = 0;
        self.automatic_updates_enabled = false;
    }

    pub(in crate::apu) fn clock(&mut self) {
        clock_envelope_unit(
            self.pace,
            self.increase,
            &mut self.timer,
            &mut self.current_volume,
            &mut self.automatic_updates_enabled,
            &mut self.cgb_live_write_short_reload,
        );
    }

    pub(in crate::apu) fn clock_cgb_live_write_pending_even_tick(&mut self) {
        if !self.cgb_live_write_pending_even_tick {
            return;
        }

        self.cgb_live_write_pending_even_tick = false;
        self.clock();
    }
}

pub(super) fn wave_ram_mmio_policy(console_model: ConsoleModel) -> WaveRamMmioPolicy {
    if console_model.is_dmg_family() {
        WaveRamMmioPolicy::DmgCurrentByteDuringFetchOnly
    } else if matches!(console_model, ConsoleModel::GameBoyAdvance) {
        WaveRamMmioPolicy::AgbInaccessibleWhileActive
    } else {
        WaveRamMmioPolicy::CgbCurrentByteWhileActive
    }
}

pub(super) const fn extra_length_clocking_policy(
    revision: HardwareRevision,
) -> ExtraLengthClockingPolicy {
    match revision {
        HardwareRevision::CpuCgb0 | HardwareRevision::CpuCgbA | HardwareRevision::CpuCgbB => {
            ExtraLengthClockingPolicy::IgnoresWrittenLengthEnable
        }
        _ => ExtraLengthClockingPolicy::RequiresLengthEnable,
    }
}

/// CPU-CGB-B needs one more length-less `NR34` write than CPU-CGB-0 to silence CH3.
///
/// SameSuite `channel_3_extra_length_clocking-cgbB` is the only evidence, and it does not tell which write is the inert one. gb-cycle lets the counter reach zero first and silences the channel on the following write, which needs no extra state: an active CH3 never holds a zero counter otherwise.
pub(super) const fn wave_extra_length_clocking_disables_late(revision: HardwareRevision) -> bool {
    matches!(revision, HardwareRevision::CpuCgbB)
}

pub(super) const fn pulse_period_from_registers(period_low: u8, period_high: u8) -> u16 {
    ((((period_high & PERIOD_HIGH_MASK) as u16) << 8) | period_low as u16) & PULSE_PERIOD_MAX
}

pub(super) const fn pulse_length_counter_from_load(value: u8) -> u8 {
    PULSE_LENGTH_COUNTER_RELOAD - (value & PULSE_LENGTH_LOAD_MASK)
}

pub(super) const fn pulse_timer_reload(period_value: u16) -> u16 {
    (2048 - (period_value & PULSE_PERIOD_MAX)) * 4
}

pub(super) const fn pulse_timer_reload_preserving_trigger_phase(
    period_value: u16,
    current_period_timer: u16,
) -> u16 {
    let reload = pulse_timer_reload(period_value);
    let preserved_phase = (4 - (current_period_timer & PULSE_PERIOD_TIMER_LOW_BITS_MASK))
        & PULSE_PERIOD_TIMER_LOW_BITS_MASK;
    reload - preserved_phase
}

/// A period write reloads a pulse timer that has just sampled its duty step only inside this window. CPU-CGB-D and CPU-CGB-E keep it open one APU clock longer than every other revision, AGB included (SameSuite `channel_1_freq_change_timing-*`).
pub(super) const fn pulse_reload_min_clocks_remaining(revision: HardwareRevision) -> u8 {
    match revision {
        HardwareRevision::CpuCgbD | HardwareRevision::CpuCgbE => 1,
        _ => 2,
    }
}

pub(super) const fn pulse_trigger_delay_t_cycles(
    revision: HardwareRevision,
    speed_mode: CgbSpeedMode,
    was_active: bool,
    power_on_clock_phase: u8,
) -> u16 {
    match (was_active, speed_mode) {
        (true, CgbSpeedMode::Normal) => PULSE_ACTIVE_RETRIGGER_DELAY_BASE_T_CYCLES,
        (true, CgbSpeedMode::Double) => PULSE_ACTIVE_RETRIGGER_DELAY_BASE_T_CYCLES * 2,
        (false, CgbSpeedMode::Normal) => PULSE_INACTIVE_TRIGGER_DELAY_BASE_T_CYCLES,
        (false, CgbSpeedMode::Double) => {
            let phase = (power_on_clock_phase & CGB_PULSE_GENERATOR_PHASE_MASK) as u16;
            let clocks = if revision.is_cgb_c_or_older() {
                PULSE_INACTIVE_TRIGGER_DELAY_BASE_T_CYCLES
                    + EARLY_CGB_DOUBLE_SPEED_PULSE_START_CLOCKS
                    - phase
            } else {
                PULSE_INACTIVE_TRIGGER_DELAY_BASE_T_CYCLES + phase
            };
            clocks * 2
        }
    }
}

/// Restart delay of a pulse channel that a trigger finds running in double speed on CPU-CGB-D and later.
///
/// The low bits of the period timer hold the phase of the `1` MHz generator clock. A trigger half a period after that clock waits for the one after the next. DocBoy `double_speed_apu_ch1_retrigger_same_period_75_*` pins it on CPU-CGB-D.
pub(super) const fn later_cgb_double_speed_restart_delay(period_timer: u16) -> u16 {
    let delay = PULSE_ACTIVE_RETRIGGER_DELAY_BASE_T_CYCLES * 2;
    if period_timer & PULSE_PERIOD_TIMER_LOW_BITS_MASK == HALF_PULSE_GENERATOR_CLOCK {
        delay * 2
    } else {
        delay
    }
}

/// The same delay when the period timer has not counted since the previous trigger.
///
/// The channel then starts over like an inactive one, on the generator clock that the previous delay was heading for. DocBoy `double_speed_apu_ch1_retrigger_same_period_75_0_*` and `_1_*` pin it on CPU-CGB-D.
pub(super) const fn later_cgb_double_speed_restart_delay_before_first_tick(
    pending_delay_t_cycles: u16,
) -> u16 {
    let generator_clock_t_cycles = (PULSE_PERIOD_TIMER_LOW_BITS_MASK + 1) * 2;
    PULSE_INACTIVE_TRIGGER_DELAY_BASE_T_CYCLES * 2
        + pending_delay_t_cycles % generator_clock_t_cycles
}

/// Whether a retrigger also moves the duty step on CPU-CGB-D and CPU-CGB-E.
///
/// It does when bit `10` is clear both in the new period and in the `1` MHz periods left on the timer, as in SameBoy. DocBoy `double_speed_apu_ch1_period_sweep_change_period_nr14_during_recalc_delay12243_period_*` shows it on CPU-CGB-D.
pub(super) const fn cgb_retrigger_advances_duty(
    revision: HardwareRevision,
    period_value: u16,
    period_timer: u16,
) -> bool {
    const PERIOD_TOP_BIT: u16 = 0x400;
    matches!(
        revision,
        HardwareRevision::CpuCgbD | HardwareRevision::CpuCgbE
    ) && period_value & PERIOD_TOP_BIT == 0
        && (period_timer >> 2) & PERIOD_TOP_BIT == 0
}

/// APU clocks until the running period still ends after an active retrigger, or `0` when the retrigger cancels it.
///
/// The retrigger reloads the period timer only after its restart delay, so a duty step due inside that delay still happens. Gambatte `speedchange*_ch1_*duty0_pos6_to_pos7_timing*` and `sound/ch1_duty0_pos6_to_pos7_timing_ds_*` pin the last clock that counts.
///
/// On CPU-CGB-D and later only double speed shows it, when half a generator clock is left. DocBoy `double_speed_apu_ch1_retrigger_same_period_75_8_*` and `_16_*` pin it on CPU-CGB-D.
pub(super) const fn cgb_pulse_interrupted_period_clocks(
    revision: HardwareRevision,
    speed_mode: CgbSpeedMode,
    period_timer: u16,
) -> u8 {
    let period_ends = match (revision.is_cgb_c_or_older(), speed_mode) {
        (true, CgbSpeedMode::Normal) => period_timer <= 3,
        (true, CgbSpeedMode::Double) => period_timer <= 4,
        (false, CgbSpeedMode::Normal) => false,
        (false, CgbSpeedMode::Double) => period_timer == HALF_PULSE_GENERATOR_CLOCK,
    };
    if period_ends { period_timer as u8 } else { 0 }
}

pub(super) const fn wave_length_counter_from_load(value: u8) -> u16 {
    WAVE_LENGTH_COUNTER_RELOAD - value as u16
}

pub(super) const fn wave_timer_reload(period_value: u16) -> u16 {
    (2048 - (period_value & PULSE_PERIOD_MAX)) * 2
}

pub(super) const fn noise_divisor_base(clock_divider_code: u8) -> u32 {
    match clock_divider_code & NOISE_DIVIDER_CODE_MASK {
        0 => 8,
        1 => 16,
        2 => 32,
        3 => 48,
        4 => 64,
        5 => 80,
        6 => 96,
        _ => 112,
    }
}

pub(super) const fn noise_timer_reload(clock_shift: u8, clock_divider_code: u8) -> u32 {
    noise_divisor_base(clock_divider_code) << (clock_shift & NOISE_CLOCK_SHIFT_MASK)
}

pub(super) const fn noise_counter_timer_reload(clock_divider_code: u8) -> u32 {
    let divisor = ((clock_divider_code & NOISE_DIVIDER_CODE_MASK) as u32) << 2;
    if divisor == 0 { 2 } else { divisor }
}

pub(super) const fn noise_clocking_suppressed(clock_shift: u8) -> bool {
    clock_shift >= 14
}

pub(super) const fn noise_counter_bit(counter: u16, clock_shift: u8) -> bool {
    if noise_clocking_suppressed(clock_shift) {
        false
    } else {
        counter & (1 << (clock_shift & NOISE_CLOCK_SHIFT_MASK)) != 0
    }
}

pub(super) const fn nrx4_write_context(
    value: u8,
    frame_sequencer_phase: FrameSequencerPhase,
) -> Nrx4WriteContext {
    Nrx4WriteContext {
        trigger: value & CHANNEL_TRIGGER_BIT != 0,
        length_enabled: value & LENGTH_ENABLE_BIT != 0,
        next_step_clocks_length: frame_sequencer_phase.next_step_clocks_length(),
        next_step_clocks_envelope: frame_sequencer_phase.next_step_clocks_envelope(),
    }
}

pub(super) fn begin_nrx4_write(
    register: &mut u8,
    value: u8,
    writable_mask: u8,
    frame_sequencer_phase: FrameSequencerPhase,
    was_length_enabled: bool,
) -> Nrx4WritePlan {
    *register = value & writable_mask;

    Nrx4WritePlan {
        context: nrx4_write_context(value, frame_sequencer_phase),
        was_length_enabled,
        trigger_reloaded_zero_length: false,
    }
}

impl Nrx4WritePlan {
    pub(super) fn observe_trigger_reloaded_zero_length(
        &mut self,
        trigger_reloaded_zero_length: bool,
    ) {
        self.trigger_reloaded_zero_length = trigger_reloaded_zero_length;
    }

    pub(super) fn observe_length_enabled_after_trigger(&mut self, length_enabled: bool) {
        self.was_length_enabled = length_enabled;
    }
}

pub(super) const fn envelope_timer_reload(envelope_pace: u8) -> u8 {
    if envelope_pace == 0 { 8 } else { envelope_pace }
}

pub(super) fn decode_envelope_register(
    value: u8,
    initial_volume: &mut u8,
    envelope_increase: &mut bool,
    envelope_pace: &mut u8,
) {
    *initial_volume = (value & ENVELOPE_INITIAL_VOLUME_MASK) >> ENVELOPE_INITIAL_VOLUME_SHIFT;
    *envelope_increase = value & ENVELOPE_DIRECTION_BIT != 0;
    *envelope_pace = value & ENVELOPE_PACE_MASK;
}

pub(super) const fn encode_envelope_register(
    initial_volume: u8,
    envelope_increase: bool,
    envelope_pace: u8,
) -> u8 {
    ((initial_volume & MAX_ENVELOPE_VOLUME) << ENVELOPE_INITIAL_VOLUME_SHIFT)
        | if envelope_increase {
            ENVELOPE_DIRECTION_BIT
        } else {
            0
        }
        | (envelope_pace & ENVELOPE_PACE_MASK)
}

pub(super) const fn envelope_write_uses_consistent_zombie_increment(value: u8) -> bool {
    value & (ENVELOPE_DIRECTION_BIT | ENVELOPE_PACE_MASK) == ENVELOPE_DIRECTION_BIT
}

pub(super) fn apply_consistent_zombie_mode_increment(
    current_volume: &mut u8,
    old_pace: u8,
    value: u8,
) {
    // Pan Docs only documents increase+pace=0 as consistent across tested units; the broader
    // zombie-mode matrix remains revision-specific and is tracked separately. The volume does
    // not move when the old pace is not zero (Gambatte `ch2_init_env_counter_timing_1`).
    if old_pace != 0 || !envelope_write_uses_consistent_zombie_increment(value) {
        return;
    }

    *current_volume = (*current_volume + 1) & MAX_ENVELOPE_VOLUME;
}

const NRX2_BUS_HIGH_VALUE: u8 = 0xFF;

/// On CPU-CGB-C and older a live `NRx2` write reaches the envelope as `old -> FF -> new`, so the zombie-mode rules apply twice.
fn cgb_envelope_write_steps(
    revision: HardwareRevision,
    old_value: u8,
    new_value: u8,
) -> impl Iterator<Item = (u8, u8)> {
    let (first, second) = if revision.is_cgb_c_or_older() {
        (
            (old_value, NRX2_BUS_HIGH_VALUE),
            Some((NRX2_BUS_HIGH_VALUE, new_value)),
        )
    } else {
        ((old_value, new_value), None)
    };
    std::iter::once(first).chain(second)
}

pub(super) fn apply_cgb_zombie_mode_write(
    current_volume: &mut u8,
    new_value: u8,
    old_value: u8,
    volume_updates_locked: bool,
) {
    let mut should_tick = new_value & ENVELOPE_PACE_MASK != 0
        && old_value & ENVELOPE_PACE_MASK == 0
        && !volume_updates_locked;
    let should_invert = (new_value ^ old_value) & ENVELOPE_DIRECTION_BIT != 0;

    if new_value & (ENVELOPE_DIRECTION_BIT | ENVELOPE_PACE_MASK) == ENVELOPE_DIRECTION_BIT
        && old_value & (ENVELOPE_DIRECTION_BIT | ENVELOPE_PACE_MASK) == ENVELOPE_DIRECTION_BIT
        && !volume_updates_locked
    {
        should_tick = true;
    }

    if should_invert {
        if new_value & ENVELOPE_DIRECTION_BIT != 0 {
            if old_value & ENVELOPE_PACE_MASK == 0 && !volume_updates_locked {
                *current_volume ^= MAX_ENVELOPE_VOLUME;
            } else {
                *current_volume = 0x0E_u8.wrapping_sub(*current_volume) & MAX_ENVELOPE_VOLUME;
            }
            should_tick = false;
        } else {
            *current_volume = 0x10_u8.wrapping_sub(*current_volume) & MAX_ENVELOPE_VOLUME;
        }
    }

    if should_tick {
        if new_value & ENVELOPE_DIRECTION_BIT != 0 {
            *current_volume = (*current_volume + 1) & MAX_ENVELOPE_VOLUME;
        } else {
            *current_volume = (*current_volume).wrapping_sub(1) & MAX_ENVELOPE_VOLUME;
        }
    }
}

pub(super) fn clock_envelope_unit(
    envelope_pace: u8,
    envelope_increase: bool,
    envelope_timer: &mut u8,
    current_volume: &mut u8,
    envelope_automatic_updates_enabled: &mut bool,
    cgb_live_write_short_reload: &mut bool,
) {
    if envelope_pace == 0 || !*envelope_automatic_updates_enabled {
        return;
    }

    if *envelope_timer > 0 {
        *envelope_timer -= 1;
    }

    if *envelope_timer != 0 {
        return;
    }

    *envelope_timer = if *cgb_live_write_short_reload {
        *cgb_live_write_short_reload = false;
        envelope_timer_reload(envelope_pace).saturating_sub(1)
    } else {
        envelope_timer_reload(envelope_pace)
    };
    if envelope_increase {
        if *current_volume < MAX_ENVELOPE_VOLUME {
            *current_volume += 1;
        } else {
            *envelope_automatic_updates_enabled = false;
        }
    } else if *current_volume > 0 {
        *current_volume -= 1;
    } else {
        *envelope_automatic_updates_enabled = false;
    }
}

pub(super) fn should_apply_extra_length_clocking_on_nrx4_write(
    revision: HardwareRevision,
    length_enabled: bool,
    length_counter_is_zero: bool,
    was_length_enabled: bool,
    next_step_clocks_length: bool,
    trigger_reloaded_zero_length: bool,
) -> bool {
    if next_step_clocks_length || length_counter_is_zero {
        return false;
    }

    // CPU-CGB-0 through CPU-CGB-B only look at the previous length-enable
    // state: rewriting NRx4 with length still disabled clocks the counter too.
    let length_enable_allows_clock = match extra_length_clocking_policy(revision) {
        ExtraLengthClockingPolicy::RequiresLengthEnable => length_enabled,
        ExtraLengthClockingPolicy::IgnoresWrittenLengthEnable => true,
    };

    length_enable_allows_clock && (!was_length_enabled || trigger_reloaded_zero_length)
}

pub(super) fn apply_extra_length_clocking_u8(
    context: ExtraLengthClockingContext,
    length_counter: &mut u8,
    reload_value: u8,
    active: &mut bool,
) {
    if !should_apply_extra_length_clocking_on_nrx4_write(
        context.revision,
        context.length_enabled,
        *length_counter == 0,
        context.was_length_enabled,
        context.next_step_clocks_length,
        context.trigger_reloaded_zero_length,
    ) {
        return;
    }

    *length_counter -= 1;
    if *length_counter == 0 {
        if context.trigger {
            *length_counter = reload_value - 1;
        } else {
            *active = false;
        }
    }
}

pub(super) fn apply_extra_length_clocking_u16(
    context: ExtraLengthClockingContext,
    length_counter: &mut u16,
    reload_value: u16,
    active: &mut bool,
) {
    if !should_apply_extra_length_clocking_on_nrx4_write(
        context.revision,
        context.length_enabled,
        *length_counter == 0,
        context.was_length_enabled,
        context.next_step_clocks_length,
        context.trigger_reloaded_zero_length,
    ) {
        return;
    }

    *length_counter -= 1;
    if *length_counter == 0 {
        if context.trigger {
            *length_counter = reload_value - 1;
        } else {
            *active = false;
        }
    }
}

pub(super) fn clock_length_counter_u8(
    length_enabled: bool,
    length_counter: &mut u8,
    active: &mut bool,
) {
    if !length_enabled || *length_counter == 0 {
        return;
    }

    *length_counter -= 1;
    if *length_counter == 0 {
        *active = false;
    }
}

pub(super) fn clock_length_counter_u16(
    length_enabled: bool,
    length_counter: &mut u16,
    active: &mut bool,
) {
    if !length_enabled || *length_counter == 0 {
        return;
    }

    *length_counter -= 1;
    if *length_counter == 0 {
        *active = false;
    }
}

pub(super) const fn pulse_waveform_high(duty: u8, duty_step: u8) -> bool {
    PULSE_DUTY_PATTERNS[(duty & 0x03) as usize][(duty_step & PULSE_DUTY_STEP_MASK) as usize]
}

pub(super) const fn sweep_pace_from_nr10(nr10: u8) -> u8 {
    (nr10 & SWEEP_PACE_MASK) >> SWEEP_PACE_SHIFT
}

pub(super) const fn sweep_shift_from_nr10(nr10: u8) -> u8 {
    nr10 & SWEEP_SHIFT_MASK
}

pub(super) const fn sweep_decreases_from_nr10(nr10: u8) -> bool {
    nr10 & SWEEP_DIRECTION_BIT != 0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct ChannelRuntimeState {
    pub(super) dac_enabled: bool,
    pub(super) active: bool,
}

impl ChannelRuntimeState {
    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    pub(super) fn set_dac_enabled(&mut self, dac_enabled: bool) {
        self.dac_enabled = dac_enabled;

        if !dac_enabled {
            self.active = false;
        }
    }

    pub(super) fn set_active_from_startup(&mut self, active: bool) {
        self.active = self.dac_enabled && active;
    }

    pub(super) fn trigger(&mut self) {
        if self.dac_enabled {
            self.active = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CHANNEL_TRIGGER_BIT, FrameSequencerPhase, LENGTH_ENABLE_BIT, Nrx4WriteContext,
        Nrx4WritePlan, begin_nrx4_write, nrx4_write_context,
    };

    #[test]
    fn nrx4_context_decodes_trigger_length_and_next_step_clocks() {
        assert_eq!(
            nrx4_write_context(
                CHANNEL_TRIGGER_BIT | LENGTH_ENABLE_BIT,
                FrameSequencerPhase::far_from_edge(7)
            ),
            Nrx4WriteContext {
                trigger: true,
                length_enabled: true,
                next_step_clocks_length: false,
                next_step_clocks_envelope: true,
            }
        );

        assert_eq!(
            nrx4_write_context(0x00, FrameSequencerPhase::far_from_edge(6)),
            Nrx4WriteContext {
                trigger: false,
                length_enabled: false,
                next_step_clocks_length: true,
                next_step_clocks_envelope: false,
            }
        );
    }

    #[test]
    fn begin_nrx4_write_applies_mask_and_captures_initial_length_state() {
        let mut register = 0x00;

        assert_eq!(
            begin_nrx4_write(
                &mut register,
                CHANNEL_TRIGGER_BIT | LENGTH_ENABLE_BIT | 0x0F,
                0x47,
                FrameSequencerPhase::far_from_edge(6),
                true
            ),
            Nrx4WritePlan {
                context: Nrx4WriteContext {
                    trigger: true,
                    length_enabled: true,
                    next_step_clocks_length: true,
                    next_step_clocks_envelope: false,
                },
                was_length_enabled: true,
                trigger_reloaded_zero_length: false,
            }
        );
        assert_eq!(register, 0x47);
    }

    #[test]
    fn nrx4_write_plan_tracks_trigger_side_effect_observations() {
        let mut register = 0x00;
        let mut plan = begin_nrx4_write(
            &mut register,
            CHANNEL_TRIGGER_BIT,
            0x47,
            FrameSequencerPhase::far_from_edge(0),
            true,
        );

        plan.observe_trigger_reloaded_zero_length(true);
        plan.observe_length_enabled_after_trigger(false);

        assert!(plan.trigger_reloaded_zero_length);
        assert!(!plan.was_length_enabled);
    }
}
