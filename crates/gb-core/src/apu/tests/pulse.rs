use super::*;
use crate::speed::CgbSpeedMode;

#[test]
fn channel_1_trigger_reloads_period_envelope_and_sweep_without_resetting_duty_step() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF10, 0x11);
    apu.write_register(0xFF11, 0xBF);
    apu.write_register(0xFF12, 0xA2);
    apu.write_register(0xFF13, 0xAB);
    apu.channels.channel_1.pulse.duty_step = 5;

    apu.write_register(0xFF14, 0xC4);

    assert!(apu.channels.channel_1.pulse.runtime.active);
    assert_eq!(apu.channels.channel_1.pulse.duty_step, 5);
    assert_eq!(apu.channels.channel_1.pulse.length_counter, 1);
    assert_eq!(apu.channels.channel_1.pulse.envelope.current_volume, 0x0A);
    assert_eq!(apu.channels.channel_1.pulse.envelope.counter, 0x02);
    assert_eq!(
        apu.channels.channel_1.pulse.period_timer,
        pulse_timer_reload(0x04AB)
    );
    assert_eq!(apu.channels.channel_1.sweep.shadow_period, 0);
    assert_eq!(apu.channels.channel_1.sweep.timer, 0x01);
    assert!(apu.channels.channel_1.sweep.enabled);
}

#[test]
fn pulse_trigger_reloads_state_but_does_not_activate_while_the_dac_is_off() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);

    apu.write_register(0xFF10, 0x11);
    apu.write_register(0xFF11, 0x80);
    apu.write_register(0xFF12, 0x00);
    apu.write_register(0xFF13, 0xAB);
    apu.channels.channel_1.pulse.period_timer = 0x0123;
    apu.channels.channel_1.pulse.envelope.counter = 5;
    apu.channels.channel_1.pulse.envelope.current_volume = 7;
    apu.channels.channel_1.sweep.shadow_period = 0x0456;
    apu.channels.channel_1.sweep.timer = 3;
    apu.channels.channel_1.sweep.enabled = true;

    apu.write_register(0xFF14, 0x80);

    assert!(!apu.channels.channel_1.pulse.runtime.active);
    assert_eq!(
        apu.channels.channel_1.pulse.period_timer,
        pulse_timer_reload(0x00AB)
    );
    assert_eq!(apu.channels.channel_1.pulse.envelope.counter, 0);
    assert_eq!(apu.channels.channel_1.pulse.envelope.current_volume, 0);
    assert_eq!(apu.channels.channel_1.sweep.shadow_period, 0);
    assert_eq!(apu.channels.channel_1.sweep.timer, 1);
    assert!(apu.channels.channel_1.sweep.enabled);

    apu.write_register(0xFF16, 0x80);
    apu.write_register(0xFF17, 0x00);
    apu.write_register(0xFF18, 0xCD);
    apu.channels.channel_2.pulse.period_timer = 0x0235;
    apu.channels.channel_2.pulse.envelope.counter = 6;
    apu.channels.channel_2.pulse.envelope.current_volume = 9;

    apu.write_register(0xFF19, 0x80);

    assert!(!apu.channels.channel_2.pulse.runtime.active);
    assert_eq!(
        apu.channels.channel_2.pulse.period_timer,
        pulse_timer_reload(0x00CD)
    );
    assert_eq!(apu.channels.channel_2.pulse.envelope.counter, 0);
    assert_eq!(apu.channels.channel_2.pulse.envelope.current_volume, 0);
}

#[test]
fn channel_1_first_trigger_after_power_on_suppresses_the_initial_high_duty_output() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF11, 0x40);
    apu.write_register(0xFF12, 0xF0);
    apu.write_register(0xFF13, 0xFF);

    apu.write_register(0xFF14, 0x87);

    assert!(apu.channels.channel_1.pulse.runtime.active);
    assert_eq!(apu.channels.channel_1.pulse.duty_step, 0);
    assert!(pulse_waveform_high(
        apu.channels.channel_1.pulse.duty,
        apu.channels.channel_1.pulse.duty_step,
    ));
    assert!(apu.channels.channel_1.pulse.suppress_initial_trigger_output);
    assert_eq!(apu.channels.channel_1.pulse.current_digital_output(), 0);

    for _ in 0..12 {
        apu.channels.channel_1.tick_fast_timer();
    }

    assert_eq!(apu.channels.channel_1.pulse.duty_step, 1);
    assert!(!apu.channels.channel_1.pulse.suppress_initial_trigger_output);
}

#[test]
fn live_pulse_duty_write_waits_for_the_next_duty_step_boundary() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF16, 0xC0);
    apu.write_register(0xFF17, 0x80);
    apu.write_register(0xFF18, 0xFF);
    apu.write_register(0xFF19, 0x87);

    for _ in 0..12 {
        apu.channels.channel_2.tick_fast_timer();
    }
    assert_eq!(apu.channels.channel_2.pulse.duty_step, 1);
    assert_eq!(apu.channels.channel_2.pulse.duty, 3);
    assert_eq!(apu.channels.channel_2.pulse.current_digital_output(), 0x08);

    apu.write_register(0xFF16, 0x01);

    assert_eq!(apu.channels.channel_2.pulse.length_counter, 63);
    assert_eq!(apu.channels.channel_2.pulse.duty, 3);
    assert_eq!(apu.channels.channel_2.pulse.pending_duty, Some(0));
    assert_eq!(apu.channels.channel_2.pulse.current_digital_output(), 0x08);

    for _ in 0..4 {
        apu.channels.channel_2.tick_fast_timer();
    }

    assert_eq!(apu.channels.channel_2.pulse.duty_step, 2);
    assert_eq!(apu.channels.channel_2.pulse.duty, 0);
    assert_eq!(apu.channels.channel_2.pulse.pending_duty, None);
    assert_eq!(apu.channels.channel_2.pulse.current_digital_output(), 0);
}

#[test]
fn inactive_pulse_duty_write_updates_the_waveform_immediately() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);

    apu.write_register(0xFF16, 0x01);
    assert_eq!(apu.channels.channel_2.pulse.duty, 0);
    assert_eq!(apu.channels.channel_2.pulse.pending_duty, None);
    assert_eq!(apu.channels.channel_2.pulse.length_counter, 63);

    apu.write_register(0xFF16, 0xC0);

    assert_eq!(apu.channels.channel_2.pulse.duty, 3);
    assert_eq!(apu.channels.channel_2.pulse.pending_duty, None);
    assert_eq!(apu.channels.channel_2.pulse.length_counter, 64);
}

#[test]
fn save_state_preserves_live_pulse_pending_duty_write() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF16, 0xC0);
    apu.write_register(0xFF17, 0x80);
    apu.write_register(0xFF18, 0xFF);
    apu.write_register(0xFF19, 0x87);

    for _ in 0..12 {
        apu.channels.channel_2.tick_fast_timer();
    }
    apu.write_register(0xFF16, 0x01);
    assert_eq!(apu.channels.channel_2.pulse.pending_duty, Some(0));

    let mut uninterrupted = apu.clone();
    let saved = apu.capture_save_state();
    let mut restored = Apu::new(ConsoleModel::GameBoy);
    restored.restore_save_state(&saved);

    for _ in 0..4 {
        uninterrupted.channels.channel_2.tick_fast_timer();
        restored.channels.channel_2.tick_fast_timer();
    }

    assert_eq!(
        restored.capture_save_state(),
        uninterrupted.capture_save_state()
    );
    assert_eq!(restored.channels.channel_2.pulse.duty, 0);
    assert_eq!(restored.channels.channel_2.pulse.pending_duty, None);
}

#[test]
fn cgb_normal_speed_inactive_pulse_trigger_uses_fixed_startup_delay_before_first_duty_step() {
    let mut apu = Apu::new(ConsoleModel::GameBoyColor);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF16, 0x80);
    apu.write_register(0xFF17, 0x80);
    apu.write_register(0xFF18, 0xFF);

    apu.write_register(0xFF19, 0x87);

    assert!(apu.channels.channel_2.pulse.runtime.active);
    assert_eq!(apu.channels.channel_2.pulse.trigger_delay_t_cycles, 8);
    assert!(apu.channels.channel_2.pulse.suppress_initial_trigger_output);

    for _ in 0..8 {
        apu.channels.channel_2.tick_fast_timer();
    }
    assert_eq!(apu.channels.channel_2.pulse.trigger_delay_t_cycles, 0);
    assert_eq!(apu.channels.channel_2.pulse.duty_step, 0);
    assert!(apu.channels.channel_2.pulse.suppress_initial_trigger_output);

    for _ in 0..4 {
        apu.channels.channel_2.tick_fast_timer();
    }
    assert_eq!(apu.channels.channel_2.pulse.duty_step, 1);
    assert!(!apu.channels.channel_2.pulse.suppress_initial_trigger_output);
}

#[test]
fn cgb_double_speed_inactive_pulse_trigger_uses_cpu_visible_startup_delay() {
    let mut apu = Apu::new(ConsoleModel::GameBoyColor);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF16, 0x80);
    apu.write_register(0xFF17, 0x80);
    apu.write_register(0xFF18, 0xFF);

    for t_cycle in 0..4 {
        tick_apu_for_speed(&mut apu, t_cycle, CgbSpeedMode::Double);
    }
    assert_eq!(apu.t_cycle_phase, 2);

    apu.write_register_for_speed(0xFF19, 0x87, CgbSpeedMode::Double);

    assert_eq!(apu.channels.channel_2.pulse.trigger_delay_t_cycles, 20);
}

#[test]
fn cgb_normal_speed_active_pulse_retrigger_uses_short_restart_delay_before_next_duty_step() {
    let mut apu = Apu::new(ConsoleModel::GameBoyColor);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF16, 0x80);
    apu.write_register(0xFF17, 0x80);
    apu.write_register(0xFF18, 0xFF);
    apu.write_register(0xFF19, 0x87);

    apu.channels.channel_2.pulse.suppress_initial_trigger_output = false;
    apu.channels.channel_2.pulse.duty_step = 4;
    apu.channels.channel_2.pulse.period_timer = pulse_timer_reload(0x07FF);

    apu.write_register(0xFF19, 0x87);

    assert!(apu.channels.channel_2.pulse.runtime.active);
    assert_eq!(apu.channels.channel_2.pulse.trigger_delay_t_cycles, 4);
    assert!(!apu.channels.channel_2.pulse.suppress_initial_trigger_output);
    assert_eq!(apu.channels.channel_2.pulse.duty_step, 4);
    assert_eq!(apu.channels.channel_2.pulse.current_digital_output(), 0);

    for _ in 0..4 {
        apu.channels.channel_2.tick_fast_timer();
    }

    assert_eq!(apu.channels.channel_2.pulse.trigger_delay_t_cycles, 0);
    assert_eq!(apu.channels.channel_2.pulse.period_timer, 4);
    assert_eq!(apu.channels.channel_2.pulse.duty_step, 4);
    assert_eq!(apu.channels.channel_2.pulse.current_digital_output(), 0);

    for _ in 0..4 {
        apu.channels.channel_2.tick_fast_timer();
    }

    assert_eq!(apu.channels.channel_2.pulse.duty_step, 5);
    assert_eq!(apu.channels.channel_2.pulse.current_digital_output(), 0x08);
}

