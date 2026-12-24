use super::*;

impl Ppu {
    pub(in crate::ppu) fn maybe_arm_dmg_previsible_wx_retarget(&mut self, previous_wx: u8, wx: u8) {
        let pending_previsible_trigger_x = self
            .runtime
            .bg_pipeline_state
            .dmg_window_restart
            .previsible_wx_retarget
            .and_then(|retarget| retarget.trigger_x);
        let pending_one_hidden_prefix_resume = self
            .runtime
            .bg_pipeline_state
            .dmg_window_restart
            .previsible_wx_retarget
            .is_some_and(|retarget| {
                matches!(
                    retarget.kind,
                    DmgPrevisibleWxRetargetKind::OneHiddenPrefixResume
                )
            });
        let visible_registers = self.mode3_register_latches().visible();
        let plan = Self::plan_dmg_previsible_wx_retarget(
            DmgPrevisibleWxRetargetPlanContext {
                dmg_software_contract: self.operating_mode.uses_dmg_software_contract(),
                cgb_dmg_software_contract: self.console_model.is_cgb_family()
                    && self.operating_mode.uses_dmg_software_contract(),
                drawing_mode: self.current_access_mode() == PpuAccessMode::Drawing,
                window_started_this_line: self.runtime.bg_pipeline_state.window_started_this_line,
                window_wy_latch: self.runtime.bg_pipeline_state.window_wy_latch,
                window_enabled: visible_registers.window_enabled(),
                bg_enabled: visible_registers.bg_enabled(),
                visible_pixels_output: self.runtime.bg_pipeline_state.visible_pixels_output,
                window_active_line_counter: self
                    .runtime
                    .bg_pipeline_state
                    .window_active_line_counter,
                pending_previsible_trigger_x,
                pending_one_hidden_prefix_resume,
                live_wx_can_still_start_later_this_line: self
                    .dmg_live_wx_write_can_still_start_later_this_line(wx),
                fetcher_source: self.runtime.bg_pipeline_state.fetcher.source,
            },
            previous_wx,
            wx,
        );
        self.apply_dmg_previsible_wx_plan(plan);
        self.maybe_arm_cgb_dmg_previsible_wx_phase_repaint(previous_wx, wx);
    }

    fn maybe_arm_cgb_dmg_previsible_wx_phase_repaint(&mut self, previous_wx: u8, wx: u8) {
        if self.console_model.is_cgb_family()
            && self.operating_mode.uses_dmg_software_contract()
            && self.current_access_mode() == PpuAccessMode::Drawing
            && previous_wx != wx
            && self.runtime.bg_pipeline_state.visible_pixels_output != 0
        {
            self.maybe_cancel_pending_cgb_previsible_wx_phase_repaint_before_commit();
        }

        if !self.console_model.is_cgb_family()
            || !self.operating_mode.uses_dmg_software_contract()
            || self.current_access_mode() != PpuAccessMode::Drawing
            || !self.runtime.bg_pipeline_state.window_started_this_line
            || !self.runtime.bg_pipeline_state.window_wy_latch
            || self.runtime.bg_pipeline_state.visible_pixels_output != 0
            || self.runtime.bg_pipeline_state.fetcher.source != PpuBgFetcherSource::Window
            || !self.mode3_register_latches().visible().window_enabled()
            || !self.mode3_register_latches().visible().bg_enabled()
        {
            return;
        }

        let active_window_line = self.runtime.bg_pipeline_state.window_active_line_counter;

        // CGB-family DMG software modes do not reuse the full DMG previsible retarget table, but low-WX writes that hit the active window tile phase leave a bounded raw-pixel repaint behind.
        let repaint = match (previous_wx, wx) {
            (4, 5) => Some(CgbPendingPrevisibleWxPhaseRepaint::new_wx4_to_wx5_fixed_prefix()),
            (4, 7..=166)
                if (wx - Self::DMG_VISIBLE_WINDOW_ORIGIN_WX).is_multiple_of(BG_TILE_WIDTH) =>
            {
                let trigger_x = wx.saturating_sub(Self::DMG_VISIBLE_WINDOW_ORIGIN_WX);
                let start_x = trigger_x.saturating_add(5);
                Some(
                    CgbPendingPrevisibleWxPhaseRepaint::new_current_high_plane_with_window_high_plane_as_low_plane(
                        trigger_x,
                        start_x,
                        start_x.saturating_add(BG_TILE_WIDTH),
                        u16::from(start_x.saturating_sub(5)),
                        active_window_line,
                    ),
                )
            }
            (4, 7..=166) if (wx - Self::DMG_VISIBLE_WINDOW_ORIGIN_WX) % BG_TILE_WIDTH == 2 => {
                let trigger_x = wx.saturating_sub(Self::DMG_VISIBLE_WINDOW_ORIGIN_WX);
                let start_x = trigger_x.saturating_add(4);
                Some(
                    CgbPendingPrevisibleWxPhaseRepaint::new_current_low_plane_into_high_plane(
                        start_x,
                        start_x,
                        start_x.saturating_add(BG_TILE_WIDTH),
                    ),
                )
            }
            (4, 7..=166) if (wx - Self::DMG_VISIBLE_WINDOW_ORIGIN_WX) % BG_TILE_WIDTH == 6 => {
                let trigger_x = wx.saturating_sub(Self::DMG_VISIBLE_WINDOW_ORIGIN_WX);
                let start_x = trigger_x.saturating_add(7);
                Some(CgbPendingPrevisibleWxPhaseRepaint::new_window_pixels(
                    trigger_x,
                    start_x,
                    start_x.saturating_add(BG_TILE_WIDTH),
                    u16::from(start_x.saturating_sub(5)),
                    active_window_line,
                ))
            }
            (5, 6) => Some(CgbPendingPrevisibleWxPhaseRepaint::new(
                0,
                0,
                8,
                8,
                [3, 3, 3, 3, 3, 0, 3, 1, 0, 0, 0, 0, 0, 0, 0, 0],
            )),
            (5, 7..=166) if (wx - Self::DMG_VISIBLE_WINDOW_ORIGIN_WX) % BG_TILE_WIDTH == 1 => {
                let cancel_guard_x = wx.saturating_sub(Self::DMG_VISIBLE_WINDOW_ORIGIN_WX);
                let start_x = wx
                    .saturating_sub(Self::DMG_VISIBLE_WINDOW_ORIGIN_WX)
                    .saturating_add(6);
                Some(CgbPendingPrevisibleWxPhaseRepaint::new(
                    cancel_guard_x,
                    start_x,
                    start_x.saturating_add(BG_TILE_WIDTH),
                    8,
                    [0, 0, 3, 0, 3, 0, 3, 3, 0, 0, 0, 0, 0, 0, 0, 0],
                ))
            }
            (6, 4) => Some(CgbPendingPrevisibleWxPhaseRepaint::new(
                0,
                0,
                SCREEN_WIDTH as u8,
                8,
                [3, 3, 3, 3, 3, 3, 3, 3, 0, 0, 0, 0, 0, 0, 0, 0],
            )),
            (6, 5) => Some(CgbPendingPrevisibleWxPhaseRepaint::new(
                0,
                0,
                SCREEN_WIDTH as u8,
                8,
                [1, 1, 3, 3, 3, 1, 3, 3, 0, 0, 0, 0, 0, 0, 0, 0],
            )),
            (6, 7) => Some(CgbPendingPrevisibleWxPhaseRepaint::new(
                0,
                0,
                16,
                16,
                [0, 0, 0, 0, 0, 0, 0, 3, 1, 1, 1, 1, 1, 3, 3, 3],
            )),
            (6, 7..=166) if (wx - Self::DMG_VISIBLE_WINDOW_ORIGIN_WX) % BG_TILE_WIDTH == 2 => {
                let start_x = wx
                    .saturating_sub(Self::DMG_VISIBLE_WINDOW_ORIGIN_WX)
                    .saturating_add(6);
                Some(CgbPendingPrevisibleWxPhaseRepaint::new(
                    start_x,
                    start_x,
                    start_x.saturating_add(BG_TILE_WIDTH),
                    8,
                    [3, 0, 0, 0, 0, 3, 3, 3, 0, 0, 0, 0, 0, 0, 0, 0],
                ))
            }
            _ => None,
        };

        self.runtime
            .bg_pipeline_state
            .dmg_window_restart
            .pending_cgb_previsible_wx_phase_repaint = repaint;
    }

