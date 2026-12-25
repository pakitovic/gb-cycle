use super::*;
use crate::joypad::JoypadButton;

#[test]
fn interrupt_service_uses_a_five_machine_cycle_sequence_and_pushes_pc_bytewise() {
    let mut cpu = CpuCore::new(ConsoleModel::GameBoy);
    let mut bus = Bus::new(ConsoleModel::GameBoy);
    let mut cartridge = build_test_cartridge(&[]);
    let mut interrupts = InterruptController::new(ConsoleModel::GameBoy);
    let mut joypad = Joypad::new(ConsoleModel::GameBoy);

    cpu.apply_startup_state(CpuStartupState {
        pc: 0x0150,
        sp: 0xFFFE,
        ..CpuStartupState::power_on_reset()
    });
    cpu.set_ime_enabled();
    interrupts.write_ie(0x01);
    interrupts.write_if(0x01);

    cpu.evaluate_wake_and_interrupts(&mut interrupts, &mut joypad, false);

    assert!(!cpu.ime());
    assert_eq!(interrupts.read_if(), 0xE1);
    assert_eq!(
        cpu.execution_state(),
        CpuExecutionState::ServiceInterrupt {
            source: InterruptSource::VBlank,
            step: 0,
            t_cycle: 0,
        }
    );

    tick_cpu_n_with_interrupts(&mut cpu, &mut bus, &mut cartridge, &mut interrupts, 4);

    assert_eq!(
        cpu.execution_state(),
        CpuExecutionState::ServiceInterrupt {
            source: InterruptSource::VBlank,
            step: 1,
            t_cycle: 0,
        }
    );
    assert_eq!(cpu.registers().sp, 0xFFFE);

    tick_cpu_n_with_interrupts(&mut cpu, &mut bus, &mut cartridge, &mut interrupts, 4);

    assert_eq!(
        cpu.execution_state(),
        CpuExecutionState::ServiceInterrupt {
            source: InterruptSource::VBlank,
            step: 2,
            t_cycle: 0,
        }
    );
    assert_eq!(cpu.registers().sp, 0xFFFE);

    tick_cpu_n_with_interrupts(&mut cpu, &mut bus, &mut cartridge, &mut interrupts, 4);

    assert_eq!(cpu.registers().sp, 0xFFFD);
    assert_eq!(bus.read(0xFFFD), 0x00);
    assert_eq!(
        cpu.execution_state(),
        CpuExecutionState::ServiceInterrupt {
            source: InterruptSource::VBlank,
            step: 3,
            t_cycle: 0,
        }
    );
    assert_eq!(
        cpu.last_address_event(),
        Some(CpuAddressEvent {
            kind: CpuAddressEventKind::IncDec,
            access_address: None,
            idu_address: Some(0xFFFD),
            update_direction: Some(CpuAddressUpdateDirection::Decrement),
        })
    );

    tick_cpu_n_with_interrupts(&mut cpu, &mut bus, &mut cartridge, &mut interrupts, 4);

    assert_eq!(cpu.registers().sp, 0xFFFD);
    assert_eq!(bus.read(0xFFFD), 0x01);
    assert_eq!(bus.read(0xFFFC), 0x00);
    assert_eq!(
        cpu.execution_state(),
        CpuExecutionState::ServiceInterrupt {
            source: InterruptSource::VBlank,
            step: 4,
            t_cycle: 0,
        }
    );
    assert_eq!(
        cpu.last_address_event(),
        Some(CpuAddressEvent {
            kind: CpuAddressEventKind::Write,
            access_address: Some(0xFFFD),
            idu_address: None,
            update_direction: None,
        })
    );

    tick_cpu_n_with_interrupts(&mut cpu, &mut bus, &mut cartridge, &mut interrupts, 4);

    assert_eq!(cpu.registers().sp, 0xFFFC);
    assert_eq!(bus.read(0xFFFC), 0x50);
    assert_eq!(cpu.registers().pc, 0x0040);
    assert_eq!(interrupts.read_if(), 0xE0);
    assert_eq!(
        cpu.execution_state(),
        CpuExecutionState::FetchOpcode { t_cycle: 0 }
    );
}

#[test]
fn pending_interrupt_can_preempt_the_in_flight_fetch_before_the_opcode_latches() {
    let mut cpu = CpuCore::new(ConsoleModel::GameBoy);
    let mut interrupts = InterruptController::new(ConsoleModel::GameBoy);
    let mut joypad = Joypad::new(ConsoleModel::GameBoy);

    cpu.apply_startup_state(CpuStartupState {
        pc: 0x0150,
        ..CpuStartupState::power_on_reset()
    });
    cpu.set_ime_enabled();
    cpu.execution_state = CpuExecutionState::FetchOpcode { t_cycle: 3 };
    interrupts.write_ie(0x04);
    interrupts.write_if(0x04);

    cpu.evaluate_wake_and_interrupts(&mut interrupts, &mut joypad, false);

    // The discarded fetch is the first service M-cycle, so its T-cycles still count.
    assert!(!cpu.ime());
    assert_eq!(
        cpu.execution_state(),
        CpuExecutionState::ServiceInterrupt {
            source: InterruptSource::Timer,
            step: 0,
            t_cycle: 3,
        }
    );
}

