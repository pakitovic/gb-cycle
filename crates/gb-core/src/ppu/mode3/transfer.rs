use super::*;

impl Ppu {
    pub(in crate::ppu) fn execute_transfer_service_plan(
        &mut self,
        plan: Mode3TransferServicePlan,
        vram: &VramBusView<'_>,
    ) -> Mode3TransferDot {
        let pixel = self.take_transfer_service_bg_pixel(plan);
        self.begin_transfer_service_execution(plan);
        self.execute_transfer_service_execution(plan, pixel, vram)
    }

    fn take_transfer_service_bg_pixel(&mut self, plan: Mode3TransferServicePlan) -> Option<u8> {
        if matches!(
            plan.execution,
            Mode3TransferServiceExecution::EmitVisiblePixel
        ) {
            None
        } else if plan.requires_real_bg_fifo_pixel() {
            self.runtime.bg_pipeline_state.pop_real_fifo_pixel()
        } else if plan.requires_effective_bg_fifo_pixel() {
            self.runtime
                .bg_pipeline_state
                .consume_effective_fifo_pixel()
        } else {
            None
        }
    }

    fn begin_transfer_service_execution(&mut self, plan: Mode3TransferServicePlan) {
        self.runtime.bg_pipeline_state.transfer_phase = Mode3TransferPhase::Output;
        if !matches!(
            plan.execution,
            Mode3TransferServiceExecution::ConsumeScxDiscard
                | Mode3TransferServiceExecution::EmitVisiblePixel
        ) {
            self.runtime
                .bg_pipeline_state
                .consume_startup_pre_visible_transfer_dot();
        }
    }

    fn execute_transfer_service_execution(
        &mut self,
        plan: Mode3TransferServicePlan,
        pixel: Option<u8>,
        vram: &VramBusView<'_>,
    ) -> Mode3TransferDot {
        match plan.execution {
            Mode3TransferServiceExecution::ConsumeScxDiscard => {
                self.execute_transfer_scx_discard(plan, pixel)
            }
            Mode3TransferServiceExecution::AdvancePreVisibleWithBgPop => {
                self.execute_transfer_previsible_bg_pop(plan, pixel)
            }
            Mode3TransferServiceExecution::AdvanceHiddenWithBgAndObjPop => {
                self.execute_transfer_hidden_bg_and_obj_pop(plan, pixel)
            }
            Mode3TransferServiceExecution::EmitVisiblePixel => {
                self.execute_transfer_visible_pixel(plan, vram)
            }
        }
    }

    fn execute_transfer_scx_discard(
        &mut self,
        plan: Mode3TransferServicePlan,
        pixel: Option<u8>,
    ) -> Mode3TransferDot {
        let _ = pixel
            .expect("startup scx discard must consume one effective BG FIFO slot before output");
        self.runtime.bg_pipeline_state.scx_discard_remaining -= 1;
        self.record_hidden_pixel_drop();
        Mode3TransferDot::served(plan.result_kind, true)
    }

    fn execute_transfer_previsible_bg_pop(
        &mut self,
        plan: Mode3TransferServicePlan,
        pixel: Option<u8>,
    ) -> Mode3TransferDot {
        let _ =
            pixel.expect("pre-visible startup transfer must consume one effective BG FIFO slot");
        self.runtime.bg_pipeline_state.current_transfer_x += 1;
        self.record_hidden_pixel_drop();
        Mode3TransferDot::served(plan.result_kind, false)
    }

    fn execute_transfer_hidden_bg_and_obj_pop(
        &mut self,
        plan: Mode3TransferServicePlan,
        pixel: Option<u8>,
    ) -> Mode3TransferDot {
        let _ = pixel.expect("hidden transfer must consume one effective BG FIFO slot");
        self.runtime.bg_pipeline_state.current_transfer_x += 1;
        self.record_hidden_pixel_drop();
        let _ = self.pop_obj_fifo_pixel();
        Mode3TransferDot::served(plan.result_kind, false)
    }

