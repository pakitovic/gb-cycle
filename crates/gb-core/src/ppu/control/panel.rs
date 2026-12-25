use super::*;

/// Dots of a panel row, and the dot on which the panel copies or clears it.
const PANEL_ROW_DOTS: u16 = 456;
const PANEL_ROW_COPY_DOT: u16 = 452;
/// Dots that a row must last before an LCD disable moves the panel to the next one.
const PANEL_ROW_ADVANCE_DOTS: u16 = 256;

/// Dots after which the panel has shown its 148 rows. An LCD enable on the last of them still finds the panel in the old frame (DocBoy `turn_off_y42_turn_on_y148_round1`). SameBoy measured 1171 more dots on AGB.
const CGB_PANEL_FRAME_DOTS: u32 = 148 * PANEL_ROW_DOTS as u32 + 1;
const AGB_PANEL_FRAME_DOTS: u32 = CGB_PANEL_FRAME_DOTS + 1_171;

const fn panel_frame_dots(console_model: ConsoleModel) -> u32 {
    if matches!(console_model, ConsoleModel::GameBoyAdvance) {
        AGB_PANEL_FRAME_DOTS
    } else {
        CGB_PANEL_FRAME_DOTS
    }
}

impl CgbPanelRowClock {
    fn blank_row_pixels() -> Vec<(u8, u16)> {
        vec![(0, RGB555_WHITE); SCREEN_WIDTH]
    }

    const fn selects_visible_row(&self) -> bool {
        self.row < VISIBLE_SCANLINES
    }
}

impl PpuPanelState {
    pub(in crate::ppu) fn clear_runtime_scanline_state(&mut self) {
        self.current_scanline_pixels.fill(0);
        self.current_scanline_bg_pixels.fill(0);
        self.current_scanline_mixed_pixels
            .fill(MixedPixel::background(0));
        self.current_scanline_bg_sources.fill(None);
        self.current_scanline_dmg_bg_forced_white.fill(false);
    }

    pub(in crate::ppu) fn clear_visible_buffers(&mut self) {
        self.fill_visible_buffers_with_panel_shade(0);
    }

    pub(in crate::ppu) fn fill_visible_buffers_with_panel_shade(&mut self, shade: u8) {
        let shade = shade.min(3);
        self.current_scanline_bg_sources.fill(None);
        self.current_scanline_pixels.fill(shade);
        self.framebuffer.fill(shade);
        self.framebuffer_rgb555.fill(panel_shade_to_rgb555(shade));
        self.framebuffer_layer_sources
            .fill(PpuFramebufferLayerSource::Backdrop);
        self.framebuffer_bgwin_colors.fill(shade);
        self.framebuffer_bgwin_forced_white.fill(false);
        self.framebuffer_bgwin_panel_shades.fill(shade);
        self.framebuffer_backdrop_panel_shades.fill(shade);
        self.framebuffer_bgwin_layer_sources
            .fill(PpuFramebufferLayerSource::Backdrop);
    }

    /// Copies a row that the PPU sent while the panel was out of step.
    fn copy_detached_row(&mut self, row: u8, pixels: &[(u8, u16)]) {
        self.blank_row_from(row, 0);
        let row_start = usize::from(row) * SCREEN_WIDTH;
        for (x, &(shade, color)) in pixels.iter().enumerate() {
            self.framebuffer[row_start + x] = shade;
            self.framebuffer_rgb555[row_start + x] = color;
        }
    }

    fn blank_row_from(&mut self, row: u8, first_x: usize) {
        let row_start = usize::from(row) * SCREEN_WIDTH;
        let range = row_start + first_x..row_start + SCREEN_WIDTH;
        self.framebuffer[range.clone()].fill(0);
        self.framebuffer_rgb555[range.clone()].fill(RGB555_WHITE);
        self.framebuffer_layer_sources[range.clone()].fill(PpuFramebufferLayerSource::Backdrop);
        self.framebuffer_bgwin_colors[range.clone()].fill(0);
        self.framebuffer_bgwin_forced_white[range.clone()].fill(false);
        self.framebuffer_bgwin_panel_shades[range.clone()].fill(0);
        self.framebuffer_backdrop_panel_shades[range.clone()].fill(0);
        self.framebuffer_bgwin_layer_sources[range].fill(PpuFramebufferLayerSource::Backdrop);
    }

    pub(in crate::ppu) fn reset_for_startup(&mut self) {
        self.cgb_row_clock = None;
        self.current_scanline_pixels.fill(0);
        self.current_scanline_bg_pixels.fill(0);
        self.current_scanline_mixed_pixels
            .fill(MixedPixel::background(0));
        self.current_scanline_bg_sources.fill(None);
        self.current_scanline_dmg_bg_forced_white.fill(false);
        self.framebuffer.fill(0);
        self.framebuffer_rgb555.fill(RGB555_WHITE);
    }

    pub(in crate::ppu) fn reset_for_scanline_start(&mut self) {
        self.clear_runtime_scanline_state();
    }
}

impl PpuRuntimeState {
    pub(in crate::ppu) fn reset_runtime_pipeline_state(&mut self) {
        self.mode2_scan_state.reset();
        self.window_state.reset();
        self.bg_pipeline_state.reset();
        self.obj_pipeline_state.reset();
        self.panel.clear_runtime_scanline_state();
    }

