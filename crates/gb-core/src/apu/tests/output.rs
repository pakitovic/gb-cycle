use super::*;
use crate::apu::common::APU_INTERNAL_MAX_ABS_OUTPUT_SAMPLE;

#[test]
fn host_normalization_reference_keeps_explicit_pcm_headroom() {
    assert_eq!(APU_INTERNAL_MAX_ABS_OUTPUT_SAMPLE, ANALOG_ONE * 4 * 8);
    assert_eq!(APU_HOST_MAX_ABS_SAMPLE, 963_735_294);

    let normalized_peak =
        APU_INTERNAL_MAX_ABS_OUTPUT_SAMPLE as f64 / APU_HOST_MAX_ABS_SAMPLE as f64;
    assert!((normalized_peak - (16_320.0 / 32_767.0)).abs() < 1.0e-9);
}

#[test]
fn enabled_dac_output_remains_distinct_from_dac_off_even_when_the_channel_is_inactive() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);

    apu.write_register(0xFF12, 0x08);
    let enabled_snapshot = apu.snapshot();

    assert_eq!(enabled_snapshot.output.channel_digital_outputs[0], 0);
    assert_eq!(enabled_snapshot.output.channel_dac_outputs[0], ANALOG_ONE);
    assert_eq!(enabled_snapshot.channel_dac_mask, CHANNEL_ACTIVE_CH1);
    assert_eq!(enabled_snapshot.channel_active_mask, 0x00);

    apu.write_register(0xFF12, 0x00);
    let disabled_snapshot = apu.snapshot();

    assert_eq!(disabled_snapshot.output.channel_digital_outputs[0], 0);
    assert_eq!(disabled_snapshot.channel_dac_mask, 0x00);
    assert_eq!(disabled_snapshot.channel_active_mask, 0x00);
}

#[test]
fn disabling_the_last_dac_keeps_the_previous_analog_level_alive_until_the_fade_advances() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF12, 0x08);
    apu.write_register(0xFF24, 0x00);
    apu.write_register(0xFF25, NR51_LEFT_ROUTE_CH1_BIT | NR51_RIGHT_ROUTE_CH1_BIT);

    tick_apu_with_edges(&mut apu, 0, &[]);
    let charged = apu.snapshot().output;
    assert!(charged.hpf_capacitor.left > 0);
    assert!(charged.hpf_capacitor.right > 0);

    apu.write_register(0xFF12, 0x00);
    let dac_off = apu.snapshot().output;

    assert_eq!(dac_off.channel_digital_outputs[0], 0);
    assert_eq!(apu.snapshot().channel_dac_mask, 0x00);
    assert!(dac_off.channel_dac_outputs[0] > 0);
    assert_eq!(
        dac_off.channel_dac_outputs[0],
        charged.channel_dac_outputs[0]
    );
    assert!(dac_off.hpf_output.left > 0);
    assert!(dac_off.hpf_output.right > 0);
    assert_eq!(dac_off.hpf_capacitor, charged.hpf_capacitor);
}

