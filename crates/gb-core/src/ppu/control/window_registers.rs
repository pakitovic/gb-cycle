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

/// Dots before its commit from which a DMG write reaches the BG/window fetcher.
const DMG_BG_FETCH_WRITE_LEAD_DOTS: u8 = 2;

/// Line dots on which the frame latch compares `WY` with the current line and with the next one.
const WINDOW_FRAME_LATCH_CURRENT_LINE_DOT: u16 = 450;
const WINDOW_FRAME_LATCH_NEXT_LINE_DOT: u16 = 454;
/// Dot of line `0` on which the CGB family reloads the frame latch.
const CGB_WINDOW_FRAME_LATCH_RELOAD_DOT: u16 = 2;
/// First line dot of the live `WY` comparison. On the dots before it the CGB family still sees the `WY` of the previous line.
const WINDOW_LIVE_WY_FIRST_DOT: u16 = 3;
/// On line `0` at normal speed the CGB family compares the live `WY` only once it no longer sees the value from before the frame latch reload (Gambatte `late_wy_lcdoffset1_1`).
const CGB_LINE_0_LIVE_WY_FIRST_DOT: u16 = 6;

impl Ppu {
    /// Tells the PPU about the write that the CPU is performing, so that the window comparators can see it before it commits. The value only holds for the next dot.
    #[inline]
    pub(crate) fn set_announced_cpu_write(&mut self, write: Option<CpuAnnouncedWrite>) {
        self.runtime.window_state.announced_write =
            write.and_then(AnnouncedPpuWrite::from_cpu_write);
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

    /// `lead` is only evaluated when a write to one of the window registers is in progress, which is rare.
    #[inline]
    fn register_with_announced_write(
        &self,
        register: PpuRegister,
        committed: u8,
        lead: impl FnOnce(WindowComparatorLeads) -> u8,
    ) -> u8 {
        match self.runtime.window_state.announced_write {
            Some(write)
                if write.register == register
                    && write.t_cycles_to_commit <= lead(self.window_comparator_leads()) =>
            {
                write.value
            }
            _ => committed,
        }
    }

    /// `LCDC.5` as the window comparators see it on this dot.
    pub(in crate::ppu) fn window_comparator_enabled(&self) -> bool {
        self.register_with_announced_write(PpuRegister::Lcdc, self.lcdc, |leads| leads.enable)
            & LCDC_WINDOW_ENABLE_BIT
            != 0
    }

    /// Whether `LCDC.1` lets the DMG object fetcher run on this dot. The fetcher sees a write as early as the window comparators see `LCDC.5`, whether it sets or clears the bit.
    pub(in crate::ppu) fn dmg_object_fetch_enabled(&self) -> bool {
        self.register_with_announced_write(PpuRegister::Lcdc, self.lcdc, |leads| leads.enable)
            & LCDC_OBJ_ENABLE_BIT
            != 0
    }

    /// Object height that the object fetcher uses for a tile data read on this dot. The DMG family sees an `LCDC.2` write as early as `LCDC.1`, and the CGB family on the T-cycle that commits it (Mealybug `m3_lcdc_obj_size_change` and `m3_lcdc_obj_size_change_scx`).
    pub(in crate::ppu) fn obj_fetch_height(&self) -> u8 {
        let is_dmg_family = self.console_model.is_dmg_family();
        let lcdc = self.register_with_announced_write(PpuRegister::Lcdc, self.lcdc, |leads| {
            if is_dmg_family { leads.enable } else { 0 }
        });

        PpuVisibleRegisters {
            lcdc,
            ..self.current_mmio_visible_registers()
        }
        .obj_height()
    }

    /// Object height that the OAM scan compares on this dot.
    ///
    /// The scan already sees a write that commits on the same T-cycle. The CGB family still sees the old value too, so on that dot either height being `16` is enough (Gambatte `sprites/late_sizechange*`).
    pub(in crate::ppu) fn mode2_scan_obj_height(&self) -> u8 {
        let written = self.register_with_announced_write(PpuRegister::Lcdc, self.lcdc, |_| 0);
        let lcdc = if self.console_model.is_cgb_family() {
            written | self.lcdc
        } else {
            written
        };

        PpuVisibleRegisters {
            lcdc,
            ..self.current_mmio_visible_registers()
        }
        .obj_height()
    }

    /// `SCX` as the fine-scroll comparator sees it on this dot. A write that commits on the same T-cycle already counts, except on the CGB family at normal speed, which sees it one dot later (Gambatte `enable_display/ly0_late_scx7_m3stat_scx0_2`).
    pub(in crate::ppu) fn fine_scroll_comparator_scx(&self) -> u8 {
        if self.console_model.is_cgb_family() && !self.runtime.stat_state.cpu_double_speed {
            self.scx
        } else {
            self.register_with_announced_write(PpuRegister::Scx, self.scx, |_| 0)
        }
    }

    /// A register as the BG/window fetcher sees it on the dot that ends a VRAM read. A write that commits on that dot counts, and the DMG family also sees one that commits two dots later.
    pub(in crate::ppu) fn bg_fetch_register(&self, register: PpuRegister, committed: u8) -> u8 {
        let lead_dots = if self.console_model.is_dmg_family() {
            DMG_BG_FETCH_WRITE_LEAD_DOTS
        } else {
            0
        };
        self.register_with_write_in_next_dots(register, committed, lead_dots)
    }

    /// `LCDC` as the CGB-family fetcher sees it one dot after [`Self::bg_fetch_register`].
    pub(in crate::ppu) fn cgb_bg_fetch_lcdc_on_next_dot(&self) -> u8 {
        self.register_with_write_in_next_dots(PpuRegister::Lcdc, self.lcdc, 1)
    }

    /// A register with the write that commits on this dot or on one of the next `dots`.
    fn register_with_write_in_next_dots(
        &self,
        register: PpuRegister,
        committed: u8,
        dots: u8,
    ) -> u8 {
        let t_cycles_per_dot = 1 + u8::from(self.runtime.stat_state.cpu_double_speed);
        self.register_with_announced_write(register, committed, |_| {
            (dots + 1) * t_cycles_per_dot - 1
        })
    }

    /// `WX` as the window comparators see it on this dot.
    pub(in crate::ppu) fn window_comparator_wx(&self) -> u8 {
        self.register_with_announced_write(PpuRegister::Wx, self.wx, |leads| leads.wx)
    }

    /// `WX` as the VRAM reads of the CGB window fetcher see it on this dot. A write that commits on the same T-cycle already counts.
    pub(in crate::ppu) fn window_fetcher_wx(&self) -> u8 {
        self.register_with_announced_write(PpuRegister::Wx, self.wx, |_| 0)
    }

    fn window_frame_latch_wy(&self) -> u8 {
        self.register_with_announced_write(PpuRegister::Wy, self.wy, |leads| leads.wy_frame_latch)
    }

    /// `WY` as the comparator of the current line sees it on this dot. At normal speed the CGB family sees a write two dots after the commit.
    fn window_live_wy(&self) -> u8 {
        match self.window_comparator_leads().live_wy {
            Some(lead) => self.register_with_announced_write(PpuRegister::Wy, self.wy, |_| lead),
            None => self.runtime.window_state.wy_history[1],
        }
    }

    /// Runs the `WY` comparators for this dot.
    ///
    /// A match with `LCDC.5` set on any dot of a visible line keeps the window available for the rest of the frame, whatever `WY` holds later.
    pub(in crate::ppu) fn advance_window_wy_comparators(&mut self) {
        // The frame latch only acts next to the line boundaries.
        if self.line_dot < WINDOW_LIVE_WY_FIRST_DOT
            || self.line_dot >= WINDOW_FRAME_LATCH_CURRENT_LINE_DOT
        {
            self.advance_window_frame_latch();
        }
        if self.ly < VISIBLE_SCANLINES {
            // A match that is already latched has nothing to add, and most lines never match, so the cheap comparisons go first.
            if !self.runtime.window_state.wy_triggered
                && self.window_live_wy() == self.ly
                && self.window_live_wy_dot()
                && self.window_comparator_enabled()
            {
                self.runtime.window_state.wy_triggered = true;
            }
            self.runtime.bg_pipeline_state.window_wy_latch = self.runtime.window_state.wy_triggered;
        }
        let [previous_dot, _] = self.runtime.window_state.wy_history;
        self.runtime.window_state.wy_history = [self.wy, previous_dot];
    }

    /// Whether the live `WY` comparison runs on this dot. The frame latch takes over at the end of the line.
    fn window_live_wy_dot(&self) -> bool {
        let first_dot = if self.ly == 0 && self.window_comparator_leads().live_wy.is_none() {
            CGB_LINE_0_LIVE_WY_FIRST_DOT
        } else {
            WINDOW_LIVE_WY_FIRST_DOT
        };

        (first_dot..WINDOW_FRAME_LATCH_CURRENT_LINE_DOT).contains(&self.line_dot)
    }

    /// The last two comparisons of a line see a write earlier than the live one: `WY` against the current line, and then against the next one.
    fn advance_window_frame_latch(&mut self) {
        if self.ly == 0
            && self.console_model.is_cgb_family()
            && self.line_dot == CGB_WINDOW_FRAME_LATCH_RELOAD_DOT
        {
            self.restart_window_frame_latch();
            return;
        }
        if self.ly >= VISIBLE_SCANLINES - 1 {
            return;
        }
        let compare_ly = if self.line_dot == WINDOW_FRAME_LATCH_CURRENT_LINE_DOT {
            self.ly
        } else if self.line_dot == WINDOW_FRAME_LATCH_NEXT_LINE_DOT {
            self.ly + 1
        } else {
            return;
        };
        if self.window_comparator_enabled() && self.window_frame_latch_wy() == compare_ly {
            self.runtime.window_state.wy_triggered = true;
        }
    }

    /// Line `0` reloads the latch instead of adding to it: on the dot that starts the line for the DMG family, two dots later for the CGB family.
    pub(in crate::ppu) fn restart_window_frame_latch(&mut self) {
        self.runtime.window_state.wy_triggered =
            self.window_comparator_enabled() && self.window_frame_latch_wy() == 0;
    }
}
