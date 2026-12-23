use super::decode::{CbInstructionKind, CpuInstructionKind, Register8Operand};
use super::*;

/// A bus write that the CPU has already put on the bus but whose data the target only latches at the end of the M-cycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CpuAnnouncedWrite {
    pub(crate) address: u16,
    pub(crate) value: u8,
    /// T-cycles left until the write commits. `0` is the T-cycle that commits it.
    pub(crate) t_cycles_to_commit: u8,
}

impl CpuCore {
    /// The write that the current M-cycle performs, visible from the first of its T-cycles.
    ///
    /// Only instruction stores are reported. The `PC` pushes of calls, restarts and interrupt dispatch are not.
    ///
    /// The machine asks on every T-cycle, so the check that rejects the other instructions stays inline and the operand resolution does not.
    #[inline]
    pub(crate) fn announced_write(&self) -> Option<CpuAnnouncedWrite> {
        let CpuExecutionState::Execute { step, t_cycle } = self.execution_state else {
            return None;
        };
        let kind = self.in_flight.kind?;
        if !Self::instruction_can_store(kind) {
            return None;
        }
        self.announced_store(kind, step, t_cycle)
    }

    /// Whether [`Self::store_of_execute_step`] has an arm for `kind`.
    #[inline]
    const fn instruction_can_store(kind: CpuInstructionKind) -> bool {
        matches!(
            kind,
            CpuInstructionKind::StoreRegisterToHl { .. }
                | CpuInstructionKind::StoreImmediateToHl
                | CpuInstructionKind::StoreAToHlWithUpdate { .. }
                | CpuInstructionKind::StoreAToDirectAddress { .. }
                | CpuInstructionKind::StoreAToImmediate16Address
                | CpuInstructionKind::StoreAToHighImmediateAddress
                | CpuInstructionKind::StoreSpToImmediate16
                | CpuInstructionKind::IncrementHlMemory
                | CpuInstructionKind::DecrementHlMemory
                | CpuInstructionKind::PushRegisterPair { .. }
                | CpuInstructionKind::CbPrefixed
        )
    }

    #[inline(never)]
    fn announced_store(
        &self,
        kind: CpuInstructionKind,
        step: u8,
        t_cycle: u8,
    ) -> Option<CpuAnnouncedWrite> {
        let (address, value) = self.store_of_execute_step(kind, step)?;
        Some(CpuAnnouncedWrite {
            address,
            value,
            t_cycles_to_commit: LAST_MACHINE_CYCLE_T.saturating_sub(t_cycle),
        })
    }

    fn store_of_execute_step(&self, kind: CpuInstructionKind, step: u8) -> Option<(u16, u8)> {
        let in_flight = &self.in_flight;
        let a = self.registers.a;
        match (kind, step) {
            (CpuInstructionKind::StoreRegisterToHl { source }, 0) => {
                Some((self.hl(), self.read_register8(source)))
            }
            (CpuInstructionKind::StoreImmediateToHl, 1) => {
                Some((self.hl(), in_flight.operand8_latch))
            }
            (CpuInstructionKind::StoreAToHlWithUpdate { .. }, 0) => Some((self.hl(), a)),
            (CpuInstructionKind::StoreAToDirectAddress { destination }, 0) => {
                Some((self.resolve_direct_address(destination), a))
            }
            (CpuInstructionKind::StoreAToImmediate16Address, 2) => {
                Some((self.resolve_immediate16_address(), a))
            }
            (CpuInstructionKind::StoreAToHighImmediateAddress, 1) => {
                Some((self.resolve_high_immediate_address(), a))
            }
            (CpuInstructionKind::StoreSpToImmediate16, 2) => {
                let [low, _high] = self.registers.sp.to_le_bytes();
                Some((in_flight.operand16_latch, low))
            }
            (CpuInstructionKind::StoreSpToImmediate16, 3) => {
                let [_low, high] = self.registers.sp.to_le_bytes();
                Some((in_flight.operand16_latch.wrapping_add(1), high))
            }
            (CpuInstructionKind::IncrementHlMemory, 1) => {
                Some((self.hl(), in_flight.operand8_latch.wrapping_add(1)))
            }
            (CpuInstructionKind::DecrementHlMemory, 1) => {
                Some((self.hl(), in_flight.operand8_latch.wrapping_sub(1)))
            }
            (CpuInstructionKind::PushRegisterPair { .. }, 1) => {
                let [_low, high] = in_flight.operand16_latch.to_le_bytes();
                Some((self.registers.sp, high))
            }
            (CpuInstructionKind::PushRegisterPair { .. }, 2) => {
                Some((self.registers.sp.wrapping_sub(1), in_flight.operand8_latch))
            }
            (CpuInstructionKind::CbPrefixed, 2) => match in_flight.cb_instruction_kind {
                Some(CbInstructionKind::BitTest { .. }) | None => None,
                Some(kind) if kind.target() == Register8Operand::IndirectHl => {
                    Some((self.hl(), in_flight.operand8_latch))
                }
                Some(_) => None,
            },
            _ => None,
        }
    }
}
