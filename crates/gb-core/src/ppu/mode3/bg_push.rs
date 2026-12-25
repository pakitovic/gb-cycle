use super::*;

impl Ppu {
    pub(in crate::ppu) fn advance_bg_push_stage(&mut self) -> BgPushDotResult {
        let ownership = self.current_bg_push_dot_ownership();
        self.execute_bg_push_dot_ownership(ownership)
    }

    pub(in crate::ppu) fn current_mode3_bg_pipeline_region(&self) -> PpuStepRegion {
        if self.runtime.bg_pipeline_state.fill.pending
            || self.runtime.bg_pipeline_state.push.pending
            || matches!(
                self.runtime.bg_pipeline_state.fetcher.stage,
                PpuBgFetcherStage::Push
            )
        {
            return PpuStepRegion::Mode3Push;
        }

        if matches!(
            self.runtime.bg_pipeline_state.fetcher.stage,
            PpuBgFetcherStage::WindowActivating
        ) || self.runtime.bg_pipeline_state.fetcher.source == PpuBgFetcherSource::Window
        {
            PpuStepRegion::Mode3WindowFetch
        } else {
            PpuStepRegion::Mode3BgFetch
        }
    }

    #[cfg(test)]
    pub(in crate::ppu) fn advance_bg_push(&mut self) -> BgPushDotResult {
        self.execute_bg_push_dot_ownership(self.current_bg_push_dot_ownership())
    }

    pub(in crate::ppu) fn current_bg_push_dot_ownership(&self) -> BgPushDotOwnership {
        let push = self.runtime.bg_pipeline_state.push;
        if !push.pending || push.disposition != BgPushDisposition::Ready {
            return BgPushDotOwnership::NotReady;
        }

        if push.entry_delay_remaining > 0 {
            return BgPushDotOwnership::EntryDelay;
        }

        let push_can_start_object_fetch = self.runtime.obj_pipeline_state.fetch.stage
            == PpuObjFetcherStage::Idle
            && !push.just_activated_window_tile
            && self.obj_enabled()
            && self.current_dot_has_pending_obj_hit();
        if !self.runtime.bg_pipeline_state.fifo.is_empty() {
            if push_can_start_object_fetch {
                BgPushDotOwnership::FifoBackedTransferObjectFetch
            } else {
                BgPushDotOwnership::WaitingForEmptyFifo
            }
        } else if push_can_start_object_fetch {
            BgPushDotOwnership::QueueFillThenObjectFetch
        } else {
            BgPushDotOwnership::QueueFill
        }
    }

    pub(in crate::ppu) fn execute_bg_push_dot_ownership(
        &mut self,
        ownership: BgPushDotOwnership,
    ) -> BgPushDotResult {
        match ownership {
            BgPushDotOwnership::NotReady => BgPushDotResult::NotReady,
            BgPushDotOwnership::EntryDelay => {
                debug_assert!(self.runtime.bg_pipeline_state.push.entry_delay_remaining > 0);
                self.runtime.bg_pipeline_state.push.entry_delay_remaining -= 1;
                BgPushDotResult::EntryDelay
            }
            BgPushDotOwnership::WaitingForEmptyFifo => BgPushDotResult::WaitingForEmptyFifo,
            BgPushDotOwnership::FifoBackedTransferObjectFetch => {
                let started = self.try_start_object_fetch_from_current_dot(
                    ObjFetchStartSource::PushCachedBgFetch,
                );
                debug_assert!(
                    started,
                    "fifo-backed push ownership must only be selected when OBJ fetch can start"
                );
                BgPushDotResult::HandedOffToObjectFetch
            }
            BgPushDotOwnership::QueueFill | BgPushDotOwnership::QueueFillThenObjectFetch => {
                if self.dmg_window_pixel_insertion_hits_current_push() {
                    self.runtime.bg_pipeline_state.fifo.push_back(0);
                    return BgPushDotResult::InsertedDisabledWindowPixel;
                }
                self.queue_bg_fill_from_push();
                if matches!(ownership, BgPushDotOwnership::QueueFillThenObjectFetch) {
                    let started = self
                        .try_start_object_fetch_from_current_dot(ObjFetchStartSource::QueuedBgFill);
                    debug_assert!(
                        started,
                        "queued-fill push ownership must only be selected when OBJ fetch can start"
                    );
                    BgPushDotResult::QueuedFillAndHandedOffToObjectFetch
                } else {
                    BgPushDotResult::QueuedFill
                }
            }
        }
    }

