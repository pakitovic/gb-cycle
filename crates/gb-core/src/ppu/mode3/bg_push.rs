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
            && self.current_dot_has_pending_obj_hit()
            && (!push.cached.is_startup_alignment_seed()
                || self.runtime.bg_pipeline_state.current_transfer_x < 8);
        if self.runtime.bg_pipeline_state.fifo_contains_real_pixels() {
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
                self.runtime
                    .bg_pipeline_state
                    .push
                    .cached
                    .same_cycle_live_tilemap_refetch_window_open = true;
                BgPushDotResult::EntryDelay
            }
            BgPushDotOwnership::WaitingForEmptyFifo => {
                if self
                    .runtime
                    .bg_pipeline_state
                    .push
                    .terminal_placeholder_tail_extra_hold_remaining
                    > 0
                {
                    self.runtime
                        .bg_pipeline_state
                        .push
                        .terminal_placeholder_tail_extra_hold_remaining -= 1;
                }
                self.runtime
                    .bg_pipeline_state
                    .push
                    .cached
                    .same_cycle_live_tilemap_refetch_window_open =
                    self.runtime.bg_pipeline_state.push.cached.source
                        == PpuBgFetcherSource::Background
                        && self.runtime.bg_pipeline_state.push.cached.fetch_x
                            == BG_TILE_WIDTH as u16
                        && self.runtime.bg_pipeline_state.fifo.len()
                            == self.runtime.bg_pipeline_state.startup_fifo_placeholders as usize
                                + 2;
                BgPushDotResult::WaitingForEmptyFifo
            }
            BgPushDotOwnership::FifoBackedTransferObjectFetch => {
                self.runtime
                    .bg_pipeline_state
                    .push
                    .cached
                    .same_cycle_live_tilemap_refetch_window_open = false;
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
                    if self
                        .runtime
                        .bg_pipeline_state
                        .push
                        .cached
                        .is_startup_alignment_seed()
                    {
                        // The first real tile row is pushed while the startup FIFO is still
                        // being drained: the blank pixel lands in front of it, so one fewer
                        // real pixel is lost to the SCX fine discard.
                        self.queue_bg_fill_from_push();
                        self.runtime.bg_pipeline_state.fill.leading_blank_pixel = true;
                    } else {
                        self.runtime.bg_pipeline_state.fifo.push_back(0);
                    }
                    self.runtime.bg_pipeline_state.extend_mode3_by_one_dot();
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
        if push.cached.is_startup_alignment_seed() {
            let startup_fifo_placeholders =
                self.runtime.bg_pipeline_state.startup_fifo_placeholders;
            self.runtime
                .bg_pipeline_state
                .begin_post_alignment_followup();
            self.runtime
                .bg_pipeline_state
                .fill
                .queue_startup_alignment_from_push(push, startup_fifo_placeholders);
        } else {
            self.runtime.bg_pipeline_state.fill.queue_from_push(push);
        }
        self.runtime
            .bg_pipeline_state
            .maybe_apply_dmg_lcdc3_startup_continuation_tilemap_select_override_to_fill();
        self.runtime
            .bg_pipeline_state
            .maybe_apply_latched_dmg_lcdc4_startup_tiledata_select_override_to_fill();
        self.runtime
            .bg_pipeline_state
            .apply_startup_scy_tiledata_latch_to_fill();
        self.runtime.bg_pipeline_state.fetcher.fetch_x = push.next_fetch_pixel;
        self.runtime.bg_pipeline_state.fetcher.next_fetch_pixel = push.next_fetch_pixel;
        self.runtime
            .bg_pipeline_state
            .fetcher
            .post_alignment_fetch_restart_delay_dots = if push.cached.is_startup_alignment_seed() {
            1
        } else {
            0
        };
        self.runtime.bg_pipeline_state.fetcher.stage = PpuBgFetcherStage::TileIndex;
        self.runtime
            .bg_pipeline_state
            .fetcher
            .tile_index_ready_line_dot = self.line_dot + 1
            - std::mem::take(
                &mut self
                    .runtime
                    .bg_pipeline_state
                    .fetcher
                    .window_tile_waiting_dots,
            );
        self.runtime.bg_pipeline_state.push.reset();
    }

    pub(in crate::ppu) fn flush_pending_bg_fifo_fill(&mut self) {
        if !self.runtime.bg_pipeline_state.fill.pending {
            return;
        }

        self.runtime
            .bg_pipeline_state
            .maybe_apply_dmg_lcdc3_startup_continuation_tilemap_select_override_to_fill();
        self.runtime
            .bg_pipeline_state
            .maybe_apply_latched_dmg_lcdc4_startup_tiledata_select_override_to_fill();
        let fill = self.runtime.bg_pipeline_state.fill;
        if fill.startup_dummy_pixels > 0 {
            self.runtime
                .bg_pipeline_state
                .push_dummy_fifo_pixels(fill.startup_dummy_pixels);
        }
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

    pub(in crate::ppu) fn maybe_recompute_pending_background_fill(
        &mut self,
        vram: &VramBusView<'_>,
    ) {
        if !self.runtime.bg_pipeline_state.fill.pending
            || !self
                .runtime
                .bg_pipeline_state
                .fill
                .includes_real_tile_pixels
        {
            return;
        }

        let Some(recomputed) = recompute_live_background_cached_slice(
            self.runtime.bg_pipeline_state.fill.cached,
            vram,
            self.current_mode3_live_background_refetch_context(),
        ) else {
            return;
        };

        self.runtime.bg_pipeline_state.fill.cached = recomputed;
    }

    pub(in crate::ppu) fn maybe_recompute_pending_background_push(
        &mut self,
        vram: &VramBusView<'_>,
    ) {
        if !self.runtime.bg_pipeline_state.push.pending {
            return;
        }

        let Some(recomputed) = recompute_live_background_cached_slice(
            self.runtime.bg_pipeline_state.push.cached,
            vram,
            self.current_mode3_live_background_refetch_context(),
        ) else {
            return;
        };

        self.runtime.bg_pipeline_state.push.cached = recomputed;
        self.runtime.bg_pipeline_state.fetcher.tile_map_address = recomputed.tile_map_address;
        self.runtime.bg_pipeline_state.fetcher.tile_index = recomputed.tile_index;
        self.runtime.bg_pipeline_state.fetcher.tile_data_address = recomputed.tile_data_address;
        self.runtime.bg_pipeline_state.fetcher.tile_low_address = recomputed.tile_low_address;
        self.runtime.bg_pipeline_state.fetcher.tile_high_address = recomputed.tile_high_address;
        self.runtime.bg_pipeline_state.fetcher.tile_low = recomputed.tile_low;
        self.runtime.bg_pipeline_state.fetcher.tile_high = recomputed.tile_high;
        self.runtime.bg_pipeline_state.fetcher.cgb_bg_attrs = recomputed.cgb_bg_attrs;
    }
}

