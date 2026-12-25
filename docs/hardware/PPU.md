# PPU

## Scope

Own LCD/PPU mode progression, rendering state, VRAM/OAM access rules, STAT behavior, fetcher/FIFO behavior, and frame output generation.

## Hardware model

Model PPU modes explicitly. Separate fetcher/FIFO logic when it improves clarity and timing fidelity.

Even in DMG-only work, avoid hard-wiring the design to a single permanent VRAM interpretation or a renderer that only understands four grayscale outputs. For this project, the PPU should be modeled dot-by-dot, where `1 dot = 1 T-cycle`.

## Evidence policy

- Treat Pan Docs plus hardware-backed timing research as the default source of truth for the external PPU contract.
- Use `[hardware fact]` for rules backed by documentation, hardware research, or strong oracle closure, and `[inference]` for design guidance that is strongly suggested but not fully closed.
- [PPU.md](./PPU.md) is the authoritative hardware handbook. Repo-local migration constraints and compatibility notes live in [PPU-REIMPLEMENTATION.md](./PPU-REIMPLEMENTATION.md), which never overrides this file.

## Normative hardware contract

The sections from `Responsibilities` through `Tests` define the hardware-facing contract for a new implementation.

Use those sections first when designing or reimplementing the PPU. Consult [PPU-REIMPLEMENTATION.md](./PPU-REIMPLEMENTATION.md) only when you need to preserve current repo behavior or stage a migration without reopening already-closed tests.

## Responsibilities

- mode transitions, scanline progression, and LCD on/off raster restart behavior
- panel-visible output state, including LCD-off blanking and the first blank frame after LCD re-enable
- current Mode `2` OAM-row progression and sprite selection
- background, window, and object pixel-pipeline behavior
- pixel priority, transparency, and BG/OBJ mixing rules
- MMIO-visible LCD/PPU register semantics, including separation between MMIO-owned storage and the register view visible to the active pixel pipeline
- `STAT`, `LY`, `LYC`, and LCD-visible interrupt generation
- VRAM/OAM accessibility and the PPU-visible consequences of bus/DMA ownership, without owning DMA scheduling
- DMG-family OAM corruption behavior

## Registers / MMIO

- `LCDC`
- `STAT`
- `SCX`, `SCY`
- `LY`, `LYC`
- `WX`, `WY`
- `BGP`, `OBP0`, `OBP1`
- OAM and VRAM ownership rules

## DMA interaction baseline

- The PPU should not infer live DMA behavior from `FF46` or future `HDMA1-5` register contents.
- The DMA subsystem should publish a common current-cycle memory-region impact such as `Oam`, `Vram`, or no special region, and the PPU should consume that signal when concurrent transfer activity affects PPU-visible behavior.
- OAM DMA active state and duration belong to DMA; the PPU keeps ownership of the visible consequences such as OAM read failure, Mode `2/3` interaction, and DMG-family OAM corruption behavior.
- For DMG OAM DMA, keep the coarse "DMA is currently blocking OAM" signal separate from the finer same-cycle destination-word hint used by late Mode `3` sprite-metadata conflicts; the PPU needs both views.
- The PPU keeps the last word it read from OAM, whether Mode `2` read it as `Y/X` or Mode `3` read it as tile and attributes. Mode `2` entries that OAM DMA blocks reuse that word as their `Y/X`.
- Future HBlank-conditioned transfers should use the PPU's live mode or HBlank-visible state as an input to DMA advance conditions without moving HDMA scheduling logic into the PPU or the bus.

## LCD MMIO contract baseline

- `LCDC` should remain owned by the PPU/LCD controller rather than by a generic MMIO byte bank.
- Writing `LCDC.7` should trigger immediate LCD/PPU side effects, including the LCD enable/disable transition and the corresponding VRAM/OAM accessibility rules.
- `STAT` should be modeled as a mixed register with writable interrupt-enable fields and dynamic read-only fields for coincidence and the current PPU mode.
- Preserve the documented DMG-specific spurious `STAT` interrupt quirk on `STAT` writes; do not assume the same write behavior on GBC running in DMG mode.
- `LY` should be read-only and reflect the live scanline `0-153`; writes must not behave like storage updates.
- `LYC` is readable and writable storage, but its comparison effect belongs to the live PPU state and should be evaluated continuously against `LY`.
- `SCX`, `SCY`, `WX`, and `WY` should be modeled as MMIO-visible PPU registers whose mid-frame writes participate in the same temporal PPU model rather than a deferred renderer recomputation.
- `BGP`, `OBP0`, and `OBP1` should remain PPU-owned DMG palette registers.
- `BCPS`/`BCPD` and `OCPS`/`OCPD` should remain PPU-owned CGB palette access registers rather than generic bus storage: each side has its own `64`-byte RGB555 palette RAM, the index registers read back with bit `6` forced high and address bits `0-5`, data reads/writes are blocked while the CPU-visible PPU mode is Mode `3`, and a blocked data write still performs the documented auto-increment when bit `7` is set.
- `OPRI` / `FF6C` should remain a PPU-owned native-CGB MMIO latch rather than generic bus storage: reads return `$FE | bit0`, writes store bit `0`, and the visual OBJ/OBJ priority mode remains the boot-latched PPU mode until hardware-backed evidence justifies treating ordinary post-boot writes as a live visual switch.
- On the shared scheduler path, CPU-originated writes to PPU MMIO registers should stage during the CPU micro-operation phase and commit on the same T-cycle during a dedicated MMIO-commit phase.
- The staged PPU MMIO commit route must still respect model/mode availability before bypassing the generic bus route; native-CGB palette writes may stage through this path, while Non-CGB and CGB-family `GbCompatible` mode must keep CGB-only palette MMIO unavailable.
- Keep MMIO-owned storage separate from the register view currently visible to the active pixel pipeline.
- That active-pipeline-visible register view should drive Mode `3` BG/window/object fetch decisions, BG/OBJ palette lookup, and other in-flight pipeline reads of `LCDC`, `SCX`, `SCY`, `WX`, `WY`, `BGP`, and `OBP*`.
- In native CGB BG/window fetch, the tile-number byte comes from VRAM bank `0` and the corresponding tile-map attribute byte comes from VRAM bank `1` at the same map offset; the fetched slice must keep the raw attribute byte stable for already-fetched pixels, use bit `3` for tile-data bank selection, apply bits `5` and `6` before producing the two-bit logical color index, carry bits `0-2` into native RGB555 palette lookup, and feed bit `7` into final BG/OBJ composition. A live register write before the read changes both bytes, as described in the fetch timeline below. CGB-family `GbCompatible` and experimental `CgbDmgExt` rendering keep the DMG software contract and therefore ignore native CGB BG/window attribute sideband even though they run on CGB silicon.
- In the native CGB OBJ fetch baseline, the tile index and attribute byte come from the existing live Mode `3` OAM metadata read; the fetched OBJ tile data must ignore CPU `VBK` and use the attribute bit `3` VRAM bank, the logical OBJ color index must apply bits `5` and `6` for horizontal and vertical flips, and the winning OBJ FIFO pixel must carry the raw CGB OBJ attribute sideband so bits `0-2` feed native RGB555 palette lookup while bit `7` feeds final BG/OBJ composition. CGB-family `GbCompatible` and experimental `CgbDmgExt` OBJ fetches ignore the native CGB attribute bank/palette/priority sideband and keep DMG-compatible OBJ metadata semantics.
- Native CGB RGB555 output should be a parallel core framebuffer surface, not a replacement for the existing grayscale framebuffer: BG/window pixels use `BCPD` palette RAM selected by latched BG attribute bits `0-2`, OBJ pixels use `OCPD` palette RAM selected by latched OBJ attribute bits `0-2`, and OBJ color index `0` stays transparent before any OBJ palette lookup.
- CGB-family DMG-software RGB555 output should still use CGB palette RAM instead of the DMG grayscale path: ordinary BG/window color indices are first remapped through the visible compatibility `BGP` register and then look up BG palette `0`, OBJ color indices are first remapped through `OBP0` or `OBP1` and then look up OBJ palette `0` or `1`, explicit Mode `3` `BGP`/`OBP*` conflict repaint paths can supply an override palette for already-presented pixels, CGB-only palette data MMIO remains unavailable to compatibility-mode software, and the same adapter applies to both `GbCompatible` and experimental `CgbDmgExt`.
- Native CGB BG/OBJ composition should resolve the winning OBJ pixel before comparing against BG/window: BG color index `0` always lets an eligible OBJ win, `LCDC.0 = 0` makes eligible OBJs win regardless of BG/OAM priority bits while keeping BG/window pixels visible when no OBJ wins, and `LCDC.0 = 1` lets BG/window color indices `1-3` win when either BG attribute bit `7` or OAM attribute bit `7` is set.
- The design should also leave room for a previous-dot or pipeline-visible snapshot where live-write-sensitive DMG behavior needs it, especially for window activation, tile-data selection, and palette-conflict handling.
- A live `SCX` write acts on Mode `3` in two ways: until the line start matches it moves the fine scroll, and its tile column goes through the fetch timeline below.
- [hardware fact] `SCX & 7` is not sampled once. From dot `86` on, every model compares the live value with a column counter that starts at `0`, one column per dot, and the line starts on the first match. A write that moves the match behind the counter makes it wrap: the line starts eight dots later, Mode `3` grows by the same amount, and the first slice is fetched again. Gambatte `scx_during_m3/scx_*` pins the picture and `scx_m3_extend*` and `sprites/space/10spritesPrLine_late_scx4_ds_*` pin the length.
- [inference] The comparator sees a write that commits on the same T-cycle, except on the CGB family at normal speed, which sees it one dot later (Gambatte `enable_display/ly0_late_scx7_m3stat_scx0_2` expects different lengths on DMG and CGB). An object at `X = 0` stalls the comparator together with the pixels. The modeled pipeline runs two dots ahead of the comparator on the match it predicts, and is realigned when a write changes the prediction (`FineScrollState`).
- [hardware fact] Every model decodes BG/window slices from one fetch timeline (`BgFetchTimeline`) whenever a write to `LCDC`, `SCX`, or `SCY` reaches the fetcher during the line; other lines use the FIFO pixels as they are. The fetch of a slice starts on the dot in which the previous slice reaches the head of the pipeline and lasts six consecutive dots, even if an object stalls the pixels meanwhile. The first slice of a line starts at dot `84`, and the first window slice starts when the window fetcher restarts. Counting from the start, the tile index read sees the registers written up to dot `+1`, the low plane up to `+3`, and the high plane up to `+5`. With this rule every Mealybug `LCDC.3`, `LCDC.4`, `LCDC.6`, `SCX`, and `SCY` live-write capture and every AGE `m3-bg-*` capture matches exactly.
- [hardware fact] The tile-map column of a BG slice is not a counter. The first slice of the line reads column `SCX / 8`; a later one reads `(SCX + x) / 8` on the CGB family and `(SCX + x + 1) / 8` on the DMG family, modulo `32`, with `SCX` live and `x` the pipeline position when the fetch starts. Because `x` counts pixels after the fine-scroll discard, a write that changes only `SCX & 7` can repeat or skip a tile (AGE `m3-bg-scx`).
- [inference] On the DMG family a write to `LCDC`, `SCX`, or `SCY` reaches the fetcher two dots before the emulator commits it, while on the CGB family it arrives with the commit. The two dots are fitted to the Mealybug and AGE captures, not measured on the bus. The first window slice is output right after its last read, so a DMG write can land on that read when its first pixels are already out; those pixels are decoded again and repainted.
- [hardware fact] The DMG family and `CPU CGB C` and older read `SCY` live on each of the three reads, so a write between them can mix rows within a slice. `CPU CGB D` and later keep the row of the tile index read.
- [hardware fact] On the CGB family, native mode included, an `LCDC.4` write that lands exactly one dot after the last dot a plane read can see corrupts that byte. Setting the bit repeats the last byte read through unsigned addressing by the BG/window or object fetcher; an object read counts only after the slice in flight has finished. Clearing it exposes the tile index when the index is below `$80`, except on `CPU CGB D`, which reads the byte again with the new addressing. [inference] `CPU CGB E` and AGB follow `CPU CGB C` here because SameBoy does; there is no CGB-E capture.
- CGB-family `GbCompatible` and experimental `CgbDmgExt` use the DMG-software `LCDC.2` live OBJ-size contract for Mode `3` 16-to-8 shrink writes, but keep a separate CGB-family residual phase table instead of reusing the DMG-family plane-selection table wholesale. The CGB-family table applies the live shrink to OBJ fetch bytes, pending FIFO/repaint effects, and per-pixel output override, while preserving observed CGB differences such as fully live `X=16`/`X=33` seams, the write-2 `X=32` low/high-plane split, the shifted `SCX=5..=7` high-half split, the first-shrink visible-`X=4` `SCX=4` high-half split, and the first-shrink visible-`X=10` `SCX=0` line-start seam. This path is anchored by `mealybug-tearoom-cgb-extra` `ppu/m3_lcdc_obj_size_change.gb` and `ppu/m3_lcdc_obj_size_change_scx.gb`; native `OperatingMode::Cgb` stays out of the DMG palette/OBJ-size compatibility path.
- [inference] On the DMG family a live `LCDC.0` write reaches the pixels output during the last three dots, stalls included. The first pixel of a line stays reachable for one dot more, as it does for a palette write (DocBoy `change_bg_win_enable_during_pixel_transfer`, mealybug `m3_lcdc_bg_en_change`).
- CGB-family `GbCompatible` and experimental `CgbDmgExt` apply a live `LCDC.0` write from the second-to-last output dot on: the pixels output during the last two dots, stalls included, are repainted. Forced-white BG pixels must stay panel/RGB555 white and restored BG pixels must use the CGB compatibility adapter. A write that turns `LCDC.1` off has the same two-dot reach. `LCDC.2` live writes still use a single-left-sprite table.
- [hardware fact] The DMG family has no such corruption: a plane read that meets an `LCDC.4` write returns the byte of the old or the new address.
- For `OBP0` and `OBP1`, the low two bits must not change the meaning of OBJ color index `0`, because that index remains transparent.
- [hardware fact] A DMG-family write to `BGP`, `OBP0`, or `OBP1` reaches the pixels output during the last four dots, stalls included, also when it lands in the first dots of HBlank. The pixel output on the oldest of those dots shows `previous | value`; the others show the new palette. The first pixel of a line never shows the mix (AGE `m3-bg-bgp-dmgC` rows `9` and `21`, confirmed by the hardware photo of that test; SameBoy does not model it).
- Keep the palette output separate from the raw current-scanline color pipeline. When a BG dot was already presented as `LCDC.0`-forced white, a palette write must leave it white instead of remapping it through `BGP`.
- [hardware fact] CGB-family `GbCompatible` and experimental `CgbDmgExt` follow the same four-dot rule without the mix: the palette changes in a single step, and the recolored pixels go through the CGB compatibility RGB555 adapter. On `CPU CGB C` and older at normal speed the palette write lands one T-cycle later than on `CPU CGB D` and later. Native CGB skips the DMG palette-conflict paths.
- `BGP` and `OBP*` share that rule; a write only touches the pixels that use its own palette.

