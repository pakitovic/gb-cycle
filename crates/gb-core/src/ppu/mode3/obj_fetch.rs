use super::*;

/// Keeps window tiles apart from background tiles when an object checks whether its tile already paid the alignment stall.
const WINDOW_TILE_GRID_BASE: u16 = 0x100;

impl Ppu {
    pub(in crate::ppu) fn latch_object_fetch_hits(&mut self) {
        if !self.obj_enabled() {
            return;
        }

        let current_owner = self.current_obj_hit_ownership();
        for sprite_slot in 0..self.runtime.mode2_scan_state.selected_sprite_count() {
            if self.runtime.obj_pipeline_state.has_fetched(sprite_slot) {
                continue;
            }

            let Some(sprite) = self.runtime.mode2_scan_state.selected_sprite(sprite_slot) else {
                continue;
            };
            let Some(trigger_x) = sprite_trigger_x(sprite) else {
                continue;
            };

            if trigger_x == current_owner.match_x {
                self.runtime
                    .obj_pipeline_state
                    .queue_fetch_hit(sprite_slot, current_owner);
            }
        }
    }

    pub(in crate::ppu) fn sync_pending_obj_hit_ownership(&mut self) {
        if !self.obj_enabled() {
            self.runtime.obj_pipeline_state.clear_pending_fetch_hits();
            return;
        }

        let current_owner = self.current_obj_hit_ownership();
        self.runtime
            .obj_pipeline_state
            .clear_pending_fetch_hits_if_stale(current_owner);
    }

    pub(in crate::ppu) fn try_start_object_fetch_from_current_dot(
        &mut self,
        start_source: ObjFetchStartSource,
    ) -> bool {
        if !self
            .current_dot_arbitration()
            .can_start_obj_fetch(start_source)
            || self.window_activation_in_progress()
        {
            return false;
        }

        let Some(sprite_slot) = self.runtime.obj_pipeline_state.pop_pending_fetch_hit() else {
            return false;
        };
        let Some(sprite) = self.runtime.mode2_scan_state.selected_sprite(sprite_slot) else {
            return false;
        };

        self.runtime
            .obj_pipeline_state
            .start_fetch(sprite_slot, sprite);
        let match_transfer_x = self.runtime.bg_pipeline_state.current_transfer_x;
        let match_layer_x = self.obj_match_layer_x(match_transfer_x);
        let match_tile = match_layer_x / 8;
        let match_phase = (match_layer_x % 8) as u8;
        if self.runtime.bg_pipeline_state.obj_alignment_paid_tile != Some(match_tile) {
            self.runtime.bg_pipeline_state.obj_alignment_paid_tile = Some(match_tile);
            self.runtime
                .obj_pipeline_state
                .fetch
                .alignment_stall_remaining = if sprite.x == 0 {
                OBJ_FETCH_MAX_ALIGNMENT_STALL_DOTS
            } else {
                OBJ_FETCH_MAX_ALIGNMENT_STALL_DOTS.saturating_sub(match_phase)
            };
        }
        if matches!(
            start_source,
            ObjFetchStartSource::FifoBackedTransfer | ObjFetchStartSource::PushCachedBgFetch
        ) {
            self.runtime
                .bg_pipeline_state
                .push
                .interrupt_for_object_fetch();
        }
        true
    }

    /// Position of an object match on the tile grid of the layer being fetched, which sets how long the object waits for the background fetcher. A window started on this line brings its own grid.
    fn obj_match_layer_x(&self, match_transfer_x: u8) -> u16 {
        let state = &self.runtime.bg_pipeline_state;
        match state.window_activation_transfer_x {
            Some(start_x) if start_x != 0 && state.fetcher.source == PpuBgFetcherSource::Window => {
                WINDOW_TILE_GRID_BASE + u16::from(match_transfer_x.saturating_sub(start_x))
            }
            _ => u16::from(match_transfer_x) + u16::from(state.initial_scx_discard),
        }
    }

    pub(in crate::ppu) fn current_obj_hit_ownership(&self) -> ObjHitOwnership {
        let phase = self
            .current_transfer()
            .map_or(ObjHitPhase::PreVisible, |transfer| {
                match transfer.context.lane {
                    Mode3TransferLane::PreVisible => ObjHitPhase::PreVisible,
                    Mode3TransferLane::Hidden => ObjHitPhase::Hidden,
                    Mode3TransferLane::Visible => ObjHitPhase::Visible,
                }
            });

        ObjHitOwnership {
            match_x: self.runtime.bg_pipeline_state.current_transfer_x,
            phase,
        }
    }