/// Last WX value whose comparator can still match during mode 3; logical positions past it
/// alias to WX=0, as on hardware where the PPU X counter wraps before the visible area.
const DMG_WINDOW_PIXEL_INSERTION_MAX_WX: u8 = 167;

impl Ppu {
    /// Arms the DMG-family disabled-window pixel insertion glitch for the rest of the frame once
    /// the WY comparison matches while `LCDC.5` is enabled.
    pub(in crate::ppu) fn maybe_arm_dmg_window_pixel_insertion(
        &mut self,
        window_lcdc5_latch: bool,
    ) {
        if !self.console_model.is_dmg_family() || !window_lcdc5_latch {
            return;
        }
        let wy = self.window_activation_registers().wy;
        if wy < VISIBLE_SCANLINES && self.ly == wy {
            self.runtime.window_state.dmg_window_pixel_insertion_armed = true;
        }
    }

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
            || !self.runtime.window_state.dmg_window_pixel_insertion_armed
            || self
                .runtime
                .bg_pipeline_state
                .window_pixel_insertion_disabled_this_line
            || self.lcdc & LCDC_WINDOW_ENABLE_BIT != 0
            || !self.runtime.bg_pipeline_state.fifo.is_empty()
        {
            return false;
        }
        self.dmg_window_pixel_insertion_logical_wx()
            .is_some_and(|logical_wx| self.window_activation_registers().wx == logical_wx)
    }

    /// The WX value whose comparator matches the current push, if any. Visible pixel `x`
    /// matches `WX = x + 7`. The first real tile row (the startup alignment seed) is pushed while
    /// the SCX fine discard drains the startup FIFO, at position `-(SCX & 7)`, so it matches
    /// `WX = 7 - (SCX & 7)`; with `SCX & 7 == 0` that is visible x 0. Positions left of the screen
    /// past `WX = 0` alias to `WX = 0`.
    fn dmg_window_pixel_insertion_logical_wx(&self) -> Option<u8> {
        let state = &self.runtime.bg_pipeline_state;
        if state.push.cached.is_startup_alignment_seed() {
            return Some(7 - (state.initial_scx_discard & 7));
        }
        if state.startup_fifo_placeholders != 0 || state.scx_discard_remaining != 0 {
            return None;
        }
        let logical = state.visible_pixels_output.wrapping_add(7);
        Some(if logical > DMG_WINDOW_PIXEL_INSERTION_MAX_WX {
            0
        } else {
            logical
        })
    }
}
