use super::*;

const CH2_ENVELOPE: u16 = 0xFF17;
const CH2_CONTROL: u16 = 0xFF19;

fn triggered_apu(console_model: ConsoleModel, envelope: u8) -> Apu {
    let mut apu = Apu::new(console_model);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(CH2_ENVELOPE, envelope);
    apu.write_register(CH2_CONTROL, CHANNEL_TRIGGER_BIT);
    apu
}

fn volume(apu: &Apu) -> u8 {
    apu.channels.channel_2.pulse.envelope.current_volume
}

fn rise(apu: &mut Apu) {
    tick_apu_with_edges(apu, 0, &[DerivedEdge::ApuEnvelopeReloadEdge]);
}

fn fall(apu: &mut Apu) {
    tick_apu_with_edges(apu, 0, &[DerivedEdge::ApuFrameSequencerEdge]);
}

#[test]
fn volume_moves_one_edge_after_the_step_that_counts() {
    let mut apu = triggered_apu(ConsoleModel::GameBoyColor, 0x51);
    apu.frame_sequencer.apply_startup_phase(6);

    fall(&mut apu);
    assert_eq!(volume(&apu), 5);
    rise(&mut apu);
    assert_eq!(volume(&apu), 5);
    fall(&mut apu);
    assert_eq!(volume(&apu), 4);
}

#[test]
fn trigger_between_the_count_and_the_volume_step_waits_for_the_next_count() {
    let mut apu = triggered_apu(ConsoleModel::GameBoyColor, 0x51);
    apu.frame_sequencer.apply_startup_phase(7);

    rise(&mut apu);
    fall(&mut apu);
    assert_eq!(volume(&apu), 5);

    run_envelope_step(&mut apu);
    assert_eq!(volume(&apu), 4);
}

#[test]
fn counter_keeps_running_with_pace_zero_on_every_model() {
    for console_model in [ConsoleModel::GameBoy, ConsoleModel::GameBoyColor] {
        let mut apu = triggered_apu(console_model, 0x50);

        for expected_counter in [7, 6, 5] {
            run_envelope_step(&mut apu);
            assert_eq!(
                apu.channels.channel_2.pulse.envelope.counter,
                expected_counter
            );
            assert_eq!(volume(&apu), 5);
        }

        // The new pace waits until the running count ends.
        apu.write_register(CH2_ENVELOPE, 0x51);
        let volume_after_write = volume(&apu);
        for _ in 0..4 {
            run_envelope_step(&mut apu);
            assert_eq!(volume(&apu), volume_after_write, "{console_model:?}");
        }
        run_envelope_step(&mut apu);
        assert_eq!(volume(&apu), volume_after_write - 1, "{console_model:?}");
    }
}

#[test]
fn live_write_that_finds_the_counter_at_zero_moves_the_volume_on_the_next_edge() {
    let mut apu = triggered_apu(ConsoleModel::GameBoyColor, 0x50);
    apu.frame_sequencer.apply_startup_phase(2);
    apu.write_register(CH2_ENVELOPE, 0x53);
    assert_eq!(volume(&apu), 4);

    rise(&mut apu);
    fall(&mut apu);
    assert_eq!(volume(&apu), 3);
    assert_eq!(apu.channels.channel_2.pulse.envelope.counter, 3);
}

#[test]
fn live_write_while_the_volume_clock_is_high_reloads_or_cancels_the_step() {
    for (value, expected_volume, expected_counter) in [(0x54, 4, 4), (0x50, 5, 0)] {
        let mut apu = triggered_apu(ConsoleModel::GameBoyColor, 0x51);
        apu.frame_sequencer.apply_startup_phase(6);
        fall(&mut apu);
        rise(&mut apu);
        apu.write_register(CH2_ENVELOPE, value);
        fall(&mut apu);

        assert_eq!(volume(&apu), expected_volume, "{value:#04X}");
        assert_eq!(
            apu.channels.channel_2.pulse.envelope.counter, expected_counter,
            "{value:#04X}"
        );
    }
}

