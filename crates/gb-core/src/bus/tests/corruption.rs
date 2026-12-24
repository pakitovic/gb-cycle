use super::*;

#[test]
fn route_cpu_address_event_turns_mode2_oam_reads_into_corruption_events() {
    let mut bus = Bus::new(ConsoleModel::GameBoy);
    let mut ppu = prepare_mode2_ppu_at_row(ConsoleModel::GameBoy, 1);
    seed_oam_corruption_rows(bus.oam.bytes_mut());

    let state = BusArbitrationState::default().with_ppu(ppu.bus_state());
    bus.route_cpu_address_event(
        CpuAddressEvent {
            kind: CpuAddressEventKind::Read,
            access_address: Some(0xFE20),
            idu_address: None,
            update_direction: None,
        },
        &state,
        &mut ppu,
    );

    let expected_first = 0x1357_u16 | (0x0F0F & 0xAAAA);
    assert_eq!(read_oam_word_bytes(bus.oam.bytes(), 0, 0), expected_first);
    assert_eq!(read_oam_word_bytes(bus.oam.bytes(), 1, 0), expected_first);
    assert_eq!(read_oam_word_bytes(bus.oam.bytes(), 1, 1), 0x2468);
    assert_eq!(read_oam_word_bytes(bus.oam.bytes(), 1, 2), 0xAAAA);
    assert_eq!(read_oam_word_bytes(bus.oam.bytes(), 1, 3), 0xBBBB);
}

#[test]
fn route_cpu_address_event_uses_the_unusable_mode2_read_path_for_corruption() {
    let mut bus = Bus::new(ConsoleModel::GameBoy);
    let mut ppu = prepare_mode2_ppu_at_row(ConsoleModel::GameBoy, 1);
    seed_oam_corruption_rows(bus.oam.bytes_mut());

    let state = BusArbitrationState::default().with_ppu(ppu.bus_state());
    bus.route_cpu_address_event(
        CpuAddressEvent {
            kind: CpuAddressEventKind::Read,
            access_address: Some(0xFEA0),
            idu_address: None,
            update_direction: None,
        },
        &state,
        &mut ppu,
    );

    let expected_first = 0x1357_u16 | (0x0F0F & 0xAAAA);
    assert_eq!(read_oam_word_bytes(bus.oam.bytes(), 0, 0), expected_first);
    assert_eq!(read_oam_word_bytes(bus.oam.bytes(), 1, 0), expected_first);
    assert_eq!(read_oam_word_bytes(bus.oam.bytes(), 1, 1), 0x2468);
}

#[test]
fn route_cpu_address_event_uses_the_unusable_mode2_write_path_for_corruption() {
    let mut bus = Bus::new(ConsoleModel::GameBoy);
    let mut ppu = prepare_mode2_ppu_at_row(ConsoleModel::GameBoy, 1);
    seed_oam_corruption_rows(bus.oam.bytes_mut());

    let state = BusArbitrationState::default().with_ppu(ppu.bus_state());
    bus.route_cpu_address_event(
        CpuAddressEvent {
            kind: CpuAddressEventKind::Write,
            access_address: Some(0xFEA0),
            idu_address: None,
            update_direction: None,
        },
        &state,
        &mut ppu,
    );

    let expected_first = ((0x0F0F_u16 ^ 0xAAAA) & (0x1357 ^ 0xAAAA)) ^ 0xAAAA;
    assert_eq!(read_oam_word_bytes(bus.oam.bytes(), 1, 0), expected_first);
    assert_eq!(read_oam_word_bytes(bus.oam.bytes(), 1, 1), 0x2468);
    assert_eq!(read_oam_word_bytes(bus.oam.bytes(), 1, 2), 0xAAAA);
    assert_eq!(read_oam_word_bytes(bus.oam.bytes(), 1, 3), 0xBBBB);
}