#[test]
fn pending_interrupt_does_not_preempt_after_the_opcode_has_latched() {
    let mut cpu = CpuCore::new(ConsoleModel::GameBoy);
    let mut bus = Bus::new(ConsoleModel::GameBoy);
    let mut cartridge = build_test_cartridge(&[0xCB, 0x11]);
    let mut interrupts = InterruptController::new(ConsoleModel::GameBoy);
    let mut joypad = Joypad::new(ConsoleModel::GameBoy);

    cpu.apply_startup_state(CpuStartupState {
        pc: 0x0100,
        ..CpuStartupState::power_on_reset()
    });
    cpu.set_ime_enabled();

    tick_cpu_n(&mut cpu, &mut bus, &mut cartridge, 4);

    assert_eq!(
        cpu.execution_state(),
        CpuExecutionState::Execute {
            step: 0,
            t_cycle: 0,
        }
    );
    assert_eq!(cpu.current_opcode(), Some(0xCB));

    interrupts.write_ie(0x04);
    interrupts.write_if(0x04);

    cpu.evaluate_wake_and_interrupts(&mut interrupts, &mut joypad, false);

    assert!(cpu.ime());
    assert_eq!(interrupts.read_if(), 0xE4);
    assert_eq!(
        cpu.execution_state(),
        CpuExecutionState::Execute {
            step: 0,
            t_cycle: 0,
        }
    );
    assert_eq!(cpu.current_opcode(), Some(0xCB));
}

/// A `VBlank` request that arrives while the CPU already dispatches a timer interrupt.
#[test]
fn higher_priority_request_takes_the_vector_until_the_lower_pc_push() {
    for (request_t_cycle, vector, flags) in
        [(12, 0x0040, 0xE4), (19, 0x0040, 0xE4), (20, 0x0050, 0xE1)]
    {
        let mut cpu = CpuCore::new(ConsoleModel::GameBoy);
        let mut bus = Bus::new(ConsoleModel::GameBoy);
        let mut cartridge = build_test_cartridge(&[]);
        let mut interrupts = InterruptController::new(ConsoleModel::GameBoy);
        let mut joypad = Joypad::new(ConsoleModel::GameBoy);

        cpu.apply_startup_state(CpuStartupState {
            pc: 0x0150,
            sp: 0xFFFE,
            ..CpuStartupState::power_on_reset()
        });
        cpu.set_ime_enabled();
        interrupts.write_ie(0x05);
        interrupts.write_if(0x04);

        cpu.evaluate_wake_and_interrupts(&mut interrupts, &mut joypad, false);

        assert_eq!(interrupts.read_if(), 0xE4);
        assert_eq!(
            cpu.execution_state(),
            CpuExecutionState::ServiceInterrupt {
                source: InterruptSource::Timer,
                step: 0,
                t_cycle: 0,
            }
        );

        tick_cpu_n_with_interrupts(
            &mut cpu,
            &mut bus,
            &mut cartridge,
            &mut interrupts,
            request_t_cycle,
        );
        interrupts.request(InterruptSource::VBlank);
        tick_cpu_n_with_interrupts(
            &mut cpu,
            &mut bus,
            &mut cartridge,
            &mut interrupts,
            20 - request_t_cycle,
        );

        assert_eq!(
            cpu.registers().pc,
            vector,
            "request after {request_t_cycle}"
        );
        assert_eq!(interrupts.read_if(), flags);
        assert_eq!(
            cpu.execution_state(),
            CpuExecutionState::FetchOpcode { t_cycle: 0 }
        );
    }
}

#[test]
fn halt_with_a_pending_interrupt_and_ime_enabled_enters_service_without_staying_halted() {
    let mut cpu = CpuCore::new(ConsoleModel::GameBoy);
    let mut interrupts = InterruptController::new(ConsoleModel::GameBoy);
    let mut joypad = Joypad::new(ConsoleModel::GameBoy);

    cpu.apply_startup_state(CpuStartupState {
        pc: 0x0150,
        ..CpuStartupState::power_on_reset()
    });
    cpu.set_ime_enabled();
    cpu.finish_and_request_halt();
    interrupts.write_ie(0x01);
    interrupts.write_if(0x01);

    cpu.evaluate_wake_and_interrupts(&mut interrupts, &mut joypad, false);

    assert_eq!(interrupts.read_if(), 0xE1);
    assert_eq!(cpu.registers().pc, 0x014F, "the handler returns to HALT");
    assert_eq!(
        cpu.execution_state(),
        CpuExecutionState::ServiceInterrupt {
            source: InterruptSource::VBlank,
            step: 0,
            t_cycle: 0,
        }
    );
}

