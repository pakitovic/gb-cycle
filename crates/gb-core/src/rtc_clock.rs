//! Drives cartridge clocks from emulated time.
//!
//! A real cartridge clock has its own crystal, which does not follow the console. An interactive
//! host can feed it from the wall clock. Automated runs and embedders that need the same result every
//! time derive the crystal from the emulated T-cycles instead.

use crate::debugger::TraceSink;
use crate::machine::Machine;
use crate::speed::CgbSpeedMode;

/// Frequency of the crystal in MBC3 and TPP1 cartridges.
pub const CARTRIDGE_RTC_CRYSTAL_HZ: u32 = 32_768;
/// One crystal tick lasts 128 normal-speed T-cycles, counted here in halves because a double-speed
/// T-cycle lasts half as long.
const HALF_NORMAL_T_CYCLES_PER_CRYSTAL_TICK: u16 = 256;

/// Turns emulated T-cycles into crystal ticks for the clocks of MBC3, TPP1 and HuC-3 cartridges.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EmulatedRtcClock {
    half_normal_t_cycles: u16,
    // HuC-3 keeps whole seconds, so its share waits here until it completes one.
    crystal_ticks_toward_second: u32,
}

impl EmulatedRtcClock {
    /// Call it after every T-cycle of the machine.
    #[inline]
    pub fn tick<S: TraceSink>(&mut self, machine: &mut Machine<S>) {
        if self.crystal_tick_due(machine.speed().current_speed()) {
            self.apply_crystal_tick(machine);
        }
    }

    /// Counts one T-cycle and returns whether a crystal tick falls on it.
    #[inline]
    pub fn crystal_tick_due(&mut self, speed_mode: CgbSpeedMode) -> bool {
        self.half_normal_t_cycles += match speed_mode {
            CgbSpeedMode::Normal => 2,
            CgbSpeedMode::Double => 1,
        };
        if self.half_normal_t_cycles < HALF_NORMAL_T_CYCLES_PER_CRYSTAL_TICK {
            return false;
        }
        self.half_normal_t_cycles -= HALF_NORMAL_T_CYCLES_PER_CRYSTAL_TICK;
        true
    }

    /// Advances the cartridge clock by one crystal tick.
    pub fn apply_crystal_tick<S: TraceSink>(&mut self, machine: &mut Machine<S>) {
        machine.advance_cartridge_rtc_crystal_ticks(1);
        self.crystal_ticks_toward_second += 1;
        if self.crystal_ticks_toward_second >= CARTRIDGE_RTC_CRYSTAL_HZ {
            self.crystal_ticks_toward_second -= CARTRIDGE_RTC_CRYSTAL_HZ;
            machine.advance_huc3_cartridge_rtc_seconds(1);
        }
    }
}

#[cfg(test)]
mod tests;
