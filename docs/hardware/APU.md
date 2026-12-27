# APU

## Scope

Own the Game Boy audio processing unit inside `gb-core`: `NR10`-`NR52`, wave RAM, CGB-family `PCM12` / `PCM34`, channel runtime state, frame sequencer, DAC state, mixer routing, master volume, HPF state, save-state serialization, and the hardware-facing sample boundary. Do not own SDL playback, host devices, desktop recording UX, or file formats; those live in the frontend docs such as [`../info/DESKTOP.md`](../info/DESKTOP.md) and [`../info/CLI.md`](../info/CLI.md).

This document states the hardware contract and repo policy for APU implementation. Timing vocabulary is shared with [`../info/TIMING-AND-ACCURACY.md`](../info/TIMING-AND-ACCURACY.md); validation policy lives in [`../TESTING.md`](../TESTING.md) and [`../info/ROM-SUITES.md`](../info/ROM-SUITES.md); source consultation order lives in [`../REFERENCES.md`](../REFERENCES.md); startup policy lives in [`BOOT-ROM.md`](BOOT-ROM.md); open follow-up belongs in [`../TODO.md`](../TODO.md) or [`../ROADMAP.md`](../ROADMAP.md), not as stale future-work prose here.

## Design rule

Model the APU as a hardware pipeline on the shared T-cycle timeline, not as four voices that directly emit host PCM. The pipeline is:

```text
channel digital output -> per-channel DAC -> NR51 routing -> NR50 master volume -> stereo HPF -> host-facing capture boundary
```

The master `Apu` owns power state, `NR50`, `NR51`, `NR52`, frame-sequencer state, output path state, channel collection, last write observation, wave-RAM startup policy, APU clock phase, and save-state payload. Channel blocks own channel-specific registers, fast timers, length/envelope/sweep units, active/DAC state, and current digital output.

## MMIO contract

- Decode APU MMIO by register owner rather than through a flat `FF10`-`FF3F` byte array.
- Preserve write-only readback policy for `NR13`, `NR23`, `NR31`, `NR33`, `NR41`, and equivalent write-only fields instead of echoing last writes.
- Keep mixed registers split by field: trigger bits are write-only actions, length-enable bits remain writable state, `NR52.7` is writable power control, and `NR52.0..=3` are read-only live channel-active bits.
- On DMG-family hardware, APU power-off through `NR52` clears ordinary APU registers and makes them read-only until power-on, except that `NR11`, `NR21`, `NR31`, and `NR41` still update internal length counters; wave RAM remains under its documented access policy.
- CGB-family mode routing exposes `PCM12` / `FF76` and `PCM34` / `FF77` as read-only digital-output taps after channel generation and before DAC conversion. `PCM12` reports CH1/CH2 low/high nibbles and `PCM34` reports CH3/CH4 low/high nibbles; DMG-family models keep those taps unavailable, while CGB-family availability follows the MMIO matrix in [`CGB.md`](CGB.md).

## Power and frame sequencer

- `NR52.7` is real APU power control, not a cosmetic mute bit.
- Power-off clears active state, ordinary registers, DAC participation, mixer output, and pending runtime-only helper state; it must not reset wave RAM or the shared `DIV-APU` source.
- Power-on resets the frame sequencer from the current timer-owned `DIV-APU` signal. DMG-family power-on resets the sequencer to step `0` and suppresses the first edge when enabling during the high half; CGB-family power-on enters the high-half phase so the next high-to-low edge is the step `7` edge, which only moves envelope volumes, rather than a fresh step-0 length/sweep clock.
- The frame sequencer is driven by the shared divider/system-counter edge, not by a duplicate audio timer. On DMG-family normal speed, it advances from the falling edge of `DIV` bit `4` and provides length clocks at `256` Hz, CH1 sweep clocks at `128` Hz, and envelope clocks at `64` Hz.
- Scheduler order must advance the shared counter, resolve derived `DIV-APU` edges, tick APU fast timers, apply frame-sequencer clocks, and update output state without letting host audio cadence feed back into hardware timing.
- Slow frame-sequencer clocks and fast channel timers are separate. CH1/CH2 duty timers, CH3 sample fetches, and CH4 noise/LFSR timing stay on channel-owned fast paths.
- Native-CGB double speed uses the existing speed-domain gate so APU/LCD-domain work advances on the undoubled hardware cadence while CPU-visible scheduler T-cycles still model double-speed bus timing.
- [hardware fact] Every switch to double speed moves the APU clock by half a period against the divider. After an odd number of them, a powered APU sees the double-speed `DIV-APU` edges four T-cycles late. Powering the APU on aligns both clocks again. AGE `spsw-ch2-lc-delay` measures the delay after one, two, and three switches.