#[test]
fn hpf_capacitor_keeps_evolving_while_the_last_dac_fades_and_then_freezes_after_settling() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF12, 0x08);
    apu.write_register(0xFF24, 0x00);
    apu.write_register(0xFF25, NR51_LEFT_ROUTE_CH1_BIT | NR51_RIGHT_ROUTE_CH1_BIT);

    tick_apu_with_edges(&mut apu, 0, &[]);
    apu.write_register(0xFF12, 0x00);
    let after_write = apu.snapshot().output;

    tick_apu_with_edges(&mut apu, 1, &[]);
    let after_first_dac_off_tick = apu.snapshot().output;
    tick_apu_with_edges(&mut apu, 2, &[]);
    let after_second_dac_off_tick = apu.snapshot().output;

    assert!(after_write.channel_dac_outputs[0] > after_first_dac_off_tick.channel_dac_outputs[0]);
    assert!(
        after_first_dac_off_tick.channel_dac_outputs[0]
            > after_second_dac_off_tick.channel_dac_outputs[0]
    );
    assert!(after_first_dac_off_tick.hpf_output.left < after_write.hpf_output.left);
    assert!(after_first_dac_off_tick.hpf_output.right < after_write.hpf_output.right);
    assert_ne!(
        after_first_dac_off_tick.hpf_capacitor,
        after_write.hpf_capacitor
    );

    let mut settled = after_second_dac_off_tick;
    let mut settled_tick = None;
    for t_cycle in 3..=1024 {
        tick_apu_with_edges(&mut apu, t_cycle, &[]);
        settled = apu.snapshot().output;
        if settled.channel_dac_outputs[0] == 0 {
            settled_tick = Some(t_cycle);
            break;
        }
    }

    assert!(
        settled_tick.is_some(),
        "expected DAC-off fade to settle within a bounded number of T-cycles"
    );
    assert_eq!(settled.hpf_output.left, 0);
    assert_eq!(settled.hpf_output.right, 0);

    let frozen_capacitor = settled.hpf_capacitor;
    tick_apu_with_edges(&mut apu, settled_tick.unwrap() + 1, &[]);
    let after_settled_first_tick = apu.snapshot().output;
    tick_apu_with_edges(&mut apu, settled_tick.unwrap() + 2, &[]);
    let after_settled_second_tick = apu.snapshot().output;

    assert_eq!(after_settled_first_tick.channel_dac_outputs[0], 0);
    assert_eq!(after_settled_second_tick.channel_dac_outputs[0], 0);
    assert_eq!(after_settled_first_tick.hpf_output.left, 0);
    assert_eq!(after_settled_first_tick.hpf_output.right, 0);
    assert_eq!(after_settled_second_tick.hpf_output.left, 0);
    assert_eq!(after_settled_second_tick.hpf_output.right, 0);
    assert_eq!(after_settled_first_tick.hpf_capacitor, frozen_capacitor);
    assert_eq!(after_settled_second_tick.hpf_capacitor, frozen_capacitor);
}

#[test]
fn routed_nonzero_vin_does_not_keep_the_output_path_connected_without_channel_dacs() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.master.vin_input = ApuStereoOutputSnapshot::new(ANALOG_ONE, ANALOG_ONE / 2);
    apu.write_register(0xFF24, NR50_VIN_LEFT_BIT | NR50_VIN_RIGHT_BIT);

    let routed = apu.snapshot().output;
    assert_eq!(routed.channel_dac_outputs, [0; CHANNEL_COUNT]);
    assert_eq!(
        routed.vin_analog_output,
        ApuStereoOutputSnapshot::new(ANALOG_ONE, ANALOG_ONE / 2)
    );
    assert_eq!(routed.mixer_output.left, ANALOG_ONE);
    assert_eq!(routed.mixer_output.right, ANALOG_ONE / 2);
    assert_eq!(routed.master_output.left, 0);
    assert_eq!(routed.master_output.right, 0);
    assert_eq!(routed.hpf_output.left, 0);
    assert_eq!(routed.hpf_output.right, 0);
    assert_eq!(routed.hpf_capacitor.left, 0);
    assert_eq!(routed.hpf_capacitor.right, 0);

    tick_apu_with_edges(&mut apu, 0, &[]);
    let settled = apu.snapshot().output;
    assert_eq!(settled.hpf_output.left, 0);
    assert_eq!(settled.hpf_output.right, 0);
    assert_eq!(settled.hpf_capacitor.left, 0);
    assert_eq!(settled.hpf_capacitor.right, 0);
}

#[test]
fn nr51_routes_channel_dac_outputs_independently_to_left_and_right_buses() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF12, 0x08);
    apu.write_register(0xFF17, 0x08);
    apu.write_register(0xFF25, NR51_LEFT_ROUTE_CH1_BIT | NR51_RIGHT_ROUTE_CH2_BIT);

    let snapshot = apu.snapshot();

    assert_eq!(
        snapshot.output.channel_dac_outputs,
        [ANALOG_ONE, ANALOG_ONE, 0, 0]
    );
    assert_eq!(snapshot.output.vin_analog_output.left, 0);
    assert_eq!(snapshot.output.vin_analog_output.right, 0);
    assert_eq!(snapshot.output.mixer_output.left, ANALOG_ONE);
    assert_eq!(snapshot.output.mixer_output.right, ANALOG_ONE);
    assert_eq!(snapshot.output.master_output.left, ANALOG_ONE);
    assert_eq!(snapshot.output.master_output.right, ANALOG_ONE);
}

