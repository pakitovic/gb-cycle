use crate::cartridge::{CartridgeExternalAccessInfo, CartridgeSlot};
use crate::scheduler::TCycle;

use super::{
    BLOCKED_READ_VALUE, Bus, BusAccessDisposition, BusAccessKind, BusAccessResolution,
    BusAddressInfo, BusArbitrationState, BusBlockReason, BusIoReadView, BusIoWriteView, BusRegion,
    BusRequester, DmaConflictEffect, DmaCpuAccessPolicy,
};

const HOT_CPU_TIMED_ROM_BANK0_END: u16 = 0x3FFF;
const HOT_CPU_TIMED_ROM_BANKN_START: u16 = 0x4000;
const HOT_CPU_TIMED_ROM_END: u16 = 0x7FFF;
const HOT_CPU_TIMED_EXTERNAL_START: u16 = 0xA000;
const HOT_CPU_TIMED_EXTERNAL_END: u16 = 0xBFFF;
const HOT_CPU_TIMED_WRAM_START: u16 = 0xC000;
const HOT_CPU_TIMED_WRAM_ECHO_END: u16 = 0xFDFF;

/// Where a CPU access lands when OAM DMA owns the bus it needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CpuDmaConflict {
    target_address: u16,
    effect: DmaConflictEffect,
    write_lost: Option<BusBlockReason>,
}

impl Bus {
    // Public observability is CPU-visible. This surface is mapping-aware and
    // layers live boot, DMA, PPU, MMIO-owner, and cartridge state on top of
    // the static address-only `Bus::decode_address()` classification. The
    // runtime still resolves other bus masters through the shared internal
    // requester-aware arbitration path.
    pub fn resolve_access(
        &self,
        kind: BusAccessKind,
        address: u16,
        state: &BusArbitrationState,
        cartridge: Option<&CartridgeSlot>,
    ) -> BusAccessResolution {
        self.resolve_requester_access(BusRequester::Cpu, kind, address, state, cartridge)
    }

    pub(crate) fn resolve_requester_access(
        &self,
        requester: BusRequester,
        kind: BusAccessKind,
        address: u16,
        state: &BusArbitrationState,
        cartridge: Option<&CartridgeSlot>,
    ) -> BusAccessResolution {
        let nominal_target = self.resolve_nominal_target(kind, address, state);
        let nominal_disposition =
            self.evaluate_access_policy(requester, kind, nominal_target, state);
        let nominal_cartridge_external =
            self.describe_cartridge_external_access(nominal_target, cartridge);

        if let Some(conflict) = self.cpu_dma_conflict(requester, nominal_target, state) {
            let target = self.resolve_nominal_target(kind, conflict.target_address, state);
            let disposition = match (kind, conflict.write_lost) {
                (BusAccessKind::Write, Some(reason)) => {
                    BusAccessDisposition::IgnoredWrite { reason }
                }
                _ => BusAccessDisposition::Allowed,
            };
            let cartridge_external = self.describe_cartridge_external_access(target, cartridge);
            return BusAccessResolution::new(
                requester,
                kind,
                address,
                nominal_target,
                target,
                nominal_cartridge_external,
                cartridge_external,
                nominal_disposition,
                disposition,
            )
            .with_dma_conflict_effect(conflict.effect);
        }

        BusAccessResolution::new(
            requester,
            kind,
            address,
            nominal_target,
            nominal_target,
            nominal_cartridge_external,
            nominal_cartridge_external,
            nominal_disposition,
            nominal_disposition,
        )
    }

    #[cfg(test)]
    pub(crate) fn read(&mut self, address: u16) -> u8 {
        self.read_with_context(
            address,
            BusRequester::Cpu,
            &BusArbitrationState::default(),
            None,
            BusIoReadView::default(),
        )
    }

    /// Limited partial-harness entry point for fixture setup and storage
    /// inspection.
    ///
    /// This does not provide live MMIO owners, so public runtime access must
    /// still go through `Machine::read_bus`.
    pub fn read_partial_harness_with_cartridge(
        &mut self,
        address: u16,
        requester: BusRequester,
        state: &BusArbitrationState,
        cartridge: Option<&CartridgeSlot>,
    ) -> u8 {
        self.read_with_context(
            address,
            requester,
            state,
            cartridge,
            BusIoReadView::default(),
        )
    }

    pub(crate) fn read_with_context(
        &mut self,
        address: u16,
        requester: BusRequester,
        state: &BusArbitrationState,
        cartridge: Option<&CartridgeSlot>,
        io: BusIoReadView<'_>,
    ) -> u8 {
        let resolution = self.resolve_requester_access(
            requester,
            BusAccessKind::Read,
            address,
            state,
            cartridge,
        );

        match resolution.disposition() {
            BusAccessDisposition::Allowed => {
                let value = self.perform_allowed_read(resolution.target(), cartridge, io);
                self.apply_dma_conflict_read_effect(resolution);
                value
            }
            BusAccessDisposition::BlockedRead { value, .. } => value,
            BusAccessDisposition::IgnoredWrite { .. } => {
                panic!("read path received write-only access disposition")
            }
        }
    }

