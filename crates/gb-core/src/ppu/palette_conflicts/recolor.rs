use super::*;

impl Ppu {
    pub(in crate::ppu) fn retroactively_recolor_recent_pixels(
        &mut self,
        register: PpuPaletteRegister,
        transient_palette: u8,
        final_palette: u8,
        retroactive_pixels: usize,
        delay_final_palette: bool,
    ) {
        if self.visible_output != PpuVisibleOutputState::Driving {
            return;
        }

        let mut transient_palette_pending = matches!(register, PpuPaletteRegister::Bgp);
        let row_start = self.ly as usize * SCREEN_WIDTH;
        if !self.dmg_panel_live_write_state.recent_panel_dots.is_empty() {
            let recent_dots = self.recent_palette_conflict_panel_dots(register, retroactive_pixels);
            for dot in recent_dots.iter().rev() {
                if register == PpuPaletteRegister::Bgp && dot.dmg_bg_forced_white {
                    continue;
                }
                if !register_affects_pixel(register, dot.pixel) {
                    continue;
                }

                let use_transient_palette = transient_palette_pending;
                transient_palette_pending = false;
                if !use_transient_palette && delay_final_palette {
                    continue;
                }
                let palette = if use_transient_palette {
                    transient_palette
                } else {
                    final_palette
                };
                if register == PpuPaletteRegister::Bgp {
                    self.recolor_bgwin_framebuffer_pixel_with_palette(
                        row_start + usize::from(dot.visible_x),
                        palette,
                    );
                }
                let panel_pixel = self.map_mixed_pixel_to_panel_shade_with_palette_override(
                    dot.pixel, register, palette,
                );
                self.write_framebuffer_palette_override_pixel(
                    row_start + usize::from(dot.visible_x),
                    usize::from(dot.visible_x),
                    dot.pixel,
                    panel_pixel,
                    register,
                    palette,
                );
            }
            return;
        }

        for x in self.recent_palette_conflict_scanline_positions(register, retroactive_pixels) {
            if register == PpuPaletteRegister::Bgp && self.current_scanline_dmg_bg_forced_white[x] {
                continue;
            }
            let mixed_pixel = self.current_scanline_mixed_pixels[x];
            if !register_affects_pixel(register, mixed_pixel) {
                continue;
            }

            let use_transient_palette = transient_palette_pending;
            transient_palette_pending = false;
            if !use_transient_palette && delay_final_palette {
                continue;
            }
            let palette = if use_transient_palette {
                transient_palette
            } else {
                final_palette
            };
            if register == PpuPaletteRegister::Bgp {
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

    pub(in crate::ppu) fn record_visible_pixel_line_dot(&mut self, visible_x: usize) {
        let line_dot = self.line_dot;
        self.dmg_panel_live_write_state
            .recent_visible_pixel_line_dots[visible_x % CGB_PALETTE_WRITE_LEAD_DOTS] = line_dot;
    }

    /// Returns the visible pixels of this line that left the pipeline during the last `lead_dots` dots.
    pub(in crate::ppu) fn visible_pixels_output_within_dots(
        &self,
        lead_dots: usize,
    ) -> std::ops::Range<usize> {
        debug_assert!(lead_dots <= CGB_PALETTE_WRITE_LEAD_DOTS);
        let visible_end = usize::from(self.bg_pipeline_state.visible_pixels_output);
        let output_dots = &self
            .dmg_panel_live_write_state
            .recent_visible_pixel_line_dots;
        let start = (visible_end.saturating_sub(lead_dots)..visible_end)
            .find(|x| {
                self.line_dot
                    .checked_sub(output_dots[x % CGB_PALETTE_WRITE_LEAD_DOTS])
                    .is_some_and(|age| usize::from(age) < lead_dots)
            })
            .unwrap_or(visible_end);
        start..visible_end
    }

    /// Applies a DMG palette write on CGB hardware, where the new value replaces the old one in a single dot. The modeled pipeline outputs pixels ahead of the palette lookup, so the write also reaches the pixels output within that lead. Dots spent stalled on an object or window fetch count towards the lead.
    pub(in crate::ppu) fn apply_cgb_palette_write_to_pipeline_lead(
        &mut self,
        register: PpuPaletteRegister,
        palette: u8,
    ) {
        if self.visible_output != PpuVisibleOutputState::Driving {
            return;
        }

        let row_start = self.ly as usize * SCREEN_WIDTH;
        for x in self.visible_pixels_output_within_dots(CGB_PALETTE_WRITE_LEAD_DOTS) {
            let mixed_pixel = self.current_scanline_mixed_pixels[x];
            if !register_affects_pixel(register, mixed_pixel) {
                continue;
            }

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

    fn recent_palette_conflict_panel_dots(
        &self,
        _register: PpuPaletteRegister,
        retroactive_pixels: usize,
    ) -> Vec<PpuRecentPanelDot> {
        self.dmg_panel_live_write_state
            .recent_panel_dots
            .iter()
            .rev()
            .take(retroactive_pixels)
            .copied()
            .collect()
    }

    fn recent_palette_conflict_scanline_positions(
        &self,
        register: PpuPaletteRegister,
        retroactive_pixels: usize,
    ) -> Vec<usize> {
        let visible_x = self.bg_pipeline_state.visible_pixels_output as usize;
        if matches!(register, PpuPaletteRegister::Bgp) {
            let start = visible_x.saturating_sub(retroactive_pixels);
            return (start..visible_x).collect();
        }

        let Some(last_affected_x) = (0..visible_x)
            .rev()
            .find(|&x| register_affects_pixel(register, self.current_scanline_mixed_pixels[x]))
        else {
            return Vec::new();
        };

        let mut start = last_affected_x
            .saturating_add(1)
            .saturating_sub(retroactive_pixels);
        let affected_pixels_in_window = (start..=last_affected_x)
            .filter(|&x| register_affects_pixel(register, self.current_scanline_mixed_pixels[x]))
            .count();
        if affected_pixels_in_window == 2 {
            start = last_affected_x
                .saturating_add(1)
                .saturating_sub(retroactive_pixels + 2);
        }
        let mut positions = (start..=last_affected_x).collect::<Vec<_>>();
        let affected_positions = (0..visible_x)
            .filter(|&x| register_affects_pixel(register, self.current_scanline_mixed_pixels[x]))
            .collect::<Vec<_>>();
        if matches!(
            register,
            PpuPaletteRegister::Obp0 | PpuPaletteRegister::Obp1
        ) && let Some((&first_affected_x, remaining)) = affected_positions.split_first()
        {
            let leading_affected_is_isolated = remaining
                .first()
                .is_none_or(|&next_affected_x| next_affected_x > first_affected_x + 1);
            let leading_affected_is_too_old = first_affected_x < visible_x.saturating_sub(3);
            if leading_affected_is_isolated && leading_affected_is_too_old {
                positions.retain(|&x| x != first_affected_x);
            }
        }
        positions
    }

    pub(in crate::ppu) fn record_dmg_recent_panel_dot(
        &mut self,
        visible_x: u8,
        pixel: MixedPixel,
        dmg_bg_forced_white: bool,
    ) {
        if !self.uses_dmg_palette_live_write_model() || self.ly >= VISIBLE_SCANLINES {
            return;
        }

        if self.dmg_panel_live_write_state.recent_panel_dots.len()
            == DMG_PALETTE_RETROACTIVE_DOT_HISTORY
        {
            let _ = self
                .dmg_panel_live_write_state
                .recent_panel_dots
                .pop_front();
        }
        self.dmg_panel_live_write_state
            .recent_panel_dots
            .push_back(PpuRecentPanelDot {
                visible_x,
                pixel,
                dmg_bg_forced_white,
            });
    }

    pub(in crate::ppu) fn repeat_last_dmg_recent_panel_dot(&mut self) {
        let Some(last_dot) = self
            .dmg_panel_live_write_state
            .recent_panel_dots
            .back()
            .copied()
        else {
            return;
        };
        self.record_dmg_recent_panel_dot(
            last_dot.visible_x,
            last_dot.pixel,
            last_dot.dmg_bg_forced_white,
        );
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

    pub(in crate::ppu) fn dmg_palette_conflict_retroactive_pixels(
        &self,
        _register: PpuPaletteRegister,
    ) -> Option<usize> {
        if !self.uses_dmg_palette_live_write_model() || self.ly >= VISIBLE_SCANLINES {
            return None;
        }

        let retroactive_pixels = DMG_PALETTE_RETROACTIVE_PIXELS;

        match self.current_raster_state() {
            PpuRasterState::Active {
                mode: PpuAccessMode::Drawing,
                ..
            } => Some(retroactive_pixels),
            PpuRasterState::Active {
                mode: PpuAccessMode::HBlank,
                mode_dot,
                ..
            } if mode_dot < 4 => Some(retroactive_pixels.saturating_sub(1)),
            PpuRasterState::Disabled
            | PpuRasterState::LcdRestartFirstLine { .. }
            | PpuRasterState::Active { .. } => None,
        }
    }
}
