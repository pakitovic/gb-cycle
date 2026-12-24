use crate::model::ConsoleModel;
use crate::speed::CgbSpeedMode;

const FRAME_SEQUENCER_STEP_MASK: u8 = 0x07;
const ENVELOPE_TRIGGER_DELAY_APU_CLOCKS: u16 = 4;
const DMG_SWEEP_TRIGGER_DELAY_APU_CLOCKS: u16 = 4;
const CGB_SWEEP_TRIGGER_DELAY_APU_CLOCKS: u16 = 8;

/// An `NR52` power-on takes effect one M-cycle after the write, so it already sees a `DIV-APU` signal that rises inside that M-cycle.
///
/// Gambatte `ch2_late_reset_nr52_2b`, `ch2_late_reset_nr52_ds_2b`, and `ch2_init_reset_env_counter_timing_7` pin it in both CPU speeds.
const POWER_ON_DELAY_T_CYCLES: u16 = 4;

/// Position of the divider inside the current `DIV-APU` period, in scheduler T-cycles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DivApuSignal {
    /// T-cycles until the signal falls and clocks the frame sequencer. Never `0`.
    pub(crate) t_cycles_to_edge: u16,
    /// Length of the high half of the period.
    pub(crate) high_t_cycles: u16,
}

impl Default for DivApuSignal {
    fn default() -> Self {
        let high_t_cycles = 1 << CgbSpeedMode::Normal.div_apu_counter_bit();
        Self {
            t_cycles_to_edge: high_t_cycles << 1,
            high_t_cycles,
        }
    }
}

impl DivApuSignal {
    pub(super) const fn high_at_power_on(self) -> bool {
        self.t_cycles_to_edge <= self.high_t_cycles + POWER_ON_DELAY_T_CYCLES
    }
}

/// Frame-sequencer position that an `NRx4` write sees.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct FrameSequencerPhase {
    pub(super) next_step: u8,
    pub(super) apu_clocks_to_edge: u16,
}

impl FrameSequencerPhase {
    /// A phase with no `DIV-APU` edge close enough to race with the write.
    #[cfg(test)]
    pub(super) const fn far_from_edge(next_step: u8) -> Self {
        Self {
            next_step,
            apu_clocks_to_edge: u16::MAX,
        }
    }

    pub(super) const fn next_step_clocks_length(self) -> bool {
        frame_sequencer_step_clocks_length(self.next_step)
    }

    /// Whether the envelope clock that follows the edge at hand is the one that a trigger must skip.
    ///
    /// A trigger reaches the envelope one M-cycle after the write, so an edge inside that M-cycle counts as past. Gambatte `ch2_init_reset_env_counter_timing_11` (DMG) and `_15` (CGB) pin it.
    pub(super) const fn next_step_clocks_envelope(self) -> bool {
        frame_sequencer_step_clocks_envelope(self.next_step)
            || self.apu_clocks_to_edge <= ENVELOPE_TRIGGER_DELAY_APU_CLOCKS
                && frame_sequencer_step_clocks_envelope(self.next_step + 1)
    }

    /// Whether the next edge clocks the sweep before a trigger written now has reached it.
    ///
    /// The delay is one M-cycle on DMG and two on CGB. Gambatte `ch1_init_reset_sweep_counter_timing_4` (DMG) and `_10` (CGB) pin it.
    pub(super) const fn sweep_clock_precedes_trigger(self, console_model: ConsoleModel) -> bool {
        let trigger_delay = if console_model.is_cgb_family() {
            CGB_SWEEP_TRIGGER_DELAY_APU_CLOCKS
        } else {
            DMG_SWEEP_TRIGGER_DELAY_APU_CLOCKS
        };
        self.apu_clocks_to_edge <= trigger_delay
            && frame_sequencer_step_clocks_sweep(self.next_step)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct FrameSequencerState {
    pub(super) step: u8,
    pub(super) length_clock_count: u64,
    pub(super) sweep_clock_count: u64,
    pub(super) envelope_clock_count: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct FrameSequencerClocks {
    pub(super) length: bool,
    pub(super) sweep: bool,
    pub(super) envelope: bool,
}

pub(crate) const fn div_apu_phase_from_system_counter(system_counter: u16) -> u8 {
    ((system_counter >> 13) & FRAME_SEQUENCER_STEP_MASK as u16) as u8
}

pub(super) const fn frame_sequencer_step_clocks_length(step: u8) -> bool {
    matches!(step & FRAME_SEQUENCER_STEP_MASK, 0 | 2 | 4 | 6)
}

pub(super) const fn frame_sequencer_step_clocks_sweep(step: u8) -> bool {
    matches!(step & FRAME_SEQUENCER_STEP_MASK, 2 | 6)
}

pub(super) const fn frame_sequencer_step_clocks_envelope(step: u8) -> bool {
    step & FRAME_SEQUENCER_STEP_MASK == 7
}

pub(super) const fn frame_sequencer_clocks(step: u8) -> FrameSequencerClocks {
    FrameSequencerClocks {
        length: frame_sequencer_step_clocks_length(step),
        sweep: frame_sequencer_step_clocks_sweep(step),
        envelope: frame_sequencer_step_clocks_envelope(step),
    }
}

impl FrameSequencerState {
    pub(super) fn apply_startup_phase(&mut self, div_apu: u8) {
        self.step = div_apu & FRAME_SEQUENCER_STEP_MASK;
        self.length_clock_count = 0;
        self.sweep_clock_count = 0;
        self.envelope_clock_count = 0;
    }

    pub(super) fn advance(&mut self) -> FrameSequencerClocks {
        let clocks = frame_sequencer_clocks(self.step);

        if clocks.length {
            self.length_clock_count += 1;
        }
        if clocks.sweep {
            self.sweep_clock_count += 1;
        }
        if clocks.envelope {
            self.envelope_clock_count += 1;
        }

        self.step = (self.step + 1) & FRAME_SEQUENCER_STEP_MASK;
        clocks
    }
}

#[cfg(test)]
mod tests {
    use super::{
        FrameSequencerClocks, frame_sequencer_clocks, frame_sequencer_step_clocks_envelope,
        frame_sequencer_step_clocks_length, frame_sequencer_step_clocks_sweep,
    };

    #[test]
    fn frame_sequencer_schedule_helpers_share_one_truth_table() {
        let expected = [
            FrameSequencerClocks {
                length: true,
                sweep: false,
                envelope: false,
            },
            FrameSequencerClocks::default(),
            FrameSequencerClocks {
                length: true,
                sweep: true,
                envelope: false,
            },
            FrameSequencerClocks::default(),
            FrameSequencerClocks {
                length: true,
                sweep: false,
                envelope: false,
            },
            FrameSequencerClocks::default(),
            FrameSequencerClocks {
                length: true,
                sweep: true,
                envelope: false,
            },
            FrameSequencerClocks {
                length: false,
                sweep: false,
                envelope: true,
            },
        ];

        for (step, expected_clocks) in expected.into_iter().enumerate() {
            let step = step as u8;
            assert_eq!(frame_sequencer_clocks(step), expected_clocks);
            assert_eq!(
                frame_sequencer_step_clocks_length(step),
                expected_clocks.length
            );
            assert_eq!(
                frame_sequencer_step_clocks_sweep(step),
                expected_clocks.sweep
            );
            assert_eq!(
                frame_sequencer_step_clocks_envelope(step),
                expected_clocks.envelope
            );
        }
    }
}
