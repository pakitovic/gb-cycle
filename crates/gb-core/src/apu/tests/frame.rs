use super::*;
use crate::speed::CgbSpeedMode;

#[test]
fn frame_sequencer_advances_only_on_the_shared_div_apu_edge() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);

    tick_apu_with_edges(&mut apu, 0, &[]);
    assert_eq!(apu.snapshot().div_apu, 0x00);

    tick_apu_with_edges(&mut apu, 1, &[DerivedEdge::DividerTick]);
    assert_eq!(apu.snapshot().div_apu, 0x00);

    tick_apu_with_edges(&mut apu, 2, &[DerivedEdge::ApuFrameSequencerEdge]);
    assert_eq!(apu.snapshot().div_apu, 0x01);
    assert_eq!(apu.frame_sequencer.length_clock_count, 1);
    assert_eq!(apu.frame_sequencer.sweep_clock_count, 0);
    assert_eq!(apu.frame_sequencer.envelope_clock_count, 0);
}

#[test]
fn div_apu_event_fans_out_to_all_channel_length_units() {
    let mut apu = Apu::new(ConsoleModel::GameBoyColor);
    apu.apply_startup_state(ApuStartupState {
        powered: true,
        nr10: 0x00,
        nr11: 0x3F,
        nr12: 0xF0,
        nr13: 0x00,
        nr14: LENGTH_ENABLE_BIT,
        nr21: 0x3F,
        nr22: 0xF0,
        nr23: 0x00,
        nr24: LENGTH_ENABLE_BIT,
        nr30: NR30_DAC_POWER_BIT,
        nr31: 0xFF,
        nr32: 0x20,
        nr33: 0x00,
        nr34: LENGTH_ENABLE_BIT,
        nr41: 0x3F,
        nr42: 0xF0,
        nr43: 0x00,
        nr44: LENGTH_ENABLE_BIT,
        nr50: 0x00,
        nr51: 0x00,
        channel_active_mask: CHANNEL_ACTIVE_MASK,
        startup_silent_channel_mask: 0x00,
        div_apu: 0,
        ch1_boot_chime: None,
        wave_ram_startup_policy: WaveRamStartupPolicy::DeterministicZeroed,
    });

    assert_eq!(apu.snapshot().channel_active_mask, CHANNEL_ACTIVE_MASK);

    tick_apu_with_edges(&mut apu, 0, &[DerivedEdge::ApuFrameSequencerEdge]);

    assert_eq!(apu.frame_sequencer.length_clock_count, 1);
    assert_eq!(apu.channels.channel_1.pulse.length_counter, 0);
    assert_eq!(apu.channels.channel_2.pulse.length_counter, 0);
    assert_eq!(apu.channels.channel_3.length_counter, 0);
    assert_eq!(apu.channels.channel_4.length_counter, 0);
    assert_eq!(
        apu.snapshot().channel_active_mask,
        0x00,
        "one shared DIV->APU frame-sequencer edge must clock CH1/CH2/CH3/CH4 length units without per-channel DIV hooks"
    );
}

#[test]
fn powering_on_keeps_waiting_for_the_next_live_div_apu_edge() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.apply_startup_state(ApuStartupState {
        powered: false,
        nr10: 0x00,
        nr11: 0x00,
        nr12: 0x00,
        nr13: 0x00,
        nr14: 0x00,
        nr21: 0x00,
        nr22: 0x00,
        nr23: 0x00,
        nr24: 0x00,
        nr30: 0x00,
        nr31: 0x00,
        nr32: 0x00,
        nr33: 0x00,
        nr34: 0x00,
        nr41: 0x00,
        nr42: 0x00,
        nr43: 0x00,
        nr44: 0x00,
        nr50: 0x00,
        nr51: 0x00,
        channel_active_mask: 0x00,
        startup_silent_channel_mask: 0x00,
        div_apu: 0x05,
        ch1_boot_chime: None,
        wave_ram_startup_policy: WaveRamStartupPolicy::DeterministicZeroed,
    });

    apu.write_register(0xFF26, 0x80);
    assert!(apu.snapshot().powered);
    assert_eq!(apu.snapshot().div_apu, 0x00);

    tick_apu_with_edges(&mut apu, 0, &[DerivedEdge::ApuFrameSequencerEdge]);
    assert_eq!(apu.snapshot().div_apu, 0x01);
}

