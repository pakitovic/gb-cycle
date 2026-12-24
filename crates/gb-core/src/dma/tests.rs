use super::*;

#[test]
fn oam_transfer_normalizes_the_source_range_destination_and_dmg_metadata() {
    let transfer = DmaTransfer::oam(0x12);

    assert_eq!(transfer.kind(), DmaTransferKind::Oam);
    assert_eq!(transfer.source_start(), 0x1200);
    assert_eq!(transfer.source_end_inclusive(), 0x129F);
    assert_eq!(transfer.destination_start(), 0xFE00);
    assert_eq!(transfer.destination_end_inclusive(), 0xFE9F);
    assert_eq!(transfer.total_bytes(), OAM_DMA_TRANSFER_BYTES);
    assert_eq!(transfer.timing().total_t_cycles(), OAM_DMA_TOTAL_T_CYCLES);
    assert_eq!(
        transfer.timing().first_byte_delay_t_cycles(),
        OAM_DMA_FIRST_BYTE_DELAY_T_CYCLES
    );
    assert_eq!(
        transfer.timing().cpu_bus_restriction_delay_t_cycles(),
        OAM_DMA_CPU_BUS_RESTRICTION_DELAY_T_CYCLES
    );
    assert_eq!(
        transfer.timing().t_cycles_per_byte(),
        OAM_DMA_T_CYCLES_PER_BYTE
    );
    assert_eq!(
        transfer.cpu_impact_policy(),
        DmaCpuImpactPolicy::NoCpuStallButBusRestriction
    );
    assert_eq!(transfer.memory_region_impact(), DmaMemoryRegionImpact::Oam);
    assert_eq!(transfer.oam_speed_mode(), CgbSpeedMode::Normal);
    assert_eq!(transfer.lcd_domain_duration_dots(), OAM_DMA_TOTAL_T_CYCLES);
}

#[test]
fn cgb_oam_dma_latches_double_speed_without_changing_the_cpu_m_cycle_duration() {
    let normal_speed = DmaTransfer::oam_for_speed(0x12, CgbSpeedMode::Normal);
    let double_speed = DmaTransfer::oam_for_speed(0x12, CgbSpeedMode::Double);

    assert_eq!(normal_speed.timing(), double_speed.timing());
    assert_eq!(double_speed.oam_speed_mode(), CgbSpeedMode::Double);
    assert_eq!(
        double_speed.timing().total_t_cycles(),
        OAM_DMA_TOTAL_T_CYCLES
    );
    assert_eq!(
        double_speed.timing().first_byte_delay_t_cycles(),
        OAM_DMA_FIRST_BYTE_DELAY_T_CYCLES
    );
    assert_eq!(
        double_speed.timing().cpu_bus_restriction_delay_t_cycles(),
        OAM_DMA_CPU_BUS_RESTRICTION_DELAY_T_CYCLES
    );
    assert_eq!(
        double_speed.timing().t_cycles_per_byte(),
        OAM_DMA_T_CYCLES_PER_BYTE
    );
    assert_eq!(
        normal_speed.lcd_domain_duration_dots(),
        OAM_DMA_TOTAL_T_CYCLES
    );
    assert_eq!(
        double_speed.lcd_domain_duration_dots(),
        OAM_DMA_TOTAL_T_CYCLES.div_ceil(2)
    );
}

#[test]
fn ff46_latches_cgb_oam_dma_speed_profile_only_on_cgb_family_hardware() {
    let mut cgb = DmaController::new(ConsoleModel::GameBoyColor);
    cgb.write_ff46_for_speed(0x12, CgbSpeedMode::Double);
    assert_eq!(
        cgb.current_transfer()
            .expect("CGB OAM DMA should start")
            .oam_speed_mode(),
        CgbSpeedMode::Double
    );

    let mut dmg = DmaController::new(ConsoleModel::GameBoy);
    dmg.write_ff46_for_speed(0x12, CgbSpeedMode::Double);
    assert_eq!(
        dmg.current_transfer()
            .expect("DMG OAM DMA should start")
            .oam_speed_mode(),
        CgbSpeedMode::Normal
    );
}