## Output path

- Each channel exposes a resolved digital value in the hardware `0..15` range before DAC conversion.
- Enabled DAC conversion maps digital `0` to analog `+1` and digital `15` to analog `-1` with a linear negative slope. DAC-off is an explicit state and currently discharges toward analog `0` over a short T-cycle-domain fade instead of becoming another digital sample value. Pan Docs says the fade varies by model; the repo uses one conservative curve for all models until measurements exist.
- `channel_active` and `dac_enabled` are different states. `NR52` low bits report active generation circuits, while DAC state controls analog participation; an inactive but DAC-enabled channel still contributes the analog value for digital `0`.
- `NR51` is a per-channel stereo routing matrix, not a mute or volume register. Routing changes affect the pre-HPF DC offset immediately on the shared timeline.
- `NR50` scales the routed analog sums after mixing and before HPF. Volume level `0` is the documented minimum non-zero factor and must not be treated as mute; `VIN` remains an explicit neutral lane until modeled otherwise.
- The HPF has independent persistent left/right capacitor state after `NR50`. `DMG0/DMG` use the documented slower charge factor and `MGB/CGB` use the stronger charge factor; when all channel DAC output has fully disconnected, master output and post-HPF output become `0` and the capacitor stops evolving.
- Pops from DAC enable/disable, `NR51`, or `NR50` changes should emerge from DC-offset steps plus HPF response, not from ad hoc frontend smoothing or early core-side normalization.
- Mixing runs only when its inputs change: power, `NR50`, `NR51`, `VIN`, the DAC mask, or a channel level. A DAC that is still fading keeps it running on every APU clock. The HPF advances on every APU clock, so in double speed on every second CPU T-cycle. `SettledMix` holds those inputs as derived data outside save states.
- `ApuHostSample` is a typed post-HPF core boundary. Host resampling, WAV/AIFC writing, SDL queueing, mute, and volume are representation/delivery concerns outside hardware state.
- `ApuSampleCapture` downsamples the post-HPF T-cycle stream without changing APU semantics. It uses integrated capture at or above the core capture clock and a band-limited windowed-sinc path below it.
- The core exposes `recorded_channel_*_pre_hpf` taps for diagnostics. These taps sum selected post-DAC / `NR51` / `NR50` lanes before HPF; frontends that solo channels must run a separate HPF state for those diagnostic exports rather than mutating `NR51` or channel state.

## Shared channel rules

