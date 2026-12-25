use super::*;

impl Ppu {
    /// True from a window start until its first tile reaches the FIFO.
    pub(super) fn window_activation_in_progress(&self) -> bool {
        let state = &self.runtime.bg_pipeline_state;
        state.fetcher.source == PpuBgFetcherSource::Window
            && state.window_activation_transfer_x == Some(state.current_transfer_x)
            && state.fifo.is_empty()
    }

    /// Clearing `LCDC.5` while the CGB family fetches the first window tile cancels the window: the background goes on with the pixels that it had already fetched, and Mode `3` only keeps the dots already lost.
    #[inline]
    pub(in crate::ppu) fn advance_cgb_window_cancellation(&mut self, vram: &VramBusView<'_>) {
        let state = &self.runtime.bg_pipeline_state;
        if state.cgb_window_activation_background.is_some() {
            self.cancel_cgb_window_activation_if_disabled();
        } else if state.cgb_cancelled_window.is_some() {
            self.watch_cancelled_window_reenable(vram);
        }
    }

    fn cancel_cgb_window_activation_if_disabled(&mut self) {
        let line_dot = self.line_dot;
        let state = &mut self.runtime.bg_pipeline_state;
        let fetched_dots = state
            .cgb_window_activation_background
            .as_ref()
            .map_or(0, |background| line_dot - background.window_start_dot);
        if state.window_activation_transfer_x != Some(state.current_transfer_x)
            || fetched_dots >= BG_SLICE_FETCH_DOTS
        {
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
            state.cgb_cancelled_window = Some(CgbCancelledWindow {
                fetched_dots,
                transfer_x: state.current_transfer_x,
                queued_background_pixels: state.fifo.len() as u8,
                reenable_transfer_x: None,
            });
        }
    }

    /// Setting `LCDC.5` again as the position leaves `WX` still finds the match, and turns the pixel at `WX` into a window one.
    fn watch_cancelled_window_reenable(&mut self, vram: &VramBusView<'_>) {
        let window_enabled = self.window_comparator_enabled();
        let state = &mut self.runtime.bg_pipeline_state;
        let transfer_x = state.current_transfer_x;
        let Some(cancelled) = &mut state.cgb_cancelled_window else {
            return;
        };
        let reenabled_now = window_enabled && cancelled.reenable_transfer_x.is_none();
        if reenabled_now {
            cancelled.reenable_transfer_x = Some(transfer_x);
        }
        let cancelled = *cancelled;
        if transfer_x >= cancelled.transfer_x + 2 * BG_TILE_WIDTH {
            state.cgb_cancelled_window = None;
        }
        if reenabled_now && cancelled.reenabled_on_match() && cancelled.fetched_dots != 0 {
            let color = self.first_window_tile_pixel(BG_TILE_WIDTH - 1, vram).color;
            if let Some(visible_x) = self
                .runtime
                .bg_pipeline_state
                .visible_pixels_output
                .checked_sub(1)
            {
                self.repaint_current_scanline_background_dot(usize::from(visible_x), color);
            }
        }
    }

    fn first_window_tile_pixel(&self, column: u8, vram: &VramBusView<'_>) -> BgOutputPixel {
        let context = self
            .mode3_bgwin_fetch_policy()
            .window_fetch_context(self.current_window_line_counter(), 0);
        let tile_map_address = context.tile_index_address();
        let tile_index = vram.read(usize::from(tile_map_address)).unwrap_or(0);
        let cgb_bg_attrs = self.read_cgb_bg_tile_attributes(vram, tile_map_address);
        let attributes = cgb_bg_attrs.unwrap_or_default();
        let row = cgb_bg_effective_tile_row(context.tile_data_row(), attributes);
        let [low, high] = [0, 1].map(|plane| {
            let address = context.tile_data_address_for_row(tile_index, row, plane);
            self.read_bg_tile_data_byte(vram, cgb_bg_attrs, address)
        });
        BgOutputPixel::new(
            bg_tile_pixel_value_with_cgb_attrs(low, high, column, attributes),
            cgb_bg_attrs,
        )
    }

    /// What a cancelled window leaves behind in the pixel that goes out now.
    ///
    /// Only Mealybug `m3_lcdc_win_en_change_multiple_wx` shows it, on a background of one color, so this is the smallest rule that fits its CGB captures and not a measured mechanism.
    #[inline]
    pub(super) fn cancelled_window_pixel(
        &self,
        pixel: BgOutputPixel,
        vram: &VramBusView<'_>,
    ) -> BgOutputPixel {
        match self.runtime.bg_pipeline_state.cgb_cancelled_window {
            Some(cancelled) => self.pixel_after_cancelled_window(cancelled, pixel, vram),
            None => pixel,
        }
    }