    fn maybe_cancel_pending_cgb_previsible_wx_phase_repaint_before_commit(&mut self) {
        let Some(repaint) = self
            .runtime
            .bg_pipeline_state
            .dmg_window_restart
            .pending_cgb_previsible_wx_phase_repaint
        else {
            return;
        };

        // A later WX restore cancels the pending phase repaint until the observed phase guard has passed; each low-WX phase records the guard seen by CGB-family DMG-software tests.
        if self.runtime.bg_pipeline_state.visible_pixels_output <= repaint.cancel_guard_x {
            self.runtime
                .bg_pipeline_state
                .dmg_window_restart
                .clear_cgb_previsible_wx_phase_repaint();
        }
    }

    pub(in crate::ppu) fn maybe_arm_dmg_live_wx_trigger_glitch(&mut self, wx: u8) {
        let cgb_dmg_software_contract =
            self.console_model.is_cgb_family() && self.operating_mode.uses_dmg_software_contract();

        if !self.operating_mode.uses_dmg_software_contract()
            || self.current_access_mode() != PpuAccessMode::Drawing
            || !self.runtime.bg_pipeline_state.window_started_this_line
            || !self.runtime.bg_pipeline_state.window_wy_latch
            || !self.mode3_register_latches().visible().window_enabled()
            || !self.mode3_register_latches().visible().bg_enabled()
        {
            return;
        }

        if cgb_dmg_software_contract {
            if self.runtime.bg_pipeline_state.visible_pixels_output != 0
                || !self.cgb_dmg_software_previsible_wx_write_hits_window_tile_index(wx)
            {
                self.clear_dmg_previsible_wx_live_trigger_glitch();
                return;
            }
        } else if self.runtime.bg_pipeline_state.visible_pixels_output == 0 {
            return;
        }

        let trigger_x = match wx {
            7..=166 => wx.saturating_sub(7),
            _ => {
                self.clear_dmg_previsible_wx_live_trigger_glitch();
                return;
            }
        };
        if trigger_x < self.runtime.bg_pipeline_state.visible_pixels_output {
            self.clear_dmg_previsible_wx_live_trigger_glitch();
            return;
        }

        if trigger_x == self.runtime.bg_pipeline_state.visible_pixels_output {
            self.push_dmg_live_wx_trigger_glitch_pixel();
            self.clear_dmg_previsible_wx_live_trigger_glitch();
            return;
        }

        self.arm_dmg_previsible_wx_live_trigger_glitch(trigger_x);
    }

    pub(super) fn maybe_apply_dmg_previsible_wx_retarget(&mut self, vram: &VramBusView<'_>) {
        let Some(retarget) = self
            .runtime
            .bg_pipeline_state
            .dmg_window_restart
            .previsible_wx_retarget
        else {
            return;
        };

        if !self.operating_mode.uses_dmg_software_contract()
            || self.runtime.bg_pipeline_state.visible_pixels_output != 0
            || self.runtime.bg_pipeline_state.fetcher.source != PpuBgFetcherSource::Window
        {
            return;
        }

        if matches!(
            (
                self.runtime.bg_pipeline_state.fetcher.stage,
                self.runtime.bg_pipeline_state.fetcher.stage_dot,
            ),
            (PpuBgFetcherStage::WindowActivating, _) | (PpuBgFetcherStage::TileIndex, 0)
        ) {
            self.abort_window_fetcher_to_background_now(vram);
            self.runtime.bg_pipeline_state.window_started_this_line = false;
            self.runtime.bg_pipeline_state.window_active_line_counter =
                retarget.active_line_counter;
            self.clear_dmg_previsible_wx_live_trigger_glitch();
            if matches!(
                retarget.kind,
                DmgPrevisibleWxRetargetKind::OneHiddenPrefixResume
            ) {
                self.restore_current_fetcher_cached_slice_to_fifo();
            }
            if matches!(retarget.kind, DmgPrevisibleWxRetargetKind::CancelOnly) {
                self.restore_current_fetcher_cached_slice_to_fifo();
                if !(self.console_model.is_cgb_family()
                    && self.operating_mode.uses_dmg_software_contract())
                {
                    self.runtime.bg_pipeline_state.window_start_count_this_line = self
                        .runtime
                        .bg_pipeline_state
                        .window_start_count_this_line
                        .saturating_sub(1);
                }
                self.clear_dmg_previsible_wx_retarget_state();
            }
        }
    }