    fn execute_transfer_visible_pixel(
        &mut self,
        plan: Mode3TransferServicePlan,
        vram: &VramBusView<'_>,
    ) -> Mode3TransferDot {
        let bg_pixel = self
            .pop_visible_bg_fifo_pixel(vram)
            .expect("visible transfer plans must carry a BG pixel");
        let bg_enabled = self.pixel_transfer_bg_enabled();
        let visible_x = self.runtime.bg_pipeline_state.visible_pixels_output;
        let dmg_family = self.console_model.is_dmg_family();
        let dmg_software_contract = self.operating_mode.uses_dmg_software_contract();
        let effective_bg_priority_pixel = if bg_enabled { bg_pixel.color } else { 0 };
        let obj_pixel = self.pop_obj_fifo_pixel();
        let obj_pixel = if dmg_software_contract {
            self.apply_dmg_lcdc2_live_obj_size_output_override(obj_pixel, visible_x, vram)
        } else {
            obj_pixel
        };
        let output_pixel = self.mix_bg_and_obj(
            bg_pixel.color,
            bg_pixel.cgb_bg_attrs,
            effective_bg_priority_pixel,
            obj_pixel,
        );
        let dmg_bg_forced_white = self.dmg_bg_panel_dot_is_forced_white(bg_enabled, output_pixel);
        let panel_pixel = if self.runtime.panel.visible_output == PpuVisibleOutputState::Driving {
            if dmg_bg_forced_white {
                0
            } else {
                self.map_mixed_pixel_to_panel_shade(output_pixel)
            }
        } else {
            0
        };
        let scanline_pixel = if self.runtime.panel.visible_output == PpuVisibleOutputState::Driving
            && !dmg_bg_forced_white
        {
            output_pixel.color
        } else {
            0
        };
        let visible_x_index = visible_x as usize;
        self.runtime.panel.current_scanline_bg_pixels[visible_x_index] = bg_pixel.color;
        self.write_bgwin_framebuffer_pixel(
            self.ly as usize * SCREEN_WIDTH,
            visible_x_index,
            bg_pixel.color,
            bg_enabled,
        );
        self.runtime.panel.current_scanline_mixed_pixels[visible_x_index] = output_pixel;
        self.runtime.panel.current_scanline_dmg_bg_forced_white[visible_x_index] =
            dmg_bg_forced_white;
        self.runtime.panel.current_scanline_pixels[visible_x_index] = scanline_pixel;
        self.write_framebuffer_pixel(
            self.ly as usize * SCREEN_WIDTH,
            visible_x_index,
            output_pixel,
            panel_pixel,
        );
        if self.uses_dmg_palette_live_write_model() {
            self.record_visible_pixel_line_dot(visible_x_index);
        }
        if dmg_family
            || self.console_model.is_cgb_family()
                && self.operating_mode.uses_dmg_software_contract()
        {
            self.apply_dmg_wx0_window_disable_prefix_override(visible_x_index, bg_pixel.color);
        }
        if dmg_family
            || self.console_model.is_cgb_family()
                && self.operating_mode.uses_dmg_software_contract()
        {
            self.apply_dmg_late_window_enable_override_repaint_up_to(visible_x_index + 1, vram);
        }
        if self.operating_mode.uses_dmg_software_contract() {
            self.consume_dmg_lcdc0_bg_enable_visible_hold();
        }
        if self.operating_mode.uses_dmg_software_contract() {
            self.consume_dmg_lcdc1_obj_enable_visible_hold();
        }
        self.runtime.bg_pipeline_state.current_transfer_x = self
            .runtime
            .bg_pipeline_state
            .current_transfer_x
            .saturating_add(1);
        self.runtime.bg_pipeline_state.visible_pixels_output += 1;
        if usize::from(self.runtime.bg_pipeline_state.visible_pixels_output) == SCREEN_WIDTH - 1 {
            self.runtime.bg_pipeline_state.second_to_last_pixel_dot = Some(self.line_dot);
        }
        Mode3TransferDot::served(plan.result_kind, false)
    }

    pub(in crate::ppu) fn pop_visible_bg_fifo_pixel(
        &mut self,
        vram: &VramBusView<'_>,
    ) -> Option<BgOutputPixel> {
        let visible_x = self.runtime.bg_pipeline_state.visible_pixels_output as usize;
        let pixel = self.runtime.bg_pipeline_state.pop_visible_fifo_pixel()?;
        if self
            .runtime
            .bg_pipeline_state
            .dmg_window_restart
            .previsible_wx_cancel_background_override_onset_x
            .is_some_and(|onset_x| self.runtime.bg_pipeline_state.visible_pixels_output >= onset_x)
        {
            self.runtime.panel.current_scanline_bg_dot_contexts[visible_x] = None;
            return Some(BgOutputPixel::new(
                self.dmg_bg_color_for_panel_shade(0),
                None,
            ));
        }
        let Some(cached) = pixel.cached else {
            self.runtime.panel.current_scanline_bg_dot_contexts[visible_x] = None;
            return Some(BgOutputPixel::new(pixel.color, pixel.cgb_bg_attrs()));
        };
        self.runtime.panel.current_scanline_bg_dot_contexts[visible_x] =
            Some(PpuRecentBgDotContext {
                source: cached.cached.source,
                fetch_x: cached.cached.fetch_x,
                pixel_index: cached.pixel_index,
                tile_index: cached.cached.tile_index,
            });
        let (color, attributes) = self.bg_fetch_timeline_pixel(cached, pixel.color, vram);
        Some(BgOutputPixel::new(color, attributes))
    }

    /// Whether Mode `3` stops for the selected sprites. The CGB family fetches them even with `LCDC.1` clear and only hides their pixels (Gambatte `oamdma/late_sp*_ds`, `sprites/late_disable_ds`).
    pub(in crate::ppu) fn obj_enabled(&self) -> bool {
        self.console_model.is_cgb_family() || self.dmg_object_fetch_enabled()
    }
}
