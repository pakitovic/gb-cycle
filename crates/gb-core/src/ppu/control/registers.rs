use super::*;

impl Ppu {
    pub(in crate::ppu) fn current_window_line_counter(&self) -> u8 {
        if self.runtime.bg_pipeline_state.window_started_this_line {
            self.runtime.bg_pipeline_state.window_active_line_counter
        } else {
            self.runtime.window_state.window_line_counter
        }
    }

    pub(in crate::ppu) const fn current_mmio_visible_registers(&self) -> PpuVisibleRegisters {
        PpuVisibleRegisters {
            lcdc: self.lcdc,
            scy: self.scy,
            scx: self.scx,
            bgp: self.bgp,
            obp0: self.obp0,
            obp1: self.obp1,
            wy: self.wy,
            wx: self.wx,
        }
    }

    pub(in crate::ppu) fn mode3_register_latches(&self) -> PpuMode3RegisterLatches {
        PpuMode3RegisterLatches::new(
            self.runtime.visible_registers,
            self.runtime.pipeline_registers,
        )
    }

    pub(in crate::ppu) const fn current_mode3_live_register_write_context(
        &self,
        previous_mmio_registers: PpuVisibleRegisters,
    ) -> PpuMode3LiveRegisterWriteContext {
        PpuMode3LiveRegisterWriteContext::new(
            previous_mmio_registers,
            self.current_mmio_visible_registers(),
        )
    }

    pub(in crate::ppu) fn set_mode3_register_latches(&mut self, latches: PpuMode3RegisterLatches) {
        self.runtime.visible_registers = latches.visible();
        self.runtime.pipeline_registers = latches.pipeline();
    }

    pub(in crate::ppu) fn reload_mode3_register_latches_from_mmio(&mut self) {
        self.set_mode3_register_latches(PpuMode3RegisterLatches::from_mmio(
            self.current_mmio_visible_registers(),
        ));
    }

    pub(in crate::ppu) fn advance_mode3_register_latches_from_mmio(&mut self) {
        self.set_mode3_register_latches(
            self.mode3_register_latches()
                .advance(self.current_mmio_visible_registers()),
        );
    }

    pub(in crate::ppu) fn is_lcd_enabled(&self) -> bool {
        self.lcd_state.is_enabled()
    }

    #[cfg(test)]
    pub(in crate::ppu) fn sync_visible_registers(&mut self) {
        self.runtime.visible_registers = self.current_mmio_visible_registers();
    }

    pub(in crate::ppu) fn read_lcdc(&self) -> u8 {
        self.lcdc
    }

    pub(in crate::ppu) fn write_lcdc(&mut self, value: u8, source: PpuRegisterWriteSource) {
        let was_lcd_enabled = self.is_lcd_enabled() || self.lcd_enable_pending_delay_tcycles != 0;
        self.lcdc = value;
        self.record_bg_fetch_register_write();
        self.runtime.startup_mode_latch = None;

        match (was_lcd_enabled, value & LCDC_ENABLE_BIT != 0) {
            (true, false) => self.enter_lcd_disabled_state(),
            (false, true) => {
                if source == PpuRegisterWriteSource::CpuMmioCommit {
                    self.enter_lcd_enable_pending_state(
                        if self.runtime.stat_state.cpu_double_speed {
                            DOUBLE_SPEED_CPU_LCDC_ENABLE_EFFECT_DELAY_T_CYCLES
                        } else {
                            CPU_LCDC_ENABLE_EFFECT_DELAY_T_CYCLES
                        },
                    );
                } else {
                    self.enter_lcd_enabled_restart_state();
                }
            }
            _ => {
                self.lcd_state = lcd_state_from_lcdc(value);
                self.refresh_visible_output();
            }
        }

        self.refresh_stat_irq_line();
    }

    pub(in crate::ppu) fn read_stat(&self, source: PpuRegisterReadSource) -> u8 {
        STAT_FORCED_HIGH_BIT
            | self.stat_interrupt_enable
            | if self.read_stat_lyc_coincidence(source) {
                0x04
            } else {
                0x00
            }
            | if self.is_lcd_enabled() {
                match source {
                    PpuRegisterReadSource::Immediate => self.current_cpu_visible_access_mode(),
                    PpuRegisterReadSource::CpuBusOperation => self
                        .dmg_boot_power_on_stat_access_mode()
                        .unwrap_or_else(|| self.current_published_stat_access_mode()),
                }
                .stat_bits()
            } else {
                PpuAccessMode::HBlank.stat_bits()
            }
    }

