use crate::cpu::{CpuAddressEvent, CpuAddressEventKind, CpuAddressUpdateDirection};
use crate::ppu::{OamCorruptionEventKind, Ppu, PpuAccessMode};

use super::{Bus, BusAccessKind, BusArbitrationState, BusBlockReason, BusRegion};

impl Bus {
    pub(crate) fn route_cpu_address_event(
        &mut self,
        event: CpuAddressEvent,
        state: &BusArbitrationState,
        ppu: &mut Ppu,
    ) {
        if !self.console_model.is_dmg_family() {
            return;
        }

        if let Some(address) = self.accepted_oam_write_address(event, state, ppu) {
            ppu.apply_accepted_oam_write_corruption(address, self.oam.bytes_mut());
        } else if let Some(address) = self.ppu_blocked_oam_read_address(event, state) {
            ppu.apply_addressed_oam_read_corruption(address, self.oam.bytes_mut());
        }

        let Some(kind) = self.classify_oam_corruption_event(event, state) else {
            return;
        };

        let _ = ppu.apply_oam_corruption_event(kind, self.oam.bytes_mut());
    }

    fn accepted_oam_write_address(
        &self,
        event: CpuAddressEvent,
        state: &BusArbitrationState,
        ppu: &Ppu,
    ) -> Option<u16> {
        if !matches!(
            event.kind,
            CpuAddressEventKind::Write | CpuAddressEventKind::WriteWithIncDec
        ) {
            return None;
        }

        let address = event
            .access_address
            .filter(|address| address_may_hit_oam_corruption(*address))?;
        let write_state = state.with_ppu(ppu.cpu_oam_write_bus_state());
        let resolution = self.resolve_access(BusAccessKind::Write, address, &write_state, None);

        (resolution.target().region() == BusRegion::Oam
            && resolution.disposition().blocked_reason().is_none())
        .then_some(address)
    }

    /// The address of a read that the PPU keeps out of OAM. OAM DMA hides OAM first, so its reads do not count.
    fn ppu_blocked_oam_read_address(
        &self,
        event: CpuAddressEvent,
        state: &BusArbitrationState,
    ) -> Option<u16> {
        if !matches!(
            event.kind,
            CpuAddressEventKind::Read | CpuAddressEventKind::ReadWithIncDec
        ) {
            return None;
        }

        let address = event
            .access_address
            .filter(|address| address_may_hit_oam_corruption(*address))?;
        let resolution = self.resolve_access(BusAccessKind::Read, address, state, None);

        (resolution.target().region() == BusRegion::Oam
            && resolution
                .disposition()
                .blocked_reason()
                .is_some_and(ppu_scan_blocks_oam))
        .then_some(address)
    }

    fn classify_oam_corruption_event(
        &self,
        event: CpuAddressEvent,
        state: &BusArbitrationState,
    ) -> Option<OamCorruptionEventKind> {
        match event.kind {
            CpuAddressEventKind::IncDec => {
                let glitched_address = idu_glitched_address(event)?;
                if self.idu_event_reaches_oam(glitched_address, state) {
                    Some(OamCorruptionEventKind::Write)
                } else {
                    None
                }
            }
            CpuAddressEventKind::Read
            | CpuAddressEventKind::Write
            | CpuAddressEventKind::ReadWithIncDec
            | CpuAddressEventKind::WriteWithIncDec => {
                let access_address = event.access_address?;
                let idu_may_hit_oam_corruption = matches!(
                    event.kind,
                    CpuAddressEventKind::ReadWithIncDec | CpuAddressEventKind::WriteWithIncDec
                ) && idu_glitched_address(event)
                    .is_some_and(address_may_hit_oam_corruption);

                if !address_may_hit_oam_corruption(access_address) && !idu_may_hit_oam_corruption {
                    return None;
                }

                let access_hits_corruption = if address_may_hit_oam_corruption(access_address) {
                    let access_kind = access_kind_for_cpu_address_event(event.kind);
                    let resolution = self.resolve_access(access_kind, access_address, state, None);

                    match resolution.target().region() {
                        BusRegion::Oam
                            if resolution
                                .disposition()
                                .blocked_reason()
                                .is_some_and(ppu_scan_blocks_oam) =>
                        {
                            true
                        }
                        BusRegion::Unusable
                            if access_kind == BusAccessKind::Write
                                && state.ppu.is_lcd_enabled()
                                && state.ppu.mode() == PpuAccessMode::OamScan =>
                        {
                            true
                        }
                        BusRegion::Unusable
                            if access_kind == BusAccessKind::Read
                                && state.ppu.is_lcd_enabled()
                                && state.ppu.mode() == PpuAccessMode::OamScan
                                && resolution.disposition().blocked_reason()
                                    == Some(BusBlockReason::UnusableRegionDuringOamBlock) =>
                        {
                            true
                        }
                        _ => false,
                    }
                } else {
                    false
                };

                let idu_hits_corruption = matches!(
                    event.kind,
                    CpuAddressEventKind::ReadWithIncDec | CpuAddressEventKind::WriteWithIncDec
                ) && idu_glitched_address(event)
                    .is_some_and(|address| self.idu_event_reaches_oam(address, state));

                if access_hits_corruption || idu_hits_corruption {
                    Some(oam_corruption_event_kind(event.kind))
                } else {
                    None
                }
            }
        }
    }