- A trigger write is an ordered channel operation, not a cluster of unrelated MMIO side effects.
- A trigger can activate the channel only when that channel's DAC is enabled.
- Ordinary deactivation causes are DAC disable, length expiry, and CH1 sweep overflow; envelope volume reaching `0` does not deactivate a channel by itself.
- Length counters are clocked only by frame-sequencer length clocks. CH1/CH2/CH4 use `64`-step counters; CH3 uses a `256`-step counter.
- Extra length clocking on `NRx4` writes remains explicit for all channels. It needs a next frame-sequencer step that does not clock length, a non-zero counter, and length previously disabled (or a trigger that just reloaded a zero counter). DMG-family, CPU-CGB-C and later, and AGB also require the write to enable length; CPU-CGB-0 through CPU-CGB-B ignore the written enable bit. The rule is selected by `HardwareRevision`, never by `ConsoleModel::GameBoyColor` alone. SameSuite verifies it for CPU-CGB-0; CPU-CGB-A is inferred. On CPU-CGB-B, CH3 needs one more `NR34` write that leaves length disabled than CPU-CGB-0 before it goes silent; SameSuite is the only evidence and does not say which write is inert, so gb-cycle lets the counter reach zero and silences CH3 on the next such write.
- [hardware fact] Envelope state is separate from readable `NRx2` register bits. One envelope step takes three `DIV-APU` edges: the falling edge of step `6` decrements a 3-bit counter; the next rising edge, if the counter is `0`, reloads it from the pace and raises the volume clock unless the pace is `0`; the falling edge after that drops the volume clock and moves the volume. The counter never stops, so pace `0` counts eight steps without moving the volume, and a live `NRx2` write does not restart the count. DocBoy `apu/ch1` and `apu/ch2` `change_volume_sweep_*` and SameSuite `nrx2_glitch` / `nrx2_speed_change` pin this on CGB.
- Every rising `DIV-APU` edge looks at the counter, not only the one after step `6`. A live `NRx2` write that sets a pace while the counter is `0` therefore moves the volume on the next falling edge, whatever the step. While the volume clock is high, a live write loads the counter with the new pace, and pace `0` cancels the pending volume step.
- [hardware fact] In double speed on CPU-CGB-D and CPU-CGB-E the volume moves one M-cycle after the divider edge, also when the edge itself already reaches the APU one M-cycle late. DocBoy `double_speed_apu_ch2_volume_sweep_*` and `speed_switch_to_double_apu_ch2_volume_sweep_*` pin it for CH2 on CPU-CGB-D. [inference] CH1, CH4, and CPU-CGB-E follow the same rule, as in SameBoy.
- An envelope finishes when the volume clock falls after it rose with the volume already at the end of its range (`15` going up, `0` going down). Only a trigger starts it again.
- [hardware fact] On DMG-family models a live `NRx2` write changes the direction and pace of the running envelope without a trigger, so pace `0` freezes the volume. [inference] The counter and the volume clock follow the CGB rules above. The volume itself moves only for a write of increase with pace `0`, by one step, and only when the old pace was also `0`. Gambatte `sound/ch2_init_env_counter_timing_*` and `ch2_init_reset_env_counter_timing_*` pin both rules; the rest of the DMG zombie-mode matrix is not modeled. Native-CGB live `NRx2` writes use the shared CGB matrix for pace and direction changes. On CPU-CGB-C and older the write reaches the volume as `old -> FF -> new`, so the matrix applies twice.
- [hardware fact] An `NR52` power-on takes effect one M-cycle after the write in both CPU speeds, so it already sees a `DIV-APU` signal that rises inside that M-cycle. Gambatte `sound/ch2_late_reset_nr52_2b`, `ch2_late_reset_nr52_ds_2b`, and `ch2_init_reset_env_counter_timing_7` pin it.
- [hardware fact] A trigger reaches the envelope `4` APU clocks after the `NRx4` write, so a step `6` edge inside that window does not decrement the counter that the trigger loads. Gambatte `sound/ch2_init_reset_env_counter_timing_11` (DMG) and `_15` (CGB) pin it for CH2 at normal speed. [inference] CH1, CH4, and double speed follow the same rule in APU clocks.
- `PCM12` / `PCM34` on CPU-CGB-C and older return `0` for a channel when the read lands in the same `2` MHz APU step in which its timer raises the digital output from zero. CH1 and CH2 do it in both CPU speeds, CH4 only in normal speed, and CH3 never. The DAC input is not affected.
- The CPU-CGB-C-and-older rules in this document (`PCM12` / `PCM34`, `NRx2`, `NR10`, `NR43`, and double-speed CH4 starts) follow SameBoy's model. SameSuite confirms on that hardware only the `NRx3` period-write window (`channel_1_freq_change_timing-cgb0BC`), which also depends on the `PCM12` rule.
- Save states must serialize hidden APU phase and output-path state that affects continuation, including frame-sequencer state, APU clock phase, HPF state, DAC fade state, channel fast timers, CH1 sweep pipeline state, CH3 buffered sample state, and CH4 live-write phase state.

## CH1 and CH2 pulse channels

