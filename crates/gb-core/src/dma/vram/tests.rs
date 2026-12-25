use super::*;
use crate::bus::{DmaBusState, DmaMemoryRegionImpact};
use crate::dma::{DmaCpuClock, DmaSaveState};
use crate::model::ConsoleModel;

const HBLANK_LINE_0: VramDmaHBlankWindow = VramDmaHBlankWindow::VisibleHBlank { ly: 0 };
const HBLANK_LINE_1: VramDmaHBlankWindow = VramDmaHBlankWindow::VisibleHBlank { ly: 1 };

fn vram_dma(source: u16, destination: u16) -> DmaController {
    let mut dma = DmaController::new(ConsoleModel::GameBoyColor);
    let [source_high, source_low] = source.to_be_bytes();
    let [destination_high, destination_low] = destination.to_be_bytes();
    dma.write_hdma1(source_high);
    dma.write_hdma2(source_low);
    dma.write_hdma3(destination_high);
    dma.write_hdma4(destination_low);
    dma
}

fn observe(dma: &mut DmaController, window: VramDmaHBlankWindow, t_cycles: u8) {
    for _ in 0..t_cycles {
        dma.observe_hblank_window(window);
    }
}

/// Ticks until the burst ends. Returns its length and the elapsed T-cycle of every byte.
fn run_burst(dma: &mut DmaController) -> (u16, Vec<(u16, VramDmaWork)>) {
    let mut elapsed = 0;
    let mut work = Vec::new();
    while dma.vram_dma_burst_active() {
        elapsed += 1;
        if let Some(byte) = dma.tick_t_cycle_with_cpu_clock(DmaCpuClock::Running).vram {
            work.push((elapsed, byte));
        }
    }
    (elapsed, work)
}

fn run_requested_burst(dma: &mut DmaController) -> (u16, Vec<(u16, VramDmaWork)>) {
    assert!(dma.vram_dma_requested());
    dma.begin_vram_dma_burst(CgbSpeedMode::Normal, None, VramDmaBurstStart::OpcodeFetch);
    run_burst(dma)
}

#[test]
fn hdma1_4_ignore_the_low_nibbles_and_reach_vram_through_thirteen_bits() {
    let dma = vram_dma(0x123F, 0xE14F);

    assert_eq!(dma.vram_dma_registers().source_start(), 0x1230);
    assert_eq!(dma.vram_dma_registers().destination_start(), 0x8140);
}

#[test]
fn a_general_purpose_write_only_requests_the_burst() {
    let mut dma = vram_dma(0xC120, 0x0800);

    dma.write_hdma5(0x01);

    assert!(dma.vram_dma_requested());
    assert!(!dma.cpu_stall_active());
    assert_eq!(dma.bus_state(), DmaBusState::unrestricted());
}

#[test]
fn a_burst_copies_every_block_and_then_returns_the_bus_four_t_cycles_later() {
    for (speed_mode, t_cycles_per_byte) in [(CgbSpeedMode::Normal, 2), (CgbSpeedMode::Double, 4)] {
        let mut dma = vram_dma(0xC120, 0x0800);
        dma.write_hdma5(0x01);

        dma.begin_vram_dma_burst(speed_mode, None, VramDmaBurstStart::OpcodeFetch);
        assert!(dma.cpu_stall_active());
        assert_eq!(
            dma.bus_state(),
            DmaBusState::video_bus_blocked(Some(DmaMemoryRegionImpact::Vram))
        );
        let (t_cycles, work) = run_burst(&mut dma);

        assert_eq!(t_cycles, 0x20 * t_cycles_per_byte + 4);
        for (index, (elapsed, byte)) in (0u16..).zip(&work) {
            assert_eq!(*elapsed, (index + 1) * t_cycles_per_byte);
            assert_eq!(byte.source_address(), 0xC120 + index);
            assert_eq!(byte.destination_address(), 0x8800 + index);
        }
        assert_eq!(work.len(), 0x20);
        assert_eq!(dma.vram_dma_registers().source_start(), 0xC140);
        assert_eq!(dma.vram_dma_registers().destination_start(), 0x8820);
        assert_eq!(dma.read_hdma5(), 0xFF);
        assert!(!dma.cpu_stall_active());
    }
}