#[test]
fn oam_dma_source_addresses_above_dfff_follow_the_common_echo_alias_path() {
    for (source_page, first_source, last_source) in [
        (0xE0, 0xC000, 0xC09F),
        (0xFD, 0xDD00, 0xDD9F),
        (0xFE, 0xDE00, 0xDE9F),
        (0xFF, 0xDF00, 0xDF9F),
    ] {
        let transfer = DmaTransfer::oam(source_page);

        assert_eq!(
            transfer.source_address_for_byte(0),
            first_source,
            "source page {source_page:02X} should use the WRAM echo alias for the first OAM DMA byte"
        );
        assert_eq!(
            transfer.source_address_for_byte(0x9F),
            last_source,
            "source page {source_page:02X} should use the WRAM echo alias for the last OAM DMA byte"
        );
    }
}

#[test]
fn ff46_latches_the_source_page_and_builds_a_starting_oam_transfer_immediately() {
    let mut dma = DmaController::new(ConsoleModel::GameBoy);

    dma.write_ff46(0x12);

    assert_eq!(dma.read_ff46(), 0x12);
    assert_eq!(
        dma.transfer_state(),
        DmaTransferState::Starting(DmaTransferProgress::new(DmaTransfer::oam(0x12)))
    );
    assert_eq!(dma.current_transfer(), Some(DmaTransfer::oam(0x12)));
    assert_eq!(
        dma.transfer_progress(),
        Some(DmaTransferProgress::new(DmaTransfer::oam(0x12)))
    );
    assert_eq!(dma.bus_state(), DmaBusState::unrestricted());
    assert_eq!(dma.pending_restart, None);
}

#[test]
fn dma_tick_advances_starting_active_and_completed_lifecycle_over_t_cycles() {
    let mut dma = DmaController::new(ConsoleModel::GameBoy);
    let mut context = CycleContext::for_cycle(crate::scheduler::TCycle::ZERO);

    dma.write_ff46(0x12);
    for expected_elapsed_t_cycles in 1..=7 {
        let transfer_work = dma.tick_t_cycle(&mut context);

        let starting_progress = match dma.transfer_state() {
            DmaTransferState::Starting(progress) => progress,
            state => panic!(
                "expected starting progress during the post-write machine cycle, got {state:?}"
            ),
        };
        assert_eq!(
            starting_progress.elapsed_t_cycles(),
            expected_elapsed_t_cycles
        );
        assert_eq!(starting_progress.completed_bytes(), 0);
        assert!(!starting_progress.is_cpu_bus_restriction_active());
        assert_eq!(dma.bus_state(), DmaBusState::unrestricted());
        assert_eq!(transfer_work, None);
    }

    let first_byte_work = dma
        .tick_t_cycle(&mut context)
        .expect("expected first DMA byte on the first active byte cycle");
    assert_eq!(first_byte_work.byte_index(), 0);
    assert!(matches!(
        dma.transfer_state(),
        DmaTransferState::Active(progress)
            if progress.elapsed_t_cycles() == 8 && progress.is_cpu_bus_restriction_active()
    ));

    for _ in 0..639 {
        dma.tick_t_cycle(&mut context);
    }

    let final_active_progress = match dma.transfer_state() {
        DmaTransferState::Active(progress) => progress,
        state => panic!("expected final active progress before completion, got {state:?}"),
    };
    assert_eq!(final_active_progress.elapsed_t_cycles(), 647);
    assert_eq!(final_active_progress.completed_bytes(), 160);
    assert_eq!(final_active_progress.remaining_bytes(), 0);

    dma.tick_t_cycle(&mut context);

    let completed_progress = match dma.transfer_state() {
        DmaTransferState::Completed(progress) => progress,
        state => panic!("expected completed transfer after final tick, got {state:?}"),
    };
    assert_eq!(completed_progress.elapsed_t_cycles(), 648);
    assert_eq!(dma.bus_state(), DmaBusState::unrestricted());
}

#[test]
fn cgb_external_source_oam_dma_publishes_external_bus_only_cpu_policy() {
    let mut dma = DmaController::new(ConsoleModel::GameBoyColor);
    let mut context = CycleContext::for_cycle(crate::scheduler::TCycle::ZERO);

    dma.write_ff46(0x12);
    for _ in 0..8 {
        dma.tick_t_cycle(&mut context);
    }

    assert_eq!(
        dma.bus_state(),
        DmaBusState::external_bus_only_blocked(Some(DmaMemoryRegionImpact::Oam))
            .with_cpu_conflict_source_address(Some(0x1200))
    );
}

