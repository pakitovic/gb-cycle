use super::*;

impl Mbc3Cartridge {
    pub(in crate::cartridge) fn describe_external_access(
        &self,
        address: u16,
    ) -> CartridgeExternalAccessInfo {
        match self.ram_or_rtc_select {
            Mbc3RamRtcSelect::RamBank(raw_bank) => {
                let has_ram = self.ram.is_some();
                let available = self.ram_rtc_enabled && has_ram;

                CartridgeExternalAccessInfo::new(
                    address,
                    CartridgeExternalTarget::BankedRam {
                        bank: self.effective_ram_bank(raw_bank),
                    },
                    if available {
                        CartridgeExternalAvailability::Accessible
                    } else if self.ram_rtc_enabled {
                        CartridgeExternalAvailability::Absent
                    } else {
                        CartridgeExternalAvailability::Disabled
                    },
                    if available {
                        CartridgeExternalReadBehavior::Storage
                    } else {
                        CartridgeExternalReadBehavior::FallbackValue(RAM_ABSENT_READ_VALUE)
                    },
                    if available {
                        CartridgeExternalWriteBehavior::Storage
                    } else {
                        CartridgeExternalWriteBehavior::Ignored
                    },
                )
            }
            Mbc3RamRtcSelect::ReservedSelector(raw_selector) => CartridgeExternalAccessInfo::new(
                address,
                CartridgeExternalTarget::ReservedSelector(raw_selector),
                if self.ram_rtc_enabled {
                    CartridgeExternalAvailability::Reserved
                } else {
                    CartridgeExternalAvailability::Disabled
                },
                CartridgeExternalReadBehavior::FallbackValue(RAM_ABSENT_READ_VALUE),
                CartridgeExternalWriteBehavior::Ignored,
            ),
            Mbc3RamRtcSelect::RtcRegister(register) => {
                let available = self.ram_rtc_enabled && self.has_rtc;

                CartridgeExternalAccessInfo::new(
                    address,
                    CartridgeExternalTarget::RtcRegister(register.public_id()),
                    if available {
                        CartridgeExternalAvailability::Accessible
                    } else if self.ram_rtc_enabled {
                        CartridgeExternalAvailability::Absent
                    } else {
                        CartridgeExternalAvailability::Disabled
                    },
                    if available {
                        CartridgeExternalReadBehavior::RtcLatched
                    } else {
                        CartridgeExternalReadBehavior::FallbackValue(RAM_ABSENT_READ_VALUE)
                    },
                    if available {
                        CartridgeExternalWriteBehavior::RtcLive
                    } else {
                        CartridgeExternalWriteBehavior::Ignored
                    },
                )
                .with_rtc_access_ready_at(self.rtc_access_ready_at)
            }
        }
    }

    fn clear_runtime_rtc_snapshot_state(&mut self) {
        self.rtc_latched = Mbc3RtcState::default();
        self.rtc_latched_valid = false;
        self.rtc_latch_armed = false;
        self.rtc_subsecond_ticks = 0;
        self.rtc_access_ready_at = None;
    }

    fn note_rtc_access_timing(&mut self, t_cycle: TCycle) {
        self.rtc_access_ready_at = Some(TCycle::new(
            t_cycle.get() + MBC3_RTC_ACCESS_SPACING_T_CYCLES,
        ));
    }

    fn visible_rtc_state(&self) -> Mbc3RtcState {
        if self.rtc_latched_valid {
            self.rtc_latched
        } else {
            // Before the first accepted latch, keep reads on an explicit
            // zeroed snapshot policy instead of accidentally reusing the
            // zero-initialized storage as an implicit behavior.
            Mbc3RtcState::default()
        }
    }