#[test]
fn cgb_double_speed_active_pulse_retrigger_scales_the_restart_delay_in_cpu_visible_cycles() {
    let mut apu = Apu::new(ConsoleModel::GameBoyColor);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF16, 0x80);
    apu.write_register(0xFF17, 0x80);
    apu.write_register(0xFF18, 0xFF);
    apu.write_register(0xFF19, 0x87);
    // The start delay and one whole period pass, so the channel is really running.
    for _ in 0..12 {
        apu.channels.channel_2.tick_fast_timer();
    }

    apu.write_register_for_speed(0xFF19, 0x87, CgbSpeedMode::Double);

    assert_eq!(apu.channels.channel_2.pulse.trigger_delay_t_cycles, 8);
    assert!(!apu.channels.channel_2.pulse.suppress_initial_trigger_output);
}

#[test]
fn cgb_pulse_dac_disable_freezes_the_generation_timer_until_the_next_real_trigger() {
    let mut apu = Apu::new(ConsoleModel::GameBoyColor);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF16, 0x80);
    apu.write_register(0xFF17, 0x80);
    apu.write_register(0xFF18, 0xFC);
    apu.write_register(0xFF19, 0x87);
    apu.channels.channel_2.pulse.suppress_initial_trigger_output = false;
    apu.channels.channel_2.pulse.duty_step = 4;
    apu.channels.channel_2.pulse.period_timer = 1;

    apu.write_register(0xFF17, 0x00);

    assert!(!apu.channels.channel_2.pulse.runtime.active);
    assert!(!apu.channels.channel_2.pulse.runtime.dac_enabled);
    assert!(apu.channels.channel_2.pulse.timer_stopped_by_dac_disable);

    for _ in 0..8 {
        apu.channels.channel_2.tick_fast_timer();
    }

    assert_eq!(apu.channels.channel_2.pulse.duty_step, 4);
    assert_eq!(apu.channels.channel_2.pulse.period_timer, 1);

    apu.write_register(0xFF17, 0x80);

    assert!(!apu.channels.channel_2.pulse.runtime.active);
    assert!(apu.channels.channel_2.pulse.runtime.dac_enabled);
    assert!(apu.channels.channel_2.pulse.timer_stopped_by_dac_disable);

    for _ in 0..8 {
        apu.channels.channel_2.tick_fast_timer();
    }

    assert_eq!(apu.channels.channel_2.pulse.duty_step, 4);
    assert_eq!(apu.channels.channel_2.pulse.period_timer, 1);

    apu.write_register(0xFF19, 0x87);

    assert!(apu.channels.channel_2.pulse.runtime.active);
    assert!(!apu.channels.channel_2.pulse.timer_stopped_by_dac_disable);
    assert_eq!(apu.channels.channel_2.pulse.duty_step, 4);
    assert_eq!(
        apu.channels.channel_2.pulse.period_timer,
        pulse_timer_reload(0x07FC)
    );
    assert_eq!(apu.channels.channel_2.pulse.trigger_delay_t_cycles, 8);
}

#[test]
fn save_state_preserves_the_pulse_timer_stopped_by_dac_disable_latch() {
    let mut apu = Apu::new(ConsoleModel::GameBoyColor);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF16, 0x80);
    apu.write_register(0xFF17, 0x80);
    apu.write_register(0xFF18, 0xFC);
    apu.write_register(0xFF19, 0x87);
    apu.channels.channel_2.pulse.suppress_initial_trigger_output = false;
    apu.channels.channel_2.pulse.duty_step = 4;
    apu.channels.channel_2.pulse.period_timer = 1;
    apu.write_register(0xFF17, 0x00);

    let mut uninterrupted = apu.clone();
    let saved = apu.capture_save_state();
    let mut restored = Apu::new(ConsoleModel::GameBoyColor);
    restored.restore_save_state(&saved);

    for _ in 0..8 {
        uninterrupted.channels.channel_2.tick_fast_timer();
        restored.channels.channel_2.tick_fast_timer();
    }

    assert_eq!(
        restored.capture_save_state(),
        uninterrupted.capture_save_state()
    );
    assert!(
        restored
            .channels
            .channel_2
            .pulse
            .timer_stopped_by_dac_disable
    );
    assert_eq!(restored.channels.channel_2.pulse.duty_step, 4);
    assert_eq!(restored.channels.channel_2.pulse.period_timer, 1);
}

#[test]
fn cgb_double_speed_pulse_generation_timers_tick_on_the_normal_speed_domain() {
    let mut apu = Apu::new(ConsoleModel::GameBoyColor);
    apu.write_register(0xFF26, 0x80);
    apu.channels
        .channel_2
        .pulse
        .first_trigger_after_power_on_pending = false;
    apu.channels.channel_2.pulse.timer_stopped_by_dac_disable = false;
    apu.channels.channel_2.pulse.period_timer = 1;

    let odd_context = CycleContext::for_cycle(TCycle::new(1));
    apu.tick_t_cycle_for_speed(&odd_context, CgbSpeedMode::Double);

    assert_eq!(apu.channels.channel_2.pulse.period_timer, 1);
    assert_eq!(apu.channels.channel_2.pulse.duty_step, 0);

    let even_context = CycleContext::for_cycle(TCycle::new(2));
    apu.tick_t_cycle_for_speed(&even_context, CgbSpeedMode::Double);

    assert_eq!(
        apu.channels.channel_2.pulse.period_timer,
        pulse_timer_reload(0)
    );
    assert_eq!(apu.channels.channel_2.pulse.duty_step, 1);
}

#[test]
fn pulse_period_low_write_during_just_sampled_window_reloads_timer() {
    let mut apu = Apu::new(ConsoleModel::GameBoyColor);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF16, 0x80);
    apu.write_register(0xFF17, 0xF0);
    apu.write_register(0xFF18, 0xFF);
    apu.write_register(0xFF19, 0x87);
    apu.channels.channel_2.pulse.trigger_delay_t_cycles = 0;
    apu.channels.channel_2.pulse.suppress_initial_trigger_output = false;
    apu.channels.channel_2.pulse.period_timer = 1;

    apu.channels.channel_2.tick_fast_timer();
    assert!(apu.channels.channel_2.pulse.just_sampled);
    assert_eq!(
        apu.channels.channel_2.pulse.period_timer,
        pulse_timer_reload(0x07FF)
    );

    apu.write_register(0xFF18, 0xFC);

    assert_eq!(
        apu.channels.channel_2.pulse.period_timer,
        pulse_timer_reload(0x07FC)
    );
}

#[test]
fn dmg_pulse_period_low_write_during_just_sampled_window_does_not_reload_timer() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF16, 0x80);
    apu.write_register(0xFF17, 0xF0);
    apu.write_register(0xFF18, 0xFF);
    apu.write_register(0xFF19, 0x87);
    apu.channels.channel_2.pulse.trigger_delay_t_cycles = 0;
    apu.channels.channel_2.pulse.suppress_initial_trigger_output = false;
    apu.channels.channel_2.pulse.period_timer = 1;

    apu.channels.channel_2.tick_fast_timer();
    assert!(apu.channels.channel_2.pulse.just_sampled);
    assert_eq!(
        apu.channels.channel_2.pulse.period_timer,
        pulse_timer_reload(0x07FF)
    );

    apu.write_register(0xFF18, 0xFC);

    assert_eq!(
        apu.channels.channel_2.pulse.period_timer,
        pulse_timer_reload(0x07FF)
    );
}

#[test]
fn pulse_period_high_write_during_late_just_sampled_window_reloads_timer() {
    let mut apu = Apu::new(ConsoleModel::GameBoyColor);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF16, 0x80);
    apu.write_register(0xFF17, 0xF0);
    apu.write_register(0xFF18, 0xFF);
    apu.write_register(0xFF19, 0x87);
    apu.channels.channel_2.pulse.trigger_delay_t_cycles = 0;
    apu.channels.channel_2.pulse.suppress_initial_trigger_output = false;
    apu.channels.channel_2.pulse.period_timer = 1;

    apu.channels.channel_2.tick_fast_timer();
    for _ in 0..2 {
        apu.channels.channel_2.tick_fast_timer();
    }
    assert!(apu.channels.channel_2.pulse.just_sampled);

    apu.write_register(0xFF19, 0x06);

    assert_eq!(
        apu.channels.channel_2.pulse.period_timer,
        pulse_timer_reload(0x06FF)
    );
}

#[test]
fn channel_2_retrigger_after_the_first_post_power_on_trigger_does_not_resuppress_output() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF16, 0x40);
    apu.write_register(0xFF17, 0xF0);
    apu.write_register(0xFF18, 0xFF);

    apu.write_register(0xFF19, 0x87);
    assert!(apu.channels.channel_2.pulse.suppress_initial_trigger_output);

    for _ in 0..12 {
        apu.channels.channel_2.tick_fast_timer();
    }

    assert!(!apu.channels.channel_2.pulse.suppress_initial_trigger_output);

    apu.channels.channel_2.pulse.duty_step = 0;
    apu.write_register(0xFF19, 0x87);

    assert_eq!(apu.channels.channel_2.pulse.trigger_delay_t_cycles, 4);
    assert!(!apu.channels.channel_2.pulse.suppress_initial_trigger_output);
    assert_eq!(apu.channels.channel_2.pulse.current_digital_output(), 0x0F);
}

#[test]
fn triggering_a_pulse_channel_from_inactive_state_resuppresses_output_until_the_next_duty_step() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF16, 0x40);
    apu.write_register(0xFF17, 0xF0);
    apu.write_register(0xFF18, 0xFF);

    apu.write_register(0xFF19, 0x87);
    for _ in 0..12 {
        apu.channels.channel_2.tick_fast_timer();
    }

    assert!(!apu.channels.channel_2.pulse.suppress_initial_trigger_output);

    apu.channels.channel_2.pulse.runtime.active = false;
    apu.channels.channel_2.pulse.duty_step = 0;
    apu.channels.channel_2.pulse.suppress_initial_trigger_output = false;

    apu.write_register(0xFF19, 0x87);

    assert!(apu.channels.channel_2.pulse.runtime.active);
    assert!(apu.channels.channel_2.pulse.suppress_initial_trigger_output);
    assert_eq!(apu.channels.channel_2.pulse.current_digital_output(), 0);

    for _ in 0..12 {
        apu.channels.channel_2.tick_fast_timer();
    }

    assert!(!apu.channels.channel_2.pulse.suppress_initial_trigger_output);
    assert_eq!(apu.channels.channel_2.pulse.duty_step, 1);
}