#[test]
fn powering_on_while_div_apu_signal_is_high_starts_on_the_high_half_phase() {
    let mut apu = Apu::new(ConsoleModel::GameBoyColor);

    apu.write_register_for_speed_with_div_apu_signal(
        0xFF26,
        0x80,
        CgbSpeedMode::Normal,
        high_div_apu_signal(),
    );

    assert!(apu.snapshot().powered);
    assert_eq!(apu.snapshot().div_apu, POWER_ON_DIV_APU_SIGNAL_HIGH_PHASE);

    tick_apu_with_edges(&mut apu, 0, &[DerivedEdge::ApuFrameSequencerEdge]);

    assert_eq!(apu.snapshot().div_apu, 0x00);
    assert_eq!(apu.frame_sequencer.length_clock_count, 0);
    assert_eq!(apu.frame_sequencer.envelope_clock_count, 0);
}

#[test]
fn dmg_power_on_while_div_apu_signal_is_high_suppresses_the_first_fs_edge() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);

    apu.write_register_for_speed_with_div_apu_signal(
        0xFF26,
        0x80,
        CgbSpeedMode::Normal,
        high_div_apu_signal(),
    );

    assert!(apu.snapshot().powered);
    assert_eq!(apu.snapshot().div_apu, 0x00);

    tick_apu_with_edges(&mut apu, 0, &[DerivedEdge::ApuFrameSequencerEdge]);
    assert_eq!(apu.snapshot().div_apu, 0x00);
    assert_eq!(apu.frame_sequencer.length_clock_count, 0);
    assert_eq!(apu.frame_sequencer.envelope_clock_count, 0);

    tick_apu_with_edges(&mut apu, 1, &[DerivedEdge::ApuFrameSequencerEdge]);
    assert_eq!(apu.snapshot().div_apu, 0x01);
    assert_eq!(apu.frame_sequencer.length_clock_count, 1);
    assert_eq!(apu.frame_sequencer.envelope_clock_count, 0);
}

#[test]
fn startup_state_clears_runtime_power_on_edge_skip_and_subcycle_phase() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);

    apu.write_register_for_speed_with_div_apu_signal(
        0xFF26,
        0x80,
        CgbSpeedMode::Normal,
        high_div_apu_signal(),
    );
    assert!(apu.skip_next_frame_sequencer_edge);

    tick_apu_with_edges(&mut apu, 0, &[]);
    tick_apu_with_edges(&mut apu, 1, &[]);
    assert_ne!(apu.t_cycle_phase, 0);
    assert_ne!(apu.apu_clock, 0);

    apu.apply_startup_state(ApuStartupState {
        powered: true,
        nr10: 0x00,
        nr11: 0x00,
        nr12: 0x00,
        nr13: 0x00,
        nr14: 0x00,
        nr21: 0x00,
        nr22: 0x00,
        nr23: 0x00,
        nr24: 0x00,
        nr30: 0x00,
        nr31: 0x00,
        nr32: 0x00,
        nr33: 0x00,
        nr34: 0x00,
        nr41: 0x00,
        nr42: 0x00,
        nr43: 0x00,
        nr44: 0x00,
        nr50: 0x00,
        nr51: 0x00,
        channel_active_mask: 0x00,
        startup_silent_channel_mask: 0x00,
        div_apu: 0x00,
        ch1_boot_chime: None,
        wave_ram_startup_policy: WaveRamStartupPolicy::DeterministicZeroed,
    });

    assert_eq!(apu.t_cycle_phase, 0);
    assert_eq!(apu.apu_clock, 0);
    assert!(!apu.skip_next_frame_sequencer_edge);

    tick_apu_with_edges(&mut apu, 2, &[DerivedEdge::ApuFrameSequencerEdge]);
    assert_eq!(apu.snapshot().div_apu, 0x01);
    assert_eq!(apu.frame_sequencer.length_clock_count, 1);
}

