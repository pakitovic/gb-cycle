# DMA

## Scope

Own OAM DMA, CGB VRAM DMA (GDMA and HDMA), and the access blocking rules of both.

## Hardware model

DMA is not an instant copy when accuracy matters. Represent transfer progress and blocking behavior explicitly.

Treat DMA as another bus actor competing for access over time, not as a side effect detached from normal bus ownership rules.

## Responsibilities

- common DMA-controller contract and active-transfer lifecycle
- `FF46`-triggered OAM DMA start and source-page latching
- OAM DMA transfer state
- DMA kind selection and future per-kind timing policy
- source-page latch and per-step transfer progress
- DMA-side state and policy inputs for bus blocking and visibility rules during transfer
- CGB VRAM DMA (`HDMA1-5`) requests, bursts, and HBlank gating

## Common transfer-architecture baseline

The DMA subsystem should already expose one T-cycle-based transfer model even while the current functional target is only DMG OAM DMA.

The abstraction must keep these dimensions explicit:

- source
- destination
- total remaining work
- operational block size or unit size
- timing policy
- CPU impact policy
- memory-region impact
- advance condition
- lifecycle state

Do not flatten DMA into a generic `memcpy_async(src, dst, len)` helper. OAM DMA, CGB GDMA, and CGB HDMA differ in bus ownership, CPU visibility, transfer granularity, and stop/resume rules even when all of them ultimately copy bytes.

## Transfer-family baseline

- Support two conceptual DMA families from the start:
  - full-burst transfers with one explicit in-flight duration on the shared T-cycle timeline
  - windowed or block transfers that only advance in eligible windows such as HBlank
- The shared API must distinguish a fixed total-duration transfer from one that is composed of repeated periodic blocks.
- Current DMG OAM DMA is a full-burst transfer.
- CGB VRAM DMA has its own state in `dma/vram.rs`, next to the OAM DMA lifecycle, because both can run at the same time. GDMA is one burst of every block, and HDMA is one burst per HBlank.

## Transfer-state and lifecycle baseline

- A shape such as `DmaController` owning one or more typed `ActiveTransfer` values is the intended design direction.
- Each active transfer should expose at least:
  - `kind`
  - `source`
  - `destination`
  - `remaining_bytes`
  - `block_size`, such as future `0x10`-byte HDMA-style blocks
  - `timing_policy`
  - `cpu_impact_policy`
  - `memory_region_impact`
  - `advance_condition`
  - `is_active`
- Lifecycle should be explicit rather than inferred from `remaining_bytes == 0`.
- The common lifecycle should be able to represent `Idle`, `Starting`, `Active`, `Completed`, and future `Cancelled`.
- The subsystem should expose "this transfer affects arbitration or CPU visibility on this T-cycle" separately from "this transfer commits a byte or block on this T-cycle."

## CPU impact policy baseline

- The common contract should already support at least these CPU-impact policies:
  - `NoCpuStallButBusRestriction`
  - `CpuFullyStalledUntilDone`
  - `CpuStalledPerBlock`
- Current DMG OAM DMA maps to `NoCpuStallButBusRestriction`: the CPU keeps executing on the shared T-cycle timeline while DMA publishes the current bus-family conflict that arbitration should apply.
- CGB GDMA behaves as `CpuFullyStalledUntilDone` and HDMA as `CpuStalledPerBlock`.
- The CPU must not hard-code these policies locally; it should observe the result of central arbitration plus DMA-published state.

## Source and destination contract baseline

- DMA-owned register handling should validate and normalize transfer endpoints inside the DMA subsystem rather than leaving that work to bus call sites.
- OAM DMA should continue to validate the latched source page so the effective source range remains `XX00-XX9F` with `XX` in the documented `00-DF` range.
- CGB VRAM DMA aligns its source and destination to `0x10` and forces the destination into VRAM.
- Source and destination restrictions belong to the transfer kind and its controller state, not to frontend register wrappers.

