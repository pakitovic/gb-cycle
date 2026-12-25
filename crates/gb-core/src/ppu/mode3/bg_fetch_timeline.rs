use super::*;

const TILE_INDEX_READ_OFFSET_DOTS: u16 = 1;
/// Dots from the start of the fetch to the last one whose writes each plane read sees, low plane first.
const PLANE_READ_OFFSET_DOTS: [u16; 2] = [3, 5];
/// A DMG write reaches the fetcher this many dots before its commit. On the CGB family it arrives with the commit.
const DMG_WRITE_LEAD_DOTS: u16 = 2;

/// Position on which the CGB fetcher has read both planes of the first tile of the screen.
const FIRST_TILE_HIGH_READ_TRANSFER_X: u8 = 6;
/// Dots from the start of a window slice to the ones whose `WX` match loses each of its reads: tile index, low plane and high plane.
const WINDOW_REMATCH_READ_OFFSET_DOTS: [u16; 3] = [1, 3, 5];

impl Ppu {
    pub(in crate::ppu) fn start_bg_fetch_timeline_line(&mut self) {
        let registers = self.current_bg_fetch_registers();
        self.runtime
            .bg_pipeline_state
            .bg_fetch_timeline
            .start_line(registers);
    }

    pub(in crate::ppu) fn record_bg_fetch_register_write(&mut self) {
        if !self.runtime.bg_pipeline_state.mode3_started {
            return;
        }

        let mut registers = self.current_bg_fetch_registers();
        if self.console_model.is_dmg_family() {
            registers.line_dot = registers.line_dot.saturating_sub(DMG_WRITE_LEAD_DOTS);
        }
        self.runtime
            .bg_pipeline_state
            .bg_fetch_timeline
            .record_write(registers);
    }

    /// The first window slice starts with the bytes that the background fetcher had already read. Before the first visible pixel our fetcher is a tile ahead of hardware, which still works on the tile at the head of the FIFO.
    pub(in crate::ppu) fn record_replaced_background_latches(&mut self) {
        let state = &mut self.runtime.bg_pipeline_state;
        let hidden_tile = (state.visible_pixels_output == 0)
            .then(|| state.fifo.first_cached())
            .flatten();
        let replaced_tile = hidden_tile.map_or_else(
            || BgCachedSlice::from_fetcher(state.fetcher),
            |pixel| pixel.cached,
        );
        let mut latches = replaced_tile.latches();
        if state.current_transfer_x < FIRST_TILE_HIGH_READ_TRANSFER_X {
            // The high plane is still unread, so the last byte on the bus is the low one.
            latches.tile_high = replaced_tile.tile_low;
        }
        state.bg_fetch_timeline.previous_tile = latches;
    }

    /// Remembers that `WX` matches again on this dot, for the VRAM reads of the window slices that the timeline decodes later.
    pub(in crate::ppu) fn record_window_rematch_dot(&mut self) {
        if self.console_model.is_cgb_family()
            && self.runtime.bg_pipeline_state.window_started_this_line
            && self.active_window_loses_vram_read()
        {
            let line_dot = self.line_dot;
            self.runtime
                .bg_pipeline_state
                .bg_fetch_timeline
                .window_rematch_dots
                .push(line_dot);
        }
    }

    fn current_bg_fetch_registers(&self) -> BgFetchRegisters {
        BgFetchRegisters {
            line_dot: self.line_dot,
            lcdc: self.lcdc,
            scy: self.scy,
            scx: self.scx,
        }
    }

    pub(in crate::ppu) fn record_obj_tile_data_read(&mut self, value: u8) {
        let line_dot = self.line_dot;
        self.runtime
            .bg_pipeline_state
            .bg_fetch_timeline
            .obj_tile_data_reads
            .push(ObjTileDataRead { line_dot, value });
    }