## LCD master-control baseline

- `LCDC.7` should be treated as the master enable for the LCD/PPU subsystem, not as a late visibility-only flag on an otherwise running raster.
- A transition `LCDC.7: 1 -> 0` should disable the active LCD/PPU pipeline itself rather than merely hiding already-generated pixels.
- A transition `LCDC.7: 0 -> 1` should re-enable the PPU immediately on the shared T-cycle timeline, without an invented delay before internal drawing resumes.
- CPU execution, timer progress, DMA, and interrupt logic should continue normally while the LCD/PPU is disabled; LCD off is not a whole-machine pause.
- Mid-scanline writes to `LCDC.7` should take effect on the access itself unless later hardware evidence proves a narrower timing rule.

## LCD-off state baseline

- LCD-disabled state should be represented as a dedicated PPU/LCD-disabled condition, not as the ordinary HBlank path with rendering silently hidden.
- When `LCDC.7 = 0`, the PPU should stop progressing through the ordinary active-LCD mode schedule.
- The same disabled-state decision should drive both `STAT.mode = 0` readback and the bus-side release of normal VRAM/OAM mode restrictions.
- Releasing LCD-mode access restrictions must not erase independent bus-side restrictions such as active OAM DMA; LCD-off policy and DMA policy must still compose cleanly.
- LCD-disabled state should therefore be one explicit source of truth consumed by both the PPU-visible register contract and the bus access-policy contract.
- While the LCD is disabled, mode-dependent LCD STAT sources should not continue to fire as if the raster were still advancing invisibly, and `LY` should not keep advancing accidentally just because a generic line counter happened to keep ticking.
- If the project later offers a debug warning for disabling the LCD outside VBlank, that warning must remain observational only and must not change the emulated hardware result.

## LCD-visible output baseline

- The project should distinguish between the internal PPU pixel pipeline and the visible LCD-panel output state.
- When the LCD is disabled, the visible output should be forced to the LCD-off DMG white state rather than to palette color `0` as if the PPU were still presenting ordinary pixels.
- After re-enabling the LCD, the PPU may resume internal drawing immediately while the panel-visible output remains forced blank for the first full frame.
- The "first full frame stays blank" rule should be modeled as visible-output behavior, not as a delayed start of the internal PPU scheduler.

## STAT register baseline

- `STAT` should remain a mixed register whose writable portion is the software-configured interrupt-enable mask and whose read-only portion is derived from live PPU state.
- Treat `STAT` bit `7` as non-writable and keep its readback policy explicit and model-gated rather than baking in one universal DMG invariant here. In this handbook, software does not own bit `7`, while bits `6-0` carry the documented interrupt-enable, coincidence, and mode semantics.
- Bits `6-3` should be treated as writable enables for the `LYC==LY`, Mode `2`, Mode `1`, and Mode `0` STAT sources.
- Bit `2` should expose the live `LYC==LY` coincidence state as a read-only flag.
- Bits `1-0` should expose the live current PPU mode as a read-only value: `0` HBlank, `1` VBlank, `2` OAM scan, `3` drawing.
- When the LCD/PPU is disabled through `LCDC.7 = 0`, `STAT` mode bits should read back as `0`.
- Writes to `STAT` must not overwrite the live mode bits or the coincidence flag.

## LY / LYC coincidence baseline

- [hardware fact] `LY` should advance through the live scanline range `0..=153`, including `144..=153` during VBlank.
- [inference] On DMG-family timing, the bus-facing `FF44` readback can advance to the next scanline from visible-line dot `451` (`DOTS_PER_SCANLINE - 5`) before the full raster wrap completes; do not force bus-visible `LY` reads to be identical to the internal raster/comparison line at every dot, and keep dot `450` on the current visible line.
- [inference] Do not apply that early-read seam uniformly through VBlank. For VBlank lines, keep the bus-facing `LY` transition aligned to the explicit line-start update path instead of pre-advancing from the previous line's tail.
- [hardware fact] DMG-family line-`153` timing exposes separate readback and comparison seams: the internal raster line can remain `153` while `FF44` reads as `0` from dot `4`, `LYC=153` compares only across dots `4..8`, and `LYC=0` does not compare until dot `12`.
- [inference] The DMG-family `LYC=0` LCD STAT IRQ source on line `153` has its own dot-`8` pretrigger before readable `STAT.2` rises; CPU MMIO writes to `LYC` or `STAT` that commit on that same scheduler T-cycle must be able to cancel that unaggregated pretrigger before interrupt aggregation.
- [hardware fact] CGB `FF44` changes just before the raster wrap, on every line, and a read that catches the change returns `LY & (LY + 1)`, the bits that both values share. At normal speed CPU-CGB-E reads that value on the last dot of the line, and CPU-CGB-B and CPU-CGB-C on the last two. At double speed every revision reads it two dots before the end and the new line on the last dot. AGE `ly` and `lcd-align-ly` pin these dots. CPU-CGB-D and AGB have no oracle and follow CPU-CGB-E.
- [hardware fact] On CGB line `153`, `FF44` reads `0` from dot `4`, or from dot `5` at normal speed on the later revisions. [inference] The comparison has its own dots, end excluded: `LYC=153` compares across dots `0..5`, or `0..4` at double speed, and `LYC=0` from dot `8`. The STAT line keeps the `LYC=153` coincidence in between. Gambatte `lycint152_lyc153flag_*`, `lycint152_lyc0flag_*`, and `lyc153_late_ff45_enable_*` pin them.
- [inference] On the dot on which a CGB comparison starts, dot `0` of a line and dot `8` of line `153`, the STAT line already follows the new value. `STAT.2` shows the new coincidence there at double speed (Gambatte `offset1_lyc8fint_m1stat_ds_1`). At normal speed it reads `0` up to CPU-CGB-C (Gambatte `lycint152_lyc0flag_4`) and keeps the old coincidence on later revisions (DocBoy `ly_152_lyc_eq_ly_lyc152_timing_round5`), like `FF44`, which also changes one dot later there. The comparison stops three dots before the line ends, or four at double speed.
- [inference] The machine-level DMG `SkipBoot` lane starts the internal raster at the boot ROM handoff position (line `153`, dot `396`; see [`BOOT-ROM.md`](BOOT-ROM.md)), where the plain readback already publishes `LY=0` / `STAT=$85`, and keeps the raster phase of the boot ROM's LCD enable; reset-facing boot publication is opt-in through `CustomBoot` so Mooneye-style boot-HWIO probes are not forced onto the `poweron_*` table.
- [inference] During the first DMG-family reset-facing `CustomBoot` CPU bus probes, `gbmicrotest` exposes a narrower boot-facing publication table before the general first-frame `FF44` lag: CPU MMIO reads see `LY=0` through delay `119`, `LY=1` through delay `233`, and `LY=2` from delay `234`; this is a CPU-bus readback overlay only, not a change to the internal synthetic raster or the verified direct-boot `LY=153` snapshot. `RealBoot` and `SkipBoot` do not need it: their live raster publishes the same values.
- [hardware fact] The `LYC==LY` flag should come from a continuous comparison between the live `LY` and `LYC` values, not from a once-per-line event cache.
- [hardware fact] Writing `LYC` should immediately reevaluate the live coincidence state rather than waiting for the next scanline boundary.
- [inference] For a from-scratch implementation, do not treat LCD-off readback as "retain the last active-LCD coincidence result". While the LCD is disabled, the external `LY` / `STAT` contract should follow the LCD-off readback rules explicitly instead of pretending the active raster comparison is still live.
- [hardware fact] Coincidence should remain possible during VBlank as well as during visible scanlines.
- [hardware fact] The PPU should not model `LYC` as "schedule a future interrupt when LY reaches this line"; it is a live comparison input to `STAT`.

## STAT interrupt-line baseline

- The PPU should keep an explicit internal `stat_irq_line` or equivalent signal distinct from the visible `STAT` byte readback.
- That internal line should be computed as the OR of the enabled live sources:
  - `stat_mode0_enable && mode == 0`
  - `stat_mode1_enable && mode == 1`
  - `stat_mode2_enable`, for a short pulse when Mode `2` starts and not for the whole OAM scan
  - `stat_lyc_enable && ly == lyc`
- [inference] The Mode `2` source is a pulse. It rises before the line and is over by the third dot. A `STAT` or `LYC` write during the rest of the OAM scan therefore finds the line low, and a coincidence that it enables makes a new request (Gambatte `late_ff41_enable_after_m2int*`, `late_ff45_enable_after_m2int*`).
- [inference] Sources that meet at a line start do not always overlap, so the line can be high on both sides of dot `0` and still request an interrupt. `LYC` of line `143` ends before Mode `1` starts (Gambatte `lycint143_m1irq_2`), and Mode `0` ends before the `LYC` match of the new line starts (`ff41_disable_3`). Mode `0` and Mode `2` do reach Mode `1`.
- The Mode `2` STAT path should be modeled carefully around the line-`144` VBlank-entry boundary instead of being flattened into a coarse "Mode 2 stays active through all of VBlank" rule.
- LCD STAT interrupt requests should be emitted only on a rising edge of that internal line, not merely because one contributing condition is true.
- STAT blocking should be preserved: if one enabled source keeps the internal line high while another source becomes true, no new LCD STAT interrupt should be requested until the line first drops low and rises again.
- Mode `3` must not be treated as a direct STAT interrupt source.

## STAT scheduling and interrupt baseline