#[test]
fn request_during_the_opcode_read_of_halt_returns_to_halt() {
    // The DMG family also misses the wake sample that follows the read, so a request there waits for the next one.
    for (model, request_t_cycle, return_address, vector_t_cycle) in [
        (ConsoleModel::GameBoy, 1, 0x0100, 20),
        (ConsoleModel::GameBoy, 3, 0x0100, 20),
        (ConsoleModel::GameBoy, 4, 0x0101, 28),
        (ConsoleModel::GameBoy, 5, 0x0101, 28),
        (ConsoleModel::GameBoy, 9, 0x0101, 28),
        (ConsoleModel::GameBoyColor, 1, 0x0100, 20),
        (ConsoleModel::GameBoyColor, 4, 0x0100, 20),
        (ConsoleModel::GameBoyColor, 5, 0x0101, 28),
        (ConsoleModel::GameBoyColor, 8, 0x0101, 28),
    ] {
        let mut cpu = CpuCore::new(model);
        let mut bus = Bus::new(model);
        // HALT, NOPs
        let mut cartridge = build_test_cartridge(&[0x76, 0x00, 0x00, 0x00]);
        let mut interrupts = InterruptController::new(model);
        let mut joypad = Joypad::new(model);
        cpu.apply_startup_state(CpuStartupState {
            pc: 0x0100,
            sp: 0xFFFE,
            ..CpuStartupState::power_on_reset()
        });
        cpu.set_ime_enabled();
        interrupts.write_ie(0x02);
        interrupts.write_if(0x00);
        let mut tick = |cpu: &mut CpuCore, interrupts: &mut InterruptController| {
            tick_cpu_n_with_scheduler_interrupt_evaluation(
                cpu,
                &mut bus,
                &mut cartridge,
                interrupts,
                &mut joypad,
                1,
            );
        };

        for _ in 0..4 {
            tick(&mut cpu, &mut interrupts);
        }
        assert_eq!(cpu.execution_state(), CpuExecutionState::Halted);

        let reached_at = (1..=40).find(|&t_cycle| {
            if t_cycle == request_t_cycle {
                interrupts.request(InterruptSource::LcdStat);
            }
            tick(&mut cpu, &mut interrupts);
            cpu.registers().pc == 0x0048
        });

        let case = format!("{model:?} request at {request_t_cycle}");
        assert_eq!(reached_at, Some(vector_t_cycle), "{case}");
        assert_eq!(
            u16::from_be_bytes([bus.read(0xFFFD), bus.read(0xFFFC)]),
            return_address,
            "{case}"
        );
    }
}

fn assert_halt_wake_grid(model: ConsoleModel, cases: [(u8, u8); 6], fetch_t_cycle: u8) {
    for (request_t_cycle, wake_t_cycle) in cases {
        let mut cpu = CpuCore::new(model);
        let mut interrupts = InterruptController::new(model);
        let mut joypad = Joypad::new(model);
        cpu.execution_state = CpuExecutionState::Halted;
        interrupts.write_ie(0x02);

        let woke_at = (1..=12).find(|&t_cycle| {
            if t_cycle == request_t_cycle {
                interrupts.request(InterruptSource::LcdStat);
            }
            cpu.evaluate_wake_and_interrupts(&mut interrupts, &mut joypad, false);
            cpu.execution_state() != CpuExecutionState::Halted
        });

        assert_eq!(woke_at, Some(wake_t_cycle), "request at {request_t_cycle}");
        assert_eq!(
            cpu.execution_state(),
            CpuExecutionState::FetchOpcode {
                t_cycle: fetch_t_cycle
            }
        );
    }
}

#[test]
fn halted_dmg_cpu_samples_interrupts_once_per_idle_m_cycle() {
    let cases = [(1, 1), (2, 5), (3, 5), (4, 5), (5, 5), (6, 9)];
    assert_halt_wake_grid(ConsoleModel::GameBoy, cases, 1);
}

#[test]
fn halted_cgb_cpu_samples_interrupts_when_the_idle_m_cycle_ends() {
    let cases = [(1, 4), (2, 4), (3, 4), (4, 4), (5, 8), (6, 8)];
    assert_halt_wake_grid(ConsoleModel::GameBoyColor, cases, 0);
}