#[test]
fn pulse_fast_timer_stays_frozen_until_the_first_trigger_after_power_on() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF16, 0x80);
    apu.write_register(0xFF17, 0xF0);
    apu.write_register(0xFF18, 0xFF);

    apu.channels.channel_2.pulse.duty_step = 3;
    apu.channels.channel_2.pulse.period_timer = 1;

    apu.channels.channel_2.tick_fast_timer();

    assert_eq!(apu.channels.channel_2.pulse.duty_step, 3);
    assert_eq!(apu.channels.channel_2.pulse.period_timer, 1);
    assert!(
        apu.channels
            .channel_2
            .pulse
            .first_trigger_after_power_on_pending
    );
}

#[test]
fn nr52_power_cycle_rearms_the_first_trigger_after_power_on_pulse_suppression() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF11, 0x40);
    apu.write_register(0xFF12, 0xF0);
    apu.write_register(0xFF13, 0xFF);
    apu.write_register(0xFF14, 0x87);

    assert!(apu.channels.channel_1.pulse.suppress_initial_trigger_output);

    for _ in 0..12 {
        apu.channels.channel_1.tick_fast_timer();
    }

    assert!(!apu.channels.channel_1.pulse.suppress_initial_trigger_output);

    apu.write_register(0xFF26, 0x00);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF11, 0x40);
    apu.write_register(0xFF12, 0xF0);
    apu.write_register(0xFF13, 0xFF);
    apu.write_register(0xFF14, 0x87);

    assert!(apu.channels.channel_1.pulse.suppress_initial_trigger_output);
    assert_eq!(apu.channels.channel_1.pulse.current_digital_output(), 0);
}

#[test]
fn retriggering_a_pulse_channel_preserves_the_underlying_timer_phase() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF16, 0x80);
    apu.write_register(0xFF17, 0xF0);
    apu.write_register(0xFF18, 0xFE);
    apu.write_register(0xFF19, 0x87);
    apu.channels.channel_2.pulse.period_timer = 0x0001;

    apu.write_register(0xFF19, 0x87);

    assert_eq!(
        apu.channels.channel_2.pulse.period_timer,
        pulse_timer_reload_preserving_trigger_phase(0x07FE, 0x0001)
    );
}

#[test]
fn pulse_retrigger_phase_preservation_matches_all_four_t_cycle_subphases() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF16, 0x80);
    apu.write_register(0xFF17, 0xF0);
    apu.write_register(0xFF18, 0xFE);
    apu.write_register(0xFF19, 0x87);

    for (current_period_timer, expected_period_timer) in [(4, 8), (3, 7), (2, 6), (1, 5)] {
        apu.channels.channel_2.pulse.period_timer = current_period_timer;
        apu.write_register(0xFF19, 0x87);
        assert_eq!(
            apu.channels.channel_2.pulse.period_timer, expected_period_timer,
            "current_period_timer={current_period_timer}"
        );
    }
}

#[test]
fn enabling_pulse_length_on_a_non_length_step_clocks_it_immediately() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.frame_sequencer.apply_startup_phase(1);
    apu.write_register(0xFF11, 0xBF);
    apu.write_register(0xFF12, 0xF0);
    apu.write_register(0xFF14, 0x80);

    assert!(apu.channels.channel_1.pulse.runtime.active);
    assert!(!apu.channels.channel_1.pulse.length_enabled);
    assert_eq!(apu.channels.channel_1.pulse.length_counter, 1);

    apu.write_register(0xFF14, LENGTH_ENABLE_BIT);

    assert!(apu.channels.channel_1.pulse.length_enabled);
    assert_eq!(apu.channels.channel_1.pulse.length_counter, 0);
    assert!(!apu.channels.channel_1.pulse.runtime.active);
}

#[test]
fn enabling_pulse_length_on_a_length_step_does_not_clock_it() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.frame_sequencer.apply_startup_phase(0);
    apu.write_register(0xFF11, 0xBF);
    apu.write_register(0xFF12, 0xF0);
    apu.write_register(0xFF14, 0x80);

    assert!(apu.channels.channel_1.pulse.runtime.active);
    assert!(!apu.channels.channel_1.pulse.length_enabled);
    assert_eq!(apu.channels.channel_1.pulse.length_counter, 1);

    apu.write_register(0xFF14, LENGTH_ENABLE_BIT);

    assert!(apu.channels.channel_1.pulse.length_enabled);
    assert_eq!(apu.channels.channel_1.pulse.length_counter, 1);
    assert!(apu.channels.channel_1.pulse.runtime.active);
}

#[test]
fn pulse_trigger_rom_second_half_enable_keeps_length_unchanged_before_retrigger() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.frame_sequencer.apply_startup_phase(6);
    prime_pulse_trigger_test(&mut apu, &CHANNEL_2, 2);

    apu.write_register(0xFF19, LENGTH_ENABLE_BIT);
    assert_eq!(apu.channels.channel_2.pulse.length_counter, 2);
    assert!(apu.channels.channel_2.pulse.runtime.active);

    apu.write_register(0xFF19, CHANNEL_TRIGGER_BIT | LENGTH_ENABLE_BIT);

    assert_eq!(apu.channels.channel_2.pulse.length_counter, 2);
    assert!(apu.channels.channel_2.pulse.runtime.active);
}

#[test]
fn pulse_trigger_rom_first_half_enable_clocks_once_and_survives_the_intervening_non_length_edge() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.frame_sequencer.apply_startup_phase(7);
    prime_pulse_trigger_test(&mut apu, &CHANNEL_2, 2);

    apu.write_register(0xFF19, LENGTH_ENABLE_BIT);
    assert_eq!(apu.channels.channel_2.pulse.length_counter, 1);
    assert!(apu.channels.channel_2.pulse.runtime.active);

    tick_apu_with_edges(&mut apu, 0, &[DerivedEdge::ApuFrameSequencerEdge]);
    assert_eq!(apu.snapshot().div_apu, 0x00);
    assert_eq!(apu.channels.channel_2.pulse.length_counter, 1);
    assert!(apu.channels.channel_2.pulse.runtime.active);

    apu.write_register(0xFF19, CHANNEL_TRIGGER_BIT | LENGTH_ENABLE_BIT);

    assert_eq!(apu.channels.channel_2.pulse.length_counter, 1);
    assert!(apu.channels.channel_2.pulse.runtime.active);
}

#[test]
fn triggering_a_zero_length_pulse_with_length_enabled_reloads_and_clocks_it() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.frame_sequencer.apply_startup_phase(7);
    prime_pulse_trigger_test(&mut apu, &CHANNEL_2, 1);

    apu.write_register(0xFF19, LENGTH_ENABLE_BIT);
    assert_eq!(apu.channels.channel_2.pulse.length_counter, 0);
    assert!(!apu.channels.channel_2.pulse.runtime.active);

    apu.write_register(0xFF19, CHANNEL_TRIGGER_BIT | LENGTH_ENABLE_BIT);

    assert_eq!(apu.channels.channel_2.pulse.length_counter, 63);
    assert!(apu.channels.channel_2.pulse.runtime.active);
}

#[test]
fn triggering_a_length_one_pulse_with_enable_on_the_same_first_half_write_matches_the_unfrozen_case()
 {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.frame_sequencer.apply_startup_phase(7);
    prime_pulse_trigger_test(&mut apu, &CHANNEL_2, 1);

    apu.write_register(0xFF19, CHANNEL_TRIGGER_BIT | LENGTH_ENABLE_BIT);

    assert_eq!(apu.channels.channel_2.pulse.length_counter, 63);
    assert!(apu.channels.channel_2.pulse.runtime.active);
}

#[test]
fn triggering_a_nonzero_length_pulse_does_not_change_its_length_counter() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.frame_sequencer.apply_startup_phase(6);
    prime_pulse_trigger_test(&mut apu, &CHANNEL_2, 2);
    apu.write_register(0xFF19, LENGTH_ENABLE_BIT);

    apu.write_register(0xFF19, CHANNEL_TRIGGER_BIT | LENGTH_ENABLE_BIT);

    assert_eq!(apu.channels.channel_2.pulse.length_counter, 2);
    assert!(apu.channels.channel_2.pulse.runtime.active);
}

#[test]
fn writes_other_than_disabling_to_enabled_do_not_extra_clock_pulse_length() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.frame_sequencer.apply_startup_phase(7);
    prime_pulse_trigger_test(&mut apu, &CHANNEL_2, 2);

    apu.write_register(0xFF19, LENGTH_ENABLE_BIT);
    assert_eq!(apu.channels.channel_2.pulse.length_counter, 1);

    apu.write_register(0xFF19, LENGTH_ENABLE_BIT);
    assert_eq!(apu.channels.channel_2.pulse.length_counter, 1);

    apu.write_register(0xFF19, 0x00);
    assert_eq!(apu.channels.channel_2.pulse.length_counter, 1);

    apu.write_register(0xFF19, 0x00);
    assert_eq!(apu.channels.channel_2.pulse.length_counter, 1);
}

#[test]
fn writing_length_after_enabling_it_matches_the_trigger_rom_sequence() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.frame_sequencer.apply_startup_phase(7);
    apu.write_register(0xFF17, 0x08);
    apu.write_register(0xFF16, pulse_length_load(PULSE_LENGTH_COUNTER_RELOAD));
    apu.write_register(0xFF19, CHANNEL_TRIGGER_BIT);

    apu.write_register(0xFF19, LENGTH_ENABLE_BIT);
    apu.write_register(0xFF16, pulse_length_load(2));
    apu.write_register(0xFF19, LENGTH_ENABLE_BIT);
    apu.write_register(0xFF19, 0x00);
    apu.write_register(0xFF19, 0x00);

    assert_eq!(apu.channels.channel_2.pulse.length_counter, 2);
    assert!(!apu.channels.channel_2.pulse.length_enabled);
    assert!(apu.channels.channel_2.pulse.runtime.active);
}

#[test]
fn extra_length_clocking_to_zero_disables_the_pulse_channel() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.frame_sequencer.apply_startup_phase(7);
    prime_pulse_trigger_test(&mut apu, &CHANNEL_2, 1);

    apu.write_register(0xFF19, LENGTH_ENABLE_BIT);

    assert_eq!(apu.channels.channel_2.pulse.length_counter, 0);
    assert!(!apu.channels.channel_2.pulse.runtime.active);
}