#[test]
fn route_cpu_address_event_uses_pure_idu_activity_in_fe_range() {
    let mut bus = Bus::new(ConsoleModel::GameBoy);
    let mut ppu = prepare_mode2_ppu_at_row(ConsoleModel::GameBoy, 2);
    seed_oam_corruption_rows(bus.oam.bytes_mut());

    let state = BusArbitrationState::default().with_ppu(ppu.bus_state());
    bus.route_cpu_address_event(
        CpuAddressEvent {
            kind: CpuAddressEventKind::IncDec,
            access_address: None,
            idu_address: Some(0xFE11),
            update_direction: Some(CpuAddressUpdateDirection::Increment),
        },
        &state,
        &mut ppu,
    );

    let expected_first = ((0x5555_u16 ^ 0x2222) & (0x0F0F ^ 0x2222)) ^ 0x2222;
    assert_eq!(read_oam_word_bytes(bus.oam.bytes(), 2, 0), expected_first);
    assert_eq!(read_oam_word_bytes(bus.oam.bytes(), 2, 1), 0x1111);
    assert_eq!(read_oam_word_bytes(bus.oam.bytes(), 2, 2), 0x2222);
    assert_eq!(read_oam_word_bytes(bus.oam.bytes(), 2, 3), 0x3333);
}

#[test]
fn route_cpu_address_event_keeps_the_last_mode2_row_corruptible_for_pure_idu_activity() {
    let mut bus = Bus::new(ConsoleModel::GameBoy);
    let mut ppu = prepare_mode2_ppu_at_row(ConsoleModel::GameBoy, 19);
    write_oam_word_bytes(bus.oam.bytes_mut(), 18, 0, 0x1234);
    write_oam_word_bytes(bus.oam.bytes_mut(), 18, 1, 0x1111);
    write_oam_word_bytes(bus.oam.bytes_mut(), 18, 2, 0x00FF);
    write_oam_word_bytes(bus.oam.bytes_mut(), 18, 3, 0x2222);
    write_oam_word_bytes(bus.oam.bytes_mut(), 19, 0, 0x0F0F);
    write_oam_word_bytes(bus.oam.bytes_mut(), 19, 1, 0xAAAA);
    write_oam_word_bytes(bus.oam.bytes_mut(), 19, 2, 0xBBBB);
    write_oam_word_bytes(bus.oam.bytes_mut(), 19, 3, 0xCCCC);

    let state = BusArbitrationState::default().with_ppu(ppu.bus_state());
    assert_eq!(state.ppu.mode(), PpuAccessMode::Drawing);
    assert_eq!(ppu.snapshot().current_oam_scan_row, Some(19));

    bus.route_cpu_address_event(
        CpuAddressEvent {
            kind: CpuAddressEventKind::IncDec,
            access_address: None,
            idu_address: Some(0xFE99),
            update_direction: Some(CpuAddressUpdateDirection::Increment),
        },
        &state,
        &mut ppu,
    );

    let expected_first = ((0x0F0F_u16 ^ 0x00FF) & (0x1234 ^ 0x00FF)) ^ 0x00FF;
    assert_eq!(read_oam_word_bytes(bus.oam.bytes(), 19, 0), expected_first);
    assert_eq!(read_oam_word_bytes(bus.oam.bytes(), 19, 1), 0x1111);
    assert_eq!(read_oam_word_bytes(bus.oam.bytes(), 19, 2), 0x00FF);
    assert_eq!(read_oam_word_bytes(bus.oam.bytes(), 19, 3), 0x2222);
}

fn oam_access(kind: CpuAddressEventKind, address: u16) -> CpuAddressEvent {
    CpuAddressEvent {
        kind,
        access_address: Some(address),
        idu_address: None,
        update_direction: None,
    }
}

fn write_oam_row_words(oam_bytes: &mut [u8], row: u8, words: [u16; 4]) {
    for (word_index, word) in words.into_iter().enumerate() {
        write_oam_word_bytes(oam_bytes, row, word_index, word);
    }
}

fn read_oam_row_words(oam_bytes: &[u8], row: u8) -> [u16; 4] {
    std::array::from_fn(|word_index| read_oam_word_bytes(oam_bytes, row, word_index))
}