- CH1 and CH2 share a pulse-channel primitive for duty, period timer, length, envelope, DAC state, active state, first-trigger-after-power-on behavior, trigger delay, DAC-off stopped-generator latch, period-write delay, and low frequency-timer phase preservation on trigger.
- Pulse waveform state is an `8`-step duty sequence. Retriggering resets the period timer but does not reset the duty step; powering off the APU resets pulse duty state.
- Live `NR11` / `NR21` duty writes update the length load immediately but defer the effective duty change until the current pulse sample finishes and the next duty-step boundary is reached.
- Triggering from inactive state suppresses output until the first real duty-step advance; active retriggers keep current phase and apply only the restart delay.
- [hardware fact] At normal speed the start delay is `8` T-cycles from inactive and `4` T-cycles on an active retrigger, on DMG as on CGB. Gambatte `sound/ch1_duty0_pos6_to_pos7_timing_1`, `ch1_duty0_to_duty3_pos3_0`, and `ch1_init_pos_*` pin it on DMG.
- `NR13`/`NR14` and `NR23`/`NR24` form `11`-bit period values. Period writes normally take effect after the current sample boundary; native-CGB keeps an additional short just-sampled window where an `NRx3` or non-trigger `NRx4` write reloads the generation timer from the new period. CPU-CGB-D and CPU-CGB-E keep that window open one APU clock longer than every other revision, AGB included.
- In double speed, the start delay of an inactive CGB pulse channel depends on the phase of the `1` MHz generator clock that `NR52` power-on aligns. For triggers on the clock and half a period after it, the delay is `24` and `20` T-cycles on CPU-CGB-C and older, and `16` and `20` on later revisions, as in SameBoy.
- [hardware fact] On CPU-CGB-C, retriggering an active pulse channel does not always cancel the period in progress: a duty step due inside the restart delay still happens. The model counts a step due in the next `3` APU clocks at normal speed and in the next `4` at double speed, which are fitted to the ROMs. Gambatte `speedchange/speedchange*_ch1_*duty0_pos6_to_pos7_timing*` and `sound/ch1_duty0_pos6_to_pos7_timing_ds_*` show it together with the start delay above. At normal speed an unshifted CPU cannot see it: the channel and the CPU share one M-cycle grid until a speed switch separates them. [inference] The model applies the rule to every revision up to CPU-CGB-C and to CH2, and not to later revisions at normal speed.
- [hardware fact] On CPU-CGB-D in double speed, the restart delay of an active pulse channel depends on the `1` MHz generator clock: `8` T-cycles for a retrigger on the clock and `16` for one halfway through it, and in the second case a duty step due in the next `2` APU clocks still happens. A retrigger before the period timer has counted once starts the channel over with the delay of an inactive one. DocBoy `double_speed_apu_ch1_retrigger_same_period_75_*` pins it for CH1. [inference] CH2, CPU-CGB-E, and AGB follow the same rule.
- [hardware fact] On CPU-CGB-D, retriggering an active pulse channel also moves the duty step when bit `10` is clear both in the new period and in the `1` MHz periods left on the timer. DocBoy `double_speed_apu_ch1_period_sweep_change_period_nr14_during_recalc_delay12243_period_*` shows it. [inference] As in SameBoy, CPU-CGB-E does the same, other revisions do not, and a retrigger right after a duty step does not count.
- CH1 owns sweep state: timer, enable flag, shadow period, restart hold, and one calculation/reload pipeline that every model shares. CH2 must not carry sweep-only state.
- [hardware fact] The sweep unit does not calculate at once. A sweep clock writes the period back and starts a reload of two `2` MHz ticks; the reload loads the increment (`period >> shift`) and the shifter then takes one `1` MHz clock for each shift step before the overflow check. A trigger waits two to four `1` MHz clocks before the same shift steps. DocBoy `ch1_period_sweep_*` pins the stages on DMG and CPU-CGB-D.
- [hardware fact] In double speed the reload takes three ticks, or four when the sweep clock lands on an odd APU clock, and loads the increment one tick before the shifter starts. DocBoy `double_speed_apu_ch1_period_sweep_*` pins it.
- [hardware fact] A trigger needs some time to reach the sweep unit. A sweep clock up to `4` APU clocks after the `NR14` write on DMG and CPU-CGB-D, and up to `8` on CPU-CGB-C, comes too early for the new trigger and does not count. Gambatte `sound/ch1_init_reset_sweep_counter_timing_4` (DMG) and `_10` (CPU-CGB-C) and DocBoy (CPU-CGB-D) pin it. [inference] Every other CGB and AGB revision behaves like CPU-CGB-C, as in SameBoy.
- [hardware fact] A sweep clock that finds the shifter still busy has no increment to add, so it writes back `0` for the period of a trigger that has not finished its first calculation. DocBoy shows it on DMG and CPU-CGB-D.
- [hardware fact] During the first tick of the reload that follows a writeback, an `NR13` write and the period bits of an `NR14` write are lost. Later writes in the reload still feed the next increment.
- [hardware fact] With shift `0` the sweep recalculation completes together with the reload, so an overflow disables CH1 at once. Gambatte `sound/ch1_init_reset_sweep_counter_timing_nr52_2` reads the channel already off on DMG.
- [hardware fact] DMG adds an extra carry in the overflow check of every calculation but the one that a trigger starts, so `0x7FF` already overflows there. CGB never adds it.
- CH1 sweep addition overflow disables CH1; decreasing sweep is not a symmetric underflow shutdown path. The second overflow check after a writeback remains explicit and must not be collapsed into a later ordinary sweep tick.
- An `NR10` write that leaves negate clear feeds the adder again and disables CH1 when the sum exceeds `0x7FF`. DMG adds the live operands with the carry above. CGB adds the operands of the last completed calculation, with a carry when the old value held the negate bit; CPU-CGB-C and older always carry.
- [hardware fact] On CGB, an `NR10` write before the reload loads its increment also restarts the sweep pace, and a shift that goes from `0` to non-zero writes the period back at once. DocBoy `ch1_period_sweep_change_pace_*` and `ch1_period_sweep_change_step_*` pin it on CPU-CGB-D.
- [hardware fact] An `NR10` write that starts a stopped shifter also takes one step off a pending calculation, and in double speed a write that stops it half a `1` MHz clock before the last step cannot cancel that step. On DMG the first rule applies to every write; on CGB both apply only to writes that land halfway through a `1` MHz clock, which needs double speed.

