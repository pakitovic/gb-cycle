use super::*;

pub(super) fn dmg_mode3_startup_state(lcdc: u8, ly: u8, scx: u8) -> PpuStartupState {
    PpuStartupState {
        lcdc,
        stat: 0x82,
        scy: 0x00,
        scx,
        ly,
        lyc: 0x00,
        bgp: 0xE4,
        wy: 0x00,
        wx: 0x00,
        obj_palette_read_policy: DmgObjPaletteReadPolicy::ReadAsFfUntilWritten,
    }
}

pub(super) fn lcdc_write_context(
    previous_lcdc: u8,
    current_lcdc: u8,
) -> PpuMode3LiveRegisterWriteContext {
    PpuMode3LiveRegisterWriteContext::new(
        PpuVisibleRegisters {
            lcdc: previous_lcdc,
            ..PpuVisibleRegisters::default()
        },
        PpuVisibleRegisters {
            lcdc: current_lcdc,
            ..PpuVisibleRegisters::default()
        },
    )
}

pub(super) fn obj_toggle_sprite(
    oam_index: u8,
    y: u8,
    x: u8,
    tile_index: u8,
    attributes: u8,
) -> PpuSelectedSprite {
    PpuSelectedSprite {
        oam_index,
        y,
        x,
        tile_index,
        attributes,
    }
}

/// Line dots of line `line` on which the first object fetch reads its planes and on which each visible pixel leaves the pipeline.
pub(super) struct ObjLineDots {
    pub(super) plane_reads: [u16; 2],
    pub(super) pixel_outputs: Vec<u16>,
}

pub(super) fn record_obj_line_dots(ppu: &mut PpuTestRig, line: u8) -> ObjLineDots {
    ppu.advance_until_line_start(line);
    let mut plane_reads = Vec::new();
    let mut pixel_outputs = Vec::new();
    let mut previous_stage = PpuObjFetcherStage::Idle;
    while pixel_outputs.len() < SCREEN_WIDTH {
        ppu.tick();
        let stage = ppu.obj_pipeline_state.fetch.stage;
        if stage != previous_stage
            && matches!(
                previous_stage,
                PpuObjFetcherStage::TileDataLow | PpuObjFetcherStage::TileDataHigh
            )
        {
            plane_reads.push(ppu.line_dot);
        }
        previous_stage = stage;
        if usize::from(ppu.bg_pipeline_state.visible_pixels_output) > pixel_outputs.len() {
            pixel_outputs.push(ppu.line_dot);
        }
    }
    ObjLineDots {
        plane_reads: [plane_reads[0], plane_reads[1]],
        pixel_outputs,
    }
}