## Registers / MMIO

- `FF46` / `DMA`
- `FF51-FF55` / `HDMA1-5` CGB VRAM DMA register surface

## CGB VRAM DMA registers

- [hardware fact] `HDMA1`/`HDMA2` and `HDMA3`/`HDMA4` are live 16-bit source and destination counters. The low four bits of each are ignored. Every copied block advances them, and a CPU write changes them even while HBlank DMA is active.
- [hardware fact] Only the low 13 bits of the destination counter reach VRAM, so the VRAM address wraps from `9FFF` to `8000`. The transfer ends early only when the 16-bit counter overflows from `FFFF`, and `HDMA5` then keeps the length that was left.
- `HDMA1-4` are CPU write-only; CPU reads return the unavailable/open value through the shared MMIO contract.
- `HDMA5` bit `7` selects General-Purpose DMA (GDMA) when clear and HBlank DMA (HDMA) when set; bits `0-6` encode block count minus one, so writes request `$10-$800` bytes.
- [hardware fact] Writing `HDMA5` with bit `7` clear while HDMA is active stops it. `HDMA5` then reads bit `7` set plus the low seven bits of that write, as the SameSuite DMA fixtures show. A block that was already requested still runs.
- [hardware fact] Writing `HDMA5` with bit `7` set while HDMA is active only replaces the remaining length.
- The shared bus resolves the live source ROM, SRAM, and WRAM bank and the destination `VBK` bank for each copied byte.

## CGB VRAM DMA timing

Unless another source is named, Gambatte's `dma/*` ROMs, measured on a CPU CGB C, pin the facts in this section. Gambatte and SameBoy implement the same rules.

- [hardware fact] A GDMA write or an HBlank only *requests* a transfer. The CPU gives up the bus when it ends the first M-cycle of an instruction or of an interrupt dispatch. The opcode of that M-cycle has already been read, so the CPU executes it after the transfer. An interrupt that arrives meanwhile discards that read. [`CPU.md`](CPU.md) owns the latch.
- [hardware fact] A block takes `32` T-cycles at normal speed and `64` at double speed, about `8` µs in both. Each GDMA burst or HDMA block also stops the CPU for one more M-cycle. The counters and `HDMA5` change when the CPU gets the bus back.
- [hardware fact] Each HBlank of lines `0-143` requests one block. With the LCD off, enabling HDMA requests one block and no more follow until the LCD is on again.
- [hardware fact] Mode `0` of a disabled LCD does not end when the LCD is enabled. It lasts until the first mode `3` of line `0`, so enabling HDMA in that stretch also requests one block at once, and the HBlank at the end of the line requests the next one. DocBoy `hdma/hdma_remaining_length_ly0_*` measures both.
- [hardware fact] Disabling the LCD inside an HBlank only extends that HBlank and requests nothing. DocBoy `hdma/hdma_ppu_on_turn_off_during_ly0_hblank` shows it. Disabling it in any other mode starts mode `0`, which requests one block.
- [inference] Enabling the LCD requests nothing by itself, because mode `0` goes on without an edge.
- [hardware fact] Enabling HDMA inside an HBlank requests a block at once. The check sees the HBlank as it is one M-cycle after the write.
- [inference] The DMA sees the HBlank from `3` dots after the start of mode `0` (`2` at double speed) to the end of the line, and at normal speed also on dot `0` of the next one. These dots are the values that pass the most Gambatte `dma` ROMs; they are not a direct measurement.
- [hardware fact] An HBlank that starts while a transfer is still copying requests nothing.
- [hardware fact] `HALT` stops HDMA. What happens on the wake depends on the moment the CPU fell asleep:
  - A request that was already pending is held. `HALT` had read the next opcode in its first idle M-cycle, so on the wake the block runs first, then that opcode, and only then an interrupt. That read did not advance `PC`, so the same byte is fetched again, as in the `HALT` bug.
  - If the CPU fell asleep outside an HBlank and wakes inside one, the wake requests one block.
  - If the CPU fell asleep inside an HBlank, the wake requests nothing.