- `STAT` mode changes should come directly from the real PPU dot scheduler rather than from a post-hoc per-scanline summary.
- Entry into Mode `2`, Mode `3`, Mode `0`, and Mode `1` should become visible to `STAT` at the real dot where the PPU scheduler changes mode.
- Because Mode `3` is variable-length, the exact Mode `3 -> 0` transition point must propagate to the `STAT` line and LCD interrupt timing without being quantized to a fixed scanline template.
- Keep room for the internal LCD STAT interrupt line to lead the readable `STAT.mode` bits by a few T-cycles on DMG-family hardware. Current oracle-backed closure in this repo requires the Mode `0` STAT source to be able to rise up to `4` dots before ordinary HBlank becomes visible through `STAT` readback and before VRAM bus release, but that pretrigger is not universal across the first frame after an LCD re-enable.
- Keep the same distinction for Mode `2` at LCD restart, Mode `0` edges, ordinary line starts, LYC edges, Mode `1` VBlank entry, and the DMG line `143 -> 144` seam: a pretriggered or edge-aligned LCD STAT request may be aggregated in the same T-cycle and wake the CPU, but a CPU instruction reading `IF` earlier in that T-cycle must still see the previously aggregated `IF` value rather than the PPU's unaggregated pending bit.
- [inference] The readable PPU mode and the mode source that feeds the internal STAT IRQ line may need separate DMG-family publication rules at LCD restart and SCX-dependent HBlank seams; do not force one helper to answer both questions if ROM tests distinguish readback, bus release, CPU wake, and same-cycle `IF` visibility.
- [inference] For non-extended Mode `3 -> 0` seams, the exact-boundary CPU-visible `STAT.mode = HBlank` override is a Mode `0` IRQ-publication seam, not a universal readback rule; nonzero-`SCX` Mode `2`-only probes at the same internal Mode `0` start dot can still see published Drawing on the CPU bus, while `SCX=0` keeps the exact-boundary HBlank publication used by Mooneye.
- [inference] CPU-visible `STAT.mode` lags the internal Mode `3 -> 0` boundary by one dot for every `SCX` and at both CPU speeds. AGE `stat-mode*` and DocBoy `double_speed_ppu_d*` agree on it, so no `SCX`-specific readback linger is needed.
- [hardware fact] On CGB the first dot of line `0` after VBlank still reads Mode `1`, except at normal speed up to CPU-CGB-C, which reads Mode `0` as on every other line (AGE `stat-mode`).
- [inference] At double speed a CPU M-cycle lasts two dots, and the CPU-relative edges move with it: an LCD enable takes effect one dot later than at normal speed, an HBlank VRAM DMA block starts one dot earlier, and STAT and VBlank requests reach `IF` one dot earlier. AGE `stat-mode*-ds` and `stat-int`, DocBoy `double_speed_*`, and Mealybug `hdma_timing-C` pin these together; changing one of them alone breaks another suite.
- [inference] Sprite-extended Mode `3` lines publish CPU-visible `STAT.mode` through the same one-dot readback lag and the same Mode `0` boundary override as non-sprite lines; once the per-sprite penalty above lands the internal Mode `3 -> 0` boundary on the hardware-true dot, no per-layout early-publication aperture is needed. The earlier model carried per-sprite-layout publication tables (saturated ten-OBJ step-8 tails, single-sprite tail apertures) to compensate an under-counted penalty; those are removed.
- [inference] During the first frame after LCD re-enable, current `gbmicrotest` closure requires suppressing the ordinary Mode `0` pretrigger until VBlank, while still allowing specific Mode `0` IRQ-source edges once the restart model reaches the explicit HBlank restore point.
- [inference] On the first line after LCD re-enable, the DMG-family Mode `0` STAT request rises one dot after the internal HBlank boundary, at dot `253 + (SCX&7)` without a window or sprites. Halted and running CPUs see different `SCX` groups there only because they sample the same request at different points of the M-cycle, as the `gbmicrotest` HALT and non-HALT HBlank cases show; do not add a separate HALT aperture.
- [inference] The DMG-family Mode `0` STAT request leads the visible HBlank boundary by two dots for every `SCX`. On the fixed CPU M-cycle grid this gives the `SCX&7` groups `0..=2`, `3..=6`, and `7` at instruction boundaries and `0`, `1..=4`, and `5..=7` at the earlier `HALT` sample, which matches `hblank_ly_scx_timing-GS`, `hblank_ly_scx_timing_nops`, and SameBoy without per-`SCX` tables. A CPU write to `IF` on the request dot wins over the request. The CGB-family STAT source rises on the internal HBlank boundary on every line and frame, and reaches `IF` two dots later at normal speed. Because CGB CPUs sample at the end of the M-cycle whether they run or halt, both see the groups `0..=2`, `3..=6`, and `7`, as `hblank_ly_scx_timing-C` and DocBoy `stat_interrupt_halted_scx*` expect, and a same-cycle `IF` read sees the request (`hblank_if_timing_scx2`).
- [inference] CGB-family VBlank and STAT interrupts reach `IF` two dots after the PPU event at normal speed and one dot after it at double speed. An even number of speed switches can leave the LCD one or three dots off its usual place on the CPU M-cycle grid, and only then does the second dot show: the Gambatte `lcd_offset`, `speedchange`, and `*_lcdoffset*` rows measure it. Without any delay, Mode `2` handlers start one M-cycle early and 26 CGB Mealybug images break. Keep it as one shared delay, not as per-source dot offsets.
- [inference] While a CGB-family request is on its way, the CPU can still lose it. A dispatch that commits its vector drops every request of its source whose event has already happened (Gambatte `late_retrigger_*`). A CPU write to `IF` only drops the ones that arrive until the next dot (`m2int_m2irq_ifw_2`, `m2int_m0irq_scx3_ifw_*`). The `LYC` edges have the same delay, on dot `0` of a line and on line `153` for `LYC=0`. `cgb-acid-hell` needs it together with the sprite alignment below: a wrong sprite stall of four dots hides a `LYC` handler that starts one M-cycle early. `daid/ppu_scanline_bgp.gb` synchronizes on the line `153` `LYC=0` interrupt and needs it there; an earlier palette-write model hid that M-cycle.
- [inference] On the CGB family, `FF44` advances to the next line two dots before the raster wrap, on VBlank lines and in the blank frame after an LCD enable too, and reads `0` from dot `5` of line `153`. Normal-speed reads cannot see that lead; double-speed reads can (DocBoy `double_speed_ppu_d1_ly`, `ly_bug_d1`). The raster phase of an LCD enable is the only CGB-family phase, so the Mode `0` edge does not change after the blank frame.
- [inference] A window start or an object fetch that stalls the last pixel of a line does not move the Mode `0` STAT request: it follows the last but one pixel by the usual two dots, while the readable mode and bus release wait for the last pixel. Gambatte `window/m2int_wxA6_m0irq_*` and `m2int_wxA6_m0irq2_*` pin it.
- [inference] The CGB-family Mode `2` STAT source leads the line by two dots at both speeds, line `143 -> 144` in native CGB mode included. Four dots, the DMG-family value, look the same to a handler, but a `STAT` write four dots before the line must still come before the rise (Gambatte `m2enable/late_enable_m0disable_1`, `m1/lyc143_late_m2enable_lycdisable_1`).
- [inference] DMG Mode `2` STAT has the same kind of split at ordinary OAM starts: the internal source rises at the four-dot pretrigger before the next visible line and same-cycle `IF` reads hide that fresh STAT bit, while the extra HALT wake deferral applies on every frame that keeps the raster phase of an LCD enable, boot ROM enable included, so Mooneye-style Mode `2` probes keep their observed counts.
- [inference] One frame is exactly `17556` M-cycles, so the DMG-family phase set by an `LCDC.7` enable cannot change at VBlank. The Mode `0` STAT request, `LY` advance, and published `STAT` and OAM modes therefore keep the first-frame timing until the LCD turns off; SameBoy shows the same timing on frames `1..=3` after the enable.
- [inference] At the line `143 -> 144` boundary, DMG Mode `2` STAT is a STAT-only source at the final HBlank pretrigger dot, not a real OAM scan on line `144`; do not let it lock OAM, select sprites, or change readable `STAT.mode` away from VBlank once line `144` begins.
- [inference] That source stays high until line `144` begins, so it covers an `LYC` source that ends there.
- [inference] The same DMG line `143 -> 144` STAT-only pretrigger still publishes the LCD STAT `IF` edge early enough for gbmicrotest line-`144` probes, but if VBlank is enabled in `IE` the CPU's interrupt service decision is held until line `144` dot `0` so the dedicated VBlank request wins normal priority over LCD STAT.
- [inference] CGB-family DMG-software mode has its own line `143 -> 144` Mode `2` STAT-only source at the final HBlank pretrigger dot, one M-cycle ahead of the VBlank request; keep it separate from the DMG VBlank-priority interrupt-service deferral so Mooneye `misc/ppu/vblank_stat_intr-C.gb` can observe LCD STAT before the dedicated VBlank request. A CPU with both interrupts enabled still runs the VBlank handler first, because VBlank arrives before the dispatch reads its vector, see `CPU.md` (mealybug `m2_win_en_toggle` on CGB-C/D).
- [inference] DMG line `153` `LYC=0` STAT has a narrower STAT-only pretrigger: it may request LCD STAT at dot `8` so a running CPU can take the interrupt before the next `DI`, but readable coincidence remains low until dot `12` and a same-dot CPU write that changes `LYC`/`STAT` cancels the unaggregated request; the internal STAT line must stay asserted from the pretrigger through the visible coincidence seam so dot `12` does not generate a second LCD STAT edge.
- [inference] CGB line `153` keeps `LYC=153` as the ordinary line-start edge and uses dot `8` for the `LYC=0` edge; the DMG-only dot-`8` pretrigger/dot-`12` readable split does not apply.
- [inference] On the DMG-family first visible line after the line `153 -> 0` VBlank wrap, CPU-visible `STAT.mode` shows Mode `2` four dots late while the internal raster/bus owner still uses the ordinary line-`0` mode schedule. The CGB family has no such delay: every line shows Mode `2` from dot `1` at normal speed.
- [inference] At double speed Modes `2` and `3` show on their first dot. Line `144` still reads Mode `0` on dots `0` and `1`, or only on dot `0` at double speed (Gambatte `offset*_lyc99int_m2stat_count_*`, `offset1_lyc99int_m3stat_count_ds_2`, `offset*_lyc8fint_m1stat_*`).
- [inference] The DMG `CustomBoot` reset-facing lane also needs a first-frame hidden STAT IRQ phase: visible `LY=0` / `STAT=$85` still begins on the shared machine timeline, but the Mode `0` IRQ source for startup HBlank should use the boot-phase seam rather than the ordinary pretrigger, including the observed `SCX&7` boundary exceptions.
- [inference] The DMG-family boot-facing publication overlay keeps its own CPU-visible `STAT` and bus-access table for the early `poweron_*` probes in `CustomBoot`; the live raster after a `RealBoot` or `SkipBoot` handoff gives the same values: readable `STAT` reports `$85` for delays `0..=5`, `$84` at `6`, `$86` for `7..=26`, `$87` for `27..=69`, `$84` for `70..=119`, `$80` at `120`, `$82` for `121..=140`, `$83` for `141..=183`, `$80` for `184..=234`, and `$82` at `235`; OAM is CPU-blocked at delays `6..=69`, `120..=183`, and `234..=235`, while VRAM is CPU-blocked at `26..=69` and `140..=183`. Keep this as a boot-gated CPU-bus publication rule instead of reusing ordinary Mode `0` / Mode `2` / Mode `3` helpers.
- [inference] The DMG-family `RealBoot` handoff at `FF50` does not touch the PPU: the raster phase of the boot ROM's LCD enable continues into the cartridge, and `SkipBoot` seeds the same phase. The Mode `0` and Mode `2` STAT interrupts, `HALT` wake, `LY`, and `STAT` then match SameBoy from the handoff on.
- Entering VBlank at `LY = 144` should be able to request both the dedicated VBlank interrupt and the LCD STAT interrupt for Mode `1` independently when the corresponding `STAT` enable is set.
- [inference] On DMG-family hardware, the dedicated VBlank request at line `144` is also hidden from same-cycle CPU `IF` reads until aggregation completes, which lets a boundary `IF` probe observe a pending STAT bit without also seeing the just-raised VBlank bit in that same T-cycle.
- The same live mode state that feeds `STAT` must also feed VRAM/OAM accessibility decisions so software polling `STAT` sees the same timing the bus uses for blocking.
- [inference] CGB-family VRAM and OAM windows start from the mode one dot behind the raster and add a few fixed offsets, which AGE `vram-read`, `oam-read`, and `oam-write` pin at both CPU speeds. Gambatte `vram_m3` and `oam_access` add the dots that a CPU only reaches after a speed switch has shifted the LCD phase:
  - At normal speed the CPU loses VRAM two dots after Mode `3` starts, for reads and writes. At double speed it has no such extra time.
  - At double speed OAM writes lock on the last dot of every line whose next line scans OAM, line `153` included and line `143` excluded.
  - On line `0` after an LCD enable, which has no OAM scan, OAM writes lock one dot before OAM reads.
  - CPU-CGB-E OAM reads also lock on the last dot of the line at double speed (Gambatte `preread_ds_lcdoffset1_2`), and at normal speed they unlock one dot later after Mode `3`. CPU-CGB-B and CPU-CGB-C reads follow the line and mode edges. CPU-CGB-D and AGB have no oracle and use the CPU-CGB-E window.