#[test]
fn pending_interrupt_wakes_a_halted_cpu_with_ime_disabled_without_entering_service() {
    let mut cpu = CpuCore::new(ConsoleModel::GameBoy);
    let mut bus = Bus::new(ConsoleModel::GameBoy);
    let mut cartridge = build_test_cartridge(&[0x00, 0x00]);
    let mut interrupts = InterruptController::new(ConsoleModel::GameBoy);
    let mut joypad = Joypad::new(ConsoleModel::GameBoy);

    cpu.apply_startup_state(CpuStartupState {
        pc: 0x0100,
        ..CpuStartupState::power_on_reset()
    });
    cpu.execution_state = CpuExecutionState::Halted;
    cpu.set_ime_disabled();
    interrupts.write_ie(0x04);
    interrupts.write_if(0x04);

    cpu.evaluate_wake_and_interrupts(&mut interrupts, &mut joypad, false);

    assert!(!cpu.ime());
    assert_eq!(interrupts.read_if(), 0xE4);
    assert_eq!(cpu.registers().pc, 0x0100);
    assert_eq!(
        cpu.execution_state(),
        CpuExecutionState::FetchOpcode { t_cycle: 1 }
    );

    tick_cpu_n_with_scheduler_interrupt_evaluation(
        &mut cpu,
        &mut bus,
        &mut cartridge,
        &mut interrupts,
        &mut joypad,
        3,
    );

    assert!(!cpu.ime());
    assert_eq!(interrupts.read_if(), 0xE4);
    assert_eq!(cpu.registers().pc, 0x0101);
    assert_eq!(cpu.current_opcode(), None);
    assert_eq!(
        cpu.execution_state(),
        CpuExecutionState::FetchOpcode { t_cycle: 0 }
    );
    assert_eq!(
        cpu.last_address_event(),
        Some(CpuAddressEvent {
            kind: CpuAddressEventKind::ReadWithIncDec,
            access_address: Some(0x0100),
            idu_address: Some(0x0101),
            update_direction: Some(CpuAddressUpdateDirection::Increment),
        })
    );
}

#[test]
fn ei_halt_with_a_pending_interrupt_services_and_preserves_the_halt_return_address() {
    let mut cpu = CpuCore::new(ConsoleModel::GameBoy);
    let mut interrupts = InterruptController::new(ConsoleModel::GameBoy);
    let mut joypad = Joypad::new(ConsoleModel::GameBoy);

    cpu.apply_startup_state(CpuStartupState {
        pc: 0x0151,
        ..CpuStartupState::power_on_reset()
    });
    cpu.schedule_delayed_ime_enable();
    cpu.advance_delayed_ime_enable();
    cpu.finish_and_request_halt();
    interrupts.write_ie(0x01);
    interrupts.write_if(0x01);

    cpu.evaluate_wake_and_interrupts(&mut interrupts, &mut joypad, false);

    assert!(!cpu.ime());
    assert_eq!(interrupts.read_if(), 0xE1);
    assert_eq!(cpu.registers().pc, 0x0150);
    assert_eq!(
        cpu.execution_state(),
        CpuExecutionState::ServiceInterrupt {
            source: InterruptSource::VBlank,
            step: 0,
            t_cycle: 0,
        }
    );
}

#[test]
fn halt_bug_turns_the_next_fetch_into_a_non_incrementing_pc_read() {
    let mut cpu = CpuCore::new(ConsoleModel::GameBoy);
    let mut bus = Bus::new(ConsoleModel::GameBoy);
    let mut cartridge = build_test_cartridge(&[0x76, 0x00, 0x00]);
    let mut interrupts = InterruptController::new(ConsoleModel::GameBoy);
    let mut joypad = Joypad::new(ConsoleModel::GameBoy);

    cpu.apply_startup_state(CpuStartupState {
        pc: 0x0100,
        ..CpuStartupState::power_on_reset()
    });
    cpu.set_ime_disabled();
    interrupts.write_ie(0x01);
    interrupts.write_if(0x01);

    tick_cpu_n_with_scheduler_interrupt_evaluation(
        &mut cpu,
        &mut bus,
        &mut cartridge,
        &mut interrupts,
        &mut joypad,
        4,
    );

    assert_eq!(cpu.registers().pc, 0x0101);
    assert_eq!(
        cpu.execution_state(),
        CpuExecutionState::FetchOpcode { t_cycle: 0 }
    );
    assert_eq!(interrupts.read_if(), 0xE1);

    tick_cpu_n_with_scheduler_interrupt_evaluation(
        &mut cpu,
        &mut bus,
        &mut cartridge,
        &mut interrupts,
        &mut joypad,
        4,
    );

    assert_eq!(cpu.registers().pc, 0x0101);
    assert_eq!(interrupts.read_if(), 0xE1);
    assert_eq!(
        cpu.last_address_event(),
        Some(CpuAddressEvent {
            kind: CpuAddressEventKind::Read,
            access_address: Some(0x0101),
            idu_address: None,
            update_direction: None,
        })
    );
    assert_eq!(
        cpu.execution_state(),
        CpuExecutionState::FetchOpcode { t_cycle: 0 }
    );

    tick_cpu_n_with_scheduler_interrupt_evaluation(
        &mut cpu,
        &mut bus,
        &mut cartridge,
        &mut interrupts,
        &mut joypad,
        4,
    );

    assert_eq!(cpu.registers().pc, 0x0102);
    assert_eq!(
        cpu.last_address_event(),
        Some(CpuAddressEvent {
            kind: CpuAddressEventKind::ReadWithIncDec,
            access_address: Some(0x0101),
            idu_address: Some(0x0102),
            update_direction: Some(CpuAddressUpdateDirection::Increment),
        })
    );
    assert_eq!(interrupts.read_if(), 0xE1);
}