    pub(in crate::ppu) fn read_stat_lyc_coincidence(&self, source: PpuRegisterReadSource) -> bool {
        if source == PpuRegisterReadSource::CpuBusOperation
            && let Some(ly) = self.dmg_boot_power_on_visible_ly()
        {
            return ly == self.lyc;
        }

        if source == PpuRegisterReadSource::CpuBusOperation
            && self.dmg_lcd_restart_line1_lyc_readback_delay_active()
        {
            return false;
        }

        self.lyc_coincidence_for_readback()
    }

    fn dmg_lcd_restart_line1_lyc_readback_delay_active(&self) -> bool {
        self.console_model.is_dmg_family()
            && self.is_lcd_enabled()
            && self.runtime.blank_frame_active
            && self.ly == 1
            && self.line_dot < LINE0_VBLANK_WRAP_STAT_READBACK_DELAY_DOTS
    }

    pub(in crate::ppu) fn write_stat(&mut self, value: u8, source: PpuRegisterWriteSource) {
        let mut enable = value & STAT_WRITABLE_ENABLE_MASK;
        if source == PpuRegisterWriteSource::CpuMmioCommit
            && self.console_model.is_cgb_family()
            && !self.runtime.stat_state.cpu_double_speed
            && self.is_lcd_enabled()
        {
            enable = self.delay_cgb_stat_interrupt_enable(enable);
        } else {
            self.rewind_stat_irq_line_for_write();
        }
        self.stat_interrupt_enable = enable;

        if self.stat_write_quirk_active_for_write() {
            if !self.runtime.stat_state.irq_line {
                self.queue_stat_write_request();
            }
            self.runtime.stat_state.irq_line = true;
        }
        // On the DMG family the new enables meet the sources of the previous dot first, so a write that hands the line over to a source that starts on this dot leaves a gap (Gambatte `m1irq_m0disable_2`, `lyc0_m1disable_2`).
        if self.console_model.is_dmg_family()
            && self.is_lcd_enabled()
            && !self.with_previous_dot(|ppu| ppu.ordinary_stat_irq_line())
        {
            self.runtime.stat_state.irq_line = false;
        }

        let line = self.ordinary_stat_irq_line();
        let requests_edge = line
            && (!self.is_lcd_enabled()
                || self.mode0_stat_write_irq_source()
                || self.mode1_stat_write_irq_source()
                || self.mode2_stat_write_irq_source()
                || self.lyc_stat_write_irq_source());
        if !self.runtime.stat_state.irq_line && requests_edge {
            self.queue_stat_write_request();
        }
        self.runtime.stat_state.irq_line = line;
    }

    /// Leaves `enable` pending until the next dot and returns the enables that apply until then.
    ///
    /// At normal speed the CGB family keeps the old enables for a moment, so a source that is switched off still requests an edge that is under way (Gambatte `ff41_disable_2`, `disable_scx3_2`) and one that hands over to another leaves no gap (`lycstatwirq_trigger_ly94_10_40`). Modes `1` and `2` are the exception: they lose an edge that has not been published (`m1irq_disable_1`, `m2enable/disable_1`). New mode enables apply at once, and a new `LYC` enable waits (`lyc_ff41_enable_3`).
    fn delay_cgb_stat_interrupt_enable(&mut self, enable: u8) -> u8 {
        const HELD: u8 = STAT_MODE0_INTERRUPT_ENABLE_BIT | STAT_LYC_INTERRUPT_ENABLE_BIT;

        let old = self.stat_interrupt_enable;
        // A coincidence that ends before the next dot still has to meet the new enable (Gambatte `late_ff41_enable_lcdoffset1_1`, `lyc153_late_ff41_enable_lcdoffset1_1`).
        let coincidence_ends = self.line_dot + 1 == self.current_scanline_length()
            || (self.ly == TOTAL_SCANLINES - 1
                && self.line_dot + 1 == CGB_LINE_153_LYC0_COMPARE_START_DOT);
        let waits = if coincidence_ends {
            0
        } else {
            STAT_LYC_INTERRUPT_ENABLE_BIT
        };
        self.stat_interrupt_enable = (old & HELD) | (enable & !waits);
        if !self.ordinary_stat_irq_line() {
            self.rewind_stat_irq_line_for_write();
        }
        self.runtime.stat_state.irq_line_dot_edge = None;
        self.runtime.stat_state.pending_interrupt_enable = Some(enable);

        if self.runtime.stat_state.irq_line {
            self.stat_interrupt_enable | old
        } else {
            self.stat_interrupt_enable
        }
    }

