use super::*;

/// At normal speed the CPU loses VRAM access two dots after Mode `3` starts; at double speed it loses it with the mode.
const CGB_NORMAL_SPEED_VRAM_LOCK_DELAY_DOTS: u16 = 2;
/// At double speed the next line's OAM scan locks OAM this many dots before the current line ends.
const CGB_DOUBLE_SPEED_OAM_SCAN_PRE_LOCK_DOTS: u16 = 1;
/// First dot without palette access, counted from the start of the VRAM lock delay.
const CGB_PALETTE_LOCK_DELAY_DOTS: u16 = 2;
/// Line `0` after an LCD enable has no OAM scan, and Mode `3` locks OAM writes one dot before it locks OAM reads.
const CGB_RESTART_LINE_OAM_WRITE_PRE_LOCK_DOTS: u16 = 1;

/// CPU-visible VRAM and OAM windows of the CGB family, as measured by the AGE `vram-read`, `oam-read`, and `oam-write` ROMs and by the Gambatte `vram_m3` and `oam_access` rows that shift the LCD phase with a speed switch.
///
/// Every window starts from the mode one dot behind the raster, which is the dot a CPU access observes.
impl Ppu {
    pub(in crate::ppu) fn cgb_vram_access_mode(&self) -> PpuAccessMode {
        let mode = self.cgb_observed_access_mode();

        if mode == PpuAccessMode::Drawing && self.cgb_vram_lock_pending() {
            if self.is_restart_first_line_active() {
                PpuAccessMode::HBlank
            } else {
                PpuAccessMode::OamScan
            }
        } else {
            mode
        }
    }

    /// Palette data locks one dot after VRAM (Gambatte `cgbpal_read_m3start_*`, `cgbpal_write_m3start_*`).
    pub(in crate::ppu) fn cgb_palette_access_mode(&self) -> PpuAccessMode {
        let mode = self.cgb_vram_access_mode();
        let lock_dot = if self.runtime.stat_state.cpu_double_speed {
            MODE2_DOTS + CGB_PALETTE_LOCK_DELAY_DOTS
        } else {
            MODE2_DOTS + CGB_NORMAL_SPEED_VRAM_LOCK_DELAY_DOTS + CGB_PALETTE_LOCK_DELAY_DOTS
        };

        if mode == PpuAccessMode::Drawing && self.line_dot < lock_dot {
            PpuAccessMode::OamScan
        } else {
            mode
        }
    }

    pub(in crate::ppu) fn cgb_oam_read_access_mode(&self) -> PpuAccessMode {
        let late_revision = self.cgb_late_cpu_access_revision();

        if late_revision && self.cgb_next_line_oam_scan_pre_lock_active() {
            return PpuAccessMode::OamScan;
        }

        let mode = self.cgb_observed_access_mode();
        let mode0_read_unlock_pending = late_revision
            && !self.runtime.stat_state.cpu_double_speed
            && mode == PpuAccessMode::HBlank
            && self.line_dot >= 2
            && self.access_mode_for_line_dot(self.line_dot - 2) == PpuAccessMode::Drawing;

        if mode0_read_unlock_pending {
            PpuAccessMode::Drawing
        } else {
            mode
        }
    }

    pub(in crate::ppu) fn cgb_oam_write_access_mode(&self) -> PpuAccessMode {
        if self.cgb_next_line_oam_scan_pre_lock_active() {
            return PpuAccessMode::OamScan;
        }

        if self.is_restart_first_line_active()
            && self.line_dot <= MODE2_DOTS
            && self.line_dot + CGB_RESTART_LINE_OAM_WRITE_PRE_LOCK_DOTS >= MODE2_DOTS
        {
            return PpuAccessMode::Drawing;
        }

        self.cgb_observed_access_mode()
    }

    /// Whether the raster is still inside the dots where Mode `3` has started without locking VRAM.
    pub(in crate::ppu) fn cgb_vram_lock_pending(&self) -> bool {
        self.console_model.is_cgb_family()
            && !self.runtime.stat_state.cpu_double_speed
            && self.line_dot <= MODE2_DOTS + CGB_NORMAL_SPEED_VRAM_LOCK_DELAY_DOTS
    }

    fn cgb_observed_access_mode(&self) -> PpuAccessMode {
        self.access_mode_for_line_dot(self.line_dot.saturating_sub(1))
    }

    fn cgb_next_line_oam_scan_pre_lock_active(&self) -> bool {
        let next_line_scans_oam = self.ly + 1 < VISIBLE_SCANLINES || self.ly == TOTAL_SCANLINES - 1;

        self.is_lcd_enabled()
            && next_line_scans_oam
            && self.runtime.stat_state.cpu_double_speed
            && self.line_dot + CGB_DOUBLE_SPEED_OAM_SCAN_PRE_LOCK_DOTS
                >= self.current_scanline_length()
    }

    /// AGE measures the later OAM read window and `LY` change on CPU-CGB-E and the earlier ones on CPU-CGB-B and CPU-CGB-C; CPU-CGB-D and AGB are assumed to follow CPU-CGB-E.
    pub(in crate::ppu) const fn cgb_late_cpu_access_revision(&self) -> bool {
        !self.hardware_revision.is_cgb_c_or_older()
    }
}
