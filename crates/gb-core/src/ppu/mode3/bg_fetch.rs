use super::*;

impl Ppu {
    pub(in crate::ppu) fn advance_bg_fetcher(&mut self, vram: &VramBusView<'_>) -> bool {
        self.prepare_bg_fetcher_dot(vram);
        let fetch_policy = self.mode3_bgwin_fetch_policy();

        if let Some(handed_off) = self.advance_bg_fetcher_special_stage() {
            return handed_off;
        }

        if self.consume_bg_fetcher_post_alignment_restart_delay_dot() {
            return false;
        }

        self.advance_bg_fetcher_automaton_step(fetch_policy, vram)
    }

    fn prepare_bg_fetcher_dot(&mut self, vram: &VramBusView<'_>) {
        self.maybe_apply_dmg_previsible_wx_retarget(vram);
        self.maybe_abort_window_fetcher_to_background(vram);
    }

    /// An object fetch can freeze a finished window tile in front of an empty FIFO. Hardware pushes it at once and moves on to the next tile index, so these dots count towards that read.
    pub(super) fn count_window_tile_waiting_dot(&mut self) {
        let state = &mut self.runtime.bg_pipeline_state;
        if state.fetcher.source == PpuBgFetcherSource::Window
            && state.fifo.is_empty()
            && (state.fetcher.stage, state.fetcher.stage_dot)
                == (PpuBgFetcherStage::TileDataHigh, 1)
        {
            state.fetcher.window_tile_waiting_dots += 1;
        }
    }

    fn advance_bg_fetcher_special_stage(&mut self) -> Option<bool> {
        match (
            self.runtime.bg_pipeline_state.fetcher.stage,
            self.runtime.bg_pipeline_state.fetcher.stage_dot,
        ) {
            (PpuBgFetcherStage::Idle, _) => {
                self.runtime.bg_pipeline_state.fetcher.start_background();
                Some(false)
            }
            (PpuBgFetcherStage::WindowActivating, _) => {
                self.runtime.bg_pipeline_state.fetcher.stage = PpuBgFetcherStage::TileIndex;
                self.runtime.bg_pipeline_state.fetcher.stage_dot = 0;
                self.runtime
                    .bg_pipeline_state
                    .fetcher
                    .tile_index_ready_line_dot = self.line_dot + 1;
                Some(false)
            }
            (PpuBgFetcherStage::Push, _) => Some(Self::bg_push_handed_off_to_object_fetch(
                self.advance_bg_push_stage(),
            )),
            _ => None,
        }
    }

    fn consume_bg_fetcher_post_alignment_restart_delay_dot(&mut self) -> bool {
        if self
            .runtime
            .bg_pipeline_state
            .fetcher
            .post_alignment_fetch_restart_delay_dots
            == 0
        {
            return false;
        }

        self.runtime
            .bg_pipeline_state
            .fetcher
            .post_alignment_fetch_restart_delay_dots -= 1;
        true
    }

    fn advance_bg_fetcher_automaton_step(
        &mut self,
        fetch_policy: PpuMode3BgWinFetchPolicy,
        vram: &VramBusView<'_>,
    ) -> bool {
        let fetcher = self.runtime.bg_pipeline_state.fetcher;

        match (fetcher.stage, fetcher.stage_dot) {
            (PpuBgFetcherStage::TileIndex, 0) => {
                self.advance_bg_fetcher_tile_index_dot0(fetcher, fetch_policy, vram);
                false
            }
            (PpuBgFetcherStage::TileIndex, 1) => {
                self.advance_bg_fetcher_tile_index_dot1(fetcher, fetch_policy, vram);
                false
            }
            (PpuBgFetcherStage::TileDataLow, 0) => {
                self.advance_bg_fetcher_tile_data_low_dot0(fetcher, vram);
                false
            }
            (PpuBgFetcherStage::TileDataLow, 1) => {
                self.advance_bg_fetcher_tile_data_low_dot1();
                false
            }
            (PpuBgFetcherStage::TileDataHigh, 0) => {
                self.advance_bg_fetcher_tile_data_high_dot0(fetcher, vram);
                false
            }
            (PpuBgFetcherStage::TileDataHigh, 1) => {
                self.advance_bg_fetcher_tile_data_high_dot1(fetcher)
            }
            (PpuBgFetcherStage::Idle, _)
            | (PpuBgFetcherStage::WindowActivating, _)
            | (PpuBgFetcherStage::Push, _) => unreachable!(
                "special BG fetcher stages are handled before the explicit dot-stage automaton"
            ),
            (_, other_dot) => unreachable!(
                "invalid BG fetcher stage_dot {other_dot} for non-push stage {:?}",
                fetcher.stage
            ),
        }
    }