    pub(in crate::ppu) fn maybe_apply_pending_dmg_live_wx_trigger_glitch(
        &mut self,
        transfer_dot: Mode3TransferDot,
    ) {
        let Some(glitch) = self
            .runtime
            .bg_pipeline_state
            .dmg_window_restart
            .pending_live_wx_trigger_glitch
        else {
            return;
        };

        if !self.operating_mode.uses_dmg_software_contract()
            || transfer_dot.kind != Mode3TransferDotKind::ServedVisiblePixel
        {
            return;
        }

        if self.runtime.bg_pipeline_state.visible_pixels_output == glitch.trigger_x {
            self.push_dmg_live_wx_trigger_glitch_pixel();
            self.clear_dmg_previsible_wx_live_trigger_glitch();
        } else if self.runtime.bg_pipeline_state.visible_pixels_output > glitch.trigger_x {
            self.clear_dmg_previsible_wx_live_trigger_glitch();
        }
    }

    pub(super) fn maybe_apply_pending_dmg_previsible_wx_carry(
        &mut self,
        transfer_dot: Mode3TransferDot,
        vram: &VramBusView<'_>,
    ) {
        let Some(mut carry) = self
            .runtime
            .bg_pipeline_state
            .dmg_window_restart
            .pending_previsible_wx_carry
        else {
            return;
        };

        if !self.operating_mode.uses_dmg_software_contract()
            || transfer_dot.kind != Mode3TransferDotKind::ServedVisiblePixel
        {
            return;
        }

        if self.runtime.bg_pipeline_state.visible_pixels_output == carry.next_trigger_x {
            if let Some(pixel) = self.compute_window_pixel_for_logical_offset(
                carry.active_line_counter,
                carry.next_window_pixel_offset,
                vram,
            ) {
                self.runtime.bg_pipeline_state.fifo.push_front(pixel);
            }
            carry.next_trigger_x = carry.next_trigger_x.saturating_add(1);
            carry.next_window_pixel_offset = carry.next_window_pixel_offset.saturating_add(1);
            if carry.next_trigger_x >= carry.end_trigger_x {
                self.clear_dmg_previsible_wx_carry();
            } else {
                self.runtime
                    .bg_pipeline_state
                    .dmg_window_restart
                    .pending_previsible_wx_carry = Some(carry);
            }
        } else if self.runtime.bg_pipeline_state.visible_pixels_output > carry.next_trigger_x {
            self.clear_dmg_previsible_wx_carry();
        }
    }

    pub(super) fn maybe_apply_pending_dmg_previsible_wx_onset_glitch_repaint(
        &mut self,
        vram: &VramBusView<'_>,
    ) {
        if let Some(trigger_x) = self
            .runtime
            .bg_pipeline_state
            .dmg_window_restart
            .pending_previsible_wx_onset_glitch
            && self.runtime.bg_pipeline_state.visible_pixels_output > trigger_x
        {
            self.repaint_current_scanline_dot_with_bg_override(usize::from(trigger_x), 0, vram);
            self.clear_dmg_previsible_wx_onset_glitch();
        }
    }

    pub(super) fn maybe_apply_pending_cgb_previsible_wx_phase_repaint(
        &mut self,
        vram: &VramBusView<'_>,
    ) {
        let Some(repaint) = self
            .runtime
            .bg_pipeline_state
            .dmg_window_restart
            .pending_cgb_previsible_wx_phase_repaint
        else {
            return;
        };

        if !self.console_model.is_cgb_family()
            || !self.operating_mode.uses_dmg_software_contract()
            || self.runtime.bg_pipeline_state.visible_pixels_output < repaint.end_x
        {
            return;
        }

        let repaint_start = repaint.start_x.min(SCREEN_WIDTH as u8);
        let repaint_end = repaint.end_x.min(SCREEN_WIDTH as u8);
        let wx4_to_wx5_prefix_all_high = matches!(
            repaint.mode,
            CgbPrevisibleWxPhaseRepaintMode::Wx4ToWx5FixedPrefix
        )
        .then(|| self.cgb_wx4_to_wx5_current_prefix_is_all_high(repaint));
        for x in repaint_start..repaint_end {
            let bg_pixel = self.cgb_previsible_wx_phase_repaint_pixel(
                repaint,
                x,
                vram,
                wx4_to_wx5_prefix_all_high,
            );
            self.repaint_current_scanline_dot_with_bg_override(usize::from(x), bg_pixel, vram);
        }
        self.runtime
            .bg_pipeline_state
            .dmg_window_restart
            .clear_cgb_previsible_wx_phase_repaint();
    }

    fn cgb_previsible_wx_phase_repaint_pixel(
        &self,
        repaint: CgbPendingPrevisibleWxPhaseRepaint,
        x: u8,
        vram: &VramBusView<'_>,
        wx4_to_wx5_prefix_all_high: Option<bool>,
    ) -> u8 {
        match repaint.mode {
            CgbPrevisibleWxPhaseRepaintMode::FixedPattern => repaint.pixel_at(x),
            CgbPrevisibleWxPhaseRepaintMode::Wx4ToWx5FixedPrefix => {
                if wx4_to_wx5_prefix_all_high
                    .unwrap_or_else(|| self.cgb_wx4_to_wx5_current_prefix_is_all_high(repaint))
                {
                    self.runtime.panel.current_scanline_bg_pixels[usize::from(x)]
                } else {
                    repaint.pixel_at(x)
                }
            }
            CgbPrevisibleWxPhaseRepaintMode::CurrentLowPlaneIntoHighPlane => {
                let low_plane = self.runtime.panel.current_scanline_bg_pixels[usize::from(x)] & 1;
                low_plane | (low_plane << 1)
            }
            CgbPrevisibleWxPhaseRepaintMode::CurrentHighPlaneWithWindowHighPlaneAsLowPlane {
                source_start_x,
                window_line_counter,
            } => {
                let current_high_plane =
                    self.runtime.panel.current_scanline_bg_pixels[usize::from(x)] & 0b10;
                let source_x =
                    source_start_x.saturating_add(u16::from(x.saturating_sub(repaint.start_x)));
                let source_high_plane = self
                    .compute_window_pixel_for_logical_offset(window_line_counter, source_x, vram)
                    .map_or(0, |pixel| (pixel >> 1) & 1);
                current_high_plane | source_high_plane
            }
            CgbPrevisibleWxPhaseRepaintMode::WindowPixels {
                source_start_x,
                window_line_counter,
            } => {
                let source_x =
                    source_start_x.saturating_add(u16::from(x.saturating_sub(repaint.start_x)));
                self.compute_window_pixel_for_logical_offset(window_line_counter, source_x, vram)
                    .unwrap_or(0)
            }
        }
    }