#[test]
fn enabling_length_again_after_it_reached_zero_does_not_clock_or_unfreeze_it() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.frame_sequencer.apply_startup_phase(7);
    prime_pulse_trigger_test(&mut apu, &CHANNEL_2, 1);

    apu.write_register(0xFF19, LENGTH_ENABLE_BIT);
    assert_eq!(apu.channels.channel_2.pulse.length_counter, 0);

    apu.write_register(0xFF19, 0x00);
    apu.write_register(0xFF19, LENGTH_ENABLE_BIT);
    assert_eq!(apu.channels.channel_2.pulse.length_counter, 0);

    apu.write_register(0xFF19, 0x00);
    apu.write_register(0xFF19, LENGTH_ENABLE_BIT);
    assert_eq!(apu.channels.channel_2.pulse.length_counter, 0);
}

#[test]
fn triggering_a_zero_length_pulse_with_length_disabled_unfreezes_it_to_the_full_reload() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.frame_sequencer.apply_startup_phase(7);
    prime_pulse_trigger_test(&mut apu, &CHANNEL_2, 1);

    apu.write_register(0xFF19, LENGTH_ENABLE_BIT);
    apu.write_register(0xFF19, 0x00);
    assert_eq!(apu.channels.channel_2.pulse.length_counter, 0);
    assert!(!apu.channels.channel_2.pulse.length_enabled);

    apu.write_register(0xFF19, CHANNEL_TRIGGER_BIT);

    assert_eq!(apu.channels.channel_2.pulse.length_counter, 64);
    assert!(apu.channels.channel_2.pulse.runtime.active);
}

#[test]
fn disabled_dac_still_allows_trigger_to_reload_and_clock_pulse_length() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.frame_sequencer.apply_startup_phase(7);
    prime_pulse_trigger_test(&mut apu, &CHANNEL_2, 1);

    apu.write_register(0xFF17, 0x00);
    assert!(!apu.channels.channel_2.pulse.runtime.dac_enabled);
    assert!(!apu.channels.channel_2.pulse.runtime.active);

    apu.write_register(0xFF19, CHANNEL_TRIGGER_BIT | LENGTH_ENABLE_BIT);

    assert_eq!(apu.channels.channel_2.pulse.length_counter, 63);
    assert!(!apu.channels.channel_2.pulse.runtime.active);

    apu.write_register(0xFF17, 0x08);
    apu.write_register(0xFF19, CHANNEL_TRIGGER_BIT);

    assert_eq!(apu.channels.channel_2.pulse.length_counter, 63);
    assert!(apu.channels.channel_2.pulse.runtime.active);
}

#[test]
fn channel_1_first_half_enable_clocks_length_once_before_retrigger() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.frame_sequencer.apply_startup_phase(7);
    prime_pulse_trigger_test(&mut apu, &CHANNEL_1, 2);

    apu.write_register(0xFF14, LENGTH_ENABLE_BIT);
    assert_eq!(apu.channels.channel_1.pulse.length_counter, 1);
    assert!(apu.channels.channel_1.pulse.runtime.active);

    tick_apu_with_edges(&mut apu, 0, &[DerivedEdge::ApuFrameSequencerEdge]);
    apu.write_register(0xFF14, CHANNEL_TRIGGER_BIT | LENGTH_ENABLE_BIT);

    assert_eq!(apu.channels.channel_1.pulse.length_counter, 1);
    assert!(apu.channels.channel_1.pulse.runtime.active);
}

#[test]
fn channel_1_trigger_with_zero_length_enabled_reloads_and_clocks_it() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.frame_sequencer.apply_startup_phase(7);
    prime_pulse_trigger_test(&mut apu, &CHANNEL_1, 1);

    apu.write_register(0xFF14, LENGTH_ENABLE_BIT);
    assert_eq!(apu.channels.channel_1.pulse.length_counter, 0);
    assert!(!apu.channels.channel_1.pulse.runtime.active);

    apu.write_register(0xFF14, CHANNEL_TRIGGER_BIT | LENGTH_ENABLE_BIT);

    assert_eq!(apu.channels.channel_1.pulse.length_counter, 63);
    assert!(apu.channels.channel_1.pulse.runtime.active);
}

#[test]
fn channel_1_trigger_unfreezes_zero_length_and_clocks_it_after_disabling_length() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.frame_sequencer.apply_startup_phase(7);
    prime_pulse_trigger_test(&mut apu, &CHANNEL_1, 1);

    apu.write_register(0xFF14, LENGTH_ENABLE_BIT);
    assert_eq!(apu.channels.channel_1.pulse.length_counter, 0);
    assert!(!apu.channels.channel_1.pulse.runtime.active);

    apu.write_register(0xFF14, 0x00);
    assert_eq!(apu.channels.channel_1.pulse.length_counter, 0);
    assert!(!apu.channels.channel_1.pulse.length_enabled);

    apu.write_register(0xFF14, CHANNEL_TRIGGER_BIT | LENGTH_ENABLE_BIT);

    assert_eq!(apu.channels.channel_1.pulse.length_counter, 63);
    assert!(apu.channels.channel_1.pulse.runtime.active);
}

#[test]
fn channel_1_retrigger_after_unfreezing_zero_length_does_not_extra_clock_again() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.frame_sequencer.apply_startup_phase(7);
    prime_pulse_trigger_test(&mut apu, &CHANNEL_1, 1);

    apu.write_register(0xFF14, LENGTH_ENABLE_BIT);
    assert_eq!(apu.channels.channel_1.pulse.length_counter, 0);
    assert!(!apu.channels.channel_1.pulse.runtime.active);

    apu.write_register(0xFF14, 0x00);
    apu.write_register(0xFF14, CHANNEL_TRIGGER_BIT | LENGTH_ENABLE_BIT);
    assert_eq!(apu.channels.channel_1.pulse.length_counter, 63);
    assert!(apu.channels.channel_1.pulse.runtime.active);

    apu.write_register(0xFF14, CHANNEL_TRIGGER_BIT | LENGTH_ENABLE_BIT);

    assert_eq!(apu.channels.channel_1.pulse.length_counter, 63);
    assert!(apu.channels.channel_1.pulse.runtime.active);
}

#[test]
fn trigger_unfreezes_zero_length_then_a_later_enable_allows_normal_length_clocks() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.frame_sequencer.apply_startup_phase(7);
    prime_pulse_trigger_test(&mut apu, &CHANNEL_2, 1);

    apu.write_register(0xFF19, LENGTH_ENABLE_BIT);
    assert_eq!(apu.channels.channel_2.pulse.length_counter, 0);
    assert!(!apu.channels.channel_2.pulse.runtime.active);

    apu.write_register(0xFF19, 0x00);
    apu.write_register(0xFF19, CHANNEL_TRIGGER_BIT);
    assert_eq!(apu.channels.channel_2.pulse.length_counter, 64);
    assert!(apu.channels.channel_2.pulse.runtime.active);

    tick_apu_with_edges(&mut apu, 0, &[DerivedEdge::ApuFrameSequencerEdge]);
    assert_eq!(apu.snapshot().div_apu, 0x00);
    assert_eq!(apu.channels.channel_2.pulse.length_counter, 64);

    apu.write_register(0xFF19, LENGTH_ENABLE_BIT);
    assert_eq!(apu.channels.channel_2.pulse.length_counter, 64);

    tick_apu_with_edges(&mut apu, 1, &[DerivedEdge::ApuFrameSequencerEdge]);
    tick_apu_with_edges(&mut apu, 2, &[DerivedEdge::ApuFrameSequencerEdge]);
    assert_eq!(apu.channels.channel_2.pulse.length_counter, 63);
    assert!(apu.channels.channel_2.pulse.runtime.active);

    tick_apu_with_edges(&mut apu, 3, &[DerivedEdge::ApuFrameSequencerEdge]);
    tick_apu_with_edges(&mut apu, 4, &[DerivedEdge::ApuFrameSequencerEdge]);
    assert_eq!(apu.channels.channel_2.pulse.length_counter, 62);
    assert!(apu.channels.channel_2.pulse.runtime.active);
}

#[test]
fn channel_1_retrigger_after_two_zero_length_freezes_only_extra_clocks_on_real_unfreeze_points() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.frame_sequencer.apply_startup_phase(7);
    prime_pulse_trigger_test(&mut apu, &CHANNEL_1, 1);

    apu.write_register(0xFF14, 0x00);
    apu.write_register(0xFF14, LENGTH_ENABLE_BIT);
    assert_eq!(apu.channels.channel_1.pulse.length_counter, 0);
    assert!(!apu.channels.channel_1.pulse.runtime.active);

    apu.write_register(0xFF14, 0x00);
    apu.write_register(0xFF14, LENGTH_ENABLE_BIT);
    assert_eq!(apu.channels.channel_1.pulse.length_counter, 0);
    assert!(!apu.channels.channel_1.pulse.runtime.active);

    apu.write_register(0xFF14, CHANNEL_TRIGGER_BIT);
    assert_eq!(apu.channels.channel_1.pulse.length_counter, 64);
    assert!(apu.channels.channel_1.pulse.runtime.active);
    assert!(!apu.channels.channel_1.pulse.length_enabled);

    apu.write_register(0xFF14, LENGTH_ENABLE_BIT);
    assert_eq!(apu.channels.channel_1.pulse.length_counter, 63);
    assert!(apu.channels.channel_1.pulse.runtime.active);

    apu.write_register(0xFF14, 0x00);
    assert_eq!(apu.channels.channel_1.pulse.length_counter, 63);
    assert!(apu.channels.channel_1.pulse.runtime.active);
    assert!(!apu.channels.channel_1.pulse.length_enabled);

    apu.write_register(0xFF14, LENGTH_ENABLE_BIT);
    assert_eq!(apu.channels.channel_1.pulse.length_counter, 62);
    assert!(apu.channels.channel_1.pulse.runtime.active);

    apu.write_register(0xFF14, CHANNEL_TRIGGER_BIT | LENGTH_ENABLE_BIT);
    assert_eq!(apu.channels.channel_1.pulse.length_counter, 62);
    assert!(apu.channels.channel_1.pulse.runtime.active);
}

#[test]
fn triggering_a_zero_length_pulse_on_a_non_length_step_reloads_it_to_63() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.frame_sequencer.apply_startup_phase(1);
    apu.write_register(0xFF16, 0x80);
    apu.write_register(0xFF17, 0xF0);
    apu.channels.channel_2.pulse.length_counter = 0;

    apu.write_register(0xFF19, CHANNEL_TRIGGER_BIT | LENGTH_ENABLE_BIT);

    assert!(apu.channels.channel_2.pulse.runtime.active);
    assert!(apu.channels.channel_2.pulse.length_enabled);
    assert_eq!(apu.channels.channel_2.pulse.length_counter, 63);
}