#[test]
fn cgb_wram_source_oam_dma_publishes_wram_bus_only_cpu_policy() {
    let mut dma = DmaController::new(ConsoleModel::GameBoyColor);
    let mut context = CycleContext::for_cycle(crate::scheduler::TCycle::ZERO);

    dma.write_ff46_for_speed(0xC1, CgbSpeedMode::Double);
    for _ in 0..8 {
        dma.tick_t_cycle(&mut context);
    }

    assert_eq!(
        dma.current_transfer()
            .expect("CGB OAM DMA should remain active")
            .oam_speed_mode(),
        CgbSpeedMode::Double
    );

    assert_eq!(
        dma.bus_state(),
        DmaBusState::wram_bus_blocked(Some(DmaMemoryRegionImpact::Oam))
            .with_cpu_conflict_source_address(Some(0xC100))
    );
}

#[test]
fn cgb_video_source_oam_dma_publishes_video_bus_cpu_policy() {
    let mut dma = DmaController::new(ConsoleModel::GameBoyColor);
    let mut context = CycleContext::for_cycle(crate::scheduler::TCycle::ZERO);

    dma.write_ff46(0x80);
    for _ in 0..8 {
        dma.tick_t_cycle(&mut context);
    }

    assert_eq!(
        dma.bus_state(),
        DmaBusState::video_bus_blocked(Some(DmaMemoryRegionImpact::Oam))
            .with_cpu_conflict_source_address(Some(0x8000))
    );
}

#[test]
fn cgb_edge_source_oam_dma_occupies_the_external_bus_without_driving_a_source() {
    for (source_page, first_conflict_source) in [
        (0xE0, 0xC000),
        (0xFD, 0xDD00),
        (0xFE, 0xDE00),
        (0xFF, 0xDF00),
    ] {
        let mut dma = DmaController::new(ConsoleModel::GameBoyColor);
        let mut context = CycleContext::for_cycle(crate::scheduler::TCycle::ZERO);

        dma.write_ff46(source_page);
        for _ in 0..8 {
            dma.tick_t_cycle(&mut context);
        }

        assert_eq!(
            dma.bus_state(),
            DmaBusState::external_bus_only_blocked(Some(DmaMemoryRegionImpact::Oam))
                .with_cpu_conflict_source_address(Some(first_conflict_source)),
            "CGB OAM DMA page {source_page:02X} should publish the external-bus policy"
        );
    }
}

#[test]
fn dmg_external_source_oam_dma_keeps_the_legacy_external_bus_policy() {
    let mut dma = DmaController::new(ConsoleModel::GameBoy);
    let mut context = CycleContext::for_cycle(crate::scheduler::TCycle::ZERO);

    dma.write_ff46(0x12);
    for _ in 0..8 {
        dma.tick_t_cycle(&mut context);
    }

    assert_eq!(
        dma.bus_state(),
        DmaBusState::external_bus_blocked(Some(DmaMemoryRegionImpact::Oam))
            .with_cpu_conflict_source_address(Some(0x1200))
    );
}

#[test]
fn restarting_active_oam_dma_keeps_the_current_transfer_alive_on_the_new_source_page() {
    let mut dma = DmaController::new(ConsoleModel::GameBoy);
    let mut context = CycleContext::for_cycle(crate::scheduler::TCycle::ZERO);

    dma.write_ff46(0x12);
    for _ in 0..12 {
        dma.tick_t_cycle(&mut context);
    }

    dma.write_ff46(0x34);
    assert_eq!(
        dma.pending_restart,
        Some(DmaTransferProgress::new(DmaTransfer::oam(0x34)))
    );

    let mut moved_bytes = Vec::new();
    for elapsed_t_cycles in 1..=8 {
        if let Some(work) = dma.tick_t_cycle(&mut context) {
            assert_eq!(work.transfer(), DmaTransfer::oam(0x34));
            moved_bytes.push((elapsed_t_cycles, work.byte_index()));
        }
        assert_eq!(dma.pending_restart.is_some(), elapsed_t_cycles < 8);
        assert_eq!(dma.current_transfer(), Some(DmaTransfer::oam(0x34)));
        assert_ne!(dma.bus_state(), DmaBusState::unrestricted());
    }

    // The running transfer moves one more byte, and the restarted one takes over with its first byte.
    assert_eq!(moved_bytes, [(4, 2), (8, 0)]);
}

fn tick_halted(dma: &mut DmaController, cpu_halted: bool) -> u16 {
    let cpu_clock = if cpu_halted {
        DmaCpuClock::Halted
    } else {
        DmaCpuClock::Running
    };
    (0..4)
        .filter(|_| dma.tick_t_cycle_with_cpu_clock(cpu_clock).oam.is_some())
        .count() as u16
}