    fn cgb_wx4_to_wx5_current_prefix_is_all_high(
        &self,
        repaint: CgbPendingPrevisibleWxPhaseRepaint,
    ) -> bool {
        let repaint_start = repaint.start_x.min(SCREEN_WIDTH as u8);
        let repaint_end = repaint.end_x.min(SCREEN_WIDTH as u8);
        (repaint_start..repaint_end)
            .all(|x| self.runtime.panel.current_scanline_bg_pixels[usize::from(x)] == 3)
    }

    #[cfg(test)]
    pub(in crate::ppu) fn test_apply_pending_cgb_previsible_wx_phase_repaint(
        &mut self,
        vram: &VramBusView<'_>,
    ) {
        self.maybe_apply_pending_cgb_previsible_wx_phase_repaint(vram);
    }

    pub(super) fn maybe_expire_dmg_previsible_wx_retarget(&mut self) {
        let Some(retarget) = self
            .runtime
            .bg_pipeline_state
            .dmg_window_restart
            .previsible_wx_retarget
        else {
            return;
        };

        if !self.operating_mode.uses_dmg_software_contract()
            || retarget.trigger_x.is_some_and(|trigger_x| {
                self.runtime.bg_pipeline_state.visible_pixels_output > trigger_x
            })
            || matches!(retarget.kind, DmgPrevisibleWxRetargetKind::CancelOnly)
                && self.runtime.bg_pipeline_state.visible_pixels_output != 0
        {
            self.clear_dmg_previsible_wx_expired_retarget_state();
        }
    }

    pub(super) fn maybe_expire_pending_dmg_live_wx_trigger_glitch(&mut self) {
        let Some(glitch) = self
            .runtime
            .bg_pipeline_state
            .dmg_window_restart
            .pending_live_wx_trigger_glitch
        else {
            return;
        };

        if self.runtime.bg_pipeline_state.visible_pixels_output > glitch.trigger_x {
            self.clear_dmg_previsible_wx_live_trigger_glitch();
        }
    }

    /// The match only disturbs the window when the FIFO sits on a tile boundary.
    fn push_dmg_live_wx_trigger_glitch_pixel(&mut self) {
        let fifo = &mut self.runtime.bg_pipeline_state.fifo;
        if fifo.len().is_multiple_of(usize::from(BG_TILE_WIDTH)) {
            fifo.push_back(0);
        }
    }

    fn dmg_live_wx_write_can_still_start_later_this_line(&self, wx: u8) -> bool {
        matches!(wx, 7..=165)
            && wx.saturating_sub(7) > self.runtime.bg_pipeline_state.visible_pixels_output
    }

    fn cgb_dmg_software_previsible_wx_write_hits_window_tile_index(&self, wx: u8) -> bool {
        self.console_model.is_cgb_family()
            && self.operating_mode.uses_dmg_software_contract()
            && self.runtime.bg_pipeline_state.fetcher.source == PpuBgFetcherSource::Window
            && matches!(wx, 7..=166)
            && wx.saturating_sub(7) >= self.runtime.bg_pipeline_state.current_transfer_x
            && (wx.saturating_sub(7) - self.runtime.bg_pipeline_state.current_transfer_x)
                .is_multiple_of(BG_TILE_WIDTH)
    }

    /// True from a window start until its first tile reaches the FIFO.
    pub(super) fn window_activation_in_progress(&self) -> bool {
        let state = &self.runtime.bg_pipeline_state;
        state.fetcher.source == PpuBgFetcherSource::Window
            && state.window_activation_transfer_x == Some(state.current_transfer_x)
            && state.fifo.is_empty()
    }

    /// Clearing `LCDC.5` while the CGB family is still activating the window ends the activation at once: the background goes on with the pixels that it had already fetched, and Mode `3` only keeps the dots already lost.
    #[inline]
    pub(in crate::ppu) fn maybe_cancel_cgb_window_activation(&mut self) {
        if self
            .runtime
            .bg_pipeline_state
            .cgb_window_activation_background
            .is_some()
        {
            self.cancel_cgb_window_activation_if_disabled();
        }
    }

    fn cancel_cgb_window_activation_if_disabled(&mut self) {
        let state = &mut self.runtime.bg_pipeline_state;
        if state.window_activation_transfer_x != Some(state.current_transfer_x) {
            state.cgb_window_activation_background = None;
            return;
        }
        // An object at the current position holds its pixel back, so there is nothing to resume yet.
        if self.window_comparator_enabled()
            || self.current_dot_has_pending_obj_hit()
            || self.runtime.obj_pipeline_state.fetch.stage != PpuObjFetcherStage::Idle
        {
            return;
        }
        let state = &mut self.runtime.bg_pipeline_state;
        if let Some(background) = state.cgb_window_activation_background.take() {
            state.fetcher = background.fetcher;
            state.push = background.push;
            state.fill = background.fill;
            state.fifo = background.fifo;
            state.startup_fifo_placeholders = background.startup_fifo_placeholders;
        }
    }

    /// `WX = 0` matches on any dot that drops a pixel at position `0`: the whole `SCX` discard and the first position after it.
    fn latch_window_wx0_match(&mut self, transfer_dot: Mode3TransferDot) {
        let state = &self.runtime.bg_pipeline_state;
        if transfer_dot.is_served() && state.window_wx0_match.is_none() {
            if state.window_wy_latch && self.window_comparator_wx() == 0 {
                self.runtime.bg_pipeline_state.window_wx0_match = Some(true);
            } else if state.current_transfer_x != 0 {
                self.runtime.bg_pipeline_state.window_wx0_match = Some(false);
            }
        }
    }