    fn advance_bg_fetcher_tile_index_dot0(
        &mut self,
        fetcher: BgFetcherState,
        fetch_policy: PpuMode3BgWinFetchPolicy,
        vram: &VramBusView<'_>,
    ) {
        if fetcher.source == PpuBgFetcherSource::Background {
            self.runtime
                .bg_pipeline_state
                .fetcher
                .tile_index_ready_line_dot = self.line_dot;
            self.runtime.bg_pipeline_state.fetcher.cached_origin = self
                .runtime
                .bg_pipeline_state
                .peek_startup_background_fetch_origin();
        }

        if fetcher.first_window_tile_after_activation {
            self.record_first_window_slice_fetch_start(fetcher.fetch_x);
        }

        let tile_map_address =
            self.compute_fetch_tile_index_address(fetcher.source, fetcher.fetch_x);
        self.runtime.bg_pipeline_state.fetcher.tile_map_address = tile_map_address;
        if !fetch_policy.should_delay_background_tileindex_read(fetcher.source) {
            self.runtime.bg_pipeline_state.fetcher.tile_index =
                vram.read(tile_map_address as usize).unwrap_or(0);
            self.runtime.bg_pipeline_state.fetcher.cgb_bg_attrs =
                self.read_cgb_bg_tile_attributes(vram, tile_map_address);
        } else {
            self.runtime.bg_pipeline_state.fetcher.cgb_bg_attrs = None;
        }
        if fetcher.source == PpuBgFetcherSource::Window {
            self.runtime.bg_pipeline_state.fetcher.window_tilemap_x = self
                .runtime
                .bg_pipeline_state
                .fetcher
                .window_tilemap_x
                .wrapping_add(1);
        }
        if self
            .runtime
            .bg_pipeline_state
            .fetcher
            .rewind_bg_resume_after_first_tile_index_dot
        {
            self.runtime.bg_pipeline_state.fetcher.bg_resume_fetch_pixel = self
                .runtime
                .bg_pipeline_state
                .fetcher
                .bg_resume_fetch_pixel
                .wrapping_sub(BG_TILE_WIDTH as u16);
            self.runtime
                .bg_pipeline_state
                .fetcher
                .rewind_bg_resume_after_first_tile_index_dot = false;
        }
        self.runtime.bg_pipeline_state.fetcher.stage_dot = 1;
    }

    fn advance_bg_fetcher_tile_index_dot1(
        &mut self,
        fetcher: BgFetcherState,
        fetch_policy: PpuMode3BgWinFetchPolicy,
        vram: &VramBusView<'_>,
    ) {
        if fetch_policy.should_delay_background_tileindex_read(fetcher.source) {
            self.runtime.bg_pipeline_state.fetcher.tile_index = vram
                .read(self.runtime.bg_pipeline_state.fetcher.tile_map_address as usize)
                .unwrap_or(0);
            self.runtime.bg_pipeline_state.fetcher.cgb_bg_attrs = self.read_cgb_bg_tile_attributes(
                vram,
                self.runtime.bg_pipeline_state.fetcher.tile_map_address,
            );
        }
        self.runtime.bg_pipeline_state.fetcher.stage = PpuBgFetcherStage::TileDataLow;
        self.runtime.bg_pipeline_state.fetcher.stage_dot = 0;
    }

    fn advance_bg_fetcher_tile_data_low_dot0(
        &mut self,
        fetcher: BgFetcherState,
        vram: &VramBusView<'_>,
    ) {
        let tile_data_address = self.compute_fetch_tile_data_address_with_attributes(
            fetcher.source,
            fetcher.fetch_x,
            fetcher.tile_index,
            0,
            fetcher.cgb_bg_attrs,
        );
        self.runtime.bg_pipeline_state.fetcher.tile_data_address = tile_data_address;
        self.runtime.bg_pipeline_state.fetcher.tile_low_address = tile_data_address;
        let tile_data = self.read_bg_tile_data_byte(vram, fetcher.cgb_bg_attrs, tile_data_address);
        self.runtime.bg_pipeline_state.fetcher.tile_low = tile_data;
        self.runtime.bg_pipeline_state.fetcher.stage_dot = 1;
    }