- [hardware fact] `STOP` stops HDMA too, although the CGB PPU keeps running, and the wake follows the same three cases (DocBoy `hdma/interactive/hdma_stop_resume_*`). SameBoy uses one rule for both (`Core/sm83_cpu.c`, `leave_stop_mode`).
- [hardware fact] The pause of a speed switch follows the same three cases, except when a request is pending:
  - On a switch to double speed the block runs inside the pause. It ends HDMA: `HDMA5` reads bit `7` set and a length that does not count that block.
  - On a switch to normal speed the block is held until the pause ends.
  - In both cases the padding byte of `STOP` becomes the next opcode.
- [hardware fact] The PPU keeps fetching while a burst runs in mode `3`, and it wins the VRAM bus. A byte whose two dots meet a fetcher read never reaches its VRAM address, but the counters, the length and the duration of the burst go on as if it had. DocBoy `hdma/gdma_ppu_on_pixel_transfer_conflict_*` measures it byte by byte at normal speed, and SameBoy (`Core/memory.c`, `GB_hdma_run`) drops the same bytes.
- [inference] A background or window read takes the bus only on the dot on which it ends, so a tile without stalls loses three bytes out of four. An object read takes it one dot after the PPU builds its address. Only DocBoy shows that extra dot. At double speed a byte also takes two dots, and the same rule applies; no ROM measures it.
- [inference] A window read that the `WX` glitch cancels takes no bus, as in SameBoy. No ROM measures it.
- Current model decision: a lost byte goes nowhere, on every revision and at both speeds. SameBoy writes it to the bitwise AND of the DMA and PPU addresses on CPU CGB E and at double speed, and its author notes that this may depend on the unit and that some cases do not do it. SameBoy also writes a byte without conflict to both VRAM banks in mode `3`. No ROM covers those writes, nor what the PPU reads in the conflict, so the PPU here gets the right byte.
- [hardware fact] VRAM and `E000-FFFF` are not valid sources, so nothing drives the bus. The transfer copies the last byte that a ROM read left on the cartridge bus, which is normally the opcode that the CPU just fetched, until the pull-ups turn it into `FF`. That takes `8` T-cycles at normal speed and `16` at double speed.
- [hardware fact] OAM DMA keeps running during a burst. Both units share one source address and one data path, so on an M-cycle in which both move a byte, OAM receives the byte of the VRAM DMA at the low byte of the VRAM DMA source address.
- A running burst blocks CPU access to VRAM through the shared arbitration contract.

## DMG OAM DMA baseline

- Writing `FF46` starts OAM DMA by latching the written high byte as the source page.
- The nominal source range is `XX00-XX9F`, where `XX` is the latched value from `FF46`.
- On DMG-family hardware, OAM-DMA source addresses in `E000-FFFF` follow the WRAM echo path back into `C000-DFFF`, so `FE00-FFFF` source pages behave like `DE00-DFFF` rather than reading live OAM, MMIO, or HRAM. This is backed by Mooneye `oam_dma/sources-GS`. On CGB-family hardware, source pages `E0-FF` drive no memory at all and fill OAM with `0xFF`, as Gambatte's `oamdma/oamdma_srcE000_*` to `oamdma_srcFF00_*` ROMs measure on a CPU CGB C.
- The destination range is always `FE00-FE9F`.
- A first correct implementation should explicitly track at least `active`, `kind`, `source_high`, `source_addr_current`, `dest_addr_current`, `bytes_remaining`, and `elapsed_dots` or an equivalent byte-phase timing state.
- `FF46` must arm and configure the DMA subsystem; it must not perform the `160`-byte copy immediately as a side effect of the register write.

## `FF46` MMIO contract baseline

