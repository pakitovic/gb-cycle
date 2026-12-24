# SERIAL

## Scope

Own serial transfer registers, bit-level transfer state, clocking behavior, link-port-visible state, and the narrow signal boundary to anything connected on the far side of the handheld's external port. Do not own printer protocol state, cable / adapter topology, shared multi-console scheduling, or host networking / transport APIs.

## External-port layering baseline

Keep these layers distinct:

- `serial hardware`: the per-console controller that owns `SB`, `SC`, transfer state, bit shifting, and serial IRQ timing
- `external-port attachment`: what is physically connected to one console's port, such as nothing, a printer, a `DMG-04` cable endpoint, or a `DMG-07` adapter uplink
- `serial endpoint`: the immediate per-console signal boundary that provides incoming bits, external slave clocks, and disconnected/open-line behavior to the serial controller
- `linked session`: any owner that must coordinate multiple `Machine` instances and cable / adapter topology on one shared T-cycle timeline

The serial subsystem only owns the first layer and consumes the third. It must not silently absorb the second or fourth into ad hoc local state.

The default external-port attachment is `None` / disconnected. Printer, `DMG-04`, and `DMG-07` attachment must be selected explicitly by a frontend, harness, or tool.

## Hardware model

Keep hardware serial state explicit even if link support is stubbed initially. Model the serial port as a peripheral that shifts one bit per serial clock rather than as an atomic byte send/receive helper. Keep these concerns distinct:

- the outgoing byte currently staged for transmission
- the incoming bits accumulated so far
- how many bits have been shifted in the current transfer
- whether transfer has been requested versus whether it is actively advancing
- whether the clock source is internal or external
- whether a peer or cable endpoint is connected, disconnected, looped back, or script-driven

## Responsibilities

- `SB` and `SC` behavior
- transfer progress state
- bit-level shifting state and clocking
- serial-endpoint boundary toward the active external-port attachment or linked session
- interrupt signaling at transfer completion

## Registers / MMIO

- `SB` at `FF01`
- `SC` at `FF02`

## Serial MMIO contract baseline

- `SB` and `SC` should remain owned by the serial subsystem rather than by a generic MMIO array.
- `SB` is the only shift register: it holds the outgoing bits that are left and the incoming bits received so far. During an active transfer it therefore reflects the live shifted state rather than staying frozen until completion.
- `SC` should remain a mixed register in the architectural sense: writable control bits plus model-dependent readback policy for non-functional fields.
- For the current DMG-family baseline, `SC` bits `6..=1` should read back as `1`, while bit `7` reflects transfer requested/in-progress state and bit `0` reflects the selected clock mode.
- For native CGB mode, `SC.1` is a functional high-speed internal-clock latch; it reads/writes as the latch only when `ConsoleModel::GameBoyColor` is running `OperatingMode::Cgb`, while DMG-family models and CGB-family `GbCompatible` mode keep `SC.1` non-functional and reading high.
- `SC.7` should express transfer requested / transfer in progress semantics, not a decorative latched bit or a "transfer finished" flag.
- `SC.0` should select internal versus external clock semantics.
- In DMG mode, `SC.1` should not expose functional high-speed behavior; keep that bit reserved for future CGB extension rather than activating undocumented DMG behavior.
- In DMG mode, `SC.0 = 1` means master mode with internal clock, while `SC.0 = 0` means slave mode waiting for external clock pulses.
- Writing `SC.7 = 1` must arm or start a transfer, but it must not complete the transfer instantly; completion still requires `8` serial clock edges.
- When serial transfer is modeled with shifting precision, `SB` reads during an active transfer should be able to reflect the in-progress shifted value rather than a frozen pre-transfer byte.

## Bit-shift transfer baseline

