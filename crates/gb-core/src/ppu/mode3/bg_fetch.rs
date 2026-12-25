use super::*;

impl Ppu {
    /// Runs one dot of the BG/window fetcher. A tile takes six dots, and each of its three VRAM reads ends on the second dot of its stage. Returns whether the dot went to an object fetch.
    pub(in crate::ppu) fn advance_bg_fetcher(&mut self, vram: &VramBusView<'_>) -> bool {
        self.maybe_abort_window_fetcher_to_background(vram);

        let line_dot = self.line_dot;
        let fetcher = &mut self.runtime.bg_pipeline_state.fetcher;
        match (fetcher.stage, fetcher.stage_dot) {
            (PpuBgFetcherStage::Idle, _) => fetcher.start_background(),
            (PpuBgFetcherStage::WindowActivating, _) => {
                fetcher.stage = PpuBgFetcherStage::TileIndex;
                fetcher.stage_dot = 0;
                fetcher.tile_index_ready_line_dot = line_dot + 1;
            }
            (PpuBgFetcherStage::TileIndex, 0) => {
                if fetcher.source == PpuBgFetcherSource::Background {
                    fetcher.tile_index_ready_line_dot = line_dot;
                }
                fetcher.stage_dot = 1;
            }
            (PpuBgFetcherStage::TileIndex, 1) => {
                self.read_bg_tile_index(vram);
                self.enter_bg_fetcher_stage(PpuBgFetcherStage::TileDataLow);
            }
            (PpuBgFetcherStage::TileDataLow | PpuBgFetcherStage::TileDataHigh, 0) => {
                fetcher.stage_dot = 1;
            }
            (PpuBgFetcherStage::TileDataLow, 1) => {
                self.read_bg_tile_plane(0, vram);
                self.enter_bg_fetcher_stage(PpuBgFetcherStage::TileDataHigh);
            }
            (PpuBgFetcherStage::TileDataHigh, 1) => {
                self.finish_tile_data_high_read(vram);
                return self.queue_bg_push_from_fetcher();
            }
            (PpuBgFetcherStage::Push, _) => {
                return Self::bg_push_handed_off_to_object_fetch(self.advance_bg_push_stage());
            }
            (stage, other_dot) => {
                unreachable!("invalid BG fetcher stage_dot {other_dot} for stage {stage:?}")
            }
        }
        false
    }