#[test]
fn plain_oam_accesses_corrupt_the_last_scanned_row() {
    for (kind, expected_previous, expected_first) in [
        (CpuAddressEventKind::Read, 0x123F, 0x123F),
        (CpuAddressEventKind::Write, 0x1234, 0x023F),
    ] {
        let mut bus = Bus::new(ConsoleModel::GameBoy);
        let mut ppu = prepare_mode2_ppu_at_row(ConsoleModel::GameBoy, 19);
        write_oam_row_words(bus.oam.bytes_mut(), 18, [0x1234, 0x1111, 0x00FF, 0x2222]);
        write_oam_row_words(bus.oam.bytes_mut(), 19, [0x0F0F, 0xAAAA, 0xBBBB, 0xCCCC]);

        let state = BusArbitrationState::default().with_ppu(ppu.bus_state());
        assert_eq!(state.ppu.mode(), PpuAccessMode::Drawing);
        bus.route_cpu_address_event(oam_access(kind, 0xFE20), &state, &mut ppu);

        assert_eq!(
            read_oam_word_bytes(bus.oam.bytes(), 18, 0),
            expected_previous
        );
        assert_eq!(
            read_oam_row_words(bus.oam.bytes(), 19),
            [expected_first, 0x1111, 0x00FF, 0x2222]
        );
        assert_eq!(read_oam_row_words(bus.oam.bytes(), 4), [0; 4]);
    }
}

#[test]
fn oam_read_during_the_row_0_scan_copies_the_addressed_row() {
    let mut bus = Bus::new(ConsoleModel::GameBoy);
    let mut ppu = prepare_mode2_ppu_at_row(ConsoleModel::GameBoy, 0);
    seed_oam_corruption_rows(bus.oam.bytes_mut());

    let state = BusArbitrationState::default().with_ppu(ppu.bus_state());
    bus.route_cpu_address_event(
        oam_access(CpuAddressEventKind::Read, 0xFEA4),
        &state,
        &mut ppu,
    );
    assert_eq!(read_oam_word_bytes(bus.oam.bytes(), 0, 0), 0x1357);

    bus.route_cpu_address_event(
        oam_access(CpuAddressEventKind::Read, 0xFE0D),
        &state,
        &mut ppu,
    );

    let expected = [0x0F0F | (0x1357 & 0x2222), 0x1111, 0x2222, 0x3333];
    assert_eq!(read_oam_row_words(bus.oam.bytes(), 0), expected);
    assert_eq!(read_oam_row_words(bus.oam.bytes(), 1), expected);
}

const SCAN_END_LAST_ROW: [u16; 4] = [0x1E0F, 0x0013, 0x0F55, 0x0113];
const SCAN_END_ADDRESSED_ROW: [u16; 4] = [0x87CC, 0x0008, 0x0FAA, 0x0108];

fn prepare_scan_end(dots_after_scan: u64) -> (Bus, Ppu, BusArbitrationState) {
    let mut bus = Bus::new(ConsoleModel::GameBoy);
    let mut ppu = prepare_line_start_ppu(1);
    for t_cycle in 0..80 + dots_after_scan {
        tick_ppu(&mut ppu, t_cycle);
    }
    write_oam_row_words(bus.oam.bytes_mut(), 19, SCAN_END_LAST_ROW);
    write_oam_row_words(bus.oam.bytes_mut(), 8, SCAN_END_ADDRESSED_ROW);

    let state = BusArbitrationState::default().with_ppu(ppu.bus_state());
    assert_eq!(state.ppu.mode(), PpuAccessMode::Drawing);
    assert_eq!(ppu.snapshot().current_oam_scan_row, None);
    (bus, ppu, state)
}

#[test]
fn oam_read_as_the_scan_ends_mixes_the_last_row_with_the_addressed_row() {
    // Each word of the last row mixes with the word that the scan read last, `0x0F55`.
    for (address, corrupted_word, corrupted) in [
        (0xFE40, 0, 0x0F4D),
        (0xFE41, 0, 0x0F4D),
        (0xFE42, 1, 0x0011),
        (0xFE45, 2, 0x0F55),
        (0xFE47, 3, 0x0757),
    ] {
        let (mut bus, mut ppu, state) = prepare_scan_end(0);
        bus.route_cpu_address_event(
            oam_access(CpuAddressEventKind::Read, address),
            &state,
            &mut ppu,
        );

        let mut expected = SCAN_END_LAST_ROW;
        expected[corrupted_word] = corrupted;
        assert_eq!(
            read_oam_row_words(bus.oam.bytes(), 19),
            expected,
            "last row after a read from {address:04X}"
        );
        assert_eq!(
            read_oam_row_words(bus.oam.bytes(), 8),
            expected,
            "addressed row after a read from {address:04X}"
        );
    }
}