- [inference] CGB palette data locks one dot after VRAM, for reads and writes: on dot `84` at normal speed and on dot `82` at double speed. Gambatte `cgbpal_m3/cgbpal_read_m3start_*` and `cgbpal_write_m3start_*` pin both. After Mode `3` it unlocks later than VRAM, again for reads and writes: four dots later at normal speed and two dots later at double speed, which is four T-cycles of the CPU clock at either speed. The `cgbpal_m3end_*` rows, with `SCX & 7` at `0`, `2`, `3`, and `5`, pin the exact dot at both speeds. They were measured on CPU-CGB-C; the other revisions are assumed to match.
- On the shared scheduler, the PPU dot tick should happen before current-cycle bus arbitration and interrupt aggregation so `STAT`, LCD IRQ requests, `LY`, and VRAM/OAM restrictions remain coherent for that T-cycle.
- CPU MMIO side effects that commit after the earlier PPU dot tick of a T-cycle should still reach the owning PPU state before same-cycle interrupt aggregation.

## STAT write quirk baseline

- On DMG-family hardware, writing `STAT` during selected Mode `0`, Mode `1`, Mode `2`, or `LYC==LY` windows should support the documented spurious LCD STAT interrupt behavior.
- That quirk should be modeled as a temporary elevation-equivalent effect on the internal STAT interrupt line rather than as "every write to `STAT` requests an interrupt."
- [inference] The write-quirk timing has its own DMG line/dot windows and must not reuse `current_access_mode()` directly: ordinary HBlank writes start at the visible HBlank dot plus `4`, ordinary OAM writes only use the line-start dot, on line `0` as on every other line: a write four dots into line `0` requests nothing (Gambatte `m1irq_late_enable_3`).
- [inference] The DMG write quirk is not limited to writes that clear all STAT enables in VBlank or live coincidence windows; a nonzero write during a quirk-active VBlank window can still request LCD STAT. The pulse does not suppress the line-`153` `LYC=0` source: daid `ppu_scanline_bgp` writes `STAT` once in VBlank and needs that interrupt on line `153` of every frame.
- [inference] Nonzero writes that merely arm a future STAT source must not reuse the zero-write OAM/HBlank/restart quirk windows; otherwise an early LCD-restart `STAT=$40` setup write leaves IF STAT pending before the intended line-`1` LYC edge.
- A write that merely arms a source whose raw condition is already active should update the internal line level without synthesizing an immediate ordinary-source request; the next request still requires a later low-to-high edge, which keeps mid-Mode-`2` arming from preempting the next real OAM edge.
- The quirk must not trigger from a Mode `3` write path merely because `STAT` was written.
- Future GBC-in-DMG-mode support must keep this quirk model-gated rather than inheriting the DMG behavior accidentally.

## STAT and LYC writes at a source edge

A CPU write can land on the dot on which a source starts or ends. The order of the two decides if there is a request. The Gambatte `m0enable`, `m1`, `m2enable`, `lycEnable`, and `miscmstatirq` ROMs pin these cases; the dots below fit those ROMs and are not hardware measurements.

- [inference] On the DMG family the write comes before the edges of its own dot. The PPU withdraws the request that the dot raised, applies the write quirk, checks the new enables against the sources of the previous dot, and then against those of the current one. A write that replaces an old source with one that starts on that dot therefore leaves a gap and requests an interrupt.
- [inference] On the CGB family at normal speed, the old enables stay in force until the next dot. A handover between two active sources leaves no gap, and a source that is switched off on its rising dot still requests its interrupt. Mode `1` and Mode `2` are the exception and lose it. New mode enables apply at once, and a new `LYC` enable waits for the next dot, unless the coincidence ends before it (`late_ff41_enable_lcdoffset1_1`, `lyc153_late_ff41_enable_lcdoffset1_1`). A source that rises on that next dot is a new edge if only an old enable held the line until then (`lycdisable_ff41_scx1_1`).
- [inference] At double speed a write falls between two dots and applies at once.
- [inference] At normal speed the CGB-family Mode `1` source covers dot `0` of line `0`. At double speed the Mode `0` source is already over on the last dot of the line.
- [inference] On the CGB family the STAT line keeps an old coincidence for three dots after an `LYC` write ends it, or one at double speed. At normal speed a write on dot `0` that makes the new line match continues the coincidence of the old one (`ff45_enable_weirdpoint_lcdoffset1_2`). At normal speed a request that an `LYC` write causes reaches `IF` four dots after the write.
- [inference] Switching the LCD off on the dot of a STAT edge cancels it, and the retained coincidence is the one from before the edge (Gambatte `ff40_disable_1`). While the LCD is off, a `STAT` write that enables `LYC` with a retained coincidence requests an interrupt on every model, and the DMG write quirk also sees that coincidence (`lcdoff_lycirqen_*`).

## LCD re-enable and raster restart baseline

- Re-enabling the LCD should enter one explicit, reproducible raster-start state rather than resuming from an ambiguous saved dot or half-finished scanline.
- The implementation should keep one source of truth for the initial scanline, dot, mode, and related scheduler state used after `LCDC.7: 0 -> 1`.
- [inference] On DMG-family LCD restart, CPU-bus `STAT.2` readback on restart line `1` keeps the `LYC==LY` flag suppressed for the first four dots even though the internal coincidence source is already true; keep this as a readback visibility seam rather than moving the internal `LYC` comparison.
- [inference] An LCD enable enters line `0` at dot `6`, and that line is two dots shorter at its end. It has no OAM scan and reads as Mode `0` until dot `80`; from there Mode `3` starts and ends on the same dots as on every other line, including window and sprite penalties. AGE `stat-mode*` pins this.
- If the chosen DMG-family model exposes a short initial Mode `0` readback window immediately after LCD re-enable, keep that window explicit and tested rather than scattering it across special-case guards.
- [inference] That initial Mode `0` readback window after LCD re-enable should not automatically feed the ordinary Mode `0` STAT IRQ source; current `gbmicrotest` closure treats the first-line Mode `0` IRQ edge as a separate restore-dot event whose offset is grouped from the low three `SCX` bits.
- Re-enabling LCD should restart the PPU timing state through the real scheduler path and rebuild live coincidence plus internal STAT-line state from that raster restart instead of reusing stale disabled-state values.
- The first-full-frame blank period should be counted from that re-enabled raster start, not from the earlier disable event.
- The implementation should also keep one explicit, tested policy for how `LY` behaves while the LCD is disabled and how it re-enters the active raster model after re-enable.

## LCD pipeline reset baseline

- Disabling the LCD should explicitly invalidate or reset in-flight pixel-pipeline state rather than freezing and later resuming a half-consumed scanline.
- That reset should cover at least BG FIFO state, OBJ FIFO state, background/window fetcher state, object-fetch state, window latch/counter state, and any in-progress pixel-mixing state.
- Resetting the LCD pipeline on `LCDC.7` transitions must not discard interrupt requests that were already raised earlier in the same shared T-cycle; those requests belong to the later scheduler interrupt-aggregation step, not to the in-flight raster pipeline state.
- Re-enabling the LCD should start pixel production from a clean pipeline state compatible with the chosen raster-start state.
- Do not resume fetchers or FIFOs from the last active-LCD dot before disable; that would contradict the hardware-facing model of the PPU being off and then starting a new draw again.

## Sprite pipeline baseline

- DMG sprites must be integrated into the real Mode 3 pixel pipeline rather than rendered by a scanline-level compositor layered over a finished background image.
- The PPU should keep separate BG FIFO and OBJ FIFO state and perform BG/OBJ mixing when pixels are popped for LCD output, not after the background has already been rendered.
- Sprite presence must be able to lengthen Mode 3 through real fetch pauses and object-fetch work rather than through a fixed per-scanline sprite surcharge.

## Sprite representation baseline

- OAM contains `40` sprite entries of `4` bytes each: `Y`, `X`, tile index, and attributes.
- Sprite coordinates should be interpreted using the hardware offsets `screen_y = oam_y - 16` and `screen_x = oam_x - 8`.
- A sprite with `Y = 0` or `Y >= 160` should be treated as vertically hidden.
- A sprite with `X = 0` or `X >= 168` should be treated as horizontally off-screen.
- In `8x16` mode, bit `0` of the tile index should always be ignored so the upper tile is even-aligned and the lower tile is the following odd tile.
- Per-sprite attributes should explicitly include at least BG-over-OBJ priority, X flip, Y flip, DMG palette selection `OBP0` or `OBP1`, and the CGB-only OBJ tile VRAM bank plus OBJ palette index sideband.

## Mode 2 sprite-selection baseline

- Mode 2 should select candidate sprites for the current scanline using only the current `LY`, the sprite `Y` coordinate, and the live global size selected by `LCDC.2`.
- [hardware fact] Each OAM entry is compared with the `LCDC.2` of its own dot, and a write that commits on that T-cycle already counts. On that dot the CGB family sees both the old and the new value, so either of them being `8x16` selects the tall height. Gambatte `sprites/late_sizechange*` pins sprites `0`, `1`, `2`, and `39`.
- Sprite selection should ignore `X`; horizontally off-screen sprites still count toward the per-line selection limit if they match vertically.
- The selection order should be OAM order from `FE00` upward, stopping once `10` matching sprites have been collected.
- The selected-sprite list for the line should preserve OAM discovery order for later priority and timing work.
- [hardware fact] OAM DMA hides OAM from Mode `2` on every model, from the T-cycle that moves its first byte until the last byte's M-cycle ends. Gambatte `oamdma/late_sp*` pins both edges for sprites `0`, `1`, `2`, and `39` at normal and double speed.
- During active OAM DMA, blocked Mode `2` OAM reads should reuse the last word the PPU read from OAM instead of inventing fresh scan-time coordinates or force-clearing selection. `ashiepaws/strikethrough` depends on that reuse.
- [hardware fact] While OAM DMA is active, a CPU `STAT` read shows Mode `0` where it would show Mode `2`. Mode `3` still reads as `3`, and the Mode `2` STAT interrupt does not change (DocBoy `dma_during_*_check_stat_*`).
- While `HALT` holds an OAM DMA on the MGB, Mode `2` and Mode `3` read the held word instead; see `docs/hardware/DMA.md`.
- [inference] A Mode `3` tile/attribute read replaces that retained word. Gambatte `oamdma/late_sp39y_2` and `late_sp39y_ds_2` start the transfer after sprite `39` was scanned and expect the blocked lines to select nothing, which only holds when the later fetch of that sprite, or the DMA byte it sees, overwrites its `Y/X`.

## DMG OBJ priority baseline

- Keep selection priority and drawing priority conceptually separate.
- On DMG, selection priority is OAM traversal order under the hard `10`-sprite-per-line limit.
- On DMG, drawing priority between overlapping non-transparent OBJ pixels should prefer the smaller `X` coordinate.
- If overlapping OBJ pixels have the same `X`, drawing priority should prefer the earlier OAM entry.
- Do not reuse CGB's OBJ-priority policy for DMG OBJ/OBJ conflicts.

## CGB OBJ priority baseline

- Keep object selection, OBJ/OBJ drawing priority, and final BG/OBJ composition separate in CGB-family rendering too.
- In native CGB mode, the boot-latched OBJ drawing priority mode prefers the earlier OAM entry for overlapping non-transparent OBJ pixels.
- In CGB compatibility mode, the boot-latched OBJ drawing priority mode prefers the smaller `X` coordinate, with OAM order only breaking same-`X` ties, but this does not enable DMG-family silicon quirks such as OAM corruption.
- Runtime `OPRI` writes update the MMIO latch/readback only in ordinary Phase 10 behavior; the boot-latched visual priority mode remains stable unless a future hardware-backed test proves a live visual switch.

## OBJ transparency and BG/OBJ mixing baseline

- OBJ color index `0` must always be treated as transparent.
- The object FIFO should support transparent filler pixels of minimal priority so partially available object runs do not accidentally block the background.
- Transparent OBJ pixels must not be treated as visible white output; transparency is a property of the object color index before DMG palette mapping.
- The PPU should resolve OBJ/OBJ priority first, producing one winning object pixel candidate, and only then apply the BG-versus-OBJ rule using that winning pixel's attributes.
- The OBJ BG-over-OBJ attribute must not influence which sprite wins an OBJ/OBJ overlap.
- A higher-priority OBJ may therefore hide a lower-priority OBJ even if the winning OBJ later stays behind a nonzero BG pixel.
- BG/OBJ mixing should be decided per popped pixel using the live BG pixel, the winning OBJ pixel, `LCDC.0`, `LCDC.1`, and the OBJ priority attribute.
- In DMG mode with `LCDC.0 = 0`, BG and window output should be forced to white while OBJ output can still remain visible when `LCDC.1 = 1`.
- In DMG mode with `LCDC.0 = 0`, visible transfer dots should still consume the BG/window FIFO and advance the same `Mode 3` pipeline timing; only the presented BG/window color is forced to white.
- In DMG mode, `LCDC.0` BG/window gating during pixel output should follow the live visible register copy even after the first visible pixel; this bit does not share the later-pixel delayed-copy rule used by `LCDC.1` OBJ enable.
- In CGB-family rendering, `LCDC.0` must not force BG/window pixels to white or suppress window activation; it is a BG/window master priority bit for OBJ composition, so BG/window pixels remain visible whenever no eligible OBJ wins the final mix.
- A BG pixel of color `0` should not block an eligible OBJ pixel as if the BG were opaque.

