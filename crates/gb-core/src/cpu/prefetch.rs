use super::*;

/// Opcode fetches that VRAM DMA separates from their execution. See `docs/hardware/CPU.md`.
impl CpuCore {
    /// Whether this T-cycle ends the first M-cycle of an instruction or of an interrupt dispatch, the only point where the CPU gives the bus to VRAM DMA.
    pub(crate) fn yields_bus_to_vram_dma(&self) -> bool {
        matches!(
            self.execution_state,
            CpuExecutionState::FetchOpcode {
                t_cycle: LAST_MACHINE_CYCLE_T
            } | CpuExecutionState::ServiceInterrupt {
                step: 0,
                t_cycle: LAST_MACHINE_CYCLE_T,
                ..
            }
        )
    }

    /// Whether this T-cycle ends the first idle M-cycle of `HALT`, in which the CPU still reads the next opcode.
    pub(crate) fn ends_halt_opcode_read(&self) -> bool {
        matches!(self.execution_state, CpuExecutionState::Halted)
            && self.halt_bug_window_t_cycles == 1
    }

    /// Whether `HALT` read the next opcode and then found no reason to go on.
    pub(crate) fn halt_sleep_started(&self) -> bool {
        matches!(self.execution_state, CpuExecutionState::Halted)
            && self.halt_bug_window_t_cycles == 0
    }

    /// Address of the opcode that the CPU reads on this M-cycle, if it reads one that is not latched yet.
    pub(crate) fn prefetch_address(&self) -> Option<u16> {
        (matches!(
            self.execution_state,
            CpuExecutionState::FetchOpcode { .. } | CpuExecutionState::Halted
        ) && self.prefetched_opcode.is_none())
        .then_some(self.registers.pc)
    }

    /// Latches the opcode read at [`Self::prefetch_address`] and leaves its execution for later.
    ///
    /// `HALT` does not advance `PC` in this read, so the byte is read again after it executes, as in the `HALT` bug.
    pub(crate) fn store_prefetched_opcode(&mut self, opcode: u8) {
        let committed = matches!(self.execution_state, CpuExecutionState::Halted);
        if !committed && !self.consume_halt_bug_pending() {
            self.registers.pc = self.registers.pc.wrapping_add(1);
        }
        self.prefetched_opcode = Some(CpuPrefetchedOpcode { opcode, committed });
    }

    /// Drops the opcode read of a `HALT` that did not put the CPU to sleep.
    pub(crate) fn discard_halt_opcode(&mut self) {
        if self.has_committed_opcode() {
            self.prefetched_opcode = None;
        }
    }

    /// Makes the padding byte of the `STOP` that switched the speed the next opcode.
    pub(crate) fn prefetch_stop_padding_byte(&mut self, committed: bool) {
        self.prefetched_opcode = Some(CpuPrefetchedOpcode {
            opcode: self.in_flight.operand8_latch,
            committed,
        });
    }

    pub(super) fn has_committed_opcode(&self) -> bool {
        self.prefetched_opcode
            .is_some_and(|prefetched| prefetched.committed)
    }

    /// A committed opcode needs no fetch M-cycle after the wake.
    pub(super) fn first_fetch_after_sleep(&self, t_cycle: u8) -> CpuExecutionState {
        CpuExecutionState::FetchOpcode {
            t_cycle: if self.has_committed_opcode() {
                LAST_MACHINE_CYCLE_T
            } else {
                t_cycle
            },
        }
    }
}
