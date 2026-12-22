use super::*;

impl NoMbcCartridge {
    pub(in crate::cartridge) fn describe_external_access(
        &self,
        address: u16,
    ) -> CartridgeExternalAccessInfo {
        let has_ram = self.ram.is_some();

        CartridgeExternalAccessInfo::new(
            address,
            CartridgeExternalTarget::LinearRam,
            if has_ram {
                CartridgeExternalAvailability::Accessible
            } else {
                CartridgeExternalAvailability::Absent
            },
            if has_ram {
                CartridgeExternalReadBehavior::Storage
            } else {
                CartridgeExternalReadBehavior::FallbackValue(RAM_ABSENT_READ_VALUE)
            },
            if has_ram {
                CartridgeExternalWriteBehavior::Storage
            } else {
                CartridgeExternalWriteBehavior::Ignored
            },
        )
    }

    pub(in crate::cartridge) fn read_rom(&self, address: u16) -> u8 {
        self.rom
            .get(address as usize)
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

        let address = address as usize;
        Some(CartridgeMappedRomWindow::rom(
            address / 0x4000,
            0x4000,
            address % 0x4000,
        ))
    }

    pub(in crate::cartridge) fn write_rom(&mut self, _address: u16, _value: u8) {}

    pub(in crate::cartridge) fn read_ram(&self, address: u16) -> u8 {
        self.ram.as_ref().map_or(RAM_ABSENT_READ_VALUE, |ram| {
            ram[Self::ram_offset(address, ram.len())]
        })
    }

    pub(in crate::cartridge) fn write_ram(&mut self, address: u16, value: u8) {
        if let Some(ram) = &mut self.ram {
            let offset = Self::ram_offset(address, ram.len());
            ram[offset] = value;
        }
    }

    /// A chip smaller than the 8 KiB `0xA000-0xBFFF` window leaves the upper
    /// address lines unconnected, so its contents repeat across the window.
    fn ram_offset(address: u16, ram_len: usize) -> usize {
        (address - 0xA000) as usize % ram_len
    }

    #[allow(dead_code)]
    pub(in crate::cartridge) fn has_battery(&self) -> bool {
        self.has_battery
    }

    pub(in crate::cartridge) fn persistence_metadata(&self) -> CartridgePersistenceMetadata {
        let profile = match self.ram.as_ref() {
            Some(ram) if self.has_battery => CartridgePersistenceProfile::PersistentRam {
                ram: CartridgeRamPayloadKind::Linear {
                    byte_len: ram.len(),
                },
            },
            Some(ram) => CartridgePersistenceProfile::NonPersistentRam {
                ram: CartridgeRamPayloadKind::Linear {
                    byte_len: ram.len(),
                },
            },
            None => CartridgePersistenceProfile::None,
        };

        CartridgePersistenceMetadata {
            has_battery: self.has_battery,
            has_rtc: false,
            profile,
        }
    }

    pub(in crate::cartridge) fn persistent_state(&self) -> PersistentCartState {
        if self.has_battery {
            self.ram
                .as_ref()
                .map(|ram| PersistentCartState::NoMbcRam { ram: ram.clone() })
                .unwrap_or(PersistentCartState::None)
        } else {
            PersistentCartState::None
        }
    }

    pub(in crate::cartridge) fn restore_persistent_state(
        &mut self,
        state: &PersistentCartState,
    ) -> Result<(), CartridgePersistentStateError> {
        match (self.has_battery, self.ram.as_mut(), state) {
            (false, _, PersistentCartState::None) | (true, None, PersistentCartState::None) => {
                Ok(())
            }
            (true, Some(ram), PersistentCartState::NoMbcRam { ram: persisted_ram }) => {
                if ram.len() != persisted_ram.len() {
                    return Err(CartridgePersistentStateError::RamLengthMismatch {
                        expected: ram.len(),
                        actual: persisted_ram.len(),
                    });
                }
                ram.copy_from_slice(persisted_ram);
                Ok(())
            }
            (true, Some(_), other) => Err(CartridgePersistentStateError::KindMismatch {
                expected: "NoMbcRam",
                actual: other.kind_name(),
            }),
            (false, _, other) => Err(CartridgePersistentStateError::KindMismatch {
                expected: "None",
                actual: other.kind_name(),
            }),
            (true, None, other) => Err(CartridgePersistentStateError::KindMismatch {
                expected: "None",
                actual: other.kind_name(),
            }),
        }
    }
}