#[test]
fn save_state_preserves_a_volume_clock_that_is_high() {
    let mut uninterrupted = triggered_apu(ConsoleModel::GameBoyColor, 0x51);
    uninterrupted.frame_sequencer.apply_startup_phase(6);
    fall(&mut uninterrupted);
    rise(&mut uninterrupted);

    let mut restored = Apu::new(ConsoleModel::GameBoyColor);
    restored.restore_save_state(&uninterrupted.capture_save_state());
    for apu in [&mut uninterrupted, &mut restored] {
        fall(apu);
        assert_eq!(volume(apu), 4);
    }
    assert_eq!(
        restored.capture_save_state(),
        uninterrupted.capture_save_state()
    );
}

#[test]
fn envelope_state_from_an_older_save_still_loads() {
    let mut apu = triggered_apu(ConsoleModel::GameBoyColor, 0x10);
    let mut state = serde_json::to_value(apu.capture_save_state()).unwrap();
    // A finished envelope as 0.4.7 stored it: pace `1`, timer `1`, volume `0`.
    state["channels"]["channel_2"]["pulse"]["envelope"] = serde_json::json!({
        "initial_volume": 1,
        "increase": false,
        "pace": 1,
        "automatic_updates_enabled": false,
        "timer": 1,
        "current_volume": 0,
        "cgb_live_write_short_reload": false,
        "cgb_live_write_pending_even_tick": false,
    });
    state
        .as_object_mut()
        .unwrap()
        .remove("late_frame_edge_rises");
    apu.restore_save_state(&serde_json::from_value(state).unwrap());

    for _ in 0..3 {
        run_envelope_step(&mut apu);
        assert_eq!(volume(&apu), 0);
    }
}

#[test]
fn double_speed_reload_edges_keep_the_delay_of_the_frame_sequencer_edges() {
    let mut apu = triggered_apu(ConsoleModel::GameBoyColor, 0x51);
    apu.on_speed_switch(CgbSpeedMode::Double);
    apu.channels.channel_2.pulse.envelope.counter = 0;

    let mut context = CycleContext::for_cycle(TCycle::new(0));
    context.push_derived_edge(DerivedEdge::ApuEnvelopeReloadEdge);
    apu.tick_t_cycle_for_speed(&context, CgbSpeedMode::Double);
    for t_cycle in 1..=4 {
        assert!(!apu.channels.channel_2.pulse.envelope.clock.high);
        tick_apu_for_speed(&mut apu, t_cycle, CgbSpeedMode::Double);
    }
    assert!(apu.channels.channel_2.pulse.envelope.clock.high);
    assert_eq!(apu.snapshot().div_apu, 0);
}

#[test]
fn double_speed_volume_step_lands_one_m_cycle_after_the_divider_edge_on_late_cgb() {
    for (revision, switches, expected_delay) in [
        (HardwareRevision::CpuCgbC, 0, 0),
        (HardwareRevision::CpuCgbC, 1, 4),
        (HardwareRevision::CpuCgbD, 0, 4),
        (HardwareRevision::CpuCgbD, 1, 4),
        (HardwareRevision::CpuCgbE, 0, 4),
        (HardwareRevision::CpuCgbE, 1, 4),
    ] {
        let mut apu = Apu::new_with_revision(ConsoleModel::GameBoyColor, revision);
        apu.write_register(0xFF26, 0x80);
        apu.write_register(CH2_ENVELOPE, 0x51);
        apu.write_register(CH2_CONTROL, CHANNEL_TRIGGER_BIT);
        for _ in 0..switches {
            apu.on_speed_switch(CgbSpeedMode::Double);
        }
        apu.channels.channel_2.pulse.envelope.clock.high = true;

        let mut context = CycleContext::for_cycle(TCycle::new(0));
        context.push_derived_edge(DerivedEdge::ApuFrameSequencerEdge);
        apu.tick_t_cycle_for_speed(&context, CgbSpeedMode::Double);
        let delay = (0..8).find(|&t_cycle| {
            if t_cycle > 0 {
                tick_apu_for_speed(&mut apu, t_cycle, CgbSpeedMode::Double);
            }
            volume(&apu) == 4
        });
        assert_eq!(delay, Some(expected_delay), "{revision:?}, {switches}");
    }
}
