//! TPP1 homebrew mapper.
//!
//! TPP1 is an open mapper specification (<https://github.com/aaaaaa123456789/tpp1>)
//! rather than a Nintendo part, so the specification itself is the hardware
//! contract. Where it leaves behavior undefined or optional, SameBoy is the
//! reference implementation: like SameBoy, the modelled cartridge always has
//! the full feature set (three-speed rumble, RTC and battery), which the
//! specification allows because the 0x0153 feature byte is only advisory.
//! See `docs/hardware/CARTRIDGES-MBC.md` for the full behavior table.

use super::*;

const SECONDS_PER_MINUTE: u64 = 60;
const MINUTES_PER_HOUR: u64 = 60;
const HOURS_PER_DAY: u64 = 24;
const DAYS_PER_WEEK: u64 = 7;
const SECONDS_PER_WEEK: u64 = SECONDS_PER_MINUTE * MINUTES_PER_HOUR * HOURS_PER_DAY * DAYS_PER_WEEK;
const WEEK_COUNTER_MODULUS: u64 = 0x100;
const DAY_HOUR_HOUR_MASK: u8 = 0x1F;
const DAY_HOUR_DAY_SHIFT: u8 = 5;
/// Highest MR3 rumble speed. The modelled cartridge supports all three.
const MAX_RUMBLE_SPEED: u8 = 3;
const MR4_RTC_ON: u8 = 0x04;
const MR4_RTC_OVERFLOW: u8 = 0x08;

impl Tpp1RtcRegisters {
    fn hour(self) -> u8 {
        self.day_hour & DAY_HOUR_HOUR_MASK
    }

    fn weekday(self) -> u8 {
        self.day_hour >> DAY_HOUR_DAY_SHIFT
    }

    fn with_weekday_hour(self, weekday: u8, hour: u8) -> Self {
        Self {
            day_hour: (weekday << DAY_HOUR_DAY_SHIFT) | (hour & DAY_HOUR_HOUR_MASK),
            ..self
        }
    }

    fn fields_in_range(self) -> bool {
        u64::from(self.seconds) < SECONDS_PER_MINUTE
            && u64::from(self.minutes) < MINUTES_PER_HOUR
            && u64::from(self.hour()) < HOURS_PER_DAY
            && u64::from(self.weekday()) < DAYS_PER_WEEK
    }

    pub(in crate::cartridge) fn read(self, index: u8) -> u8 {
        match index & 0x03 {
            0 => self.week,
            1 => self.day_hour,
            2 => self.minutes,
            _ => self.seconds,
        }
    }

    pub(in crate::cartridge) fn write(&mut self, index: u8, value: u8) {
        match index & 0x03 {
            0 => self.week = value,
            1 => self.day_hour = value,
            2 => self.minutes = value,
            _ => self.seconds = value,
        }
    }

    /// One-second step with ripple carries. Each field only carries when it
    /// reaches its nominal limit, so an out-of-range value (which the
    /// specification leaves unspecified) counts up to its field width and
    /// wraps without carrying, like a binary counter compared for equality.
    /// Returns `true` when the week counter wraps from 0xFF to 0x00.
    fn tick_one_second(&mut self) -> bool {
        self.seconds = self.seconds.wrapping_add(1);
        if u64::from(self.seconds) != SECONDS_PER_MINUTE {
            return false;
        }
        self.seconds = 0;

        self.minutes = self.minutes.wrapping_add(1);
        if u64::from(self.minutes) != MINUTES_PER_HOUR {
            return false;
        }
        self.minutes = 0;

        let hour = (self.hour() + 1) & DAY_HOUR_HOUR_MASK;
        if u64::from(hour) != HOURS_PER_DAY {
            *self = self.with_weekday_hour(self.weekday(), hour);
            return false;
        }

        let weekday = (self.weekday() + 1) & 0x07;
        if u64::from(weekday) != DAYS_PER_WEEK {
            *self = self.with_weekday_hour(weekday, 0);
            return false;
        }
        *self = self.with_weekday_hour(0, 0);

        let (week, overflowed) = self.week.overflowing_add(1);
        self.week = week;
        overflowed
    }