## CH3 wave channel

- CH3 is a distinct wave channel, not a pulse channel with a different waveform. It owns `NR30`-`NR34`, `16` bytes of wave RAM, `32` packed 4-bit samples, `sample_index`, `sample_buffer`, output level, period timer, length counter, DAC state, and active state.
- CH3 digital output comes from the sample buffer after `NR32` attenuation, not from a fresh wave-RAM read at mix time. `NR32 = 00` mutes digitally; `01`, `10`, and `11` output unshifted, half, and quarter sample levels respectively.
- CH3 trigger does not refill the sample buffer immediately. After APU power-on the buffer starts at digital `0`; the first post-trigger visible sample follows the hardware first-sample/startup delay rather than immediately replaying wave-table sample `0`.
- The CH3 sample buffer holds the whole wave-RAM byte, and `sample_index` selects the nibble that plays. A trigger resets the index but not the buffer, so a retriggered channel plays the high nibble of the last byte until the first fetch, even when the low nibble was playing.
- [hardware fact, CGB] An `NR30` or `NR34` write can land on the APU step just before a fetch, and that fetch still happens with a different address. After a retrigger it reads wave-RAM byte `0`. After a DAC power-off it reads the byte that the CPU bus selects: the low nibble of the next address the CPU drives, which is the next opcode fetch. The channel is silent by then, so the byte is only heard after the next trigger. DocBoy `ch3_disable_channel_while_sampling_*` and `double_speed_apu_ch3_retrigger_*` show both. [inference] The model applies them to DMG-family models too, like SameBoy, and leaves the DAC power-off case out on AGB.
- CH3 fast timing runs at the wave-channel sample-fetch cadence and only reads wave RAM while the channel is active. Inactive timing must not preload the sample buffer.
- DMG-family active wave-RAM reads/writes are only honored on the exact internal fetch T-cycle; outside that window reads return `0xFF` and writes are ignored. CGB-family active wave-RAM accesses redirect to the byte currently being read, except for the AGB GB/C compatibility profile where active wave-RAM reads return `0xFF` and writes are ignored; inactive access remains ordinary indexed wave RAM.
- DMG-family retrigger corruption is explicit and model-gated. It depends on the exact internal byte-read position: bytes `0..=3` use the special first-byte overwrite, while bytes `4..=15` copy the documented aligned 4-byte block into the first four wave-RAM bytes.