    fn window_start_decision(&self, transfer_dot: Mode3TransferDot) -> PpuMode3WindowStartDecision {
        // Until `WY` or `WX = 0` has matched there is nothing to start, whatever the other comparators see.
        let state = &self.runtime.bg_pipeline_state;
        if !state.window_wy_latch && state.window_wx0_match != Some(true) {
            return PpuMode3WindowStartDecision::NotReady;
        }
        self.mode3_window_policy()
            .start_decision_after_transfer_dot(
                transfer_dot,
                self.runtime.bg_pipeline_state.visible_pixels_output,
                self.runtime.bg_pipeline_state.current_transfer_x,
                self.runtime.bg_pipeline_state.initial_scx_discard,
                self.runtime.bg_pipeline_state.scx_discard_remaining,
                self.runtime.bg_pipeline_state.wx166_armed_this_line,
            )
    }

    pub(in crate::ppu) fn maybe_start_window_after_transfer_dot(
        &mut self,
        transfer_dot: Mode3TransferDot,
    ) -> bool {
        if self.operating_mode.uses_dmg_software_contract()
            && transfer_dot.kind == Mode3TransferDotKind::ServedVisiblePixel
            && self.runtime.bg_pipeline_state.scx_discard_remaining == 0
            && self.runtime.bg_pipeline_state.window_wy_latch
            && self.mode3_register_latches().visible().window_enabled()
            && self.mode3_register_latches().visible().bg_enabled()
            && self
                .runtime
                .bg_pipeline_state
                .dmg_window_restart
                .previsible_wx_retarget
                .is_some_and(|retarget| {
                    retarget.trigger_x == Some(self.runtime.bg_pipeline_state.visible_pixels_output)
                })
        {
            self.runtime
                .bg_pipeline_state
                .dmg_window_restart
                .pending_window_reenable_resume = None;
            self.runtime
                .bg_pipeline_state
                .dmg_late_window_enable_override = None;
            self.clear_dmg_previsible_wx_live_trigger_glitch();
            let retarget = self
                .runtime
                .bg_pipeline_state
                .dmg_window_restart
                .previsible_wx_retarget
                .take()
                .expect("checked above");
            let retained_same_scanline_trigger = self
                .runtime
                .bg_pipeline_state
                .dmg_window_restart
                .previsible_wx_retained_trigger_glitch_x
                .is_some();
            let retained_window_pixel_offset = if retained_same_scanline_trigger
                && retarget.window_pixel_offset % u16::from(BG_TILE_WIDTH) == 7
            {
                retarget.window_pixel_offset.saturating_add(1)
            } else {
                retarget.window_pixel_offset
            };
            self.apply_dmg_previsible_wx_restart(retarget, retained_window_pixel_offset);
            return true;
        }

        self.latch_window_wx0_match(transfer_dot);
        let decision = self.window_start_decision(transfer_dot);

        match decision {
            PpuMode3WindowStartDecision::NotReady => {
                self.maybe_arm_dmg_late_window_enable_override_after_transfer_dot(transfer_dot);
                false
            }
            PpuMode3WindowStartDecision::ArmWx166NextLine => {
                self.arm_window_for_next_line();
                false
            }
            PpuMode3WindowStartDecision::Match => {
                self.runtime.bg_pipeline_state.pending_window_match = Some(WindowMatch {
                    window_enabled: self.window_comparator_enabled(),
                });
                false
            }
        }
    }

    /// The window that `WX` asks for is already being fetched, so another match has nothing to start.
    fn window_is_being_fetched(&self) -> bool {
        self.runtime.bg_pipeline_state.window_started_this_line
            && self.runtime.bg_pipeline_state.fetcher.source == PpuBgFetcherSource::Window
    }

    /// Starts the window that matched on the previous dot. The background fetcher kept running in between, so a match with `LCDC.5` clear leaves no trace. On the DMG family, setting `LCDC.5` on this dot is still in time, but the background pixel of this dot goes out first.
    pub(in crate::ppu) fn finish_window_match(&mut self, vram: &VramBusView<'_>) {
        let Some(window_match) = self.runtime.bg_pipeline_state.pending_window_match.take() else {
            return;
        };
        if self.window_is_being_fetched() {
            return;
        }
        if !window_match.window_enabled {
            if self.console_model.is_dmg_family() && self.window_comparator_enabled() {
                self.runtime.bg_pipeline_state.pending_window_match = Some(WindowMatch {
                    window_enabled: true,
                });
            }
            return;
        }
        self.runtime
            .bg_pipeline_state
            .dmg_window_restart
            .pending_window_reenable_resume = None;
        self.runtime
            .bg_pipeline_state
            .dmg_late_window_enable_override = None;
        self.clear_dmg_previsible_wx_live_trigger_glitch();
        let scx_discard = self.window_scx_discard();
        if let Some(retarget) = self
            .runtime
            .bg_pipeline_state
            .dmg_window_restart
            .previsible_wx_retarget
            .take()
        {
            self.apply_dmg_previsible_wx_restart(retarget, retarget.window_pixel_offset);
        } else {
            self.start_window_fetcher_restart();
        }
        if scx_discard != 0 {
            // The window discards the fine scroll from its own first tile, and the background pixel already dropped does not count.
            let state = &mut self.runtime.bg_pipeline_state;
            state.initial_scx_discard = scx_discard;
            state.scx_discard_remaining = scx_discard;
            state.extend_mode3_by_one_dot();
        }
        // The activation dot was the one that matched, so the first tile index can already be read on this one.
        let _ = self.advance_bg_fetcher(vram);
        self.runtime
            .bg_pipeline_state
            .fetcher
            .tile_index_ready_line_dot = self.line_dot;
    }

    /// Whether the window of this line discards seven fine-scroll dots, of which only six drop a window column.
    pub(in crate::ppu) fn window_scx_discard_repeats_a_dot(&self) -> bool {
        let state = &self.runtime.bg_pipeline_state;
        state.window_wx0_match == Some(true)
            && state.window_activation_transfer_x == Some(0)
            && state.initial_scx_discard == 7
    }

    /// Fine-scroll pixels that a window starting now still has to discard. Only a `WX = 0` window starts before the discard.
    fn window_scx_discard(&self) -> u8 {
        let state = &self.runtime.bg_pipeline_state;
        if state.window_wx0_match == Some(true)
            && !state.window_started_this_line
            && state.current_transfer_x == 0
        {
            state.scx_discard_remaining + 1
        } else {
            0
        }
    }