    /// Advances the clock by `elapsed_seconds`, returning `true` if the week
    /// counter overflowed at least once.
    pub(in crate::cartridge) fn advance_seconds(&mut self, mut elapsed_seconds: u64) -> bool {
        let mut overflowed = false;
        // Out-of-range fields step one second at a time until they wrap back
        // into range; afterwards the clock is a plain mixed-radix counter.
        while elapsed_seconds != 0 && !self.fields_in_range() {
            overflowed |= self.tick_one_second();
            elapsed_seconds -= 1;
        }
        if elapsed_seconds == 0 {
            return overflowed;
        }

        let second_of_week = ((u64::from(self.weekday()) * HOURS_PER_DAY + u64::from(self.hour()))
            * MINUTES_PER_HOUR
            + u64::from(self.minutes))
            * SECONDS_PER_MINUTE
            + u64::from(self.seconds);
        let total = second_of_week + elapsed_seconds;
        let weeks = u64::from(self.week) + total / SECONDS_PER_WEEK;
        let mut remainder = total % SECONDS_PER_WEEK;

        self.seconds = (remainder % SECONDS_PER_MINUTE) as u8;
        remainder /= SECONDS_PER_MINUTE;
        self.minutes = (remainder % MINUTES_PER_HOUR) as u8;
        remainder /= MINUTES_PER_HOUR;
        let hour = (remainder % HOURS_PER_DAY) as u8;
        let weekday = (remainder / HOURS_PER_DAY) as u8;
        *self = self.with_weekday_hour(weekday, hour);
        self.week = (weeks % WEEK_COUNTER_MODULUS) as u8;

        overflowed || weeks >= WEEK_COUNTER_MODULUS
    }
}

impl Tpp1Cartridge {
    fn ram_bank_count(&self) -> usize {
        self.ram
            .as_ref()
            .map_or(0, |ram| ram.len() / TPP1_RAM_BANK_BYTES)
    }

    /// MR2 keeps all eight bits; selecting a bank past the declared SRAM size
    /// is undefined, and is modelled as the bank number wrapping on the
    /// populated address lines.
    fn effective_ram_bank(&self) -> usize {
        match self.ram_bank_count() {
            0 => 0,
            count => usize::from(self.mr2) % count,
        }
    }

    fn effective_ram_offset(&self, address: u16) -> usize {
        self.effective_ram_bank() * TPP1_RAM_BANK_BYTES + usize::from(address - 0xA000)
    }

    /// MR0/MR1 keep all sixteen bits; selecting a bank past the ROM size is
    /// undefined, and is modelled as the bank number wrapping on the
    /// populated address lines (the ROM image is a power of two).
    fn effective_rom_bank(&self) -> usize {
        let raw_bank = usize::from(u16::from_le_bytes([self.mr0, self.mr1]));
        match self.rom_layout.effective_bank_count {
            0 => 0,
            count => raw_bank % count,
        }
    }

    fn mr4(&self) -> u8 {
        // Bits 4-7 are undefined; they read as 0 as in SameBoy (the
        // specification's "read as 1" recommendation is optional).
        let mut value = self.rumble_speed & 0x03;
        if self.rtc_running {
            value |= MR4_RTC_ON;
        }
        if self.rtc_overflow {
            value |= MR4_RTC_OVERFLOW;
        }
        value
    }

    fn mapper_register(&self, address: u16) -> u8 {
        match address & 0x03 {
            0 => self.mr0,
            1 => self.mr1,
            2 => self.mr2,
            _ => self.mr4(),
        }
    }

    pub(in crate::cartridge) fn describe_external_access(
        &self,
        address: u16,
    ) -> CartridgeExternalAccessInfo {
        let selector = (address & 0x03) as u8;
        match self.map_mode {
            Tpp1MapMode::ControlRegisters => CartridgeExternalAccessInfo::new(
                address,
                CartridgeExternalTarget::Tpp1MapperRegister {
                    register: if selector == 3 { 4 } else { selector },
                },
                CartridgeExternalAvailability::Accessible,
                CartridgeExternalReadBehavior::Tpp1MapperRegister,
                CartridgeExternalWriteBehavior::Ignored,
            ),
            Tpp1MapMode::SramReadOnly | Tpp1MapMode::SramReadWrite => {
                let present = self.ram.is_some();
                let writable = present && self.map_mode == Tpp1MapMode::SramReadWrite;
                CartridgeExternalAccessInfo::new(
                    address,
                    CartridgeExternalTarget::BankedRam {
                        bank: self.effective_ram_bank() as u8,
                    },
                    if present {
                        CartridgeExternalAvailability::Accessible
                    } else {
                        CartridgeExternalAvailability::Absent
                    },
                    if present {
                        CartridgeExternalReadBehavior::Storage
                    } else {
                        CartridgeExternalReadBehavior::FallbackValue(RAM_ABSENT_READ_VALUE)
                    },
                    if writable {
                        CartridgeExternalWriteBehavior::Storage
                    } else {
                        CartridgeExternalWriteBehavior::Ignored
                    },
                )
            }
            Tpp1MapMode::RtcLatch => CartridgeExternalAccessInfo::new(
                address,
                CartridgeExternalTarget::Tpp1RtcLatchRegister { index: selector },
                CartridgeExternalAvailability::Accessible,
                CartridgeExternalReadBehavior::RtcLatched,
                CartridgeExternalWriteBehavior::RtcLatched,
            ),
        }
    }