    fn advance_bg_fetcher_tile_data_low_dot1(&mut self) {
        self.runtime.bg_pipeline_state.fetcher.stage = PpuBgFetcherStage::TileDataHigh;
        self.runtime.bg_pipeline_state.fetcher.stage_dot = 0;
    }

    fn advance_bg_fetcher_tile_data_high_dot0(
        &mut self,
        fetcher: BgFetcherState,
        vram: &VramBusView<'_>,
    ) {
        let tile_data_address = self.compute_fetch_tile_data_address_with_attributes(
            fetcher.source,
            fetcher.fetch_x,
            fetcher.tile_index,
            1,
            fetcher.cgb_bg_attrs,
        );
        self.runtime.bg_pipeline_state.fetcher.tile_data_address = tile_data_address;
        self.runtime.bg_pipeline_state.fetcher.tile_high_address = tile_data_address;
        let tile_data = self.read_bg_tile_data_byte(vram, fetcher.cgb_bg_attrs, tile_data_address);
        self.runtime.bg_pipeline_state.fetcher.tile_high = tile_data;
        self.runtime.bg_pipeline_state.fetcher.stage_dot = 1;
    }

    fn advance_bg_fetcher_tile_data_high_dot1(&mut self, fetcher: BgFetcherState) -> bool {
        if self
            .runtime
            .bg_pipeline_state
            .startup_alignment_seed_pending()
        {
            return self.queue_bg_startup_alignment_seed_from_fetcher();
        }

        self.queue_bg_push_from_fetcher(fetcher)
    }

    fn queue_bg_startup_alignment_seed_from_fetcher(&mut self) -> bool {
        let fetcher_state = self.runtime.bg_pipeline_state.fetcher;
        self.runtime
            .bg_pipeline_state
            .push
            .queue_startup_alignment_seed_from_fetcher(fetcher_state);
        self.runtime
            .bg_pipeline_state
            .fetcher
            .first_window_tile_after_activation = false;
        self.runtime.bg_pipeline_state.fetcher.stage = PpuBgFetcherStage::Push;
        self.runtime.bg_pipeline_state.fetcher.stage_dot = 0;
        Self::bg_push_handed_off_to_object_fetch(self.advance_bg_push_stage())
    }

    fn window_activation_waits_for_scx_discard(&self) -> bool {
        self.runtime.bg_pipeline_state.initial_scx_discard != 0
            && self.mode3_window_policy().activation_is_wx_zero()
    }

    fn queue_bg_push_from_fetcher(&mut self, fetcher: BgFetcherState) -> bool {
        let fetcher_state = self.runtime.bg_pipeline_state.fetcher;
        self.runtime
            .bg_pipeline_state
            .push
            .queue_from_fetcher(fetcher_state);
        if fetcher.source == PpuBgFetcherSource::Background {
            self.runtime
                .bg_pipeline_state
                .advance_startup_background_fetch_tile();
        }

        let mut advance_push_immediately = false;
        if self
            .runtime
            .bg_pipeline_state
            .take_startup_first_real_push_skip_entry_delay()
        {
            self.runtime.bg_pipeline_state.push.entry_delay_remaining = 0;
            advance_push_immediately = true;
        }
        if self
            .runtime
            .bg_pipeline_state
            .push
            .just_activated_window_tile
        {
            // The first window tile reaches the empty FIFO right after its fetch, so activating the window costs only the six fetch dots. `WX = 0` with a fine-scroll discard costs one more.
            self.runtime.bg_pipeline_state.push.entry_delay_remaining = 0;
            advance_push_immediately = !self.window_activation_waits_for_scx_discard();
        }
        self.runtime
            .bg_pipeline_state
            .fetcher
            .first_window_tile_after_activation = false;
        self.runtime.bg_pipeline_state.fetcher.stage = PpuBgFetcherStage::Push;
        self.runtime.bg_pipeline_state.fetcher.stage_dot = 0;
        if advance_push_immediately {
            return Self::bg_push_handed_off_to_object_fetch(self.advance_bg_push_stage());
        }

        false
    }

    fn bg_push_handed_off_to_object_fetch(result: BgPushDotResult) -> bool {
        matches!(
            result,
            BgPushDotResult::HandedOffToObjectFetch
                | BgPushDotResult::QueuedFillAndHandedOffToObjectFetch
        )
    }
}