    pub(in crate::ppu) fn start_window_fetcher_restart(&mut self) {
        let window_line_counter = self
            .runtime
            .window_state
            .window_line_counter
            .wrapping_add(self.runtime.bg_pipeline_state.window_start_count_this_line);
        self.start_window_fetcher_restart_with_row_mode(window_line_counter, true, 0, false);
    }

    /// A `WX = 166` match from the previous line starts this line with the window already active, so its fetch adds no dots. The hidden tile left of the screen already belongs to the window, so the screen starts at its second column.
    pub(in crate::ppu) fn maybe_start_line_inside_window(&mut self) {
        if !mem::take(&mut self.runtime.window_state.pending_wx166_next_line)
            || !self.window_comparator_enabled()
        {
            return;
        }
        if self.lcdc & LCDC_WINDOW_ENABLE_BIT == 0 {
            // The write that enables the window has not committed yet.
            self.count_reenabled_pending_window_row();
        }

        let active_line_counter = self.runtime.window_state.window_line_counter;
        let bg_pipeline_state = &mut self.runtime.bg_pipeline_state;
        bg_pipeline_state
            .fetcher
            .start_window_with_pixel_offset(0, u16::from(BG_TILE_WIDTH));
        bg_pipeline_state.fetcher.stage = PpuBgFetcherStage::TileIndex;
        bg_pipeline_state.fetcher.tile_index_ready_line_dot = self.line_dot;
        bg_pipeline_state.fetcher.first_window_tile_after_activation = false;
        bg_pipeline_state.window_started_this_line = true;
        bg_pipeline_state.window_activation_transfer_x = Some(0);
        bg_pipeline_state.window_active_line_counter = active_line_counter;
        bg_pipeline_state.window_start_count_this_line = 1;
    }

    /// The `WX = 166` match comes too late to start the window on this line. With the window enabled and not started yet, it still advances the window row, and the next line advances it again.
    fn arm_window_for_next_line(&mut self) {
        let window_enabled = self.window_comparator_enabled();
        let window_is_being_fetched = self.window_is_being_fetched();
        self.runtime.window_state.pending_wx166_next_line = true;
        let state = &mut self.runtime.bg_pipeline_state;
        state.wx166_armed_this_line = true;
        if window_enabled && !window_is_being_fetched {
            state.window_start_count_this_line = state.window_start_count_this_line.wrapping_add(1);
        }
    }

    /// Setting `LCDC.5` while a `WX = 166` match waits for the next line starts the window again, which costs one more row.
    pub(in crate::ppu) fn route_window_enable_write(&mut self, previous_lcdc: u8) {
        let window_set = self.lcdc & !previous_lcdc & LCDC_WINDOW_ENABLE_BIT != 0;
        if window_set && self.runtime.window_state.pending_wx166_next_line {
            self.count_reenabled_pending_window_row();
        }
    }

    fn count_reenabled_pending_window_row(&mut self) {
        let window_state = &mut self.runtime.window_state;
        window_state.window_line_counter = window_state.window_line_counter.wrapping_add(1);
    }

    fn apply_dmg_previsible_wx_restart(
        &mut self,
        retarget: DmgPrevisibleWxRetarget,
        window_pixel_offset: u16,
    ) {
        let (preserve_fifo, advance_tilemap) = match retarget.kind {
            DmgPrevisibleWxRetargetKind::RetainedFifoPrefixResume { advance_tilemap } => {
                (true, advance_tilemap)
            }
            DmgPrevisibleWxRetargetKind::CancelOnly
            | DmgPrevisibleWxRetargetKind::OneHiddenPrefixResume
            | DmgPrevisibleWxRetargetKind::PlainRestart => (false, false),
        };
        self.start_window_fetcher_restart_with_row_mode(
            retarget.active_line_counter,
            false,
            window_pixel_offset,
            preserve_fifo,
        );
        if advance_tilemap {
            self.runtime.bg_pipeline_state.fetcher.window_tilemap_x = self
                .runtime
                .bg_pipeline_state
                .fetcher
                .window_tilemap_x
                .wrapping_add(1);
        }
    }