#[test]
fn nr50_vin_bits_route_the_explicit_neutral_vin_lane_without_altering_channel_mix() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF12, 0x08);
    apu.write_register(0xFF25, NR51_LEFT_ROUTE_CH1_BIT | NR51_RIGHT_ROUTE_CH1_BIT);
    apu.write_register(0xFF24, 0x00);

    let baseline = apu.snapshot().output;
    assert_eq!(baseline.vin_analog_output.left, 0);
    assert_eq!(baseline.vin_analog_output.right, 0);
    assert_eq!(baseline.master_output.left, ANALOG_ONE);
    assert_eq!(baseline.master_output.right, ANALOG_ONE);

    apu.write_register(0xFF24, NR50_VIN_LEFT_BIT | NR50_VIN_RIGHT_BIT);
    let vin_routed = apu.snapshot().output;

    assert_eq!(vin_routed.vin_analog_output.left, 0);
    assert_eq!(vin_routed.vin_analog_output.right, 0);
    assert_eq!(vin_routed.mixer_output.left, baseline.mixer_output.left);
    assert_eq!(vin_routed.mixer_output.right, baseline.mixer_output.right);
    assert_eq!(vin_routed.master_output.left, baseline.master_output.left);
    assert_eq!(vin_routed.master_output.right, baseline.master_output.right);
}

#[test]
fn nr50_volume_zero_still_scales_by_one_and_seven_scales_by_eight() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF12, 0x08);
    apu.write_register(0xFF25, NR51_LEFT_ROUTE_CH1_BIT | NR51_RIGHT_ROUTE_CH1_BIT);

    apu.write_register(0xFF24, 0x00);
    let quiet_snapshot = apu.snapshot();
    assert_eq!(quiet_snapshot.output.master_output.left, ANALOG_ONE);
    assert_eq!(quiet_snapshot.output.master_output.right, ANALOG_ONE);

    apu.write_register(0xFF24, NR50_MAX_VOLUME_BOTH);
    let loud_snapshot = apu.snapshot();
    assert_eq!(loud_snapshot.output.master_output.left, ANALOG_ONE * 8);
    assert_eq!(loud_snapshot.output.master_output.right, ANALOG_ONE * 8);
}

#[test]
fn hpf_state_persists_across_t_cycles_and_pulls_the_output_towards_zero() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF12, 0x08);
    apu.write_register(0xFF24, 0x00);
    apu.write_register(0xFF25, NR51_LEFT_ROUTE_CH1_BIT | NR51_RIGHT_ROUTE_CH1_BIT);

    let before = apu.snapshot().output;
    assert_eq!(before.hpf_output.left, ANALOG_ONE);
    assert_eq!(before.hpf_output.right, ANALOG_ONE);
    assert_eq!(before.hpf_capacitor.left, 0);
    assert_eq!(before.hpf_capacitor.right, 0);

    tick_apu_with_edges(&mut apu, 0, &[]);
    let after_first_tick = apu.snapshot().output;
    assert_eq!(after_first_tick.hpf_output.left, ANALOG_ONE);
    assert_eq!(after_first_tick.hpf_output.right, ANALOG_ONE);
    assert!(after_first_tick.hpf_capacitor.left > 0);
    assert!(after_first_tick.hpf_capacitor.right > 0);

    tick_apu_with_edges(&mut apu, 1, &[]);
    let after_second_tick = apu.snapshot().output;
    assert!(after_second_tick.hpf_output.left < after_first_tick.hpf_output.left);
    assert!(after_second_tick.hpf_output.right < after_first_tick.hpf_output.right);
    assert!(after_second_tick.hpf_capacitor.left > after_first_tick.hpf_capacitor.left);
    assert!(after_second_tick.hpf_capacitor.right > after_first_tick.hpf_capacitor.right);
}

#[test]
fn output_path_selects_the_expected_hpf_charge_model_per_console_model() {
    assert_eq!(
        Apu::new(ConsoleModel::GameBoy).output_path.hpf_charge_model,
        HpfChargeModel::Dmg0Dmg
    );
    assert_eq!(
        Apu::new(ConsoleModel::GameBoy).output_path.hpf_charge_model,
        HpfChargeModel::Dmg0Dmg
    );
    assert_eq!(
        Apu::new(ConsoleModel::GameBoyPocket)
            .output_path
            .hpf_charge_model,
        HpfChargeModel::MgbCgb
    );
    assert_eq!(
        Apu::new(ConsoleModel::GameBoyColor)
            .output_path
            .hpf_charge_model,
        HpfChargeModel::MgbCgb
    );
}