- Treat `FF46` as a write-triggered DMA control register with immediate side effects, not as a passive byte that another subsystem polls later.
- The authoritative action of a write to `FF46` is "start OAM DMA with this source page" on that access, not "update a memory-mapped variable that may later cause DMA."
- If a write to `FF46` is visible while an OAM DMA burst is already in flight, it should not cancel the current burst immediately; the current transfer keeps its byte position until the restarted burst reaches its own CPU-visible start seam. `FF46` supplies the upper source address byte directly, so the running burst reads from, and occupies the bus of, the new source page as soon as the write lands. Gambatte's `oamdma_src8000_srcchange0000_busyinc` depends on that early switch.
- Any MMIO-visible `FF46` readback should come from DMA-owned latched state rather than from a generic bus byte.
- The DMG-family power-on `RealBoot` baseline seeds that DMA-owned `FF46` source-page latch to `0xFF`, matching `gbmicrotest/boot/poweron_dma_000.gb`; this startup value must not start an OAM DMA transfer by itself.
- Internal debug state for DMA may exist separately, but it must not replace explicit in-flight transfer state or the MMIO-owned register view.

## Timing / accuracy requirements

- Describe when CPU and PPU access is blocked.
- Do not hide DMA behind a one-shot memory copy if the target model requires visible timing.
- Keep the design ready for HDMA without rewriting the API surface later.
- DMA progress and blocking should be expressible on the same T-cycle timeline as CPU and PPU activity.
- OAM DMA should be modeled as a `160`-byte transfer whose observable effects unfold over time rather than as a single commit.
- For the current DMG-family target, OAM DMA lasts `160` M-cycles = `640` dots at normal speed.
- On CGB-family hardware, `FF46` OAM DMA latches the current CGB speed profile when the transfer starts; the CPU-visible scheduler still models the same `160` CPU M-cycle OAM DMA body and current `648` T-cycle post-write seam/transfer lifecycle, while the LCD domain observes the normal-speed `640`-dot body as `320` LCD dots in double speed because the LCD domain ticks every other CPU-visible scheduler T-cycle.
- Treat those `160` CPU M-cycles as the hard OAM-DMA requirement across DMG and CGB; CGB double speed changes the LCD-domain dot duration and trace profile, not the DMA byte count, source/destination stepping, or HRAM-accessible CPU bus-arbitration contract.
- On the shared T-cycle timeline, DMG OAM DMA should expose the CPU-visible post-`FF46` start seam from Mooneye's `oam_dma_start` and `oam_dma_timing` ROMs rather than pretending the transfer begins directly on the write T-cycle.
- Hardware fact: Pan Docs still documents the burst body itself as `160` M-cycles = `640` dots.
- [hardware fact] The transfer takes OAM and its source bus on elapsed T-cycle `8`, together with its first byte. The CPU only samples the bus at the end of an M-cycle and cannot tell T-cycle `5` from `8`, but Mode `2` can: Gambatte `oamdma/late_sp00x_2` and `late_sp02x_2` still select a sprite scanned on elapsed T-cycle `6`.
- A restarted transfer takes over on that same edge, and the running one keeps its bus until then.
- Current model decision: keep the DMA-visible OAM block through elapsed T-cycle `647` and transition to `Completed` on elapsed T-cycle `648`, which matches the current Mooneye-visible start/end windows without collapsing the post-write seam away.
- Interactions between DMA source access, CPU-visible blocking, and OAM visibility should remain explicit and testable.
- [hardware fact] Once the start seam ends, OAM DMA occupies the bus of its source page plus OAM, and only CPU accesses on that same bus conflict with it. MMIO, `IE`, and HRAM always stay available, and `FEA0-FEFF` stays blocked together with OAM. Gambatte's `oamdma/*busy*` ROMs, whose expected values were measured on a DMG-08 and a CPU CGB C, pin which bus each source page occupies:

| Source page | DMG family | CGB family |
| --- | --- | --- |
| `00-7F`, `A0-BF` | cartridge and WRAM (`0000-7FFF`, `A000-FDFF`) | cartridge (`0000-7FFF`, `A000-BFFF`), plus WRAM address line A12 |
| `80-9F` | VRAM | VRAM |
| `C0-DF` | cartridge and WRAM | WRAM (`C000-FDFF`) |
| `E0-FF` | cartridge and WRAM | same as `00-7F` |

- [hardware fact] A conflicting CPU access never reaches its nominal target. The CPU sees the byte that OAM DMA is moving, so reads return the OAM byte filled last, and writes change that OAM byte instead of memory:

| Source bus | DMG family write | CGB family write |
| --- | --- | --- |
| Cartridge | replaces the OAM byte | replaces the OAM byte |
| VRAM | replaces the OAM byte | leaves the OAM byte at `0x00`; a read also clears it after returning it |
| WRAM | combines with the OAM byte through a bitwise AND | is lost |

- [hardware fact] On CGB-family hardware, a cartridge-source burst does not take the WRAM bus away from the CPU, but it does drive WRAM address line A12. A CPU access to `C000-FDFF` then reads or writes the `C000` half when bit 4 of the source page is clear and the selected `D000` bank when it is set.
- [inference] The CGB effects were measured on a CPU CGB C and apply here to every CGB and AGB revision. SameBoy (`Core/memory.c`, `GB_write_memory`) disagrees for cartridge-source writes: it leaves OAM alone on CPU CGB C, D, and E, and on CPU CGB E and AGB it forwards ROM-source writes to the cartridge at the DMA source address. No ROM oracle in the repo covers those revisions.
- Current model decision and inference: CGB OAM DMA in double speed must not become a generic peripheral multiplier. Internal tests lock that active OAM DMA leaves LCD timing on the CGB LCD-domain gate, leaves the block length of VRAM DMA to the CGB VRAM DMA timing section above, and leaves the APU frame sequencer on the speed-domain `DIV-APU` edge instead of gating or accelerating those domains.
- [hardware fact] OAM DMA runs on the CPU clock, so it stops while the CPU is halted and continues when the CPU wakes, still holding its bus and OAM. It loses one M-cycle less than the CPU idles, because `HALT` already reads the next opcode in its first idle M-cycle. Gambatte `oamdma/oamdmasrc80_halt_*_read8000` measures the total, and `oamdma_late_halt_stat_*` shows that the transfer reacts late: it moves two more M-cycles after `HALT` and stays held for one M-cycle after the wake.
- [hardware fact] On the MGB, `HALT` catches the transfer in the middle of a copy. The word being written stays selected, the new byte stays on the OAM bus, and OAM keeps the old byte. Until the transfer resumes, every PPU read of OAM, in Mode `2` and in Mode `3`, returns that word ORed with the new byte, and the low two bits of the even byte read `0`. Mooneye `madness/mgb_oam_dma_halt_sprites` shows it with old bytes `$30 $40` and new byte `$1A`, which read as `$38 $5A`; its notes give the same formula and no reason for the mask. [inference] The copy ends when the transfer resumes, an odd byte behaves like the even one of the capture, and the Game Boy Light, which has the same CPU, matches the MGB.
- [hardware fact] The CPU pause of a CGB speed switch also freezes OAM DMA, and the transfer continues when the CPU resumes. OAM DMA reacts one M-cycle late at both ends (Gambatte `oamdma_late_speedchange_stat_*`). DocBoy `double_speed/dma` covers it too.
- Current model decision: conflicting CPU accesses resolve against the OAM byte written last instead of rereading the DMA source. Rereading would repeat cartridge side effects, and it would miss earlier CPU writes that already changed the byte. Before the first byte lands there is nothing to share, so conflicting reads return `0xFF` and writes are ignored. `ashiepaws/bully` also requires reads to see the transferred byte instead of a generic open-bus value.
- The public bus-resolution contract should therefore expose both the CPU's nominal requested target, the effective target (the OAM byte or the steered WRAM address), and the effect on that byte for those accesses; the executed bus path must consume that same resolution instead of re-implementing the redirect as a hidden fast path.
- Current model decision: the DMA view published to the PPU carries the current OAM destination address but not the byte. The late Mode `3` metadata read takes the aligned word at that address from OAM, and the byte of the same T-cycle lands only after the PPU tick. `ashiepaws/strikethrough` requires both.
- Keep the start seam, the CPU-visible bus-impact onset, and the first-byte commit as separate timing edges in the common DMA model, even though OAM DMA places the last two on the same T-cycle.
- DMA destination writes into OAM must still flow through the same central access-arbitration model used elsewhere; do not create a magical OAM backdoor.
- On the scheduler timeline, DMA progress should be advanced before current-cycle bus arbitration and CPU access decisions so the bus sees the live DMA state for that same T-cycle.
- DMA owns transfer progress and source/destination stepping; the bus owns the resulting blocked-access policy observed by CPU and other requesters.
- Do not model DMA at instruction granularity or as a deferred "consume N cycles at the end" event.