    pub(in crate::cartridge) fn read_rom(&self, address: u16) -> u8 {
        let address = usize::from(address);
        let rom_index = if address < 0x4000 {
            address
        } else {
            self.effective_rom_bank() * ROM_BANK_BYTES + (address - 0x4000)
        };
        self.rom
            .get(rom_index)
            .copied()
            .unwrap_or(RAM_ABSENT_READ_VALUE)
    }

    pub(in crate::cartridge) fn mapped_rom_window(
        &self,
        address: u16,
    ) -> Option<CartridgeMappedRomWindow> {
        match address {
            0x0000..=0x3FFF => Some(CartridgeMappedRomWindow::rom(
                0,
                ROM_BANK_BYTES,
                usize::from(address),
            )),
            0x4000..=0x7FFF => Some(CartridgeMappedRomWindow::rom(
                self.effective_rom_bank(),
                ROM_BANK_BYTES,
                usize::from(address - 0x4000),
            )),
            _ => None,
        }
    }

    /// Writes to 0000-3FFF select MR0-MR3 through address bits 0-1. Writes to
    /// 4000-7FFF pass through to the ROM chip, which ignores them.
    pub(in crate::cartridge) fn write_rom(&mut self, address: u16, value: u8) {
        if address >= 0x4000 {
            return;
        }
        match address & 0x03 {
            0 => self.mr0 = value,
            1 => self.mr1 = value,
            2 => self.mr2 = value,
            _ => self.write_control(value),
        }
    }

    /// MR3 command decoder. Values outside the documented set are undefined;
    /// they are ignored here instead of halting emulation.
    fn write_control(&mut self, value: u8) {
        match value {
            0x00 => self.map_mode = Tpp1MapMode::ControlRegisters,
            0x02 => self.map_mode = Tpp1MapMode::SramReadOnly,
            0x03 => self.map_mode = Tpp1MapMode::SramReadWrite,
            0x05 => self.map_mode = Tpp1MapMode::RtcLatch,
            0x10 => self.rtc_latched = self.rtc_live,
            // Setting the clock keeps the one-second prescaler phase, as in
            // SameBoy; the specification does not define it.
            0x11 => self.rtc_live = self.rtc_latched,
            0x14 => self.rtc_overflow = false,
            0x18 => self.rtc_running = false,
            0x19 => self.rtc_running = true,
            0x20..=0x23 => self.rumble_speed = (value & 0x03).min(MAX_RUMBLE_SPEED),
            _ => {}
        }
    }

    pub(in crate::cartridge) fn read_ram(&self, address: u16) -> u8 {
        match self.map_mode {
            Tpp1MapMode::ControlRegisters => self.mapper_register(address),
            Tpp1MapMode::SramReadOnly | Tpp1MapMode::SramReadWrite => {
                self.ram.as_ref().map_or(RAM_ABSENT_READ_VALUE, |ram| {
                    ram.get(self.effective_ram_offset(address))
                        .copied()
                        .unwrap_or(RAM_ABSENT_READ_VALUE)
                })
            }
            Tpp1MapMode::RtcLatch => self.rtc_latched.read(address as u8),
        }
    }

    pub(in crate::cartridge) fn write_ram(&mut self, address: u16, value: u8) {
        match self.map_mode {
            Tpp1MapMode::ControlRegisters | Tpp1MapMode::SramReadOnly => {}
            Tpp1MapMode::SramReadWrite => {
                let offset = self.effective_ram_offset(address);
                if let Some(byte) = self.ram.as_mut().and_then(|ram| ram.get_mut(offset)) {
                    *byte = value;
                }
            }
            Tpp1MapMode::RtcLatch => self.rtc_latched.write(address as u8, value),
        }
    }