    pub(crate) fn read_with_t_cycle_context(
        &mut self,
        address: u16,
        requester: BusRequester,
        state: &BusArbitrationState,
        t_cycle: TCycle,
        mut cartridge: Option<&mut CartridgeSlot>,
        io: BusIoReadView<'_>,
    ) -> u8 {
        if let Some(value) =
            self.try_read_timed_fast_path(address, requester, state, t_cycle, &mut cartridge)
        {
            return value;
        }

        let resolution = self.resolve_requester_access(
            requester,
            BusAccessKind::Read,
            address,
            state,
            cartridge.as_deref(),
        );

        match resolution.disposition() {
            BusAccessDisposition::Allowed => {
                let value =
                    self.perform_allowed_read_timed(resolution.target(), t_cycle, cartridge, io);
                self.apply_dma_conflict_read_effect(resolution);
                value
            }
            BusAccessDisposition::BlockedRead { value, .. } => value,
            BusAccessDisposition::IgnoredWrite { .. } => {
                panic!("read path received write-only access disposition")
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn write(&mut self, address: u16, value: u8) {
        self.write_with_context(
            address,
            value,
            BusRequester::Cpu,
            &BusArbitrationState::default(),
            None,
            BusIoWriteView::default(),
        );
    }

    /// Limited partial-harness entry point for fixture setup and storage
    /// inspection.
    ///
    /// This does not provide live MMIO owners, so public runtime access must
    /// still go through `Machine::write_bus`.
    pub fn write_partial_harness_with_cartridge(
        &mut self,
        address: u16,
        value: u8,
        requester: BusRequester,
        state: &BusArbitrationState,
        cartridge: Option<&mut CartridgeSlot>,
    ) {
        self.write_with_context(
            address,
            value,
            requester,
            state,
            cartridge,
            BusIoWriteView::default(),
        );
    }

    pub(crate) fn write_with_context(
        &mut self,
        address: u16,
        value: u8,
        requester: BusRequester,
        state: &BusArbitrationState,
        cartridge: Option<&mut CartridgeSlot>,
        io: BusIoWriteView<'_>,
    ) {
        let resolution = self.resolve_requester_access(
            requester,
            BusAccessKind::Write,
            address,
            state,
            cartridge.as_deref(),
        );

        match resolution.disposition() {
            BusAccessDisposition::Allowed => {
                let value = self.dma_conflict_written_value(resolution, value);
                self.perform_allowed_write(resolution.target(), value, cartridge, io)
            }
            BusAccessDisposition::IgnoredWrite { .. } => {}
            BusAccessDisposition::BlockedRead { .. } => {
                panic!("write path received read-only access disposition")
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn write_with_t_cycle_context(
        &mut self,
        address: u16,
        value: u8,
        requester: BusRequester,
        state: &BusArbitrationState,
        t_cycle: TCycle,
        mut cartridge: Option<&mut CartridgeSlot>,
        io: BusIoWriteView<'_>,
    ) {
        if self.try_write_timed_fast_path(address, value, requester, state, t_cycle, &mut cartridge)
        {
            return;
        }

        let resolution = self.resolve_requester_access(
            requester,
            BusAccessKind::Write,
            address,
            state,
            cartridge.as_deref(),
        );

        match resolution.disposition() {
            BusAccessDisposition::Allowed => {
                let value = self.dma_conflict_written_value(resolution, value);
                self.perform_allowed_write_timed(resolution.target(), value, t_cycle, cartridge, io)
            }
            BusAccessDisposition::IgnoredWrite { .. } => {}
            BusAccessDisposition::BlockedRead { .. } => {
                panic!("write path received read-only access disposition")
            }
        }
    }

    /// Resolves CPU accesses that collide with OAM DMA on a shared bus.
    ///
    /// The transferred byte is what both the CPU and OAM see on that bus, so
    /// CPU reads return the OAM byte being filled and CPU writes land on it
    /// instead of reaching their nominal target. See `docs/hardware/DMA.md` for
    /// the evidence behind each model-specific effect.
    fn cpu_dma_conflict(
        &self,
        requester: BusRequester,
        nominal_target: BusAddressInfo,
        state: &BusArbitrationState,
    ) -> Option<CpuDmaConflict> {
        if requester != BusRequester::Cpu {
            return None;
        }

        let source_address = state.dma.cpu_conflict_source_address()?;
        let transferred_byte = |effect, write_lost| {
            state
                .dma
                .cpu_conflict_oam_address()
                .map(|target_address| CpuDmaConflict {
                    target_address,
                    effect,
                    write_lost,
                })
        };
        let hits_cartridge = matches!(
            nominal_target.region(),
            BusRegion::CartridgeRomBank0
                | BusRegion::CartridgeRomBankN
                | BusRegion::CartridgeExternal
        );
        let hits_wram = matches!(
            nominal_target.region(),
            BusRegion::WramBank0 | BusRegion::WramBankN | BusRegion::EchoRam
        );

        match state.dma.cpu_access_policy() {
            DmaCpuAccessPolicy::ExternalBusBlocked if hits_cartridge || hits_wram => {
                let effect = if source_address >= HOT_CPU_TIMED_WRAM_START {
                    DmaConflictEffect::MaskOnWrite
                } else {
                    DmaConflictEffect::Store
                };
                transferred_byte(effect, None)
            }
            DmaCpuAccessPolicy::ExternalBusOnlyBlocked if hits_cartridge => {
                transferred_byte(DmaConflictEffect::Store, None)
            }
            // The CGB WRAM bus stays with the CPU, but its A12 line follows the
            // DMA source address, so the access can reach the other 4 KiB half.
            DmaCpuAccessPolicy::ExternalBusOnlyBlocked if hits_wram => Some(CpuDmaConflict {
                target_address: HOT_CPU_TIMED_WRAM_START
                    | (source_address & 0x1000)
                    | (nominal_target.address() & 0x0FFF),
                effect: DmaConflictEffect::Store,
                write_lost: None,
            }),
            DmaCpuAccessPolicy::WramBusBlocked if hits_wram => transferred_byte(
                DmaConflictEffect::Store,
                Some(BusBlockReason::DmaWramBusConflict),
            ),
            DmaCpuAccessPolicy::VideoBusBlocked if nominal_target.region() == BusRegion::Vram => {
                let effect = if self.console_model.is_cgb_family() {
                    DmaConflictEffect::Clear
                } else {
                    DmaConflictEffect::Store
                };
                transferred_byte(effect, None)
            }
            _ => None,
        }
    }

    fn apply_dma_conflict_read_effect(&mut self, resolution: BusAccessResolution) {
        if resolution.dma_conflict_effect() == DmaConflictEffect::Clear {
            self.oam
                .write(resolution.target().region_offset() as usize, 0);
        }
    }

    fn dma_conflict_written_value(&self, resolution: BusAccessResolution, value: u8) -> u8 {
        match resolution.dma_conflict_effect() {
            DmaConflictEffect::Store => value,
            effect => effect.written_value(
                self.oam.read(resolution.target().region_offset() as usize),
                value,
            ),
        }
    }

    fn try_read_timed_fast_path(
        &self,
        address: u16,
        requester: BusRequester,
        state: &BusArbitrationState,
        t_cycle: TCycle,
        cartridge: &mut Option<&mut CartridgeSlot>,
    ) -> Option<u8> {
        if requester != BusRequester::Cpu
            || state.dma.cpu_access_policy() != DmaCpuAccessPolicy::Unrestricted
            || state.boot_rom.overlays_read(address)
        {
            return None;
        }

        match address {
            0x0000..=HOT_CPU_TIMED_ROM_END => Some(match cartridge.as_deref_mut() {
                Some(cartridge) => cartridge.read_rom(address),
                None => BLOCKED_READ_VALUE,
            }),
            HOT_CPU_TIMED_EXTERNAL_START..=HOT_CPU_TIMED_EXTERNAL_END => {
                Some(match cartridge.as_deref_mut() {
                    Some(cartridge) => cartridge.read_ram_timed(address, t_cycle),
                    None => BLOCKED_READ_VALUE,
                })
            }
            HOT_CPU_TIMED_WRAM_START..=HOT_CPU_TIMED_WRAM_ECHO_END => Some(self.wram.read(address)),
            _ => None,
        }
    }

    fn try_write_timed_fast_path(
        &mut self,
        address: u16,
        value: u8,
        requester: BusRequester,
        state: &BusArbitrationState,
        t_cycle: TCycle,
        cartridge: &mut Option<&mut CartridgeSlot>,
    ) -> bool {
        if requester != BusRequester::Cpu
            || state.dma.cpu_access_policy() != DmaCpuAccessPolicy::Unrestricted
        {
            return false;
        }

        match address {
            0x0000..=HOT_CPU_TIMED_ROM_BANK0_END
            | HOT_CPU_TIMED_ROM_BANKN_START..=HOT_CPU_TIMED_ROM_END
            | HOT_CPU_TIMED_EXTERNAL_START..=HOT_CPU_TIMED_EXTERNAL_END => {
                let target = self.decode_address(address);
                self.write_cartridge_target_timed(
                    target.address(),
                    target.region(),
                    value,
                    t_cycle,
                    cartridge.as_deref_mut(),
                );
                true
            }
            HOT_CPU_TIMED_WRAM_START..=HOT_CPU_TIMED_WRAM_ECHO_END => {
                self.wram.write(address, value);
                true
            }
            _ => false,
        }
    }

    fn resolve_nominal_target(
        &self,
        kind: BusAccessKind,
        address: u16,
        state: &BusArbitrationState,
    ) -> BusAddressInfo {
        self.router.resolve_nominal_target(kind, address, state)
    }

    fn describe_cartridge_external_access(
        &self,
        target: BusAddressInfo,
        cartridge: Option<&CartridgeSlot>,
    ) -> Option<CartridgeExternalAccessInfo> {
        if target.region() != BusRegion::CartridgeExternal {
            return None;
        }

        Some(cartridge.map_or_else(
            || CartridgeExternalAccessInfo::no_device(target.address()),
            |cartridge| cartridge.describe_external_access(target.address()),
        ))
    }
}