    fn pixel_after_cancelled_window(
        &self,
        cancelled: CgbCancelledWindow,
        pixel: BgOutputPixel,
        vram: &VramBusView<'_>,
    ) -> BgOutputPixel {
        let column = self.runtime.bg_pipeline_state.current_transfer_x - cancelled.transfer_x;
        let color = if column >= BG_TILE_WIDTH {
            if !cancelled.reenabled_on_match() {
                return pixel;
            }
            // The late match loses a plane read of the next tile, as a `WX` rematch does.
            match cancelled.fetched_dots {
                1 => (pixel.color & 1) * 3,
                3 | 5 => (pixel.color >> 1) * 3,
                _ => return pixel,
            }
        } else if cancelled.fetched_dots == 0 {
            // The window start emptied the FIFO, which gives color `0` until the background tile in flight arrives.
            let tile_in_flight =
                u16::from(BG_TILE_WIDTH.saturating_sub(cancelled.queued_background_pixels))
                    < BG_SLICE_FETCH_DOTS;
            if !tile_in_flight || column >= cancelled.queued_background_pixels {
                return pixel;
            }
            0
        } else if cancelled.fetched_dots == BG_SLICE_FETCH_DOTS - 1 {
            return self.first_window_tile_pixel(column, vram);
        } else {
            return pixel;
        };
        BgOutputPixel::new(color, pixel.cgb_bg_attrs)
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
    ) {
        self.latch_window_wx0_match(transfer_dot);
        let decision = self.window_start_decision(transfer_dot);

        match decision {
            PpuMode3WindowStartDecision::NotReady => {}
            PpuMode3WindowStartDecision::ArmWx166NextLine => self.arm_window_for_next_line(),
            PpuMode3WindowStartDecision::Match => {
                self.runtime.bg_pipeline_state.pending_window_match = Some(WindowMatch {
                    window_enabled: self.window_comparator_enabled(),
                });
            }
        }
    }

    /// Whether the position reaches `wx` again while the window that started earlier on this line is on screen. That only happens after a `WX` write.
    fn active_window_matches_again(&self, wx: u8) -> bool {
        let state = &self.runtime.bg_pipeline_state;
        state.window_started_this_line
            && state.fetcher.source == PpuBgFetcherSource::Window
            && matches!(wx, 1..=166 if wx + 1 == state.current_transfer_x)
            && state.window_activation_transfer_x != Some(state.current_transfer_x)
    }

    /// Whether the CGB family loses a VRAM read of the active window that starts on the previous dot.
    pub(super) fn active_window_loses_vram_read(&self) -> bool {
        let wx = self.window_fetcher_wx();
        // While the first tile is fetched, the position already counts the pixel that waits for it.
        self.active_window_matches_again(wx)
            || self.window_activation_in_progress()
                && wx == self.runtime.bg_pipeline_state.current_transfer_x
                && wx != 0
    }

    /// A second match does not restart the window. If it falls between two window tiles, it only puts one color `0` pixel in front of the next one.
    pub(in crate::ppu) fn maybe_insert_window_rematch_pixel(
        &mut self,
        transfer_dot: Mode3TransferDot,
    ) {
        if transfer_dot.is_served()
            && self.active_window_matches_again(self.window_comparator_wx())
            && self.runtime.bg_pipeline_state.fifo.is_empty()
        {
            self.runtime.bg_pipeline_state.fifo.push_back(0);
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
        let scx_discard = self.window_scx_discard();
        self.start_window_fetcher_restart();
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
        let bg_resume_fetch_pixel = self.runtime.bg_pipeline_state.fetcher.next_fetch_pixel;
        if self.console_model.is_cgb_family() {
            let state = &mut self.runtime.bg_pipeline_state;
            state.cgb_window_activation_background = Some(CgbWindowActivationBackground {
                window_start_dot: self.line_dot,
                fetcher: state.fetcher,
                push: state.push,
                fill: state.fill,
                fifo: state.fifo.clone(),
                startup_fifo_placeholders: state.startup_fifo_placeholders,
            });
        }
        self.record_replaced_background_latches();
        self.runtime.bg_pipeline_state.cgb_cancelled_window = None;
        self.runtime.bg_pipeline_state.fifo.clear();
        self.runtime.bg_pipeline_state.startup_fifo_placeholders = 0;
        self.runtime.bg_pipeline_state.push.reset();
        self.runtime.bg_pipeline_state.fill.reset();
        self.runtime
            .bg_pipeline_state
            .fetcher
            .start_window(bg_resume_fetch_pixel);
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
        self.runtime.bg_pipeline_state.window_active_line_counter = window_line_counter;
        self.runtime.bg_pipeline_state.window_start_count_this_line = self
            .runtime
            .bg_pipeline_state
            .window_start_count_this_line
            .wrapping_add(1);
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
}