## CH4 noise channel

- CH4 is a distinct LFSR/noise channel, not random output or a cached pseudo-random table. It owns `NR41`-`NR44`, length, envelope, DAC state, active state, visible noise signal state, decoded `NR43`, LFSR state, and hidden live-write phase state.
- The LFSR step calculates feedback from bits `0` and `1`, writes the feedback into bit `15`, optionally copies it into bit `7` in short-width mode, shifts right, and resolves digital output from the output bit plus current envelope volume.
- `NR43` decodes into clock shift, width mode, and divider code. Divider code `0` means the documented `0.5` divisor; shifts `14` and `15` suppress ordinary LFSR clocks rather than acting as very slow noise.
- CH4 keeps an explicit visible noise-signal block and a hidden `14`-bit live-write phase block. The hidden block tracks alignment, subphase, counter countdown, reload seam, background-counting state, delayed DMG start, and the last pass/action trace so live `NR43` behavior stays local to CH4 instead of leaking into mixer or frontend code.
- For DMG/pre-`CGB-D`, the hidden counter is the authoritative phase source for ordinary LFSR stepping and live `NR43` seams. CPU-CGB-0 through CPU-CGB-C use the same staged profile as DMG, and also stage writes that keep the clock shift, which the DMG path skips. CPU-CGB-D, CPU-CGB-E, and AGB use a direct `old -> new` profile with their own alignment offsets.
- DMG-family live `NR43` writes use a staged `old -> bus-high -> new` model with an optional low-shift follow-up and an explicit reload-seam pass. Each pass records source/destination value, shift, selected counter bit, action, and LFSR before/after so traces can localize audible changes without ROM-specific guards.
- CH4 trigger initializes length/envelope/LFSR/timer state through one explicit operation. In double speed, CPU-CGB-C and older seed the hidden counter with different start offsets. DMG-family triggers that land on a non-zero hidden alignment take the delayed-start seam; the delayed trigger still materializes even when the current shift suppresses ordinary noise clocks.
- [hardware fact] On CPU-CGB-D a retrigger of the active channel clears the LFSR but does not reload the counter at once. `NR44` triggers are sampled on a `1` MHz clock, the reload comes on the first `1` MHz edge at least two `2` MHz steps after the write, and the counter keeps counting until then without moving the LFSR. A count due on the reload step is lost. After the reload, dividers `1` to `7` count on `512` kHz edges and divider `0` counts four `2` MHz steps later.
- [hardware fact] A trigger one `1` MHz slot after an accepted one does not restart the counter, a trigger two slots after it acts one slot late, and from three slots on it acts normally. Divider `0` reloaded on a `512` kHz edge first counts `32` steps later instead of `4`; the likely cause is that the divider misses its reload and wraps. Divider `1` started from silence on a `512` kHz edge counts for the first time one period late, and that first count survives a reload on the same step.
- [hardware fact] On CPU-CGB-D, when `NR43` leaves divider `0`, the count in progress still ends on the `1` MHz clock and the new divider starts on the next `512` kHz edge.
- DocBoy `double_speed_apu_ch4_retrigger_*`, `double_speed_apu_ch4_double_retrigger_*`, and `double_speed_apu_ch4_change_divider0_to_3_*` pin the three rules above, including the `double_retrigger` rows that upstream disables because DocBoy itself does not pass them. Double speed is where the CPU can write on every `2` MHz step. [inference] Normal speed, CPU-CGB-E, and AGB follow the same rules; the SameSuite CH4 rows still pass on CPU-CGB-E. SameBoy models the later retriggers with fixed offsets and notes that a retrigger right after a start behaves differently. DMG and CPU-CGB-C and older keep their own offsets.
- [inference, from SameBoy] On CPU-CGB-D and later, a start from silence with divider `0` on an odd `2` MHz step comes two steps earlier when the background counter was already running.
- Switching between `15`-bit and `7`-bit modes must affect live LFSR state. Lock-up is a real LFSR state, not `channel_active = false`; retriggering exits lock-up by reinitializing the LFSR.