#[test]
fn extra_length_clocking_ignores_the_written_enable_only_through_cgb_b() {
    for revision in [
        HardwareRevision::CpuCgb0,
        HardwareRevision::CpuCgbA,
        HardwareRevision::CpuCgbB,
    ] {
        assert_eq!(
            extra_length_clocking_policy(revision),
            ExtraLengthClockingPolicy::IgnoresWrittenLengthEnable,
            "{revision:?}"
        );
    }

    for revision in [
        HardwareRevision::DmgCpu0,
        HardwareRevision::DmgCpuC,
        HardwareRevision::CpuMgb,
        HardwareRevision::CpuCgbC,
        HardwareRevision::CpuCgbD,
        HardwareRevision::CpuCgbE,
        HardwareRevision::CpuAgb0,
        HardwareRevision::CpuAgbA,
    ] {
        assert_eq!(
            extra_length_clocking_policy(revision),
            ExtraLengthClockingPolicy::RequiresLengthEnable,
            "{revision:?}"
        );
    }
}

#[test]
fn cgb_hpf_settles_at_the_same_rate_in_double_speed() {
    let mut normal = Apu::new(ConsoleModel::GameBoyColor);
    normal.write_register(0xFF26, 0x80);
    normal.write_register(0xFF12, 0x08);
    normal.write_register(0xFF24, 0x00);
    normal.write_register(0xFF25, NR51_LEFT_ROUTE_CH1_BIT | NR51_RIGHT_ROUTE_CH1_BIT);
    let mut double = normal.clone();

    // Double speed has two CPU T-cycles in the time of one APU clock.
    for t_cycle in 0..64 {
        let context = CycleContext::for_cycle(TCycle::new(t_cycle));
        normal.tick_t_cycle_for_speed(&context, CgbSpeedMode::Normal);
    }
    for t_cycle in 0..128 {
        let context = CycleContext::for_cycle(TCycle::new(t_cycle));
        double.tick_t_cycle_for_speed(&context, CgbSpeedMode::Double);
    }

    let normal = normal.snapshot().output;
    assert!(normal.hpf_capacitor.left > 0);
    assert_eq!(double.snapshot().output, normal);
}

#[test]
fn cgb_hpf_settles_more_aggressively_than_dmg() {
    let mut dmg = Apu::new(ConsoleModel::GameBoy);
    let mut cgb = Apu::new(ConsoleModel::GameBoyColor);

    for apu in [&mut dmg, &mut cgb] {
        apu.write_register(0xFF26, 0x80);
        apu.write_register(0xFF12, 0x08);
        apu.write_register(0xFF24, 0x00);
        apu.write_register(0xFF25, NR51_LEFT_ROUTE_CH1_BIT | NR51_RIGHT_ROUTE_CH1_BIT);
    }

    tick_apu_with_edges(&mut dmg, 0, &[]);
    tick_apu_with_edges(&mut cgb, 0, &[]);

    let dmg_after_first_tick = dmg.snapshot().output;
    let cgb_after_first_tick = cgb.snapshot().output;
    assert!(cgb_after_first_tick.hpf_capacitor.left > dmg_after_first_tick.hpf_capacitor.left);
    assert!(cgb_after_first_tick.hpf_capacitor.right > dmg_after_first_tick.hpf_capacitor.right);

    tick_apu_with_edges(&mut dmg, 1, &[]);
    tick_apu_with_edges(&mut cgb, 1, &[]);

    let dmg_after_second_tick = dmg.snapshot().output;
    let cgb_after_second_tick = cgb.snapshot().output;
    assert!(cgb_after_second_tick.hpf_output.left < dmg_after_second_tick.hpf_output.left);
    assert!(cgb_after_second_tick.hpf_output.right < dmg_after_second_tick.hpf_output.right);
}

