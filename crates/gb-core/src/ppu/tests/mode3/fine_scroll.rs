use super::super::*;

const LINE: u8 = 1;
const SCX: u16 = 0xFF43;
const MODELS: [ConsoleModel; 2] = [ConsoleModel::GameBoy, ConsoleModel::GameBoyColor];

/// Last dot on which a write still reaches the first comparison. The CGB family sees a write one dot later at normal speed.
fn first_compare_dot(model: ConsoleModel) -> u16 {
    MODE2_DOTS + if model.is_cgb_family() { 5 } else { 6 }
}

/// Every map column shows a different tile, and every tile marks its first pixel, so a line identifies the `SCX` that produced it.
fn rig(model: ConsoleModel, scx: u8) -> PpuTestRig {
    let mut ppu = PpuTestRig::with_model(model);
    ppu.apply_startup_state(PpuStartupState {
        lcdc: 0x91,
        stat: 0x80,
        scy: 0,
        scx,
        ly: 0,
        lyc: 0,
        bgp: 0xE4,
        wy: 0,
        wx: 0,
        obj_palette_read_policy: DmgObjPaletteReadPolicy::ReadAsFfUntilWritten,
    });
    for column in 0..32 {
        for row in 0..8 {
            ppu.write_bg_tile_row(column, row, 0x80 | column, 0x80);
        }
        ppu.write_bg_tilemap_entry(column, 0, column);
    }
    ppu
}

/// Runs a line with `SCX` writes on the given dots and returns its pixels and the dots that Mode `3` gains over the baseline.
fn run(model: ConsoleModel, scx: u8, writes: &[(u16, u8)]) -> (Vec<u8>, u16) {
    let mut ppu = rig(model, scx);
    let writes: Vec<_> = writes
        .iter()
        .map(|&(dot, value)| (dot, SCX, value))
        .collect();
    let pixels = run_line_with_writes(&mut ppu, LINE, &writes);
    (
        pixels,
        ppu.bg_pipeline_state.mode0_start_dot - MODE0_START_DOT,
    )
}

#[test]
fn a_write_counts_until_the_comparator_reaches_its_match() {
    for model in MODELS {
        assert_eq!(
            run(model, 0, &[(first_compare_dot(model), 3)]),
            run(model, 3, &[])
        );
        assert_eq!(run(model, 0, &[(first_compare_dot(model) + 1, 3)]).1, 0);

        assert_eq!(
            run(model, 5, &[(first_compare_dot(model) + 2, 3)]),
            run(model, 3, &[])
        );
        assert_eq!(run(model, 3, &[(first_compare_dot(model) + 4, 5)]).1, 3);
    }
}

#[test]
fn a_match_behind_the_counter_wraps_and_fetches_the_first_slice_again() {
    for model in MODELS {
        for (from, to, write_column) in [(3, 0, 1), (3, 8, 3), (7, 0, 7), (7, 0x61, 7), (7, 1, 2)] {
            let (pixels, extra_dots) = run(
                model,
                from,
                &[(first_compare_dot(model) + write_column, to)],
            );
            let (expected_pixels, _) = run(model, to, &[]);

            assert_eq!(pixels, expected_pixels, "{model:?} {from}->{to}");
            assert_eq!(extra_dots, 8 + u16::from(to & 7), "{model:?} {from}->{to}");
        }
    }
}

#[test]
fn a_second_write_can_cancel_a_wrap_before_it_happens() {
    for model in MODELS {
        let writes = [
            (first_compare_dot(model) + 2, 0),
            (first_compare_dot(model) + 4, 5),
        ];

        assert_eq!(run(model, 3, &writes), run(model, 5, &[]));
    }
}

#[test]
fn an_object_at_the_left_edge_stalls_the_comparator_too() {
    for model in MODELS {
        let run_with_object = |scx, writes: &[(u16, u16, u8)]| {
            let mut ppu = rig(model, scx);
            ppu.write_register(0xFF40, 0x93);
            ppu.write_oam_entry(0, 16, 0, 0);
            let pixels = run_line_with_writes(&mut ppu, LINE, writes);
            (pixels, ppu.bg_pipeline_state.mode0_start_dot)
        };

        // The object holds the line start for 11 dots, so a write that would come too late without it still counts.
        let late_write = [(first_compare_dot(model) + 11, SCX, 3)];
        assert_eq!(run_with_object(0, &late_write), run_with_object(3, &[]));
    }
}

/// Dots until the comparator matches, computed column by column.
fn reference_match(model: ConsoleModel, scx: u8, writes: &[(u16, u8)]) -> (u16, u8) {
    let mut scx = scx;
    for column in 0..64 {
        for &(dot, value) in writes {
            if dot == first_compare_dot(model) + column {
                scx = value;
            }
        }
        if u16::from(scx & 7) == column % 8 {
            return (column, scx);
        }
    }
    unreachable!("two writes cannot keep the comparator from matching")
}

#[test]
fn every_pair_of_writes_follows_the_reference_comparator() {
    for model in MODELS {
        let lines: Vec<_> = (0..8).map(|scx| run(model, scx, &[]).0).collect();
        for from in 0..8 {
            for first_column in 0..10 {
                for first in 0..8 {
                    // A second write one M-cycle later, derived from the others to keep the test short.
                    let second = (from * 3 + first * 5 + first_column as u8) % 8;
                    let writes = [
                        (first_compare_dot(model) + first_column, first),
                        (first_compare_dot(model) + first_column + 4, second),
                    ];
                    let (pixels, extra_dots) = run(model, from, &writes);
                    let (expected_dots, matched_scx) = reference_match(model, from, &writes);

                    assert_eq!(extra_dots, expected_dots, "{model:?} {from} {writes:?}");
                    // The first tile has a single marked pixel, which gives the fine scroll away.
                    let visible = 8 - usize::from(matched_scx & 7);
                    assert_eq!(
                        pixels[..visible],
                        lines[usize::from(matched_scx)][..visible],
                        "{model:?} {from} {writes:?}"
                    );
                }
            }
        }
    }
}
