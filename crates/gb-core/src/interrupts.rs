use crate::model::ConsoleModel;
use crate::scheduler::{CycleContext, InterruptSource, TCycle};

const INTERRUPT_REQUEST_MASK: u8 = 0x1F;
const INTERRUPT_FLAG_FORCED_HIGH_BITS: u8 = 0xE0;
/// T-cycles after a CGB-family dispatch clears an `IF` bit in which the clear still wins over a new timer or serial request of the same source. Gambatte `tc00_irq_late_retrigger_2` and `start_wait_trigger_int8_read_if_2` show one M-cycle more than on DMG.
const CGB_ACKNOWLEDGE_HOLD_T_CYCLES: u64 = 4;
/// T-cycles after the vector commit in which the acknowledge still wins over a Mode `0` STAT request. Gambatte `late_m0irq_retrigger_2` and `late_m0irq_retrigger_scx1_1` fix the last lost and the first kept T-cycle of both families.
const DMG_MODE0_ACKNOWLEDGE_HOLD_T_CYCLES: u64 = 1;
const CGB_MODE0_ACKNOWLEDGE_HOLD_T_CYCLES: u64 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum InterruptControllerStatus {
    Ready,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct InterruptStartupState {
    pub interrupt_flags: u8,
    pub interrupt_enable: u8,
}

/// The last dispatched source, and the last T-cycle on which its acknowledge still beats a new request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct AcknowledgeHold {
    source: InterruptSource,
    last_t_cycle: TCycle,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct InterruptController {
    console_model: ConsoleModel,
    status: InterruptControllerStatus,
    interrupt_flags: u8,
    interrupt_enable: u8,
    acknowledge_hold: Option<AcknowledgeHold>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct InterruptSaveState {
    console_model: ConsoleModel,
    status: InterruptControllerStatus,
    interrupt_flags: u8,
    interrupt_enable: u8,
    #[serde(default)]
    acknowledge_hold: Option<AcknowledgeHold>,
}

impl InterruptSaveState {
    pub(crate) const fn dynamic_payload_bytes(&self) -> usize {
        0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct InterruptControllerSnapshot {
    pub console_model: ConsoleModel,
    pub status: InterruptControllerStatus,
    pub interrupt_flags: u8,
    pub interrupt_enable: u8,
}

impl InterruptSource {
    pub const fn mask(self) -> u8 {
        match self {
            Self::VBlank => 0x01,
            Self::LcdStat => 0x02,
            Self::Timer => 0x04,
            Self::Serial => 0x08,
            Self::Joypad => 0x10,
        }
    }

    pub const fn vector(self) -> u16 {
        match self {
            Self::VBlank => 0x0040,
            Self::LcdStat => 0x0048,
            Self::Timer => 0x0050,
            Self::Serial => 0x0058,
            Self::Joypad => 0x0060,
        }
    }

    pub const fn highest_priority_from_mask(mask: u8) -> Option<Self> {
        if mask & Self::VBlank.mask() != 0 {
            Some(Self::VBlank)
        } else if mask & Self::LcdStat.mask() != 0 {
            Some(Self::LcdStat)
        } else if mask & Self::Timer.mask() != 0 {
            Some(Self::Timer)
        } else if mask & Self::Serial.mask() != 0 {
            Some(Self::Serial)
        } else if mask & Self::Joypad.mask() != 0 {
            Some(Self::Joypad)
        } else {
            None
        }
    }
}

impl InterruptController {
    pub fn new(console_model: ConsoleModel) -> Self {
        Self {
            console_model,
            status: InterruptControllerStatus::Ready,
            interrupt_flags: 0,
            interrupt_enable: 0,
            acknowledge_hold: None,
        }
    }

    pub fn console_model(&self) -> ConsoleModel {
        self.console_model
    }

    pub fn status(&self) -> InterruptControllerStatus {
        self.status
    }

    pub(crate) fn capture_save_state(&self) -> InterruptSaveState {
        InterruptSaveState {
            console_model: self.console_model,
            status: self.status,
            interrupt_flags: self.interrupt_flags,
            interrupt_enable: self.interrupt_enable,
            acknowledge_hold: self.acknowledge_hold,
        }
    }

    pub(crate) fn restore_save_state(&mut self, state: &InterruptSaveState) {
        self.console_model = state.console_model;
        self.status = state.status;
        self.interrupt_flags = state.interrupt_flags;
        self.interrupt_enable = state.interrupt_enable;
        self.acknowledge_hold = state.acknowledge_hold;
    }

    pub fn read_if(&self) -> u8 {
        INTERRUPT_FLAG_FORCED_HIGH_BITS | self.interrupt_flags
    }

    pub(crate) fn read_if_with_pending_requests(&self, pending_mask: u8) -> u8 {
        INTERRUPT_FLAG_FORCED_HIGH_BITS
            | (self.interrupt_flags | (pending_mask & INTERRUPT_REQUEST_MASK))
    }

    pub fn write_if(&mut self, value: u8) {
        self.interrupt_flags = value & INTERRUPT_REQUEST_MASK;
    }

    pub fn read_ie(&self) -> u8 {
        self.interrupt_enable
    }

    pub fn write_ie(&mut self, value: u8) {
        self.interrupt_enable = value;
    }

    pub fn request(&mut self, source: InterruptSource) {
        self.interrupt_flags |= source.mask();
    }

    pub fn clear(&mut self, source: InterruptSource) {
        self.interrupt_flags &= !source.mask();
    }

    /// Clears the `IF` bit of a dispatched interrupt when the dispatch commits its vector. The clear wins over a timer or serial request raised on the same T-cycle, and `acknowledge_hold` extends it.
    pub(crate) fn complete_acknowledge(
        &mut self,
        source: InterruptSource,
        context: &mut CycleContext,
    ) {
        self.clear(source);
        context.take_interrupt_request(source);
        let hold_t_cycles = match source {
            InterruptSource::LcdStat if self.console_model.is_cgb_family() => {
                CGB_MODE0_ACKNOWLEDGE_HOLD_T_CYCLES
            }
            InterruptSource::LcdStat => DMG_MODE0_ACKNOWLEDGE_HOLD_T_CYCLES,
            _ if self.console_model.is_cgb_family() => CGB_ACKNOWLEDGE_HOLD_T_CYCLES,
            _ => 0,
        };
        self.acknowledge_hold = Some(AcknowledgeHold {
            source,
            last_t_cycle: TCycle::new(context.t_cycle().get() + hold_t_cycles),
        });
    }

    /// Whether a finished STAT dispatch still clears a Mode `0` request raised on `t_cycle`. The other STAT edges have their own order against the acknowledge.
    pub(crate) fn holds_mode0_stat_request(&self, t_cycle: TCycle) -> bool {
        self.acknowledge_hold.is_some_and(|hold| {
            hold.source == InterruptSource::LcdStat && t_cycle <= hold.last_t_cycle
        })
    }

    /// Drops a timer or serial request that a finished dispatch still holds clear.
    pub(crate) fn drop_held_requests(&mut self, context: &mut CycleContext) {
        let Some(hold) = self.acknowledge_hold else {
            return;
        };
        if context.t_cycle() <= hold.last_t_cycle {
            context.take_interrupt_request(hold.source);
        } else {
            self.acknowledge_hold = None;
        }
    }

    pub fn pending_mask(&self) -> u8 {
        self.interrupt_enable & self.interrupt_flags
    }

    pub fn highest_pending(&self) -> Option<InterruptSource> {
        InterruptSource::highest_priority_from_mask(self.pending_mask())
    }

    pub fn apply_startup_state(&mut self, startup_state: InterruptStartupState) {
        self.interrupt_flags = startup_state.interrupt_flags & INTERRUPT_REQUEST_MASK;
        self.interrupt_enable = startup_state.interrupt_enable;
        self.acknowledge_hold = None;
    }

    pub fn snapshot(&self) -> InterruptControllerSnapshot {
        InterruptControllerSnapshot {
            console_model: self.console_model,
            status: self.status,
            interrupt_flags: self.interrupt_flags,
            interrupt_enable: self.interrupt_enable,
        }
    }

    pub fn scheduler_trace_message(&self, context: &CycleContext) -> String {
        format!(
            "t_cycle={} phase={} console_model={:?} status={:?} if={:#04X} ie={:#04X}",
            context.t_cycle().get(),
            context.phase(),
            self.console_model,
            self.status,
            self.read_if(),
            self.read_ie(),
        )
    }
}

#[cfg(test)]
mod tests;