## Scheduler integration baseline

- DMA transfers must tick from the global scheduler, not from the CPU execution path.
- On the project's shared T-cycle scheduler, DMA belongs to the autonomous-peripheral portion of the cycle rather than to CPU micro-ops.
- The DMA subsystem should publish current-cycle bus constraints before the bus arbitrates the CPU access for that same T-cycle.
- The DMA subsystem should expose at least:
  - whether CPU access is currently impacted
  - which memory region is currently impacted, such as `Oam`, `Vram`, or no special region
  - whether the transfer performs source or destination work on this T-cycle
- The bus should consult DMA-owned state, not `FF46` or `HDMA1-5` register contents, when deciding live arbitration behavior.
- A split such as `dma_controller.tick(ctx)`, `dma_controller.bus_constraints(ctx)`, and `dma_controller.commit_memory_writes(ctx)` is a good fit for keeping transfer progress, arbitration publication, and writeback explicit on the T-cycle timeline.

## OAM DMA as the first concrete transfer

- OAM DMA should be implemented as one concrete transfer kind inside the common DMA controller, not as a one-off path outside the subsystem contract.
- That transfer instance should fix these DMG-family properties:
  - fixed size of `160` bytes
  - fixed destination range `FE00-FE9F`
  - linear source and destination stepping
  - documented DMG burst body of `640` dots plus the currently modeled post-write CPU-visible seam
  - CPU impact policy `NoCpuStallButBusRestriction`
  - memory-region impact `Oam`
- OAM DMA remains the first closed functional milestone, but the subsystem contract must already leave room for later block-based and HBlank-conditioned transfers.
- Visual consequences of OAM DMA during Mode `2` or `3` remain owned by the PPU or OAM-side logic; DMA owns transfer state, duration, and region-impact publication.

## Extension seams

- No CGB OAM-DMA source-page range is intentionally implicit for Slice 5: cartridge, VRAM, WRAM, and undriven edge pages `E0-FF` are all model-gated by source-bus tests, copy tests, and retained bus traces; future hardware-backed refinements may change the accepted edge-page mapping only together with replacement tests and roadmap updates.
- The common DMA contract should continue to permit future transfer kinds whose advance depends on global state such as CPU `HALT` or `STOP`, but current GDMA, HDMA, and OAM DMA behavior must stay represented as explicit DMA-controller state rather than one-off bus shortcuts.

## Dependencies

- bus
- PPU
- memory/MMIO map
- model/revision configuration

## Primary references

- Pan Docs DMA sections
- AntonioND timing material
- relevant CGB documentation for HDMA

## Tests