    pub(in crate::ppu) fn queue_bg_fill_from_push(&mut self) {
        let push = self.runtime.bg_pipeline_state.push;
        // With `SCX & 7 = 7` a `WX = 0` window loses only six columns, although the discard takes seven dots.
        let leading_blank_pixel =
            push.just_activated_window_tile && self.window_scx_discard_repeats_a_dot();
        let background_column_offset =
            self.background_column_offset(self.runtime.bg_pipeline_state.current_transfer_x);
        let line_dot = self.line_dot;
        let state = &mut self.runtime.bg_pipeline_state;
        state.fill.queue_from_push(push);
        state.fill.leading_blank_pixel = leading_blank_pixel;
        state.fetcher.background_column_offset = background_column_offset;
        state.fetcher.stage = PpuBgFetcherStage::TileIndex;
        state.fetcher.stage_dot = 0;
        state.fetcher.tile_index_ready_line_dot =
            line_dot + 1 - std::mem::take(&mut state.fetcher.window_tile_waiting_dots);
        state.push.reset();
    }

    /// Pushes the first tile as on the dot that emptied the FIFO. The fetcher has worked on the second tile for each dot whose pixel the first one skips.
    pub(in crate::ppu) fn push_first_tile_after_realignment(&mut self) {
        let skipped_pixels = self.runtime.bg_pipeline_state.push.leading_pixel_skip;
        let background_column_offset = self.background_column_offset(
            self.runtime.bg_pipeline_state.current_transfer_x - skipped_pixels,
        );
        self.queue_bg_fill_from_push();
        let fetcher = &mut self.runtime.bg_pipeline_state.fetcher;
        fetcher.background_column_offset = background_column_offset;
        fetcher.stage_dot = skipped_pixels;
    }

    pub(in crate::ppu) fn flush_pending_bg_fifo_fill(&mut self) {
        if !self.runtime.bg_pipeline_state.fill.pending {
            return;
        }
        let fill = self.runtime.bg_pipeline_state.fill;
        if fill.leading_blank_pixel {
            self.runtime.bg_pipeline_state.fifo.push_back(0);
        }
        if fill.includes_real_tile_pixels {
            self.runtime
                .bg_pipeline_state
                .push_cached_slice_fifo_pixels_with_skip(fill.cached, fill.leading_pixel_skip);
        }
        self.runtime.bg_pipeline_state.fill.reset();
    }
}

impl Ppu {
    /// Clearing `LCDC.5` while the window is still being fetched (activated, but no pixel served
    /// since) suppresses the disabled-window pixel insertion glitch for the rest of the line on
    /// DMG-family hardware. Called when the fetcher aborts the window because `LCDC.5` is clear.
    pub(in crate::ppu) fn maybe_disable_dmg_window_pixel_insertion_for_line(&mut self) {
        let state = &mut self.runtime.bg_pipeline_state;
        if self.console_model.is_dmg_family()
            && state.window_activation_transfer_x == Some(state.current_transfer_x)
        {
            state.window_pixel_insertion_disabled_this_line = true;
        }
    }

    /// DMG-family disabled-window pixel insertion glitch (SameBoy issue #278, nitro2k01
    /// `windesync-validate`): once the window has been triggered by WY this frame and `LCDC.5`
    /// is clear, a background push into an empty FIFO whose logical PPU X matches WX inserts a
    /// single BG color 0 pixel instead of the fetched row. The row stays pending and is pushed on
    /// the next dot, so the rest of the BG layer shifts one pixel right and mode 3 lasts one dot
    /// longer. CGB hardware does not have this glitch.
    pub(in crate::ppu) fn dmg_window_pixel_insertion_hits_current_push(&self) -> bool {
        if !self.console_model.is_dmg_family()
            || !self.runtime.window_state.wy_triggered
            || self
                .runtime
                .bg_pipeline_state
                .window_pixel_insertion_disabled_this_line
            || self.window_comparator_enabled()
            || self.runtime.bg_pipeline_state.fetcher.source == PpuBgFetcherSource::Window
            || !self.runtime.bg_pipeline_state.fifo.is_empty()
        {
            return false;
        }
        self.dmg_window_pixel_insertion_logical_wx()
            .is_some_and(|logical_wx| self.window_comparator_wx() == logical_wx)
    }

    /// The `WX` value whose comparator matches the current push, if any. The pixel at position `x` of the pipeline matches `WX = x - 1`, so visible pixel `x` matches `WX = x + 7`, and the first tile of the line, `SCX & 7` positions to the left, `WX = 7 - (SCX & 7)`.
    fn dmg_window_pixel_insertion_logical_wx(&self) -> Option<u8> {
        self.runtime
            .bg_pipeline_state
            .current_transfer_x
            .checked_sub(1)
    }
}