#[test]
fn ei_then_nop_accepts_a_pending_interrupt_before_the_third_opcode_starts() {
    let mut cpu = CpuCore::new(ConsoleModel::GameBoy);
    let mut bus = Bus::new(ConsoleModel::GameBoy);
    let mut cartridge = build_test_cartridge(&[0xFB, 0x00, 0x00]);
    let mut interrupts = InterruptController::new(ConsoleModel::GameBoy);
    let mut joypad = Joypad::new(ConsoleModel::GameBoy);

    cpu.apply_startup_state(CpuStartupState {
        pc: 0x0100,
        ..CpuStartupState::power_on_reset()
    });
    interrupts.write_ie(0x01);
    interrupts.write_if(0x01);

    tick_cpu_n_with_scheduler_interrupt_evaluation(
        &mut cpu,
        &mut bus,
        &mut cartridge,
        &mut interrupts,
        &mut joypad,
        4,
    );

    assert!(!cpu.ime());
    assert!(cpu.delayed_ime_enable());
    assert_eq!(interrupts.read_if(), 0xE1);
    assert_eq!(cpu.registers().pc, 0x0101);

    tick_cpu_n_with_scheduler_interrupt_evaluation(
        &mut cpu,
        &mut bus,
        &mut cartridge,
        &mut interrupts,
        &mut joypad,
        4,
    );

    assert!(!cpu.ime());
    assert_eq!(interrupts.read_if(), 0xE1);
    assert_eq!(cpu.registers().pc, 0x0102);
    assert_eq!(
        cpu.execution_state(),
        CpuExecutionState::ServiceInterrupt {
            source: InterruptSource::VBlank,
            step: 0,
            t_cycle: 0,
        }
    );
}

#[test]
fn ei_then_di_does_not_leave_an_interrupt_acceptance_window() {
    let mut cpu = CpuCore::new(ConsoleModel::GameBoy);
    let mut bus = Bus::new(ConsoleModel::GameBoy);
    let mut cartridge = build_test_cartridge(&[0xFB, 0xF3, 0x00]);
    let mut interrupts = InterruptController::new(ConsoleModel::GameBoy);
    let mut joypad = Joypad::new(ConsoleModel::GameBoy);

    cpu.apply_startup_state(CpuStartupState {
        pc: 0x0100,
        ..CpuStartupState::power_on_reset()
    });
    interrupts.write_ie(0x01);
    interrupts.write_if(0x01);

    tick_cpu_n_with_scheduler_interrupt_evaluation(
        &mut cpu,
        &mut bus,
        &mut cartridge,
        &mut interrupts,
        &mut joypad,
        8,
    );

    assert!(!cpu.ime());
    assert!(!cpu.delayed_ime_enable());
    assert_eq!(interrupts.read_if(), 0xE1);
    assert_eq!(cpu.registers().pc, 0x0102);
    assert_eq!(
        cpu.execution_state(),
        CpuExecutionState::FetchOpcode { t_cycle: 0 }
    );

    tick_cpu_n_with_scheduler_interrupt_evaluation(
        &mut cpu,
        &mut bus,
        &mut cartridge,
        &mut interrupts,
        &mut joypad,
        4,
    );

    assert!(!cpu.ime());
    assert_eq!(interrupts.read_if(), 0xE1);
    assert_eq!(cpu.registers().pc, 0x0103);
    assert_eq!(
        cpu.execution_state(),
        CpuExecutionState::FetchOpcode { t_cycle: 0 }
    );
}

#[test]
fn di_ei_nop_accepts_a_pending_interrupt_after_the_following_instruction() {
    let mut cpu = CpuCore::new(ConsoleModel::GameBoy);
    let mut bus = Bus::new(ConsoleModel::GameBoy);
    let mut cartridge = build_test_cartridge(&[0xF3, 0xFB, 0x00, 0x00]);
    let mut interrupts = InterruptController::new(ConsoleModel::GameBoy);
    let mut joypad = Joypad::new(ConsoleModel::GameBoy);

    cpu.apply_startup_state(CpuStartupState {
        pc: 0x0100,
        ..CpuStartupState::power_on_reset()
    });
    cpu.set_ime_enabled();
    interrupts.write_ie(0x01);

    tick_cpu_n_with_scheduler_interrupt_evaluation(
        &mut cpu,
        &mut bus,
        &mut cartridge,
        &mut interrupts,
        &mut joypad,
        4,
    );

    assert!(!cpu.ime());
    assert!(!cpu.delayed_ime_enable());
    assert_eq!(interrupts.read_if(), 0xE0);
    assert_eq!(cpu.registers().pc, 0x0101);

    interrupts.write_if(0x01);

    tick_cpu_n_with_scheduler_interrupt_evaluation(
        &mut cpu,
        &mut bus,
        &mut cartridge,
        &mut interrupts,
        &mut joypad,
        8,
    );

    assert!(!cpu.ime());
    assert_eq!(interrupts.read_if(), 0xE1);
    assert_eq!(cpu.registers().pc, 0x0103);
    assert_eq!(
        cpu.execution_state(),
        CpuExecutionState::ServiceInterrupt {
            source: InterruptSource::VBlank,
            step: 0,
            t_cycle: 0,
        }
    );
}