#[test]
fn host_output_sample_matches_the_live_post_hpf_output_snapshot() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF12, 0x08);
    apu.write_register(0xFF24, NR50_MAX_VOLUME_BOTH);
    apu.write_register(0xFF25, NR51_LEFT_ROUTE_CH1_BIT | NR51_RIGHT_ROUTE_CH1_BIT);

    let output_snapshot = apu.snapshot().output.hpf_output;

    assert_eq!(
        apu.host_output_sample(),
        ApuHostSample {
            left: output_snapshot.left,
            right: output_snapshot.right,
        }
    );
}

#[test]
fn recorded_channel_sample_pre_hpf_matches_the_isolated_routed_master_lane() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF12, 0x08);
    apu.write_register(0xFF24, NR50_MAX_VOLUME_BOTH);
    apu.write_register(0xFF25, NR51_LEFT_ROUTE_CH1_BIT | NR51_RIGHT_ROUTE_CH1_BIT);

    let output_snapshot = apu.snapshot().output.master_output;

    assert_eq!(
        apu.recorded_channel_sample_pre_hpf(ApuRecordedChannel::Ch1),
        ApuHostSample {
            left: output_snapshot.left,
            right: output_snapshot.right,
        }
    );
}

#[test]
fn recorded_channel_sample_pre_hpf_respects_nr51_routing_and_nr50_scaling() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF17, 0x08);
    apu.write_register(0xFF24, 0x50);
    apu.write_register(0xFF25, NR51_RIGHT_ROUTE_CH2_BIT);

    assert_eq!(
        apu.recorded_channel_sample_pre_hpf(ApuRecordedChannel::Ch2),
        ApuHostSample {
            left: 0,
            right: ANALOG_ONE,
        }
    );
    assert_eq!(
        apu.recorded_channel_sample_pre_hpf(ApuRecordedChannel::Ch1),
        ApuHostSample::default()
    );
}

#[test]
fn recorded_channel_mix_pre_hpf_respects_empty_single_and_full_masks() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF12, 0x08);
    apu.write_register(0xFF17, 0x08);
    apu.write_register(0xFF24, NR50_MAX_VOLUME_BOTH);
    apu.write_register(
        0xFF25,
        NR51_LEFT_ROUTE_CH1_BIT
            | NR51_RIGHT_ROUTE_CH1_BIT
            | NR51_LEFT_ROUTE_CH2_BIT
            | NR51_RIGHT_ROUTE_CH2_BIT,
    );

    assert_eq!(
        apu.recorded_channel_mix_pre_hpf(ApuRecordedChannelMask::NONE),
        ApuHostSample::default()
    );

    let ch1_mask = ApuRecordedChannelMask::NONE.with_channel(ApuRecordedChannel::Ch1, true);
    assert_eq!(
        apu.recorded_channel_mix_pre_hpf(ch1_mask),
        apu.recorded_channel_sample_pre_hpf(ApuRecordedChannel::Ch1)
    );

    assert_eq!(
        apu.recorded_channel_mix_pre_hpf(ApuRecordedChannelMask::ALL),
        apu.snapshot().output.master_output.into()
    );
}

#[test]
fn recorded_channel_mix_pre_hpf_sums_only_the_selected_channels() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF12, 0x08);
    apu.write_register(0xFF17, 0x08);
    apu.write_register(0xFF1A, 0x80);
    apu.write_register(0xFF1C, 0x20);
    apu.write_register(0xFF24, NR50_MAX_VOLUME_BOTH);
    apu.write_register(
        0xFF25,
        NR51_LEFT_ROUTE_CH1_BIT
            | NR51_RIGHT_ROUTE_CH1_BIT
            | NR51_LEFT_ROUTE_CH2_BIT
            | NR51_RIGHT_ROUTE_CH2_BIT
            | NR51_LEFT_ROUTE_CH3_BIT
            | NR51_RIGHT_ROUTE_CH3_BIT,
    );

    let channel_mask = ApuRecordedChannelMask::NONE
        .with_channel(ApuRecordedChannel::Ch1, true)
        .with_channel(ApuRecordedChannel::Ch3, true);

    let ch1 = apu.recorded_channel_sample_pre_hpf(ApuRecordedChannel::Ch1);
    let ch3 = apu.recorded_channel_sample_pre_hpf(ApuRecordedChannel::Ch3);

    assert_eq!(
        apu.recorded_channel_mix_pre_hpf(channel_mask),
        ApuHostSample {
            left: ch1.left + ch3.left,
            right: ch1.right + ch3.right,
        }
    );
}