    pub(in crate::ppu) fn drop_awaiting_interrupts(&mut self, mask: u8) {
        for awaiting in &mut self.interrupts_awaiting_dots {
            *awaiting &= !mask;
        }
    }

    pub(in crate::ppu) fn reset_for_startup(&mut self) {
        self.pending_interrupts = 0;
        self.pending_interrupts_hidden_from_cpu_if = 0;
        self.interrupts_awaiting_dots = [0; 2];
        self.blank_frame_active = false;
        self.system_stop_active = false;
        self.cgb_stop_blocks_palettes = false;
        self.oam_corruption_controller = OamCorruptionController;
        self.mode2_scan_state.reset();
        self.window_state.reset();
        self.bg_pipeline_state.reset();
        self.obj_pipeline_state.reset();
        self.panel.reset_for_startup();
    }
}

impl Ppu {
    /// Whether the PPU output does not reach the CGB panel, which keeps the rows it already shows.
    pub(in crate::ppu) fn cgb_panel_is_blanked(&self) -> bool {
        self.console_model.is_cgb_family() && self.runtime.blank_frame_active
    }

    pub(in crate::ppu) fn push_detached_cgb_panel_pixel(
        &mut self,
        visible_x: usize,
        output_pixel: MixedPixel,
    ) {
        let pixel = (
            self.map_mixed_pixel_to_panel_shade(output_pixel),
            self.map_mixed_pixel_to_cgb_rgb555(output_pixel),
        );
        if let Some(clock) = &mut self.runtime.panel.cgb_row_clock {
            clock.row_pixels[visible_x] = pixel;
        }
    }

    /// Lets the CGB panel run on its own after an LCD disable. It copies what it has of the current row, without the pixels still inside the PPU pipeline, moves to the next one, and clears from there. The rows above keep their image.
    pub(in crate::ppu) fn detach_cgb_panel(&mut self) {
        let in_flight = self.visible_pixels_output_within_dots(PALETTE_WRITE_LEAD_DOTS);
        let mut clock = if let Some(mut clock) = self.runtime.panel.cgb_row_clock.take() {
            clock.row_pixels[in_flight].fill((0, RGB555_WHITE));
            if clock.selects_visible_row() {
                self.runtime
                    .panel
                    .copy_detached_row(clock.row, &clock.row_pixels);
                clock.row_pixels = CgbPanelRowClock::blank_row_pixels();
                clock.row += u8::from(clock.disable_advances_row);
            }
            clock
        } else {
            let frame_dots =
                u32::from(self.ly) * u32::from(PANEL_ROW_DOTS) + u32::from(self.line_dot);
            let dots_to_frame_end = panel_frame_dots(self.console_model).saturating_sub(frame_dots);
            let row = if dots_to_frame_end == 0 {
                0
            } else {
                self.ly.min(VISIBLE_SCANLINES)
            };
            if row < VISIBLE_SCANLINES {
                let sent_pixels = if self.ly == row { in_flight.start } else { 0 };
                self.runtime.panel.blank_row_from(row, sent_pixels);
            }
            CgbPanelRowClock {
                row: (row + 1).min(VISIBLE_SCANLINES),
                row_dots: 0,
                dots_to_frame_end,
                waits_for_frame: false,
                disable_advances_row: false,
                row_pixels: CgbPanelRowClock::blank_row_pixels(),
            }
        };
        clock.row_dots = 0;
        clock.waits_for_frame = false;
        clock.disable_advances_row = false;
        self.runtime.panel.cgb_row_clock = Some(clock);
    }

    /// The `LCDC` write that enables the LCD starts a panel frame over, but not the row that the panel is on.
    pub(in crate::ppu) fn restart_cgb_panel_frame(&mut self) {
        let frame_dots = panel_frame_dots(self.console_model);
        if let Some(clock) = &mut self.runtime.panel.cgb_row_clock {
            clock.dots_to_frame_end = frame_dots;
        }
    }

    pub(in crate::ppu) fn advance_cgb_panel(&mut self) {
        let lcd_enabled = self.is_lcd_enabled();
        let panel = &mut self.runtime.panel;
        let Some(clock) = &mut panel.cgb_row_clock else {
            return;
        };
        if clock.waits_for_frame {
            return;
        }

        let mut cleared_row = None;
        if clock.selects_visible_row() {
            clock.row_dots += 1;
            match clock.row_dots {
                PANEL_ROW_ADVANCE_DOTS => clock.disable_advances_row = true,
                PANEL_ROW_COPY_DOT => {
                    clock.row_pixels.fill((0, RGB555_WHITE));
                    cleared_row = Some(clock.row);
                }
                PANEL_ROW_DOTS => {
                    clock.row += 1;
                    clock.row_dots = 0;
                }
                _ => {}
            }
        }
        if clock.dots_to_frame_end != 0 {
            clock.dots_to_frame_end -= 1;
            if clock.dots_to_frame_end == 0 {
                clock.row = 0;
                clock.waits_for_frame = lcd_enabled;
            }
        }
        if let Some(row) = cleared_row {
            panel.blank_row_from(row, 0);
        }
    }
}
