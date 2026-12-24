use super::*;

impl Ppu {
    pub(in crate::ppu) fn current_published_stat_access_mode(&self) -> PpuAccessMode {
        let Some(context) = self.current_published_stat_mode_context() else {
            return self.published_stat_mode_at_line_start();
        };

        let mode = self.resolve_published_stat_access_mode(context);

        // The PPU cannot scan OAM while OAM DMA owns it, and `STAT` then reads Mode `0`. The Mode `2` interrupt does not change (DocBoy `dma_during_*_check_stat_*`, SameBoy).
        if mode == PpuAccessMode::OamScan && self.runtime.stat_state.oam_dma_active {
            PpuAccessMode::HBlank
        } else {
            mode
        }
    }

    fn current_published_stat_mode_context(&self) -> Option<PpuPublishedStatModeContext> {
        let published_line_dot = self.current_published_stat_line_dot()?;

        Some(PpuPublishedStatModeContext {
            published_mode: self.access_mode_for_line_dot(published_line_dot),
            current_mode: self.access_mode_for_line_dot(self.line_dot),
        })
    }

    fn current_published_stat_line_dot(&self) -> Option<u16> {
        if self.vblank_wrap_line0_stat_readback_delay_active() {
            return None;
        }

        if self.console_model.is_cgb_family()
            && !self
                .lcd_restart_phase
                .is_first_line_after_enable_active(self.ly)
        {
            let double_speed = self.runtime.stat_state.cpu_double_speed;

            // Line `144` still reads Mode `0` before Mode `1` shows (Gambatte `offset3_lyc8fint_m1stat_1`, `offset1_lyc8fint_m1stat_ds_1`).
            if self.ly == VISIBLE_SCANLINES && self.line_dot < 2 - u16::from(double_speed) {
                return None;
            }

            // At double speed Modes `2` and `3` show on their first dot (Gambatte `offset1_lyc99int_m3stat_count_ds_2`).
            if double_speed
                && self.ly < VISIBLE_SCANLINES
                && matches!(self.line_dot, 0 | MODE2_DOTS)
            {
                return Some(self.line_dot);
            }
        }

        self.line_dot.checked_sub(1)
    }

    /// Line `0` starts without its Mode `2`: for the first dot on the CGB family at normal speed (Gambatte `offset3_lyc99int_m2stat_count_2`), and not at all at double speed.
    fn vblank_wrap_line0_stat_readback_delay_active(&self) -> bool {
        let delay_dots = if self.console_model.is_cgb_family() {
            u16::from(!self.runtime.stat_state.cpu_double_speed)
        } else {
            LINE0_VBLANK_WRAP_STAT_READBACK_DELAY_DOTS
        };

        self.runtime.stat_state.vblank_wrap_line0_stat_delay_active
            && self.ly == 0
            && self.line_dot < delay_dots
    }

    /// At normal speed the first dot of line `0` still reads Mode `1` on CPU-CGB-D and later, and Mode `0` as on every other line up to CPU-CGB-C (AGE `stat-mode`).
    fn published_stat_mode_at_line_start(&self) -> PpuAccessMode {
        if self.ly > VISIBLE_SCANLINES
            || (self.console_model.is_cgb_family()
                && self.vblank_wrap_line0_stat_readback_delay_active()
                && self.cgb_late_cpu_access_revision())
        {
            PpuAccessMode::VBlank
        } else {
            PpuAccessMode::HBlank
        }
    }

    fn resolve_published_stat_access_mode(
        &self,
        context: PpuPublishedStatModeContext,
    ) -> PpuAccessMode {
        if self.published_stat_mode2_to_mode3_override_applies(context) {
            return PpuAccessMode::Drawing;
        }

        if self.published_stat_steady_frame_mode0_boundary_override_applies(context) {
            return PpuAccessMode::HBlank;
        }

        context.published_mode
    }

    fn published_stat_steady_frame_mode0_boundary_override_applies(
        &self,
        context: PpuPublishedStatModeContext,
    ) -> bool {
        context.published_mode == PpuAccessMode::Drawing
            && context.current_mode == PpuAccessMode::HBlank
            && !self.lcd_restart_publication_phase_active()
            && self.ly < VISIBLE_SCANLINES
            && self.line_dot == self.current_mode0_start_dot()
            && (self.scx == 0 || self.stat_interrupt_enable & STAT_MODE0_INTERRUPT_ENABLE_BIT != 0)
    }

    fn published_stat_mode2_to_mode3_override_applies(
        &self,
        context: PpuPublishedStatModeContext,
    ) -> bool {
        context.published_mode == PpuAccessMode::OamScan
            && context.current_mode == PpuAccessMode::Drawing
            && !self.lcd_restart_publication_phase_active()
            && self.ly < VISIBLE_SCANLINES
            && self.line_dot == MODE2_DOTS
    }

    pub(in crate::ppu) fn current_published_oam_write_access_mode(&self) -> PpuAccessMode {
        if let Some(mode) = self.dmg_boot_power_on_bus_access_mode() {
            return mode;
        }

        if self.console_model.is_cgb_family() {
            return self.cgb_oam_write_access_mode();
        }

        let published_mode = self.current_published_video_write_access_mode();
        self.current_published_oam_write_access_mode_from(published_mode)
    }

    pub(in crate::ppu) fn current_published_oam_write_access_mode_from(
        &self,
        published_mode: PpuAccessMode,
    ) -> PpuAccessMode {
        if published_mode == PpuAccessMode::OamScan
            && self.ly < VISIBLE_SCANLINES
            && self.line_dot == MODE2_DOTS
        {
            PpuAccessMode::HBlank
        } else {
            published_mode
        }
    }

    pub(in crate::ppu) fn current_published_oam_read_access_mode(&self) -> PpuAccessMode {
        if let Some(mode) = self.dmg_boot_power_on_bus_access_mode() {
            return mode;
        }

        if self.console_model.is_cgb_family() {
            return self.cgb_oam_read_access_mode();
        }

        let published_mode = self.current_published_bus_access_mode();
        self.current_published_oam_read_access_mode_from(published_mode)
    }

    pub(in crate::ppu) fn current_published_oam_read_access_mode_from(
        &self,
        published_mode: PpuAccessMode,
    ) -> PpuAccessMode {
        if published_mode == PpuAccessMode::Drawing
            && !self.lcd_restart_publication_phase_active()
            && self.ly < VISIBLE_SCANLINES
            && ((self.access_mode_for_line_dot(self.line_dot) == PpuAccessMode::HBlank
                && self.line_dot == self.current_mode0_start_dot())
                || (self.line_dot != 0
                    && self.access_mode_for_line_dot(self.line_dot - 1) == PpuAccessMode::OamScan
                    && self.access_mode_for_line_dot(self.line_dot) == PpuAccessMode::Drawing
                    && self.line_dot == MODE2_DOTS))
        {
            PpuAccessMode::HBlank
        } else {
            published_mode
        }
    }
}
