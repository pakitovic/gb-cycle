use super::*;

impl Ppu {
    pub(in crate::ppu) fn maybe_abort_window_fetcher_to_background(
        &mut self,
        vram: &VramBusView<'_>,
    ) {
        if self.runtime.bg_pipeline_state.fetcher.source != PpuBgFetcherSource::Window {
            return;
        }

        if self.mode3_window_policy().fetcher_should_stay_windowed() {
            return;
        }

        self.maybe_disable_dmg_window_pixel_insertion_for_line();

        let state = &self.runtime.bg_pipeline_state;
        let tile_is_committed = self.line_dot
            > state.fetcher.tile_index_ready_line_dot + self.window_enable_write_lead_dots();
        if tile_is_committed && state.fetcher.stage != PpuBgFetcherStage::WindowActivating {
            // It finishes before the background resumes.
            return;
        }

        self.abort_window_fetcher_to_background_now(vram);
    }

    pub(super) fn abort_window_fetcher_to_background_now(&mut self, vram: &VramBusView<'_>) {
        // DMG hardware takes the tile column from the LCD position, not from where the background stopped. Until the first window tile index is read, the background column has not stepped back: the tile that follows the window start shows at once, and again in its own place.
        let repeats_next_column = self.console_model.is_dmg_family()
            && self
                .runtime
                .bg_pipeline_state
                .fetcher
                .first_window_tile_after_activation
            && !self
                .runtime
                .bg_pipeline_state
                .fetcher
                .rewind_bg_resume_after_first_tile_index_dot;
        if self.console_model.is_dmg_family() {
            let state = &mut self.runtime.bg_pipeline_state;
            state.fetcher.bg_resume_fetch_pixel =
                u16::from(state.visible_pixels_output) + state.fifo.len() as u16 + 1;
            if repeats_next_column {
                state.fetcher.bg_resume_fetch_pixel += u16::from(BG_TILE_WIDTH);
            }
            state.fetcher.rewind_bg_resume_after_first_tile_index_dot = false;
        }
        self.runtime
            .bg_pipeline_state
            .fetcher
            .abort_window_to_background();
        let fetch_x = self.runtime.bg_pipeline_state.fetcher.fetch_x;
        let context = self.background_fetch_context(fetch_x);
        let tile_map_address = context.tile_index_address();
        let tile_index = vram.read(tile_map_address as usize).unwrap_or(0);
        let cgb_bg_attrs = self.read_cgb_bg_tile_attributes(vram, tile_map_address);
        let tile_low_address = self.compute_fetch_tile_data_address_with_attributes(
            PpuBgFetcherSource::Background,
            fetch_x,
            tile_index,
            0,
            cgb_bg_attrs,
        );
        let tile_high_address = self.compute_fetch_tile_data_address_with_attributes(
            PpuBgFetcherSource::Background,
            fetch_x,
            tile_index,
            1,
            cgb_bg_attrs,
        );
        self.runtime.bg_pipeline_state.fetcher.tile_map_address = tile_map_address;
        self.runtime.bg_pipeline_state.fetcher.tile_index = tile_index;
        self.runtime.bg_pipeline_state.fetcher.cgb_bg_attrs = cgb_bg_attrs;
        self.runtime.bg_pipeline_state.fetcher.tile_data_address = tile_low_address;
        self.runtime.bg_pipeline_state.fetcher.tile_low_address = tile_low_address;
        self.runtime.bg_pipeline_state.fetcher.tile_high_address = tile_high_address;
        self.runtime.bg_pipeline_state.fetcher.tile_low =
            self.read_bg_tile_data_byte(vram, cgb_bg_attrs, tile_low_address);
        self.runtime.bg_pipeline_state.fetcher.tile_high =
            self.read_bg_tile_data_byte(vram, cgb_bg_attrs, tile_high_address);
        if repeats_next_column {
            self.runtime.bg_pipeline_state.fetcher.fetch_x = fetch_x - u16::from(BG_TILE_WIDTH);
        }
    }

    pub(super) fn repaint_current_scanline_background_dot(
        &mut self,
        visible_x: usize,
        bg_pixel: u8,
    ) {
        if self.runtime.panel.current_scanline_mixed_pixels[visible_x].source
            != MixedPixelSource::Background
        {
            return;
        }

        let bg_enabled = self.pixel_transfer_bg_enabled();
        let visible_output_driving =
            self.runtime.panel.visible_output == PpuVisibleOutputState::Driving;
        let output_pixel = MixedPixel::background(bg_pixel);
        let dmg_bg_forced_white = self.dmg_bg_panel_dot_is_forced_white(bg_enabled, output_pixel);
        let scanline_pixel = if visible_output_driving && !dmg_bg_forced_white {
            output_pixel.color
        } else {
            0
        };
        let panel_pixel = if visible_output_driving {
            if dmg_bg_forced_white {
                0
            } else {
                self.map_mixed_pixel_to_panel_shade(output_pixel)
            }
        } else {
            0
        };

        self.runtime.panel.current_scanline_bg_pixels[visible_x] = bg_pixel;
        self.write_bgwin_framebuffer_pixel(
            self.ly as usize * SCREEN_WIDTH,
            visible_x,
            bg_pixel,
            bg_enabled,
        );
        self.runtime.panel.current_scanline_mixed_pixels[visible_x] = output_pixel;
        self.runtime.panel.current_scanline_dmg_bg_forced_white[visible_x] = dmg_bg_forced_white;
        self.runtime.panel.current_scanline_pixels[visible_x] = scanline_pixel;
        self.write_framebuffer_pixel(
            self.ly as usize * SCREEN_WIDTH,
            visible_x,
            output_pixel,
            panel_pixel,
        );
    }
}
