use super::*;

impl Ppu {
    pub(in crate::ppu) fn record_visible_pixel_line_dot(&mut self, visible_x: usize) {
        let line_dot = self.line_dot;
        self.dmg_panel_live_write_state
            .recent_visible_pixel_line_dots[visible_x % PALETTE_WRITE_LEAD_DOTS] = line_dot;
    }

    /// Returns the visible pixels of this line that left the pipeline during the last `lead_dots` dots.
    pub(in crate::ppu) fn visible_pixels_output_within_dots(
        &self,
        lead_dots: usize,
    ) -> std::ops::Range<usize> {
        debug_assert!(lead_dots <= PALETTE_WRITE_LEAD_DOTS);
        let visible_end = usize::from(self.bg_pipeline_state.visible_pixels_output);
        let output_dots = &self
            .dmg_panel_live_write_state
            .recent_visible_pixel_line_dots;
        let start = (visible_end.saturating_sub(lead_dots)..visible_end)
            .find(|x| {
                self.line_dot
                    .checked_sub(output_dots[x % PALETTE_WRITE_LEAD_DOTS])
                    .is_some_and(|age| usize::from(age) < lead_dots)
            })
            .unwrap_or(visible_end);
        start..visible_end
    }

    /// Repaints the pixels that the pipeline output within its lead over the palette lookup. Dots spent stalled on an object or window fetch count towards the lead. On DMG the oldest of those pixels leaves while the register changes and shows `previous | value`, except for the first pixel of the line, which already shows the new value.
    pub(in crate::ppu) fn apply_palette_write_to_pipeline_lead(
        &mut self,
        register: PpuPaletteRegister,
        previous: u8,
        value: u8,
    ) {
        if self.visible_output != PpuVisibleOutputState::Driving {
            return;
        }

        let row_start = self.ly as usize * SCREEN_WIDTH;
        for x in self.visible_pixels_output_within_dots(PALETTE_WRITE_LEAD_DOTS) {
            let mixed_pixel = self.current_scanline_mixed_pixels[x];
            if !register_affects_pixel(register, mixed_pixel) {
                continue;
            }
            let output_dot = self
                .dmg_panel_live_write_state
                .recent_visible_pixel_line_dots[x % PALETTE_WRITE_LEAD_DOTS];
            let is_oldest_dot =
                usize::from(self.line_dot - output_dot) == PALETTE_WRITE_LEAD_DOTS - 1;
            let palette = if self.console_model.is_dmg_family() && is_oldest_dot && x != 0 {
                previous | value
            } else {
                value
            };

            if register == PpuPaletteRegister::Bgp {
                if self.current_scanline_dmg_bg_forced_white[x] {
                    continue;
                }
                self.recolor_bgwin_framebuffer_pixel_with_palette(row_start + x, palette);
            }
            let panel_pixel = self.map_mixed_pixel_to_panel_shade_with_palette_override(
                mixed_pixel,
                register,
                palette,
            );
            self.write_framebuffer_palette_override_pixel(
                row_start + x,
                x,
                mixed_pixel,
                panel_pixel,
                register,
                palette,
            );
        }
    }

    pub(in crate::ppu) fn map_mixed_pixel_to_panel_shade_with_palette_override(
        &self,
        pixel: MixedPixel,
        register: PpuPaletteRegister,
        palette_override: u8,
    ) -> u8 {
        let visible_registers = self.mode3_register_latches().visible();
        let palette = visible_registers.palette_for_mixed_pixel_with_override(
            pixel,
            register,
            palette_override,
            self.visible_palette_register_value(PpuPaletteRegister::Bgp),
            self.obj_palette_read_policy,
        );
        self.apply_dmg_palette(palette, pixel.color)
    }

    /// Whether the line still has pixels in flight between the modeled pipeline and the palette lookup.
    pub(in crate::ppu) fn palette_write_reaches_output(&self) -> bool {
        self.uses_dmg_palette_live_write_model()
            && self.ly < VISIBLE_SCANLINES
            && match self.current_raster_state() {
                PpuRasterState::Active { mode, mode_dot, .. } => {
                    mode == PpuAccessMode::Drawing
                        || mode == PpuAccessMode::HBlank
                            && usize::from(mode_dot) < PALETTE_WRITE_LEAD_DOTS
                }
                PpuRasterState::Disabled | PpuRasterState::LcdRestartFirstLine { .. } => false,
            }
    }
}