    pub(in crate::ppu) fn advance_object_fetch(
        &mut self,
        oam: &OamBusView<'_>,
        vram: &VramBusView<'_>,
        dma_oam_conflict: Option<PpuDmaOamConflict>,
    ) -> bool {
        if self.runtime.obj_pipeline_state.fetch.stage == PpuObjFetcherStage::Idle {
            return false;
        }

        if !self.obj_enabled() {
            self.runtime.obj_pipeline_state.fetch = ObjFetchState::default();
            self.runtime
                .bg_pipeline_state
                .push
                .resume_after_object_fetch();
            return false;
        }

        self.runtime.bg_pipeline_state.extend_mode3_by_one_dot();
        if self
            .runtime
            .obj_pipeline_state
            .fetch
            .alignment_stall_remaining
            > 0
        {
            self.runtime
                .obj_pipeline_state
                .fetch
                .alignment_stall_remaining -= 1;
            return true;
        }

        let fetch = self.runtime.obj_pipeline_state.fetch;
        self.advance_object_fetch_stage(fetch, oam, vram, dma_oam_conflict);
        true
    }

    pub(in crate::ppu) fn object_fetch_in_alignment_stall(&self) -> bool {
        self.runtime.obj_pipeline_state.fetch.stage != PpuObjFetcherStage::Idle
            && self
                .runtime
                .obj_pipeline_state
                .fetch
                .alignment_stall_remaining
                > 0
    }

    fn advance_object_fetch_stage(
        &mut self,
        fetch: ObjFetchState,
        oam: &OamBusView<'_>,
        vram: &VramBusView<'_>,
        dma_oam_conflict: Option<PpuDmaOamConflict>,
    ) {
        match (fetch.stage, fetch.stage_dot) {
            (PpuObjFetcherStage::Startup, 0) => self.advance_object_fetch_startup_dot0(),
            (PpuObjFetcherStage::Startup, 1) => {
                self.advance_object_fetch_startup_dot1(fetch, oam, dma_oam_conflict)
            }
            (PpuObjFetcherStage::TileDataLow, 0) => self.advance_object_fetch_tile_data_low_dot0(),
            (PpuObjFetcherStage::TileDataLow, 1) => {
                self.advance_object_fetch_tile_data_low_dot1(fetch, vram)
            }
            (PpuObjFetcherStage::TileDataHigh, 0) => {
                self.advance_object_fetch_tile_data_high_dot0()
            }
            (PpuObjFetcherStage::TileDataHigh, 1) => {
                self.advance_object_fetch_tile_data_high_dot1(fetch, vram)
            }
            (PpuObjFetcherStage::Idle | PpuObjFetcherStage::Push, _) => unreachable!(
                "idle OBJ fetch must have returned before entering the explicit dot automaton"
            ),
            (_, other_dot) => unreachable!(
                "invalid OBJ fetcher stage_dot {other_dot} for stage {:?}",
                fetch.stage
            ),
        }
    }

    fn advance_object_fetch_startup_dot0(&mut self) {
        self.runtime.obj_pipeline_state.fetch.stage_dot = 1;
    }

    fn advance_object_fetch_startup_dot1(
        &mut self,
        fetch: ObjFetchState,
        oam: &OamBusView<'_>,
        dma_oam_conflict: Option<PpuDmaOamConflict>,
    ) {
        let resolved_sprite = fetch
            .sprite
            .map(|sprite| self.resolve_obj_fetch_sprite(oam, sprite, dma_oam_conflict));
        self.runtime.obj_pipeline_state.fetch.resolved_sprite = resolved_sprite;
        self.runtime.obj_pipeline_state.fetch.stage = PpuObjFetcherStage::TileDataLow;
        self.runtime.obj_pipeline_state.fetch.stage_dot = 0;
    }

    fn advance_object_fetch_tile_data_low_dot0(&mut self) {
        self.runtime.obj_pipeline_state.fetch.stage_dot = 1;
    }

    fn advance_object_fetch_tile_data_low_dot1(
        &mut self,
        fetch: ObjFetchState,
        vram: &VramBusView<'_>,
    ) {
        self.runtime.obj_pipeline_state.fetch.tile_low = fetch
            .resolved_sprite
            .map_or(0, |sprite| self.read_obj_fetch_plane(vram, sprite, 0));
        self.runtime.obj_pipeline_state.fetch.stage = PpuObjFetcherStage::TileDataHigh;
        self.runtime.obj_pipeline_state.fetch.stage_dot = 0;
    }