    fn plan_dmg_previsible_wx_retarget(
        ctx: DmgPrevisibleWxRetargetPlanContext,
        previous_wx: u8,
        wx: u8,
    ) -> DmgPrevisibleWxPlan {
        let late_visible_write =
            ctx.dmg_software_contract && ctx.drawing_mode && ctx.visible_pixels_output != 0;
        if late_visible_write
            && ctx.pending_one_hidden_prefix_resume
            && !ctx.live_wx_can_still_start_later_this_line
        {
            let pending_distance = ctx
                .pending_previsible_trigger_x
                .unwrap_or(ctx.visible_pixels_output)
                .saturating_sub(ctx.visible_pixels_output);
            return DmgPrevisibleWxPlan {
                followup_markers: DmgPrevisibleWxFollowupMarkers::cleared(),
                action: if Self::dmg_late_write_keeps_one_hidden_prefix_resume(pending_distance) {
                    DmgPrevisibleWxPlanAction::KeepState
                } else {
                    DmgPrevisibleWxPlanAction::ClearRetargetAndGapArtifacts
                },
            };
        }

        let cancels_retarget = late_visible_write
            && ctx.pending_previsible_trigger_x
                == Some(ctx.visible_pixels_output.saturating_add(1));
        let followup_markers = DmgPrevisibleWxFollowupMarkers {
            cancel_background_override_onset_x: if cancels_retarget
                && !ctx.live_wx_can_still_start_later_this_line
            {
                ctx.pending_previsible_trigger_x
            } else {
                None
            },
            retained_trigger_glitch_x: if late_visible_write
                && ctx.pending_previsible_trigger_x.is_some()
                && !cancels_retarget
            {
                ctx.pending_previsible_trigger_x
            } else {
                None
            },
        };

        if late_visible_write {
            return DmgPrevisibleWxPlan {
                followup_markers,
                action: if cancels_retarget {
                    DmgPrevisibleWxPlanAction::ClearRetargetAndGapArtifacts
                } else if ctx.pending_previsible_trigger_x.is_some() {
                    DmgPrevisibleWxPlanAction::ClearOnsetGlitch
                } else {
                    DmgPrevisibleWxPlanAction::KeepState
                },
            };
        }

        if !ctx.dmg_software_contract
            || !ctx.drawing_mode
            || !ctx.window_started_this_line
            || !ctx.window_wy_latch
            || !ctx.window_enabled
            || !ctx.bg_enabled
        {
            return DmgPrevisibleWxPlan {
                followup_markers,
                action: DmgPrevisibleWxPlanAction::ClearRetargetAndGapArtifacts,
            };
        }

        if wx == previous_wx {
            return DmgPrevisibleWxPlan {
                followup_markers,
                action: DmgPrevisibleWxPlanAction::KeepState,
            };
        }

        let cancel_only_low_wx =
            Self::is_dmg_low_wx_cancel_only_retarget(previous_wx, wx, ctx.visible_pixels_output);
        if ctx.cgb_dmg_software_contract && !cancel_only_low_wx {
            return DmgPrevisibleWxPlan {
                followup_markers,
                action: DmgPrevisibleWxPlanAction::KeepState,
            };
        }
        let trigger_x = match wx {
            Self::DMG_VISIBLE_WINDOW_ORIGIN_WX..=165 => {
                Some(wx - Self::DMG_VISIBLE_WINDOW_ORIGIN_WX)
            }
            _ if cancel_only_low_wx => None,
            _ => {
                return DmgPrevisibleWxPlan {
                    followup_markers,
                    action: DmgPrevisibleWxPlanAction::ClearRetargetAndGapArtifacts,
                };
            }
        };
        let initial_hidden_skip = 7u8.saturating_sub(previous_wx);
        let visible_tail_len = BG_TILE_WIDTH.saturating_sub(initial_hidden_skip);
        let retained_fifo_prefix_resume = wx == Self::DMG_VISIBLE_WINDOW_ORIGIN_WX
            && trigger_x == Some(0)
            && Self::can_retain_dmg_fifo_prefix_resume(initial_hidden_skip)
            && ctx.visible_pixels_output == 0
            && ctx.fetcher_source == PpuBgFetcherSource::Window;
        let one_hidden_prefix_resume_offset =
            Self::uses_dmg_one_hidden_prefix_resume(initial_hidden_skip, cancel_only_low_wx)
                .then_some(
                    if trigger_x.is_some_and(|trigger_x| trigger_x <= visible_tail_len) {
                        0
                    } else {
                        u16::from(BG_TILE_WIDTH)
                    },
                );
        let raw_window_pixel_offset = if cancel_only_low_wx || trigger_x == Some(0) {
            0
        } else if let Some(resume_offset) = one_hidden_prefix_resume_offset {
            resume_offset
        } else {
            u16::from(initial_hidden_skip)
                + u16::from(trigger_x.expect("non-cancel retargets have a visible trigger"))
        };
        let visible_gap_len = trigger_x.unwrap_or(0).saturating_sub(visible_tail_len);
        let (window_pixel_offset, onset_glitch, carry) = if !cancel_only_low_wx
            && one_hidden_prefix_resume_offset.is_none()
            && initial_hidden_skip != 0
            && raw_window_pixel_offset != 0
        {
            let mut window_pixel_offset = raw_window_pixel_offset;
            let boundary_restart = window_pixel_offset % u16::from(BG_TILE_WIDTH) == 0;
            if boundary_restart {
                window_pixel_offset -= 1;
            }
            let onset_glitch = boundary_restart
                .then_some(trigger_x.expect("boundary restarts have a visible trigger"));
            let carry = (visible_gap_len != 0).then_some(DmgPendingPrevisibleWxCarry::new(
                visible_tail_len,
                trigger_x.expect("carry spans have a visible trigger"),
                ctx.window_active_line_counter,
                raw_window_pixel_offset - u16::from(visible_gap_len),
            ));
            (window_pixel_offset, onset_glitch, carry)
        } else {
            (raw_window_pixel_offset, None, None)
        };

        let retarget = if cancel_only_low_wx {
            DmgPrevisibleWxRetarget::new_cancel_only(
                ctx.window_active_line_counter,
                window_pixel_offset,
            )
        } else if retained_fifo_prefix_resume {
            DmgPrevisibleWxRetarget::new_retained_fifo_prefix_resume(
                trigger_x.expect("retained FIFO restarts have a visible trigger"),
                ctx.window_active_line_counter,
                window_pixel_offset,
                Self::dmg_retained_fifo_prefix_resume_advances_next_tilemap(initial_hidden_skip),
            )
        } else if one_hidden_prefix_resume_offset.is_some() {
            DmgPrevisibleWxRetarget::new_one_hidden_prefix_resume(
                trigger_x.expect("one-hidden-prefix resumes have a visible trigger"),
                ctx.window_active_line_counter,
                window_pixel_offset,
            )
        } else {
            DmgPrevisibleWxRetarget::new(
                trigger_x.expect("plain restarts have a visible trigger"),
                ctx.window_active_line_counter,
                window_pixel_offset,
            )
        };

        DmgPrevisibleWxPlan {
            followup_markers,
            action: DmgPrevisibleWxPlanAction::ArmRetarget {
                retarget,
                onset_glitch,
                carry,
            },
        }
    }

    fn dmg_late_write_keeps_one_hidden_prefix_resume(pending_distance: u8) -> bool {
        pending_distance <= Self::DMG_LATE_WRITE_ONE_HIDDEN_PREFIX_KEEP_DISTANCE
    }

    fn is_dmg_low_wx_cancel_only_retarget(
        previous_wx: u8,
        wx: u8,
        visible_pixels_output: u8,
    ) -> bool {
        previous_wx >= Self::DMG_LOW_WX_CANCEL_ONLY_PREVIOUS_WX_MIN
            && wx < Self::DMG_VISIBLE_WINDOW_ORIGIN_WX
            && visible_pixels_output == 0
    }

    fn can_retain_dmg_fifo_prefix_resume(initial_hidden_skip: u8) -> bool {
        initial_hidden_skip >= Self::DMG_RETAINED_FIFO_PREFIX_RESUME_MIN_HIDDEN_SKIP
    }

    fn uses_dmg_one_hidden_prefix_resume(
        initial_hidden_skip: u8,
        cancel_only_low_wx: bool,
    ) -> bool {
        initial_hidden_skip == Self::DMG_ONE_HIDDEN_PREFIX_SKIP && !cancel_only_low_wx
    }