## Object fetch and stall baseline

- [hardware fact] Mode 3 should include an explicit object-fetch path instead of treating sprite timing as a scalar penalty.
- [hardware fact] Object fetch should be able to wait for the BG fetcher to reach the relevant point before the sprite data is incorporated into the object FIFO.
- [hardware fact] On an object match the fetch first stalls while the BG fetcher has not yet reached the point where its fetched slice is ready (`TileDataHigh` second dot or later) or the BG FIFO is empty; each stall dot advances the BG fetcher. Once that alignment is satisfied the sprite is fetched in a fixed `6`-dot sequence (`Startup`, `TileDataLow`, `TileDataHigh`, two dots each) with the object-row overlay applied on the final dot. There is no separate object `Push` stage.
- [hardware fact] The alignment stall is paid once per BG tile reached by the fetcher, not once per sprite: the first object that matches inside a given `8`-pixel BG tile pays the alignment cost and later objects matching the same tile pay only the `6`-dot fetch. The per-tile key uses the fetcher pixel including the `SCX` fine-scroll discard.
- [hardware fact] Single-sprite Mode 3 cost by BG-fetcher alignment phase `0..7` at the match is `11/10/9/8/7/6/6/6` dots (`6` fixed plus `max(0, 5 - phase)` alignment), where the phase is shifted by the `SCX & 7` fine-scroll discard. A sprite at `X = 0` always pays the full `11` because rendering and the `SCX` discard cannot start while an `X = 0` object is pending.
- [inference] Hidden-lane and visible-lane fetches use the same discard-shifted alignment phase on the DMG and CGB families. AGE `stat-mode-sprites` ships one expected table for DMG-CPU C and CPU CGB B, C, and E.
- [hardware fact] A sprite whose effective match position is `X >= 168` never matches and adds no Mode 3 cost; there is no separate offscreen-right penalty adjustment.
- [hardware fact] Sprite fetch work should be able to stall pixel output and lengthen Mode 3 on the shared dot timeline.
- [inference] Mode `3` should expose one explicit per-dot arbitration boundary for "BG may serve this dot" versus "OBJ may start on this dot", and that arbitration should stay shared between output-side BG service and push-side BG/window/OBJ handoff paths instead of being rebuilt by separate ad hoc checks.
- [inference] If startup, left-edge, or hidden-dot behavior needs finer closure, keep transfer-lane ownership, transfer readiness, startup window, and effective BG FIFO occupancy as separate explicit state instead of recovering them from raw `line_dot` or generic FIFO length checks.
- [inference] Keep cached background slices explicit across `Push -> fill -> FIFO` so localized live-write timing can stay narrow and testable.
- [inference] Keep the current transfer-dot execution result explicit enough to answer whether the dot consumed discard, hidden transfer, visible transfer, or a stalled startup/OBJ boundary.
- Detailed repo-local closure for startup, cached-slice live writes, strict push behavior, and left-edge arbitration lives in [PPU-REIMPLEMENTATION.md](./PPU-REIMPLEMENTATION.md).
- [hardware fact] The `SCX & 7 > 0` together with `X = 0` case is covered by the alignment model above: the `X = 0` object blocks rendering and the `SCX` discard until its fetch completes, so it pays the full alignment stall regardless of `SCX & 7`. This is no longer a separately approximated penalty.
- [inference] Avoid reducing sprite timing to "add N dots per sprite" without internal fetcher state.
- [inference] BG/window/object fetch helpers should consume `VramBusView` / `OamBusView`-style domain clients rather than unrelated `&[u8]` slices.
- [hardware fact] Late Mode `3` sprite metadata reads should come from live OAM rather than from a frozen Mode `2` metadata snapshot.
- [hardware fact] While OAM DMA runs, that late metadata path reads the OAM word that the DMA addresses instead of the nominal sprite metadata, on every model. `ashiepaws/strikethrough` depends on it.
- [inference] On the T-cycle in which the DMA moves a byte, the PPU still reads the old byte, because the source has to be read before OAM can be written. `ashiepaws/strikethrough` pins it on CGB, where the object read that draws the strike lands on that T-cycle and must not see the new attributes. SameBoy and DocBoy also return the old byte there, and keep it for longer; no ROM in the repo measures how long.

## Mid-frame toggle and size-change baseline

- `LCDC.1` should be observable by the sprite pipeline mid-frame, including during an in-flight object fetch.
- [hardware fact] On the DMG family, turning `LCDC.1` off during an object fetch aborts it: the line keeps only the alignment dots already spent, and the object draws nothing. [inference] The fetcher sees the write three T-cycles before the emulator commits it, the same lead as the `LCDC.5` window comparator, and turning the bit on has the same lead (Gambatte `sprites/sprite_late_enable_*`).
- [hardware fact] On CGB-family hardware, `LCDC.1` only hides OBJ pixels. Mode `3` still stops to fetch every selected sprite while the bit is clear, so its length does not change. Gambatte `oamdma/late_sp*_ds` and `sprites/late_disable_ds_1` measure it.
- CGB-family `GbCompatible` and experimental `CgbDmgExt` apply an `LCDC.1` clear from the second-to-last output dot on, like `LCDC.0`: the pixels output during the last two dots, stalls included, lose their OBJ pixel (Mealybug `m3_lcdc_obj_en_change` and `m3_lcdc_obj_en_change_variant`, CPU-CGB-C and CPU-CGB-D). [assumption] Those ROMs put one sprite on the line; the rule applies to any number of them. [assumption] A write that turns `LCDC.1` on only reaches the pixels still to be output; every ROM in the suites passes without a lead for it. Monochrome DMG still uses a single-left-sprite disable onset table, and native CGB uses neither.
- `LCDC.2` sprite size should be treated as live state, not as a once-per-frame configuration snapshot.
- CGB-family `GbCompatible` and experimental `CgbDmgExt` must route DMG-software `LCDC.2` 16-to-8 shrink writes through the same explicit active-write, pending-effect, and OBJ-output override machinery as DMG-family rendering, while selecting CGB-specific observed plane seams from the active write phase instead of the DMG-family residual table, including the `SCX=4`, `X=32`, raw-row `4..=7`, first-shrink visible-`X=4` seam that keeps the line-start 16-pixel low plane for the right-side OBJ fragment.
- In `8x16` mode, line selection and tile-row calculation should treat the sprite as two stacked tiles with even/odd tile pairing derived from the masked tile index.
- If a live `LCDC.2` size change shrinks a previously selected sprite so that the current scanline row falls outside the new height, keep that out-of-range case explicit instead of letting row arithmetic underflow.
- Keep a dedicated task for the visible DMG artifacts and leaks caused by changing `LCDC.2` mid-frame, especially during the lower half of an `8x16` sprite.

## Sprite edge-case baseline

- Vertically clipped sprites near the top and bottom of the screen should be modeled explicitly rather than rejected as fully invisible.
- Cases such as `Y = 2` and `Y = 154` should remain part of the test plan because they expose partial-row visibility differences between `8x8` and `8x16`.
- A sprite hidden by `X = 0` or `X >= 168` should remain capable of consuming one of the `10` Mode 2 sprite-selection slots if its `Y` matches the current scanline.

## Sprite and window integration baseline

- Sprite mixing must remain compatible with a BG/window pipeline in which window start clears the BG FIFO and resets the fetcher mid-line.
- Do not design sprites as a layer applied over a fully resolved BG image, because window activation can restart fetch state in the middle of the scanline.
- Keep window-specific glitches and `WX`/`WY` behavior in their own explicit pipeline/state model so sprite logic stays decoupled while remaining compatible with detailed window behavior.

## Window pipeline baseline

- The window must be part of the same Mode 3 fetcher/FIFO pipeline as BG and sprites; it must not be modeled as a second background compositor applied after the scanline has already been built.
- Window start is a temporal pipeline event in the middle of the scanline rather than a frame-level or scanline-level mode switch.
- When the window starts rendering, the BG FIFO should be cleared and the fetcher should restart from its initial fetch step.
- Treat the window trigger itself as one explicit activation dot before the restarted window fetcher begins advancing again.
- Window visibility must depend on the combined state of `LCDC.5`, the WY latch, and the runtime WX trigger rather than on a single late visibility flag.
- Window Y addressing must come from a dedicated internal window line counter rather than from naively using `LY - WY` at all times.

## Window coordinate baseline

- `WX` should be interpreted using the hardware `X + 7` convention rather than as a direct screen X coordinate.
- `WY` should be treated as the visible starting scanline for window activation, not as a generic continuously applied Y offset.
- The window should only be considered potentially visible when `WX` is within `0..=166` and `WY` is within `0..=143`.
- `WX = 0` and `WX = 166` should remain explicit edge-case paths because they have distinct DMG-visible glitches.

## Window activation baseline

- [hardware fact] Keep two distinct window-eligibility states explicit: a frame-scoped `WY` latch and the line-local runtime `WX` trigger.
- [inference] The frame-scoped `WY` latch compares `WY` with the current line on every dot up to line dot `450`, and with the next line on dot `454`. The match needs `LCDC.5 = 1`, and one matching dot is enough for the rest of the frame, in Mode `2`, Mode `3`, or HBlank. The next-line comparison does not run on line `143`. Line `0` reloads the latch instead of adding to it: on dot `0` on the DMG family, on dot `2` on the CGB family. At normal speed the CGB family compares line `0` only from dot `6`, when it no longer sees the `WY` of the previous frame (`late_wy_lcdoffset1_1`). An LCD enable reloads the latch too. The Gambatte `window/late_wy_*` and `late_enable_*` rows and DocBoy `window_trigger_*` pin these dots.
- [inference] The window comparators see a CPU write before the scheduler commits it at the end of the M-cycle. `CpuCore::announced_write` reports the write from the first T-cycle of its M-cycle, and each comparator accepts it a fixed number of T-cycles before the commit: on DMG `3` for `LCDC.5`, `2` for `WX`, `1` for `WY`, and `2` for its last two comparisons of the line; on CGB `1` for `LCDC.5`, `WX`, and those last two comparisons at normal speed and `3` at double speed, while the other `WY` comparisons accept a write `2` dots after the commit at normal speed and `1` T-cycle before it at double speed. The rest of the PPU keeps the committed value.
- [hardware fact] Once that frame-scoped `WY` latch has become true, do not require `LY == WY` again on later scanlines for the window to remain eligible in the frame.
- [hardware fact] The WX condition should be evaluated during pixel production using the current render position of the pipeline.
- [hardware fact] For any given scanline, the window should start only when the frame-scoped `WY` latch is already active, the WX trigger point is reached, and `LCDC.5 = 1`.
- [inference] `LCDC.5` is live on every model, with no line-local latch: a write in Mode `2` already decides the current scanline. A `WX` match is recorded on its dot and the window starts on the next one. On the CGB family `LCDC.5` must be set on the match dot. On the DMG family setting it on the next dot is still in time, but one more background pixel goes out first.
- [inference] In native CGB mode, clearing `LCDC.5` during the six activation dots cancels the window: the background goes on with the pixels already in its FIFO, and Mode `3` keeps only the dots already lost. An object at that position delays the cancellation until its fetch ends. CGB hardware running DMG software finishes the first window tile instead (mealybug `m3_lcdc_win_en_change_multiple_wx`).
- [inference] A `WX` match while the window is already being fetched starts nothing.
- [inference] In DMG mode, `LCDC.0 = 0` blanks the window pixels but does not stop the window: it still activates, fetches, and lengthens Mode `3` when `LCDC.5 = 1` (AGE `stat-mode-window-dmgC`, DocBoy `pixel_transfer_timing_winon_bgoff`).

## Window tilemap and fetch baseline

- The window tilemap should be selected by `LCDC.6`, independent of the BG tilemap selection.
- Live `LCDC.6` and `LCDC.4` writes reach window slices through the fetch timeline described for the background, on every model and mode. No separate activation seam is needed.
- Window tile data addressing should follow `LCDC.4`, matching BG tile addressing rules while remaining separate from OBJ tile handling.
- The fetcher should have explicit BG and window fetch modes rather than reusing BG fetch implicitly through altered coordinates.
- Window tile X should derive from a window-local X counter, not from `SCX`.
- Window tile Y should derive from the internal window line counter, not from `LY + SCY`.
- BG-side `SCX` and `SCY` rereads per tile fetch should remain confined to BG coordinate logic and must not leak into window fetch coordinates.