    fn idu_event_reaches_oam(&self, address: u16, state: &BusArbitrationState) -> bool {
        let _ = state;
        self.console_model.is_dmg_family() && address_may_hit_oam_corruption(address)
    }
}

/// The bus already reports Mode `3` while the scan drives the last row, so both reasons can belong to the scan. The PPU decides from its own dot whether a row is still driven.
fn ppu_scan_blocks_oam(reason: BusBlockReason) -> bool {
    matches!(
        reason,
        BusBlockReason::PpuOamBlockedDuringMode2 | BusBlockReason::PpuOamBlockedDuringMode3
    )
}

fn access_kind_for_cpu_address_event(kind: CpuAddressEventKind) -> BusAccessKind {
    match kind {
        CpuAddressEventKind::Read | CpuAddressEventKind::ReadWithIncDec => BusAccessKind::Read,
        CpuAddressEventKind::Write | CpuAddressEventKind::WriteWithIncDec => BusAccessKind::Write,
        CpuAddressEventKind::IncDec => {
            unreachable!("pure IDU events do not have an ordinary bus access kind")
        }
    }
}

fn oam_corruption_event_kind(kind: CpuAddressEventKind) -> OamCorruptionEventKind {
    match kind {
        CpuAddressEventKind::Read => OamCorruptionEventKind::Read,
        CpuAddressEventKind::Write => OamCorruptionEventKind::Write,
        CpuAddressEventKind::IncDec => OamCorruptionEventKind::Write,
        CpuAddressEventKind::ReadWithIncDec => OamCorruptionEventKind::ReadWithIncDec,
        CpuAddressEventKind::WriteWithIncDec => OamCorruptionEventKind::WriteWithIncDec,
    }
}

fn idu_glitched_address(event: CpuAddressEvent) -> Option<u16> {
    let driven_address = event.idu_address?;
    match event.update_direction? {
        CpuAddressUpdateDirection::Increment => Some(driven_address.wrapping_sub(1)),
        CpuAddressUpdateDirection::Decrement => Some(driven_address.wrapping_add(1)),
    }
}

#[inline(always)]
fn address_may_hit_oam_corruption(address: u16) -> bool {
    (address & 0xFF00) == 0xFE00
}

#[cfg(test)]
mod tests {
    use super::address_may_hit_oam_corruption;

    #[test]
    fn address_may_hit_oam_corruption_matches_the_fe_page_only() {
        assert!(address_may_hit_oam_corruption(0xFE00));
        assert!(address_may_hit_oam_corruption(0xFE9F));
        assert!(address_may_hit_oam_corruption(0xFEFF));
        assert!(!address_may_hit_oam_corruption(0xFDFF));
        assert!(!address_may_hit_oam_corruption(0xFF00));
    }
}