#[test]
fn a_block_held_since_sleep_copies_after_the_wake_m_cycle() {
    let mut dma = vram_dma(0xC120, 0x0800);
    dma.write_hdma5(0x00);
    dma.begin_vram_dma_burst(
        CgbSpeedMode::Normal,
        None,
        VramDmaBurstStart::HeldSinceSleep,
    );

    let (t_cycles, work) = run_burst(&mut dma);

    assert_eq!(t_cycles, 36);
    assert_eq!(work[0].0, 6);
    assert_eq!(work[15].0, 36);
}

#[test]
fn each_hblank_requests_one_block() {
    let mut dma = vram_dma(0xC120, 0x0800);
    dma.write_hdma5(0x81);

    observe(&mut dma, HBLANK_LINE_0, 4);
    let (_, first) = run_requested_burst(&mut dma);
    assert_eq!(first.len(), 0x10);
    assert_eq!(dma.read_hdma5(), 0x00);

    observe(&mut dma, HBLANK_LINE_0, 64);
    assert!(!dma.vram_dma_requested());

    observe(&mut dma, VramDmaHBlankWindow::None, 1);
    observe(&mut dma, HBLANK_LINE_1, 1);
    let (_, second) = run_requested_burst(&mut dma);
    assert_eq!(second[0].1.source_address(), 0xC130);
    assert_eq!(dma.read_hdma5(), 0xFF);
}

#[test]
fn enabling_hblank_dma_checks_the_window_four_t_cycles_later() {
    let mut dma = vram_dma(0xC120, 0x0800);
    dma.write_hdma5(0x80);

    observe(&mut dma, HBLANK_LINE_0, 3);
    assert!(!dma.vram_dma_requested());
    observe(&mut dma, HBLANK_LINE_0, 1);
    assert!(dma.vram_dma_requested());

    // An HBlank that closes before the check requests nothing.
    let mut late = vram_dma(0xC120, 0x0800);
    late.write_hdma5(0x80);
    observe(&mut late, HBLANK_LINE_0, 3);
    observe(&mut late, VramDmaHBlankWindow::None, 8);
    assert!(!late.vram_dma_requested());
}

#[test]
fn an_hblank_that_opens_during_the_copy_requests_nothing() {
    for (elapsed, requested) in [(16, false), (32, false), (33, true)] {
        let mut dma = vram_dma(0xC120, 0x0800);
        dma.write_hdma5(0x81);
        observe(&mut dma, HBLANK_LINE_0, 4);
        dma.begin_vram_dma_burst(CgbSpeedMode::Normal, None, VramDmaBurstStart::OpcodeFetch);
        for t_cycle in 1..=36 {
            dma.tick_t_cycle_with_cpu_clock(DmaCpuClock::Running);
            let window = if t_cycle < elapsed {
                VramDmaHBlankWindow::None
            } else {
                HBLANK_LINE_1
            };
            dma.observe_hblank_window(window);
        }

        assert_eq!(dma.vram_dma_requested(), requested, "opened at {elapsed}");
    }
}

#[test]
fn the_window_follows_mode_0_into_the_first_dot_of_the_next_line_only_at_normal_speed() {
    let hblank = PpuBusState::lcd_enabled(PpuAccessMode::HBlank);
    let oam_scan = PpuBusState::lcd_enabled(PpuAccessMode::OamScan);
    let at_dot = |ppu, ly, line_dot, speed_mode| {
        VramDmaHBlankWindow::at_dot(ppu, ly, line_dot, 256, speed_mode, false)
    };

    for (speed_mode, open_dot, next_line_start) in [
        (CgbSpeedMode::Normal, 259, HBLANK_LINE_0),
        (CgbSpeedMode::Double, 258, VramDmaHBlankWindow::None),
    ] {
        assert_eq!(
            at_dot(hblank, 0, open_dot - 1, speed_mode),
            VramDmaHBlankWindow::None
        );
        assert_eq!(at_dot(hblank, 0, open_dot, speed_mode), HBLANK_LINE_0);
        assert_eq!(at_dot(oam_scan, 0, 455, speed_mode), HBLANK_LINE_0);
        assert_eq!(at_dot(oam_scan, 1, 0, speed_mode), next_line_start);
        assert_eq!(
            at_dot(oam_scan, 1, 1, speed_mode),
            VramDmaHBlankWindow::None
        );
        assert_eq!(
            at_dot(hblank, 144, 300, speed_mode),
            VramDmaHBlankWindow::None
        );
    }
    assert_eq!(
        at_dot(PpuBusState::lcd_disabled(), 0, 0, CgbSpeedMode::Normal),
        VramDmaHBlankWindow::LcdDisabled
    );
}

