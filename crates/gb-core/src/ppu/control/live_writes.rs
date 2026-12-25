use super::*;

impl Ppu {
    pub(in crate::ppu) fn pixel_pipeline_bgp(&self) -> u8 {
        self.mode3_register_latches().visible().bgp
    }

    pub(in crate::ppu) fn pixel_transfer_bg_enabled(&self) -> bool {
        let lcdc = if self.console_model.is_cgb_family()
            && self.operating_mode.uses_dmg_software_contract()
        {
            self.lcdc
        } else {
            self.mode3_register_latches().visible().lcdc
        };
        lcdc & LCDC_BG_ENABLE_BIT != 0
    }

    pub(in crate::ppu) fn apply_dmg_lcdc0_live_bg_enable_write(
        &mut self,
        write_context: PpuMode3LiveRegisterWriteContext,
    ) {
        if !self.operating_mode.uses_dmg_software_contract()
            || !write_context.lcdc_changed(LCDC_BG_ENABLE_BIT)
        {
            return;
        }

        let bg_enabled = write_context.current_lcdc() & LCDC_BG_ENABLE_BIT != 0;
        let affected = self.visible_pixels_reached_by_lcdc_write();
        self.repaint_dmg_lcdc0_panel_range(affected.start as u8, affected.end as u8, bg_enabled);
    }

    /// In native CGB mode `LCDC.0` decides whether the BG can cover a sprite, and a write reaches as many output pixels as in compatibility mode (Gambatte `bgoff_bgon_sprite_below_window`).
    pub(in crate::ppu) fn apply_cgb_lcdc0_live_bg_priority_write(
        &mut self,
        write_context: PpuMode3LiveRegisterWriteContext,
    ) {
        if !self.is_cgb_native_mode()
            || !write_context.lcdc_changed(LCDC_BG_ENABLE_BIT)
            || self.runtime.panel.visible_output != PpuVisibleOutputState::Driving
        {
            return;
        }

        let bg_priority_enabled = write_context.current_lcdc() & LCDC_BG_ENABLE_BIT != 0;
        for x in self.visible_pixels_reached_by_lcdc_write() {
            let Some(layers) =
                self.runtime.panel.recent_cgb_pixel_layers[x % CGB_LCDC_PIXEL_LEAD_DOTS]
            else {
                continue;
            };
            let output_pixel = Self::mix_cgb_bg_and_obj(
                self.runtime.panel.current_scanline_bg_pixels[x],
                layers.bg_attrs,
                layers.obj,
                bg_priority_enabled,
            );
            self.runtime.panel.current_scanline_mixed_pixels[x] = output_pixel;
            self.runtime.panel.current_scanline_pixels[x] = output_pixel.color;
            let panel_pixel = self.map_mixed_pixel_to_panel_shade(output_pixel);
            self.write_framebuffer_pixel(
                self.ly as usize * SCREEN_WIDTH,
                x,
                output_pixel,
                panel_pixel,
            );
        }
    }

    /// A write that turns `LCDC.1` on only reaches the pixels still to be output.
    pub(in crate::ppu) fn apply_dmg_lcdc1_live_obj_enable_write(
        &mut self,
        write_context: PpuMode3LiveRegisterWriteContext,
    ) {
        if !self.operating_mode.uses_dmg_software_contract()
            || !write_context.lcdc_changed(LCDC_OBJ_ENABLE_BIT)
            || write_context.current_lcdc() & LCDC_OBJ_ENABLE_BIT != 0
        {
            return;
        }

        let affected = self.visible_pixels_reached_by_lcdc_write();
        self.repaint_dmg_lcdc1_panel_range(affected.start as u8, affected.end as u8);
    }

    /// Returns the pixels of this line that already left the pipeline and still change with an `LCDC.0` or `LCDC.1` write.
    fn visible_pixels_reached_by_lcdc_write(&self) -> std::ops::Range<usize> {
        if self.console_model.is_cgb_family() {
            return self.visible_pixels_output_within_dots(CGB_LCDC_PIXEL_LEAD_DOTS);
        }

        let palette_lead = self.visible_pixels_output_within_dots(PALETTE_WRITE_LEAD_DOTS);
        if palette_lead.start == 0 {
            palette_lead
        } else {
            self.visible_pixels_output_within_dots(DMG_LCDC_PIXEL_LEAD_DOTS)
        }
    }

    fn repaint_dmg_lcdc0_panel_range(&mut self, start_x: u8, end_x: u8, bg_enabled: bool) {
        self.repaint_dmg_panel_range(
            start_x,
            end_x,
            DmgPanelRangeRepaint::Lcdc0BgEnable { bg_enabled },
        );
    }

    fn repaint_dmg_lcdc1_panel_range(&mut self, start_x: u8, end_x: u8) {
        self.repaint_dmg_panel_range(start_x, end_x, DmgPanelRangeRepaint::Lcdc1ObjDisable);
    }