#[test]
fn accepted_oam_write_as_the_scan_ends_copies_the_last_row_around_the_written_byte() {
    // DocBoy `oam_bug_ld_hl_a_round23_fe40` to `_fe47`, which write `00`.
    for (address, value, expected) in [
        (0xFE40, 0x00, [0x0F00, 0x0013, 0x0F55, 0x0113]),
        (0xFE41, 0x00, [0x004D, 0x0013, 0x0F55, 0x0113]),
        (0xFE42, 0x00, [0x1E0F, 0x0000, 0x0F55, 0x0113]),
        (0xFE43, 0x00, [0x1E0F, 0x0011, 0x0F55, 0x0113]),
        (0xFE44, 0x00, [0x1E0F, 0x0013, 0x0F00, 0x0113]),
        (0xFE45, 0x00, [0x1E0F, 0x0013, 0x0055, 0x0113]),
        (0xFE46, 0x00, [0x1E0F, 0x0013, 0x0F11, 0x0100]),
        (0xFE47, 0x00, [0x1E0F, 0x0013, 0x0F11, 0x0011]),
    ] {
        let (mut bus, mut ppu, state) = prepare_scan_end(0);
        bus.oam.bytes_mut()[usize::from(address & 0x00FF_u16)] = value;
        bus.route_cpu_address_event(
            oam_access(CpuAddressEventKind::Write, address),
            &state,
            &mut ppu,
        );

        assert_eq!(
            read_oam_row_words(bus.oam.bytes(), 8),
            expected,
            "written row after a write to {address:04X}"
        );
        assert_eq!(read_oam_row_words(bus.oam.bytes(), 19), SCAN_END_LAST_ROW);
    }
}

#[test]
fn scan_end_corruption_needs_an_oam_access_right_after_the_scan() {
    let idu_only = CpuAddressEvent {
        kind: CpuAddressEventKind::IncDec,
        access_address: None,
        idu_address: Some(0xFE41),
        update_direction: Some(CpuAddressUpdateDirection::Increment),
    };
    for (dots_after_scan, event) in [
        (0, idu_only),
        (0, oam_access(CpuAddressEventKind::Read, 0xFEA0)),
        (4, oam_access(CpuAddressEventKind::Read, 0xFE40)),
        (4, oam_access(CpuAddressEventKind::Write, 0xFE40)),
    ] {
        let (mut bus, mut ppu, state) = prepare_scan_end(dots_after_scan);
        let before = bus.oam.clone();
        bus.route_cpu_address_event(event, &state, &mut ppu);
        assert_eq!(bus.oam, before, "{event:?} {dots_after_scan} dots later");
    }
}

#[test]
fn route_cpu_address_event_uses_write_with_incdec_when_the_idu_edge_reaches_oam() {
    let mut bus = Bus::new(ConsoleModel::GameBoy);
    let mut ppu = prepare_mode2_ppu_at_row(ConsoleModel::GameBoy, 2);
    seed_oam_corruption_rows(bus.oam.bytes_mut());

    let state = BusArbitrationState::default().with_ppu(ppu.bus_state());
    bus.route_cpu_address_event(
        CpuAddressEvent {
            kind: CpuAddressEventKind::WriteWithIncDec,
            access_address: Some(0xFDFF),
            idu_address: Some(0xFDFF),
            update_direction: Some(CpuAddressUpdateDirection::Decrement),
        },
        &state,
        &mut ppu,
    );

    let expected_first = ((0x5555_u16 ^ 0x2222) & (0x0F0F ^ 0x2222)) ^ 0x2222;
    assert_eq!(read_oam_word_bytes(bus.oam.bytes(), 2, 0), expected_first);
    assert_eq!(read_oam_word_bytes(bus.oam.bytes(), 2, 1), 0x1111);
    assert_eq!(read_oam_word_bytes(bus.oam.bytes(), 2, 2), 0x2222);
    assert_eq!(read_oam_word_bytes(bus.oam.bytes(), 2, 3), 0x3333);
}