    fn enter_bg_fetcher_stage(&mut self, stage: PpuBgFetcherStage) {
        let fetcher = &mut self.runtime.bg_pipeline_state.fetcher;
        fetcher.stage = stage;
        fetcher.stage_dot = 0;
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

    /// What the tile-map column of a background tile adds to `SCX` when its fetch starts with the pipeline at `position`. The first tile of a line uses `SCX` alone.
    pub(in crate::ppu) fn background_column_offset(&self, position: u8) -> u8 {
        position + u8::from(self.console_model.is_dmg_family())
    }

    pub(super) fn read_bg_tile_index(&mut self, vram: &VramBusView<'_>) {
        let lcdc = self.bg_fetch_register(PpuRegister::Lcdc, self.lcdc);
        let row = self.bg_fetch_row(lcdc);
        let fetcher = self.runtime.bg_pipeline_state.fetcher;
        let (map_select_bit, column) = match fetcher.source {
            PpuBgFetcherSource::Background => {
                let scx = self.bg_fetch_register(PpuRegister::Scx, self.scx);
                let position = u16::from(scx) + u16::from(fetcher.background_column_offset);
                (LCDC_BG_TILE_MAP_BIT, position / u16::from(BG_TILE_WIDTH))
            }
            PpuBgFetcherSource::Window => (
                LCDC_WINDOW_TILE_MAP_BIT,
                u16::from(fetcher.window_tilemap_x),
            ),
        };
        let tile_map_address = bg_tile_map_address(lcdc, map_select_bit, row, column);
        let read_lost = self.runtime.bg_pipeline_state.window_read_lost;
        self.vram_bus_use.on_this_dot |= !read_lost;
        let read = (!read_lost).then(|| {
            (
                vram.read(usize::from(tile_map_address)).unwrap_or(0),
                self.read_cgb_bg_tile_attributes(vram, tile_map_address),
            )
        });

        let fetcher = &mut self.runtime.bg_pipeline_state.fetcher;
        fetcher.row = row;
        fetcher.tile_map_address = tile_map_address;
        if fetcher.source == PpuBgFetcherSource::Window {
            fetcher.window_tilemap_x = fetcher.window_tilemap_x.wrapping_add(1);
        }
        if let Some((tile_index, attributes)) = read {
            fetcher.tile_index = tile_index;
            fetcher.cgb_bg_attrs = attributes;
        }
    }

    pub(super) fn read_bg_tile_plane(&mut self, plane: u16, vram: &VramBusView<'_>) {
        let lcdc = self.bg_fetch_register(PpuRegister::Lcdc, self.lcdc);
        let fetcher = self.runtime.bg_pipeline_state.fetcher;
        // CGB-D and later keep the row from the tile-index read, so a `SCY` write cannot mix rows within a tile.
        let row =
            if self.console_model.is_dmg_family() || self.hardware_revision.is_cgb_c_or_older() {
                self.bg_fetch_row(lcdc)
            } else {
                fetcher.row
            };
        let attributes = fetcher.cgb_bg_attrs.unwrap_or_default();
        let address_with =
            |lcdc| bg_tile_plane_address(lcdc, fetcher.tile_index, attributes, row, plane);
        let read_with = |lcdc| {
            vram.read_bank(attributes.tile_vram_bank(), usize::from(address_with(lcdc)))
                .unwrap_or(0)
        };

        let value = read_with(lcdc);
        let unsigned = lcdc & LCDC_BG_WINDOW_TILE_DATA_BIT != 0;
        let latches = self.runtime.bg_pipeline_state.tile_data_latches;
        let read_lost = self.runtime.bg_pipeline_state.window_read_lost;
        self.vram_bus_use.on_this_dot |= !read_lost;
        let byte = if read_lost {
            latches.plane
        } else if self.console_model.is_dmg_family() {
            value
        } else {
            let next_lcdc = self.cgb_bg_fetch_lcdc_on_next_dot();
            match (unsigned, next_lcdc & LCDC_BG_WINDOW_TILE_DATA_BIT != 0) {
                // Setting `LCDC.4` on the read's second dot leaves the last byte fetched from the unsigned area on the bus.
                (false, true) => latches.unsigned_area,
                (true, false) if self.hardware_revision == HardwareRevision::CpuCgbD => {
                    read_with(next_lcdc)
                }
                // Clearing it exposes the tile index instead, except for tiles both addressing modes share.
                (true, false) if fetcher.tile_index < 0x80 => fetcher.tile_index,
                _ => value,
            }
        };

        let tile_data_address = address_with(lcdc);
        let state = &mut self.runtime.bg_pipeline_state;
        state.tile_data_latches.plane = byte;
        if unsigned {
            state.tile_data_latches.unsigned_area = value;
        }
        state.fetcher.tile_data_address = tile_data_address;
        if plane == 0 {
            state.fetcher.tile_low = byte;
        } else {
            state.fetcher.tile_high = byte;
        }
    }

    /// Reads the high plane unless it is already there. The fetcher keeps its six dots even if an object fetch starts on the last one, which only holds the push back.
    pub(in crate::ppu) fn finish_tile_data_high_read(&mut self, vram: &VramBusView<'_>) {
        let fetcher = self.runtime.bg_pipeline_state.fetcher;
        if (fetcher.stage, fetcher.stage_dot) == (PpuBgFetcherStage::TileDataHigh, 1)
            && !fetcher.tile_high_read
        {
            self.read_bg_tile_plane(1, vram);
            self.runtime.bg_pipeline_state.fetcher.tile_high_read = true;
        }
    }

    /// Row of the layer that the current read fetches.
    fn bg_fetch_row(&self, lcdc: u8) -> u8 {
        // The DMG fetcher checks `LCDC.5` on every read. A clear bit makes it read a background row, even for a tile index that came from the window map.
        let reads_window_row = self.runtime.bg_pipeline_state.fetcher.source
            == PpuBgFetcherSource::Window
            && (self.console_model.is_cgb_family() || lcdc & LCDC_WINDOW_ENABLE_BIT != 0);
        if reads_window_row {
            self.current_window_line_counter()
        } else {
            self.ly
                .wrapping_add(self.bg_fetch_register(PpuRegister::Scy, self.scy))
        }
    }

    fn queue_bg_push_from_fetcher(&mut self) -> bool {
        let state = &mut self.runtime.bg_pipeline_state;
        state.push.queue_from_fetcher(state.fetcher);
        state.fetcher.first_window_tile_after_activation = false;
        state.fetcher.tile_high_read = false;
        state.fetcher.stage = PpuBgFetcherStage::Push;
        state.fetcher.stage_dot = 0;
        // The first window tile reaches the empty FIFO right after its fetch, so activating the window costs only the six fetch dots.
        state.push.just_activated_window_tile
            && Self::bg_push_handed_off_to_object_fetch(self.advance_bg_push_stage())
    }

    fn bg_push_handed_off_to_object_fetch(result: BgPushDotResult) -> bool {
        matches!(
            result,
            BgPushDotResult::HandedOffToObjectFetch
                | BgPushDotResult::QueuedFillAndHandedOffToObjectFetch
        )
    }
}