## Window start-event baseline

- Starting the window should clear the BG FIFO.
- Starting the window should reset the fetcher to its initial fetch step rather than continuing from the current BG fetch phase.
- The window-start event should alter the remaining pixel sequence of the current scanline without replaying or recomputing the whole line.
- [inference] Activating the window costs six dots: the first window tile reaches the empty FIFO right after its fetch. `WX = 0` with `(SCX & 7) > 0` costs seven. AGE `stat-mode-window` pins both values on DMG and CGB.
- [inference] The `WX = 0 && (SCX & 7) == 3` terminal seam keeps CPU-visible `STAT.mode` in Mode `3` for the one-dot preterminal read used by `gbmicrotest` before publishing HBlank on the following probe. The one-dot readback lag now produces this directly: the preterminal read sees the prior dot's Drawing and the boundary override publishes HBlank only at the Mode `0` start dot, so the dedicated keep-drawing guard that the earlier per-layout publication model needed is no longer required.
- [inference] On DMG, clearing `LCDC.5` or changing `LCDC.6` affects a window tile only while its tile index is still unread on hardware. The fetcher here reads that index `4` dots early, so a write still reaches a tile whose index read became possible less than `4` dots before the write. A tile past that point keeps its index: after an `LCDC.5` clear, the background resumes on the next tile. DocBoy `change_win_map_wx15` to `wx22` and `window_bg_reprise_wx8` to `wx25` pin both rules. When an object fetch delays the index read, the dot in which the read became possible decides (mealybug `m3_lcdc_win_map_change`).
- [inference] On DMG, the background that resumes after the window takes its tile column from the LCD position, `(SCX + x + 1) >> 3` for resume pixel `x`, not from the tile where the background stopped. CGB-family models keep the saved background progress until an oracle covers them.
- [inference] An object cannot start its fetch while the window is being activated, and the alignment stall of an object over the window uses the window's own tile grid.
- [inference] `WX = 0` matches on any dot that drops a pixel at the first position left of the screen: the whole `SCX & 7` discard and the first position after it. A later `WX` write does not undo that match (Gambatte `window/on_screen/window_timing_wx_0`). The window starts there and discards `SCX & 7` columns, plus the dot that matched, from its own first tile. With `SCX & 7 = 7` the discard takes its seven dots but drops one column less. DocBoy `window_wx0_scx0` to `scx7` pin the first two window tiles at `9`, `7`, `6`, `5`, `4`, `3`, `2` and `2` visible pixels.
- [inference] The DMG fetcher checks `LCDC.5` again on each plane read. After a clear, the remaining plane reads of a window tile keep its index but take the background row, `LY + SCY`. DocBoy `window_turn_off_*` pins this rule.
- [inference] When a DMG `LCDC.5` clear lands before the first window tile index read, the background tile that follows shows twice: at once, and again in its own column (DocBoy `window_turn_off_*`).
- [inference] On CGB hardware running DMG software, an `LCDC.5` clear lets the window tile in flight finish when its index was ready at least `4` dots before, except for the first tile, which it drops (mealybug `m3_lcdc_win_en_change_multiple_wx`).

## Window line-counter baseline

- The PPU should keep an explicit internal window line counter.
- That counter should reset during VBlank.
- The counter should increment only on scanlines where the window actually begins rendering.
- If the same scanline starts the window more than once, advance the internal counter by the number of starts on that line rather than by a flat single step.
- Hiding the window mid-frame via `WX` manipulation or `LCDC.5` should be able to prevent the increment for affected lines.
- Do not define the window row globally as `LY - WY`; that shortcut is not valid for status bars and mid-frame show/hide behavior.

## Window mid-frame write and glitch baseline

- Writes to `WX`, `WY`, and `LCDC.5` during the frame must be visible to the live pipeline rather than deferred until the next frame.
- On DMG, before the first visible pixel of the scanline has been emitted, a low-`WX` (`WX < 8`) same-line retarget or re-enable should be allowed to see the current visible `WX` write rather than only the delayed previous-dot pipeline snapshot, so the previsible trigger can start from the matching hidden or previsible transfer dot.
- If the WY latch is already active for the current line and `LCDC.5` was active at line start but is cleared before the WX trigger point, the design should support the documented window-glitch pixel at the would-be window start.
- On DMG-family hardware (DMG, MGB, SGB; not CGB, including CGB running DMG software), once the WY comparison has matched with `LCDC.5` set during the current frame, every later BG push into an empty FIFO while `LCDC.5` is clear compares `WX` against the push position: on a match the fetcher pushes a single BG color-`0` pixel instead of the fetched row and pushes the row on the next dot, so the BG (not OBJ) layer shifts one pixel right. Mode `3` keeps its length (Gambatte `window/late_disable_spx10_wx0f_1`). Visible pixel `x` matches `WX = x + 7`; the first tile row is pushed at position `-(SCX & 7)` and matches `WX = 7 - (SCX & 7)`; positions past `WX = 167` alias to `WX = 0`. Because pushes land on tile boundaries this reproduces the documented `(WX & 7) == 7 - (SCX & 7)` condition. Clearing `LCDC.5` while the window's first tile is still being fetched suppresses the glitch for the rest of that line. Model reference: SameBoy issue #278; validation ROM: nitro2k01 `windesync-validate` (hardware capture).
- If `WX` changes after the window has already started on the line and the new trigger position is reached again, the documented bug should be representable as a low-priority color-`0` pixel pushed into the BG FIFO path. It only happens when the match falls on a window tile boundary.
- On CGB-family hardware running DMG software (`GbCompatible` or `CgbDmgExt`), live `WX` writes share the DMG-software MMIO contract but not the full DMG-silicon previsible retarget table: same-line normal restarts after an earlier window start are suppressed, cancel-only low-`WX` aborts preserve the line's window-start count, only tile-index-phase previsible `WX` reactivation can insert a raw color-`0` FIFO pixel, and later visible `WX` writes clear that pending previsible insertion instead of arming a second CGB raw-zero seam. The `WX=4`/`WX=5`/`WX=6` phase repaint remains a bounded CGB-family raw-pixel repaint that a later `WX` restore can cancel until the observed phase guard has passed; the `WX=4 -> WX=5` fixed-prefix case samples the current prefix once before repainting and degenerates to a no-op only when that pre-repaint prefix is already all color `3`. The `WX=4` case also exposes plane-source seams: phase `0` combines the current high plane with the delayed window high plane as low-plane data, phase `2` copies the current low plane into the high plane and cancels on the repaint start guard, and phase `6` repaints from delayed window pixels while retaining the trigger guard.
- If `LCDC.5` is disabled during Mode `3` and then re-enabled later on the same scanline, do not model that as a generic "resume window where it left off" path. Keep the same-line reactivation explicitly gated on a new not-yet-served `WX` trigger, and keep room for the documented DMG behavior where the window may restart on the next window row rather than on the interrupted row. On CGB-family hardware running DMG software, suppress a same-line `WX`-only retrigger while the fetcher is still windowed, but allow the `LCDC.5` re-enable path once the prior disable has actually aborted the fetcher back to background. The DocBoy-backed CGB-C/D `m3_lcdc_win_en_change_multiple_wx` fixture anchors the corrected seam for the real-hardware photos; the earlier manual legacy fixture encoded this artifact one row/dot too early. The bounded repaint artifacts do not increment the scanline's window-start count: fixed panel-shade repaints on early `WX=3,5,6,7,8,9,10` re-enables and later `WX=33..37` second-enable rows, sparse late-enable repaints for `WX=19..23`, selected second-abort resumes around `WX=21,22,23,28,29,30,31,33,36,37`, and full-tail repaints for `WX=47..49`.
- On DMG, same-line `LCDC.5` re-enable after a missed or aborted window start can expose narrow late-enable seams: allow explicit bounded retroactive repaint of only the affected visible window segment, keyed by the observed onset class, instead of recomputing the whole scanline or resuming the interrupted tile blindly.
- In the DMG low-`WX` disable/re-enable seam, treat the retained left-edge artifact as a full observed prefix span, not just as a tail extension past pixel `8`; when the observed prefix grows beyond `8` pixels, the retroactive repaint may need to repaint the whole retained prefix span.
- In the DMG low-`WX` live-`WX` restart seam, keep the onset-glitch repaint armed for boundary restarts even when there is no visible gap, because the first trigger pixel can still glitch.
- Model the DMG previsible-cancel override as a panel-white contract, not as a hardcoded raw BG color `0`: the override should emit whichever BG raw color maps to panel shade `0` under the current `BGP`.
- When repainting an already-emitted DMG onset-glitch dot, recompute full BG+OBJ mixing and refresh recent panel-dot history for that visible `x`; repainting only the background color is not sufficient once a behind-BG OBJ can become visible.
- When an active window fetch aborts back to background, retarget the in-flight fetch registers immediately onto the resumed BG tile; do not let stale window `tile_index` / `tile_low` / `tile_high` leak into the first resumed BG tile.
- These glitches should live in fetcher/FIFO/pipeline logic rather than as framebuffer post-processing rules.

## Window edge-case baseline

- `WX = 0` should be treated as a DMG-specific special case whose visible stutter depends on `SCX & 7`, not as a normal "starts at X = -7" case.
- [inference] On the DMG family, a `WX = 166` match takes effect on the following scanline: that line starts inside the window, with the second window column at the left edge, adds no window dots, and arms the next line again. The match arms the next line whatever `LCDC.5` holds. `LCDC.5` is sampled again on dot `4` of the next Mode `3`, and with the bit clear that line starts in the background. The match advances the window row when the window is enabled and not already being fetched, the start of the next line advances it again, and each `LCDC.5` rising edge while the match is pending costs one more row. The pending match also survives VBlank. On the CGB family, `WX = 166` starts the window on the last pixel of the current line, as any other `WX` does. The Gambatte `window/on_screen/wxA6_*` rows pin these rules.
- `WX = 0` and `WX = 166` should each have their own explicit tests and implementation paths.

## Window and sprite interaction baseline

- Window start should change the BG/window pixel stream before OBJ-versus-BG mixing for the final LCD pixel.
- Starting the window should not automatically clear the OBJ FIFO; the documented reset is on the BG-side FIFO path.
- Window glitches must be able to affect final sprite mixing because they alter the actual BG/window pixels consumed by the mixer.

## OAM corruption bug baseline

- The DMG-family OAM corruption bug should be modeled as hardware behavior tied to the live PPU/CPU/bus interaction, not as a short opcode blacklist or a generic "weird OAM write" exception.
- The affected hardware family should include at least `DMG0`, `DMG`, and `MGB`, while the architecture should stay ready to extend the same model to `SGB` and `SGB2`.
- Future `CGB`, `AGB`, `AGS`, and `GBP` support must not inherit this DMG-family bug automatically, even when running monochrome software.
- During Mode `2`, the PPU should expose the currently scanned OAM row as explicit state. That row is an `8`-byte slice, and Mode `2` should advance through the `20` rows at one row per `4` dots (`1` M-cycle as a descriptive grouping only).
- OAM corruption logic must therefore consume both the current live PPU mode and the current Mode `2` row instead of relying only on a coarse "OAM blocked" flag.
- The first OAM row, `FE00-FE07` (objects `0` and `1`), should remain immune to the ordinary patterns when it is the currently scanned row, because it has no previous row. Reads on rows `1`, `2`, `4`, and `16`, and the two row-`0` patterns below that use the CPU address, still change it.
- The scan still drives row `19` during its last four dots, although the bus already reports Mode `3`. Plain reads and writes corrupt that row like any other (DocBoy `oam_bug_ld_a_hl_round22` and `oam_bug_ld_hl_a_round22`).

## OAM corruption trigger baseline

- Two trigger families should remain distinct:
  - CPU-visible read or write attempts to OAM during Mode `2`, including reads from `FEA0-FEFF` on affected DMG-family hardware
  - `16`-bit increment/decrement activity whose address output lies in `FE00-FEFF`, because the IDU drives that value onto the address bus even without an ordinary memory read or write
- Do not model the bug as a fixed list of affected opcodes. The trigger source is the microarchitectural event: read, write, read plus `inc/dec`, or write plus `inc/dec`.
- The event model must be rich enough to cover ordinary OAM accesses, `inc rr` / `dec rr`, `[hli]` / `[hld]`, `push` / `pop`, `call` / `ret` / `rst`, interrupt service, and `PC` increments while executing from OAM.
- On rows `1` to `19`, the pattern must not depend on the exact byte address touched inside OAM, nor on the data value written by the CPU; it depends on the current Mode `2` row and the trigger class. The address matters only at the two ends of the scan: on row `0`, and in the four dots after the scan.

## OAM corruption pattern baseline

