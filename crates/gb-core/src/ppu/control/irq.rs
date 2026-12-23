use super::*;

impl Ppu {
    pub(in crate::ppu) fn prepare_visible_scanline_state(&mut self) {
        if self.line_dot != self.line_entry_dot() + 1 || self.ly >= VISIBLE_SCANLINES {
            return;
        }

        self.runtime.bg_pipeline_state.prepare_window_line();
    }

    fn line_entry_dot(&self) -> u16 {
        if self.is_restart_first_line_active() {
            LCD_REENABLE_INITIAL_LINE_DOT
        } else {
            0
        }
    }

    pub(in crate::ppu) fn live_lyc_coincidence(&self) -> bool {
        self.live_ly_for_lyc_compare()
            .is_some_and(|compare_ly| compare_ly == self.lyc)
    }

    pub(in crate::ppu) fn live_ly_for_lyc_compare(&self) -> Option<u8> {
        if self.console_model.is_cgb_family() && self.ly == TOTAL_SCANLINES - 1 {
            return match self.line_dot {
                CGB_LINE_153_LYC153_COMPARE_START_DOT..CGB_LINE_153_LYC153_COMPARE_END_DOT => {
                    Some(TOTAL_SCANLINES - 1)
                }
                CGB_LINE_153_LYC0_COMPARE_START_DOT.. => {
                    if self.lyc_compare_blanked_at_line_end() {
                        None
                    } else {
                        Some(0)
                    }
                }
                _ => None,
            };
        }

        if self.ly == TOTAL_SCANLINES - 1 {
            return match self.line_dot {
                LINE_153_LYC153_COMPARE_START_DOT..LINE_153_LYC153_COMPARE_END_DOT => {
                    Some(TOTAL_SCANLINES - 1)
                }
                LINE_153_LYC0_COMPARE_START_DOT.. => Some(0),
                _ => None,
            };
        }

        if self.lyc_compare_blanked_at_line_end() {
            return None;
        }

        if self.ly == 0 {
            return Some(0);
        }

        if self.line_dot == 0 {
            return None;
        }

        Some(self.ly)
    }

    fn lyc_compare_blanked_at_line_end(&self) -> bool {
        self.console_model.is_cgb_family()
            && self.line_dot + CGB_LINE_END_LYC_COMPARE_BLANK_DOTS >= self.current_scanline_length()
    }

    pub(in crate::ppu) fn update_lyc_compare_latch(&mut self) {
        if let Some(compare_ly) = self.live_ly_for_lyc_compare() {
            self.runtime.stat_state.lyc_compare_latch = compare_ly == self.lyc;
        }
    }

    pub(in crate::ppu) fn lyc_coincidence_for_irq_line(&self) -> bool {
        if !self.is_lcd_enabled() {
            return self.runtime.stat_state.lcd_disabled_lyc_coincidence;
        }

        match self.live_ly_for_lyc_compare() {
            Some(compare_ly) => compare_ly == self.lyc,
            None => {
                if self.regular_line_dot0_compare_window() {
                    self.ly == self.lyc
                } else {
                    self.runtime.stat_state.lyc_compare_latch
                }
            }
        }
    }

    fn regular_line_dot0_compare_window(&self) -> bool {
        self.line_dot == self.line_entry_dot() && self.ly != TOTAL_SCANLINES - 1
    }

    pub(in crate::ppu) fn lyc_coincidence_for_readback(&self) -> bool {
        if !self.is_lcd_enabled() {
            return self.runtime.stat_state.lcd_disabled_lyc_coincidence;
        }

        match self.live_ly_for_lyc_compare() {
            Some(compare_ly) => compare_ly == self.lyc,
            None => self.console_model.is_cgb_family() && self.runtime.stat_state.lyc_compare_latch,
        }
    }

    pub(in crate::ppu) fn lcd_enable_pending_lyc_rise_source(&self) -> bool {
        self.lcd_enable_pending_delay_tcycles == 2
            && self.stat_interrupt_enable & STAT_LYC_INTERRUPT_ENABLE_BIT != 0
            && !self.runtime.stat_state.lcd_disabled_lyc_coincidence
            && self.live_lyc_coincidence()
    }