#[test]
fn halt_holds_oam_dma_for_all_but_one_of_its_idle_m_cycles() {
    let mut dma = DmaController::new(ConsoleModel::GameBoy);
    dma.write_ff46(0xC1);
    for _ in 0..4 {
        tick_halted(&mut dma, false);
    }

    let halted: Vec<_> = (0..5).map(|_| tick_halted(&mut dma, true)).collect();
    let resumed: Vec<_> = (0..3).map(|_| tick_halted(&mut dma, false)).collect();

    assert_eq!(halted, [1, 1, 0, 0, 0]);
    assert_eq!(resumed, [0, 1, 1]);
    assert_eq!(dma.oam_clock_gate, OamDmaClockGate::default());
}

#[test]
fn halt_keeps_a_held_oam_dma_on_its_bus_and_a_single_idle_m_cycle_holds_nothing() {
    let mut dma = DmaController::new(ConsoleModel::GameBoy);
    dma.write_ff46(0xC1);
    for _ in 0..3 {
        tick_halted(&mut dma, false);
    }

    assert_eq!(tick_halted(&mut dma, true), 1);
    assert_eq!(tick_halted(&mut dma, false), 1);
    assert_eq!(tick_halted(&mut dma, false), 1);

    for _ in 0..1_000 {
        tick_halted(&mut dma, true);
    }
    assert!(dma.has_in_flight_transfer());
    assert_ne!(dma.bus_state(), DmaBusState::unrestricted());
}

#[test]
fn halt_catches_an_mgb_oam_dma_byte_in_the_middle_of_its_copy() {
    for (model, holds_byte) in [
        (ConsoleModel::GameBoy, false),
        (ConsoleModel::GameBoyPocket, true),
        (ConsoleModel::GameBoyLight, true),
        (ConsoleModel::GameBoyColor, false),
    ] {
        let mut dma = DmaController::new(model);
        dma.write_ff46(0xC1);
        for _ in 0..4 {
            tick_halted(&mut dma, false);
        }
        let mut moved = Vec::new();
        let mut held = Vec::new();
        for cpu_halted in [true, true, true, true, false, false, false] {
            let cpu_clock = if cpu_halted {
                DmaCpuClock::Halted
            } else {
                DmaCpuClock::Running
            };
            moved.push(
                (0..4)
                    .filter_map(|_| dma.tick_t_cycle_with_cpu_clock(cpu_clock).oam)
                    .map(|work| work.byte_index())
                    .collect::<Vec<_>>(),
            );
            held.push(dma.oam_work_held_by_halt().map(|work| work.byte_index()));
        }

        // The copy of the byte ends one M-cycle after the wake, and the total length does not change.
        let (caught, resumed) = if holds_byte {
            (vec![], vec![4])
        } else {
            (vec![4], vec![])
        };
        assert_eq!(
            moved,
            [vec![3], caught, vec![], vec![], resumed, vec![5], vec![6]],
            "{model:?}"
        );
        let held_byte = holds_byte.then_some(4);
        assert_eq!(
            held,
            [None, held_byte, held_byte, held_byte, None, None, None],
            "{model:?}"
        );
    }
}

#[test]
fn an_mgb_oam_dma_finishes_a_last_byte_that_halt_caught() {
    let mut dma = DmaController::new(ConsoleModel::GameBoyPocket);
    dma.write_ff46(0xC1);
    let before_halt: u16 = (0..159).map(|_| tick_halted(&mut dma, false)).sum();
    let halted: Vec<_> = (0..4).map(|_| tick_halted(&mut dma, true)).collect();
    let resumed: Vec<_> = (0..3).map(|_| tick_halted(&mut dma, false)).collect();

    assert_eq!(before_halt, 158);
    assert_eq!(halted, [1, 0, 0, 0]);
    assert_eq!(resumed, [1, 0, 0]);
    assert!(!dma.has_in_flight_transfer());
}

