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

    /// The tile in flight becomes a background one, and the reads that it had already done are done again there.
    pub(super) fn abort_window_fetcher_to_background_now(&mut self, vram: &VramBusView<'_>) {
        let is_dmg_family = self.console_model.is_dmg_family();
        let fetcher = &mut self.runtime.bg_pipeline_state.fetcher;
        let first_tile_has_started = fetcher.first_window_tile_after_activation
            && !matches!(
                (fetcher.stage, fetcher.stage_dot),
                (PpuBgFetcherStage::WindowActivating, _) | (PpuBgFetcherStage::TileIndex, 0)
            );
        if is_dmg_family && first_tile_has_started {
            // The window start still counts as a background tile, so the tile that follows shows at once, and again in its own place.
            fetcher.background_column_offset += BG_TILE_WIDTH;
        }
        fetcher.abort_window_to_background();
        let (stage, tile_high_read) = (fetcher.stage, fetcher.tile_high_read);
        if matches!(
            stage,
            PpuBgFetcherStage::TileDataLow | PpuBgFetcherStage::TileDataHigh
        ) {
            self.read_bg_tile_index(vram);
        }
        if stage == PpuBgFetcherStage::TileDataHigh {
            self.read_bg_tile_plane(0, vram);
        }
        if tile_high_read {
            self.read_bg_tile_plane(1, vram);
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