    pub(in crate::ppu) fn record_first_window_slice_fetch_start(&mut self, fetch_x: u16) {
        let line_dot = self.line_dot;
        self.runtime
            .bg_pipeline_state
            .bg_fetch_timeline
            .first_window_slice = Some(BgFirstWindowSlice {
            fetch_x,
            fetch_start_dot: line_dot,
        });
    }

    /// The second slice starts its fetch once the pipeline has dropped one full tile, counting both the fine-scroll discard and the pre-visible pixels.
    pub(in crate::ppu) fn record_hidden_pixel_drop(&mut self) {
        let line_dot = self.line_dot;
        let first_tile_pixels = BG_TILE_WIDTH + u8::from(self.window_scx_discard_repeats_a_dot());
        let state = &mut self.runtime.bg_pipeline_state;
        let dropped_pixels = state
            .initial_scx_discard
            .saturating_sub(state.scx_discard_remaining)
            .saturating_add(state.current_transfer_x.min(BG_TILE_WIDTH));
        if dropped_pixels == first_tile_pixels {
            state.bg_fetch_timeline.current_slice_start_dot = line_dot + 1;
            state.bg_fetch_timeline.current_slice_transfer_x = state.current_transfer_x;
        }
    }

    /// Returns the BG color and attributes for a visible pixel that belongs to `cached`. The FIFO already holds them in `fifo_color` unless a register write on this line could reach the slice.
    pub(in crate::ppu) fn bg_fetch_timeline_pixel(
        &mut self,
        cached: BgFifoPixelCached,
        fifo_color: u8,
        vram: &VramBusView<'_>,
    ) -> (u8, Option<CgbBgTileAttributes>) {
        let line_dot = self.line_dot;
        let BgFifoPixelCached {
            cached,
            pixel_index,
        } = cached;
        self.redecode_visible_slice_after_late_write(vram);
        let timeline = &self.runtime.bg_pipeline_state.bg_fetch_timeline;
        let slice = match timeline.visible_slice {
            Some(slice) if slice.source == cached.source && slice.fetch_x == cached.fetch_x => {
                slice
            }
            previous => self.start_visible_slice(cached, previous.is_none(), vram),
        };
        self.runtime
            .bg_pipeline_state
            .bg_fetch_timeline
            .last_visible_pixel_dot = line_dot;

        slice
            .decoded
            .map_or((fifo_color, cached.cgb_bg_attrs), |decoded| {
                (decoded.pixel_value(pixel_index), decoded.attributes)
            })
    }

    fn start_visible_slice(
        &mut self,
        cached: BgCachedSlice,
        first_of_line: bool,
        vram: &VramBusView<'_>,
    ) -> BgVisibleSlice {
        let transfer_x = self.runtime.bg_pipeline_state.current_transfer_x;
        let timeline = &self.runtime.bg_pipeline_state.bg_fetch_timeline;
        let first_window_slice = timeline.first_window_slice.filter(|first| {
            cached.source == PpuBgFetcherSource::Window && first.fetch_x == cached.fetch_x
        });
        let (fetch_start_dot, next_slice_start_dot) = if let Some(first) = first_window_slice {
            (
                first.fetch_start_dot,
                first.fetch_start_dot + BG_SLICE_FETCH_DOTS,
            )
        } else if first_of_line {
            // A `WX = 0` window can hide its whole first tile. Its second one is fetched right after it.
            let fetch_start_dot = match timeline.first_window_slice {
                Some(first) if cached.source == PpuBgFetcherSource::Window => {
                    first.fetch_start_dot + BG_SLICE_FETCH_DOTS
                }
                _ => timeline.first_slice_start_dot,
            };
            (fetch_start_dot, timeline.current_slice_start_dot)
        } else {
            (
                timeline.current_slice_start_dot,
                timeline.last_visible_pixel_dot + 1,
            )
        };
        let mut slice = BgVisibleSlice {
            source: cached.source,
            fetch_x: cached.fetch_x,
            window_tile_map_address: cached.tile_map_address,
            fetch_start_dot,
            fetch_transfer_x: (!first_of_line).then_some(timeline.current_slice_transfer_x),
            decoded: None,
        };
        if timeline.has_register_writes(cached.source) {
            slice.decoded = Some(self.decode_slice(slice, vram));
        } else {
            self.latch_cached_slice_tile_data(cached, fetch_start_dot);
        }
        let latches = slice
            .decoded
            .map_or(cached.latches(), |decoded| BgFetchLatches {
                tile_index: decoded.tile_index,
                attributes: decoded.attributes,
                tile_high: decoded.tile_high,
            });
        let timeline = &mut self.runtime.bg_pipeline_state.bg_fetch_timeline;
        timeline.previous_tile = latches;
        timeline.current_slice_start_dot = next_slice_start_dot;
        if !first_of_line {
            timeline.current_slice_transfer_x = transfer_x;
        }
        timeline.visible_slice = Some(slice);
        slice
    }

