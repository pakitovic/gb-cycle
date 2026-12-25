use super::noise::last_channel_4_nr43_trace;
use super::*;
use crate::apu::pcm_read_glitch::PcmReadGlitchState;
use crate::apu::registers::Channel4Register;

const EARLY_CGB: [HardwareRevision; 3] = [
    HardwareRevision::CpuCgb0,
    HardwareRevision::CpuCgbB,
    HardwareRevision::CpuCgbC,
];
const LATE_CGB: [HardwareRevision; 2] = [HardwareRevision::CpuCgbD, HardwareRevision::CpuCgbE];

#[test]
fn channel_3_needs_one_more_length_less_write_on_cgb_b() {
    for (revision, extra_writes) in [
        (HardwareRevision::CpuCgb0, 0),
        (HardwareRevision::CpuCgbB, 1),
    ] {
        for length in [1u8, 2] {
            let mut apu = Apu::new_with_revision(ConsoleModel::GameBoyColor, revision);
            apu.write_register(0xFF26, 0x80);
            apu.frame_sequencer.apply_startup_phase(6);
            apu.write_register(0xFF1A, 0x80);
            apu.write_register(0xFF1B, 0u8.wrapping_sub(length));
            apu.write_register(0xFF1E, CHANNEL_TRIGGER_BIT);
            apu.frame_sequencer.apply_startup_phase(7);

            for _ in 1..length + extra_writes {
                apu.write_register(0xFF1E, 0x03);
                assert_eq!(apu.read_register(0xFF26) & 0x04, 0x04, "{revision:?}");
            }
            apu.write_register(0xFF1E, 0x03);
            assert_eq!(apu.read_register(0xFF26) & 0x04, 0, "{revision:?}");
        }
    }
}

#[test]
fn channel_3_on_cgb_b_keeps_the_common_rule_when_length_is_enabled() {
    let mut apu = Apu::new_with_revision(ConsoleModel::GameBoyColor, HardwareRevision::CpuCgbB);
    apu.write_register(0xFF26, 0x80);
    apu.frame_sequencer.apply_startup_phase(6);
    apu.write_register(0xFF1A, 0x80);
    apu.write_register(0xFF1B, 0xFF);
    apu.write_register(0xFF1E, CHANNEL_TRIGGER_BIT);
    apu.frame_sequencer.apply_startup_phase(7);

    apu.write_register(0xFF1E, LENGTH_ENABLE_BIT);

    assert_eq!(apu.read_register(0xFF26) & 0x04, 0);
}

#[test]
fn pcm_reads_hide_a_rising_output_for_one_apu_step() {
    let low = [0; CHANNEL_COUNT];
    let high = [0x0F; CHANNEL_COUNT];
    let mut glitch = PcmReadGlitchState::default();

    glitch.observe_generation_tick(low, high, CgbSpeedMode::Normal);
    assert_eq!(glitch.apply(high), [0, 0, 0x0F, 0]);
    glitch.observe_generation_tick(high, high, CgbSpeedMode::Normal);
    assert_eq!(glitch.apply(high), [0, 0, 0x0F, 0]);
    glitch.observe_generation_tick(high, high, CgbSpeedMode::Normal);
    assert_eq!(glitch.apply(high), high);

    glitch.observe_generation_tick(low, high, CgbSpeedMode::Double);
    assert_eq!(glitch.apply(high), [0, 0, 0x0F, 0x0F]);
}

#[test]
fn pcm_read_glitch_only_affects_cgb_c_and_older() {
    let sees_hidden_output = |revision| {
        let mut apu = Apu::new_with_revision(ConsoleModel::GameBoyColor, revision);
        apu.write_register(0xFF26, 0x80);
        apu.write_register(0xFF16, 0x80);
        apu.write_register(0xFF17, 0xF0);
        apu.write_register(0xFF18, 0xF0);
        apu.write_register(0xFF19, 0x87);
        (0..2048).any(|t_cycle| {
            tick_apu_with_edges(&mut apu, t_cycle, &[]);
            let output = apu.channel_output_state().digital_outputs[1];
            apu.read_pcm12() >> 4 != output
        })
    };

    for revision in EARLY_CGB {
        assert!(sees_hidden_output(revision), "{revision:?}");
    }
    for revision in LATE_CGB {
        assert!(!sees_hidden_output(revision), "{revision:?}");
    }
}

#[test]
fn only_cgb_d_and_e_keep_the_longer_period_reload_window() {
    for revision in LATE_CGB {
        assert_eq!(pulse_reload_min_clocks_remaining(revision), 1);
    }
    for revision in EARLY_CGB.into_iter().chain([HardwareRevision::CpuAgbA]) {
        assert_eq!(pulse_reload_min_clocks_remaining(revision), 2);
    }
}

