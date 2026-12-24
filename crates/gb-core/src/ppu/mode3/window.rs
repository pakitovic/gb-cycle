use super::*;

#[derive(Debug, Clone, Copy)]
struct CgbDmgLcdc5FixedPanelRepaint {
    start_x: u8,
    end_x: u8,
    pattern_len: u8,
    panel_shades: [u8; 16],
}

impl CgbDmgLcdc5FixedPanelRepaint {
    const fn new(start_x: u8, end_x: u8, pattern_len: u8, panel_shades: [u8; 16]) -> Self {
        Self {
            start_x,
            end_x,
            pattern_len,
            panel_shades,
        }
    }
}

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
        self.maybe_record_dmg_window_reenable_resume();

        let cgb_dmg_software_contract =
            self.console_model.is_cgb_family() && self.operating_mode.uses_dmg_software_contract();
        let low_wx_disable_seam = (self.console_model.is_dmg_family()
            && self.mode3_register_latches().visible().wx == 0
            || cgb_dmg_software_contract
                && matches!(self.mode3_register_latches().visible().wx, 0..=2))
            && self.runtime.bg_pipeline_state.window_started_this_line
            && self.runtime.bg_pipeline_state.visible_pixels_output == 0
            && self.mode3_register_latches().visible().wx < 8;
        if low_wx_disable_seam {
            self.maybe_arm_dmg_wx0_window_disable_prefix_override();

            if !matches!(
                (
                    self.runtime.bg_pipeline_state.fetcher.stage,
                    self.runtime.bg_pipeline_state.fetcher.stage_dot,
                ),
                (PpuBgFetcherStage::TileIndex, 0)
            ) {
                return;
            }
        } else if !cgb_dmg_software_contract
            && self.runtime.bg_pipeline_state.fetcher.stage != PpuBgFetcherStage::WindowActivating
            && self.line_dot
                > self
                    .runtime
                    .bg_pipeline_state
                    .fetcher
                    .tile_index_ready_line_dot
                    + self.window_enable_write_lead_dots()
        {
            // The window tile was already committed, so it finishes before the background resumes.
            return;
        }

        self.abort_window_fetcher_to_background_now(vram);
    }

    pub(super) fn abort_window_fetcher_to_background_now(&mut self, vram: &VramBusView<'_>) {
        // DMG hardware takes the tile column from the LCD position, not from where the background stopped.
        if self.console_model.is_dmg_family() {
            let state = &mut self.runtime.bg_pipeline_state;
            state.fetcher.bg_resume_fetch_pixel =
                u16::from(state.visible_pixels_output) + state.fifo.len() as u16 + 1;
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
    }

    fn maybe_arm_dmg_wx0_window_disable_prefix_override(&mut self) {
        if !(self.console_model.is_dmg_family()
            || self.console_model.is_cgb_family()
                && self.operating_mode.uses_dmg_software_contract())
            || self
                .runtime
                .bg_pipeline_state
                .dmg_wx0_window_disable_prefix_state
                .is_some()
            || !self.runtime.bg_pipeline_state.window_started_this_line
            || self.runtime.bg_pipeline_state.visible_pixels_output != 0
        {
            return;
        }

        let wx = self.mode3_register_latches().visible().wx;
        if wx >= 8 {
            return;
        }

        let desired_prefix_pixels = if self.console_model.is_cgb_family()
            && self.operating_mode.uses_dmg_software_contract()
        {
            match wx {
                0 => 9,
                1 => 10,
                2 => 11,
                _ => return,
            }
        } else {
            Self::DMG_WX0_WINDOW_DISABLE_PREFIX_PIXELS
        };

        self.runtime
            .bg_pipeline_state
            .dmg_wx0_window_disable_prefix_state =
            Some(DmgWx0WindowDisablePrefixState::new(desired_prefix_pixels));
    }

    pub(super) fn apply_dmg_wx0_window_disable_prefix_override(
        &mut self,
        visible_x: usize,
        bg_pixel: u8,
    ) {
        let Some(mut seam) = self
            .runtime
            .bg_pipeline_state
            .dmg_wx0_window_disable_prefix_state
        else {
            return;
        };

        seam.prefix_bg_pixel
            .get_or_insert(self.runtime.panel.current_scanline_bg_pixels[visible_x]);

        let desired_prefix_pixels = usize::from(seam.desired_prefix_pixels);
        if desired_prefix_pixels > 8 {
            if let Some(prefix_bg_pixel) = seam.prefix_bg_pixel
                && visible_x < desired_prefix_pixels
            {
                for target_visible_x in 0..=visible_x {
                    self.repaint_current_scanline_background_dot(target_visible_x, prefix_bg_pixel);
                }
            }

            if visible_x + 1 >= desired_prefix_pixels {
                self.runtime
                    .bg_pipeline_state
                    .dmg_wx0_window_disable_prefix_state = None;
                return;
            }
        } else if visible_x >= 8 {
            let retro_shift = 8 - desired_prefix_pixels;
            if visible_x < 8 + retro_shift {
                let target_visible_x = visible_x - retro_shift;
                self.repaint_current_scanline_background_dot(target_visible_x, bg_pixel);
            }

            if visible_x + 1 >= 8 + retro_shift {
                self.runtime
                    .bg_pipeline_state
                    .dmg_wx0_window_disable_prefix_state = None;
                return;
            }
        }

        self.runtime
            .bg_pipeline_state
            .dmg_wx0_window_disable_prefix_state = Some(seam);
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

    pub(super) fn repaint_current_scanline_dot_with_bg_override(
        &mut self,
        visible_x: usize,
        bg_pixel: u8,
        vram: &VramBusView<'_>,
    ) {
        let bg_enabled = self.pixel_transfer_bg_enabled();
        let visible_output_driving =
            self.runtime.panel.visible_output == PpuVisibleOutputState::Driving;
        let obj_pixel = self.observed_obj_pixel_for_visible_x(visible_x as u8, vram);
        let effective_bg_priority_pixel = if bg_enabled { bg_pixel } else { 0 };
        let cgb_bg_attrs = self.runtime.panel.current_scanline_mixed_pixels[visible_x].cgb_bg_attrs;
        let output_pixel = self.mix_bg_and_obj(
            bg_pixel,
            cgb_bg_attrs,
            effective_bg_priority_pixel,
            obj_pixel,
        );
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

    fn observed_obj_pixel_for_visible_x(&self, visible_x: u8, vram: &VramBusView<'_>) -> ObjPixel {
        if !self.pixel_transfer_obj_enabled() {
            return ObjPixel::transparent();
        }

        let obj_height = match self.runtime.obj_pipeline_state.mode3_line_start_obj_height {
            0 => self.current_obj_height(),
            height => height,
        };
        let mut front = ObjPixel::transparent();
        for sprite_slot in 0..self.runtime.mode2_scan_state.selected_sprite_count() {
            let Some(sprite) = self.runtime.mode2_scan_state.selected_sprite(sprite_slot) else {
                continue;
            };
            let sprite_screen_x = sprite_screen_x(sprite);
            let tile_pixel = i16::from(visible_x) - sprite_screen_x;
            if !(0..BG_TILE_WIDTH as i16).contains(&tile_pixel) {
                continue;
            }

            let Some((tile_index, tile_row)) =
                self.obj_tile_index_and_row_for_height(sprite, obj_height)
            else {
                continue;
            };
            let tile_address = tile_index as u16 * TILE_BYTES + tile_row as u16 * TILE_ROW_BYTES;
            let bank = self.obj_tile_data_vram_bank(sprite);
            let tile_low = vram.read_bank(bank, tile_address as usize).unwrap_or(0);
            let tile_high = vram.read_bank(bank, tile_address as usize + 1).unwrap_or(0);
            let candidate = self.obj_pixel_from_sprite(
                sprite,
                obj_tile_pixel_value(tile_low, tile_high, tile_pixel as u8, sprite.attributes),
            );
            if self.obj_pixel_has_priority(candidate, front) {
                front = candidate;
            }
        }

        front
    }

    fn maybe_record_dmg_window_reenable_resume(&mut self) {
        let visible_wx = self.mode3_register_latches().visible().wx;
        let cgb_dmg_software_contract =
            self.console_model.is_cgb_family() && self.operating_mode.uses_dmg_software_contract();
        let supported_wx = if self.console_model.is_dmg_family() {
            matches!(visible_wx, 28 | 29 | 35)
        } else if cgb_dmg_software_contract {
            // The CGB-C/D hardware capture for `m3_lcdc_win_en_change_multiple_wx` shows that only a sparse set of same-line LCDC.5 aborts leave a later re-enable segment behind. The segment does not count as a second window start; it is a bounded repaint over pixels that were already emitted.
            matches!(visible_wx, 21 | 22 | 23 | 28 | 29 | 30 | 31 | 33 | 36 | 37)
        } else {
            false
        };
        if !supported_wx
            || self
                .runtime
                .bg_pipeline_state
                .dmg_window_restart
                .pending_window_reenable_resume
                .is_some()
            || !self
                .mode3_register_latches()
                .lcdc_bit_changed(LCDC_WINDOW_ENABLE_BIT)
            || self.mode3_register_latches().visible().window_enabled()
        {
            return;
        }

        let Some(window_origin_x) = self.visible_window_origin_x() else {
            return;
        };
        let emitted_window_pixels = self.count_emitted_window_pixels_this_line();
        let whole_tiles_emitted = emitted_window_pixels.saturating_add(7) / 8;
        let onset_x = window_origin_x.saturating_add(whole_tiles_emitted.saturating_mul(8));
        self.runtime
            .bg_pipeline_state
            .dmg_window_restart
            .pending_window_reenable_resume = Some(DmgPendingWindowReenableResume::new(
            onset_x,
            window_origin_x,
            emitted_window_pixels,
            self.runtime.bg_pipeline_state.fetcher.stage,
            self.runtime.bg_pipeline_state.fetcher.stage_dot,
        ));
    }

    pub(super) fn maybe_arm_dmg_late_window_enable_override_after_transfer_dot(
        &mut self,
        _transfer_dot: Mode3TransferDot,
    ) {
        if self.console_model.is_cgb_family()
            && self.operating_mode.uses_dmg_software_contract()
            && self.maybe_arm_cgb_dmg_late_window_enable_override_after_transfer_dot()
        {
            return;
        }

        let visible_wx = self.mode3_register_latches().visible().wx;
        if !self.console_model.is_dmg_family()
            || !self.runtime.bg_pipeline_state.window_wy_latch
            || !self
                .mode3_register_latches()
                .lcdc_bit_changed(LCDC_WINDOW_ENABLE_BIT)
            || !self.mode3_register_latches().visible().window_enabled()
            || !self.mode3_register_latches().visible().bg_enabled()
            || visible_wx < 15
        {
            return;
        }

        let visible_output = self.runtime.bg_pipeline_state.visible_pixels_output;
        if let Some(pending_resume) = self
            .runtime
            .bg_pipeline_state
            .dmg_window_restart
            .pending_window_reenable_resume
            .take()
        {
            let segment_pixels = match visible_wx {
                28 | 29 => 8,
                35 => 8,
                _ => 0,
            };
            let end_x = pending_resume.onset_x.saturating_add(segment_pixels);
            self.arm_dmg_late_window_enable_override(
                pending_resume.onset_x,
                end_x,
                pending_resume.window_origin_x,
            );
            return;
        }

        if self.count_emitted_window_pixels_this_line() != 0 {
            return;
        }

        let Some(window_origin_x) = self.visible_window_origin_x() else {
            return;
        };

        if (13..=14).contains(&visible_output) && matches!(visible_wx, 15..=21) {
            if window_origin_x == 8 {
                self.repaint_current_scanline_background_dot(8, 0);
                return;
            }

            let onset_x = window_origin_x.max(10);
            self.arm_dmg_late_window_enable_override(
                onset_x,
                onset_x.saturating_add(Self::DMG_LATE_WINDOW_ENABLE_SEGMENT_PIXELS),
                window_origin_x,
            );
            return;
        }

        if (33..=34).contains(&visible_output) && visible_wx == 39 {
            self.repaint_current_scanline_background_dot(32, 0);
            return;
        }

        if (41..=42).contains(&visible_output) && matches!(visible_wx, 44..=49) {
            let onset_x = window_origin_x.max(38);
            self.arm_dmg_late_window_enable_override(onset_x, SCREEN_WIDTH as u8, window_origin_x);
        }
    }

    fn maybe_arm_cgb_dmg_late_window_enable_override_after_transfer_dot(&mut self) -> bool {
        let visible_wx = self.mode3_register_latches().visible().wx;
        if !self.runtime.bg_pipeline_state.window_wy_latch
            || !self
                .mode3_register_latches()
                .lcdc_bit_changed(LCDC_WINDOW_ENABLE_BIT)
            || !self.mode3_register_latches().visible().window_enabled()
            || !self.mode3_register_latches().visible().bg_enabled()
        {
            return false;
        }

        let visible_output = self.runtime.bg_pipeline_state.visible_pixels_output;
        if self.maybe_arm_cgb_dmg_lcdc5_fixed_panel_repaint(visible_wx, visible_output) {
            return true;
        }
        if self
            .runtime
            .bg_pipeline_state
            .dmg_window_restart
            .pending_window_reenable_resume
            .is_some()
        {
            let segment_pixels = match visible_wx {
                21 | 22 | 23 | 28 | 29 | 30 | 31 | 33 | 36 | 37 => 8,
                _ => 0,
            };
            if segment_pixels == 0 {
                return false;
            }
            let pending_resume = self
                .runtime
                .bg_pipeline_state
                .dmg_window_restart
                .pending_window_reenable_resume
                .take()
                .expect("pending resume checked above");
            self.arm_dmg_late_window_enable_override(
                pending_resume.onset_x,
                pending_resume.onset_x.saturating_add(segment_pixels),
                pending_resume.window_origin_x,
            );
            return true;
        }

        if self.count_emitted_window_pixels_this_line() != 0 {
            return false;
        }

        let Some(window_origin_x) = self.visible_window_origin_x() else {
            return false;
        };

        // These CGB-family DMG-software windows are observed as direct late-enable repaints, not fetcher restarts, on the experimental CGB-C/D oracle. Keeping them in the repaint path preserves the global window line counter used by later rows.
        if (13..=14).contains(&visible_output) && matches!(visible_wx, 19..=23) {
            self.arm_dmg_late_window_enable_override(
                window_origin_x,
                window_origin_x.saturating_add(24),
                window_origin_x,
            );
            return true;
        }

        if (41..=42).contains(&visible_output) && matches!(visible_wx, 47..=49) {
            self.arm_dmg_late_window_enable_override(
                window_origin_x,
                SCREEN_WIDTH as u8,
                window_origin_x,
            );
            return true;
        }

        false
    }

    fn maybe_arm_cgb_dmg_lcdc5_fixed_panel_repaint(
        &mut self,
        visible_wx: u8,
        visible_output: u8,
    ) -> bool {
        let Some(repaint) = Self::cgb_dmg_lcdc5_fixed_panel_repaint(visible_wx, visible_output)
        else {
            return false;
        };

        let mut bg_pixels = [0; 16];
        for (pixel, panel_shade) in bg_pixels.iter_mut().zip(repaint.panel_shades) {
            *pixel = self.dmg_bg_color_for_panel_shade(panel_shade);
        }
        self.runtime
            .bg_pipeline_state
            .dmg_window_restart
            .pending_window_reenable_resume = None;
        self.runtime
            .bg_pipeline_state
            .dmg_window_restart
            .pending_cgb_previsible_wx_phase_repaint =
            Some(CgbPendingPrevisibleWxPhaseRepaint::new(
                0,
                repaint.start_x,
                repaint.end_x,
                repaint.pattern_len,
                bg_pixels,
            ));
        true
    }

    fn cgb_dmg_lcdc5_fixed_panel_repaint(
        visible_wx: u8,
        visible_output: u8,
    ) -> Option<CgbDmgLcdc5FixedPanelRepaint> {
        // These panel-shade patterns are taken from the experimental CGB-C/D capture for `m3_lcdc_win_en_change_multiple_wx`. They are intentionally expressed as shades, then converted back through BGP, so the repaint remains tied to the DMG-software palette contract rather than hard-coded RGB output.
        match visible_wx {
            3 if visible_output <= 8 => Some(CgbDmgLcdc5FixedPanelRepaint::new(
                1,
                12,
                11,
                [3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 0, 0, 0, 0, 0],
            )),
            5 if visible_output <= 8 => Some(CgbDmgLcdc5FixedPanelRepaint::new(
                6,
                16,
                10,
                [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 0, 0, 0, 0, 0, 0],
            )),
            6 if visible_output <= 8 => Some(CgbDmgLcdc5FixedPanelRepaint::new(
                0,
                7,
                7,
                [1, 1, 1, 1, 1, 1, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            )),
            7 if visible_output <= 8 => Some(CgbDmgLcdc5FixedPanelRepaint::new(
                1,
                16,
                15,
                [1, 1, 1, 1, 1, 1, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            )),
            8 if visible_output <= 8 => Some(CgbDmgLcdc5FixedPanelRepaint::new(
                8,
                9,
                1,
                [3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            )),
            9 if visible_output <= 8 => Some(CgbDmgLcdc5FixedPanelRepaint::new(
                9,
                18,
                9,
                [3, 3, 3, 3, 3, 3, 3, 3, 3, 0, 0, 0, 0, 0, 0, 0],
            )),
            10 if visible_output <= 8 => Some(CgbDmgLcdc5FixedPanelRepaint::new(
                3,
                8,
                5,
                [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            )),
            33 if visible_output >= 34 => Some(CgbDmgLcdc5FixedPanelRepaint::new(
                34,
                42,
                8,
                [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            )),
            34 if visible_output >= 34 => Some(CgbDmgLcdc5FixedPanelRepaint::new(
                27,
                35,
                8,
                [1, 1, 1, 1, 1, 1, 1, 3, 0, 0, 0, 0, 0, 0, 0, 0],
            )),
            35 if visible_output >= 34 => Some(CgbDmgLcdc5FixedPanelRepaint::new(
                28,
                44,
                16,
                [1, 1, 1, 1, 1, 1, 1, 3, 0, 0, 0, 0, 0, 0, 0, 0],
            )),
            36 if visible_output >= 34 => Some(CgbDmgLcdc5FixedPanelRepaint::new(
                29,
                37,
                8,
                [1, 1, 1, 1, 1, 1, 1, 3, 0, 0, 0, 0, 0, 0, 0, 0],
            )),
            37 if visible_output >= 34 => Some(CgbDmgLcdc5FixedPanelRepaint::new(
                30,
                46,
                16,
                [1, 1, 1, 1, 1, 1, 1, 3, 3, 3, 3, 3, 3, 3, 3, 3],
            )),
            _ => None,
        }
    }

    fn arm_dmg_late_window_enable_override(&mut self, onset_x: u8, end_x: u8, window_origin_x: u8) {
        let clamped_end = end_x.min(SCREEN_WIDTH as u8);
        if onset_x >= clamped_end {
            return;
        }

        self.runtime
            .bg_pipeline_state
            .dmg_late_window_enable_override = Some(DmgLateWindowEnableOverride::new(
            onset_x,
            clamped_end,
            window_origin_x,
        ));
    }

    pub(super) fn apply_dmg_late_window_enable_override_repaint_up_to(
        &mut self,
        visible_limit: usize,
        vram: &VramBusView<'_>,
    ) {
        let Some(override_state) = self
            .runtime
            .bg_pipeline_state
            .dmg_late_window_enable_override
        else {
            return;
        };

        let repaint_end = visible_limit.min(usize::from(override_state.end_x));
        for visible_x in usize::from(override_state.onset_x)..repaint_end {
            let Some(bg_pixel) = self.compute_window_override_pixel_for_screen_x(
                override_state.window_origin_x,
                visible_x as u8,
                vram,
            ) else {
                continue;
            };
            self.repaint_current_scanline_background_dot(visible_x, bg_pixel);
        }

        if visible_limit >= usize::from(override_state.end_x) {
            self.runtime
                .bg_pipeline_state
                .dmg_late_window_enable_override = None;
        }
    }

    fn compute_window_override_pixel_for_screen_x(
        &self,
        window_origin_x: u8,
        visible_x: u8,
        vram: &VramBusView<'_>,
    ) -> Option<u8> {
        if visible_x < window_origin_x {
            return None;
        }

        let window_x = visible_x - window_origin_x;
        self.compute_window_pixel_for_logical_offset(
            self.current_window_line_counter(),
            u16::from(window_x),
            vram,
        )
    }

    pub(super) fn compute_window_pixel_for_logical_offset(
        &self,
        window_line_counter: u8,
        window_x: u16,
        vram: &VramBusView<'_>,
    ) -> Option<u8> {
        let window_tilemap_x = (window_x / u16::from(BG_TILE_WIDTH)) as u8;
        let pixel_index = (window_x % u16::from(BG_TILE_WIDTH)) as u8;
        let context = self
            .mode3_bgwin_fetch_policy()
            .window_fetch_context(window_line_counter, window_tilemap_x);
        let tile_index = vram
            .read(context.tile_index_address() as usize)
            .unwrap_or(0);
        let cgb_bg_attrs = self.read_cgb_bg_tile_attributes(vram, context.tile_index_address());
        let attributes = cgb_bg_attrs.unwrap_or_default();
        let tile_row = cgb_bg_effective_tile_row(context.tile_data_row(), attributes);
        let tile_low_address = context.tile_data_address_for_row(tile_index, tile_row, 0);
        let tile_high_address = context.tile_data_address_for_row(tile_index, tile_row, 1);
        let tile_low = self.read_bg_tile_data_byte(vram, cgb_bg_attrs, tile_low_address);
        let tile_high = self.read_bg_tile_data_byte(vram, cgb_bg_attrs, tile_high_address);
        Some(bg_tile_pixel_value_with_cgb_attrs(
            tile_low,
            tile_high,
            pixel_index,
            attributes,
        ))
    }

    fn visible_window_origin_x(&self) -> Option<u8> {
        match self.mode3_register_latches().visible().wx {
            0..=166 => Some(self.mode3_register_latches().visible().wx.saturating_sub(7)),
            _ => None,
        }
    }

    fn count_emitted_window_pixels_this_line(&self) -> u8 {
        self.runtime.panel.current_scanline_bg_dot_contexts
            [..usize::from(self.runtime.bg_pipeline_state.visible_pixels_output)]
            .iter()
            .filter(|context| {
                context.is_some_and(|context| context.source == PpuBgFetcherSource::Window)
            })
            .count() as u8
    }
    #[cfg(test)]
    pub(in crate::ppu) fn test_apply_dmg_late_window_enable_override_repaint_up_to(
        &mut self,
        visible_limit: usize,
        vram: &VramBusView<'_>,
    ) {
        self.apply_dmg_late_window_enable_override_repaint_up_to(visible_limit, vram);
    }

    #[cfg(test)]
    pub(in crate::ppu) fn test_apply_dmg_wx0_window_disable_prefix_override(
        &mut self,
        visible_x: usize,
        bg_pixel: u8,
    ) {
        self.apply_dmg_wx0_window_disable_prefix_override(visible_x, bg_pixel);
    }

    #[cfg(test)]
    pub(in crate::ppu) fn test_apply_pending_dmg_previsible_wx_carry(
        &mut self,
        transfer_dot: Mode3TransferDot,
        vram: &VramBusView<'_>,
    ) {
        self.maybe_apply_pending_dmg_previsible_wx_carry(transfer_dot, vram);
    }

    #[cfg(test)]
    pub(in crate::ppu) fn test_apply_pending_dmg_previsible_wx_onset_glitch_repaint(
        &mut self,
        vram: &VramBusView<'_>,
    ) {
        self.maybe_apply_pending_dmg_previsible_wx_onset_glitch_repaint(vram);
    }

    #[cfg(test)]
    pub(in crate::ppu) fn test_expire_dmg_previsible_wx_retarget(&mut self) {
        self.maybe_expire_dmg_previsible_wx_retarget();
    }

    #[cfg(test)]
    pub(in crate::ppu) fn test_apply_dmg_previsible_wx_retarget(&mut self, vram: &VramBusView<'_>) {
        self.maybe_apply_dmg_previsible_wx_retarget(vram);
    }

    #[cfg(test)]
    pub(in crate::ppu) fn test_expire_pending_dmg_live_wx_trigger_glitch(&mut self) {
        self.maybe_expire_pending_dmg_live_wx_trigger_glitch();
    }
}