    /// Keeps the unsigned tile-data latch up to date for a slice that no write could reach.
    fn latch_cached_slice_tile_data(&mut self, cached: BgCachedSlice, fetch_start_dot: u16) {
        let unsigned = self.lcdc & LCDC_BG_WINDOW_TILE_DATA_BIT != 0;
        let timeline = &mut self.runtime.bg_pipeline_state.bg_fetch_timeline;
        timeline.latch_obj_tile_data_reads_before(fetch_start_dot);
        if unsigned {
            timeline.tile_data_latch = cached.tile_high;
        }
    }

    /// The first window slice reaches the output right after its last read, so a DMG write can still land on that read once its first pixels are out. Those pixels take the new data too.
    fn redecode_visible_slice_after_late_write(&mut self, vram: &VramBusView<'_>) {
        let timeline = &mut self.runtime.bg_pipeline_state.bg_fetch_timeline;
        if !std::mem::take(&mut timeline.visible_slice_redecode_pending) {
            return;
        }
        let Some(mut slice) = timeline.visible_slice else {
            return;
        };
        let decoded = self.decode_slice(slice, vram);
        slice.decoded = Some(decoded);
        self.runtime
            .bg_pipeline_state
            .bg_fetch_timeline
            .visible_slice = Some(slice);
        for visible_x in
            (0..usize::from(self.runtime.bg_pipeline_state.visible_pixels_output)).rev()
        {
            let Some(context) = self.runtime.panel.current_scanline_bg_dot_contexts[visible_x]
                .filter(|context| {
                    context.source == slice.source && context.fetch_x == slice.fetch_x
                })
            else {
                break;
            };
            self.repaint_current_scanline_background_dot(
                visible_x,
                decoded.pixel_value(context.pixel_index),
            );
        }
    }