#[test]
fn early_cgb_live_envelope_writes_pass_through_ff() {
    let volume_after_write = |revision| {
        let mut apu = Apu::new_with_revision(ConsoleModel::GameBoyColor, revision);
        apu.write_register(0xFF26, 0x80);
        apu.write_register(0xFF17, 0x80);
        apu.write_register(0xFF19, CHANNEL_TRIGGER_BIT);
        apu.write_register(0xFF17, 0x80);
        apu.channels.channel_2.pulse.envelope.current_volume
    };
    let expected = |steps: &[(u8, u8)]| {
        let mut volume = 8;
        for &(old, new) in steps {
            crate::apu::envelope::apply_cgb_zombie_mode_write(&mut volume, new, old, false);
        }
        volume
    };

    let direct = expected(&[(0x80, 0x80)]);
    let through_ff = expected(&[(0x80, 0xFF), (0xFF, 0x80)]);
    assert_ne!(direct, through_ff);
    assert_eq!(volume_after_write(HardwareRevision::CpuCgbC), through_ff);
    assert_eq!(volume_after_write(HardwareRevision::CpuCgbE), direct);
}

#[test]
fn live_nr43_writes_pass_through_ff_only_before_cgb_d() {
    let old_to_ff_pass = |console_model, revision, new_value| {
        let mut channel = Channel4State::default();
        channel.runtime.dac_enabled = true;
        channel.runtime.active = true;
        channel.envelope.current_volume = 0x0F;
        for value in [0x11, new_value] {
            channel.write_register(
                Channel4Register::Nr43,
                value,
                console_model,
                revision,
                CgbSpeedMode::Normal,
                FrameSequencerPhase::far_from_edge(0),
            );
        }
        last_channel_4_nr43_trace(&channel).old_to_ff.is_some()
    };

    for revision in EARLY_CGB {
        assert!(old_to_ff_pass(ConsoleModel::GameBoyColor, revision, 0x21));
        // Same clock shift: DMG skips the write, early CGB does not.
        assert!(old_to_ff_pass(ConsoleModel::GameBoyColor, revision, 0x12));
    }
    for revision in LATE_CGB {
        assert!(!old_to_ff_pass(ConsoleModel::GameBoyColor, revision, 0x21));
    }
    let dmg = HardwareRevision::DmgCpuC;
    assert!(old_to_ff_pass(ConsoleModel::GameBoy, dmg, 0x21));
    assert!(!old_to_ff_pass(ConsoleModel::GameBoy, dmg, 0x12));
}

#[test]
fn nr10_write_carry_that_disables_channel_1_depends_on_the_cgb_revision() {
    let active_after_nr10_writes = |revision, period: u16, values: &[u8]| {
        let mut apu = Apu::new_with_revision(ConsoleModel::GameBoyColor, revision);
        apu.write_register(0xFF26, 0x80);
        apu.write_register(0xFF12, 0xF0);
        apu.write_register(0xFF10, 0x11);
        apu.write_register(0xFF13, period as u8);
        apu.write_register(0xFF14, CHANNEL_TRIGGER_BIT | (period >> 8) as u8);
        for t_cycle in 0..256 {
            tick_apu_with_edges(&mut apu, t_cycle, &[]);
        }
        assert_eq!(apu.read_register(0xFF26) & 0x01, 0x01);
        for &value in values {
            apu.write_register(0xFF10, value);
        }
        apu.read_register(0xFF26) & 0x01 != 0
    };

    let early = HardwareRevision::CpuCgbC;
    let late = HardwareRevision::CpuCgbE;

    // 0x555 + 0x2AA is exactly 0x7FF: only an extra carry overflows.
    assert!(!active_after_nr10_writes(early, 0x555, &[0x11]));
    assert!(active_after_nr10_writes(early, 0x553, &[0x11]));
    assert!(active_after_nr10_writes(late, 0x555, &[0x11]));
    // Later revisions take the carry from the old negate bit.
    assert!(!active_after_nr10_writes(late, 0x555, &[0x19, 0x11]));
    assert!(active_after_nr10_writes(late, 0x553, &[0x19, 0x11]));
}

#[test]
fn early_cgb_double_speed_changes_the_noise_start_countdown() {
    let counter_timer = |revision, speed_mode, nr43, alignment| {
        let mut channel = Channel4State::default();
        channel.runtime.dac_enabled = true;
        channel.write_nr43(nr43);
        channel.nr43_live_write.alignment = alignment;
        channel.write_register(
            Channel4Register::Nr44,
            CHANNEL_TRIGGER_BIT,
            ConsoleModel::GameBoyColor,
            revision,
            speed_mode,
            FrameSequencerPhase::far_from_edge(0),
        );
        channel.nr43_live_write.counter_timer
    };
    let early = HardwareRevision::CpuCgbC;
    let late = HardwareRevision::CpuCgbE;

    for (nr43, alignment, extra) in [(0x00, 0, 2), (0x01, 2, 4), (0x02, 0, 4)] {
        assert_eq!(
            counter_timer(early, CgbSpeedMode::Double, nr43, alignment),
            counter_timer(late, CgbSpeedMode::Double, nr43, alignment) + extra,
            "NR43 {nr43:#04X} alignment {alignment}"
        );
        assert_eq!(
            counter_timer(early, CgbSpeedMode::Normal, nr43, alignment),
            counter_timer(late, CgbSpeedMode::Normal, nr43, alignment),
        );
    }
}
