use crate::debugger::TraceSink;
use crate::external_port::ExternalPortAttachmentKind;
use crate::machine::{Dmg04EndpointState, Machine};
use crate::scheduler::SchedulerPhase;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Dmg04Cable {
    left_machine_index: usize,
    right_machine_index: usize,
}

impl Dmg04Cable {
    pub(crate) const fn new(left_machine_index: usize, right_machine_index: usize) -> Self {
        Self {
            left_machine_index,
            right_machine_index,
        }
    }

    /// Presents both ends of the cable to each console before its serial port advances.
    ///
    /// The clock levels are the ones that the masters reach on this T-cycle, so both consoles shift together. The data levels were latched when the clock fell, at least four T-cycles before the shift. A master that writes `SC` in the low half releases the clock after this point, and the other console sees that edge on the next T-cycle.
    pub(crate) fn prepare_phase<S: TraceSink>(
        &self,
        phase: SchedulerPhase,
        machines: &mut [Machine<S>],
    ) {
        if phase != SchedulerPhase::ExternalEventIngress {
            return;
        }

        let (left, right) =
            indexed_pair_mut(machines, self.left_machine_index, self.right_machine_index);
        let left_state = left.dmg04_endpoint_state();
        let right_state = right.dmg04_endpoint_state();
        let connected = left_state.attached && right_state.attached;
        drive_clock(left, left_state, connected && right_state.drives_clock_low);
        drive_clock(right, right_state, connected && left_state.drives_clock_low);

        // A falling clock has just put a new bit on the line of the console that receives it.
        let left_line = left.dmg04_endpoint_state().output_line;
        let right_line = right.dmg04_endpoint_state().output_line;
        left.set_dmg04_incoming_line(connected.then_some(right_line));
        right.set_dmg04_incoming_line(connected.then_some(left_line));
    }

    pub(crate) fn detach<S: TraceSink>(&self, machines: &mut [Machine<S>]) {
        let (left, right) =
            indexed_pair_mut(machines, self.left_machine_index, self.right_machine_index);
        left.set_external_port_attachment(ExternalPortAttachmentKind::None);
        right.set_external_port_attachment(ExternalPortAttachmentKind::None);
    }
}

fn drive_clock<S: TraceSink>(machine: &mut Machine<S>, state: Dmg04EndpointState, clock_low: bool) {
    if clock_low == state.external_clock_low {
        return;
    }
    if clock_low {
        machine.pull_external_serial_clock_low();
    } else if state.waiting_for_external_clock {
        machine.queue_external_serial_clock();
    } else {
        machine.release_external_serial_clock();
    }
}

fn indexed_pair_mut<T>(slice: &mut [T], left_index: usize, right_index: usize) -> (&mut T, &mut T) {
    assert_ne!(left_index, right_index, "pair indexes must be distinct");
    assert!(
        left_index < slice.len() && right_index < slice.len(),
        "pair indexes must be in bounds",
    );

    if left_index < right_index {
        let (left_half, right_half) = slice.split_at_mut(right_index);
        (&mut left_half[left_index], &mut right_half[0])
    } else {
        let (right_half, left_half) = slice.split_at_mut(left_index);
        (&mut left_half[0], &mut right_half[right_index])
    }
}