#[test]
fn the_window_of_a_disabled_lcd_lasts_until_the_first_mode_3() {
    let hblank = PpuBusState::lcd_enabled(PpuAccessMode::HBlank);
    let drawing = PpuBusState::lcd_enabled(PpuAccessMode::Drawing);

    for (speed_mode, open_dot) in [(CgbSpeedMode::Normal, 259), (CgbSpeedMode::Double, 258)] {
        let at_dot =
            |ppu, line_dot| VramDmaHBlankWindow::at_dot(ppu, 0, line_dot, 256, speed_mode, true);

        assert_eq!(at_dot(hblank, 0), VramDmaHBlankWindow::LcdDisabled);
        assert_eq!(at_dot(hblank, 76), VramDmaHBlankWindow::LcdDisabled);
        assert_eq!(at_dot(drawing, 80), VramDmaHBlankWindow::None);
        assert_eq!(at_dot(drawing, 255), VramDmaHBlankWindow::None);
        // The real HBlank of the line keeps its opening delay.
        assert_eq!(at_dot(hblank, 256), VramDmaHBlankWindow::None);
        assert_eq!(at_dot(hblank, open_dot - 1), VramDmaHBlankWindow::None);
        assert_eq!(at_dot(hblank, open_dot), HBLANK_LINE_0);
    }
}

#[test]
fn disabling_the_lcd_requests_a_block_only_outside_an_hblank() {
    for (previous, requested) in [(VramDmaHBlankWindow::None, true), (HBLANK_LINE_0, false)] {
        let mut dma = vram_dma(0xC120, 0x0800);
        dma.write_hdma5(0x83);
        observe(&mut dma, HBLANK_LINE_0, 4);
        run_requested_burst(&mut dma);
        observe(&mut dma, previous, 1);

        observe(&mut dma, VramDmaHBlankWindow::LcdDisabled, 1);

        assert_eq!(dma.vram_dma_requested(), requested, "after {previous:?}");
    }
}

#[test]
fn stopping_hblank_dma_reads_back_the_written_length_and_keeps_a_requested_block() {
    let mut dma = vram_dma(0xC120, 0x0800);
    dma.write_hdma5(0x86);
    observe(&mut dma, HBLANK_LINE_0, 4);

    dma.write_hdma5(0x15);

    assert_eq!(dma.read_hdma5(), 0x95);
    let (_, work) = run_requested_burst(&mut dma);
    assert_eq!(work.len(), 0x10);
    assert_eq!(dma.read_hdma5(), 0x94);

    observe(&mut dma, VramDmaHBlankWindow::None, 1);
    observe(&mut dma, HBLANK_LINE_1, 1);
    assert!(!dma.vram_dma_requested());
}

#[test]
fn writes_during_hblank_dma_change_the_live_counters() {
    let mut dma = vram_dma(0xC120, 0x0800);
    dma.write_hdma5(0x81);

    dma.write_hdma1(0xD4);
    dma.write_hdma4(0x40);
    dma.write_hdma5(0x87);

    assert_eq!(dma.read_hdma5(), 0x07);
    observe(&mut dma, HBLANK_LINE_0, 4);
    let (_, work) = run_requested_burst(&mut dma);
    assert_eq!(work[0].1.source_address(), 0xD420);
    assert_eq!(work[0].1.destination_address(), 0x8840);
    assert_eq!(dma.read_hdma5(), 0x06);
}

#[test]
fn the_destination_wraps_in_vram_until_its_counter_overflows() {
    let mut wrapped = vram_dma(0xC000, 0x9FF0);
    wrapped.write_hdma5(0x01);
    let (_, work) = run_requested_burst(&mut wrapped);
    assert_eq!(work[0x0F].1.destination_address(), 0x9FFF);
    assert_eq!(work[0x10].1.destination_address(), 0x8000);
    assert_eq!(wrapped.read_hdma5(), 0xFF);

    let mut overflowed = vram_dma(0xC000, 0xFFF0);
    overflowed.write_hdma5(0x03);
    let (_, work) = run_requested_burst(&mut overflowed);
    assert_eq!(work.len(), 0x10);
    assert_eq!(overflowed.read_hdma5(), 0x82);
}

