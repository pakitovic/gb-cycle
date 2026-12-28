//! Where a frame ends for a host that shows pictures and plays sound.
//!
//! The PPU marks the end of a frame when it returns to the first dot of line 0. Two situations have
//! no such moment: `STOP` can freeze the PPU, and with the LCD off it does not run. A host still has
//! to present something and keep its pace, so both also end a host frame.

use crate::cpu::CpuExecutionState;
use crate::debugger::TraceSink;
use crate::machine::Machine;
use crate::ppu::PpuVisibleOutputState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameEnd {
    /// The PPU started line 0.
    Boundary,
    /// The CPU entered `STOP` and the panel went blank.
    StopForcedBlank,
    /// The time of a whole frame went by with the LCD off or the CPU in `STOP`.
    WithoutPicture,
}

/// Looks for the end of a console's frame after each of its T-cycles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameEndWatch {
    at_frame_origin: bool,
    previous_cpu_execution_state: CpuExecutionState,
    reached: Option<FrameEnd>,
}

impl FrameEndWatch {
    /// Starts watching from the machine's current state.
    pub fn new<S: TraceSink>(machine: &Machine<S>) -> Self {
        Self {
            at_frame_origin: at_frame_origin(machine),
            previous_cpu_execution_state: machine.cpu().execution_state(),
            reached: None,
        }
    }

    /// Call it after every T-cycle. It keeps the first end that it sees.
    #[inline]
    pub fn observe<S: TraceSink>(&mut self, machine: &Machine<S>) {
        let now_at_frame_origin = at_frame_origin(machine);
        if self.reached.is_none() {
            if now_at_frame_origin && !self.at_frame_origin {
                self.reached = Some(FrameEnd::Boundary);
            } else if stop_forced_blank_started(self.previous_cpu_execution_state, machine) {
                self.reached = Some(FrameEnd::StopForcedBlank);
            }
        }
        self.at_frame_origin = now_at_frame_origin;
        self.previous_cpu_execution_state = machine.cpu().execution_state();
    }

    #[inline]
    pub const fn reached(&self) -> Option<FrameEnd> {
        self.reached
    }
}

/// Whether the CPU has just entered `STOP` and blanked the panel. `STOP` can also freeze the PPU, so
/// a host that waited for the next boundary would keep showing the last picture.
#[inline]
pub fn stop_forced_blank_started<S: TraceSink>(
    previous_cpu_execution_state: CpuExecutionState,
    machine: &Machine<S>,
) -> bool {
    !previous_cpu_execution_state.is_stopped()
        && machine.cpu().execution_state().is_stopped()
        && machine.ppu().snapshot().visible_output == PpuVisibleOutputState::ForcedBlank
}

/// Whether the LCD is off and a whole frame of emulated time has passed since `frame_start_t_cycle`.
///
/// A counter behind the start means that another state was restored, which also ends the frame.
pub fn lcd_off_for_a_whole_frame<S: TraceSink>(
    machine: &Machine<S>,
    frame_start_t_cycle: u64,
) -> bool {
    !machine.ppu().lcd_state().is_enabled() && whole_frame_elapsed(machine, frame_start_t_cycle)
}

fn whole_frame_elapsed<S: TraceSink>(machine: &Machine<S>, frame_start_t_cycle: u64) -> bool {
    machine
        .next_t_cycle()
        .get()
        .checked_sub(frame_start_t_cycle)
        .is_none_or(|elapsed| elapsed >= machine.speed().current_speed().t_cycles_per_frame())
}

#[inline]
fn at_frame_origin<S: TraceSink>(machine: &Machine<S>) -> bool {
    machine.ppu().ly() == 0 && machine.ppu().line_dot() == 0
}

impl<S: TraceSink> Machine<S> {
    /// Steps the console to the end of its frame and says how it ended.
    ///
    /// `after_t_cycle` runs after every T-cycle, with the number of that T-cycle, for work such as
    /// capturing audio or ticking a cartridge clock. The call always returns: a frame that holds an
    /// LCD-off period can last almost two frames, and never longer.
    #[inline(never)]
    pub fn step_frame(&mut self, mut after_t_cycle: impl FnMut(&mut Self, u64)) -> FrameEnd {
        let frame_start_t_cycle = self.next_t_cycle().get();
        let mut watch = FrameEndWatch::new(self);
        loop {
            let t_cycle = self.next_t_cycle().get();
            self.step_t_cycle();
            after_t_cycle(self, t_cycle);
            watch.observe(self);
            if let Some(end) = watch.reached() {
                return end;
            }
            let without_picture =
                !self.ppu().lcd_state().is_enabled() || self.cpu().execution_state().is_stopped();
            if without_picture && whole_frame_elapsed(self, frame_start_t_cycle) {
                return FrameEnd::WithoutPicture;
            }
        }
    }
}

#[cfg(test)]
mod tests;
