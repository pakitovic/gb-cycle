use crate::speed::CgbSpeedMode;

use super::common::CHANNEL_COUNT;

/// Generation ticks for which a rising output still reads as zero: one 2 MHz APU step.
const PCM_READ_GLITCH_GENERATION_TICKS: u8 = 2;

const CHANNEL_1_INDEX: usize = 0;
const CHANNEL_2_INDEX: usize = 1;
const CHANNEL_4_INDEX: usize = 3;

/// `PCM12` / `PCM34` read race on CPU-CGB-C and older.
///
/// A read that lands in the same APU step in which the channel timer raises its digital output from zero returns zero. CH1 and CH2 do it in both CPU speeds and CH4 only in normal speed; CH3 is not affected. This only changes what the CPU reads, never the sample sent to the DAC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct PcmReadGlitchState {
    remaining_ticks: [u8; CHANNEL_COUNT],
}

impl PcmReadGlitchState {
    pub(super) fn observe_generation_tick(
        &mut self,
        before: [u8; CHANNEL_COUNT],
        after: [u8; CHANNEL_COUNT],
        speed_mode: CgbSpeedMode,
    ) {
        for channel in [CHANNEL_1_INDEX, CHANNEL_2_INDEX, CHANNEL_4_INDEX] {
            let exempt = channel == CHANNEL_4_INDEX && matches!(speed_mode, CgbSpeedMode::Double);
            let rose_from_zero = before[channel] == 0 && after[channel] != 0;
            self.remaining_ticks[channel] = if rose_from_zero && !exempt {
                PCM_READ_GLITCH_GENERATION_TICKS
            } else {
                self.remaining_ticks[channel].saturating_sub(1)
            };
        }
    }

    pub(super) fn apply(&self, mut outputs: [u8; CHANNEL_COUNT]) -> [u8; CHANNEL_COUNT] {
        for (output, remaining_ticks) in outputs.iter_mut().zip(self.remaining_ticks) {
            if remaining_ticks != 0 {
                *output = 0;
            }
        }
        outputs
    }
}