#[test]
fn chained_ei_still_accepts_a_pending_interrupt_after_the_second_instruction() {
    let mut cpu = CpuCore::new(ConsoleModel::GameBoy);
    let mut bus = Bus::new(ConsoleModel::GameBoy);
    let mut cartridge = build_test_cartridge(&[0xFB, 0xFB, 0x00]);
    let mut interrupts = InterruptController::new(ConsoleModel::GameBoy);
    let mut joypad = Joypad::new(ConsoleModel::GameBoy);

    cpu.apply_startup_state(CpuStartupState {
        pc: 0x0100,
        ..CpuStartupState::power_on_reset()
    });
    interrupts.write_ie(0x01);
    interrupts.write_if(0x01);

    tick_cpu_n_with_scheduler_interrupt_evaluation(
        &mut cpu,
        &mut bus,
        &mut cartridge,
        &mut interrupts,
        &mut joypad,
        4,
    );

    assert!(!cpu.ime());
    assert!(cpu.delayed_ime_enable());
    assert_eq!(interrupts.read_if(), 0xE1);
    assert_eq!(cpu.registers().pc, 0x0101);

    tick_cpu_n_with_scheduler_interrupt_evaluation(
        &mut cpu,
        &mut bus,
        &mut cartridge,
        &mut interrupts,
        &mut joypad,
        4,
    );

    assert!(!cpu.ime());
    assert_eq!(interrupts.read_if(), 0xE1);
    assert_eq!(cpu.registers().pc, 0x0102);
    assert_eq!(
        cpu.execution_state(),
        CpuExecutionState::ServiceInterrupt {
            source: InterruptSource::VBlank,
            step: 0,
            t_cycle: 0,
        }
    );
}

#[test]
fn interrupt_rerequest_from_the_same_source_is_lost_during_the_dispatch_and_kept_after_it() {
    let mut cpu = CpuCore::new(ConsoleModel::GameBoy);
    let mut bus = Bus::new(ConsoleModel::GameBoy);
    let mut cartridge = build_test_cartridge(&[]);
    let mut interrupts = InterruptController::new(ConsoleModel::GameBoy);
    let mut joypad = Joypad::new(ConsoleModel::GameBoy);

    cpu.apply_startup_state(CpuStartupState {
        pc: 0x0150,
        sp: 0xFFFE,
        ..CpuStartupState::power_on_reset()
    });
    cpu.set_ime_enabled();
    interrupts.write_ie(0x04);
    interrupts.write_if(0x04);

    cpu.evaluate_wake_and_interrupts(&mut interrupts, &mut joypad, false);

    assert_eq!(interrupts.read_if(), 0xE4);
    tick_cpu_n_with_interrupts(&mut cpu, &mut bus, &mut cartridge, &mut interrupts, 12);
    interrupts.request(InterruptSource::Timer);
    tick_cpu_n_with_interrupts(&mut cpu, &mut bus, &mut cartridge, &mut interrupts, 8);

    assert_eq!(cpu.registers().pc, 0x0050);
    assert_eq!(interrupts.read_if(), 0xE0);
    assert_eq!(
        cpu.execution_state(),
        CpuExecutionState::FetchOpcode { t_cycle: 0 }
    );

    interrupts.request(InterruptSource::Timer);
    tick_cpu_n_with_interrupts(&mut cpu, &mut bus, &mut cartridge, &mut interrupts, 4);
    assert_eq!(interrupts.read_if(), 0xE4);
}

#[test]
fn reti_restores_pc_reenables_ime_and_allows_immediate_interrupt_acceptance() {
    let mut cpu = CpuCore::new(ConsoleModel::GameBoy);
    let mut bus = Bus::new(ConsoleModel::GameBoy);
    let mut cartridge = build_test_cartridge(&[0xD9]);
    let mut interrupts = InterruptController::new(ConsoleModel::GameBoy);
    let mut joypad = Joypad::new(ConsoleModel::GameBoy);

    cpu.apply_startup_state(CpuStartupState {
        pc: 0x0100,
        sp: 0xFFFC,
        ..CpuStartupState::power_on_reset()
    });
    bus.write(0xFFFC, 0x34);
    bus.write(0xFFFD, 0x12);
    interrupts.write_ie(0x04);
    interrupts.write_if(0x04);

    tick_cpu_n_with_interrupts(&mut cpu, &mut bus, &mut cartridge, &mut interrupts, 12);

    assert!(!cpu.ime());
    assert_eq!(interrupts.read_if(), 0xE4);
    assert_eq!(cpu.registers().pc, 0x0101);
    assert_eq!(cpu.registers().sp, 0xFFFE);
    assert_eq!(
        cpu.execution_state(),
        CpuExecutionState::Execute {
            step: 2,
            t_cycle: 0,
        }
    );

    tick_cpu_n_with_interrupts(&mut cpu, &mut bus, &mut cartridge, &mut interrupts, 4);

    assert!(cpu.ime());
    assert!(!cpu.delayed_ime_enable());
    assert_eq!(interrupts.read_if(), 0xE4);
    assert_eq!(cpu.registers().pc, 0x1234);
    assert_eq!(cpu.registers().sp, 0xFFFE);
    assert_eq!(
        cpu.execution_state(),
        CpuExecutionState::FetchOpcode { t_cycle: 0 }
    );

    cpu.evaluate_wake_and_interrupts(&mut interrupts, &mut joypad, false);

    assert!(!cpu.ime());
    assert_eq!(interrupts.read_if(), 0xE4);
    assert_eq!(
        cpu.execution_state(),
        CpuExecutionState::ServiceInterrupt {
            source: InterruptSource::Timer,
            step: 0,
            t_cycle: 0,
        }
    );
}