    pub(in crate::ppu) fn ordinary_stat_irq_line(&self) -> bool {
        let stat_interrupt_enable = self.stat_interrupt_enable;
        if stat_interrupt_enable == 0 {
            return false;
        }

        let coincidence_source = stat_interrupt_enable & STAT_LYC_INTERRUPT_ENABLE_BIT != 0
            && self.lyc_coincidence_for_irq_line()
            && !self.dmg_stat_write_quirk_blocks_line153_lyc0_stat_source();
        let line_153_lyc0_pretrigger_source = self.line_153_lyc0_stat_irq_pretrigger_source();

        if !self.is_lcd_enabled() {
            return coincidence_source || self.lcd_enable_pending_lyc_rise_source();
        }

        let mode_interrupt_enable = stat_interrupt_enable
            & (STAT_MODE0_INTERRUPT_ENABLE_BIT
                | STAT_MODE1_INTERRUPT_ENABLE_BIT
                | STAT_MODE2_INTERRUPT_ENABLE_BIT)
            != 0;
        if !mode_interrupt_enable {
            return coincidence_source || line_153_lyc0_pretrigger_source;
        }

        let mode0_pretrigger_source = stat_interrupt_enable & STAT_MODE0_INTERRUPT_ENABLE_BIT != 0
            && self.mode0_stat_pretrigger_window_active();
        let mode2_pretrigger_source = self.ordinary_mode2_stat_pretrigger_source();
        let mode2_vblank_entry_source = self.mode2_vblank_entry_stat_source();
        let mode_source = match self.current_stat_irq_access_mode() {
            PpuAccessMode::HBlank => stat_interrupt_enable & STAT_MODE0_INTERRUPT_ENABLE_BIT != 0,
            PpuAccessMode::VBlank => stat_interrupt_enable & STAT_MODE1_INTERRUPT_ENABLE_BIT != 0,
            PpuAccessMode::OamScan => stat_interrupt_enable & STAT_MODE2_INTERRUPT_ENABLE_BIT != 0,
            PpuAccessMode::Drawing => false,
        };

        coincidence_source
            || line_153_lyc0_pretrigger_source
            || mode_source
            || mode0_pretrigger_source
            || mode2_pretrigger_source
            || mode2_vblank_entry_source
    }

    /// The Mode `0` STAT request leads the visible HBlank boundary. The DMG-family lead is what places the `SCX&7` groups on the CPU M-cycle grid: `0..=2`, `3..=6`, and `7` for instruction boundaries, and `0`, `1..=4`, and `5..=7` for the earlier `HALT` sample.
    fn mode0_stat_pretrigger_window_active(&self) -> bool {
        let mode0_start_dot = self.mode0_stat_reference_dot();

        self.console_model.is_dmg_family()
            && !self.runtime.stat_state.lcd_restart_raster_phase_active
            && !self.runtime.stat_state.startup_mode0_irq_phase_active
            && self.ly < VISIBLE_SCANLINES
            && self.line_dot < mode0_start_dot
            && self.line_dot + DMG_MODE0_STAT_PRETRIGGER_DOTS >= mode0_start_dot
    }

    /// True on every frame that keeps the raster phase of an `LCDC.7` enable. One frame is a whole number of M-cycles, so the phase does not change after the first, blank frame. The CGB family has no other phase.
    pub(in crate::ppu) fn lcd_restart_publication_phase_active(&self) -> bool {
        self.runtime.blank_frame_active
            || self.console_model.is_cgb_family()
            || self.runtime.stat_state.lcd_restart_raster_phase_active
    }

