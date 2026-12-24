//! CH1 state that the boot ROM chime leaves at the `FF50` handoff.
//!
//! The chime is two CH1 notes. The second one never stops: its envelope fades to volume `0`, but the duty generator keeps running, so a cartridge that triggers CH1 without powering the APU off sees where it stands. Gambatte `sound/ch1_init_pos_*` measures that position to the M-cycle on DMG and CGB.
//!
//! The distances come from the `NR14` writes of the canonical boot ROMs. All header-dependent work on CGB before the LCD enable happens ahead of the chime, so only the post-VBlank work of DMG-compatible cartridges moves the handoff against it.

use crate::apu::BootChimePhase;
use crate::cartridge::CartridgeHeader;
use crate::model::{ConsoleModel, HardwareRevision, SgbHostProfile};

use super::cgb_handoff::cgb_boot_chime_to_handoff_t_cycles;

/// `2048 - $783` and `2048 - $7C1` generator clocks per duty step.
const FIRST_NOTE_DUTY_STEP_T_CYCLES: u32 = 500;
const SECOND_NOTE_DUTY_STEP_T_CYCLES: u32 = 252;
const FIRST_NOTE_START_DELAY_T_CYCLES: u32 = 8;
const SECOND_NOTE_RESTART_DELAY_T_CYCLES: u32 = 4;
const DUTY_STEPS: u32 = 8;

const DMG_FIRST_NOTE_T_CYCLES: u32 = 351_156;
const CGB_FIRST_NOTE_T_CYCLES: u32 = 280_912;

// From the second `NR14` trigger to the `FF50` unmap edge.
const DMG_SECOND_NOTE_TO_HANDOFF_T_CYCLES: u32 = 5_621_844;
const DMG0_SECOND_NOTE_TO_HANDOFF_T_CYCLES: u32 = 5_969_060;

/// Super Game Boy boot ROMs do not play the chime.
pub(super) fn boot_chime_phase(
    console_model: ConsoleModel,
    revision: HardwareRevision,
    sgb_profile: Option<SgbHostProfile>,
    header: Option<&CartridgeHeader>,
) -> Option<BootChimePhase> {
    if sgb_profile.is_some() {
        return None;
    }

    let (first_note, second_note) = if console_model.is_cgb_family() {
        (
            CGB_FIRST_NOTE_T_CYCLES,
            cgb_boot_chime_to_handoff_t_cycles(console_model, header),
        )
    } else if revision == HardwareRevision::DmgCpu0 {
        (
            DMG_FIRST_NOTE_T_CYCLES,
            DMG0_SECOND_NOTE_TO_HANDOFF_T_CYCLES,
        )
    } else {
        (DMG_FIRST_NOTE_T_CYCLES, DMG_SECOND_NOTE_TO_HANDOFF_T_CYCLES)
    };

    let first_note_steps =
        (first_note - FIRST_NOTE_START_DELAY_T_CYCLES) / FIRST_NOTE_DUTY_STEP_T_CYCLES;
    let second_note_t_cycles = second_note - SECOND_NOTE_RESTART_DELAY_T_CYCLES;
    let duty_steps = first_note_steps + second_note_t_cycles / SECOND_NOTE_DUTY_STEP_T_CYCLES;

    Some(BootChimePhase {
        duty_step: (duty_steps % DUTY_STEPS) as u8,
        period_timer: (SECOND_NOTE_DUTY_STEP_T_CYCLES
            - second_note_t_cycles % SECOND_NOTE_DUTY_STEP_T_CYCLES) as u16,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn phase(console_model: ConsoleModel, revision: HardwareRevision) -> (u8, u16) {
        let chime = boot_chime_phase(console_model, revision, None, None)
            .expect("handheld boot ROMs play the chime");
        (chime.duty_step, chime.period_timer)
    }

    #[test]
    fn chime_phase_matches_the_real_boot_handoff() {
        assert_eq!(
            phase(ConsoleModel::GameBoy, HardwareRevision::DmgCpuC),
            (2, 28)
        );
        assert_eq!(
            phase(ConsoleModel::GameBoy, HardwareRevision::DmgCpu0),
            (4, 68)
        );
        // Without a header the CGB family follows the DMG-compatible reference path.
        assert_eq!(
            phase(ConsoleModel::GameBoyColor, HardwareRevision::CpuCgbE),
            (6, 164)
        );
        assert_eq!(
            phase(
                ConsoleModel::GameBoyAdvance,
                ConsoleModel::GameBoyAdvance.default_revision()
            ),
            (6, 160)
        );
    }

    #[test]
    fn super_game_boy_has_no_chime() {
        assert_eq!(
            boot_chime_phase(
                ConsoleModel::GameBoy,
                HardwareRevision::DmgCpuC,
                Some(SgbHostProfile::SgbNtsc),
                None
            ),
            None
        );
    }
}
