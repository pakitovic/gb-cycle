use crate::model::{ConsoleModel, OperatingMode};
use crate::rewind::DMG_T_CYCLES_PER_FRAME;

/// CPU T-cycles that every clock except the CPU's keeps running for while a prepared CGB speed switch pauses the CPU.
pub const CGB_SPEED_SWITCH_PAUSE_T_CYCLES: u32 = 131_072;
const KEY1_UNUSED_READ_MASK: u8 = 0x7E;
const KEY1_CURRENT_SPEED_BIT: u8 = 0x80;
const KEY1_PREPARE_SWITCH_BIT: u8 = 0x01;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum CgbSpeedMode {
    Normal,
    Double,
}

impl CgbSpeedMode {
    pub const fn key1_bit(self) -> u8 {
        match self {
            Self::Normal => 0,
            Self::Double => KEY1_CURRENT_SPEED_BIT,
        }
    }

    pub const fn timer_increment_per_scheduler_t_cycle(self) -> u16 {
        match self {
            Self::Normal => 1,
            Self::Double => 1,
        }
    }

    pub const fn div_apu_counter_bit(self) -> u8 {
        match self {
            Self::Normal => 12,
            // In the current CPU-visible speed-domain baseline the divider keeps one counter tick per CPU T-cycle; the APU frame sequencer still selects the undoubled wall-clock domain.
            Self::Double => 13,
        }
    }

    pub const fn lcd_tick_due_at_scheduler_t_cycle(self, scheduler_t_cycle: u64) -> bool {
        match self {
            Self::Normal => true,
            Self::Double => scheduler_t_cycle & 1 == 0,
        }
    }

    pub const fn apu_tick_due_at_scheduler_t_cycle(self, scheduler_t_cycle: u64) -> bool {
        self.lcd_tick_due_at_scheduler_t_cycle(scheduler_t_cycle)
    }

    /// Scheduler T-cycles in one PPU frame. A double-speed T-cycle lasts half as long.
    pub const fn t_cycles_per_frame(self) -> u64 {
        match self {
            Self::Normal => DMG_T_CYCLES_PER_FRAME,
            Self::Double => DMG_T_CYCLES_PER_FRAME * 2,
        }
    }

    /// T-cycles that a switch to this speed holds the divider in reset before the pause proper starts.
    ///
    /// AGE `spsw-div` and `spsw-tima` pin the divider restart, and AGE `lcd-align-ly` and DocBoy `double_speed/ppu` pin the dot phase that the CPU resumes on.
    pub const fn speed_switch_divider_hold_t_cycles(self) -> u8 {
        match self {
            Self::Normal => 2,
            Self::Double => 6,
        }
    }

    /// Whole CPU pause of a switch that selects this speed.
    pub const fn speed_switch_pause_t_cycles(self) -> u32 {
        CGB_SPEED_SWITCH_PAUSE_T_CYCLES + self.speed_switch_divider_hold_t_cycles() as u32
    }

    /// [inference] T-cycles that the clocks need to change over to this speed when a pending interrupt keeps the CPU from pausing. DocBoy `stop_key1_joypad0_interrupt1` measures them through `LY` and `STAT`.
    const fn unpaused_switch_delay_t_cycles(self) -> u8 {
        match self {
            Self::Normal => 10,
            Self::Double => 8,
        }
    }

