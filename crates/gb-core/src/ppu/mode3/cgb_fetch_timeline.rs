use super::*;

/// A line fetches its first BG slice, the one that holds the first visible pixel, at this dot. Object stalls come later than its reads.
const FIRST_SLICE_FETCH_START_DOT: u16 = MODE2_DOTS + 4;
const TILE_INDEX_READ_OFFSET_DOTS: u16 = 1;
const TILE_LOW_READ_OFFSET_DOTS: u16 = 3;
const TILE_HIGH_READ_OFFSET_DOTS: u16 = 5;
const SLICE_FETCH_DOTS: u16 = 6;

impl Ppu {
    /// CGB hardware running DMG software decodes each BG/window slice from the register values its three VRAM reads saw. See [`CgbFetchTimeline`].
    pub(in crate::ppu) fn uses_cgb_fetch_timeline(&self) -> bool {
        self.console_model.is_cgb_family() && self.operating_mode.uses_dmg_software_contract()
    }

    pub(in crate::ppu) fn start_cgb_fetch_timeline_line(&mut self) {
        if !self.uses_cgb_fetch_timeline() {
            return;
        }

        let registers = self.current_cgb_fetch_registers();
        self.runtime
            .bg_pipeline_state
            .cgb_fetch_timeline
            .start_line(registers);
    }

    pub(in crate::ppu) fn record_cgb_fetch_register_write(&mut self) {
        if !self.uses_cgb_fetch_timeline() || !self.runtime.bg_pipeline_state.mode3_started {
            return;
        }

        let registers = self.current_cgb_fetch_registers();
        self.runtime
            .bg_pipeline_state
            .cgb_fetch_timeline
            .register_writes
            .push(registers);
    }

    fn current_cgb_fetch_registers(&self) -> CgbFetchRegisters {
        CgbFetchRegisters {
            line_dot: self.line_dot,
            lcdc: self.lcdc,
            scy: self.scy,
            scx: self.scx,
        }
    }

    pub(in crate::ppu) fn record_cgb_obj_tile_data_read(&mut self, value: u8) {
        if !self.uses_cgb_fetch_timeline() {
            return;
        }

        let line_dot = self.line_dot;
        self.runtime
            .bg_pipeline_state
            .cgb_fetch_timeline
            .obj_tile_data_reads
            .push(CgbObjTileDataRead { line_dot, value });
    }

    pub(in crate::ppu) fn record_cgb_first_window_slice_fetch_start(&mut self, fetch_x: u16) {
        if !self.uses_cgb_fetch_timeline() {
            return;
        }

        let line_dot = self.line_dot;
        self.runtime
            .bg_pipeline_state
            .cgb_fetch_timeline
            .first_window_slice = Some(CgbFirstWindowSlice {
            fetch_x,
            fetch_start_dot: line_dot,
        });
    }

    /// The second slice starts its fetch once the pipeline has dropped one full tile, counting both the fine-scroll discard and the pre-visible pixels.
    pub(in crate::ppu) fn record_cgb_hidden_pixel_drop(&mut self) {
        if !self.uses_cgb_fetch_timeline() {
            return;
        }

        let line_dot = self.line_dot;
        let state = &mut self.runtime.bg_pipeline_state;
        let dropped_pixels = state
            .initial_scx_discard
            .saturating_sub(state.scx_discard_remaining)
            .saturating_add(state.current_transfer_x.min(BG_TILE_WIDTH));
        if dropped_pixels == BG_TILE_WIDTH {
            state.cgb_fetch_timeline.current_slice_start_dot = line_dot + 1;
        }
    }

    /// Returns the BG color for a visible pixel that belongs to `cached`.
    pub(in crate::ppu) fn cgb_fetch_timeline_pixel(
        &mut self,
        cached: BgCachedSlice,
        pixel_index: u8,
        vram: &VramBusView<'_>,
    ) -> u8 {
        let line_dot = self.line_dot;
        let timeline = &self.runtime.bg_pipeline_state.cgb_fetch_timeline;
        let decoded = match timeline.visible_slice {
            Some(decoded)
                if decoded.source == cached.source && decoded.fetch_x == cached.fetch_x =>
            {
                decoded
            }
            previous => {
                let first_window_slice = timeline.first_window_slice.filter(|first| {
                    cached.source == PpuBgFetcherSource::Window && first.fetch_x == cached.fetch_x
                });
                let (fetch_start_dot, slice_start_dot) = if let Some(first) = first_window_slice {
                    (
                        first.fetch_start_dot,
                        first.fetch_start_dot + SLICE_FETCH_DOTS,
                    )
                } else if previous.is_none() {
                    (
                        FIRST_SLICE_FETCH_START_DOT,
                        timeline.current_slice_start_dot,
                    )
                } else {
                    (
                        timeline.current_slice_start_dot,
                        timeline.last_visible_pixel_dot + 1,
                    )
                };
                let decoded = self.decode_cgb_slice(cached, fetch_start_dot, vram);
                let timeline = &mut self.runtime.bg_pipeline_state.cgb_fetch_timeline;
                timeline.current_slice_start_dot = slice_start_dot;
                timeline.visible_slice = Some(decoded);
                decoded
            }
        };
        self.runtime
            .bg_pipeline_state
            .cgb_fetch_timeline
            .last_visible_pixel_dot = line_dot;

        bg_tile_pixel_value(decoded.tile_low, decoded.tile_high, pixel_index)
    }