#[test]
fn upper_pc_push_into_ie_can_cancel_service_and_keep_the_accepted_if_bit() {
    let mut cpu = CpuCore::new(ConsoleModel::GameBoy);
    let mut bus = Bus::new(ConsoleModel::GameBoy);
    let mut cartridge = build_test_cartridge(&[]);
    let mut interrupts = InterruptController::new(ConsoleModel::GameBoy);
    let mut joypad = Joypad::new(ConsoleModel::GameBoy);

    cpu.apply_startup_state(CpuStartupState {
        pc: 0x0200,
        sp: 0x0000,
        ..CpuStartupState::power_on_reset()
    });
    cpu.set_ime_enabled();
    interrupts.write_ie(0x04);
    interrupts.write_if(0x04);

    cpu.evaluate_wake_and_interrupts(&mut interrupts, &mut joypad, false);

    assert_eq!(interrupts.read_if(), 0xE4);
    tick_cpu_n_with_interrupts(&mut cpu, &mut bus, &mut cartridge, &mut interrupts, 20);

    assert_eq!(cpu.registers().pc, 0x0000);
    assert_eq!(interrupts.read_if(), 0xE4);
    assert!(!cpu.ime());
    assert_eq!(
        cpu.execution_state(),
        CpuExecutionState::FetchOpcode { t_cycle: 0 }
    );
}

#[test]
fn upper_pc_push_into_ie_can_retarget_service_and_keep_the_unserved_if_bit() {
    let mut cpu = CpuCore::new(ConsoleModel::GameBoy);
    let mut bus = Bus::new(ConsoleModel::GameBoy);
    let mut cartridge = build_test_cartridge(&[]);
    let mut interrupts = InterruptController::new(ConsoleModel::GameBoy);
    let mut joypad = Joypad::new(ConsoleModel::GameBoy);

    cpu.apply_startup_state(CpuStartupState {
        pc: 0x0200,
        sp: 0x0000,
        ..CpuStartupState::power_on_reset()
    });
    cpu.set_ime_enabled();
    interrupts.write_ie(0x03);
    interrupts.write_if(0x03);

    cpu.evaluate_wake_and_interrupts(&mut interrupts, &mut joypad, false);

    assert_eq!(interrupts.read_if(), 0xE3);
    tick_cpu_n_with_interrupts(&mut cpu, &mut bus, &mut cartridge, &mut interrupts, 20);

    assert_eq!(cpu.registers().pc, 0x0048);
    assert_eq!(interrupts.read_if(), 0xE1);
    assert!(!cpu.ime());
    assert_eq!(
        cpu.execution_state(),
        CpuExecutionState::FetchOpcode { t_cycle: 0 }
    );
}

/// The upper byte lands in `IF` with `SP = FF10`, and the lower byte with `SP = FF11`.
#[test]
fn only_the_upper_pc_push_into_if_changes_the_dispatched_vector() {
    for (sp, pc, vector, flags) in [
        (0xFF10, 0x0162, 0x0000, 0xE1),
        (0xFF10, 0x0462, 0x0050, 0xE0),
        (0xFF11, 0x0162, 0x0050, 0xE2),
    ] {
        let mut cpu = CpuCore::new(ConsoleModel::GameBoy);
        let mut bus = Bus::new(ConsoleModel::GameBoy);
        let mut cartridge = build_test_cartridge(&[]);
        let mut interrupts = InterruptController::new(ConsoleModel::GameBoy);
        let mut joypad = Joypad::new(ConsoleModel::GameBoy);

        cpu.apply_startup_state(CpuStartupState {
            pc,
            sp,
            ..CpuStartupState::power_on_reset()
        });
        cpu.set_ime_enabled();
        interrupts.write_ie(0x04);
        interrupts.write_if(0x04);

        cpu.evaluate_wake_and_interrupts(&mut interrupts, &mut joypad, false);
        tick_cpu_n_with_interrupts(&mut cpu, &mut bus, &mut cartridge, &mut interrupts, 20);

        assert_eq!(cpu.registers().pc, vector, "SP {sp:#06X} PC {pc:#06X}");
        assert_eq!(interrupts.read_if(), flags, "SP {sp:#06X} PC {pc:#06X}");
    }
}