    fn current_stat_irq_access_mode(&self) -> PpuAccessMode {
        let lcd_restart_first_line = self
            .lcd_restart_phase
            .is_first_line_after_enable_active(self.ly);
        if lcd_restart_first_line && self.line_dot < self.lcd_reenable_line0_mode0_irq_dot() {
            return PpuAccessMode::Drawing;
        }

        if !lcd_restart_first_line
            && self.runtime.stat_state.startup_mode0_irq_phase_active
            && self.current_access_mode() == PpuAccessMode::HBlank
            && self.line_dot < self.current_mode0_stat_irq_start_dot()
        {
            return PpuAccessMode::Drawing;
        }

        if !lcd_restart_first_line
            && (self.console_model.is_cgb_family()
                || self.runtime.stat_state.lcd_restart_raster_phase_active)
            && self.current_access_mode() == PpuAccessMode::HBlank
            && self.line_dot < self.current_mode0_stat_irq_start_dot()
        {
            return PpuAccessMode::Drawing;
        }

        let access_mode = self.current_access_mode();
        let last_pixel_stalled = access_mode == PpuAccessMode::Drawing
            && self
                .runtime
                .bg_pipeline_state
                .second_to_last_pixel_dot
                .is_some()
            && self.line_dot >= self.current_mode0_stat_irq_start_dot();
        if last_pixel_stalled {
            return PpuAccessMode::HBlank;
        }

        access_mode
    }

    /// The Mode `0` start that the STAT request assumes. The request already follows from the last pixel but one, so a window or object stall on the last pixel delays Mode `0` but not the request.
    fn mode0_stat_reference_dot(&self) -> u16 {
        let mode0_start_dot = self.current_mode0_start_dot();
        match self.runtime.bg_pipeline_state.second_to_last_pixel_dot {
            Some(dot) => mode0_start_dot.min(dot + SECOND_TO_LAST_PIXEL_TO_MODE0_DOTS),
            None => mode0_start_dot,
        }
    }

    fn current_mode0_stat_irq_start_dot(&self) -> u16 {
        let mode0_start_dot = self.mode0_stat_reference_dot();
        if self.runtime.stat_state.startup_mode0_irq_phase_active {
            let startup_scx_seam_delay = if matches!(self.scx & 0x07, 3 | 7) {
                64
            } else {
                60
            };
            return mode0_start_dot.saturating_add(startup_scx_seam_delay);
        }

        // CGB-family CPUs sample at the end of the M-cycle whether they run or halt, so this delay gives the `SCX&7` groups `0..=2`, `3..=6`, and `7` to both.
        if self.console_model.is_cgb_family() {
            return mode0_start_dot.saturating_add(CGB_MODE0_STAT_IRQ_DELAY_DOTS);
        }

        if !self.runtime.stat_state.lcd_restart_raster_phase_active {
            return mode0_start_dot;
        }

        mode0_start_dot.saturating_add(DMG_LCD_RESTART_MODE0_STAT_IRQ_DELAY_DOTS)
    }

    fn lcd_reenable_line0_mode0_irq_dot(&self) -> u16 {
        let delay_dots = if self.console_model.is_dmg_family() {
            DMG_LCD_RESTART_MODE0_STAT_IRQ_DELAY_DOTS
        } else {
            CGB_MODE0_STAT_IRQ_DELAY_DOTS
        };

        self.mode0_stat_reference_dot() + delay_dots
    }

    fn mode0_stat_irq_edge_hidden_from_same_cycle_cpu_if(&self) -> bool {
        if self.console_model.is_cgb_family()
            || self.stat_interrupt_enable & STAT_MODE0_INTERRUPT_ENABLE_BIT == 0
            || !self.is_lcd_enabled()
            || self.ly >= VISIBLE_SCANLINES
        {
            return false;
        }

        if self.mode0_stat_pretrigger_window_active() {
            return true;
        }

        let mode0_start_dot = if self
            .lcd_restart_phase
            .is_first_line_after_enable_active(self.ly)
        {
            self.lcd_reenable_line0_mode0_irq_dot()
        } else {
            self.current_mode0_stat_irq_start_dot()
        };

        self.line_dot == mode0_start_dot
            && self.current_stat_irq_access_mode() == PpuAccessMode::HBlank
    }