#[test]
fn pulse_period_writes_take_effect_only_after_the_current_sample_finishes() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF16, 0x80);
    apu.write_register(0xFF17, 0xF0);
    apu.write_register(0xFF18, 0xFF);
    apu.write_register(0xFF19, 0x87);

    for _ in 0..8 {
        apu.channels.channel_2.tick_fast_timer();
    }

    assert_eq!(apu.channels.channel_2.pulse.period_timer, 4);

    apu.channels.channel_2.tick_fast_timer();
    apu.channels.channel_2.tick_fast_timer();
    assert_eq!(apu.channels.channel_2.pulse.period_timer, 2);

    apu.write_register(0xFF18, 0xFE);
    apu.write_register(0xFF19, 0x07);
    assert_eq!(apu.channels.channel_2.period_value(), 0x07FE);
    assert_eq!(apu.channels.channel_2.pulse.period_timer, 2);

    apu.channels.channel_2.tick_fast_timer();
    assert_eq!(apu.channels.channel_2.pulse.period_timer, 1);
    apu.channels.channel_2.tick_fast_timer();

    assert_eq!(apu.channels.channel_2.pulse.period_timer, 8);
    assert_eq!(apu.channels.channel_2.pulse.duty_step, 1);
    assert_eq!(apu.channels.channel_2.pulse.current_digital_output(), 0);
}

#[test]
fn frame_sequencer_length_and_envelope_clocks_drive_pulse_channel_state() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF11, 0xBF);
    apu.write_register(0xFF12, 0x11);
    apu.write_register(0xFF14, 0xC0);
    apu.write_register(0xFF16, 0x3F);
    apu.write_register(0xFF17, 0x21);
    apu.write_register(0xFF19, 0xC0);

    apu.frame_sequencer.apply_startup_phase(7);
    apu.channels.channel_1.pulse.envelope.counter = 0;
    apu.channels.channel_2.pulse.envelope.counter = 0;
    tick_apu_with_edges(&mut apu, 0, &[DerivedEdge::ApuEnvelopeReloadEdge]);
    tick_apu_with_edges(&mut apu, 0, &[DerivedEdge::ApuFrameSequencerEdge]);

    assert_eq!(apu.channels.channel_1.pulse.envelope.current_volume, 0);
    assert_eq!(apu.channels.channel_2.pulse.envelope.current_volume, 1);
    assert!(apu.channels.channel_1.pulse.runtime.active);
    assert!(apu.channels.channel_2.pulse.runtime.active);

    apu.frame_sequencer.apply_startup_phase(0);
    tick_apu_with_edges(&mut apu, 1, &[DerivedEdge::ApuFrameSequencerEdge]);

    assert!(!apu.channels.channel_1.pulse.runtime.active);
    assert!(!apu.channels.channel_2.pulse.runtime.active);
}

#[test]
fn channel_1_sweep_clock_writes_back_shadow_period_and_runs_the_second_overflow_check() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF10, 0x11);
    apu.write_register(0xFF11, 0x80);
    apu.write_register(0xFF12, 0xF0);
    apu.write_register(0xFF13, 0x00);
    apu.write_register(0xFF14, 0x85);

    assert_eq!(apu.channels.channel_1.period_value(), 0x0500);
    assert!(apu.channels.channel_1.pulse.runtime.active);
    let trigger_settle_t_cycles = 4 * DMG_SWEEP_RECALC_TICK_T_CYCLES;
    for _ in 0..trigger_settle_t_cycles {
        apu.channels.channel_1.tick_fast_timer();
    }

    apu.channels.channel_1.clock_dmg_sweep();

    assert_eq!(apu.channels.channel_1.period_value(), 0x0780);
    assert_eq!(apu.channels.channel_1.sweep.shadow_period, 0x0780);
    // After the writeback, the next deferred recalculation (with shift=1)
    // takes another `(reload + step)` M-cycles to fire -- it sees
    // `0x780 + 0x3C0 + complement_bit=1` and disables the channel. Drive
    // enough t-cycles to cover the worst-case alignment of the M-cycle
    // pipeline, then verify the channel is disabled.
    for _ in 0..(8 * DMG_SWEEP_RECALC_TICK_T_CYCLES) {
        apu.channels.channel_1.tick_fast_timer();
    }
    assert!(!apu.channels.channel_1.pulse.runtime.active);
}

#[test]
fn channel_1_sweep_clock_can_update_the_shadow_period_while_inactive() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF10, 0x11);
    apu.write_register(0xFF11, 0x80);
    apu.write_register(0xFF12, 0xF0);
    apu.write_register(0xFF13, 0x00);
    apu.write_register(0xFF14, 0x85);

    assert_eq!(apu.channels.channel_1.period_value(), 0x0500);
    assert!(apu.channels.channel_1.sweep.enabled);

    // Allow the post-trigger recalc to load shadow=0x500 from NR14:NR13.
    for _ in 0..(4 * DMG_SWEEP_RECALC_TICK_T_CYCLES) {
        apu.channels.channel_1.tick_fast_timer();
    }
    apu.channels.channel_1.pulse.runtime.active = false;
    apu.channels.channel_1.clock_dmg_sweep();

    assert_eq!(apu.channels.channel_1.period_value(), 0x0780);
    assert_eq!(apu.channels.channel_1.sweep.shadow_period, 0x0780);
    assert!(!apu.channels.channel_1.pulse.runtime.active);
}

#[test]
fn channel_1_shift_zero_sweep_does_not_calculate_on_trigger_but_can_overflow_on_sweep_clock() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF10, 0x10);
    apu.write_register(0xFF11, 0x80);
    apu.write_register(0xFF12, 0xF0);
    apu.write_register(0xFF13, 0x00);
    apu.write_register(0xFF14, 0x86);

    assert_eq!(apu.channels.channel_1.period_value(), 0x0600);
    assert!(apu.channels.channel_1.pulse.runtime.active);

    // Wait long enough for the post-trigger restart hold to
    // expire; otherwise reload_done after the next sweep_boundary keeps the
    // recalc countdown unscheduled and the channel never disables.
    for _ in 0..(8 * DMG_SWEEP_RECALC_TICK_T_CYCLES) {
        apu.channels.channel_1.tick_fast_timer();
    }
    apu.channels.channel_1.clock_dmg_sweep();

    // Period stays unchanged (shift=0 path skips writeback). The deferred
    // recalc loads shadow=0x600 from NR14:NR13 and checks
    // `0x600 + 0x600 + complement_bit` -> 2*period >= 2048 -> disable.
    assert_eq!(apu.channels.channel_1.period_value(), 0x0600);
    for _ in 0..(8 * DMG_SWEEP_RECALC_TICK_T_CYCLES) {
        apu.channels.channel_1.tick_fast_timer();
    }
    assert!(!apu.channels.channel_1.pulse.runtime.active);
}

#[test]
fn channel_1_zero_sweep_pace_reloads_to_eight_and_rearms_on_a_non_zero_write() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF10, 0x11);
    apu.write_register(0xFF11, 0x80);
    apu.write_register(0xFF12, 0xF0);
    apu.write_register(0xFF13, 0x00);
    apu.write_register(0xFF14, 0x82);

    assert_eq!(apu.channels.channel_1.period_value(), 0x0200);
    // Wait for the post-trigger recalc to load shadow=0x200 from NR14:NR13.
    for _ in 0..(4 * DMG_SWEEP_RECALC_TICK_T_CYCLES) {
        apu.channels.channel_1.tick_fast_timer();
    }
    apu.channels.channel_1.clock_dmg_sweep();
    assert_eq!(apu.channels.channel_1.period_value(), 0x0300);

    apu.write_register(0xFF10, 0x01);
    for _ in 0..8 {
        apu.channels.channel_1.clock_dmg_sweep();
        assert_eq!(apu.channels.channel_1.period_value(), 0x0300);
        assert!(apu.channels.channel_1.pulse.runtime.active);
    }

    assert_eq!(apu.channels.channel_1.sweep.shadow_period, 0x0300);
    assert_eq!(apu.channels.channel_1.sweep.timer, 1);

    apu.write_register(0xFF10, 0x11);
    // Allow the post-NR10 recalc to settle before the next sweep so shadow
    // reflects the new pace=1 / step=1 state.
    for _ in 0..(4 * DMG_SWEEP_RECALC_TICK_T_CYCLES) {
        apu.channels.channel_1.tick_fast_timer();
    }
    apu.channels.channel_1.clock_dmg_sweep();

    assert_eq!(apu.channels.channel_1.period_value(), 0x0480);
    assert_eq!(apu.channels.channel_1.sweep.shadow_period, 0x0480);
    assert!(apu.channels.channel_1.pulse.runtime.active);
}

#[test]
fn clearing_negate_after_a_negate_calculation_disables_channel_1() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF10, 0x09);
    apu.write_register(0xFF11, 0x80);
    apu.write_register(0xFF12, 0xF0);
    apu.write_register(0xFF13, 0x00);
    apu.write_register(0xFF14, 0x84);

    assert!(apu.channels.channel_1.pulse.runtime.active);

    for _ in 0..(4 * DMG_SWEEP_RECALC_TICK_T_CYCLES) {
        apu.channels.channel_1.tick_fast_timer();
    }
    assert!(apu.channels.channel_1.sweep.negate_calculated_since_trigger);

    apu.write_register(0xFF10, 0x10);

    assert!(!apu.channels.channel_1.pulse.runtime.active);
}

#[test]
fn clearing_negate_after_an_in_range_negate_calculation_still_disables_channel_1() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF10, 0x19);
    apu.write_register(0xFF11, 0x80);
    apu.write_register(0xFF12, 0xF0);
    apu.write_register(0xFF13, 0x00);
    apu.write_register(0xFF14, 0x84);

    assert!(apu.channels.channel_1.pulse.runtime.active);

    // Drive the post-trigger recalc to completion (target=3 + step=1 = 4
    // M-cycles) so the negate calculation is actually observed before the
    // direction-toggle disable applies.
    for _ in 0..(4 * DMG_SWEEP_RECALC_TICK_T_CYCLES) {
        apu.channels.channel_1.tick_fast_timer();
    }
    assert!(apu.channels.channel_1.sweep.negate_calculated_since_trigger);
    assert_eq!(apu.channels.channel_1.period_value(), 0x0400);

    apu.write_register(0xFF10, 0x11);

    assert!(!apu.channels.channel_1.pulse.runtime.active);
    assert_eq!(apu.channels.channel_1.period_value(), 0x0400);
}

#[test]
fn clearing_negate_without_a_negate_calculation_keeps_channel_1_active() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF10, 0x08);
    apu.write_register(0xFF11, 0x80);
    apu.write_register(0xFF12, 0xF0);
    apu.write_register(0xFF13, 0x00);
    apu.write_register(0xFF14, 0x84);

    assert!(apu.channels.channel_1.pulse.runtime.active);
    assert!(!apu.channels.channel_1.sweep.negate_calculated_since_trigger);

    apu.write_register(0xFF10, 0x10);

    assert!(apu.channels.channel_1.pulse.runtime.active);
}