    fn decode_slice(&mut self, slice: BgVisibleSlice, vram: &VramBusView<'_>) -> BgDecodedSlice {
        let fetch_start_dot = slice.fetch_start_dot;
        let index_read_dot = fetch_start_dot + TILE_INDEX_READ_OFFSET_DOTS;
        let timeline = &mut self.runtime.bg_pipeline_state.bg_fetch_timeline;
        // An object fetch lets the slice in flight finish before it reads the object's tile data.
        timeline.latch_obj_tile_data_reads_before(fetch_start_dot);
        let registers = timeline.registers_at(index_read_dot);
        let row = self.slice_row(slice.source, registers);
        let (tile_map_select_bit, tile_map_column) = match slice.source {
            PpuBgFetcherSource::Background => (
                LCDC_BG_TILE_MAP_BIT,
                slice
                    .fetch_transfer_x
                    .map_or(u16::from(registers.scx), |transfer_x| {
                        u16::from(registers.scx)
                            + u16::from(transfer_x)
                            + u16::from(self.console_model.is_dmg_family())
                    })
                    / u16::from(BG_TILE_WIDTH),
            ),
            PpuBgFetcherSource::Window => (LCDC_WINDOW_TILE_MAP_BIT, slice.window_tile_map_address),
        };
        let tile_map_base = if registers.lcdc & tile_map_select_bit != 0 {
            0x1C00
        } else {
            0x1800
        };
        let tile_map_address =
            tile_map_base + u16::from(row / BG_TILE_WIDTH) * 32 + (tile_map_column & 0x1F);
        let timeline = &self.runtime.bg_pipeline_state.bg_fetch_timeline;
        let previous_tile = timeline.previous_tile;
        let [index_read_lost, low_read_lost, high_read_lost] =
            WINDOW_REMATCH_READ_OFFSET_DOTS.map(|offset| {
                timeline
                    .window_rematch_dots
                    .contains(&(fetch_start_dot + offset))
            });
        let (tile_index, attributes) = if index_read_lost {
            (previous_tile.tile_index, previous_tile.attributes)
        } else {
            (
                vram.read(usize::from(tile_map_address)).unwrap_or(0),
                self.read_cgb_bg_tile_attributes(vram, tile_map_address),
            )
        };

        let [tile_low, tile_high] = [0, 1].map(|plane| {
            self.read_slice_plane(
                slice,
                tile_index,
                attributes.unwrap_or_default(),
                row,
                plane,
                vram,
            )
        });
        let tile_low = if low_read_lost {
            previous_tile.tile_high
        } else {
            tile_low
        };
        let tile_high = if high_read_lost { tile_low } else { tile_high };
        BgDecodedSlice {
            tile_index,
            attributes,
            tile_low,
            tile_high,
        }
    }

    fn slice_row(&self, source: PpuBgFetcherSource, registers: BgFetchRegisters) -> u8 {
        match source {
            PpuBgFetcherSource::Background => self.ly.wrapping_add(registers.scy),
            // The fetcher checks `LCDC.5` on every read. A clear bit makes it read a background row, even for a tile index that came from the window map.
            PpuBgFetcherSource::Window
                if self.console_model.is_dmg_family() && !registers.window_enabled() =>
            {
                self.ly.wrapping_add(registers.scy)
            }
            PpuBgFetcherSource::Window => self.current_window_line_counter(),
        }
    }

    fn read_slice_plane(
        &mut self,
        slice: BgVisibleSlice,
        tile_index: u8,
        attributes: CgbBgTileAttributes,
        index_read_row: u8,
        plane: usize,
        vram: &VramBusView<'_>,
    ) -> u8 {
        let read_dot = slice.fetch_start_dot + PLANE_READ_OFFSET_DOTS[plane];
        let timeline = &self.runtime.bg_pipeline_state.bg_fetch_timeline;
        let registers = timeline.registers_at(read_dot);
        let next_lcdc = timeline.registers_at(read_dot + 1).lcdc;
        // CGB-D and later keep the row from the tile-index read, so a `SCY` write cannot mix rows within a slice.
        let row =
            if self.console_model.is_dmg_family() || self.hardware_revision.is_cgb_c_or_older() {
                self.slice_row(slice.source, registers)
            } else {
                index_read_row
            };
        let read_with_lcdc = |lcdc| {
            let address = bg_tile_data_base(lcdc, tile_index)
                + cgb_bg_effective_tile_row(u16::from(row % BG_TILE_WIDTH), attributes)
                    * TILE_ROW_BYTES
                + plane as u16;
            vram.read_bank(attributes.tile_vram_bank(), usize::from(address))
                .unwrap_or(0)
        };

        let value = read_with_lcdc(registers.lcdc);
        let unsigned = registers.lcdc & LCDC_BG_WINDOW_TILE_DATA_BIT != 0;
        let next_unsigned = next_lcdc & LCDC_BG_WINDOW_TILE_DATA_BIT != 0;
        let timeline = &mut self.runtime.bg_pipeline_state.bg_fetch_timeline;
        let previous_latch = timeline.tile_data_latch;
        if unsigned {
            timeline.tile_data_latch = value;
        }
        if self.console_model.is_dmg_family() {
            return value;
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