## Startup and model policy

- `SkipBoot` and `RealBoot` must enter the APU through the centralized startup state described in [`BOOT-ROM.md`](BOOT-ROM.md), not through scattered per-register reset literals.
- Direct-start state currently guarantees visible `NRxx` ownership, powered state, wave-RAM startup policy, `DIV-APU` / frame-sequencer phase, active mask reconstruction, the CH1 state that the boot chime leaves (volume `0`, period `$7C1`, duty step, and period timer), and cleared runtime-only helper state. Do not claim unresolved boot-handoff state such as HPF history, CH3 sample-buffer continuity, or CH4 LFSR/noise-timer continuation as solved.
- Wave RAM contents remain under explicit startup policy. Deterministic zeroed contents are a tooling policy unless real boot evidence selects another policy, such as the CGB RealBoot alternating pattern.
- Model and revision gates must remain explicit: DMG-family behavior, native CGB behavior, CGB compatibility behavior, and deferred revision-specific exceptions should not be collapsed into one `ConsoleModel` shortcut when observable behavior differs.

## Validation

- Keep local APU tests near the implementation under `crates/gb-core/src/apu/tests*.rs` and cross-machine/integration tests under `crates/gb-core/tests/apu*.rs` when behavior crosses public machine APIs.
- Maintain promoted ROM coverage for Blargg `dmg_sound 01..12` through the ROM-suite flow documented in [`../info/ROM-SUITES.md`](../info/ROM-SUITES.md). Add or promote CGB/APU rows only when they have stable machine-readable pass/fail or retained artifact expectations.
- Required shared coverage: MMIO readback/write gating, `NR52` power, `DIV-APU` edges, frame-sequencer clocks, channel-active versus DAC-enabled state, DAC/mixer/HPF output, host capture independence, save-state continuation, and startup state.
- Required pulse coverage: duty timing, duty-write delay, first-trigger suppression, trigger delay, period-write delay, DAC-off trigger behavior, length/envelope clocks, live `NRx2` writes, extra length clocks, CH1 sweep writeback/overflow/restart seams, and preserved timer phase on trigger.
- Required CH3 coverage: wave RAM MMIO policy, buffered sample behavior, first-sample startup, period-write delay, `NR32` attenuation, DAC-off trigger behavior, length expiry, DMG active-access windows, and DMG retrigger corruption.
- Required CH4 coverage: decoded `NR43`, clock suppression, hidden counter phase, delayed trigger seam, live-write pass traces, LFSR stepping, width-mode transitions, lock-up/retrigger recovery, DAC-off trigger behavior, length/envelope clocks, and shift-`14` / `15` handoff.
- Desktop trace helpers such as `GB_CYCLE_DESKTOP_TRACE_PATH`, `GB_CYCLE_DESKTOP_CH4_NR43_TRACE_PATH`, and `GB_CYCLE_DESKTOP_CH4_STARTUP_TRACE_PATH` are investigation aids only; they must observe the same core state without changing APU timing.

## Pitfalls

- Do not clock hardware from host sample rate, host callbacks, SDL queue size, or WAV recording cadence.
- Do not hide `DIV-APU` or frame-sequencer behavior behind backend callbacks.
- Do not treat `NR50` volume `0` as mute or `NR51` as a global mute mask.
- Do not collapse DAC, routing, master volume, HPF, and host normalization into one stateless gain stage.
- Do not confuse channel-active state, DAC-enabled state, and audible output.
- Do not let frame-sequencer clocks drive fast waveform/sample/noise timers.
- Do not make CH3 a generic wavetable detached from wave-RAM MMIO and sample-buffer timing.
- Do not make CH4 random output detached from `NR43`, LFSR state, width mode, hidden counter phase, and lock-up behavior.