#[test]
fn route_cpu_address_event_does_not_turn_mode3_oam_blocking_into_corruption() {
    let mut bus = Bus::new(ConsoleModel::GameBoy);
    let mut ppu = prepare_mode3_ppu(ConsoleModel::GameBoy);
    seed_oam_corruption_rows(bus.oam.bytes_mut());
    let before = bus.oam.clone();

    let state = BusArbitrationState::default().with_ppu(ppu.bus_state());
    bus.route_cpu_address_event(
        CpuAddressEvent {
            kind: CpuAddressEventKind::Read,
            access_address: Some(0xFE20),
            idu_address: None,
            update_direction: None,
        },
        &state,
        &mut ppu,
    );

    assert_eq!(bus.oam, before);
}

#[test]
fn route_cpu_address_event_does_not_turn_dma_video_bus_unusable_reads_into_corruption() {
    let mut bus = Bus::new(ConsoleModel::GameBoy);
    let mut ppu = Ppu::new(ConsoleModel::GameBoy);
    seed_oam_corruption_rows(bus.oam.bytes_mut());
    let before = bus.oam.clone();

    let state = BusArbitrationState::default().with_dma(DmaBusState::video_bus_blocked(Some(
        DmaMemoryRegionImpact::Oam,
    )));
    bus.route_cpu_address_event(
        CpuAddressEvent {
            kind: CpuAddressEventKind::Read,
            access_address: Some(0xFEA0),
            idu_address: None,
            update_direction: None,
        },
        &state,
        &mut ppu,
    );

    assert_eq!(bus.oam, before);
}

#[test]
fn accepted_oam_write_on_the_first_dot_of_a_line_corrupts_row_0() {
    let mut bus = Bus::new(ConsoleModel::GameBoy);
    let mut ppu = prepare_line_start_ppu(1);
    seed_oam_corruption_rows(bus.oam.bytes_mut());

    let state = BusArbitrationState::default().with_ppu(ppu.bus_state());
    let write = |address| CpuAddressEvent {
        kind: CpuAddressEventKind::Write,
        access_address: Some(address),
        idu_address: None,
        update_direction: None,
    };

    bus.route_cpu_address_event(write(0xFEA0), &state, &mut ppu);
    assert_eq!(read_oam_word_bytes(bus.oam.bytes(), 0, 0), 0x1357);

    bus.route_cpu_address_event(write(0xFE0C), &state, &mut ppu);

    let expected_first = ((0x1357_u16 ^ 0x2222) & (0x0F0F ^ 0x2222)) ^ 0x2222;
    assert_eq!(read_oam_word_bytes(bus.oam.bytes(), 0, 0), expected_first);
    assert_eq!(read_oam_word_bytes(bus.oam.bytes(), 0, 1), 0x1111);
    assert_eq!(read_oam_word_bytes(bus.oam.bytes(), 0, 2), 0x2222);
    assert_eq!(read_oam_word_bytes(bus.oam.bytes(), 0, 3), 0x3333);
    assert_eq!(read_oam_word_bytes(bus.oam.bytes(), 1, 0), 0x0F0F);
}

#[test]
fn blocked_oam_write_during_the_row_0_scan_leaves_row_0_intact() {
    let mut bus = Bus::new(ConsoleModel::GameBoy);
    let mut ppu = prepare_line_start_ppu(1);
    for t_cycle in 0..2 {
        tick_ppu(&mut ppu, t_cycle);
    }
    assert_eq!(ppu.snapshot().current_oam_scan_row, Some(0));
    seed_oam_corruption_rows(bus.oam.bytes_mut());

    let state = BusArbitrationState::default().with_ppu(ppu.bus_state());
    bus.route_cpu_address_event(
        CpuAddressEvent {
            kind: CpuAddressEventKind::Write,
            access_address: Some(0xFE0C),
            idu_address: None,
            update_direction: None,
        },
        &state,
        &mut ppu,
    );

    assert_eq!(read_oam_word_bytes(bus.oam.bytes(), 0, 0), 0x1357);
    assert_eq!(read_oam_word_bytes(bus.oam.bytes(), 0, 1), 0x2468);
}