- The serial controller should keep explicit transfer state such as the `SOUT` level, incoming data in progress, bits shifted so far, and whether transfer is merely requested or actively advancing.
- On each serial clock, one bit should leave from the MSB side of the outgoing shift path and one incoming bit should enter on the LSB side.
- `SB` should therefore evolve during the transfer as the shift register content changes bit by bit.
- After the eighth shift, `SB` should contain the fully received byte.
- [hardware fact] There is no separate outgoing byte. A transfer that starts without a new `SB` write sends what `SB` holds, which is the byte received in the previous transfer (the DMG-CPU B netlist in [dmg-sim](https://github.com/msinger/dmg-sim/blob/786f8c8aaac7ae507eac2a59f2a7d3d5e91dfe66/dmg_cpu_b/dmg_cpu_b.sv); SameBoy and DocBoy agree). The Pan Docs remark that "the last one will go out again" does not describe the circuit.

## Port line baseline

- [hardware fact] The shift clock is high while no transfer is armed (`SC.7 = 0`). While one is armed it follows `SCK`, which a master drives from its internal clock. The facts in this section come from the DMG-CPU B netlist in [dmg-sim](https://github.com/msinger/dmg-sim/blob/786f8c8aaac7ae507eac2a59f2a7d3d5e91dfe66/dmg_cpu_b/dmg_cpu_b.sv): cells `cave`, `dawa`, `elys`, `etaf`, `coty`, `kexu`, and `kujo`.
- [hardware fact] When the shift clock falls, a flip-flop copies `SB.7` to `SOUT`. When it rises, `SB` shifts and takes `SIN` as bit `0`. An `SB` write in the low half of the clock therefore changes later bits but not the one already on the line.
- [hardware fact] That flip-flop drives `SOUT` at all times. An idle console leaves the last bit it sent on the line, or `0` if it has sent nothing since reset.
- [hardware fact] Because the clock is gated by `SC.7`, a console that has not armed a transfer neither shifts nor changes `SOUT` when `SCK` moves.
- [hardware fact] A slave that arms while `SCK` is low sees a falling edge at once. One that stops, or selects the internal clock, while `SCK` is low sees a rising edge and shifts `SB` once.
- [inference] CGB and SGB2 are assumed to have the same port circuit, since the netlist covers only the DMG.

## Master and slave clock baseline

- In DMG master mode, starting a transfer with `SC.7 = 1` and `SC.0 = 1` should cause the serial subsystem to generate `8` internal serial clock pulses.
- On DMG the internal serial clock rate is `8192` Hz: one bit every `512` CPU T-cycles.
- [hardware fact] The divider counts CPU T-cycles, so double speed doubles every rate without selecting another bit: `8192` Hz at normal speed and `16384` Hz at double speed with `SC.1 = 0`, `262144` Hz and `524288` Hz with `SC.1 = 1`.
- [hardware fact] The internal serial clock has no counter of its own. Each falling edge of a bit of the timer divider toggles it: bit `7`, or bit `2` with the CGB high-speed clock. A falling edge of the serial clock itself then shifts one bit.
- [hardware fact] Writing `SC` drives the serial clock low. The first bit of a transfer therefore ends on the second divider edge after the write, `257` to `512` T-cycles later (`9` to `16` with `SC.1`), and the eighth bit ends `7` full periods after that (Gambatte `serial/start_wait_*` and `nopx*`).
- [hardware fact] If an `SC` write drops a high serial clock during an internally clocked transfer, that edge still shifts `SB` once. The aborted transfer does not complete, even on its eighth bit, and a restarted transfer counts eight new bits (DocBoy `serial_abort_*`, `serial_restart_*`, `serial_change_from_master_to_slave_sb`). [hardware fact] That edge also reaches `SCK`, so it clocks a linked slave, whose bit counter keeps counting (same netlist: the `SCK` pad follows the gated shift clock).
- [hardware fact] Any divider reset, from a `DIV` write or a CGB speed switch, is a falling edge when the selected bit was set. It then clocks the transfer early, and it delays the transfer when the bit was clear (Gambatte `serial/*div_write*`).
- In slave mode with `SC.0 = 0`, arming the port with `SC.7 = 1` should not advance transfer progress on its own.
- In slave mode, transfer progress should occur only when external clock pulses are delivered through the peer or link-endpoint boundary.
- External serial clocks should remain allowed to arrive at non-uniform intervals; do not hard-code a fixed cadence for slave-mode progress.
- External serial clocks do not consume `SC.1`; CGB high-speed mode affects only internally clocked master transfers.
- If no external clock pulses arrive in slave mode, the transfer should remain pending indefinitely rather than timing out inside the emulation core.
- External clock pulses that arrive while slave mode is not armed with `SC.7 = 1` should be discarded rather than buffered and replayed into a later transfer.

## Peer / link-endpoint boundary baseline

- The serial core should remain separate from whatever lives on the other side of the cable.
- Use an explicit peer or link-endpoint abstraction for incoming bits, external clock pulses, and disconnected-state behavior.
- The serial controller must not assume a second emulated Game Boy is always connected.
- The immediate serial-endpoint boundary is narrower than attachment ownership: printer protocol state, `DMG-04` cable routing, `DMG-07` adapter state, and multi-machine session scheduling belong outside the local serial controller even if they ultimately drive this boundary.
- A `DMG-07` adapter reaches serial only as externally supplied slave-clock pulses and staged incoming bits. Ping packets, status tracking, transmission buffering, and adapter-port identity belong to the link topology, not to `SB` / `SC` logic.
- The peer boundary should support at least:
  - disconnected state
  - loopback or echo-style testing
  - scripted or deterministic test peers
  - future real emulator-to-emulator or transport-backed peers
- Frontends and tools should not write received bytes directly into `SB`; they should interact through the peer or link-endpoint abstraction.

## Disconnected-cable baseline

- The design should support an explicit disconnected peer state.
- For the current DMG-focused scope, a stable disconnected input should read as logical `1` on incoming bits, causing received bytes in master mode to tend toward `0xFF`.
- Do not treat disconnected behavior as proof that every historical analog edge case is already modeled; keep any finer analog disconnect transition behavior out of the initial DMG scope unless later evidence requires it.

## Serial interrupt baseline

- Serial interrupt request should happen only when the eighth shift completes, not when software writes `SC.7`.
- On transfer completion, `SC.7` should clear automatically and the serial interrupt should be requested through the shared interrupt-controller path.
- The serial subsystem should not jump to vector `0x58` directly; it should only raise the ordinary serial interrupt request.
- The request lands on the last T-cycle of a CPU M-cycle, like a timer request, so an opcode fetch that ends there already samples it. [`INTERRUPTS.md`](INTERRUPTS.md) owns the races between that request and an `IF` clear.

## Scheduler integration baseline

- External serial clock pulses, peer-provided input bits, and other link-endpoint events should enter the core as timestamped events for a specific T-cycle before serial hardware advances for that cycle.
- In the current `Machine` host API, externally queued slave-clock pulses may be buffered between T-cycles, but they must cross into serial hardware only during scheduler phase `1` (`ExternalEventIngress`) so the retained trace chronology matches the shared timeline.
- Once a host pulse crosses that ingress boundary, the serial subsystem should accept it only if slave transfer state is already armed for that same shared timeline point; pulses that arrive while idle should be dropped instead of being banked for a future `SC.7` write.
- If the shared scheduler is currently held in the repo's DMG-family `STOP` gate, externally supplied serial clocks should also be dropped at ingress rather than retained and replayed after the later wake event.
- After that ingress point, serial shift work should happen as part of the shared autonomous-peripheral phase on the same T-cycle timeline.
- On the T-cycle that completes the eighth shift, the serial subsystem should update live `SB`, clear `SC.7`, and emit its completion request so the interrupt controller can aggregate it into `IF` in that same cycle.
- The scheduler must not defer serial-completion visibility to the end of an instruction, scanline, or video frame.

## Timing / accuracy requirements

- Transfer timing and completion signaling should remain explicit.
- Serial progress should remain compatible with the shared T-cycle timing model of the core.
- In DMG master mode, the `8192` Hz serial clock must derive from the emulated machine timeline rather than from host sleeps or wall-clock timers.
- In slave mode, externally supplied clock pulses must be injectable at precise points on that same shared timeline.
- `SB`, `SC`, and the serial interrupt request should become visible at the exact transfer-completion point rather than through a deferred end-of-instruction cleanup.
- Serial start and serial completion are distinct events: writing `SC.7` arms or starts transfer state on the access T-cycle, while completion visibility belongs only to the later eighth-shift T-cycle.
- The serial clock needs no startup phase of its own. The timer divider at `PC = 0x0100` gives the interrupt window that Mooneye `boot_sclk_align` expects.

## Dependencies

- bus/MMIO wiring
- interrupt controller
- T-cycle scheduler or clock source
- serial-endpoint boundary supplied by an external-port attachment or linked session owner

## Primary references

- Pan Docs serial sections

## Tests

- register semantics tests
- completion and interrupt timing tests
- tests for `SC.7` start/in-progress and completion-clears behavior
- tests for `SC.0` internal-clock versus external-clock behavior
- tests for bit-by-bit `SB` evolution during active transfer
- tests for master-mode DMG transfer timing at `8192` Hz
- tests that slave-mode transfer does not progress without externally injected clocks
- tests for disconnected-peer behavior returning incoming `1` bits and tending toward `0xFF`
- tests for loopback or scripted-peer integration without direct MMIO byte injection
- tests that serial completion requests the interrupt through `IF`
- tests that transfer-complete `SB` update, `SC.7` clear, and serial request occur together on the eighth-shift T-cycle

## Implementation notes for this repo

- Keep the hardware serial model separate from link backends.
- Let bus/MMIO wiring expose `SB` and `SC` at their mapped addresses while the serial subsystem owns transfer semantics.
- Keep one explicit serial-owned source of truth for:
  - `SB`
  - `SC`
  - transfer-active or transfer-requested state
  - selected clock mode
  - bits shifted
  - the level of the `SOUT` flip-flop and of the `SCK` input
  - internal serial clock level and the last divider value it followed
  - optional connected peer or endpoint
- Keep `SB` as the only copy of the outgoing data, and keep the `SOUT` level as explicit state that survives the end of a transfer.
- Request the serial interrupt through the shared interrupt-controller path instead of reaching into CPU interrupt state directly.
- Direct-boot startup values for `SB` and `SC` should come from the centralized post-boot snapshot rather than from serial-local guessed reset defaults.
- Direct-boot and `RealBoot` hand serial the startup divider of the timer, so the first divider edge after boot is not missed or invented.
- Keep disconnected, loopback, scripted, and future transport-backed peers behind one narrow serial-peer boundary so the core stays transport-agnostic.
- Keep printer protocol state, `DMG-04` / `DMG-07` topology state, and linked multi-console scheduler ownership outside the serial subsystem; those owners should drive the narrow serial-endpoint boundary instead of being folded into `SB` / `SC` logic.
- The `DMG-07` adapter should still look like an external-clock endpoint from serial's point of view: the adapter owns protocol phase, packet layout, and clock cadence, while serial only shifts on pulses that cross the scheduler ingress boundary while the console is armed in slave mode.
- For `DMG-04`, the `link` session owns passive cable routing and shared-clock propagation, while each console's `external_port` attachment holds the level of its `SIN` line, which the serial controller samples when it shifts.
- `DMG-07` and the printer still present a whole incoming byte and whole clock pulses. A pulse without a low half latches `SOUT` right before the shift.
- The peer boundary is explicit enough to distinguish disconnected input from loopback and to queue external slave-mode clock pulses on the shared timeline, while fuller scripted peers can land later without reopening MMIO ownership or transfer timing.

## Known pitfalls

- treating serial as purely frontend-defined I/O
- treating transfer as an atomic byte exchange instead of a bit-level shift process
- completing transfer immediately on `SC.7` write
- modeling received data as direct writes into `SB` from outside the serial subsystem
- coupling the serial core to a concrete host transport or network API

## Open questions

- what the narrowest peer API is for bit input, external clock pulses, and disconnected state without overfitting to one transport