    /// A CPU write to `IF` wins over a DMG-family Mode `0` STAT request raised on the same T-cycle.
    pub(crate) fn cancel_mode0_stat_request_overwritten_by_if_write(&mut self) {
        if self.console_model.is_dmg_family()
            && self.mode0_stat_irq_edge_hidden_from_same_cycle_cpu_if()
        {
            self.runtime.pending_interrupts &= !PPU_PENDING_LCD_STAT_INTERRUPT_BIT;
            self.runtime.pending_interrupts_hidden_from_cpu_if &=
                !PPU_PENDING_LCD_STAT_INTERRUPT_BIT;
        }
    }

    fn mode2_stat_pretrigger_dots(&self) -> u16 {
        if self.runtime.stat_state.cpu_double_speed {
            DOUBLE_SPEED_MODE2_STAT_PRETRIGGER_DOTS
        } else {
            MODE2_STAT_PRETRIGGER_DOTS
        }
    }

    fn ordinary_mode2_stat_pretrigger_source(&self) -> bool {
        self.stat_interrupt_enable & STAT_MODE2_INTERRUPT_ENABLE_BIT != 0
            && self.is_lcd_enabled()
            && self.ly + 1 < VISIBLE_SCANLINES
            && self.line_dot + self.mode2_stat_pretrigger_dots() >= self.current_scanline_length()
    }

    fn ordinary_mode2_stat_pretrigger_edge(&self) -> bool {
        self.stat_interrupt_enable & STAT_MODE2_INTERRUPT_ENABLE_BIT != 0
            && self.is_lcd_enabled()
            && self.ly + 1 < VISIBLE_SCANLINES
            && self.line_dot + self.mode2_stat_pretrigger_dots() == self.current_scanline_length()
    }

    fn mode2_vblank_entry_stat_pretrigger_dots(&self) -> Option<u16> {
        if self.console_model.is_dmg_family() {
            return Some(DMG_MODE2_VBLANK_ENTRY_STAT_PRETRIGGER_DOTS);
        }

        if self.console_model.is_cgb_family() && self.operating_mode.uses_dmg_software_contract() {
            return Some(CGB_COMPAT_MODE2_VBLANK_ENTRY_STAT_PRETRIGGER_DOTS);
        }

        None
    }

    fn mode2_vblank_entry_stat_source(&self) -> bool {
        let Some(pretrigger_dots) = self.mode2_vblank_entry_stat_pretrigger_dots() else {
            return false;
        };

        self.stat_interrupt_enable & STAT_MODE2_INTERRUPT_ENABLE_BIT != 0
            && self.is_lcd_enabled()
            && self.ly + 1 == VISIBLE_SCANLINES
            && self.current_access_mode() == PpuAccessMode::HBlank
            && self.line_dot + pretrigger_dots == self.current_scanline_length()
    }

    fn line_153_lyc0_stat_irq_pretrigger_source(&self) -> bool {
        if self.stat_interrupt_enable & STAT_LYC_INTERRUPT_ENABLE_BIT == 0
            || !self.is_lcd_enabled()
            || self.ly != TOTAL_SCANLINES - 1
            || self.lyc != 0
        {
            return false;
        }

        if self.console_model.is_cgb_family() {
            return (CGB_LINE_153_LYC0_STAT_IRQ_PRETRIGGER_DOT
                ..CGB_LINE_153_LYC0_COMPARE_START_DOT)
                .contains(&self.line_dot);
        }

        !self.dmg_stat_write_quirk_blocks_line153_lyc0()
            && (LINE_153_LYC0_STAT_IRQ_PRETRIGGER_DOT..LINE_153_LYC0_COMPARE_START_DOT)
                .contains(&self.line_dot)
    }

    fn dmg_stat_write_quirk_blocks_line153_lyc0_stat_source(&self) -> bool {
        self.dmg_stat_write_quirk_blocks_line153_lyc0()
            && self.ly == TOTAL_SCANLINES - 1
            && self.lyc == 0
            && self.line_dot >= LINE_153_LYC0_STAT_IRQ_PRETRIGGER_DOT
    }