    fn queue_stat_write_request(&mut self) {
        self.queue_interrupt_request_with_cpu_if_visibility(
            InterruptSource::LcdStat,
            !self.stat_request_hidden_from_same_cycle_cpu_if(),
        );
    }

    pub(in crate::ppu) fn write_lyc(&mut self, value: u8) {
        // At normal speed the old coincidence lasts into dot `0`, so a new one that a write starts there leaves no gap (Gambatte `ff45_enable_weirdpoint_lcdoffset1_2`, `ff45_enable_weirdpoint_ds_lcdoffset1_4`).
        let replaces_coincidence_at_line_start = self.console_model.is_cgb_family()
            && !self.runtime.stat_state.cpu_double_speed
            && self.is_lcd_enabled()
            && self.line_dot == 0
            && self.runtime.stat_state.lyc_compare_latch
            && self.stat_interrupt_enable & STAT_LYC_INTERRUPT_ENABLE_BIT != 0;
        let had_coincidence = self.is_lcd_enabled() && self.lyc_coincidence_for_irq_line();
        self.lyc = value;
        if !self.is_lcd_enabled() {
            return;
        }

        if had_coincidence && self.console_model.is_cgb_family() {
            self.runtime.stat_state.lyc_coincidence_hold_dots =
                if self.runtime.stat_state.cpu_double_speed {
                    CGB_DOUBLE_SPEED_LYC_COINCIDENCE_HOLD_DOTS
                } else {
                    CGB_LYC_COINCIDENCE_HOLD_DOTS
                };
        }
        if self.console_model.is_cgb_family() {
            self.runtime.stat_state.irq_line_dot_edge = None;
        } else {
            self.rewind_stat_irq_line_for_write();
        }
        self.runtime.stat_state.irq_line |= replaces_coincidence_at_line_start;
        self.update_lyc_compare_latch();
        let line = self.ordinary_stat_irq_line();
        if line && (!self.runtime.stat_state.irq_line || self.stat_line_drops_at_line_start()) {
            if self.console_model.is_cgb_family() && !self.runtime.stat_state.cpu_double_speed {
                self.runtime.stat_state.lyc_write_request_delay_dots =
                    CGB_LYC_WRITE_STAT_REQUEST_DELAY_DOTS;
            } else {
                self.queue_stat_write_request();
            }
        }
        self.runtime.stat_state.irq_line = line;
    }

    pub(in crate::ppu) fn read_ly(&self, source: PpuRegisterReadSource) -> u8 {
        if source == PpuRegisterReadSource::CpuBusOperation
            && let Some(ly) = self.dmg_boot_power_on_visible_ly()
        {
            return ly;
        }

        let visible_ly = self.read_ly_without_skip_boot_lag();

        if self.skip_boot_ly_read_lag_active() {
            visible_ly.checked_sub(1).unwrap_or(TOTAL_SCANLINES - 1)
        } else {
            visible_ly
        }
    }

    fn read_ly_without_skip_boot_lag(&self) -> u8 {
        if self.console_model.is_cgb_family() {
            return self.read_cgb_ly();
        }

        if self.line_153_reads_as_ly0() {
            return 0;
        }

        if self.is_lcd_enabled()
            && self.ly < VISIBLE_SCANLINES
            && !self.lcd_restart_publication_phase_active()
            && !self.vblank_wrap_line0_ly_read_delay_active()
            && self.line_dot >= self.current_ly_read_advance_start_dot()
        {
            self.ly + 1
        } else {
            self.ly
        }
    }

    fn skip_boot_ly_read_lag_active(&self) -> bool {
        self.runtime.stat_state.skip_boot_ly_read_lag_active && self.is_lcd_enabled()
    }

    fn line_153_reads_as_ly0(&self) -> bool {
        self.is_lcd_enabled()
            && self.ly == TOTAL_SCANLINES - 1
            && self.line_dot >= LINE_153_LY_READ_ZERO_DOT
    }