#[test]
fn an_undriven_source_returns_the_last_rom_byte_until_it_decays() {
    for (speed_mode, lingering_bytes) in [(CgbSpeedMode::Normal, 2), (CgbSpeedMode::Double, 3)] {
        for source in [0x8000, 0xE000] {
            let mut dma = vram_dma(source, 0x0800);
            dma.write_hdma5(0x00);
            dma.begin_vram_dma_burst(speed_mode, Some(0x3C), VramDmaBurstStart::OpcodeFetch);

            let (_, work) = run_burst(&mut dma);

            let values: Vec<_> = work
                .iter()
                .map(|(_, byte)| byte.undriven_source_value())
                .collect();
            let mut expected = [Some(0xFF); 0x10];
            expected[..lingering_bytes].fill(Some(0x3C));
            assert_eq!(values, expected);
        }
    }
}

#[test]
fn a_sleeping_cpu_hides_hblank_edges_and_gets_one_block_on_wake() {
    for (entered_inside, wakes_inside, requested) in [
        (false, true, true),
        (false, false, false),
        (true, true, false),
    ] {
        let mut dma = vram_dma(0xC120, 0x0800);
        dma.write_hdma5(0x83);
        observe(&mut dma, VramDmaHBlankWindow::None, 4);
        if entered_inside {
            observe(&mut dma, HBLANK_LINE_0, 1);
            run_requested_burst(&mut dma);
        }

        assert!(!dma.enter_cpu_sleep());
        observe(&mut dma, VramDmaHBlankWindow::None, 1);
        observe(&mut dma, HBLANK_LINE_1, 1);
        assert!(!dma.vram_dma_requested());
        if !wakes_inside {
            observe(&mut dma, VramDmaHBlankWindow::None, 1);
        }
        dma.leave_cpu_sleep();

        assert_eq!(dma.vram_dma_requested(), requested);
    }
}

#[test]
fn a_request_that_arrives_with_the_sleep_is_held_until_the_wake() {
    let mut dma = vram_dma(0xC120, 0x0800);
    dma.write_hdma5(0x81);
    observe(&mut dma, HBLANK_LINE_0, 4);

    assert!(dma.enter_cpu_sleep());
    assert!(!dma.vram_dma_requested());
    assert!(dma.cpu_sleep_holds_request());

    dma.leave_cpu_sleep();
    assert!(dma.vram_dma_requested());
}

#[test]
fn a_burst_inside_a_speed_switch_pause_ends_the_transfer_without_counting_the_block() {
    let mut dma = vram_dma(0xC120, 0x0800);
    dma.write_hdma5(0x83);
    observe(&mut dma, HBLANK_LINE_0, 4);
    dma.begin_vram_dma_burst(
        CgbSpeedMode::Double,
        None,
        VramDmaBurstStart::SpeedSwitchPause,
    );
    assert!(!dma.cpu_stall_active());

    let (_, work) = run_burst(&mut dma);

    assert_eq!(work.len(), 0x10);
    assert_eq!(dma.read_hdma5(), 0x83);
}

#[test]
fn save_states_from_before_the_request_model_still_load() {
    let old_transfer = serde_json::json!({
        "mode": "HBlank",
        "source_start": 0xC120,
        "destination_start": 0x8800,
        "total_blocks": 4,
        "remaining_blocks": 3,
    });
    for (variant, hdma5) in [
        ("HBlankActive", 0x02),
        ("GeneralPurposeActive", 0xFF),
        ("GeneralPurposeComplete", 0xFF),
    ] {
        let mut serialized =
            serde_json::to_value(vram_dma(0xC120, 0x0800).capture_save_state()).unwrap();
        serialized["vram_dma_state"] = serde_json::json!({ variant: old_transfer });
        serialized
            .as_object_mut()
            .unwrap()
            .remove("vram_dma_runtime");

        let state: DmaSaveState = serde_json::from_value(serialized).unwrap();
        let mut restored = DmaController::new(ConsoleModel::GameBoyColor);
        restored.restore_save_state(&state);

        assert_eq!(restored.read_hdma5(), hdma5, "{variant}");
    }
}

#[test]
fn a_burst_saved_before_the_vram_bus_conflict_still_loads() {
    let mut dma = vram_dma(0xC120, 0x0800);
    dma.write_hdma5(0x00);
    dma.begin_vram_dma_burst(CgbSpeedMode::Normal, None, VramDmaBurstStart::OpcodeFetch);
    let state = dma.capture_save_state();
    let mut serialized = serde_json::to_value(state).unwrap();
    assert!(
        serialized["vram_dma_runtime"]["burst"]
            .as_object_mut()
            .unwrap()
            .remove("ppu_in_byte_slot")
            .is_some()
    );

    let restored: DmaSaveState = serde_json::from_value(serialized).unwrap();

    assert_eq!(restored, dma.capture_save_state());
}