    fn decode_cgb_slice(
        &mut self,
        cached: BgCachedSlice,
        fetch_start_dot: u16,
        vram: &VramBusView<'_>,
    ) -> CgbDecodedSlice {
        let index_read_dot = fetch_start_dot + TILE_INDEX_READ_OFFSET_DOTS;
        let timeline = &mut self.runtime.bg_pipeline_state.cgb_fetch_timeline;
        // An object fetch lets the slice in flight finish before it reads the object's tile data.
        timeline.latch_obj_tile_data_reads_before(fetch_start_dot);
        let registers = timeline.registers_at(index_read_dot);
        let row = self.cgb_slice_row(cached.source, registers);
        let (tile_map_select_bit, tile_map_column) = match cached.source {
            PpuBgFetcherSource::Background => (
                LCDC_BG_TILE_MAP_BIT,
                cached.fetch_x.wrapping_add(u16::from(registers.scx)) / u16::from(BG_TILE_WIDTH),
            ),
            PpuBgFetcherSource::Window => (LCDC_WINDOW_TILE_MAP_BIT, cached.tile_map_address),
        };
        let tile_map_base = if registers.lcdc & tile_map_select_bit != 0 {
            0x1C00
        } else {
            0x1800
        };
        let tile_map_address =
            tile_map_base + u16::from(row / BG_TILE_WIDTH) * 32 + (tile_map_column & 0x1F);
        let tile_index = vram.read(usize::from(tile_map_address)).unwrap_or(0);

        let tile_low = self.read_cgb_slice_plane(
            cached.source,
            tile_index,
            row,
            0,
            fetch_start_dot + TILE_LOW_READ_OFFSET_DOTS,
            vram,
        );
        let tile_high = self.read_cgb_slice_plane(
            cached.source,
            tile_index,
            row,
            1,
            fetch_start_dot + TILE_HIGH_READ_OFFSET_DOTS,
            vram,
        );
        CgbDecodedSlice {
            source: cached.source,
            fetch_x: cached.fetch_x,
            tile_low,
            tile_high,
        }
    }

    fn cgb_slice_row(&self, source: PpuBgFetcherSource, registers: CgbFetchRegisters) -> u8 {
        match source {
            PpuBgFetcherSource::Background => self.ly.wrapping_add(registers.scy),
            PpuBgFetcherSource::Window => self.current_window_line_counter(),
        }
    }

    fn read_cgb_slice_plane(
        &mut self,
        source: PpuBgFetcherSource,
        tile_index: u8,
        index_read_row: u8,
        plane: u16,
        read_dot: u16,
        vram: &VramBusView<'_>,
    ) -> u8 {
        let timeline = &self.runtime.bg_pipeline_state.cgb_fetch_timeline;
        let registers = timeline.registers_at(read_dot);
        let next_lcdc = timeline.registers_at(read_dot + 1).lcdc;
        // CGB-D and later keep the row from the tile-index read, so a `SCY` write cannot mix rows within a slice.
        let row = if self.hardware_revision.is_cgb_c_or_older() {
            self.cgb_slice_row(source, registers)
        } else {
            index_read_row
        };
        let read_with_lcdc = |lcdc| {
            let address = bg_tile_data_base(lcdc, tile_index)
                + u16::from(row % BG_TILE_WIDTH) * TILE_ROW_BYTES
                + plane;
            vram.read(usize::from(address)).unwrap_or(0)
        };

        let value = read_with_lcdc(registers.lcdc);
        let unsigned = registers.lcdc & LCDC_BG_WINDOW_TILE_DATA_BIT != 0;
        let next_unsigned = next_lcdc & LCDC_BG_WINDOW_TILE_DATA_BIT != 0;
        let timeline = &mut self.runtime.bg_pipeline_state.cgb_fetch_timeline;
        let previous_latch = timeline.tile_data_latch;
        if unsigned {
            timeline.tile_data_latch = value;
        }
        match (unsigned, next_unsigned) {
            // Setting `LCDC.4` on the read's second dot leaves the last byte fetched from the unsigned area on the bus.
            (false, true) => previous_latch,
            (true, false) if self.hardware_revision == HardwareRevision::CpuCgbD => {
                read_with_lcdc(next_lcdc)
            }
            // Clearing it exposes the tile index instead, except for tiles both addressing modes share.
            (true, false) if tile_index < 0x80 => tile_index,
            _ => value,
        }
    }
}