#[test]
fn channel_1_negate_sweep_uses_eleven_bit_twos_complement_subtraction() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF10, 0x1C);
    apu.write_register(0xFF11, 0x80);
    apu.write_register(0xFF12, 0xF0);
    apu.write_register(0xFF13, 0xB0);
    apu.write_register(0xFF14, 0x85);

    // Settle the post-trigger recalc (target=3 + step=4 = 7 M-cycles) so
    // shadow=0x05B0 mirrors NR14:NR13.
    for _ in 0..(8 * DMG_SWEEP_RECALC_TICK_T_CYCLES) {
        apu.channels.channel_1.tick_fast_timer();
    }
    apu.channels.channel_1.clock_dmg_sweep();

    assert_eq!(apu.channels.channel_1.period_value(), 0x0555);
    assert_eq!(apu.channels.channel_1.sweep.shadow_period, 0x0555);
    assert!(apu.channels.channel_1.pulse.runtime.active);
}

#[test]
fn envelope_reaching_zero_does_not_disable_the_pulse_channel() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF16, 0x80);
    apu.write_register(0xFF17, 0x11);
    apu.write_register(0xFF19, 0x80);

    run_envelope_step(&mut apu);

    assert_eq!(apu.channels.channel_2.pulse.envelope.current_volume, 0);
    assert!(apu.channels.channel_2.pulse.runtime.active);
}

#[test]
fn pulse_envelope_stops_automatic_updates_after_saturating_at_fifteen() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF16, 0x80);
    apu.write_register(0xFF17, 0xFA);
    apu.write_register(0xFF19, 0x80);

    apu.channels.channel_2.pulse.envelope.counter = 1;

    assert!(!apu.channels.channel_2.pulse.envelope.clock.locked);
    assert_eq!(apu.channels.channel_2.pulse.envelope.current_volume, 0x0F);

    run_envelope_step(&mut apu);

    assert_eq!(apu.channels.channel_2.pulse.envelope.current_volume, 0x0F);
    assert_eq!(apu.channels.channel_2.pulse.envelope.counter, 2);
    assert!(apu.channels.channel_2.pulse.runtime.active);
    assert!(apu.channels.channel_2.pulse.envelope.clock.locked);

    run_envelope_step(&mut apu);

    assert_eq!(apu.channels.channel_2.pulse.envelope.current_volume, 0x0F);
    assert_eq!(apu.channels.channel_2.pulse.envelope.counter, 1);
    assert!(apu.channels.channel_2.pulse.runtime.active);

    apu.write_register(0xFF19, 0x80);

    assert!(!apu.channels.channel_2.pulse.envelope.clock.locked);
    assert_eq!(apu.channels.channel_2.pulse.envelope.current_volume, 0x0F);
    assert_eq!(apu.channels.channel_2.pulse.envelope.counter, 2);
}

#[test]
fn pulse_fast_timer_advances_duty_step_while_the_channel_is_inactive_with_dac_enabled() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF16, 0x80);
    apu.write_register(0xFF17, 0xF0);
    apu.write_register(0xFF18, 0xFF);
    apu.write_register(0xFF19, 0x87);

    for _ in 0..8 {
        apu.channels.channel_2.tick_fast_timer();
    }

    apu.channels.channel_2.pulse.runtime.active = false;
    apu.channels.channel_2.pulse.duty_step = 6;
    apu.channels.channel_2.pulse.period_timer = 1;

    apu.channels.channel_2.tick_fast_timer();

    assert_eq!(apu.channels.channel_2.pulse.duty_step, 7);
    assert_eq!(apu.channels.channel_2.pulse.period_timer, 4);
    assert!(!apu.channels.channel_2.pulse.runtime.active);
    assert_eq!(apu.channels.channel_2.pulse.current_digital_output(), 0);
}

#[test]
fn pulse_envelope_clock_advances_while_the_channel_is_inactive() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF16, 0x80);
    apu.write_register(0xFF17, 0x11);
    apu.write_register(0xFF19, 0x80);

    apu.channels.channel_2.pulse.runtime.active = false;
    apu.channels.channel_2.pulse.envelope.counter = 1;
    apu.channels.channel_2.pulse.envelope.current_volume = 1;

    run_envelope_step(&mut apu);

    assert_eq!(apu.channels.channel_2.pulse.envelope.counter, 1);
    assert_eq!(apu.channels.channel_2.pulse.envelope.current_volume, 0);
    assert!(!apu.channels.channel_2.pulse.runtime.active);
    assert_eq!(apu.channels.channel_2.pulse.current_digital_output(), 0);
}

#[test]
fn live_nrx2_write_with_increase_and_zero_pace_increments_active_pulse_channels() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF11, 0x80);
    apu.write_register(0xFF12, 0x08);
    apu.write_register(0xFF14, 0x80);
    apu.write_register(0xFF16, 0x80);
    apu.write_register(0xFF17, 0x08);
    apu.write_register(0xFF19, 0x80);

    assert!(apu.channels.channel_1.pulse.runtime.active);
    assert!(apu.channels.channel_2.pulse.runtime.active);
    assert_eq!(apu.channels.channel_1.pulse.envelope.current_volume, 0);
    assert_eq!(apu.channels.channel_2.pulse.envelope.current_volume, 0);

    apu.write_register(0xFF12, 0x08);
    apu.write_register(0xFF17, 0x08);

    assert_eq!(apu.channels.channel_1.pulse.envelope.current_volume, 1);
    assert_eq!(apu.channels.channel_2.pulse.envelope.current_volume, 1);

    apu.channels.channel_1.pulse.envelope.current_volume = 0x0F;
    apu.write_register(0xFF12, 0x08);
    assert_eq!(apu.channels.channel_1.pulse.envelope.current_volume, 0);

    apu.channels.channel_2.pulse.envelope.current_volume = 7;
    apu.write_register(0xFF17, 0x09);
    assert_eq!(apu.channels.channel_2.pulse.envelope.current_volume, 7);
}

fn cgb_channel_1_volume_after_live_nrx2_write(old_value: u8, new_value: u8) -> u8 {
    let mut apu = Apu::new(ConsoleModel::GameBoyColor);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF11, 0x80);
    apu.write_register(0xFF12, old_value);
    apu.write_register(0xFF14, 0x80);
    apu.write_register(0xFF12, new_value);
    apu.channels.channel_1.pulse.envelope.current_volume
}

fn cgb_channel_2_volume_after_live_nrx2_write(old_value: u8, new_value: u8) -> u8 {
    let mut apu = Apu::new(ConsoleModel::GameBoyColor);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF16, 0x80);
    apu.write_register(0xFF17, old_value);
    apu.write_register(0xFF19, 0x80);
    apu.write_register(0xFF17, new_value);
    apu.channels.channel_2.pulse.envelope.current_volume
}

#[test]
fn cgb_live_nrx2_writes_use_the_shared_zombie_volume_matrix_for_pulse_channels() {
    let cases = [
        (0x50, 0xF1, 0x04),
        (0x51, 0xF8, 0x09),
        (0x58, 0xF0, 0x0B),
        (0x58, 0xF1, 0x0A),
        (0x58, 0xF8, 0x06),
        (0x59, 0xF8, 0x05),
    ];

    for (old_value, new_value, expected_volume) in cases {
        assert_eq!(
            cgb_channel_1_volume_after_live_nrx2_write(old_value, new_value),
            expected_volume,
            "CH1 old={old_value:#04X} new={new_value:#04X}",
        );
        assert_eq!(
            cgb_channel_2_volume_after_live_nrx2_write(old_value, new_value),
            expected_volume,
            "CH2 old={old_value:#04X} new={new_value:#04X}",
        );
    }
}

fn cgb_channel_1_volume_after_live_nrx2_write_next_edge_and_envelope_steps(
    old_value: u8,
    new_value: u8,
    envelope_steps: usize,
) -> u8 {
    let mut apu = Apu::new(ConsoleModel::GameBoyColor);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF11, 0x80);
    apu.write_register(0xFF12, old_value);
    apu.write_register(0xFF14, 0x80);
    apu.write_register(0xFF12, new_value);
    apu.frame_sequencer.apply_startup_phase(1);
    tick_apu_with_edges(&mut apu, 0, &[DerivedEdge::ApuEnvelopeReloadEdge]);
    tick_apu_with_edges(&mut apu, 0, &[DerivedEdge::ApuFrameSequencerEdge]);
    for _ in 0..envelope_steps {
        run_envelope_step(&mut apu);
    }
    apu.channels.channel_1.pulse.envelope.current_volume
}

fn cgb_channel_2_volume_after_live_nrx2_write_next_edge_and_envelope_steps(
    old_value: u8,
    new_value: u8,
    envelope_steps: usize,
) -> u8 {
    let mut apu = Apu::new(ConsoleModel::GameBoyColor);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF16, 0x80);
    apu.write_register(0xFF17, old_value);
    apu.write_register(0xFF19, 0x80);
    apu.write_register(0xFF17, new_value);
    apu.frame_sequencer.apply_startup_phase(1);
    tick_apu_with_edges(&mut apu, 0, &[DerivedEdge::ApuEnvelopeReloadEdge]);
    tick_apu_with_edges(&mut apu, 0, &[DerivedEdge::ApuFrameSequencerEdge]);
    for _ in 0..envelope_steps {
        run_envelope_step(&mut apu);
    }
    apu.channels.channel_2.pulse.envelope.current_volume
}

#[test]
fn cgb_live_nrx2_writes_update_the_shared_envelope_clock_state_for_pulse_channels() {
    let cases = [
        (0x08, 0x09, 0, 0x02),
        (0x08, 0x09, 1, 0x03),
        (0x08, 0x0A, 0, 0x02),
        (0x08, 0x0A, 1, 0x02),
        (0x08, 0x0A, 2, 0x03),
        (0x09, 0x08, 2, 0x00),
        (0x08, 0x47, 2, 0x0E),
        (0x08, 0x32, 2, 0x0D),
    ];

    for (old_value, new_value, envelope_steps, expected_volume) in cases {
        assert_eq!(
            cgb_channel_1_volume_after_live_nrx2_write_next_edge_and_envelope_steps(
                old_value,
                new_value,
                envelope_steps
            ),
            expected_volume,
            "CH1 old={old_value:#04X} new={new_value:#04X}",
        );
        assert_eq!(
            cgb_channel_2_volume_after_live_nrx2_write_next_edge_and_envelope_steps(
                old_value,
                new_value,
                envelope_steps
            ),
            expected_volume,
            "CH2 old={old_value:#04X} new={new_value:#04X}",
        );
    }
}