#[test]
fn recorded_channel_mix_tap_reports_connection_state_for_selected_channels() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF12, 0x08);
    apu.write_register(0xFF24, NR50_MAX_VOLUME_BOTH);
    apu.write_register(0xFF25, NR51_LEFT_ROUTE_CH1_BIT | NR51_RIGHT_ROUTE_CH1_BIT);

    let ch1_mask = ApuRecordedChannelMask::NONE.with_channel(ApuRecordedChannel::Ch1, true);
    let tap = apu.recorded_channel_mix_tap_pre_hpf(ch1_mask);
    assert_eq!(
        tap.sample,
        apu.recorded_channel_sample_pre_hpf(ApuRecordedChannel::Ch1)
    );
    assert!(tap.any_output_connected);

    let unrouted_mask = ApuRecordedChannelMask::NONE.with_channel(ApuRecordedChannel::Ch4, true);
    let unrouted_tap = apu.recorded_channel_mix_tap_pre_hpf(unrouted_mask);
    assert_eq!(unrouted_tap.sample, ApuHostSample::default());
    assert!(!unrouted_tap.any_output_connected);
}

#[test]
fn host_dc_blocker_decays_constant_dc_bias_towards_zero() {
    let mut blocker = ApuHostDcBlocker::new(ConsoleModel::GameBoy, 96_000);
    let mut filtered = ApuHostSample::default();

    for _ in 0..4_096 {
        filtered = blocker.filter_sample(ApuHostSample {
            left: ANALOG_ONE,
            right: -ANALOG_ONE,
        });
    }

    assert!(filtered.left.abs() < 10_000);
    assert!(filtered.right.abs() < 10_000);
}

#[test]
fn host_dc_blocker_reset_restores_the_initial_step_response() {
    let mut blocker = ApuHostDcBlocker::new(ConsoleModel::GameBoy, 96_000);

    let first = blocker.filter_sample(ApuHostSample {
        left: ANALOG_ONE,
        right: ANALOG_ONE,
    });
    for _ in 0..128 {
        let _ = blocker.filter_sample(ApuHostSample {
            left: ANALOG_ONE,
            right: ANALOG_ONE,
        });
    }

    blocker.reset();
    let after_reset = blocker.filter_sample(ApuHostSample {
        left: ANALOG_ONE,
        right: ANALOG_ONE,
    });

    assert_eq!(first, after_reset);
}

#[test]
fn host_hpf_matches_the_output_path_step_response() {
    let mut hpf = ApuHostHpf::new(ConsoleModel::GameBoy);

    let first = hpf.filter_t_cycle(
        ApuHostSample {
            left: ANALOG_ONE,
            right: -ANALOG_ONE,
        },
        true,
    );
    assert_eq!(
        first,
        ApuHostSample {
            left: ANALOG_ONE,
            right: -ANALOG_ONE,
        }
    );

    let second = hpf.filter_t_cycle(
        ApuHostSample {
            left: ANALOG_ONE,
            right: -ANALOG_ONE,
        },
        true,
    );
    assert!(second.left < first.left);
    assert!(second.right > first.right);

    let disconnected = hpf.filter_t_cycle(
        ApuHostSample {
            left: ANALOG_ONE,
            right: -ANALOG_ONE,
        },
        false,
    );
    assert_eq!(disconnected, ApuHostSample::default());

    hpf.reset();
    let after_reset = hpf.filter_t_cycle(
        ApuHostSample {
            left: ANALOG_ONE,
            right: -ANALOG_ONE,
        },
        true,
    );
    assert_eq!(after_reset, first);
}

#[test]
fn sample_capture_rejects_zero_sample_rate() {
    assert_eq!(
        ApuSampleCapture::new(0).expect_err("zero sample rate must fail"),
        ApuSampleCaptureError::OutputSampleRateZero
    );
}

