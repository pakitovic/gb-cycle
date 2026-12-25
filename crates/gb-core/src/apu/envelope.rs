//! Volume envelope unit shared by CH1, CH2, and CH4.
//!
//! The unit splits one `64` Hz step over three `DIV-APU` edges:
//!
//! 1. The falling edge of frame-sequencer step `6` decrements a 3-bit counter.
//! 2. The next rising edge finds the counter at `0`, reloads it from the pace, and raises the volume clock if the pace is not `0`.
//! 3. The falling edge after that one drops the volume clock and moves the volume.
//!
//! The counter never stops, so a pace of `0` counts eight steps and only keeps the volume clock low. Every rising edge looks at the counter, so a live `NRx2` write that finds it at `0` makes the volume move on the next falling edge, whatever the step.

use crate::model::{ConsoleModel, HardwareRevision};

use super::common::{
    ENVELOPE_DIRECTION_BIT, ENVELOPE_INITIAL_VOLUME_MASK, ENVELOPE_INITIAL_VOLUME_SHIFT,
    ENVELOPE_PACE_MASK, MAX_ENVELOPE_VOLUME,
};

const ENVELOPE_COUNTER_MASK: u8 = 0x07;
const NRX2_BUS_HIGH_VALUE: u8 = 0xFF;

/// Whether the volume moves one M-cycle after the divider edge in double speed.
///
/// The delay is counted from the divider, so an edge that already reaches the APU one M-cycle late gets no extra delay. DocBoy `double_speed_apu_ch2_volume_sweep_*` and `speed_switch_to_double_apu_ch2_volume_sweep_*` pin both cases on CPU-CGB-D, and SameBoy delays the step on CPU-CGB-E too.
pub(super) const fn late_volume_steps_in_double_speed(revision: HardwareRevision) -> bool {
    matches!(
        revision,
        HardwareRevision::CpuCgbD | HardwareRevision::CpuCgbE
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub(in crate::apu) struct EnvelopeState {
    initial_volume: u8,
    increase: bool,
    pace: u8,
    #[serde(alias = "timer")]
    pub(in crate::apu) counter: u8,
    pub(in crate::apu) current_volume: u8,
    #[serde(default)]
    pub(in crate::apu) clock: EnvelopeVolumeClock,
    /// The last trigger reaches the counter only after the `DIV-APU` edge at hand, so that edge does not count.
    #[serde(default)]
    trigger_misses_next_count: bool,
}

/// Clock line that moves the volume on its falling edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub(in crate::apu) struct EnvelopeVolumeClock {
    pub(in crate::apu) high: bool,
    /// The volume was already at the end of its range when the clock rose.
    at_limit: bool,
    /// The envelope has finished. Only a trigger starts it again.
    pub(in crate::apu) locked: bool,
}

impl EnvelopeVolumeClock {
    fn raise(&mut self, increase: bool, volume: u8) {
        if self.high {
            return;
        }
        self.high = true;
        self.at_limit = volume == if increase { MAX_ENVELOPE_VOLUME } else { 0 };
    }

    fn lower(&mut self) {
        if self.high {
            self.high = false;
            self.locked |= self.at_limit;
        }
    }
}

impl EnvelopeState {
    pub(in crate::apu) fn apply_write(&mut self, value: u8) {
        self.initial_volume =
            (value & ENVELOPE_INITIAL_VOLUME_MASK) >> ENVELOPE_INITIAL_VOLUME_SHIFT;
        self.increase = value & ENVELOPE_DIRECTION_BIT != 0;
        self.pace = value & ENVELOPE_PACE_MASK;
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

        let old_value = self.register_value();
        if console_model.is_cgb_family() {
            for (from, to) in cgb_envelope_write_steps(revision, old_value, value) {
                apply_cgb_zombie_mode_write(&mut self.current_volume, to, from, self.clock.locked);
                self.apply_write_to_high_clock(to);
            }
        } else {
            apply_consistent_zombie_mode_increment(&mut self.current_volume, self.pace, value);
            self.apply_write_to_high_clock(value);
        }
        self.apply_write(value);
    }

    /// While the volume clock is high the counter follows the pace bits, and a pace of `0` drops the clock without moving the volume.
    fn apply_write_to_high_clock(&mut self, value: u8) {
        if !self.clock.high {
            return;
        }
        self.counter = value & ENVELOPE_PACE_MASK;
        if self.counter == 0 {
            self.clock.lower();
        }
    }

    pub(in crate::apu) fn trigger(&mut self, misses_next_count: bool) {
        self.counter = self.pace;
        self.current_volume = self.initial_volume;
        self.clock = EnvelopeVolumeClock::default();
        self.trigger_misses_next_count = misses_next_count;
    }

    /// State of a decreasing envelope that has already reached volume `0`.
    pub(in crate::apu) fn finish_decay(&mut self) {
        self.current_volume = 0;
        self.clock.locked = true;
    }

    /// Falling `DIV-APU` edge. `counts` is set on the frame-sequencer step that clocks the counter.
    pub(in crate::apu) fn on_div_apu_falling_edge(&mut self, counts: bool) {
        let misses_count = std::mem::take(&mut self.trigger_misses_next_count);
        if counts && !misses_count && !self.clock.high {
            self.counter = self.counter.wrapping_sub(1) & ENVELOPE_COUNTER_MASK;
        }
    }

    /// Drops the volume clock after a falling `DIV-APU` edge, which moves the volume.
    pub(in crate::apu) fn drop_volume_clock(&mut self) {
        if !self.clock.high {
            return;
        }
        self.clock.lower();
        if self.clock.locked {
            return;
        }
        let step = if self.increase {
            1
        } else {
            MAX_ENVELOPE_VOLUME
        };
        self.current_volume = (self.current_volume + step) & MAX_ENVELOPE_VOLUME;
    }

    /// Rising `DIV-APU` edge.
    pub(in crate::apu) fn on_div_apu_rising_edge(&mut self) {
        if self.counter & ENVELOPE_COUNTER_MASK != 0 {
            return;
        }
        self.counter = self.pace;
        if self.pace != 0 {
            self.clock.raise(self.increase, self.current_volume);
        }
    }

    const fn register_value(&self) -> u8 {
        (self.initial_volume << ENVELOPE_INITIAL_VOLUME_SHIFT)
            | if self.increase {
                ENVELOPE_DIRECTION_BIT
            } else {
                0
            }
            | self.pace
    }
}

const fn envelope_write_uses_consistent_zombie_increment(value: u8) -> bool {
    value & (ENVELOPE_DIRECTION_BIT | ENVELOPE_PACE_MASK) == ENVELOPE_DIRECTION_BIT
}

fn apply_consistent_zombie_mode_increment(current_volume: &mut u8, old_pace: u8, value: u8) {
    // Pan Docs only documents increase+pace=0 as consistent across tested units; the broader
    // zombie-mode matrix remains revision-specific and is tracked separately. The volume does
    // not move when the old pace is not zero (Gambatte `ch2_init_env_counter_timing_1`).
    if old_pace != 0 || !envelope_write_uses_consistent_zombie_increment(value) {
        return;
    }

    *current_volume = (*current_volume + 1) & MAX_ENVELOPE_VOLUME;
}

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