    fn dmg_retained_fifo_prefix_resume_advances_next_tilemap(initial_hidden_skip: u8) -> bool {
        initial_hidden_skip >= Self::DMG_RETAINED_FIFO_PREFIX_NEXT_TILEMAP_MIN_HIDDEN_SKIP
    }

    fn apply_dmg_previsible_wx_plan(&mut self, plan: DmgPrevisibleWxPlan) {
        self.apply_dmg_previsible_wx_followup_markers(plan.followup_markers);

        match plan.action {
            DmgPrevisibleWxPlanAction::KeepState => {}
            DmgPrevisibleWxPlanAction::ClearOnsetGlitch => {
                self.clear_dmg_previsible_wx_onset_glitch();
            }
            DmgPrevisibleWxPlanAction::ClearRetargetAndGapArtifacts => {
                self.clear_dmg_previsible_wx_retarget_and_gap_artifacts();
            }
            DmgPrevisibleWxPlanAction::ArmRetarget {
                retarget,
                onset_glitch,
                carry,
            } => {
                self.arm_dmg_previsible_wx_retarget_state(retarget, onset_glitch, carry);
            }
        }
    }

    fn start_window_fetcher_restart_with_row_mode(
        &mut self,
        active_line_counter: u8,
        increment_start_count: bool,
        window_pixel_offset: u16,
        preserve_fifo: bool,
    ) {
        let bg_resume_fetch_pixel = self.runtime.bg_pipeline_state.fetcher.next_fetch_pixel;
        if self.console_model.is_cgb_family() && !self.operating_mode.uses_dmg_software_contract() {
            let state = &mut self.runtime.bg_pipeline_state;
            state.cgb_window_activation_background = Some(CgbWindowActivationBackground {
                fetcher: state.fetcher,
                push: state.push,
                fill: state.fill,
                fifo: state.fifo.clone(),
                startup_fifo_placeholders: state.startup_fifo_placeholders,
            });
        }
        if !preserve_fifo {
            self.runtime.bg_pipeline_state.fifo.clear();
        }
        self.runtime.bg_pipeline_state.startup_fifo_placeholders = 0;
        self.runtime.bg_pipeline_state.push.reset();
        self.runtime.bg_pipeline_state.fill.reset();
        if window_pixel_offset == 0 {
            self.runtime
                .bg_pipeline_state
                .fetcher
                .start_window(bg_resume_fetch_pixel);
        } else {
            self.runtime
                .bg_pipeline_state
                .fetcher
                .start_window_with_pixel_offset(bg_resume_fetch_pixel, window_pixel_offset);
        }
        if self
            .runtime
            .bg_pipeline_state
            .startup_alignment_seed_pending()
        {
            // A `WX = 0` window replaces the first tile of the line before it is pushed.
            self.runtime.bg_pipeline_state.startup_fetch_seam = BgStartupFetchSeamState::Inactive;
        }
        self.runtime.bg_pipeline_state.scx_discard_remaining = 0;
        self.runtime.bg_pipeline_state.window_started_this_line = true;
        self.runtime.bg_pipeline_state.window_activation_transfer_x =
            Some(self.runtime.bg_pipeline_state.current_transfer_x);
        self.runtime.bg_pipeline_state.window_active_line_counter = active_line_counter;
        if increment_start_count {
            self.runtime.bg_pipeline_state.window_start_count_this_line = self
                .runtime
                .bg_pipeline_state
                .window_start_count_this_line
                .wrapping_add(1);
        }
        self.clear_dmg_previsible_wx_restart_transients();
    }

    fn clear_dmg_previsible_wx_restart_transients(&mut self) {
        self.runtime
            .bg_pipeline_state
            .dmg_window_restart
            .clear_restart_transients();
    }

    fn restore_current_fetcher_cached_slice_to_fifo(&mut self) {
        let cached = BgCachedSlice::from_fetcher(self.runtime.bg_pipeline_state.fetcher);
        self.runtime.bg_pipeline_state.fifo.clear();
        self.runtime
            .bg_pipeline_state
            .push_cached_slice_fifo_pixels_with_skip(cached, 0);
    }

    fn apply_dmg_previsible_wx_followup_markers(
        &mut self,
        markers: DmgPrevisibleWxFollowupMarkers,
    ) {
        self.runtime
            .bg_pipeline_state
            .dmg_window_restart
            .apply_followup_markers(
                markers.cancel_background_override_onset_x,
                markers.retained_trigger_glitch_x,
            );
    }

    fn arm_dmg_previsible_wx_retarget_state(
        &mut self,
        retarget: DmgPrevisibleWxRetarget,
        onset_glitch: Option<u8>,
        carry: Option<DmgPendingPrevisibleWxCarry>,
    ) {
        self.runtime
            .bg_pipeline_state
            .dmg_window_restart
            .arm_previsible_wx_retarget_state(retarget, onset_glitch, carry);
    }

    fn arm_dmg_previsible_wx_live_trigger_glitch(&mut self, trigger_x: u8) {
        self.runtime
            .bg_pipeline_state
            .dmg_window_restart
            .arm_live_trigger_glitch(trigger_x);
    }

    fn clear_dmg_previsible_wx_retarget_and_gap_artifacts(&mut self) {
        self.runtime
            .bg_pipeline_state
            .dmg_window_restart
            .clear_retarget_and_gap_artifacts();
    }

    fn clear_dmg_previsible_wx_expired_retarget_state(&mut self) {
        self.runtime
            .bg_pipeline_state
            .dmg_window_restart
            .clear_expired_retarget_state();
    }

    fn clear_dmg_previsible_wx_retarget_state(&mut self) {
        self.runtime
            .bg_pipeline_state
            .dmg_window_restart
            .clear_retarget_state();
    }

    fn clear_dmg_previsible_wx_carry(&mut self) {
        self.runtime
            .bg_pipeline_state
            .dmg_window_restart
            .clear_carry();
    }

    fn clear_dmg_previsible_wx_live_trigger_glitch(&mut self) {
        self.runtime
            .bg_pipeline_state
            .dmg_window_restart
            .clear_live_trigger_glitch();
    }

    fn clear_dmg_previsible_wx_onset_glitch(&mut self) {
        self.runtime
            .bg_pipeline_state
            .dmg_window_restart
            .clear_onset_glitch();
    }
}