#[test]
fn sample_capture_can_emit_one_sample_per_t_cycle() {
    let mut capture =
        ApuSampleCapture::new(DMG_FAMILY_APU_CAPTURE_CLOCK_HZ).expect("valid sample rate");

    capture.record_output_t_cycle(ApuHostSample { left: 1, right: -1 });
    capture.record_output_t_cycle(ApuHostSample { left: 2, right: -2 });
    capture.record_output_t_cycle(ApuHostSample { left: 3, right: -3 });

    assert_eq!(
        capture.drain_samples(),
        vec![
            ApuHostSample { left: 1, right: -1 },
            ApuHostSample { left: 2, right: -2 },
            ApuHostSample { left: 3, right: -3 },
        ]
    );
}

#[test]
fn sample_capture_emits_constant_samples_at_the_requested_fractional_rate() {
    let mut capture =
        ApuSampleCapture::new(DMG_FAMILY_APU_CAPTURE_CLOCK_HZ / 4).expect("valid sample rate");

    for _ in 0..8 {
        capture.record_output_t_cycle(ApuHostSample { left: 7, right: -7 });
    }

    assert_eq!(
        capture.drain_samples(),
        vec![
            ApuHostSample { left: 7, right: -7 },
            ApuHostSample { left: 7, right: -7 },
        ]
    );
}

#[test]
fn sample_capture_bandlimits_mid_interval_step_changes() {
    let mut capture =
        ApuSampleCapture::new(DMG_FAMILY_APU_CAPTURE_CLOCK_HZ / 4).expect("valid sample rate");

    for sample in [
        ApuHostSample { left: 0, right: 0 },
        ApuHostSample { left: 0, right: 0 },
        ApuHostSample { left: 0, right: 0 },
        ApuHostSample {
            left: 100,
            right: -100,
        },
    ] {
        capture.record_output_t_cycle(sample);
    }

    for _ in 0..28 {
        capture.record_output_t_cycle(ApuHostSample {
            left: 100,
            right: -100,
        });
    }

    let captured = capture.drain_samples();

    assert!(
        captured.len() >= 8,
        "expected enough host samples to observe the delayed band-limited transition"
    );

    assert!(captured[0].left <= 0);
    assert!(captured[1].left <= 0);
    assert!(captured[3].left < 25);
    assert!(captured[4].left > 25);
    assert!(captured[4].left < 100);
    assert!(captured[5].left > 100);
    assert_eq!(captured[7].left, 100);

    assert!(captured[0].right >= 0);
    assert!(captured[5].right < -100);
    assert_eq!(captured[7].right, -100);
}

#[test]
fn sample_capture_produces_the_exact_requested_sample_count_over_one_second() {
    let mut capture = ApuSampleCapture::new(48_000).expect("valid sample rate");

    for _ in 0..DMG_FAMILY_APU_CAPTURE_CLOCK_HZ {
        capture.record_output_t_cycle(ApuHostSample::default());
    }

    assert_eq!(capture.pending_sample_count(), 48_000);
    assert_eq!(capture.drain_samples().len(), 48_000);
}

#[test]
fn sample_capture_can_drain_into_a_reusable_buffer() {
    let mut capture =
        ApuSampleCapture::new(DMG_FAMILY_APU_CAPTURE_CLOCK_HZ).expect("valid sample rate");
    let mut reusable_buffer = vec![ApuHostSample {
        left: 99,
        right: -99,
    }];

    capture.record_output_t_cycle(ApuHostSample { left: 7, right: -7 });
    capture.record_output_t_cycle(ApuHostSample { left: 8, right: -8 });

    capture.drain_samples_into(&mut reusable_buffer);

    assert_eq!(
        reusable_buffer,
        vec![
            ApuHostSample { left: 7, right: -7 },
            ApuHostSample { left: 8, right: -8 },
        ]
    );
    assert_eq!(capture.pending_sample_count(), 0);
}

#[test]
fn mixer_and_hpf_output_change_immediately_when_routing_changes() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF12, 0x08);
    apu.write_register(0xFF24, 0x00);
    apu.write_register(0xFF25, NR51_RIGHT_ROUTE_CH1_BIT);

    let right_only = apu.snapshot().output;
    assert_eq!(right_only.master_output.left, 0);
    assert_eq!(right_only.master_output.right, ANALOG_ONE);
    assert_eq!(right_only.hpf_output.left, 0);
    assert_eq!(right_only.hpf_output.right, ANALOG_ONE);

    apu.write_register(0xFF25, NR51_LEFT_ROUTE_CH1_BIT);
    let left_only = apu.snapshot().output;
    assert_eq!(left_only.master_output.left, ANALOG_ONE);
    assert_eq!(left_only.master_output.right, 0);
    assert_eq!(left_only.hpf_output.left, ANALOG_ONE);
    assert_eq!(left_only.hpf_output.right, 0);
}