- Corruption should be reasoned about in `16`-bit OAM words, not as independent byte noise.
- A write-triggered corruption on the current row, except for row `0`, should:
  - replace the first word of the current row with `((a ^ c) & (b ^ c)) ^ c`
  - copy the last three words of the previous row into the last three words of the current row
- In that write pattern, `a` is the current row's first word before corruption, `b` is the previous row's first word, and `c` is the previous row's third word.
- A read-triggered corruption should keep its own first-word formula, `b | (a & c)`, while preserving the same "copy the previous row's last three words" structure.
- On every row but `0`, a read first replaces the first word of the previous row and then copies the whole previous row over the current one. Which other rows take part depends on the current row. In the formulas below, `p` is the previous row's first word, `p1` and `p2` its second and third words, `c` the current row's first word, `t` and `t1` the first and second words two rows back, and `f` the first word four rows back:
  - Odd rows: `p | (c & p2)`, and no other row changes. This is the Pan Docs read formula plus its mirror into the previous row.
  - Rows `2`, `6`, `10`, `14`, and `18`: `(p & (t | c | p2)) | (t & c & p2)`, and the result is also copied two rows back.
  - Row `4`: `(p & (c | p2 | t | f)) | (c & p2 & t & f)`. Row `8`: `(p & (f | t | (!p1 & t1) | p2 | c)) | (p2 & t & f)`. Row `12`: `(p & (c | p2 | t | f)) | (p2 & t & f)`. Row `16`: `p | (c & p2 & t & f)`. The result is also copied two and four rows back, and row `16` copies it into row `0` too.
- [inference] The formulas for the even rows come from SameBoy, which warns that the multiples of four depend on the console revision and even on the individual unit. DocBoy `oam_bug_ld_a_hl*` and `oam_bug_ld_a_hli*` agree with them on rows `2`, `4`, `6`, `10`, `12`, `14`, and `18`, and disagree on rows `8` and `16` (`round11` and `round19`). The whole DMG family uses the DMG formulas here; there is no MGB, SGB, or SGB2 capture to check against.
- [inference] OAM still accepts a CPU write on the first dot of a visible line while the scan already drives row `0`. That write lands and also corrupts row `0`: its last three words become the last three words of the written row, and its first word becomes `((a ^ c) & (b ^ c)) ^ c`, where `a` is row `0`'s first word, `b` is the written row's first word, and `c` is the written word after the write. AGE `oam-write-dmgC` and DocBoy `oam_bug_push_round1`/`round2` and `oam_bug_ld_hl*_a_round3*` agree on it.
- [inference] A read while the scan drives row `0` mixes it with the row that the CPU addresses. The first word of the addressed row becomes `t | (z & w)`, where `t` is that word, `z` is row `0`'s first word, and `w` is the addressed word; then the whole addressed row is copied over row `0`. The formula comes from SameBoy. DocBoy `oam_bug_ld_a_hl*_round3`, `oam_bug_pop_round2`, and `oam_bug_pop_round3` pin the copy, but they only address first words, where the formula changes nothing.
- [inference] In the four dots after the scan, OAM still holds the last word that the PPU read, the third word of row `19`, while the CPU address selects another row. An access to `FE00-FE9F` there copies row `19` over the addressed row, with one word changed. In the formulas below, `i` is the position of the addressed word in its row, `n` is row `19`, `t` is the addressed row, and `maj` is the bitwise majority of three words:
  - Read: word `i` becomes `maj(t[i], n[i], n[2])`, or `n[3] | (n[2] & t[0])` when `i` is `3`, in both rows. SameBoy and DocBoy agree on this for `i` = `0`, `1`, and `3`. For `i` = `2` SameBoy leaves `n` intact, as the majority does, and DocBoy changes the first word instead; no ROM separates them.
  - Write: OAM accepts it. The written byte keeps the CPU value, the other byte of word `i` becomes `maj(t[i], n[i], n[2])`, and row `19` does not change. When `i` is `3`, the third word also becomes `n[2] & (t[2] | n[3])`, which only DocBoy `oam_bug_ld_hl*_a_round23_fe46` and `_fe47` show.
  - `16`-bit increments and decrements without an access do nothing there (DocBoy `oam_bug_inc_round23`).
- SameBoy marks some of the scan-end read formulas as probably dependent on the individual unit, and uses `n[i] | (n[2] & t[0])` for `i` = `0` outside the DMG. The whole DMG family uses the DMG formulas here too.
- `write + inc/dec` in the same effective CPU step should behave as one effective write corruption, not as two stacked write corruptions.
- [inference] `read + inc/dec` in the same effective CPU step behaves as one read corruption. Pan Docs describes a separate pattern for it on rows `4` to `18`; its formula is the one above for rows `2`, `6`, `10`, `14`, and `18`, and the DocBoy `LD A,(HL+)` and `POP` rows show that the other rows follow the plain-read formulas instead.

## OAM corruption controller baseline

- The project should keep an explicit `OamCorruptionController` or equivalent owner for the deterministic corruption formulas.
- That controller should consume at least:
  - active console model
  - whether the PPU is in Mode `2`
  - the current Mode `2` OAM row, or that the scan has just ended
  - the CPU address, for the patterns at the two ends of the scan
  - an event kind such as `read`, `write`, `read_plus_incdec`, or `write_plus_incdec`
  - access to the underlying OAM storage in a word-oriented view
- The PPU should own the current-row source of truth, the bus should detect address-based triggers, and the CPU should expose the micro-operation events needed to classify IDU-driven cases.
- Do not duplicate the corruption formulas across CPU, bus, and PPU helpers.

## Timing / accuracy requirements

- Make mode timing explicit.
- Handle VRAM/OAM locking precisely.
- Explain sprite, window, and FIFO quirks where accuracy depends on them.
- Use a timing base that is compatible with dot-level reasoning so future CGB double-speed support does not require a new temporal model.
- Model scanline timing in dots: `456` dots per scanline and `154` scanlines per frame.
- Treat the full frame as `70224` dots.
- Treat Mode 2 as `80` dots and keep Mode 3 variable by construction instead of forcing a fixed duration.
- Treat Mode 3 as a variable phase driven by fetcher/FIFO work and stalls.
- Use the `172-289` dot DMG-family range as a sanity envelope, not as a fixed target to quantize to.
- Treat Mode 0 / HBlank as the remainder of the scanline budget after Mode 2 and variable Mode 3 work have completed.
- Treat Mode 1 / VBlank as part of the same real LCD mode schedule, with transitions aligned to scanline and STAT timing rather than as a separate high-level event.
- Output and pipeline progress should be expressible dot-by-dot on the shared T-cycle timeline.
- LCD-visible pixel output should advance at one pixel per dot once the pipeline is producing pixels.
- Treat the minimum Mode 3 length as larger than `160` visible pixels because pipeline startup work is part of the real hardware schedule.
- During Mode 2, OAM scan should progress on a fixed `80`-dot budget while building the per-scanline sprite candidate list for Mode 3.
- Model OAM scan as an ordered traversal of the `40` OAM entries, selecting at most `10` sprites for the current scanline.
- On DMG, CPU OAM access should be treated as blocked during Modes `2` and `3`, while CPU VRAM access should be treated as blocked during Mode `3`.
- When those CPU accesses are blocked, writes should be ignored and reads should return the blocked-access result rather than the underlying stored byte.
- DMG-family OAM corruption should be tied to the exact T-cycle where the triggering access or IDU event occurs, using the Mode `2` row active in that `4`-dot slice.
- Do not generalize the OAM corruption bug to generic OAM blocking in Mode `3`; the documented bug is a Mode `2` OAM-access and IDU phenomenon.

## Canonical external fetcher contract

- [hardware fact] For the BG/window pixel fetcher, keep the canonical external state machine from Pan Docs `pixel_fifo` explicit in the design and in the documentation: `TileIndex -> TileDataLow -> TileDataHigh -> Sleep -> Push`.
- [hardware fact] Pan Docs `Rendering Internals` also presents a simplified four-step summary (`TileIndex -> TileDataLow -> TileDataHigh -> Push`). For this project's normative from-scratch contract, treat `pixel_fifo` as authoritative for the external fetcher schedule and read the `Rendering Internals` sequence as a higher-level summary, not as a competing timing model.
- [hardware fact] In that canonical BG/window fetcher contract, `TileIndex`, `TileDataLow`, `TileDataHigh`, and `Sleep` each consume `2` dots, while `Push` is retried every dot until the BG FIFO can accept the fetched `8`-pixel slice.
- [hardware fact] In that same canonical contract, BG/window pixels may be pushed only when the BG FIFO is empty; a non-empty BG FIFO keeps the fetcher in `Push` retry until the queue can accept the full `8`-pixel slice.
- [inference] For a new implementation in this project, land this `pixel_fifo` contract first and add finer startup, push, or arbitration seams later.

## Residual uncertainty

- The highest remaining residual uncertainty is concentrated in left-edge/startup seams, fine window restart and live-write timing, and some LCD on/off plus `STAT` boundary timing.
- Keep those seams explicit and localized in the design rather than folding them back into the canonical external fetcher contract above.
- Use [PPU-REIMPLEMENTATION.md](./PPU-REIMPLEMENTATION.md) for repo-local guardrails that prevent reopened regressions during internal rewrites.

## Dependencies

- bus / MMIO wiring and video-memory access views
- CPU
- T-cycle scheduler or clock source
- interrupt controller
- DMA
- model/revision configuration

## Primary references

- Pan Docs PPU/LCD sections, especially the rendering, `pixel_fifo`, LCDC/STAT, VRAM/OAM access, and OAM-corruption pages
- AntonioND cycle-accurate timing material
- Gekkio hardware research and technical reference material where applicable

For fetcher/FIFO behavior and raster-visible glitches, use the references in this order:

1. Pan Docs and hardware research for the canonical external fetcher contract and register semantics
2. Kevtris, AntonioND, Gekkio, and Matt Currie material and test ROMs for DMG timing refinements, window behavior, and raster-visible quirks
3. Open-source emulators only as implementation cross-checks once the primary contract is already fixed

Do not treat docboy or any other emulator as a normative source for DMG fetcher behavior when it conflicts with the primary references above.

## Tests

The following DMG ROMs are the PPU no-regression catalog for the already-closed external raster and timing work. Treat the order as a diagnostic grouping, not as an active phase-progress ledger:

