use super::*;

/// How many T-cycles before its commit a CPU write already reaches each window comparator.
///
/// Our pixel pipeline puts a `WX` match on the same dot as hardware, but the scheduler commits a CPU write at the end of the M-cycle, after the hardware comparators have seen it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct WindowComparatorLeads {
    enable: u8,
    wx: u8,
    wy_frame_latch: u8,
    /// `None` when the comparator sees the write only after it commits, see [`Ppu::window_live_wy`].
    live_wy: Option<u8>,
}

const DMG_WINDOW_COMPARATOR_LEADS: WindowComparatorLeads = WindowComparatorLeads {
    enable: 3,
    wx: 2,
    wy_frame_latch: 2,
    live_wy: Some(1),
};
const CGB_WINDOW_COMPARATOR_LEADS: WindowComparatorLeads = WindowComparatorLeads {
    enable: 1,
    wx: 1,
    wy_frame_latch: 1,
    live_wy: None,
};
const CGB_DOUBLE_SPEED_WINDOW_COMPARATOR_LEADS: WindowComparatorLeads = WindowComparatorLeads {
    enable: 3,
    wx: 3,
    wy_frame_latch: 3,
    live_wy: Some(1),
};

/// Line dots on which the frame latch compares `WY` with the current line and with the next one.
const WINDOW_FRAME_LATCH_CURRENT_LINE_DOT: u16 = 450;
const WINDOW_FRAME_LATCH_NEXT_LINE_DOT: u16 = 454;
/// First line dot of the live `WY` comparison. On the dots before it the CGB family still sees the `WY` of the previous line.
const WINDOW_LIVE_WY_FIRST_DOT: u16 = 3;

impl Ppu {
    /// Tells the PPU about the write that the CPU is performing, so that the window comparators can see it before it commits. The value only holds for the next dot.
    pub(crate) fn set_announced_cpu_write(&mut self, write: Option<CpuAnnouncedWrite>) {
        self.runtime.window_state.announced_cpu_write = write;
    }

    fn window_comparator_leads(&self) -> WindowComparatorLeads {
        if self.console_model.is_dmg_family() {
            DMG_WINDOW_COMPARATOR_LEADS
        } else if self.runtime.stat_state.cpu_double_speed {
            CGB_DOUBLE_SPEED_WINDOW_COMPARATOR_LEADS
        } else {
            CGB_WINDOW_COMPARATOR_LEADS
        }
    }

    /// Dots between the first one that sees an `LCDC.5` write and the first one that starts after its commit.
    pub(in crate::ppu) fn window_enable_write_lead_dots(&self) -> u16 {
        let lead_t_cycles = u16::from(self.window_comparator_leads().enable) + 1;
        if self.runtime.stat_state.cpu_double_speed {
            lead_t_cycles / 2
        } else {
            lead_t_cycles
        }
    }

    fn register_with_announced_write(&self, register: PpuRegister, committed: u8, lead: u8) -> u8 {
        match self.runtime.window_state.announced_cpu_write {
            Some(write)
                if write.t_cycles_to_commit <= lead
                    && PpuRegister::from_address(write.address) == Some(register) =>
            {
                write.value
            }
            _ => committed,
        }
    }

    /// `LCDC.5` as the window comparators see it on this dot.
    pub(in crate::ppu) fn window_comparator_enabled(&self) -> bool {
        let lead = self.window_comparator_leads().enable;
        self.register_with_announced_write(PpuRegister::Lcdc, self.lcdc, lead)
            & LCDC_WINDOW_ENABLE_BIT
            != 0
    }

    /// `WX` as the window comparators see it on this dot.
    pub(in crate::ppu) fn window_comparator_wx(&self) -> u8 {
        let lead = self.window_comparator_leads().wx;
        self.register_with_announced_write(PpuRegister::Wx, self.wx, lead)
    }

    fn window_frame_latch_wy(&self) -> u8 {
        let lead = self.window_comparator_leads().wy_frame_latch;
        self.register_with_announced_write(PpuRegister::Wy, self.wy, lead)
    }

    /// `WY` as the comparator of the current line sees it on this dot. At normal speed the CGB family sees a write two dots after the commit.
    fn window_live_wy(&self) -> u8 {
        match self.window_comparator_leads().live_wy {
            Some(lead) => self.register_with_announced_write(PpuRegister::Wy, self.wy, lead),
            None => self.runtime.window_state.wy_history[1],
        }
    }

    /// Runs the `WY` comparators for this dot.
    ///
    /// A match with `LCDC.5` set on any dot of a visible line keeps the window available for the rest of the frame, whatever `WY` holds later.
    pub(in crate::ppu) fn advance_window_wy_comparators(&mut self) {
        self.advance_window_frame_latch();
        if self.ly < VISIBLE_SCANLINES {
            let speed_delay = u16::from(self.runtime.stat_state.cpu_double_speed);
            let live_dots =
                WINDOW_LIVE_WY_FIRST_DOT..WINDOW_FRAME_LATCH_CURRENT_LINE_DOT + speed_delay;
            if live_dots.contains(&self.line_dot)
                && self.window_live_wy() == self.ly
                && self.window_comparator_enabled()
            {
                self.runtime.window_state.wy_triggered = true;
            }
            self.runtime.bg_pipeline_state.window_wy_latch = self.runtime.window_state.wy_triggered;
        }
        let [previous_dot, _] = self.runtime.window_state.wy_history;
        self.runtime.window_state.wy_history = [self.wy, previous_dot];
    }

    /// The last two comparisons of a line see a write earlier than the live one: `WY` against the current line, and then against the next one.
    fn advance_window_frame_latch(&mut self) {
        let speed_delay = u16::from(self.runtime.stat_state.cpu_double_speed);
        if self.ly == 0 && self.console_model.is_cgb_family() && self.line_dot == 1 + speed_delay {
            self.restart_window_frame_latch();
            return;
        }
        if self.ly >= VISIBLE_SCANLINES - 1 {
            return;
        }
        let compare_ly = if self.line_dot == WINDOW_FRAME_LATCH_CURRENT_LINE_DOT + speed_delay {
            self.ly
        } else if self.line_dot == WINDOW_FRAME_LATCH_NEXT_LINE_DOT + speed_delay {
            self.ly + 1
        } else {
            return;
        };
        if self.window_comparator_enabled() && self.window_frame_latch_wy() == compare_ly {
            self.runtime.window_state.wy_triggered = true;
        }
    }

    /// Line `0` reloads the latch instead of adding to it: on the dot that starts the line for the DMG family, one dot later for the CGB family.
    pub(in crate::ppu) fn restart_window_frame_latch(&mut self) {
        self.runtime.window_state.wy_triggered =
            self.window_comparator_enabled() && self.window_frame_latch_wy() == 0;
    }
}