#[test]
fn powered_off_ch4_alignment_uses_the_same_cgb_speed_gate_as_live_fast_timers() {
    let mut normal = Apu::new(ConsoleModel::GameBoyColor);
    let mut double = Apu::new(ConsoleModel::GameBoyColor);

    assert!(!normal.snapshot().powered);
    assert!(!double.snapshot().powered);

    for t_cycle in 0..2 {
        tick_apu_for_speed(&mut normal, t_cycle, CgbSpeedMode::Normal);
    }
    for t_cycle in 0..4 {
        tick_apu_for_speed(&mut double, t_cycle, CgbSpeedMode::Double);
    }

    let normal_alignment = normal.channels.channel_4.nr43_live_write.alignment;
    let normal_subphase = normal.channels.channel_4.nr43_live_write.alignment_subphase;

    assert_eq!(normal_alignment, 1);
    assert_eq!(
        double.channels.channel_4.nr43_live_write.alignment,
        normal_alignment
    );
    assert_eq!(
        double.channels.channel_4.nr43_live_write.alignment_subphase, normal_subphase,
        "powered-off CH4 alignment must stay in the same undoubled APU wall-clock domain as powered-on fast timers"
    );
}

#[test]
fn frame_sequencer_emits_length_sweep_and_envelope_clocks_on_the_documented_steps() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);

    for t_cycle in 0..8 {
        tick_apu_with_edges(&mut apu, t_cycle, &[DerivedEdge::ApuFrameSequencerEdge]);
    }

    assert_eq!(apu.snapshot().div_apu, 0x00);
    assert_eq!(apu.frame_sequencer.length_clock_count, 4);
    assert_eq!(apu.frame_sequencer.sweep_clock_count, 2);
    assert_eq!(apu.frame_sequencer.envelope_clock_count, 1);
}

fn div_apu_edge_delay(apu: &mut Apu, speed_mode: CgbSpeedMode) -> u64 {
    let div_apu = apu.snapshot().div_apu;
    let mut context = CycleContext::for_cycle(TCycle::new(0));
    context.push_derived_edge(DerivedEdge::ApuFrameSequencerEdge);
    apu.tick_t_cycle_for_speed(&context, speed_mode);

    (0..8)
        .find(|&delay| {
            if delay > 0 {
                tick_apu_for_speed(apu, delay, speed_mode);
            }
            apu.snapshot().div_apu != div_apu
        })
        .expect("the DIV-APU edge should reach the frame sequencer")
}

#[test]
fn div_apu_edges_arrive_late_after_an_odd_number_of_switches_to_double_speed() {
    let mut apu = Apu::new(ConsoleModel::GameBoyColor);
    apu.write_register(0xFF26, 0x80);
    assert_eq!(div_apu_edge_delay(&mut apu, CgbSpeedMode::Normal), 0);

    for expected_delay in [4, 0, 4] {
        apu.on_speed_switch(CgbSpeedMode::Double);
        assert_eq!(
            div_apu_edge_delay(&mut apu, CgbSpeedMode::Double),
            expected_delay
        );
        apu.on_speed_switch(CgbSpeedMode::Normal);
        assert_eq!(div_apu_edge_delay(&mut apu, CgbSpeedMode::Normal), 0);
    }

    // Powering the APU on aligns its clock with the divider again.
    apu.write_register(0xFF26, 0x00);
    apu.write_register(0xFF26, 0x80);
    assert_eq!(div_apu_edge_delay(&mut apu, CgbSpeedMode::Double), 0);
}