#[test]
fn halt_also_holds_a_pending_oam_dma_restart() {
    let mut dma = DmaController::new(ConsoleModel::GameBoy);
    dma.write_ff46(0xC1);
    for _ in 0..4 {
        tick_halted(&mut dma, true);
    }
    dma.write_ff46(0xC2);
    for _ in 0..10 {
        assert_eq!(tick_halted(&mut dma, true), 0);
    }

    assert_eq!(
        dma.pending_restart,
        Some(DmaTransferProgress::new(DmaTransfer::oam(0xC2)))
    );
}
#[test]
fn restarting_active_cgb_oam_dma_preserves_the_pending_restart_speed_profile() {
    let mut dma = DmaController::new(ConsoleModel::GameBoyColor);
    let mut context = CycleContext::for_cycle(crate::scheduler::TCycle::ZERO);

    dma.write_ff46_for_speed(0x12, CgbSpeedMode::Normal);
    for _ in 0..8 {
        dma.tick_t_cycle(&mut context);
    }
    assert_eq!(
        dma.current_transfer()
            .expect("initial transfer should be active")
            .oam_speed_mode(),
        CgbSpeedMode::Normal
    );

    dma.write_ff46_for_speed(0x34, CgbSpeedMode::Double);
    assert_eq!(
        dma.pending_restart
            .expect("restart should be pending")
            .transfer()
            .oam_speed_mode(),
        CgbSpeedMode::Double
    );

    for _ in 0..8 {
        dma.tick_t_cycle(&mut context);
    }

    assert_eq!(
        dma.current_transfer()
            .expect("restarted transfer should take over")
            .oam_speed_mode(),
        CgbSpeedMode::Double
    );
    assert_eq!(dma.pending_restart, None);
}

#[test]
fn dma_tick_emits_the_first_oam_byte_after_the_first_active_dma_byte_cycle_and_then_every_four_t_cycles()
 {
    let mut dma = DmaController::new(ConsoleModel::GameBoy);
    let mut context = CycleContext::for_cycle(crate::scheduler::TCycle::ZERO);

    dma.write_ff46(0x12);

    for _ in 0..7 {
        assert_eq!(dma.tick_t_cycle(&mut context), None);
    }

    let first_work = dma
        .tick_t_cycle(&mut context)
        .expect("expected first DMA byte after the visible start seam");
    assert_eq!(first_work.transfer(), DmaTransfer::oam(0x12));
    assert_eq!(first_work.byte_index(), 0);
    assert_eq!(first_work.source_address(), 0x1200);
    assert_eq!(first_work.destination_address(), 0xFE00);

    for _ in 0..3 {
        assert_eq!(dma.tick_t_cycle(&mut context), None);
    }

    let second_work = dma
        .tick_t_cycle(&mut context)
        .expect("expected second DMA byte four T-cycles later");
    assert_eq!(second_work.byte_index(), 1);
    assert_eq!(second_work.source_address(), 0x1201);
    assert_eq!(second_work.destination_address(), 0xFE01);
}

#[test]
fn transfer_progress_reports_the_oam_startup_seam_and_tail_without_losing_total_duration() {
    let transfer = DmaTransfer::oam(0x12);
    let warm_up_progress = DmaTransferProgress {
        transfer,
        elapsed_t_cycles: 4,
    };
    let first_byte_progress = DmaTransferProgress {
        transfer,
        elapsed_t_cycles: 8,
    };
    let completed_progress = DmaTransferProgress {
        transfer,
        elapsed_t_cycles: 648,
    };

    assert_eq!(warm_up_progress.first_byte_delay_remaining_t_cycles(), 4);
    assert_eq!(
        warm_up_progress.cpu_bus_restriction_delay_remaining_t_cycles(),
        4
    );
    assert_eq!(warm_up_progress.completed_bytes(), 0);
    assert_eq!(warm_up_progress.byte_phase_t_cycles(), 4);
    assert!(!warm_up_progress.is_cpu_bus_restriction_active());

    assert_eq!(first_byte_progress.first_byte_delay_remaining_t_cycles(), 0);
    assert_eq!(
        first_byte_progress.cpu_bus_restriction_delay_remaining_t_cycles(),
        0
    );
    assert_eq!(first_byte_progress.completed_bytes(), 1);
    assert_eq!(first_byte_progress.remaining_bytes(), 159);
    assert_eq!(first_byte_progress.byte_phase_t_cycles(), 0);
    assert!(first_byte_progress.is_cpu_bus_restriction_active());

    assert_eq!(completed_progress.completed_bytes(), 160);
    assert_eq!(completed_progress.remaining_bytes(), 0);
    assert_eq!(completed_progress.byte_phase_t_cycles(), 0);
}