| order | diagnostic group | family | ROM | domain | complexity | PPU ownership | original # |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | Base raster / smoke | acid | `dmg-acid2.gb` | PPU | VERY LOW | general Mode 3 raster, BG/WIN/OBJ mixing, left edge / startup | 2 |
| 2 | Visible raster and post-boot state | daid | `ppu_scanline_bgp.gb` | PPU | MEDIUM | per-scanline `BGP`, visible raster | 41 |
| 3 | Visible raster and post-boot state | ashiepaws | `bully.gb` | PPU | HIGH | visible VRAM / tilemap seed after boot | 139 |
| 4 | Base OAM / bus visibility | mooneye | `acceptance/bits/mem_oam.gb` | PPU / OAM | MEDIUM | OAM bus access, visible blocking / reads | 45 |
| 5 | Base sprites / priority | mooneye | `manual-only/sprite_priority.gb` | PPU | HIGH | OBJ priority, X / OAM order, BG / OBJ mixing | 138 |
| 6 | STAT / LY / LYC / IRQs | mooneye | `acceptance/ppu/intr_1_2_timing-GS.gb` | PPU | HIGH | `STAT`, Mode `1 -> 2` transition | 78 |
| 7 | STAT / LY / LYC / IRQs | mooneye | `acceptance/ppu/intr_2_0_timing.gb` | PPU | HIGH | `STAT`, Mode `2 -> 0` transition | 79 |
| 8 | STAT / LY / LYC / IRQs | mooneye | `acceptance/ppu/intr_2_mode3_timing.gb` | PPU | HIGH | `STAT`, Mode `2 -> 3` transition | 82 |
| 9 | STAT / LY / LYC / IRQs | mooneye | `acceptance/ppu/intr_2_oam_ok_timing.gb` | PPU | HIGH | `STAT` and OAM release at the mode edge | 83 |
| 10 | STAT / LY / LYC / IRQs | mooneye | `acceptance/ppu/vblank_stat_intr-GS.gb` | PPU | HIGH | Mode `1`, VBlank `STAT` IRQ timing | 88 |
| 11 | STAT / LY / LYC / IRQs | mooneye | `acceptance/ppu/stat_irq_blocking.gb` | PPU | HIGH | `STAT` IRQ line blocking, edge detection | 86 |
| 12 | STAT / LY / LYC / IRQs | mooneye | `acceptance/ppu/stat_lyc_onoff.gb` | PPU | HIGH | `LYC == LY`, LCD off/on, `STAT` | 87 |
| 13 | LCD off/on and restart | mooneye | `acceptance/ppu/lcdon_timing-GS.gb` | PPU | VERY HIGH | LCD on, raster restart, initial `LY` / `STAT` | 84 |
| 14 | LCD off/on and restart | mooneye | `acceptance/ppu/lcdon_write_timing-GS.gb` | PPU | VERY HIGH | `LCDC.7` write timing, restart, `LY` / `STAT` | 85 |
| 15 | STAT / LY / LYC / IRQs | mooneye | `acceptance/ppu/hblank_ly_scx_timing-GS.gb` | PPU | VERY HIGH | late Mode `0` / HBlank, `LY` / `SCX` seam | 77 |
| 16 | STAT / LY / LYC / IRQs | mooneye | `acceptance/ppu/intr_2_mode0_timing.gb` | PPU | VERY HIGH | `STAT` Mode `0` versus variable Mode `3` end | 80 |
| 17 | STAT / LY / LYC / IRQs | mooneye | `acceptance/ppu/intr_2_mode0_timing_sprites.gb` | PPU | VERY HIGH | `STAT` Mode `2 -> 0` with sprite stalls | 81 |
| 18 | DMG OAM quirks | blargg | `oam_bug/1-lcd_sync.gb` | PPU / OAM | HIGH | Mode `2` OAM corruption, LCD synchrony | 22 |
| 19 | DMG OAM quirks | blargg | `oam_bug/2-causes.gb` | PPU / OAM | HIGH | Mode `2` OAM corruption, valid causes | 23 |
| 20 | DMG OAM quirks | blargg | `oam_bug/3-non_causes.gb` | PPU / OAM | HIGH | Mode `2` OAM corruption, exclusions | 24 |
| 21 | DMG OAM quirks | blargg | `oam_bug/4-scanline_timing.gb` | PPU / OAM | HIGH | Mode `2` OAM corruption, per-scanline timing | 25 |
| 22 | DMG OAM quirks | blargg | `oam_bug/5-timing_bug.gb` | PPU / OAM | VERY HIGH | Mode `2` OAM corruption, bug window | 26 |
| 23 | DMG OAM quirks | blargg | `oam_bug/6-timing_no_bug.gb` | PPU / OAM | VERY HIGH | Mode `2` OAM corruption, non-bug window | 27 |
| 24 | DMG OAM quirks | blargg | `oam_bug/8-instr_effect.gb` | PPU / OAM | VERY HIGH | Mode `2` OAM corruption, CPU-access-dependent effects | 28 |
| 25 | DMA quirks + sprite metadata | ashiepaws | `strikethrough.gb` | PPU | VERY HIGH | Mode `3` OBJ metadata, OAM DMA conflict | 140 |
| 26 | Mode 3 palettes | mealybug-tearoom-tests | `ppu/m2_win_en_toggle.gb` | PPU | VERY HIGH | Mode `2`, window-enable latch, `LCDC.5` | 144 |
| 27 | Mode 3 palettes | mealybug-tearoom-tests | `ppu/m3_bgp_change.gb` | PPU | VERY HIGH | Mode `3`, live `BGP`, palette conflict | 145 |
| 28 | Mode 3 palettes | mealybug-tearoom-tests | `ppu/m3_bgp_change_sprites.gb` | PPU | VERY HIGH | Mode `3`, live `BGP` with OBJ interaction | 146 |
| 29 | Mode 3 palettes | mealybug-tearoom-tests | `ppu/m3_obp0_change.gb` | PPU | VERY HIGH | Mode `3`, live `OBP0`, OBJ palette conflict | 158 |
| 30 | Mode 3 SCX/SCY (FIFO core) | mealybug-tearoom-tests | `ppu/m3_scx_low_3_bits.gb` | PPU | VERY HIGH | Mode `3`, `SCX` low bits, pixel discard | 160 |
| 31 | Mode 3 SCX/SCY (FIFO core) | mealybug-tearoom-tests | `ppu/m3_scx_high_5_bits.gb` | PPU | VERY HIGH | Mode `3`, `SCX` high bits, BG fetch origin | 159 |
| 32 | Mode 3 SCX/SCY (FIFO core) | mealybug-tearoom-tests | `ppu/m3_scy_change.gb` | PPU | VERY HIGH | Mode `3`, live `SCY`, BG row selection | 161 |
| 33 | Mode 3 LCDC BG toggles | mealybug-tearoom-tests | `ppu/m3_lcdc_bg_en_change.gb` | PPU | VERY HIGH | Mode `3`, live `LCDC.0` BG enable | 147 |
| 34 | Mode 3 LCDC BG toggles | mealybug-tearoom-tests | `ppu/m3_lcdc_bg_map_change.gb` | PPU | VERY HIGH | Mode `3`, live `LCDC.3` BG map | 148 |
| 35 | Mode 3 LCDC BG toggles | mealybug-tearoom-tests | `ppu/m3_lcdc_tile_sel_change.gb` | PPU | VERY HIGH | Mode `3`, live `LCDC.4` tile-data select | 153 |
| 36 | Mode 3 LCDC OBJ toggles | mealybug-tearoom-tests | `ppu/m3_lcdc_obj_en_change.gb` | PPU | VERY HIGH | Mode `3`, live `LCDC.1` OBJ enable | 149 |
| 37 | Mode 3 LCDC OBJ toggles | mealybug-tearoom-tests | `ppu/m3_lcdc_obj_en_change_variant.gb` | PPU | VERY HIGH | Mode `3`, live `LCDC.1` OBJ enable, timing variant | 150 |
| 38 | Mode 3 LCDC OBJ toggles | mealybug-tearoom-tests | `ppu/m3_lcdc_obj_size_change.gb` | PPU | VERY HIGH | Mode `3`, live `LCDC.2` OBJ size change | 151 |
| 39 | Mode 3 LCDC OBJ toggles | mealybug-tearoom-tests | `ppu/m3_lcdc_obj_size_change_scx.gb` | PPU | VERY HIGH | Mode `3`, live `LCDC.2` size change with `SCX` discard | 152 |
| 40 | Mode 3 window mechanics | mealybug-tearoom-tests | `ppu/m3_window_timing.gb` | PPU | VERY HIGH | Mode `3`, window start, fetcher restart | 162 |
| 41 | Mode 3 window mechanics | mealybug-tearoom-tests | `ppu/m3_window_timing_wx_0.gb` | PPU | VERY HIGH | Mode `3`, window start with `WX = 0` edge case | 163 |
| 42 | Mode 3 window mechanics | mealybug-tearoom-tests | `ppu/m3_lcdc_win_map_change.gb` | PPU | VERY HIGH | Mode `3`, live `LCDC.6` window map | 160 |
| 43 | Mode 3 window mechanics | mealybug-tearoom-tests | `ppu/m3_lcdc_tile_sel_win_change.gb` | PPU | VERY HIGH | Mode `3`, live `LCDC.4` with window fetch | 154 |
| 44 | Mode 3 window mechanics | mealybug-tearoom-tests | `ppu/m3_lcdc_win_en_change_multiple.gb` | PPU | VERY HIGH | Mode `3`, `LCDC.5` toggles, window restart | 155 |
| 45 | Mode 3 window mechanics | mealybug-tearoom-tests | `ppu/m3_lcdc_win_en_change_multiple_wx.gb` | PPU | VERY HIGH | Mode `3`, `LCDC.5` plus `WX` retarget | 156 |
| 46 | Mode 3 window mechanics | mealybug-tearoom-tests | `ppu/m3_wx_4_change.gb` | PPU | VERY HIGH | Mode `3`, live `WX`, edge case | 164 |
| 47 | Mode 3 window mechanics | mealybug-tearoom-tests | `ppu/m3_wx_5_change.gb` | PPU | VERY HIGH | Mode `3`, live `WX` timing | 166 |
| 48 | Mode 3 window mechanics | mealybug-tearoom-tests | `ppu/m3_wx_6_change.gb` | PPU | VERY HIGH | Mode `3`, live `WX` timing | 167 |
| 49 | Mode 3 window mechanics | mealybug-tearoom-tests | `ppu/m3_wx_4_change_sprites.gb` | PPU | VERY HIGH | Mode `3`, live `WX` with OBJ interaction | 165 |

Project-owned regression intent:

The external ROM table above is the main no-regression catalog. Repo-owned unit, integration, and synthetic-ROM tests should stay focused on the local invariants that make those ROM outcomes explainable: variable `Mode 3`, BG/window/OBJ fetch arbitration, STAT/LY/LYC chronology, LCD on/off restart behavior, VRAM/OAM blocking, DMG OAM corruption, panel/live-palette seams, and `SkipBoot` continuity.

If one of those areas is rewritten, keep or add a direct project-owned test for the specific invariant instead of relying only on an external framebuffer or serial result. Concrete open project-owned gaps are tracked in [TODO.md](../TODO.md); do not duplicate a historical covered/partial checklist here.

Phase `10` Slice `9` adds direct native-CGB hardening tests for the closure seams that `cgb-acid-hell` can expose visually: `BCPD`/`OCPD` data reads and writes are blocked only during CPU-visible Mode `3` while index writes remain available and blocked auto-increment still advances; CPU VRAM reads/writes remain visible through Mode `2`, are denied during Mode `3`, and recover in HBlank without retaining failed writes; BG/window fetch probes verify bank-`1` attributes, tile-data bank selection, raw attribute sidebands, and CPU `VBK` independence after fetch latching; HDMA/PPU ordering remains tested through the DMA controller with live PPU HBlank/mode input and active-block video-bus conflict visibility. The external closure signal for these internals is `acid-cgb-acid-hell`, but any red row must be debugged through these dot-level probes before considering a framebuffer-only visual change.

## Known pitfalls

Fetcher / FIFO / timing:
- modeling the PPU as a scanline renderer instead of a dot-by-dot pipeline
- modeling Mode `2` as an instant scan instead of a fixed `80`-dot phase
- assuming Mode `3` starts with valid queued pixels and no pipeline startup cost
- forcing Mode `3` or HBlank to a constant duration instead of deriving them from fetcher/FIFO work
- implementing BG/window rendering without the canonical fetcher/FIFO model, including `Sleep` and `Push` retry
- allowing BG/window `Push` to ignore BG FIFO occupancy instead of waiting for an eligible push point
- collapsing sprite timing into a constant per-sprite penalty with no explicit object-fetch state
- starting OBJ fetch from arbitrary dots instead of the shared BG/window fetcher arbitration seam

OBJ / mixing:
- resolving BG/OBJ mixing before resolving which OBJ pixel actually wins an overlap
- treating OBJ color `0` as white output instead of transparency
- selecting sprites using X visibility or without respecting OAM order and the per-line limit of `10`

Window:
- modeling the window as a second background layer composited after the scanline instead of as a fetcher/FIFO transition
- deriving the window row solely from `LY - WY` or requiring `LY == WY` again after the WY latch has already fired
- resetting the whole scanline, or clearing the OBJ FIFO, when the window starts instead of resetting only the BG-side fetcher/FIFO state
- ignoring `WX = 0`, `WX = 166`, or mid-frame `WX`/`WY`/`LCDC.5` writes because they are rare edge cases

STAT / LCD / MMIO:
- treating LCD STAT as level-triggered state instead of one internal line with rising-edge interrupt behavior
- recalculating `STAT` timing independently from the real PPU mode scheduler or desynchronizing readable `STAT` mode from VRAM/OAM blocking
- treating `STAT` as a generic interrupt source and forgetting DMG-specific write quirks
- storing `LY` as a writable register instead of exposing the live scanline and live `LYC` comparison
- treating `LCDC.7` as a cosmetic display-visibility bit instead of a master LCD/PPU power transition
- pausing the whole machine when the LCD is disabled, or resuming partial scanlines/fetchers after re-enable instead of restarting from a clean raster state
- modeling the first post-enable blank frame as a delayed PPU restart instead of as panel-visible blanking over an already-running internal pipeline
- letting LCD-visible MMIO writes bypass the temporal PPU model and affect only a later renderer pass
- conflating MMIO-owned register storage with the register view currently visible to the active pixel pipeline

Bus / DMA / OAM:
- treating blocked VRAM/OAM CPU access as ordinary memory access instead of returning the blocked-access result and ignoring blocked writes
- modeling DMA/PPU access conflicts too loosely, especially late Mode `3` OAM metadata behavior during OAM DMA
- baking DMG-only palette assumptions into the final pixel representation so future CGB expansion becomes a redesign

Boot / startup / model gating:
- leaking the boot-facing `CustomBoot` PPU publication phase into `RealBoot` or `SkipBoot`
- modeling OAM corruption as an opcode blacklist instead of as Mode `2` plus micro-event hardware behavior
- treating all blocked OAM access the same and thereby triggering OAM corruption during Mode `3`
- forgetting that the first OAM row is special: it is immune while it is the scanned row, but reads on rows `1`, `2`, `4`, and `16` and an accepted write on the first dot of a line change it