    pub(in crate::cartridge) fn advance_rtc_seconds(&mut self, seconds: u64) {
        if self.rtc_running && self.rtc_live.advance_seconds(seconds) {
            self.rtc_overflow = true;
        }
    }

    /// Feeds the cartridge's 32.768 kHz RTC crystal. The specification only
    /// promises one-second accuracy; a crystal prescaler keeps sub-second
    /// phase deterministic across frames and save states.
    pub(in crate::cartridge) fn advance_rtc_clock_ticks(&mut self, ticks: u64) {
        if !self.rtc_running || ticks == 0 {
            return;
        }
        let total_ticks = u64::from(self.rtc_subsecond_ticks) + ticks;
        self.rtc_subsecond_ticks = (total_ticks % TPP1_RTC_CLOCK_TICKS_PER_SECOND) as u16;
        self.advance_rtc_seconds(total_ticks / TPP1_RTC_CLOCK_TICKS_PER_SECOND);
    }

    pub(in crate::cartridge) fn rumble_on(&self) -> bool {
        self.rumble_speed != 0
    }

    pub(in crate::cartridge) fn has_rumble(&self) -> bool {
        true
    }

    pub(in crate::cartridge) fn persistence_metadata(&self) -> CartridgePersistenceMetadata {
        // The modelled cartridge is always battery-backed with an RTC, so
        // SRAM (when the header declares any) and the clock both persist.
        let profile = match self.ram.as_ref() {
            Some(ram) => CartridgePersistenceProfile::PersistentRamAndRtc {
                ram: CartridgeRamPayloadKind::Linear {
                    byte_len: ram.len(),
                },
            },
            None => CartridgePersistenceProfile::PersistentRtc,
        };

        CartridgePersistenceMetadata {
            has_battery: true,
            has_rtc: true,
            profile,
        }
    }

    pub(in crate::cartridge) fn persistent_state(&self) -> PersistentCartState {
        PersistentCartState::Tpp1 {
            ram: self.ram.clone().unwrap_or_default(),
            rtc: Tpp1RtcPersistentState {
                week: self.rtc_live.week,
                day_hour: self.rtc_live.day_hour,
                minutes: self.rtc_live.minutes,
                seconds: self.rtc_live.seconds,
                running: self.rtc_running,
                overflow: self.rtc_overflow,
            },
        }
    }

    pub(in crate::cartridge) fn restore_persistent_state(
        &mut self,
        state: &PersistentCartState,
    ) -> Result<(), CartridgePersistentStateError> {
        let PersistentCartState::Tpp1 { ram, rtc } = state else {
            return Err(CartridgePersistentStateError::KindMismatch {
                expected: "Tpp1",
                actual: state.kind_name(),
            });
        };

        let expected_ram_len = self.ram.as_ref().map_or(0, Vec::len);
        if ram.len() != expected_ram_len {
            return Err(CartridgePersistentStateError::RamLengthMismatch {
                expected: expected_ram_len,
                actual: ram.len(),
            });
        }
        if let Some(current) = self.ram.as_mut() {
            current.copy_from_slice(ram);
        }

        self.rtc_live = Tpp1RtcRegisters {
            week: rtc.week,
            day_hour: rtc.day_hour,
            minutes: rtc.minutes,
            seconds: rtc.seconds,
        };
        self.rtc_running = rtc.running;
        self.rtc_overflow = rtc.overflow;
        self.rtc_subsecond_ticks = 0;
        Ok(())
    }
}

impl Tpp1RtcPersistentState {
    /// Applies time that passed while the emulator was closed. A stopped RTC
    /// does not move; an overflow while closed latches the overflow flag.
    pub fn apply_elapsed_seconds(&mut self, elapsed_seconds: u64) {
        if !self.running {
            return;
        }
        let mut registers = Tpp1RtcRegisters {
            week: self.week,
            day_hour: self.day_hour,
            minutes: self.minutes,
            seconds: self.seconds,
        };
        if registers.advance_seconds(elapsed_seconds) {
            self.overflow = true;
        }
        self.week = registers.week;
        self.day_hour = registers.day_hour;
        self.minutes = registers.minutes;
        self.seconds = registers.seconds;
    }
}