    fn dmg_stat_write_quirk_blocks_line153_lyc0(&self) -> bool {
        self.console_model.is_dmg_family()
            && self
                .runtime
                .stat_state
                .dmg_stat_write_quirk_blocks_line153_lyc0
    }

    fn mode2_stat_irq_edge_hidden_from_same_cycle_cpu_if(&self) -> bool {
        if self.stat_interrupt_enable & STAT_MODE2_INTERRUPT_ENABLE_BIT == 0
            || !self.is_lcd_enabled()
        {
            return false;
        }

        self.ordinary_mode2_stat_pretrigger_edge() || self.mode2_vblank_entry_stat_source()
    }

    fn mode1_stat_irq_edge_hidden_from_same_cycle_cpu_if(&self) -> bool {
        self.stat_interrupt_enable & STAT_MODE1_INTERRUPT_ENABLE_BIT != 0
            && self.is_lcd_enabled()
            && self.ly == VISIBLE_SCANLINES
            && self.line_dot == 0
            && self.current_access_mode() == PpuAccessMode::VBlank
    }

    fn lyc_stat_irq_edge_hidden_from_same_cycle_cpu_if(&self) -> bool {
        if self.stat_interrupt_enable & STAT_LYC_INTERRUPT_ENABLE_BIT == 0 || !self.is_lcd_enabled()
        {
            return false;
        }

        if self.line_153_lyc0_stat_irq_pretrigger_source() {
            return true;
        }

        if self.regular_line_dot0_compare_window() && self.ly == self.lyc {
            return true;
        }

        if !self.live_lyc_coincidence() {
            return false;
        }

        if self.ly == TOTAL_SCANLINES - 1 && !self.console_model.is_cgb_family() {
            return (self.lyc == TOTAL_SCANLINES - 1
                && self.line_dot == LINE_153_LYC153_COMPARE_START_DOT)
                || (self.lyc == 0 && self.line_dot == LINE_153_LYC0_COMPARE_START_DOT);
        }

        false
    }

    pub(in crate::ppu) fn mode2_stat_write_irq_source(&self) -> bool {
        self.stat_interrupt_enable & STAT_MODE2_INTERRUPT_ENABLE_BIT != 0
            && self.is_lcd_enabled()
            && self.ly < VISIBLE_SCANLINES
            && self.line_dot == 0
            && self.current_access_mode() == PpuAccessMode::OamScan
    }

    pub(in crate::ppu) fn mode1_stat_write_irq_source(&self) -> bool {
        self.stat_interrupt_enable & STAT_MODE1_INTERRUPT_ENABLE_BIT != 0
            && self.is_lcd_enabled()
            && self.current_access_mode() == PpuAccessMode::VBlank
    }

    pub(in crate::ppu) fn mode0_stat_write_irq_source(&self) -> bool {
        self.stat_interrupt_enable & STAT_MODE0_INTERRUPT_ENABLE_BIT != 0
            && self.is_lcd_enabled()
            && self.ly < VISIBLE_SCANLINES
            && self.current_stat_irq_access_mode() == PpuAccessMode::HBlank
    }

    pub(in crate::ppu) fn lyc_stat_write_irq_source(&self) -> bool {
        self.stat_interrupt_enable & STAT_LYC_INTERRUPT_ENABLE_BIT != 0
            && self.is_lcd_enabled()
            && !self.regular_line_dot0_compare_window()
            && self.lyc_coincidence_for_irq_line()
            && !self.dmg_stat_write_quirk_blocks_line153_lyc0_stat_source()
    }

    pub(crate) fn dmg_mode2_oam_halt_wake_deferred(&self) -> bool {
        self.console_model.is_dmg_family()
            && self.lcd_restart_publication_phase_active()
            && self.ordinary_mode2_stat_pretrigger_source()
    }

    pub(crate) fn dmg_mode2_vblank_entry_halt_wake_deferred(&self) -> bool {
        self.console_model.is_dmg_family()
            && self.stat_interrupt_enable & STAT_MODE2_INTERRUPT_ENABLE_BIT != 0
            && self.is_lcd_enabled()
            && self.ly + 1 == VISIBLE_SCANLINES
            && self.current_access_mode() == PpuAccessMode::HBlank
            && self.line_dot + self.mode2_stat_pretrigger_dots() >= self.current_scanline_length()
    }