#[test]
fn stop_wake_with_ime_enabled_and_a_pending_joypad_irq_enters_bugged_interrupt_service() {
    let mut cpu = CpuCore::new(ConsoleModel::GameBoy);
    let mut bus = Bus::new(ConsoleModel::GameBoy);
    let mut cartridge = build_test_cartridge(&[]);
    let mut interrupts = InterruptController::new(ConsoleModel::GameBoy);
    let mut joypad = Joypad::new(ConsoleModel::GameBoy);

    cpu.apply_startup_state(CpuStartupState {
        pc: 0x0104,
        sp: 0xFFFE,
        ..CpuStartupState::power_on_reset()
    });
    cpu.set_ime_enabled();
    cpu.execution_state = CpuExecutionState::Stopped;
    interrupts.write_ie(0x10);
    interrupts.write_if(0x10);
    joypad.write_p1(0x10);
    joypad.set_button_pressed(JoypadButton::A, true);

    cpu.evaluate_wake_and_interrupts(&mut interrupts, &mut joypad, false);

    assert!(!cpu.ime());
    assert_eq!(interrupts.read_if(), 0xE0);
    assert_eq!(
        cpu.execution_state(),
        CpuExecutionState::ServiceStopWakeBuggedInterrupt {
            step: 0,
            t_cycle: 0,
        }
    );

    tick_cpu_n_with_interrupts(&mut cpu, &mut bus, &mut cartridge, &mut interrupts, 20);

    assert_eq!(cpu.registers().pc, 0x0000);
    assert_eq!(cpu.registers().sp, 0xFFFD);
    assert_eq!(bus.read(0xFFFD), 0x04);
    assert_eq!(
        cpu.execution_state(),
        CpuExecutionState::FetchOpcode { t_cycle: 0 }
    );
}

#[test]
fn request_in_the_first_idle_t_cycles_of_halt_still_triggers_the_halt_bug() {
    // The next opcode fetch ends on the last T-cycle of the first idle M-cycle, or one later for a CGB request on that T-cycle.
    for (model, request_t_cycle, expected_bug) in [
        (ConsoleModel::GameBoy, 1, true),
        (ConsoleModel::GameBoy, 3, true),
        (ConsoleModel::GameBoy, 4, false),
        (ConsoleModel::GameBoyColor, 1, true),
        (ConsoleModel::GameBoyColor, 4, true),
        (ConsoleModel::GameBoyColor, 5, false),
    ] {
        let mut cpu = CpuCore::new(model);
        let mut bus = Bus::new(model);
        // HALT, INC B, NOPs
        let mut cartridge = build_test_cartridge(&[0x76, 0x04, 0x00, 0x00, 0x00, 0x00]);
        let mut interrupts = InterruptController::new(model);
        let mut joypad = Joypad::new(model);
        cpu.apply_startup_state(CpuStartupState {
            pc: 0x0100,
            ..CpuStartupState::power_on_reset()
        });
        cpu.set_ime_disabled();
        interrupts.write_ie(0x02);
        interrupts.write_if(0x00);
        let b = cpu.registers().b;

        // The evaluation that ends the HALT opcode fetch enters the halted state.
        tick_cpu_n_with_scheduler_interrupt_evaluation(
            &mut cpu,
            &mut bus,
            &mut cartridge,
            &mut interrupts,
            &mut joypad,
            4,
        );
        assert_eq!(cpu.execution_state(), CpuExecutionState::Halted);

        for t_cycle in 1..=20 {
            if t_cycle == request_t_cycle {
                interrupts.request(InterruptSource::LcdStat);
            }
            tick_cpu_n_with_scheduler_interrupt_evaluation(
                &mut cpu,
                &mut bus,
                &mut cartridge,
                &mut interrupts,
                &mut joypad,
                1,
            );
        }

        assert_eq!(
            cpu.registers().b.wrapping_sub(b),
            1 + u8::from(expected_bug),
            "model={model:?} request at {request_t_cycle}"
        );
    }
}

#[test]
fn pending_interrupt_ends_a_speed_switch_pause_on_the_grid_of_the_full_pause() {
    for (request_remaining, expected_remaining) in [(102, 100), (100, 100), (99, 96)] {
        let mut cpu = CpuCore::new(ConsoleModel::GameBoyColor);
        let mut interrupts = InterruptController::new(ConsoleModel::GameBoyColor);
        let mut joypad = Joypad::new(ConsoleModel::GameBoyColor);
        interrupts.write_ie(0x02);

        let sampled_at = (0..=request_remaining).rev().find(|&remaining_t_cycles| {
            cpu.execution_state = CpuExecutionState::SpeedSwitchPause { remaining_t_cycles };
            if remaining_t_cycles == request_remaining {
                interrupts.request(InterruptSource::LcdStat);
            }
            cpu.evaluate_wake_and_interrupts(&mut interrupts, &mut joypad, false);
            cpu.execution_state() != CpuExecutionState::SpeedSwitchPause { remaining_t_cycles }
        });

        assert_eq!(sampled_at, Some(expected_remaining));
        assert_eq!(
            cpu.execution_state(),
            CpuExecutionState::SpeedSwitchPause {
                remaining_t_cycles: 2,
            }
        );
    }
}