#[test]
fn dmg_live_nrx2_write_needs_a_retrigger_only_for_the_pulse_initial_volume() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);

    apu.write_register(0xFF11, 0x80);
    apu.write_register(0xFF12, 0x52);
    apu.write_register(0xFF14, 0x80);
    apu.channels.channel_1.pulse.envelope.counter = 1;

    apu.write_register(0xFF16, 0x80);
    apu.write_register(0xFF17, 0x52);
    apu.write_register(0xFF19, 0x80);
    apu.channels.channel_2.pulse.envelope.counter = 1;

    assert_eq!(apu.channels.channel_1.pulse.envelope.current_volume, 5);
    assert_eq!(apu.channels.channel_2.pulse.envelope.current_volume, 5);

    apu.write_register(0xFF12, 0x79);
    apu.write_register(0xFF17, 0x79);

    assert_eq!(apu.channels.channel_1.pulse.envelope.current_volume, 5);
    assert_eq!(apu.channels.channel_2.pulse.envelope.current_volume, 5);

    run_envelope_step(&mut apu);

    assert_eq!(apu.channels.channel_1.pulse.envelope.current_volume, 6);
    assert_eq!(apu.channels.channel_1.pulse.envelope.counter, 1);
    assert_eq!(apu.channels.channel_2.pulse.envelope.current_volume, 6);
    assert_eq!(apu.channels.channel_2.pulse.envelope.counter, 1);

    apu.write_register(0xFF14, 0x80);
    apu.write_register(0xFF19, 0x80);

    assert_eq!(apu.channels.channel_1.pulse.envelope.current_volume, 7);
    assert_eq!(apu.channels.channel_1.pulse.envelope.counter, 1);
    assert_eq!(apu.channels.channel_2.pulse.envelope.current_volume, 7);
    assert_eq!(apu.channels.channel_2.pulse.envelope.counter, 1);
}

fn prime_dmg_ch1_sweep_active(nr10: u8, nr13: u8, nr14: u8) -> Apu {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF10, nr10);
    apu.write_register(0xFF11, 0x80);
    apu.write_register(0xFF12, 0xF0);
    apu.write_register(0xFF13, nr13);
    apu.write_register(0xFF14, nr14);
    apu
}

#[test]
fn dmg_ch1_sweep_recalc_countdown_advances_on_m_cycle_edges() {
    // Trigger CH1 with NR10=0x11 (pace=1, increase, shift=1), period=0x500.
    // The canonical DMG model resets shadow_period to 0 at trigger; the first
    // sweep boundary then computes its candidate using the post-writeback
    // shadow loaded inside recalc_done from the live NR14:NR13.
    let mut apu = prime_dmg_ch1_sweep_active(0x11, 0x00, 0x85);
    assert_eq!(apu.channels.channel_1.period_value(), 0x0500);
    assert_eq!(apu.channels.channel_1.sweep.shadow_period, 0);

    // Drive enough t-cycles for the post-trigger recalc countdown to load
    // shadow=0x500 from NR14:NR13. The exact tick count depends on the
    // sub-M-cycle phase at trigger, so we just wait generously.
    for _ in 0..32 {
        apu.channels.channel_1.tick_fast_timer();
    }
    assert_eq!(apu.channels.channel_1.sweep.shadow_period, 0x0500);

    apu.channels.channel_1.clock_dmg_sweep();
    assert_eq!(apu.channels.channel_1.sweep.shadow_period, 0x0780);
    // Post-writeback the canonical pipeline arms the 2 M-cycle reload window
    // before loading the next recalculation countdown.
    assert_eq!(
        apu.channels.channel_1.sweep.recalculation.reload_countdown,
        2
    );
    assert!(apu.channels.channel_1.pulse.runtime.active);

    // Reload + step M-cycles after the writeback the recalc fires with
    // complement_bit=1 -> 0x780 + 0x3C0 + 1 = 0xB41 -> overflow -> disable.
    for _ in 0..32 {
        apu.channels.channel_1.tick_fast_timer();
    }
    assert!(!apu.channels.channel_1.pulse.runtime.active);
}

#[test]
fn dmg_ch1_sweep_glitch1_write_nr10_increase_overflow_disables_channel() {
    // After a write_nr10 with direction=increase, the synchronous overflow
    // check uses complement_bit=1 on DMG (unless still in the first
    // post-trigger recalculation, indicated by `from_trigger`). The pipeline
    // primes `recalculation.increment` at trigger time to period>>step.
    let mut apu = prime_dmg_ch1_sweep_active(0x11, 0x00, 0x85);
    // The post-trigger recalculation has from_trigger=true so the glitch
    // does NOT apply on the first NR10 write right after the trigger.
    apu.write_register(0xFF10, 0x12); // pace=1, increase, shift=2
    assert!(apu.channels.channel_1.pulse.runtime.active);
}

#[test]
fn dmg_ch1_sweep_glitch2_write_nr10_in_trigger_window_reloads_countdown() {
    // Within the trigger_counter < target window, a NR10 write reloads the
    // recalculation countdown using the new step. Step 0 aborts the pipeline.
    let mut apu = prime_dmg_ch1_sweep_active(0x13, 0xFF, 0x85);
    let initial_target = apu
        .channels
        .channel_1
        .sweep
        .recalculation
        .target_trigger_counter;
    assert!(initial_target > 0);
    assert_eq!(
        apu.channels.channel_1.sweep.recalculation.trigger_counter,
        0
    );

    // Glitch 2: writing a new step reloads the countdown to the new step. The
    // post-trigger countdown is loaded immediately (no reload window in this
    // path).
    apu.write_register(0xFF10, 0x15); // pace=1, increase, shift=5
    assert_eq!(apu.channels.channel_1.sweep.recalculation.countdown, 5);

    // Glitch 2 abort: writing step=0 within the trigger window aborts the
    // recalculation entirely.
    let mut apu = prime_dmg_ch1_sweep_active(0x13, 0xFF, 0x85);
    apu.write_register(0xFF10, 0x10); // pace=1, increase, shift=0
    assert_eq!(apu.channels.channel_1.sweep.recalculation.countdown, 0);
    assert_eq!(
        apu.channels
            .channel_1
            .sweep
            .recalculation
            .target_trigger_counter,
        0
    );
    assert_eq!(
        apu.channels.channel_1.sweep.recalculation.trigger_counter,
        0
    );
}

#[test]
fn dmg_ch1_sweep_glitch3_prev_step_zero_to_positive_ticks_countdown() {
    // After the trigger window closes, writing NR10 with prev_step=0 and
    // new_step>0 ticks the recalculation countdown by one M-cycle. Set up the
    // post-trigger state so trigger_counter has caught up to target.
    let mut apu = prime_dmg_ch1_sweep_active(0x10, 0xFF, 0x85);
    assert_eq!(apu.channels.channel_1.sweep.recalculation.countdown, 0);

    // Trigger the sweep boundary: this loads countdown via the post-writeback
    // schedule. Pace=1 step=0 recalculates at once, so override the countdown here.
    apu.channels.channel_1.sweep.recalculation.countdown = 8;
    apu.channels
        .channel_1
        .sweep
        .recalculation
        .target_trigger_counter = 0;
    apu.channels.channel_1.sweep.recalculation.trigger_counter = 0;
    apu.channels.channel_1.sweep.recalculation.from_trigger = false;

    apu.write_register(0xFF10, 0x12); // prev_step=0, new_step=2
    // Glitch 3 ticks countdown by one M-cycle.
    assert_eq!(apu.channels.channel_1.sweep.recalculation.countdown, 7);
}

#[test]
fn dmg_ch1_sweep_glitch1_disables_channel_after_from_trigger_clears() {
    let mut apu = prime_dmg_ch1_sweep_active(0x11, 0xFF, 0x87);
    assert!(apu.channels.channel_1.pulse.runtime.active);
    apu.channels.channel_1.sweep.shadow_period = 0x07FF;
    apu.channels.channel_1.sweep.recalculation.from_trigger = false;
    apu.channels.channel_1.sweep.recalculation.increment = 0x07FF;

    apu.write_register(0xFF10, 0x10);
    assert!(!apu.channels.channel_1.pulse.runtime.active);
}

#[test]
fn dmg_ch1_sweep_glitch3_countdown_reaching_zero_fires_recalculation_done() {
    let mut apu = prime_dmg_ch1_sweep_active(0x10, 0x00, 0x80);
    assert!(apu.channels.channel_1.pulse.runtime.active);
    apu.channels.channel_1.sweep.shadow_period = 0x0000;
    apu.channels.channel_1.sweep.recalculation.from_trigger = false;
    apu.channels
        .channel_1
        .sweep
        .recalculation
        .target_trigger_counter = 0;
    apu.channels.channel_1.sweep.recalculation.trigger_counter = 0;
    apu.channels.channel_1.sweep.recalculation.countdown = 1;
    apu.channels.channel_1.sweep.recalculation.increment = 0;
    apu.channels.channel_1.sweep.period_increment = 0;

    apu.write_register(0xFF10, 0x12);
    assert_eq!(apu.channels.channel_1.sweep.recalculation.countdown, 0);
    assert!(apu.channels.channel_1.pulse.runtime.active);
}

#[test]
fn dmg_ch1_sweep_nr13_write_in_reload_window_is_dropped() {
    let mut apu = prime_dmg_ch1_sweep_active(0x11, 0xAA, 0x85);
    let period_before = apu.channels.channel_1.period_value();
    apu.channels.channel_1.sweep.recalculation.reload_countdown = 2;
    apu.channels
        .channel_1
        .sweep
        .recalculation
        .reload_period_reloaded = true;

    apu.write_register(0xFF13, 0x55);
    assert_eq!(apu.channels.channel_1.period_value(), period_before);
}

#[test]
fn dmg_ch1_sweep_nr14_write_in_reload_window_drops_period_high_bits() {
    let mut apu = prime_dmg_ch1_sweep_active(0x11, 0x00, 0x85);
    let period_before = apu.channels.channel_1.period_value();
    apu.channels.channel_1.sweep.recalculation.reload_countdown = 2;
    apu.channels
        .channel_1
        .sweep
        .recalculation
        .reload_period_reloaded = true;

    apu.write_register(0xFF14, 0x02);
    assert_eq!(apu.channels.channel_1.period_value(), period_before);
}

#[test]
fn dmg_ch1_sweep_nr14_non_trigger_in_reload_window_re_derives_increment() {
    let mut apu = prime_dmg_ch1_sweep_active(0x12, 0x10, 0x85);
    apu.channels.channel_1.sweep.recalculation.reload_countdown = 1;
    apu.channels
        .channel_1
        .sweep
        .recalculation
        .reload_period_reloaded = true;
    apu.channels.channel_1.sweep.recalculation.increment = 0xFFFF; // sentinel

    // Write NR14 = 0x05 (no trigger, period_high=5). live_period >> 2 = 0x144.
    apu.write_register(0xFF14, 0x05);
    assert_eq!(apu.channels.channel_1.sweep.recalculation.increment, 0x144);
}