    pub(crate) fn dmg_mode2_vblank_entry_interrupt_service_deferred(&self) -> bool {
        self.console_model.is_dmg_family()
            && self.stat_interrupt_enable & STAT_MODE2_INTERRUPT_ENABLE_BIT != 0
            && self.is_lcd_enabled()
            && self.ly + 1 == VISIBLE_SCANLINES
            && self.current_access_mode() == PpuAccessMode::HBlank
            && self.line_dot + self.mode2_stat_pretrigger_dots() >= self.current_scanline_length()
    }

    pub(in crate::ppu) fn compute_stat_irq_line(&self, quirk_active: bool) -> bool {
        self.ordinary_stat_irq_line() || quirk_active
    }

    pub(in crate::ppu) fn refresh_stat_irq_line(&mut self, quirk_active: bool) {
        if !quirk_active && self.stat_interrupt_enable == 0 && !self.runtime.stat_state.irq_line {
            return;
        }

        let new_line = self.compute_stat_irq_line(quirk_active);
        if self.line_dot != self.line_entry_dot() {
            self.runtime.stat_state.dot0_lyc_stat_irq_edge_pending = false;
        }
        let line_153_lyc0_pretrigger_request = !self.runtime.stat_state.irq_line
            && new_line
            && self.line_153_lyc0_stat_irq_pretrigger_source();
        if !self.runtime.stat_state.irq_line && new_line {
            self.queue_interrupt_request_with_cpu_if_visibility(
                InterruptSource::LcdStat,
                !self.stat_request_hidden_from_same_cycle_cpu_if(),
            );
            if self.dot0_lyc_stat_irq_edge_is_cancellable() {
                self.runtime.stat_state.dot0_lyc_stat_irq_edge_pending = true;
            }
        }
        if line_153_lyc0_pretrigger_request {
            self.runtime
                .stat_state
                .line_153_lyc0_stat_irq_pretrigger_pending = true;
        }
        self.runtime.stat_state.irq_line = new_line;
    }

    fn dot0_lyc_stat_irq_edge_is_cancellable(&self) -> bool {
        self.regular_line_dot0_compare_window()
            && self.ly == self.lyc
            && self.stat_interrupt_enable & STAT_LYC_INTERRUPT_ENABLE_BIT != 0
    }

    pub(in crate::ppu) fn cancel_obsolete_dot0_lyc_stat_irq_edge(&mut self) -> bool {
        if !self.runtime.stat_state.dot0_lyc_stat_irq_edge_pending
            || self.lyc_coincidence_for_irq_line()
        {
            return false;
        }

        self.runtime.pending_interrupts &= !PPU_PENDING_LCD_STAT_INTERRUPT_BIT;
        self.runtime.interrupts_awaiting_next_dot &= !PPU_PENDING_LCD_STAT_INTERRUPT_BIT;
        self.runtime.pending_interrupts_hidden_from_cpu_if &= !PPU_PENDING_LCD_STAT_INTERRUPT_BIT;
        self.runtime.stat_state.dot0_lyc_stat_irq_edge_pending = false;
        true
    }

    pub(in crate::ppu) fn cancel_obsolete_line_153_lyc0_stat_irq_pretrigger(&mut self) -> bool {
        if !self
            .runtime
            .stat_state
            .line_153_lyc0_stat_irq_pretrigger_pending
            || self.line_153_lyc0_stat_irq_pretrigger_source()
        {
            return false;
        }

        self.runtime.pending_interrupts &= !PPU_PENDING_LCD_STAT_INTERRUPT_BIT;
        self.runtime.interrupts_awaiting_next_dot &= !PPU_PENDING_LCD_STAT_INTERRUPT_BIT;
        self.runtime.pending_interrupts_hidden_from_cpu_if &= !PPU_PENDING_LCD_STAT_INTERRUPT_BIT;
        self.runtime
            .stat_state
            .line_153_lyc0_stat_irq_pretrigger_pending = false;
        true
    }