fn write_before_edge(apu: &mut Apu, address: u16, value: u8, t_cycles_to_edge: u16) {
    apu.write_register_for_speed_with_div_apu_signal(
        address,
        value,
        CgbSpeedMode::Normal,
        div_apu_signal_before_edge(t_cycles_to_edge),
    );
}

#[test]
fn power_on_sees_a_div_apu_signal_that_rises_inside_its_last_m_cycle() {
    for (t_cycles_to_edge, high) in [(0x1000, true), (0x1004, true), (0x1005, false)] {
        let mut dmg = Apu::new(ConsoleModel::GameBoy);
        write_before_edge(&mut dmg, 0xFF26, 0x80, t_cycles_to_edge);
        assert_eq!(dmg.skip_next_frame_sequencer_edge, high);

        let mut cgb = Apu::new(ConsoleModel::GameBoyColor);
        write_before_edge(&mut cgb, 0xFF26, 0x80, t_cycles_to_edge);
        let expected_step = if high {
            POWER_ON_DIV_APU_SIGNAL_HIGH_PHASE
        } else {
            0
        };
        assert_eq!(cgb.snapshot().div_apu, expected_step);
    }
}

#[test]
fn trigger_just_before_a_div_apu_edge_reaches_the_envelope_after_it() {
    for (t_cycles_to_edge, expected_counter) in [(4, 1), (8, 0)] {
        let mut apu = Apu::new(ConsoleModel::GameBoy);
        apu.write_register(0xFF26, 0x80);
        apu.frame_sequencer.step = 6;
        apu.write_register(0xFF17, 0x09);
        write_before_edge(&mut apu, 0xFF19, 0x80, t_cycles_to_edge);
        tick_apu_with_edges(&mut apu, 0, &[DerivedEdge::ApuFrameSequencerEdge]);

        assert_eq!(
            apu.channels.channel_2.pulse.envelope.counter, expected_counter,
            "{t_cycles_to_edge} T-cycles before the edge"
        );
    }
}

#[test]
fn trigger_just_before_a_sweep_clock_misses_it() {
    for (console_model, revision, t_cycles_to_edge, misses) in [
        (ConsoleModel::GameBoy, HardwareRevision::DmgCpuB, 4, true),
        (ConsoleModel::GameBoy, HardwareRevision::DmgCpuB, 8, false),
        (
            ConsoleModel::GameBoyColor,
            HardwareRevision::CpuCgbC,
            8,
            true,
        ),
        (
            ConsoleModel::GameBoyColor,
            HardwareRevision::CpuCgbC,
            12,
            false,
        ),
        (
            ConsoleModel::GameBoyColor,
            HardwareRevision::CpuCgbD,
            4,
            true,
        ),
        (
            ConsoleModel::GameBoyColor,
            HardwareRevision::CpuCgbD,
            8,
            false,
        ),
        (
            ConsoleModel::GameBoyColor,
            HardwareRevision::CpuCgbE,
            8,
            true,
        ),
        (
            ConsoleModel::GameBoyColor,
            HardwareRevision::CpuCgbE,
            12,
            false,
        ),
    ] {
        let mut apu = Apu::new_with_revision(console_model, revision);
        apu.write_register(0xFF26, 0x80);
        apu.frame_sequencer.step = 2;
        apu.write_register(0xFF10, 0x20);
        apu.write_register(0xFF12, 0xF0);
        apu.write_register(0xFF14, 0x80);
        let timer = apu.channels.channel_1.sweep.timer;

        for t_cycle in 1..t_cycles_to_edge {
            tick_apu_with_edges(&mut apu, t_cycle, &[]);
        }
        tick_apu_with_edges(
            &mut apu,
            t_cycles_to_edge,
            &[DerivedEdge::ApuFrameSequencerEdge],
        );

        assert_eq!(
            apu.channels.channel_1.sweep.timer == timer,
            misses,
            "{revision:?}, {t_cycles_to_edge} T-cycles before the edge"
        );
    }
}