    pub(in crate::cartridge) fn read_rom(&self, address: u16) -> u8 {
        let address = address as usize;
        let bank_count = self.header.rom_size.bank_count.unwrap_or(0);

        let rom_index = if address < 0x4000 {
            address
        } else {
            let bank = self.effective_rom_bank(bank_count);
            bank * 0x4000 + (address - 0x4000)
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
        if address >= 0x8000 {
            return None;
        }

        let bank = if address < 0x4000 {
            0
        } else {
            self.effective_rom_bank(self.header.rom_size.bank_count.unwrap_or(0))
        };
        let bank_offset = if address < 0x4000 {
            address as usize
        } else {
            address as usize - 0x4000
        };
        Some(CartridgeMappedRomWindow::rom(bank, 0x4000, bank_offset))
    }

    pub(in crate::cartridge) fn write_rom(&mut self, address: u16, value: u8) {
        match address {
            0x0000..=0x1FFF => {
                self.ram_rtc_enabled = value & 0x0F == 0x0A;
            }
            0x2000..=0x3FFF => {
                self.rom_bank = match self.variant {
                    Mbc3Variant::Standard => value & 0x7F,
                    Mbc3Variant::Mbc30 => value,
                };
            }
            0x4000..=0x5FFF => {
                self.ram_or_rtc_select = Mbc3RamRtcSelect::from_value(value, self.variant);
            }
            0x6000..=0x7FFF => {
                self.latch_rtc_if_needed(value);
            }
            _ => {}
        }
    }

    pub(in crate::cartridge) fn read_ram(&self, address: u16) -> u8 {
        if !self.ram_rtc_enabled {
            return RAM_ABSENT_READ_VALUE;
        }

        match self.ram_or_rtc_select {
            Mbc3RamRtcSelect::RamBank(raw_bank) => {
                self.ram.as_ref().map_or(RAM_ABSENT_READ_VALUE, |ram| {
                    let offset = self.effective_ram_offset(address, raw_bank);
                    ram.get(offset).copied().unwrap_or(RAM_ABSENT_READ_VALUE)
                })
            }
            Mbc3RamRtcSelect::ReservedSelector(_) => RAM_ABSENT_READ_VALUE,
            Mbc3RamRtcSelect::RtcRegister(register) => {
                if self.has_rtc {
                    self.visible_rtc_state().read(register)
                } else {
                    RAM_ABSENT_READ_VALUE
                }
            }
        }
    }

    pub(in crate::cartridge) fn read_ram_timed(&mut self, address: u16, t_cycle: TCycle) -> u8 {
        if !self.ram_rtc_enabled {
            return RAM_ABSENT_READ_VALUE;
        }

        match self.ram_or_rtc_select {
            Mbc3RamRtcSelect::RamBank(raw_bank) => {
                self.ram.as_ref().map_or(RAM_ABSENT_READ_VALUE, |ram| {
                    let offset = self.effective_ram_offset(address, raw_bank);
                    ram.get(offset).copied().unwrap_or(RAM_ABSENT_READ_VALUE)
                })
            }
            Mbc3RamRtcSelect::ReservedSelector(_) => RAM_ABSENT_READ_VALUE,
            Mbc3RamRtcSelect::RtcRegister(register) => {
                if self.has_rtc {
                    self.note_rtc_access_timing(t_cycle);
                    self.visible_rtc_state().read(register)
                } else {
                    RAM_ABSENT_READ_VALUE
                }
            }
        }
    }

    pub(in crate::cartridge) fn write_ram(&mut self, address: u16, value: u8) {
        if !self.ram_rtc_enabled {
            return;
        }

        match self.ram_or_rtc_select {
            Mbc3RamRtcSelect::RamBank(raw_bank) => {
                let offset = self.effective_ram_offset(address, raw_bank);
                if let Some(ram) = &mut self.ram
                    && let Some(byte) = ram.get_mut(offset)
                {
                    *byte = value;
                }
            }
            Mbc3RamRtcSelect::ReservedSelector(_) => {}
            Mbc3RamRtcSelect::RtcRegister(register) => {
                if self.has_rtc {
                    self.rtc_live.write(register, value);
                    self.note_rtc_register_write(register);
                }
            }
        }
    }

    pub(in crate::cartridge) fn write_ram_timed(
        &mut self,
        address: u16,
        value: u8,
        t_cycle: TCycle,
    ) {
        if !self.ram_rtc_enabled {
            return;
        }

        match self.ram_or_rtc_select {
            Mbc3RamRtcSelect::RamBank(raw_bank) => {
                let offset = self.effective_ram_offset(address, raw_bank);
                if let Some(ram) = &mut self.ram
                    && let Some(byte) = ram.get_mut(offset)
                {
                    *byte = value;
                }
            }
            Mbc3RamRtcSelect::ReservedSelector(_) => {}
            Mbc3RamRtcSelect::RtcRegister(register) => {
                if self.has_rtc {
                    self.note_rtc_access_timing(t_cycle);
                    self.rtc_live.write(register, value);
                    self.note_rtc_register_write(register);
                }
            }
        }
    }

    pub(in crate::cartridge) fn effective_rom_bank(&self, bank_count: usize) -> usize {
        let raw_bank = match self.variant {
            Mbc3Variant::Standard => self.rom_bank & 0x7F,
            Mbc3Variant::Mbc30 => self.rom_bank,
        };
        let translated_bank = if raw_bank == 0 { 1 } else { raw_bank } as usize;

        if bank_count == 0 {
            return 0;
        }

        translated_bank % bank_count
    }

    pub(in crate::cartridge) fn effective_ram_offset(&self, address: u16, raw_bank: u8) -> usize {
        let base_offset = (address - 0xA000) as usize;
        let Some(ram_len) = self.ram.as_ref().map(Vec::len).filter(|&len| len != 0) else {
            return base_offset;
        };

        // MBC-visible external RAM still lives behind an 8 KiB aperture even
        // when the validated backing store is smaller (for example 2 KiB). In
        // those cases the internal cartridge address wraps within the real RAM
        // payload instead of exposing holes through the A000-BFFF window.
        (base_offset + (raw_bank as usize) * 0x2000) % ram_len
    }

    pub(in crate::cartridge) fn effective_ram_bank(&self, raw_bank: u8) -> u8 {
        let bank_count = self.header.ram_size.bank_count.unwrap_or(0).max(1);
        (raw_bank as usize % bank_count) as u8
    }

    pub(in crate::cartridge) fn latch_rtc_if_needed(&mut self, value: u8) {
        let latch_line_high = value & 0x01 != 0;
        // The first latch needs a rising edge on bit `0`, whatever the other bits hold (DocBoy `mbc3_rtc_latch_0_to_3`, `mbc3_rtc_latch_4_to_3`, `mbc3_rtc_latch_0_to_2`).
        let first_latch = self.rtc_latch_armed && latch_line_high;
        // Once a snapshot exists, every non-zero write refreshes it. `cpp/latch-rtc-test` writes arbitrary bytes, even after even, and expects a new snapshot each time.
        let relatch = self.rtc_latched_valid && value != 0;
        if self.has_rtc && (first_latch || relatch) {
            self.rtc_latched = self.rtc_live;
            self.rtc_latched_valid = true;
        }

        self.rtc_latch_armed = !latch_line_high;
    }

    fn note_rtc_register_write(&mut self, register: Mbc3RtcRegister) {
        if register == Mbc3RtcRegister::Seconds {
            self.rtc_subsecond_ticks = 0;
        }
    }

    pub(in crate::cartridge) fn advance_rtc_seconds(&mut self, seconds: u64) {
        if self.has_rtc {
            self.rtc_live.advance_seconds(seconds);
        }
    }

    pub(in crate::cartridge) fn advance_rtc_clock_ticks(&mut self, ticks: u64) {
        if !self.has_rtc || self.rtc_live.halt || ticks == 0 {
            return;
        }

        let total_ticks = u64::from(self.rtc_subsecond_ticks) + ticks;
        let elapsed_seconds = total_ticks / MBC3_RTC_CLOCK_TICKS_PER_SECOND;
        self.rtc_subsecond_ticks = (total_ticks % MBC3_RTC_CLOCK_TICKS_PER_SECOND) as u16;
        self.rtc_live.advance_seconds(elapsed_seconds);
    }

    #[allow(dead_code)]
    pub(in crate::cartridge) fn has_battery(&self) -> bool {
        self.has_battery
    }

    pub(in crate::cartridge) fn persistence_metadata(&self) -> CartridgePersistenceMetadata {
        let ram_kind = self
            .ram
            .as_ref()
            .map(|ram| CartridgeRamPayloadKind::Linear {
                byte_len: ram.len(),
            });
        let profile = match (self.has_battery, self.has_rtc, ram_kind) {
            (true, true, Some(ram)) => CartridgePersistenceProfile::PersistentRamAndRtc { ram },
            (true, true, None) => CartridgePersistenceProfile::PersistentRtc,
            (true, false, Some(ram)) => CartridgePersistenceProfile::PersistentRam { ram },
            (false, false, Some(ram)) => CartridgePersistenceProfile::NonPersistentRam { ram },
            _ => CartridgePersistenceProfile::None,
        };

        CartridgePersistenceMetadata {
            has_battery: self.has_battery,
            has_rtc: self.has_rtc,
            profile,
        }
    }

    pub(in crate::cartridge) fn persistent_state(&self) -> PersistentCartState {
        if !self.has_battery {
            return PersistentCartState::None;
        }

        match (self.ram.as_ref(), self.has_rtc) {
            (Some(ram), true) => PersistentCartState::Mbc3RamRtc {
                ram: ram.clone(),
                rtc: self.rtc_live.into(),
            },
            (Some(ram), false) => PersistentCartState::Mbc3Ram { ram: ram.clone() },
            (None, true) => PersistentCartState::Mbc3Rtc {
                rtc: self.rtc_live.into(),
            },
            (None, false) => PersistentCartState::None,
        }
    }

    pub(in crate::cartridge) fn restore_persistent_state(
        &mut self,
        state: &PersistentCartState,
    ) -> Result<(), CartridgePersistentStateError> {
        match (self.has_battery, self.has_rtc, self.ram.as_mut(), state) {
            (false, _, _, PersistentCartState::None) => Ok(()),
            (
                true,
                true,
                Some(ram),
                PersistentCartState::Mbc3RamRtc {
                    ram: persisted_ram,
                    rtc,
                },
            ) => {
                if ram.len() != persisted_ram.len() {
                    return Err(CartridgePersistentStateError::RamLengthMismatch {
                        expected: ram.len(),
                        actual: persisted_ram.len(),
                    });
                }
                ram.copy_from_slice(persisted_ram);
                self.rtc_live = (*rtc).into();
                self.clear_runtime_rtc_snapshot_state();
                Ok(())
            }
            (true, false, Some(ram), PersistentCartState::Mbc3Ram { ram: persisted_ram }) => {
                if ram.len() != persisted_ram.len() {
                    return Err(CartridgePersistentStateError::RamLengthMismatch {
                        expected: ram.len(),
                        actual: persisted_ram.len(),
                    });
                }
                ram.copy_from_slice(persisted_ram);
                Ok(())
            }
            (true, true, None, PersistentCartState::Mbc3Rtc { rtc }) => {
                self.rtc_live = (*rtc).into();
                self.clear_runtime_rtc_snapshot_state();
                Ok(())
            }
            (true, false, None, PersistentCartState::None) => Ok(()),
            (true, true, Some(_), other) => Err(CartridgePersistentStateError::KindMismatch {
                expected: "Mbc3RamRtc",
                actual: other.kind_name(),
            }),
            (true, false, Some(_), other) => Err(CartridgePersistentStateError::KindMismatch {
                expected: "Mbc3Ram",
                actual: other.kind_name(),
            }),
            (true, true, None, other) => Err(CartridgePersistentStateError::KindMismatch {
                expected: "Mbc3Rtc",
                actual: other.kind_name(),
            }),
            (true, false, None, other) => Err(CartridgePersistentStateError::KindMismatch {
                expected: "None",
                actual: other.kind_name(),
            }),
            (false, _, _, other) => Err(CartridgePersistentStateError::KindMismatch {
                expected: "None",
                actual: other.kind_name(),
            }),
        }
    }
}

impl Mbc3RtcRegister {
    fn public_id(self) -> CartridgeRtcRegister {
        match self {
            Self::Seconds => CartridgeRtcRegister::Seconds,
            Self::Minutes => CartridgeRtcRegister::Minutes,
            Self::Hours => CartridgeRtcRegister::Hours,
            Self::DayLow => CartridgeRtcRegister::DayLow,
            Self::DayHigh => CartridgeRtcRegister::DayHigh,
        }
    }
}

impl Mbc3RamRtcSelect {
    pub(in crate::cartridge) fn from_value(value: u8, variant: Mbc3Variant) -> Self {
        let low_nibble = value & 0x0F;
        match low_nibble {
            0x00..=0x03 => Self::RamBank(low_nibble),
            0x04..=0x07 if variant == Mbc3Variant::Mbc30 => Self::RamBank(low_nibble),
            0x08 => Self::RtcRegister(Mbc3RtcRegister::Seconds),
            0x09 => Self::RtcRegister(Mbc3RtcRegister::Minutes),
            0x0A => Self::RtcRegister(Mbc3RtcRegister::Hours),
            0x0B => Self::RtcRegister(Mbc3RtcRegister::DayLow),
            0x0C => Self::RtcRegister(Mbc3RtcRegister::DayHigh),
            other => Self::ReservedSelector(other),
        }
    }
}