#[test]
fn dmg_ch1_sweep_glitch4_pace_countdown_at_boundary_reticks_sweep() {
    // Glitch 4: writing NR10 while phase==SWEEP_PHASE_BOUNDARY ticks the period
    // sweep as if a DIV-APU edge had fired. We force the sweep into the
    // boundary phase and observe the writeback after the NR10 write.
    let mut apu = prime_dmg_ch1_sweep_active(0x11, 0x00, 0x85);
    assert_eq!(apu.channels.channel_1.period_value(), 0x0500);
    // Let the calculation that the trigger starts finish.
    for _ in 0..32 {
        apu.channels.channel_1.tick_fast_timer();
    }
    // Force the phase to the boundary so glitch 4 fires on the next NR10 write.
    apu.channels.channel_1.sweep.set_phase(SWEEP_PHASE_BOUNDARY);

    apu.write_register(0xFF10, 0x21); // pace=2, increase, shift=1
    // Glitch 4 fired: writeback shadow=0x780.
    assert_eq!(apu.channels.channel_1.sweep.shadow_period, 0x0780);
}

#[test]
fn double_speed_pulse_start_delay_depends_on_the_generator_phase_and_revision() {
    for (revision, expected_delays) in [
        (HardwareRevision::CpuCgbC, [24, 20]),
        (HardwareRevision::CpuCgbD, [16, 20]),
        (HardwareRevision::CpuCgbE, [16, 20]),
    ] {
        for (t_cycles_since_power_on, expected_delay) in [8, 12].into_iter().zip(expected_delays) {
            let mut apu = Apu::new_with_revision(ConsoleModel::GameBoyColor, revision);
            apu.write_register_for_speed(0xFF26, 0x80, CgbSpeedMode::Double);
            apu.write_register_for_speed(0xFF17, 0x80, CgbSpeedMode::Double);
            for t_cycle in 0..t_cycles_since_power_on {
                tick_apu_for_speed(&mut apu, t_cycle, CgbSpeedMode::Double);
            }
            apu.write_register_for_speed(0xFF19, 0x87, CgbSpeedMode::Double);

            assert_eq!(
                apu.channels.channel_2.pulse.trigger_delay_t_cycles, expected_delay,
                "{revision:?}, trigger {t_cycles_since_power_on} T-cycles after power-on",
            );
        }
    }
}

#[test]
fn every_pulse_start_from_inactive_lands_on_the_generator_clock() {
    // APU clocks from a trigger that sees each clock phase to the first count of the period timer.
    const FROM_NEXT_CLOCK: [u16; 4] = [8, 11, 10, 9];
    const EARLY_DOUBLE_SPEED: [u16; 4] = [12, 11, 10, 9];

    for (revision, speed_mode, expected_clocks) in [
        (
            HardwareRevision::CpuCgbC,
            CgbSpeedMode::Normal,
            FROM_NEXT_CLOCK,
        ),
        (
            HardwareRevision::CpuCgbC,
            CgbSpeedMode::Double,
            EARLY_DOUBLE_SPEED,
        ),
        (
            HardwareRevision::CpuCgbD,
            CgbSpeedMode::Normal,
            FROM_NEXT_CLOCK,
        ),
        (
            HardwareRevision::CpuCgbD,
            CgbSpeedMode::Double,
            FROM_NEXT_CLOCK,
        ),
        (
            HardwareRevision::CpuCgbE,
            CgbSpeedMode::Double,
            FROM_NEXT_CLOCK,
        ),
    ] {
        let t_cycles_per_clock = match speed_mode {
            CgbSpeedMode::Normal => 1,
            CgbSpeedMode::Double => 2,
        };
        // The first trigger sees one phase and the later ones another.
        for (first_phase, later_phase) in (0..4).flat_map(|a| (0..4).map(move |b| (a, b))) {
            for stops_dac in [false, true] {
                let mut apu = Apu::new_with_revision(ConsoleModel::GameBoyColor, revision);
                apu.write_register_for_speed(0xFF26, 0x80, speed_mode);
                let mut t_cycle = 0;
                let mut run_to_phase = |apu: &mut Apu, phase| {
                    for _ in 0..40 {
                        tick_apu_for_speed(apu, t_cycle, speed_mode);
                        t_cycle += 1;
                    }
                    while apu.t_cycle_phase != phase || !t_cycle.is_multiple_of(t_cycles_per_clock)
                    {
                        tick_apu_for_speed(apu, t_cycle, speed_mode);
                        t_cycle += 1;
                    }
                };

                for phase in [first_phase, later_phase, later_phase] {
                    apu.write_register_for_speed(0xFF17, 0x80, speed_mode);
                    run_to_phase(&mut apu, phase);
                    apu.write_register_for_speed(0xFF19, 0x80, speed_mode);

                    let pulse = &mut apu.channels.channel_2.pulse;
                    assert_eq!(
                        (pulse.trigger_delay_t_cycles, pulse.period_timer),
                        (
                            expected_clocks[usize::from(phase)] * t_cycles_per_clock as u16,
                            pulse_timer_reload(0),
                        ),
                        "{revision:?}, {speed_mode:?}, phases {first_phase} and {later_phase}, DAC stop {stops_dac}",
                    );

                    run_to_phase(&mut apu, 1);
                    if stops_dac {
                        apu.write_register_for_speed(0xFF17, 0x00, speed_mode);
                    } else {
                        // As when the length counter expires: the period timer keeps counting.
                        apu.channels.channel_2.pulse.runtime.active = false;
                    }
                }
            }
        }
    }
}

#[test]
fn retrigger_lets_a_period_that_ends_inside_the_restart_delay_finish() {
    let duty_steps_after_retrigger = |revision, speed_mode, period_timer| {
        let mut apu = Apu::new_with_revision(ConsoleModel::GameBoyColor, revision);
        apu.write_register(0xFF26, 0x80);
        apu.write_register(0xFF17, 0x80);
        apu.write_register(0xFF18, 0x00);
        apu.write_register(0xFF19, 0x87);
        let pulse = &mut apu.channels.channel_2.pulse;
        pulse.trigger_delay_t_cycles = 0;
        pulse.period_timer = period_timer;
        apu.write_register_for_speed(0xFF19, 0x87, speed_mode);
        for t_cycle in 0..16 {
            tick_apu_for_speed(&mut apu, t_cycle, speed_mode);
        }
        apu.channels.channel_2.pulse.duty_step
    };

    for (revision, speed_mode, finishing_clocks) in [
        (HardwareRevision::CpuCgbC, CgbSpeedMode::Normal, 1..=3),
        (HardwareRevision::CpuCgbC, CgbSpeedMode::Double, 1..=4),
        (HardwareRevision::CpuCgbE, CgbSpeedMode::Normal, 0..=0),
        (HardwareRevision::CpuCgbE, CgbSpeedMode::Double, 2..=2),
    ] {
        for period_timer in 1..=6 {
            assert_eq!(
                duty_steps_after_retrigger(revision, speed_mode, period_timer),
                u8::from(finishing_clocks.contains(&period_timer)),
                "{revision:?}, {speed_mode:?}, {period_timer} clocks left",
            );
        }
    }
}

#[test]
fn later_cgb_double_speed_restart_delay_follows_the_generator_phase() {
    let restart_delay = |revision, period_timer: Option<u16>, trigger_delay_t_cycles| {
        let mut apu = Apu::new_with_revision(ConsoleModel::GameBoyColor, revision);
        apu.write_register(0xFF26, 0x80);
        apu.write_register(0xFF17, 0x80);
        apu.write_register(0xFF19, 0x87);
        apu.channels.channel_2.pulse.trigger_delay_t_cycles = trigger_delay_t_cycles;
        if let Some(period_timer) = period_timer {
            // Counts once and leaves the requested clocks.
            apu.channels.channel_2.pulse.period_timer = period_timer + 1;
            tick_apu_for_speed(&mut apu, 0, CgbSpeedMode::Normal);
        }
        apu.write_register_for_speed(0xFF19, 0x87, CgbSpeedMode::Double);
        apu.channels.channel_2.pulse.trigger_delay_t_cycles
    };

    for revision in [HardwareRevision::CpuCgbD, HardwareRevision::CpuCgbE] {
        assert_eq!(restart_delay(revision, Some(12), 0), 8);
        assert_eq!(restart_delay(revision, Some(10), 0), 16);
        // The period timer has not counted since the first trigger.
        assert_eq!(restart_delay(revision, None, 0), 16);
        assert_eq!(restart_delay(revision, None, 4), 20);
    }
    assert_eq!(
        restart_delay(HardwareRevision::CpuCgbC, Some(10), 0),
        8,
        "earlier revisions keep one delay"
    );
}

#[test]
fn later_cgb_retrigger_moves_the_duty_step_when_the_top_period_bits_are_clear() {
    let duty_step = |revision, period_timer, nr24| {
        let mut apu = Apu::new_with_revision(ConsoleModel::GameBoyColor, revision);
        apu.write_register(0xFF26, 0x80);
        apu.write_register(0xFF17, 0x80);
        apu.write_register(0xFF19, 0x83);
        apu.channels.channel_2.pulse.period_timer = period_timer;
        apu.write_register(0xFF19, nr24);
        apu.channels.channel_2.pulse.duty_step
    };

    for (revision, period_timer, nr24, expected) in [
        (HardwareRevision::CpuCgbD, 0x0FFC, 0x83, 1),
        (HardwareRevision::CpuCgbE, 0x0FFC, 0x83, 1),
        (HardwareRevision::CpuCgbD, 0x1000, 0x83, 0),
        (HardwareRevision::CpuCgbD, 0x0FFC, 0x84, 0),
        (HardwareRevision::CpuCgbC, 0x0FFC, 0x83, 0),
    ] {
        assert_eq!(
            duty_step(revision, period_timer, nr24),
            expected,
            "{revision:?}, timer {period_timer:#06X}, NR24 {nr24:#04X}"
        );
    }
}

#[test]
fn dmg_live_envelope_write_reads_direction_and_pace_without_a_trigger() {
    let mut apu = Apu::new(ConsoleModel::GameBoy);
    apu.write_register(0xFF26, 0x80);
    apu.write_register(0xFF17, 0x09);
    apu.write_register(0xFF19, 0x80);

    // Pace 1 -> 0 does not move the volume and stops the envelope.
    apu.write_register(0xFF17, 0x08);
    run_envelope_step(&mut apu);
    assert_eq!(apu.channels.channel_2.pulse.envelope.current_volume, 0);

    // With the pace already at 0, the documented zombie increment applies.
    apu.write_register(0xFF17, 0x08);
    assert_eq!(apu.channels.channel_2.pulse.envelope.current_volume, 1);
}
