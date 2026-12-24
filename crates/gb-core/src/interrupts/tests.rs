use super::*;

#[test]
fn if_forces_unused_upper_bits_high() {
    let mut interrupts = InterruptController::new(ConsoleModel::GameBoy);

    interrupts.write_if(0x04);

    assert_eq!(interrupts.read_if(), 0xE4);
}

#[test]
fn request_and_pending_selection_follow_dmg_priority() {
    let mut interrupts = InterruptController::new(ConsoleModel::GameBoy);

    interrupts.write_ie(0x1F);
    interrupts.request(InterruptSource::Joypad);
    interrupts.request(InterruptSource::Timer);
    interrupts.request(InterruptSource::VBlank);

    assert_eq!(interrupts.pending_mask(), 0x15);
    assert_eq!(interrupts.highest_pending(), Some(InterruptSource::VBlank));
}

#[test]
fn startup_state_keeps_if_upper_bits_forced_high_on_readback() {
    let mut interrupts = InterruptController::new(ConsoleModel::GameBoy);

    interrupts.apply_startup_state(InterruptStartupState {
        interrupt_flags: 0x01,
        interrupt_enable: 0x00,
    });

    assert_eq!(interrupts.read_if(), 0xE1);
    assert_eq!(interrupts.read_ie(), 0x00);
}

/// Completes a timer dispatch on T-cycle `100` and reports whether a request of `source` on `request_t_cycle` survives.
fn request_survives_acknowledge(
    console_model: ConsoleModel,
    source: InterruptSource,
    request_t_cycle: u64,
) -> bool {
    let mut interrupts = InterruptController::new(console_model);
    for t_cycle in 100..=request_t_cycle {
        let mut context = CycleContext::for_cycle(TCycle::new(t_cycle));
        if t_cycle == request_t_cycle {
            context.queue_interrupt_request(source);
        }
        interrupts.drop_held_requests(&mut context);
        if t_cycle == 100 {
            interrupts.complete_acknowledge(InterruptSource::Timer, &mut context);
        }
        if !context.interrupt_requests().is_empty() {
            return true;
        }
    }
    false
}

#[test]
fn a_dispatch_clears_a_request_of_the_same_source_on_the_same_t_cycle() {
    for console_model in [ConsoleModel::GameBoy, ConsoleModel::GameBoyColor] {
        assert!(!request_survives_acknowledge(
            console_model,
            InterruptSource::Timer,
            100
        ));
        assert!(request_survives_acknowledge(
            console_model,
            InterruptSource::Serial,
            100
        ));
    }
}

#[test]
fn only_the_cgb_family_holds_the_dispatched_bit_clear_for_one_more_m_cycle() {
    let timer = InterruptSource::Timer;

    assert!(request_survives_acknowledge(
        ConsoleModel::GameBoy,
        timer,
        101
    ));
    assert!(!request_survives_acknowledge(
        ConsoleModel::GameBoyColor,
        timer,
        104
    ));
    assert!(request_survives_acknowledge(
        ConsoleModel::GameBoyColor,
        timer,
        105
    ));
}

#[test]
fn a_stat_dispatch_holds_mode0_requests_for_one_t_cycle_on_dmg_and_two_on_cgb() {
    for (console_model, last_lost) in [
        (ConsoleModel::GameBoy, 101),
        (ConsoleModel::GameBoyColor, 102),
    ] {
        let mut interrupts = InterruptController::new(console_model);
        let mut context = CycleContext::for_cycle(TCycle::new(100));
        assert!(!interrupts.holds_mode0_stat_request(TCycle::new(100)));

        interrupts.complete_acknowledge(InterruptSource::LcdStat, &mut context);
        assert!(interrupts.holds_mode0_stat_request(TCycle::new(last_lost)));
        assert!(!interrupts.holds_mode0_stat_request(TCycle::new(last_lost + 1)));

        interrupts.complete_acknowledge(InterruptSource::Timer, &mut context);
        assert!(!interrupts.holds_mode0_stat_request(TCycle::new(100)));
    }
}
