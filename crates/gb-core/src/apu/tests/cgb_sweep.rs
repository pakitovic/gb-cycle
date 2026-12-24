use super::*;

/// A CGB APU whose CH1 was triggered with the given sweep on T-cycle `0`.
struct SweepRun {
    apu: Apu,
    speed_mode: CgbSpeedMode,
    t_cycle: u64,
}

impl SweepRun {
    fn new(speed_mode: CgbSpeedMode, nr10: u8, period: u16) -> Self {
        let mut run = Self {
            apu: Apu::new(ConsoleModel::GameBoyColor),
            speed_mode,
            t_cycle: 0,
        };
        run.write(0xFF26, 0x80);
        run.write(0xFF10, nr10);
        run.write(0xFF12, 0xF0);
        run.write(0xFF13, period as u8);
        run.write(0xFF14, CHANNEL_TRIGGER_BIT | (period >> 8) as u8);
        run
    }

    fn write(&mut self, address: u16, value: u8) {
        self.apu
            .write_register_for_speed(address, value, self.speed_mode);
    }

    /// Advances whole CPU M-cycles, so writes and sweep clocks stay on their grid.
    fn run_m_cycles(&mut self, m_cycles: u64) {
        for _ in 0..m_cycles * 4 {
            tick_apu_for_speed(&mut self.apu, self.t_cycle, self.speed_mode);
            self.t_cycle += 1;
        }
    }

    fn clock_sweep(&mut self) {
        self.apu.frame_sequencer.step = 2;
        self.apu.advance_frame_sequencer(self.speed_mode);
    }

    /// Lets the trigger and the calculation that it starts finish.
    fn settle(&mut self) {
        self.run_m_cycles(32);
    }

    fn period(&self) -> u16 {
        self.apu.channels.channel_1.period_value()
    }

    fn active(&self) -> bool {
        self.apu.channels.channel_1.pulse.runtime.active
    }

    fn m_cycles_until_off(&mut self) -> u64 {
        let mut m_cycles = 0;
        while self.active() {
            assert!(m_cycles < 64, "CH1 stays on");
            self.run_m_cycles(1);
            m_cycles += 1;
        }
        m_cycles
    }
}

#[test]
fn overflow_check_after_a_trigger_waits_for_one_clock_per_shift_step() {
    for shift in 1..=7 {
        let mut run = SweepRun::new(CgbSpeedMode::Normal, 0x10 | shift, 0x07FF);
        assert_eq!(
            run.m_cycles_until_off(),
            3 + u64::from(shift),
            "shift {shift}"
        );
    }
}

#[test]
fn overflow_check_after_a_writeback_waits_for_one_clock_per_shift_step() {
    for (shift, period) in [(1, 0x0500), (2, 0x0600), (7, 0x07F0)] {
        let mut run = SweepRun::new(CgbSpeedMode::Normal, 0x10 | shift, period);
        run.settle();
        run.clock_sweep();
        assert_eq!(run.period(), period + (period >> shift));
        assert_eq!(
            run.m_cycles_until_off(),
            1 + u64::from(shift),
            "shift {shift}"
        );
    }
}

#[test]
fn pending_overflow_check_survives_a_save_state() {
    let mut run = SweepRun::new(CgbSpeedMode::Normal, 0x17, 0x07F0);
    run.settle();
    run.clock_sweep();
    run.run_m_cycles(3);

    let mut restored = SweepRun::new(CgbSpeedMode::Normal, 0x00, 0);
    restored
        .apu
        .restore_save_state(&run.apu.capture_save_state());
    restored.t_cycle = run.t_cycle;

    assert!(restored.active());
    assert_eq!(restored.m_cycles_until_off(), run.m_cycles_until_off());
    assert_eq!(
        restored.apu.capture_save_state(),
        run.apu.capture_save_state()
    );
}

#[test]
fn exact_period_limit_does_not_overflow() {
    // 0x555 + 0x2AA is exactly 0x7FF. DMG would add a carry to the check that follows the writeback.
    let mut run = SweepRun::new(CgbSpeedMode::Normal, 0x11, 0x038E);
    run.settle();
    run.clock_sweep();
    assert_eq!(run.period(), 0x0555);
    run.settle();
    assert!(run.active());
}

#[test]
fn sweep_writeback_keeps_the_active_retrigger_delay() {
    for (nr10, period, swept_period) in [(0x1F, 0x07FF, 0x07F0), (0x17, 0x07F0, 0x07FF)] {
        let mut run = SweepRun::new(CgbSpeedMode::Normal, nr10, period);
        run.settle();
        run.clock_sweep();
        assert_eq!(run.period(), swept_period);

        run.write(0xFF14, 0x87);
        assert_eq!(
            run.apu.channels.channel_1.pulse.trigger_delay_t_cycles, 4,
            "NR10 {nr10:#04X}"
        );
    }
}

#[test]
fn sweep_clock_during_the_trigger_calculation_writes_a_zero_period() {
    let mut run = SweepRun::new(CgbSpeedMode::Normal, 0x17, 0x0400);
    run.run_m_cycles(4);
    run.clock_sweep();
    assert_eq!(run.period(), 0);
}

#[test]
fn nr10_write_that_stops_the_shifter_cancels_the_overflow_check() {
    let mut run = SweepRun::new(CgbSpeedMode::Normal, 0x17, 0x07F0);
    run.settle();
    run.clock_sweep();
    run.run_m_cycles(2);
    run.write(0xFF10, 0x00);
    run.settle();

    assert!(run.active());
    assert_eq!(run.period(), 0x07FF);
}

#[test]
fn nr10_write_that_starts_the_shifter_during_the_reload_writes_the_period_back() {
    for (m_cycles_after_clock, expected_period) in [(0, 0x0200), (1, 0x0100)] {
        let mut run = SweepRun::new(CgbSpeedMode::Normal, 0x10, 0x0100);
        run.settle();
        // With shift 0 this clock only loads the increment that the next one uses.
        run.clock_sweep();
        run.settle();
        run.clock_sweep();
        assert_eq!(run.period(), 0x0100);

        run.run_m_cycles(m_cycles_after_clock);
        run.write(0xFF10, 0x11);
        assert_eq!(
            run.period(),
            expected_period,
            "{m_cycles_after_clock} M-cycles after the sweep clock"
        );
    }
}

#[test]
fn double_speed_nr10_write_cannot_stop_the_last_shift_step_half_way() {
    // The last shift step of this trigger ends 7 M-cycles after it.
    for (m_cycles, active) in [(4, true), (5, false), (6, true)] {
        let mut run = SweepRun::new(CgbSpeedMode::Double, 0x11, 0x07FF);
        run.run_m_cycles(m_cycles);
        assert!(run.active());

        run.write(0xFF10, 0x10);
        run.settle();
        assert_eq!(
            run.active(),
            active,
            "{m_cycles} M-cycles after the trigger"
        );
    }
}