    /// Publishes the CGB-family requests that the previous dot raised.
    pub(in crate::ppu) fn publish_interrupts_awaiting_dot(&mut self) {
        self.runtime.pending_interrupts |= self.runtime.interrupts_awaiting_next_dot;
        self.runtime.interrupts_awaiting_next_dot = 0;
    }

    /// Holds the requests that this dot raised until the next one. At normal speed, CGB-family interrupts reach `IF` one dot after the PPU event; at double speed they are in `IF` on their own dot. `already_pending` keeps the requests that were published before the dot ran.
    pub(in crate::ppu) fn hold_cgb_interrupts_until_next_dot(&mut self, already_pending: u8) {
        if !self.console_model.is_cgb_family() || self.runtime.stat_state.cpu_double_speed {
            return;
        }

        self.runtime.interrupts_awaiting_next_dot =
            self.runtime.pending_interrupts & !already_pending;
        self.runtime.pending_interrupts &= already_pending;
        self.runtime.pending_interrupts_hidden_from_cpu_if &= already_pending;
    }

    #[cfg(test)]
    pub(in crate::ppu) fn queue_interrupt_request(&mut self, source: InterruptSource) {
        self.queue_interrupt_request_with_cpu_if_visibility(source, true);
    }

    pub(in crate::ppu) fn queue_interrupt_request_with_cpu_if_visibility(
        &mut self,
        source: InterruptSource,
        cpu_if_visible: bool,
    ) {
        let bit = match source {
            InterruptSource::VBlank => PPU_PENDING_VBLANK_INTERRUPT_BIT,
            InterruptSource::LcdStat => PPU_PENDING_LCD_STAT_INTERRUPT_BIT,
            InterruptSource::Timer | InterruptSource::Serial | InterruptSource::Joypad => {
                return;
            }
        };
        self.runtime.pending_interrupts |= bit;
        if cpu_if_visible {
            self.runtime.pending_interrupts_hidden_from_cpu_if &= !bit;
        } else {
            self.runtime.pending_interrupts_hidden_from_cpu_if |= bit;
        }
    }

    pub(in crate::ppu) fn stat_request_hidden_from_same_cycle_cpu_if(&self) -> bool {
        self.mode0_stat_irq_edge_hidden_from_same_cycle_cpu_if()
            || self.mode2_stat_irq_edge_hidden_from_same_cycle_cpu_if()
            || self.mode1_stat_irq_edge_hidden_from_same_cycle_cpu_if()
            || self.lyc_stat_irq_edge_hidden_from_same_cycle_cpu_if()
    }

    pub(in crate::ppu) fn stat_write_quirk_active_for_write(&self) -> bool {
        if !self.console_model.is_dmg_family() || !self.is_lcd_enabled() {
            return false;
        }

        if self.stat_write_quirk_vblank_window_active() || self.lyc_coincidence_for_irq_line() {
            return true;
        }

        let lcd_restart_first_line = self
            .lcd_restart_phase
            .is_first_line_after_enable_active(self.ly);

        (!lcd_restart_first_line
            && (self.stat_write_quirk_line0_oam_window_active()
                || self.stat_write_quirk_oam_start_window_active()))
            || self.stat_write_quirk_hblank_window_active()
    }

    fn stat_write_quirk_vblank_window_active(&self) -> bool {
        self.ly >= VISIBLE_SCANLINES
    }

    fn stat_write_quirk_line0_oam_window_active(&self) -> bool {
        self.ly == 0 && self.line_dot < MODE2_DOTS
    }

    fn stat_write_quirk_oam_start_window_active(&self) -> bool {
        self.ly < VISIBLE_SCANLINES && self.line_dot == 0
    }

    fn stat_write_quirk_hblank_window_active(&self) -> bool {
        let mode0_quirk_start_dot = self.current_mode0_start_dot().saturating_add(4);

        self.ly < VISIBLE_SCANLINES
            && self.line_dot >= mode0_quirk_start_dot
            && self.line_dot < self.current_scanline_length()
    }