#[test]
fn startup_state_preserves_idle_dma_while_setting_visible_ff46() {
    let mut dma = DmaController::new(ConsoleModel::GameBoy);

    dma.apply_startup_state(DmaStartupState {
        source_page_latch: 0xFF,
        vram_dma_registers: VramDmaRegisters::default(),
    });

    assert_eq!(dma.read_ff46(), 0xFF);
    assert_eq!(dma.transfer_state(), DmaTransferState::Idle);
    assert_eq!(dma.current_transfer(), None);
}

#[test]
fn dma_save_state_defaults_missing_vram_dma_fields_for_same_version_compatibility() {
    let dma = DmaController::new(ConsoleModel::GameBoyColor);
    let mut serialized = serde_json::to_value(dma.capture_save_state())
        .expect("DMA save state should serialize to JSON for compatibility checks");
    let fields = serialized
        .as_object_mut()
        .expect("DMA save state should serialize as a JSON object");
    fields.remove("vram_dma_registers");
    fields.remove("vram_dma_state");
    fields.remove("vram_dma_last_served_window");
    fields.remove("vram_dma_runtime");

    let restored: DmaSaveState = serde_json::from_value(serialized)
        .expect("missing additive VRAM-DMA fields should use defaults");

    assert_eq!(restored.vram_dma_registers, VramDmaRegisters::default());
    assert_eq!(restored.vram_dma_state, VramDmaState::default());
    assert_eq!(
        restored.vram_dma_last_served_window,
        VramDmaHBlankWindow::default()
    );
}

#[test]
fn dma_save_state_defaults_missing_oam_speed_mode_for_active_transfer_compatibility() {
    let mut dma = DmaController::new(ConsoleModel::GameBoyColor);
    dma.write_ff46_for_speed(0xC0, CgbSpeedMode::Double);

    let mut serialized = serde_json::to_value(dma.capture_save_state())
        .expect("active DMA save state should serialize to JSON for compatibility checks");
    let transfer = serialized
        .get_mut("transfer_state")
        .and_then(|state| state.get_mut("Starting"))
        .and_then(|progress| progress.get_mut("transfer"))
        .and_then(serde_json::Value::as_object_mut)
        .expect("active DMA transfer should be serialized as a struct");
    transfer.remove("oam_speed_mode");

    let restored_state: DmaSaveState = serde_json::from_value(serialized)
        .expect("missing additive OAM speed field should default to normal speed");
    let mut restored = DmaController::new(ConsoleModel::GameBoyColor);
    restored.restore_save_state(&restored_state);

    assert_eq!(
        restored
            .current_transfer()
            .expect("restored transfer should remain active")
            .oam_speed_mode(),
        CgbSpeedMode::Normal
    );
}

#[test]
fn dma_transfer_contract_can_model_a_future_hblank_block_transfer_shape() {
    let transfer = DmaTransfer::from_spec(DmaTransferSpec {
        kind: DmaTransferKind::Hdma,
        source_start: 0x1230,
        destination_start: 0x8010,
        total_bytes: 0x40,
        block_size: 0x10,
        family: DmaTransferFamily::BlockWindowed,
        timing: DmaTransferTiming {
            total_t_cycles: 0x40,
            first_byte_delay_t_cycles: 1,
            cpu_bus_restriction_delay_t_cycles: 1,
            t_cycles_per_byte: 1,
        },
        oam_speed_mode: CgbSpeedMode::Normal,
        cpu_impact_policy: DmaCpuImpactPolicy::CpuStalledPerBlock,
        memory_region_impact: DmaMemoryRegionImpact::Vram,
        advance_condition: DmaAdvanceCondition::HBlank,
    });
    let progress = DmaTransferProgress {
        transfer,
        elapsed_t_cycles: 0x20,
    };

    assert_eq!(transfer.kind(), DmaTransferKind::Hdma);
    assert_eq!(transfer.family(), DmaTransferFamily::BlockWindowed);
    assert_eq!(transfer.block_size(), 0x10);
    assert_eq!(transfer.total_blocks(), 4);
    assert_eq!(transfer.advance_condition(), DmaAdvanceCondition::HBlank);
    assert_eq!(
        transfer.cpu_impact_policy(),
        DmaCpuImpactPolicy::CpuStalledPerBlock
    );
    assert_eq!(transfer.memory_region_impact(), DmaMemoryRegionImpact::Vram);
    assert_eq!(progress.completed_bytes(), 0x20);
    assert_eq!(progress.completed_blocks(), 2);
    assert_eq!(progress.remaining_blocks(), 2);
}