- Mooneye DMA tests
- DocBoy `gbmicrotest/dma` ROMs in `gbmicrotest`
- `FF46` trigger and source-page selection tests
- focused OAM-blocking tests
- DMG timing-window tests that keep the documented `160`-M-cycle burst body visible while also locking the current post-`FF46` CPU-visible start/end seam
- CGB OAM DMA normal-speed versus double-speed tests that keep the `160` CPU M-cycle body stable, show the LCD-domain dot duration difference, keep HRAM accessible during the CGB source-bus restriction, preserve restart speed-profile latching, and prove LCD/APU domains do not inherit OAM-DMA speed handling while VRAM DMA remains separately speed-aware in the LCD/real-time domain
- CGB GDMA/HDMA tests covering blocking SameSuite framebuffer fixtures, cancel readback, live source ROM/SRAM bank and destination `VBK` mapping between HDMA blocks, visible-HBlank line gating, LCD-off one-block gating, mode `0` across an LCD disable and enable, HBlank exit/seam behavior, double-speed block timing, the bus grant at the end of an opcode fetch, `HALT` and speed-switch holds, destination wrap and overflow, and undriven sources
- source-bus-aware CPU-access tests during active DMG OAM DMA
- transfer-progress and completion-order tests
- tests that DMA-visible blocking for a T-cycle matches the DMA state produced by that same cycle's scheduler step
- lifecycle-visibility tests covering `Idle`, active start, completion, and future-compatible cancellation hooks
- tests that bus-constraint publication is observable separately from actual byte-copy work on a T-cycle
- tests for common DMA-controller state such as `kind`, `remaining_bytes`, and current CPU-impact policy
- warm-up-seam tests covering the one-full-M-cycle post-write window before CPU OAM blocking begins and the final blocked cycle before `Completed`
- unit tests for a simulated `0x10`-byte block or windowed transfer shape that is not yet wired to CGB MMIO

## Implementation notes for this repo

- Model transfer progress explicitly.
- Keep OAM DMA and CGB VRAM DMA conceptually separated.
- Prefer designs where DMA consumes bus activity over time so CPU-visible restrictions arise naturally from arbitration rather than a one-shot special case.
- Keep bus arbitration centralized: DMA should request transfer work, while the bus should expose the resulting blocked-access semantics.
- Keep the first-byte start-up seam explicit in the DMA-owned progress model rather than burying it in bus code or by inflating the overall burst duration.
- A scheduler shape where `cpu.tick()`, `dma.tick()`, `ppu.tick()`, `timer.tick()`, and `apu.tick()` all advance on the same T-cycle timeline is the intended baseline, even if orchestration details differ internally.
- Keep `FF46` as the MMIO trigger that configures DMA state; do not bury the whole transfer inside a bus write handler.
- Even if the first implementation only supports `DmaKind::Oam`, structure the subsystem so later `Gdma` and `Hdma` kinds fit without redesigning the contract.
- Keep transfer timing, CPU-impact policy, advance condition, and address validation as DMA-owned concepts rather than scattering them through bus or CPU code.
- Let the bus consume a published DMA constraint view instead of branching on `if dma_kind == ...` across several call sites.
- OAM DMA is the next natural timing deep-dive because it sits at the intersection of CPU accesses, bus arbitration, memory visibility, and PPU/OAM rules.

## First DMG OAM DMA milestone

- add a dedicated DMA subsystem with explicit inactive/active transfer state and `FF46` start handling
- integrate `dma.tick()` into the shared T-cycle scheduler
- enforce DMG source-bus-aware CPU access semantics while OAM DMA is active
- route DMA reads and OAM writes through the same central arbitration model used by the rest of the system
- add focused tests for total duration, correct `160`-byte copy, CPU blocking, source-bus-specific accessibility, and LCD-enabled interaction

## Known pitfalls

- implementing DMA as an invisible instant copy
- suspending the CPU completely instead of modeling its restricted bus access during DMA
- forgetting access restrictions during transfer
- routing OAM DMA through a special path that bypasses bus arbitration
- letting `FF46` perform the full transfer immediately instead of only arming DMA state
- hard-coding the subsystem as a one-off DMG `FF46` copy path that cannot grow into SameSuite DMA variants

## Open questions

- where DMA scheduling should attach to the future scheduler/clock domain