    /// CGB `LY` changes just before the raster wrap, and a read that catches the change returns the bits that the old and new values share.
    ///
    /// AGE `ly` and `lcd-align-ly` pin the dots: CPU-CGB-E at normal speed sees every change one dot later than CPU-CGB-B and CPU-CGB-C do.
    fn read_cgb_ly(&self) -> u8 {
        if !self.is_lcd_enabled() {
            return self.ly;
        }

        let double_speed = self.runtime.stat_state.cpu_double_speed;
        let late_change = !double_speed && self.cgb_late_cpu_access_revision();

        if self.ly == TOTAL_SCANLINES - 1 {
            let zero_dot = CGB_LINE_153_LY_READ_ZERO_DOT + u16::from(late_change);
            return if self.line_dot >= zero_dot {
                0
            } else {
                self.ly
            };
        }

        let next_ly = self.ly + 1;
        match self.current_scanline_length().saturating_sub(self.line_dot) {
            0 => next_ly,
            1 if double_speed => next_ly,
            1 => self.ly & next_ly,
            CGB_LY_CHANGE_LEAD_DOTS if !late_change => self.ly & next_ly,
            _ => self.ly,
        }
    }

    fn vblank_wrap_line0_ly_read_delay_active(&self) -> bool {
        self.runtime.stat_state.vblank_wrap_line0_stat_delay_active && self.ly == 0
    }

    pub(in crate::ppu) fn current_access_mode(&self) -> PpuAccessMode {
        let restart_raster_state = self.lcd_restart_raster_state(self.line_dot);
        if !self.is_lcd_enabled() {
            PpuAccessMode::HBlank
        } else if let Some(raster_state) = restart_raster_state {
            raster_state.access_mode()
        } else if self.runtime.startup_mode_latch.is_none() && self.ly >= VISIBLE_SCANLINES {
            PpuAccessMode::VBlank
        } else if self.runtime.startup_mode_latch.is_none() && self.line_dot < MODE2_DOTS {
            PpuAccessMode::OamScan
        } else {
            let mode0_start_dot = self.current_mode0_start_dot();
            self.runtime
                .startup_mode_latch
                .unwrap_or_else(|| access_mode_from_raster(self.ly, self.line_dot, mode0_start_dot))
        }
    }

    /// Same answer as comparing [`Self::current_access_mode`] with VBlank, without working out where Mode `0` starts on the visible lines.
    pub(in crate::ppu) fn current_access_mode_is_vblank(&self) -> bool {
        let raster_decides_mode = self.runtime.startup_mode_latch.is_none();
        if raster_decides_mode && self.ly < VISIBLE_SCANLINES {
            return false;
        }
        self.current_access_mode() == PpuAccessMode::VBlank
    }

    pub(in crate::ppu) fn access_mode_for_line_dot(&self, line_dot: u16) -> PpuAccessMode {
        if !self.is_lcd_enabled() {
            return PpuAccessMode::HBlank;
        }

        if let Some(raster_state) = self.lcd_restart_raster_state(line_dot) {
            return raster_state.access_mode();
        }

        if self.ly >= VISIBLE_SCANLINES {
            return PpuAccessMode::VBlank;
        }

        if line_dot < MODE2_DOTS {
            return PpuAccessMode::OamScan;
        }

        access_mode_from_raster(self.ly, line_dot, self.current_mode0_start_dot())
    }

    pub(in crate::ppu) fn bus_access_mode_for_line_dot(&self, line_dot: u16) -> PpuAccessMode {
        let current_mode = self.access_mode_for_line_dot(line_dot);

        if !self.is_lcd_enabled() || self.ly >= VISIBLE_SCANLINES {
            return current_mode;
        }

        if current_mode == PpuAccessMode::HBlank
            && self.ly + 1 < VISIBLE_SCANLINES
            && line_dot + 4 >= self.current_scanline_length()
        {
            return PpuAccessMode::OamScan;
        }

        if current_mode == PpuAccessMode::OamScan && line_dot + 4 >= MODE2_DOTS {
            return PpuAccessMode::Drawing;
        }

        current_mode
    }