    fn repaint_dmg_panel_range(&mut self, start_x: u8, end_x: u8, repaint: DmgPanelRangeRepaint) {
        let context = self.dmg_panel_repaint_context();
        let bg_enabled = match repaint {
            DmgPanelRangeRepaint::Lcdc0BgEnable { bg_enabled } => bg_enabled,
            DmgPanelRangeRepaint::Lcdc1ObjDisable => self.pixel_transfer_bg_enabled(),
        };
        let dmg_bg_forced_white = context.visible_output_driving && !bg_enabled;
        let visible_range = usize::from(start_x)..usize::from(end_x);

        for x in visible_range.clone() {
            match repaint {
                DmgPanelRangeRepaint::Lcdc0BgEnable { .. } => {
                    let pixel = self.runtime.panel.current_scanline_mixed_pixels[x];
                    if !matches!(pixel.source, MixedPixelSource::Background) {
                        continue;
                    }
                    self.repaint_dmg_panel_output_pixel(
                        x,
                        pixel.color,
                        dmg_bg_forced_white,
                        context,
                    );
                }
                DmgPanelRangeRepaint::Lcdc1ObjDisable => {
                    let bg_pixel = self.runtime.panel.current_scanline_bg_pixels[x];
                    self.runtime.panel.current_scanline_mixed_pixels[x] =
                        MixedPixel::background(bg_pixel);
                    self.repaint_dmg_panel_output_pixel(x, bg_pixel, dmg_bg_forced_white, context);
                }
            }
        }
    }

    fn dmg_panel_repaint_context(&self) -> DmgPanelRepaintContext {
        DmgPanelRepaintContext {
            visible_output_driving: self.runtime.panel.visible_output
                == PpuVisibleOutputState::Driving,
            row_start: self.ly as usize * SCREEN_WIDTH,
            historical_bgp: self.pixel_pipeline_bgp(),
        }
    }

    fn repaint_dmg_panel_output_pixel(
        &mut self,
        x: usize,
        pixel_color: u8,
        dmg_bg_forced_white: bool,
        context: DmgPanelRepaintContext,
    ) {
        if self.cgb_panel_is_blanked() {
            self.push_detached_cgb_panel_pixel(x, MixedPixel::background(pixel_color));
            return;
        }

        let panel_pixel = if context.visible_output_driving {
            if dmg_bg_forced_white {
                0
            } else {
                self.apply_dmg_palette(context.historical_bgp, pixel_color)
            }
        } else {
            0
        };
        let scanline_pixel = if context.visible_output_driving && !dmg_bg_forced_white {
            pixel_color
        } else {
            0
        };

        let framebuffer_index = context.row_start + x;
        let bgwin_source = match self.runtime.panel.current_scanline_bg_sources[x] {
            Some(PpuBgFetcherSource::Background) => PpuFramebufferLayerSource::Background,
            Some(PpuBgFetcherSource::Window) => PpuFramebufferLayerSource::Window,
            None => PpuFramebufferLayerSource::Backdrop,
        };

        self.runtime.panel.current_scanline_dmg_bg_forced_white[x] = dmg_bg_forced_white;
        self.runtime.panel.current_scanline_pixels[x] = scanline_pixel;
        self.write_framebuffer_panel_shade(framebuffer_index, panel_pixel);
        if self.uses_cgb_compatibility_rgb555_adapter() && context.visible_output_driving {
            self.runtime.panel.framebuffer_rgb555[framebuffer_index] = if dmg_bg_forced_white {
                panel_shade_to_rgb555(panel_pixel)
            } else {
                self.map_mixed_pixel_to_cgb_compatibility_rgb555_with_palette_override(
                    MixedPixel::background(pixel_color),
                    PpuPaletteRegister::Bgp,
                    context.historical_bgp,
                )
            };
        }
        self.runtime.panel.framebuffer_layer_sources[framebuffer_index] = bgwin_source;
        self.runtime.panel.framebuffer_bgwin_colors[framebuffer_index] = pixel_color;
        self.runtime.panel.framebuffer_bgwin_forced_white[framebuffer_index] = dmg_bg_forced_white;
        self.runtime.panel.framebuffer_bgwin_panel_shades[framebuffer_index] = panel_pixel;
        self.runtime.panel.framebuffer_backdrop_panel_shades[framebuffer_index] =
            if context.visible_output_driving {
                self.apply_dmg_palette(context.historical_bgp, 0)
            } else {
                0
            };
        self.runtime.panel.framebuffer_bgwin_layer_sources[framebuffer_index] = bgwin_source;
    }

    pub(in crate::ppu) fn pixel_transfer_obj_enabled(&self) -> bool {
        self.mode3_register_latches().pixel_transfer_obj_enabled()
    }
}