    pub(in crate::ppu) fn refresh_visible_output(&mut self) {
        let system_stop_forces_blank =
            self.runtime.system_stop_active && !self.cgb_stop_preserves_mode3_output();
        self.runtime.panel.visible_output = if self.is_lcd_enabled()
            && !self.runtime.blank_frame_active
            && !system_stop_forces_blank
        {
            PpuVisibleOutputState::Driving
        } else {
            PpuVisibleOutputState::ForcedBlank
        };
    }

    pub(in crate::ppu) fn advance_lcd_restart_phase(&mut self) {
        self.lcd_restart_phase = self.lcd_restart_phase.advance(self.ly, self.line_dot);
    }

    pub(in crate::ppu) fn enter_lcd_disabled_state(&mut self) {
        let retained_lyc_coincidence = self.lyc_coincidence_for_irq_line();
        self.lcd_state = PpuLcdState::Disabled;
        self.lcd_enable_pending_delay_tcycles = 0;
        self.runtime.blank_frame_active = false;
        self.runtime.stat_state.lcd_disabled_lyc_coincidence = retained_lyc_coincidence;
        self.ly = 0;
        self.line_dot = 0;
        self.lcd_restart_phase = PpuLcdRestartPhase::Inactive;
        self.runtime.stat_state.lcd_restart_raster_phase_active = false;
        self.runtime.stat_state.startup_mode0_irq_phase_active = false;
        self.runtime.stat_state.vblank_wrap_line0_stat_delay_active = false;
        self.runtime.stat_state.skip_boot_ly_read_lag_active = false;
        self.runtime.stat_state.boot_power_on_ppu_phase_active = false;
        self.runtime.stat_state.boot_power_on_ppu_phase_base_dot = 0;
        self.runtime
            .stat_state
            .line_153_lyc0_stat_irq_pretrigger_pending = false;
        self.runtime
            .stat_state
            .dmg_stat_write_quirk_blocks_line153_lyc0 = false;
        self.runtime.reset_runtime_pipeline_state();
        self.reload_mode3_register_latches_from_mmio();
        self.runtime.panel.clear_visible_buffers();
        self.refresh_visible_output();
    }

    pub(in crate::ppu) fn enter_lcd_enabled_restart_state(&mut self) {
        self.lcd_state = PpuLcdState::Enabled;
        self.lcd_enable_pending_delay_tcycles = 0;
        self.runtime.blank_frame_active = true;
        self.ly = 0;
        self.line_dot = LCD_REENABLE_INITIAL_LINE_DOT;
        self.lcd_restart_phase = PpuLcdRestartPhase::first_line_after_enable();
        self.runtime.stat_state.lcd_disabled_lyc_coincidence = false;
        self.runtime.stat_state.lcd_restart_raster_phase_active = true;
        self.runtime.stat_state.startup_mode0_irq_phase_active = false;
        self.runtime.stat_state.vblank_wrap_line0_stat_delay_active = false;
        self.runtime.stat_state.skip_boot_ly_read_lag_active = false;
        self.runtime.stat_state.boot_power_on_ppu_phase_active = false;
        self.runtime.stat_state.boot_power_on_ppu_phase_base_dot = 0;
        self.runtime
            .stat_state
            .line_153_lyc0_stat_irq_pretrigger_pending = false;
        self.runtime
            .stat_state
            .dmg_stat_write_quirk_blocks_line153_lyc0 = false;
        self.runtime.reset_runtime_pipeline_state();
        self.runtime.window_state.wy_history = [self.wy; 2];
        self.restart_window_frame_latch();
        self.reload_mode3_register_latches_from_mmio();
        self.runtime.panel.clear_visible_buffers();
        self.refresh_visible_output();
    }

    pub(in crate::ppu) fn enter_lcd_enable_pending_state(&mut self, delay_tcycles: u8) {
        self.lcd_state = PpuLcdState::Disabled;
        self.lcd_enable_pending_delay_tcycles = delay_tcycles;
        self.runtime.startup_mode_latch = None;
        self.refresh_visible_output();
    }
}