    pub(in crate::ppu) fn current_published_bus_access_mode(&self) -> PpuAccessMode {
        if let Some(mode) = self.dmg_boot_power_on_bus_access_mode() {
            return mode;
        }

        if self.console_model.is_cgb_family() {
            return self.cgb_vram_access_mode();
        }

        let published_line_dot = self.line_dot.saturating_sub(1);
        self.bus_access_mode_for_line_dot(published_line_dot)
    }

    pub(in crate::ppu) fn current_published_video_write_access_mode(&self) -> PpuAccessMode {
        if let Some(mode) = self.dmg_boot_power_on_bus_access_mode() {
            return mode;
        }

        if self.console_model.is_cgb_family() {
            return self.cgb_vram_access_mode();
        }

        if self.line_dot != 0 {
            self.access_mode_for_line_dot(self.line_dot - 1)
        } else if self.ly == 0 {
            self.current_access_mode()
        } else if self.ly > VISIBLE_SCANLINES {
            PpuAccessMode::VBlank
        } else {
            PpuAccessMode::HBlank
        }
    }

    pub(in crate::ppu) fn dmg_boot_power_on_visible_ly(&self) -> Option<u8> {
        let elapsed_mcycles = self.dmg_boot_power_on_elapsed_mcycles()?;
        Some(match elapsed_mcycles {
            0..=119 => 0,
            120..=233 => 1,
            _ => 2,
        })
    }

    pub(in crate::ppu) fn dmg_boot_power_on_stat_access_mode(&self) -> Option<PpuAccessMode> {
        let elapsed_mcycles = self.dmg_boot_power_on_elapsed_mcycles()?;
        Some(match elapsed_mcycles {
            0..=5 => PpuAccessMode::VBlank,
            6 => PpuAccessMode::HBlank,
            7..=26 => PpuAccessMode::OamScan,
            27..=69 => PpuAccessMode::Drawing,
            70..=120 => PpuAccessMode::HBlank,
            121..=140 => PpuAccessMode::OamScan,
            141..=183 => PpuAccessMode::Drawing,
            184..=234 => PpuAccessMode::HBlank,
            235 => PpuAccessMode::OamScan,
            _ => return None,
        })
    }

    pub(in crate::ppu) fn dmg_boot_power_on_bus_access_mode(&self) -> Option<PpuAccessMode> {
        let elapsed_mcycles = self.dmg_boot_power_on_elapsed_mcycles()?;
        Some(match elapsed_mcycles {
            0..=5 => PpuAccessMode::HBlank,
            6..=25 => PpuAccessMode::OamScan,
            26..=69 => PpuAccessMode::Drawing,
            70..=119 => PpuAccessMode::HBlank,
            120..=139 => PpuAccessMode::OamScan,
            140..=183 => PpuAccessMode::Drawing,
            184..=233 => PpuAccessMode::HBlank,
            234..=235 => PpuAccessMode::OamScan,
            _ => return None,
        })
    }

    pub(in crate::ppu) fn dmg_boot_power_on_elapsed_mcycles(&self) -> Option<u16> {
        if !self.runtime.stat_state.boot_power_on_ppu_phase_active
            || !self.console_model.is_dmg_family()
            || !self.is_lcd_enabled()
        {
            return None;
        }

        let frame_dots = self.dmg_boot_power_on_frame_dots();
        let base_dot = self.runtime.stat_state.boot_power_on_ppu_phase_base_dot % frame_dots;
        let current_dot = self.dmg_boot_power_on_current_frame_dot();
        let elapsed_dots = if current_dot >= base_dot {
            current_dot - base_dot
        } else {
            frame_dots - base_dot + current_dot
        };
        let elapsed_mcycles = (elapsed_dots / 4) as u16;
        (elapsed_mcycles <= DMG_BOOT_POWER_ON_MAX_DELAY_M_CYCLES).then_some(elapsed_mcycles)
    }

    pub(in crate::ppu) fn dmg_boot_power_on_current_frame_dot(&self) -> u32 {
        (u32::from(self.ly) * u32::from(DOTS_PER_SCANLINE) + u32::from(self.line_dot))
            % self.dmg_boot_power_on_frame_dots()
    }

    pub(in crate::ppu) fn dmg_boot_power_on_frame_dots(&self) -> u32 {
        u32::from(DOTS_PER_SCANLINE) * u32::from(TOTAL_SCANLINES)
    }
}