    pub(crate) const fn toggled(self) -> Self {
        match self {
            Self::Normal => Self::Double,
            Self::Double => Self::Normal,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum SpeedStatus {
    Ready,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SpeedController {
    console_model: ConsoleModel,
    operating_mode: OperatingMode,
    status: SpeedStatus,
    current_speed: CgbSpeedMode,
    switch_armed: bool,
    unpaused_switch_t_cycles: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SpeedSaveState {
    console_model: ConsoleModel,
    operating_mode: OperatingMode,
    status: SpeedStatus,
    current_speed: CgbSpeedMode,
    switch_armed: bool,
    #[serde(default)]
    unpaused_switch_t_cycles: u8,
}

impl SpeedSaveState {
    pub(crate) const fn dynamic_payload_bytes(&self) -> usize {
        0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpeedSnapshot {
    pub console_model: ConsoleModel,
    pub operating_mode: OperatingMode,
    pub status: SpeedStatus,
    pub current_speed: CgbSpeedMode,
    pub switch_armed: bool,
    pub cgb_speed_switch_enabled: bool,
}

impl SpeedController {
    pub fn new(console_model: ConsoleModel, operating_mode: OperatingMode) -> Self {
        Self {
            console_model,
            operating_mode,
            status: SpeedStatus::Ready,
            current_speed: CgbSpeedMode::Normal,
            switch_armed: false,
            unpaused_switch_t_cycles: 0,
        }
    }

    pub fn console_model(&self) -> ConsoleModel {
        self.console_model
    }

    pub fn operating_mode(&self) -> OperatingMode {
        self.operating_mode
    }

    pub fn status(&self) -> SpeedStatus {
        self.status
    }

    pub fn current_speed(&self) -> CgbSpeedMode {
        if self.cgb_speed_switch_enabled() {
            self.current_speed
        } else {
            CgbSpeedMode::Normal
        }
    }

    pub fn switch_armed(&self) -> bool {
        self.cgb_speed_switch_enabled() && self.switch_armed
    }

    pub fn cgb_speed_switch_enabled(&self) -> bool {
        self.console_model.is_cgb_family() && self.operating_mode.enables_cgb_speed_switch()
    }

    pub fn reset_for_model_axes(
        &mut self,
        console_model: ConsoleModel,
        operating_mode: OperatingMode,
    ) {
        *self = Self::new(console_model, operating_mode);
    }

    pub(crate) fn apply_operating_mode_state(&mut self, operating_mode: OperatingMode) {
        self.operating_mode = operating_mode;
        if !self.cgb_speed_switch_enabled() {
            self.current_speed = CgbSpeedMode::Normal;
            self.switch_armed = false;
            self.unpaused_switch_t_cycles = 0;
        }
    }

    pub(crate) fn capture_save_state(&self) -> SpeedSaveState {
        SpeedSaveState {
            console_model: self.console_model,
            operating_mode: self.operating_mode,
            status: self.status,
            current_speed: self.current_speed,
            switch_armed: self.switch_armed,
            unpaused_switch_t_cycles: self.unpaused_switch_t_cycles,
        }
    }

    pub(crate) fn restore_save_state(&mut self, state: &SpeedSaveState) {
        self.console_model = state.console_model;
        self.operating_mode = state.operating_mode;
        self.status = state.status;
        self.current_speed = state.current_speed;
        self.switch_armed = state.switch_armed;
        self.unpaused_switch_t_cycles = state.unpaused_switch_t_cycles;
    }

    pub fn read_key1(&self) -> u8 {
        if !self.cgb_speed_switch_enabled() {
            return 0xFF;
        }

        KEY1_UNUSED_READ_MASK
            | self.current_speed.key1_bit()
            | (u8::from(self.switch_armed) * KEY1_PREPARE_SWITCH_BIT)
    }

    pub fn write_key1(&mut self, value: u8) {
        if !self.cgb_speed_switch_enabled() {
            return;
        }

        self.switch_armed = value & KEY1_PREPARE_SWITCH_BIT != 0;
    }

    pub(crate) fn begin_prepared_speed_switch(&mut self) -> bool {
        if !self.switch_armed() {
            return false;
        }

        self.switch_armed = false;
        self.current_speed = self.current_speed.toggled();
        true
    }

    /// Starts a prepared speed switch that does not pause the CPU. The CPU keeps running while the clocks change over.
    pub(crate) fn begin_prepared_unpaused_speed_switch(&mut self) {
        if self.switch_armed() {
            self.switch_armed = false;
            self.unpaused_switch_t_cycles = self
                .current_speed
                .toggled()
                .unpaused_switch_delay_t_cycles();
        }
    }

    pub(crate) fn tick_t_cycle(&mut self) {
        if self.unpaused_switch_t_cycles > 0 {
            self.unpaused_switch_t_cycles -= 1;
            if self.unpaused_switch_t_cycles == 0 {
                self.current_speed = self.current_speed.toggled();
            }
        }
    }

    pub fn snapshot(&self) -> SpeedSnapshot {
        SpeedSnapshot {
            console_model: self.console_model,
            operating_mode: self.operating_mode,
            status: self.status,
            current_speed: self.current_speed(),
            switch_armed: self.switch_armed(),
            cgb_speed_switch_enabled: self.cgb_speed_switch_enabled(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key1_is_unavailable_outside_native_cgb_and_dmg_ext_modes() {
        let mut dmg = SpeedController::new(ConsoleModel::GameBoy, OperatingMode::Dmg);
        dmg.write_key1(0x01);
        assert_eq!(dmg.read_key1(), 0xFF);
        assert_eq!(dmg.current_speed(), CgbSpeedMode::Normal);
        assert!(!dmg.switch_armed());

        let mut cgb_compat =
            SpeedController::new(ConsoleModel::GameBoyColor, OperatingMode::GbCompatible);
        cgb_compat.write_key1(0x01);
        assert_eq!(cgb_compat.read_key1(), 0xFF);
        assert_eq!(cgb_compat.current_speed(), CgbSpeedMode::Normal);
        assert!(!cgb_compat.switch_armed());
    }

    #[test]
    fn key1_tracks_prepare_bit_and_current_speed() {
        for operating_mode in [OperatingMode::Cgb, OperatingMode::CgbDmgExt] {
            let mut speed = SpeedController::new(ConsoleModel::GameBoyColor, operating_mode);

            assert_eq!(speed.read_key1(), 0x7E);
            speed.write_key1(0x01);
            assert_eq!(speed.read_key1(), 0x7F);
            assert!(speed.begin_prepared_speed_switch());
            assert_eq!(speed.read_key1(), 0xFE);
            assert!(!speed.begin_prepared_speed_switch());
            speed.write_key1(0x00);
            assert_eq!(speed.read_key1(), 0xFE);
            speed.write_key1(0x01);
            assert!(speed.begin_prepared_speed_switch());
            assert_eq!(speed.read_key1(), 0x7E);
        }
    }

    #[test]
    fn model_axes_snapshot_and_save_state_preserve_speed_state() {
        let mut speed = SpeedController::new(ConsoleModel::GameBoyColor, OperatingMode::Cgb);

        assert_eq!(speed.console_model(), ConsoleModel::GameBoyColor);
        assert_eq!(speed.operating_mode(), OperatingMode::Cgb);
        assert_eq!(speed.status(), SpeedStatus::Ready);
        assert!(speed.cgb_speed_switch_enabled());

        speed.write_key1(0x01);
        assert!(speed.begin_prepared_speed_switch());
        speed.write_key1(0x01);

        let snapshot = speed.snapshot();
        assert_eq!(snapshot.console_model, ConsoleModel::GameBoyColor);
        assert_eq!(snapshot.operating_mode, OperatingMode::Cgb);
        assert_eq!(snapshot.status, SpeedStatus::Ready);
        assert_eq!(snapshot.current_speed, CgbSpeedMode::Double);
        assert!(snapshot.switch_armed);
        assert!(snapshot.cgb_speed_switch_enabled);

        let save_state = speed.capture_save_state();
        assert_eq!(save_state.dynamic_payload_bytes(), 0);

        let mut restored = SpeedController::new(ConsoleModel::GameBoy, OperatingMode::Dmg);
        restored.restore_save_state(&save_state);
        assert_eq!(restored.console_model(), ConsoleModel::GameBoyColor);
        assert_eq!(restored.operating_mode(), OperatingMode::Cgb);
        assert_eq!(restored.status(), SpeedStatus::Ready);
        assert_eq!(restored.current_speed(), CgbSpeedMode::Double);
        assert!(restored.switch_armed());

        restored.reset_for_model_axes(ConsoleModel::GameBoy, OperatingMode::Dmg);
        assert_eq!(restored.console_model(), ConsoleModel::GameBoy);
        assert_eq!(restored.operating_mode(), OperatingMode::Dmg);
        assert_eq!(restored.status(), SpeedStatus::Ready);
        assert_eq!(restored.current_speed(), CgbSpeedMode::Normal);
        assert!(!restored.switch_armed());
        assert!(!restored.cgb_speed_switch_enabled());
        assert_eq!(restored.snapshot().current_speed, CgbSpeedMode::Normal);
    }

    #[test]
    fn unpaused_switch_changes_the_speed_after_the_clock_changeover() {
        let mut speed = SpeedController::new(ConsoleModel::GameBoyColor, OperatingMode::Cgb);

        for (selected_speed, delay) in [(CgbSpeedMode::Double, 8), (CgbSpeedMode::Normal, 10)] {
            speed.write_key1(0x01);
            speed.begin_prepared_unpaused_speed_switch();
            assert!(!speed.switch_armed());

            for _ in 1..delay {
                speed.tick_t_cycle();
                assert_eq!(speed.current_speed(), selected_speed.toggled());
            }
            speed.tick_t_cycle();
            assert_eq!(speed.current_speed(), selected_speed);
        }
    }

    #[test]
    fn speed_mode_publishes_domain_cadences() {
        assert_eq!(CgbSpeedMode::Normal.key1_bit(), 0x00);
        assert_eq!(CgbSpeedMode::Double.key1_bit(), KEY1_CURRENT_SPEED_BIT);
        assert_eq!(
            CgbSpeedMode::Normal.timer_increment_per_scheduler_t_cycle(),
            1
        );
        assert_eq!(
            CgbSpeedMode::Double.timer_increment_per_scheduler_t_cycle(),
            1
        );
        assert_eq!(CgbSpeedMode::Normal.div_apu_counter_bit(), 12);
        assert_eq!(CgbSpeedMode::Double.div_apu_counter_bit(), 13);
        assert!(CgbSpeedMode::Normal.lcd_tick_due_at_scheduler_t_cycle(0));
        assert!(CgbSpeedMode::Normal.lcd_tick_due_at_scheduler_t_cycle(1));
        assert!(CgbSpeedMode::Double.lcd_tick_due_at_scheduler_t_cycle(0));
        assert!(!CgbSpeedMode::Double.lcd_tick_due_at_scheduler_t_cycle(1));
        assert!(CgbSpeedMode::Double.lcd_tick_due_at_scheduler_t_cycle(2));
        assert!(CgbSpeedMode::Normal.apu_tick_due_at_scheduler_t_cycle(1));
        assert!(CgbSpeedMode::Double.apu_tick_due_at_scheduler_t_cycle(0));
        assert!(!CgbSpeedMode::Double.apu_tick_due_at_scheduler_t_cycle(1));
        assert!(CgbSpeedMode::Double.apu_tick_due_at_scheduler_t_cycle(2));
    }
}