#[test]
fn early_cgb_clocks_length_on_nrx4_writes_that_leave_length_disabled() {
    // (length register, load for one remaining step, DAC register, DAC value, NRx4, NR52 bit)
    let channels = [
        (0xFF11, 0x3F, 0xFF12, 0xF0, 0xFF14, 0x01),
        (0xFF16, 0x3F, 0xFF17, 0xF0, 0xFF19, 0x02),
        (0xFF1B, 0xFF, 0xFF1A, 0x80, 0xFF1E, 0x04),
        (0xFF20, 0x3F, 0xFF21, 0xF0, 0xFF23, 0x08),
    ];

    for (revision, clocks) in [
        (HardwareRevision::CpuCgb0, true),
        (HardwareRevision::CpuCgbC, false),
        (HardwareRevision::CpuCgbE, false),
    ] {
        for (length, length_load, dac, dac_value, nrx4, status_bit) in channels {
            for (next_step, step_allows_extra_clock) in [(6, false), (7, true)] {
                let mut apu = Apu::new_with_revision(ConsoleModel::GameBoyColor, revision);
                apu.write_register(0xFF26, 0x80);
                apu.frame_sequencer.apply_startup_phase(6);
                apu.write_register(dac, dac_value);
                apu.write_register(length, length_load);
                apu.write_register(nrx4, CHANNEL_TRIGGER_BIT);
                apu.frame_sequencer.apply_startup_phase(next_step);

                apu.write_register(nrx4, 0x00);

                let active = apu.read_register(0xFF26) & status_bit != 0;
                assert_eq!(
                    active,
                    !(clocks && step_allows_extra_clock),
                    "{revision:?} NRx4 {nrx4:#06X} next step {next_step}"
                );
            }
        }
    }
}

#[test]
fn settled_mix_never_changes_the_output_path() {
    let writes: &[(u64, u16, u8)] = &[
        (0, 0xFF26, 0x80),
        (1, 0xFF25, 0xFF),
        (2, 0xFF24, 0x77),
        (3, 0xFF12, 0xF3),
        (4, 0xFF13, 0xF0),
        (5, 0xFF14, 0x87),
        (300, 0xFF17, 0xA0),
        (301, 0xFF18, 0xFF),
        (302, 0xFF19, 0x87),
        (900, 0xFF25, 0x12),
        (1500, 0xFF24, 0x30),
        (2000, 0xFF12, 0x00),
        (2100, 0xFF12, 0x08),
        (2200, 0xFF12, 0x00),
        (4000, 0xFF17, 0x00),
        (6000, 0xFF26, 0x00),
        (6100, 0xFF26, 0x80),
        (6101, 0xFF25, 0xFF),
        (6102, 0xFF21, 0xF0),
        (6103, 0xFF23, 0x80),
    ];

    for model in [ConsoleModel::GameBoy, ConsoleModel::GameBoyColor] {
        let mut apu = Apu::new(model);
        let mut always_mixed = apu.clone();
        let mut settled_ticks = 0;
        for t_cycle in 0..8000 {
            for &(_, address, value) in writes.iter().filter(|write| write.0 == t_cycle) {
                apu.write_register(address, value);
                always_mixed.write_register(address, value);
            }
            let edges: &[DerivedEdge] = match t_cycle % 1024 {
                0 => &[DerivedEdge::ApuFrameSequencerEdge],
                512 => &[DerivedEdge::ApuEnvelopeReloadEdge],
                _ => &[],
            };

            always_mixed.settled_mix.clear();
            tick_apu_with_edges(&mut apu, t_cycle, edges);
            tick_apu_with_edges(&mut always_mixed, t_cycle, edges);

            settled_ticks += u32::from(apu.settled_mix.is_settled());
            assert_eq!(apu.capture_save_state(), always_mixed.capture_save_state());
        }
        assert!(settled_ticks > 0);
    }
}