    fn advance_object_fetch_tile_data_high_dot0(&mut self) {
        self.runtime.obj_pipeline_state.fetch.stage_dot = 1;
    }

    fn advance_object_fetch_tile_data_high_dot1(
        &mut self,
        fetch: ObjFetchState,
        vram: &VramBusView<'_>,
    ) {
        let resolved_sprite = fetch
            .resolved_sprite
            .expect("active OBJ fetch must keep resolved metadata until FIFO push");
        let tile_high = self.read_obj_fetch_plane(vram, resolved_sprite, 1);
        self.runtime.obj_pipeline_state.fetch.tile_high = tile_high;
        self.runtime
            .bg_pipeline_state
            .tile_data_latches
            .unsigned_area = tile_high;
        if self.obj_enabled() {
            self.push_obj_pixels(
                resolved_sprite,
                fetch.tile_low,
                tile_high,
                self.runtime.bg_pipeline_state.visible_pixels_output,
            );
        }
        self.runtime
            .obj_pipeline_state
            .mark_fetched(fetch.sprite_slot);
        self.runtime.obj_pipeline_state.fetch = ObjFetchState::default();
        self.runtime
            .bg_pipeline_state
            .push
            .resume_after_object_fetch();
    }

    pub(in crate::ppu) fn resolve_obj_fetch_sprite(
        &mut self,
        oam: &OamBusView<'_>,
        sprite: PpuSelectedSprite,
        dma_oam_conflict: Option<PpuDmaOamConflict>,
    ) -> PpuSelectedSprite {
        let (tile_index, attributes) =
            read_obj_fetch_sprite_metadata(oam, sprite, dma_oam_conflict);
        self.runtime.obj_pipeline_state.late_metadata_word = Some((tile_index, attributes));
        self.runtime
            .mode2_scan_state
            .latch_mode2_yx_word(tile_index, attributes);

        PpuSelectedSprite {
            tile_index,
            attributes,
            ..sprite
        }
    }

    /// Reads one plane of the object tile. Each read builds its address from the `LCDC.2` of its own dot, so a size change between them mixes planes of two tiles.
    fn read_obj_fetch_plane(
        &mut self,
        vram: &VramBusView<'_>,
        sprite: PpuSelectedSprite,
        plane: u16,
    ) -> u8 {
        let (tile_index, tile_row) =
            self.obj_fetch_tile_index_and_row(sprite, self.obj_fetch_height());
        self.runtime.obj_pipeline_state.fetch.resolved_tile_index = Some(tile_index);
        self.runtime.obj_pipeline_state.fetch.resolved_tile_row = Some(tile_row);
        self.read_obj_tile_data_byte_for_resolved_tile(vram, sprite, tile_index, tile_row, plane)
    }

    pub(in crate::ppu) fn fetched_same_x_obj_sprite_count_for_active_fetch(&self) -> usize {
        let Some(sprite) = self.runtime.obj_pipeline_state.fetch.sprite else {
            return 0;
        };
        let Some(trigger_x) = sprite_trigger_x(sprite) else {
            return 0;
        };

        self.fetched_same_x_obj_sprite_count_for_trigger_x(trigger_x)
    }

    pub(in crate::ppu) fn fetched_same_x_obj_sprite_count_for_pending_match_x(&self) -> usize {
        let Some(trigger_x) = self.runtime.obj_pipeline_state.pending_match_x else {
            return 0;
        };

        self.fetched_same_x_obj_sprite_count_for_trigger_x(trigger_x)
    }

    pub(in crate::ppu) fn fetched_same_x_obj_sprite_count_for_trigger_x(
        &self,
        trigger_x: u8,
    ) -> usize {
        let mut fetched_same_x_count = 0_usize;
        for sprite_slot in 0..self.runtime.mode2_scan_state.selected_sprite_count() {
            if !self.runtime.obj_pipeline_state.has_fetched(sprite_slot) {
                continue;
            }
            let Some(selected_sprite) = self.runtime.mode2_scan_state.selected_sprite(sprite_slot)
            else {
                continue;
            };
            if sprite_trigger_x(selected_sprite) == Some(trigger_x) {
                fetched_same_x_count += 1;
            }
        }
        fetched_same_x_count
    }
}
