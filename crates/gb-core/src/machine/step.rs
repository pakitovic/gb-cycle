use super::{
    Machine, MachineStepObserver, MachineStepRegion, NoopMachineStepObserver, PendingExternalEvents,
};
use crate::apu::Apu;
use crate::boot::BootController;
use crate::bus::{
    Bus, BusArbitrationState, BusIoReadView, BusIoWriteView, BusMaster, BusRequester, DmaBusState,
    DmaMemoryRegionImpact,
};
use crate::cartridge::CartridgeSlot;
use crate::cpu::{CpuBusOperation, CpuCore, CpuExecutionState, CpuExternalOperation};
use crate::debugger::{TraceLevel, TraceSink, TraceSubsystem, Tracer};
use crate::dma::{DmaController, DmaCpuClock, VramDmaBurstStart, VramDmaHBlankWindow};
use crate::external_port::{ExternalPort, ExternalPortAttachmentKind};
use crate::interrupts::InterruptController;
use crate::joypad::Joypad;
use crate::model::{ConsoleModel, HardwareRevision, MachineConfig, StartupMode};
use crate::ppu::{Ppu, PpuBusStateSnapshot, PpuDmaOamConflict, PpuStepRegion};
use crate::scheduler::{
    CycleContext, ExternalEvent, InterruptSource, SchedulerPhase, SchedulerSideEffect,
    scheduler_phase_trace_message,
};
use crate::serial::{Serial, SerialTickTelemetry};
use crate::sgb::{SgbHost, SgbVramTransferDisplayState};
use crate::speed::CgbSpeedMode;
use crate::speed::SpeedController;
use crate::timer::Timer;

const CPU_OAM_ADDRESS_START: u16 = 0xFE00;
const CPU_OAM_ADDRESS_END: u16 = 0xFE9F;
const CPU_MMIO_ADDRESS_START: u16 = 0xFF00;
const CPU_MMIO_ADDRESS_END: u16 = 0xFF7F;
const INTERRUPT_FLAG_ADDRESS: u16 = 0xFF0F;
const SGB_HOST_FRAME_T_CYCLES: u64 = 456 * 154;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct PendingPpuMmioWrite {
    pub(super) address: u16,
    pub(super) value: u8,
    pub(super) commit_delay_t_cycles: u8,
}

/// T-cycles between the CPU write and the PPU latching it. `LYC` lands one T-cycle late on every CGB, and the DMG palette registers do so only up to `CPU CGB C`.
pub(super) const fn ppu_mmio_commit_delay_t_cycles(
    address: u16,
    revision: HardwareRevision,
    console_model: ConsoleModel,
    speed: CgbSpeedMode,
) -> u8 {
    if !console_model.is_cgb_family() || !matches!(speed, CgbSpeedMode::Normal) {
        return 0;
    }

    match address {
        0xFF45 => 1,
        0xFF47..=0xFF49 if revision.is_cgb_c_or_older() => 1,
        _ => 0,
    }
}

pub(super) struct RealBootHandoffParts<'a> {
    pub(super) config: &'a mut MachineConfig,
    pub(super) bus: &'a mut Bus,
    pub(super) ppu: &'a mut Ppu,
    pub(super) serial: &'a mut Serial,
    pub(super) speed: &'a mut SpeedController,
    pub(super) sgb_host: &'a mut SgbHost,
    pub(super) boot: &'a BootController,
}

pub(super) fn finalize_cgb_real_boot_handoff_if_needed(
    parts: RealBootHandoffParts<'_>,
    boot_rom_newly_unmapped: bool,
) {
    let RealBootHandoffParts {
        config,
        bus,
        ppu,
        serial,
        speed,
        sgb_host,
        boot,
    } = parts;

    if boot_rom_newly_unmapped
        && !boot.is_boot_rom_mapped()
        && config.startup_mode == StartupMode::RealBoot
        && config.host_platform.is_sgb()
    {
        sgb_host.finish_real_boot_handoff();
    }

    if !boot_rom_newly_unmapped
        || boot.is_boot_rom_mapped()
        || config.startup_mode != StartupMode::RealBoot
        || !config.console_model.is_cgb_family()
    {
        return;
    }

    if let Some(operating_mode) =
        bus.lock_cgb_real_boot_key0_at_handoff(config.compatibility.heuristic_policy)
    {
        config.operating_mode = operating_mode;
        bus.apply_operating_mode_state(operating_mode);
        serial.apply_operating_mode_state(operating_mode);
        speed.apply_operating_mode_state(operating_mode);
        ppu.apply_operating_mode_state(operating_mode);
    }
}

#[inline]
fn address_hits_cpu_oam_window(address: u16) -> bool {
    (CPU_OAM_ADDRESS_START..=CPU_OAM_ADDRESS_END).contains(&address)
}

#[inline(always)]
fn address_is_cpu_mmio(address: u16) -> bool {
    (CPU_MMIO_ADDRESS_START..=CPU_MMIO_ADDRESS_END).contains(&address)
}

fn current_cycle_interrupt_read_mask(context: &CycleContext, ppu: &Ppu, joypad: &Joypad) -> u8 {
    let mut mask = current_cycle_scheduler_interrupt_request_mask(context);
    mask |= ppu.cpu_visible_pending_interrupt_request_mask();
    if joypad.interrupt_request_pending() {
        mask |= InterruptSource::Joypad.mask();
    }
    mask
}

fn current_cycle_scheduler_interrupt_request_mask(context: &CycleContext) -> u8 {
    let mut mask = 0;
    for &source in context.interrupt_requests() {
        mask |= source.mask();
    }
    mask
}

/// Requests raised on this T-cycle that an opcode fetch or an interrupt dispatch ending on it still samples. The CGB family samples at the end of the M-cycle, which also covers the PPU requests.
fn cpu_sampled_current_cycle_request_mask(context: &CycleContext, ppu: &Ppu) -> u8 {
    let divider_clocked = current_cycle_scheduler_interrupt_request_mask(context)
        & (InterruptSource::Timer.mask() | InterruptSource::Serial.mask());
    if ppu.console_model().is_cgb_family() {
        divider_clocked | ppu.pending_interrupt_request_mask()
    } else {
        divider_clocked
    }
}

#[inline]
fn cpu_interrupt_mask_for_if_read(
    address: u16,
    context: &CycleContext,
    ppu: &Ppu,
    joypad: &Joypad,
) -> u8 {
    if address == INTERRUPT_FLAG_ADDRESS {
        current_cycle_interrupt_read_mask(context, ppu, joypad)
    } else {
        0
    }
}

#[inline(always)]
fn cpu_read_arbitration_state(
    address: u16,
    arbitration_states: CpuBusArbitrationStates,
    ppu: &Ppu,
) -> BusArbitrationState {
    if address_hits_cpu_oam_window(address) {
        arbitration_states
            .pre_cpu
            .with_ppu(ppu.cpu_oam_read_bus_state())
    } else {
        arbitration_states.cpu_read
    }
}

#[inline]
fn cpu_write_arbitration_state(
    address: u16,
    arbitration_states: CpuBusArbitrationStates,
    ppu: &Ppu,
) -> BusArbitrationState {
    if address_hits_cpu_oam_window(address) {
        arbitration_states
            .pre_cpu
            .with_ppu(ppu.cpu_oam_write_bus_state())
    } else {
        arbitration_states.cpu_write
    }
}

#[inline]
#[expect(clippy::too_many_arguments)]
fn finalize_cpu_micro_operation(
    cpu: &mut CpuCore,
    bus: &mut Bus,
    apu: &mut Apu,
    ppu: &mut Ppu,
    timer: &mut Timer,
    speed: &mut SpeedController,
    dma: &mut DmaController,
    boot: &BootController,
    bus_states: &mut BusStateCache,
) {
    if let Some(event) = cpu.last_address_event() {
        let arbitration_states = bus_states.cpu_arbitration_states(ppu, dma, boot);
        bus.route_cpu_address_event(event, &arbitration_states.pre_cpu, ppu);
    }

    apu.complete_wave_fetch_from_cpu_bus(cpu.registers().pc);

    let stop_div_reset = cpu.take_stop_div_reset_request();

    if cpu.take_cgb_speed_switch_request() {
        let previous_speed = speed.current_speed();
        let selected_speed = previous_speed.toggled();
        let pauses_cpu = cpu.speed_switch_pause_active();
        if pauses_cpu {
            let _ = speed.begin_prepared_speed_switch();
        } else {
            speed.begin_prepared_unpaused_speed_switch();
        }

        let effects = timer.switch_speed_with_effects(selected_speed, apu.revision(), pauses_cpu);
        if effects.apu_frame_sequencer_edge {
            apu.on_div_apu_edge(previous_speed);
        }

        apu.on_speed_switch(selected_speed);
        if pauses_cpu {
            cpu.set_speed_switch_pause(selected_speed.speed_switch_pause_t_cycles());
            pause_vram_dma_for_speed_switch(cpu, dma, selected_speed);
        }
    } else if stop_div_reset {
        apply_stop_div_reset(apu, timer, speed.current_speed());
    }
}

/// Gambatte `hdma_transition_speedchange_*` measures both directions. A pending request makes the CPU execute the `STOP` padding byte after the pause. A switch to double speed still runs the block, inside the pause. A switch to normal speed holds it until the pause ends.
fn pause_vram_dma_for_speed_switch(
    cpu: &mut CpuCore,
    dma: &mut DmaController,
    selected_speed: CgbSpeedMode,
) {
    if !dma.vram_dma_engaged() {
        return;
    }
    if !dma.vram_dma_requested() {
        dma.enter_cpu_sleep();
        return;
    }
    let holds_request = selected_speed == CgbSpeedMode::Normal;
    cpu.prefetch_stop_padding_byte(holds_request);
    if !holds_request {
        dma.begin_vram_dma_burst(selected_speed, None, VramDmaBurstStart::SpeedSwitchPause);
    }
    dma.enter_cpu_sleep();
}

pub(super) fn cpu_write_targets_ppu_mmio(bus: &Bus, address: u16) -> bool {
    if !address_is_cpu_mmio(address) {
        return false;
    }

    if !Ppu::owns_mmio_register(address) {
        return false;
    }

    let Some(info) = bus.describe_io_register(address) else {
        return false;
    };

    if info.owner() != crate::bus::IoRegisterOwner::Ppu
        || info.implementation() != crate::bus::IoRegisterImplementation::Implemented
    {
        return false;
    }

    match info.availability() {
        crate::bus::IoRegisterAvailability::Shared
        | crate::bus::IoRegisterAvailability::DmgCompatible => true,
        crate::bus::IoRegisterAvailability::CgbOnly => match info.kind() {
            crate::bus::IoRegisterKind::Bcps | crate::bus::IoRegisterKind::Ocps => {
                bus.cgb_extensions_enabled()
                    || bus.operating_mode() == crate::model::OperatingMode::CgbDmgExt
            }
            crate::bus::IoRegisterKind::Bcpd | crate::bus::IoRegisterKind::Ocpd => {
                bus.cgb_extensions_enabled()
            }
            _ => bus.io_register_info_is_live(info),
        },
    }
}

pub(super) fn commit_pending_ppu_mmio_write(
    ppu: &mut Ppu,
    pending: &mut Option<PendingPpuMmioWrite>,
) -> Option<PendingPpuMmioWrite> {
    if let Some(write) = pending.take() {
        ppu.write_register_with_source(
            write.address,
            write.value,
            crate::ppu::PpuRegisterWriteSource::CpuMmioCommit,
        );
        Some(write)
    } else {
        None
    }
}

fn apply_stop_div_reset(apu: &mut Apu, timer: &mut Timer, speed_mode: CgbSpeedMode) {
    let effects = timer.stop_reset_divider_with_effects_for_speed(speed_mode);
    if effects.apu_frame_sequencer_edge {
        apu.on_div_apu_edge(speed_mode);
    }
}

fn observe_machine_step_region<O, R>(
    observer: &mut O,
    region: MachineStepRegion,
    observe: impl FnOnce() -> R,
) -> R
where
    O: MachineStepObserver,
{
    if !observer.records_regions() {
        return observe();
    }

    observer.begin_region(region);
    let result = observe();
    observer.end_region(region);
    result
}

struct MachinePhaseRunner<'a> {
    config: &'a mut MachineConfig,
    cpu: &'a mut CpuCore,
    bus: &'a mut Bus,
    apu: &'a mut Apu,
    ppu: &'a mut Ppu,
    dma: &'a mut DmaController,
    timer: &'a mut Timer,
    serial: &'a mut Serial,
    sgb_host: &'a mut SgbHost,
    speed: &'a mut SpeedController,
    external_port: &'a mut ExternalPort,
    boot: &'a mut BootController,
    interrupts: &'a mut InterruptController,
    joypad: &'a mut Joypad,
    cartridge: &'a mut CartridgeSlot,
    pending_external_events: &'a mut PendingExternalEvents,
    pending_ppu_mmio_write: &'a mut Option<PendingPpuMmioWrite>,
    bus_states: BusStateCache,
}

/// What DMA does on one T-cycle. The writes land after the PPU ticks.
struct DmaStep {
    bus_state: DmaBusState,
    oam_active: bool,
    oam_write: Option<(u16, u8)>,
    oam_held: Option<(u16, u8)>,
    oam_arbitration_state: BusArbitrationState,
    vram_write: Option<(u16, u8)>,
    vram_arbitration_state: BusArbitrationState,
}

#[derive(Debug, Clone, Copy)]
struct CpuBusArbitrationStates {
    pre_cpu: BusArbitrationState,
    cpu_read: BusArbitrationState,
    cpu_write: BusArbitrationState,
}

/// Bus states of the current T-cycle, worked out on first use.
///
/// The CPU leaves the bus alone on most T-cycles, so nothing resolves its arbitration before an access or an address event needs it. The first use must come before anything in the CPU phase changes the PPU, the DMA units, or the boot-ROM mapping.
#[derive(Default)]
struct BusStateCache {
    ppu: Option<PpuBusStateSnapshot>,
    cpu: Option<CpuBusArbitrationStates>,
}

impl BusStateCache {
    fn cpu_arbitration_states(
        &mut self,
        ppu: &Ppu,
        dma: &DmaController,
        boot: &BootController,
    ) -> CpuBusArbitrationStates {
        *self.cpu.get_or_insert_with(|| {
            let ppu_bus_states = *self.ppu.get_or_insert_with(|| ppu.bus_state_snapshot());
            let pre_cpu = BusArbitrationState::default()
                .with_boot_rom(boot.bus_state())
                .with_ppu(ppu_bus_states.owner)
                .with_dma(dma.bus_state());
            CpuBusArbitrationStates {
                pre_cpu,
                cpu_read: pre_cpu.with_ppu(ppu_bus_states.cpu_read),
                cpu_write: pre_cpu.with_ppu(ppu_bus_states.cpu_write),
            }
        })
    }
}

impl MachinePhaseRunner<'_> {
    // Every T-cycle runs this once per phase, and an outlined call costs about 8% more instructions.
    #[inline(always)]
    fn step_phase<S, O>(
        &mut self,
        context: &mut CycleContext,
        tracer: &mut Tracer<S>,
        observer: &mut O,
    ) where
        S: TraceSink,
        O: MachineStepObserver,
    {
        match context.phase() {
            SchedulerPhase::ExternalEventIngress => {
                self.step_external_event_ingress(context, tracer, observer);
            }
            SchedulerPhase::DerivedEdgeResolution => {
                self.step_derived_edge_resolution(context, tracer, observer);
            }
            SchedulerPhase::AutonomousPeripheralTicks => {
                self.step_autonomous_peripheral_ticks(context, tracer, observer);
            }
            SchedulerPhase::BusArbitration => {
                self.step_bus_arbitration(context, tracer);
            }
            SchedulerPhase::CpuMicroOperation => {
                self.step_cpu_micro_operation(context, tracer, observer);
            }
            SchedulerPhase::MmioSideEffectCommit => {
                self.step_mmio_side_effect_commit(context, tracer, observer);
            }
            SchedulerPhase::InterruptAggregation => {
                self.step_interrupt_aggregation(context, tracer, observer);
            }
            SchedulerPhase::CpuWakeInterruptEvaluation => {
                self.step_cpu_wake_interrupt_evaluation(context, tracer, observer);
            }
            _ => {}
        }
    }

    fn step_external_event_ingress<S, O>(
        &mut self,
        context: &mut CycleContext,
        tracer: &mut Tracer<S>,
        observer: &mut O,
    ) where
        S: TraceSink,
        O: MachineStepObserver,
    {
        if !self.pending_external_events.has_pending_work() {
            return;
        }

        observe_machine_step_region(observer, MachineStepRegion::ExternalEvents, || {
            if self.config.host_platform.is_sgb() {
                if let Some(pressed_masks) = self
                    .pending_external_events
                    .take_pending_sgb_joypad_pressed_masks()
                {
                    self.sgb_host.set_player_pressed_masks(pressed_masks);
                    if self
                        .joypad
                        .apply_pressed_mask(self.sgb_host.selected_player_pressed_mask())
                    {
                        context.push_external_event(ExternalEvent::HostInputChanged);
                        tracer.emit_with(TraceSubsystem::Joypad, TraceLevel::Trace, || {
                            self.joypad.scheduler_trace_message(context)
                        });
                    }
                }
            } else if let Some(pressed_mask) = self
                .pending_external_events
                .take_pending_joypad_pressed_mask()
                && self.joypad.apply_pressed_mask(pressed_mask)
            {
                context.push_external_event(ExternalEvent::HostInputChanged);
                tracer.emit_with(TraceSubsystem::Joypad, TraceLevel::Trace, || {
                    self.joypad.scheduler_trace_message(context)
                });
            }

            if self
                .pending_external_events
                .take_external_serial_clock_pulse()
                && !self.clocks_stopped()
                && self.serial.queue_external_clock_pulse()
            {
                context.push_external_event(ExternalEvent::ExternalSerialClock);
                tracer.emit_with(TraceSubsystem::Serial, TraceLevel::Trace, || {
                    self.serial.external_event_ingress_trace_message(context)
                });
            }
        });
    }

    fn step_derived_edge_resolution<S, O>(
        &mut self,
        context: &mut CycleContext,
        tracer: &mut Tracer<S>,
        observer: &mut O,
    ) where
        S: TraceSink,
        O: MachineStepObserver,
    {
        self.speed.tick_t_cycle();
        if !self.clocks_stopped() {
            observe_machine_step_region(observer, MachineStepRegion::Timer, || {
                self.timer
                    .tick_t_cycle_for_speed(context, self.speed.current_speed());
            });
        }
        tracer.emit_with(TraceSubsystem::Timer, TraceLevel::Trace, || {
            self.timer.scheduler_trace_message(context)
        });
    }

    fn step_autonomous_peripheral_ticks<S, O>(
        &mut self,
        context: &mut CycleContext,
        tracer: &mut Tracer<S>,
        observer: &mut O,
    ) where
        S: TraceSink,
        O: MachineStepObserver,
    {
        self.bus.tick_cgb_infrared_t_cycle();

        if !self.clocks_stopped() {
            observe_machine_step_region(observer, MachineStepRegion::Apu, || {
                self.apu
                    .tick_t_cycle_for_speed(context, self.speed.current_speed());
            });

            let mut dma_step = self.dma.requires_t_cycle_tick().then(|| {
                observe_machine_step_region(observer, MachineStepRegion::Dma, || {
                    self.step_dma_transfers(context)
                })
            });
            let dma_bus_state = dma_step
                .as_ref()
                .map_or(DmaBusState::unrestricted(), |step| step.bus_state);
            let dma_oam_active = dma_step.as_ref().is_some_and(|step| step.oam_active);
            let dma_oam_write = dma_step.as_ref().and_then(|step| step.oam_write);
            let dma_oam_conflict = if let Some((address, _)) = dma_oam_write {
                Some(PpuDmaOamConflict::new(address))
            } else if let Some((address, byte)) = dma_step.as_ref().and_then(|step| step.oam_held) {
                Some(PpuDmaOamConflict::held(address, byte))
            } else if dma_oam_active {
                self.last_dma_oam_conflict()
            } else {
                None
            };

            let mut ppu_holds_vram_bus = false;
            if self
                .speed
                .current_speed()
                .lcd_tick_due_at_scheduler_t_cycle(context.t_cycle().get())
            {
                self.tick_ppu_video_domain(
                    context,
                    dma_bus_state,
                    dma_oam_active,
                    dma_oam_conflict,
                    observer,
                );
                ppu_holds_vram_bus = self.ppu.finish_vram_bus_dot();
            }
            let divider = self.timer.system_counter();
            if self.external_port.attachment_kind() == ExternalPortAttachmentKind::None
                && self.serial.external_wait_without_pending_clock()
            {
                let serial_telemetry =
                    observe_machine_step_region(observer, MachineStepRegion::Serial, || {
                        self.serial.tick_external_wait_t_cycle(divider)
                    });
                observer.record_serial_tick(serial_telemetry);
            } else if self.serial.requires_full_t_cycle_tick()
                || self.external_port.requires_t_cycle_tick()
            {
                let serial_telemetry =
                    observe_machine_step_region(observer, MachineStepRegion::Serial, || {
                        let mut serial_telemetry = SerialTickTelemetry::default();
                        if self.external_port.requires_t_cycle_tick() {
                            self.external_port.tick_t_cycle();
                            serial_telemetry.accumulate(SerialTickTelemetry::external_port_tick());
                        }
                        serial_telemetry.accumulate(self.serial.tick_t_cycle(context, divider));
                        if self.external_port.handles_completed_serial_byte()
                            && let Some(output_byte) = self.serial.latest_completed_output_byte()
                        {
                            self.external_port.handle_completed_serial_byte(output_byte);
                        }
                        if self
                            .external_port
                            .requires_serial_peer_refresh_after_t_cycle()
                        {
                            self.serial.set_peer(self.external_port.serial_peer());
                        }
                        serial_telemetry
                    });
                observer.record_serial_tick(serial_telemetry);
            } else {
                self.serial.tick_idle_t_cycle(divider);
            }

            if let Some(dma_step) = &mut dma_step
                && self.dma.vram_dma_loses_byte(ppu_holds_vram_bus)
            {
                dma_step.vram_write = None;
            }
            if let Some(dma_step) = dma_step
                && (dma_step.oam_write.is_some() || dma_step.vram_write.is_some())
            {
                observe_machine_step_region(observer, MachineStepRegion::Dma, || {
                    self.commit_dma_writes(&dma_step);
                });
            }
        } else if self.config.console_model.is_cgb_family()
            && self
                .speed
                .current_speed()
                .lcd_tick_due_at_scheduler_t_cycle(context.t_cycle().get())
        {
            self.tick_ppu_while_stopped(context, observer);
        }

        tracer.emit_with(TraceSubsystem::Dma, TraceLevel::Trace, || {
            self.dma.scheduler_trace_message(context)
        });
        tracer.emit_with(TraceSubsystem::Apu, TraceLevel::Trace, || {
            self.apu.scheduler_trace_message(context)
        });
        tracer.emit_with(TraceSubsystem::Ppu, TraceLevel::Trace, || {
            self.ppu.scheduler_trace_message(context)
        });
        tracer.emit_with(TraceSubsystem::Serial, TraceLevel::Trace, || {
            self.serial.scheduler_trace_message(context)
        });
    }

    /// Advances the CGB PPU while `STOP` halts every other clock. An OAM DMA caught halfway keeps its bus and its OAM word.
    #[inline(never)]
    fn tick_ppu_while_stopped<O>(&mut self, context: &mut CycleContext, observer: &mut O)
    where
        O: MachineStepObserver,
    {
        let dma_oam_active =
            self.dma.oam_bus_state().active_region() == Some(DmaMemoryRegionImpact::Oam);
        let dma_oam_conflict = if dma_oam_active {
            self.last_dma_oam_conflict()
        } else {
            None
        };
        self.tick_ppu_video_domain(
            context,
            self.dma.bus_state(),
            dma_oam_active,
            dma_oam_conflict,
            observer,
        );
        self.ppu.finish_vram_bus_dot();
    }

    /// Advances both DMA units and reads the bytes that they move on this T-cycle.
    #[inline(never)]
    fn step_dma_transfers(&mut self, context: &CycleContext) -> DmaStep {
        let arbitration_state = BusArbitrationState::default()
            .with_boot_rom(self.boot.bus_state())
            .with_ppu(self.ppu.owner_bus_state());
        let cpu_clock = match self.cpu.execution_state() {
            CpuExecutionState::Halted => DmaCpuClock::Halted,
            CpuExecutionState::SpeedSwitchPause { .. } => DmaCpuClock::SpeedSwitchPause,
            _ => DmaCpuClock::Running,
        };
        let vram_bus_state = self.dma.bus_state();
        let work = self.dma.tick_t_cycle_with_cpu_clock(cpu_clock);

        let vram_arbitration_state = arbitration_state.with_dma(vram_bus_state);
        let vram_byte = work.vram.map(|vram_work| {
            let value = vram_work.undriven_source_value().unwrap_or_else(|| {
                self.read_dma_source(context, vram_work.source_address(), &vram_arbitration_state)
            });
            self.dma.record_vram_dma_source_byte(vram_work, value);
            (vram_work, value)
        });

        let oam_bus_state = self.dma.oam_bus_state();
        let oam_arbitration_state = arbitration_state.with_dma(oam_bus_state);
        let oam_write = work.oam.and_then(|oam_work| {
            // Both units share one source address and one data path, and the VRAM DMA wins.
            let (address, value) = if let Some((vram_work, value)) = vram_byte {
                (
                    CPU_OAM_ADDRESS_START | (vram_work.source_address() & 0x00FF),
                    value,
                )
            } else {
                let value = oam_work.source_read_value_override().unwrap_or_else(|| {
                    self.read_dma_source(context, oam_work.source_address(), &oam_arbitration_state)
                });
                (oam_work.destination_address(), value)
            };
            address_hits_cpu_oam_window(address).then_some((address, value))
        });
        let oam_held = self.held_dma_oam_byte(context, &oam_arbitration_state);

        DmaStep {
            bus_state: self.dma.bus_state(),
            oam_active: oam_bus_state.active_region() == Some(DmaMemoryRegionImpact::Oam),
            oam_write,
            oam_held,
            oam_arbitration_state,
            vram_write: vram_byte
                .map(|(vram_work, value)| (vram_work.destination_address(), value)),
            vram_arbitration_state,
        }
    }

    /// The OAM address and the byte that a transfer stopped by `HALT` keeps on the OAM bus.
    fn held_dma_oam_byte(
        &mut self,
        context: &CycleContext,
        arbitration_state: &BusArbitrationState,
    ) -> Option<(u16, u8)> {
        let work = self.dma.oam_work_held_by_halt()?;
        let value = work.source_read_value_override().unwrap_or_else(|| {
            self.read_dma_source(context, work.source_address(), arbitration_state)
        });
        Some((work.destination_address(), value))
    }

    fn read_dma_source(
        &mut self,
        context: &CycleContext,
        address: u16,
        arbitration_state: &BusArbitrationState,
    ) -> u8 {
        self.bus.read_with_t_cycle_context(
            address,
            BusRequester::Dma,
            arbitration_state,
            context.t_cycle(),
            Some(&mut *self.cartridge),
            BusIoReadView {
                apu: Some(&*self.apu),
                timer: Some(&*self.timer),
                serial: Some(&*self.serial),
                dma: Some(&*self.dma),
                boot: Some(&*self.boot),
                interrupts: Some(&*self.interrupts),
                interrupt_flag_pending_mask: 0,
                joypad: Some(&*self.joypad),
                ppu: Some(&*self.ppu),
                speed: Some(&*self.speed),
                ppu_cpu_visible_read: false,
            },
        )
    }

    /// The OAM word that OAM DMA keeps addressed between two byte writes.
    fn last_dma_oam_conflict(&self) -> Option<PpuDmaOamConflict> {
        let progress = self.dma.transfer_progress()?;
        let last_byte = progress.completed_bytes().checked_sub(1)?;
        let address = progress.transfer().destination_address_for_byte(last_byte);
        address_hits_cpu_oam_window(address).then(|| PpuDmaOamConflict::new(address))
    }

    #[inline(never)]
    fn commit_dma_writes(&mut self, step: &DmaStep) {
        let writes = [
            (step.vram_write, &step.vram_arbitration_state),
            (step.oam_write, &step.oam_arbitration_state),
        ];
        for (write, arbitration_state) in writes {
            if let Some((address, value)) = write {
                self.bus.write_with_context(
                    address,
                    value,
                    BusRequester::Dma,
                    arbitration_state,
                    None,
                    BusIoWriteView::default(),
                );
            }
        }
    }

    /// Follows the HBlank periods and hands the bus to a requested VRAM DMA when the CPU can give it up. Returns whether the CPU loses this T-cycle.
    #[inline(never)]
    fn step_vram_dma_request(
        &mut self,
        context: &CycleContext,
        arbitration_states: CpuBusArbitrationStates,
    ) -> bool {
        self.dma.observe_hblank_window(VramDmaHBlankWindow::at_dot(
            self.ppu.owner_bus_state(),
            self.ppu.ly(),
            self.ppu.line_dot(),
            self.ppu.mode0_start_dot(),
            self.speed.current_speed(),
            self.ppu.is_restart_first_line_active(),
        ));
        if self.dma.vram_dma_burst_active() {
            return self.dma.cpu_stall_active();
        }

        if self.cpu.ends_halt_opcode_read() && self.dma.vram_dma_requested() {
            self.prefetch_cpu_opcode(context, arbitration_states);
            return false;
        }
        if !self.cpu.yields_bus_to_vram_dma() {
            return false;
        }
        if self.dma.cpu_sleep_tracked() {
            self.dma.leave_cpu_sleep();
        }
        if !self.dma.vram_dma_requested() {
            return false;
        }

        let fetched_rom_byte = self
            .prefetch_cpu_opcode(context, arbitration_states)
            .filter(|&(address, _)| address < 0x8000)
            .map(|(_, opcode)| opcode);
        self.dma.begin_vram_dma_burst(
            self.speed.current_speed(),
            fetched_rom_byte,
            VramDmaBurstStart::OpcodeFetch,
        );
        true
    }

    /// Reads the next opcode ahead of its execution. Returns the address and the value of the read, if the CPU fetches on this M-cycle.
    fn prefetch_cpu_opcode(
        &mut self,
        context: &CycleContext,
        arbitration_states: CpuBusArbitrationStates,
    ) -> Option<(u16, u8)> {
        let address = self.cpu.prefetch_address()?;
        let arbitration_state = cpu_read_arbitration_state(address, arbitration_states, self.ppu);
        let interrupt_flag_pending_mask =
            cpu_interrupt_mask_for_if_read(address, context, self.ppu, self.joypad);
        let opcode = self.bus.read_with_t_cycle_context(
            address,
            BusRequester::Cpu,
            &arbitration_state,
            context.t_cycle(),
            Some(&mut *self.cartridge),
            BusIoReadView {
                apu: Some(&*self.apu),
                timer: Some(&*self.timer),
                serial: Some(&*self.serial),
                dma: Some(&*self.dma),
                boot: Some(&*self.boot),
                interrupts: Some(&*self.interrupts),
                interrupt_flag_pending_mask,
                joypad: Some(&*self.joypad),
                ppu: Some(&*self.ppu),
                speed: Some(&*self.speed),
                ppu_cpu_visible_read: true,
            },
        );
        self.cpu.store_prefetched_opcode(opcode);
        Some((address, opcode))
    }

    /// A request that `HALT`, `STOP`, or a speed switch held back runs as soon as the CPU clock is back, because the CPU already read its next opcode.
    fn start_held_vram_dma_on_wake(&mut self) {
        if self.dma.cpu_sleep_holds_request()
            && !self.clocks_stopped()
            && !matches!(
                self.cpu.execution_state(),
                CpuExecutionState::Halted | CpuExecutionState::SpeedSwitchPause { .. }
            )
        {
            self.dma.leave_cpu_sleep();
            self.dma.begin_vram_dma_burst(
                self.speed.current_speed(),
                None,
                VramDmaBurstStart::HeldSinceSleep,
            );
        }
    }

    /// `HALT` and `STOP` hide the HBlank periods from HDMA until the CPU wakes.
    fn track_vram_dma_sleep_entry(&mut self) {
        if self.dma.cpu_sleep_tracked() || self.dma.vram_dma_burst_active() {
            return;
        }
        if self.cpu.halt_sleep_started() || self.clocks_stopped() {
            self.dma.enter_cpu_sleep();
        } else if self.cpu.execution_state() != CpuExecutionState::Halted {
            self.cpu.discard_halt_opcode();
        }
    }

    fn tick_ppu_video_domain<O>(
        &mut self,
        context: &mut CycleContext,
        dma_bus_state: DmaBusState,
        dma_oam_active: bool,
        dma_oam_conflict: Option<PpuDmaOamConflict>,
        observer: &mut O,
    ) where
        O: MachineStepObserver,
    {
        let records_regions = observer.records_regions();
        let records_ppu_regions = observer.records_ppu_regions();
        if records_regions {
            observer.begin_region(MachineStepRegion::Ppu);
        }
        #[cfg(any(debug_assertions, test))]
        let ppu_owner_bus_state_before = {
            if records_ppu_regions {
                observer.begin_ppu_region(PpuStepRegion::BusState);
            }
            let ppu_owner_bus_state_before = self.ppu.owner_bus_state();
            if records_ppu_regions {
                observer.end_ppu_region(PpuStepRegion::BusState);
            }
            ppu_owner_bus_state_before
        };
        #[cfg(not(any(debug_assertions, test)))]
        let ppu_owner_bus_state_before = crate::ppu::PpuBusState::default();
        if records_ppu_regions {
            observer.begin_ppu_region(PpuStepRegion::BusSync);
        }
        self.bus
            .sync_video_domain_ownership(ppu_owner_bus_state_before, dma_bus_state);
        if records_ppu_regions {
            observer.end_ppu_region(PpuStepRegion::BusSync);
        }
        if records_ppu_regions {
            observer.begin_ppu_region(PpuStepRegion::BusView);
        }
        let (oam_view, vram_view) = self.bus.video_views(BusMaster::Ppu);
        if records_ppu_regions {
            observer.end_ppu_region(PpuStepRegion::BusView);
        }
        self.ppu
            .set_cpu_double_speed(self.speed.current_speed() == CgbSpeedMode::Double);
        let announced_write = if self.dma.cpu_stall_active() {
            None
        } else {
            self.cpu.announced_write()
        };
        self.ppu.set_announced_cpu_write(announced_write);
        self.ppu.tick_t_cycle_with_observer(
            context,
            oam_view,
            vram_view,
            dma_oam_active,
            dma_oam_conflict,
            observer,
        );
        let ppu_bus_states_after =
            self.ppu_bus_state_snapshot_with_observer(observer, records_ppu_regions);
        let ppu_owner_bus_state_after = ppu_bus_states_after.owner;
        if records_ppu_regions {
            observer.begin_ppu_region(PpuStepRegion::BusSync);
        }
        self.bus
            .sync_video_domain_ownership(ppu_owner_bus_state_after, dma_bus_state);
        if records_ppu_regions {
            observer.end_ppu_region(PpuStepRegion::BusSync);
        }
        if context
            .t_cycle()
            .get()
            .is_multiple_of(SGB_HOST_FRAME_T_CYCLES)
        {
            let sgb_transfer_display = SgbVramTransferDisplayState::new(
                self.ppu.read_register(0xFF40),
                self.ppu.read_register(0xFF42),
                self.ppu.read_register(0xFF43),
                self.ppu.read_register(0xFF47),
            );
            let _ = self
                .sgb_host
                .advance_frame_start(self.bus.debug_vram_bytes(), sgb_transfer_display);
        }
        if records_regions {
            observer.end_region(MachineStepRegion::Ppu);
        }
    }

    fn step_bus_arbitration<S: TraceSink>(
        &mut self,
        context: &mut CycleContext,
        tracer: &mut Tracer<S>,
    ) {
        if !tracer.records_events() {
            return;
        }

        let arbitration_state = self.cpu_bus_arbitration_states().pre_cpu;
        tracer.emit_with(TraceSubsystem::Bus, TraceLevel::Trace, || {
            self.bus
                .scheduler_trace_message(context, &arbitration_state)
        });
        tracer.emit_with(TraceSubsystem::Cartridge, TraceLevel::Trace, || {
            self.cartridge.scheduler_trace_message(context)
        });
    }

    fn step_cpu_micro_operation<S, O>(
        &mut self,
        context: &mut CycleContext,
        tracer: &mut Tracer<S>,
        observer: &mut O,
    ) where
        S: TraceSink,
        O: MachineStepObserver,
    {
        let stop_active_before = self.cpu_stop_active();
        observe_machine_step_region(observer, MachineStepRegion::Cpu, || {
            if self.dma.vram_dma_engaged() {
                let arbitration_states = self.cpu_bus_arbitration_states();
                if self.step_vram_dma_request(context, arbitration_states) {
                    self.cpu.tick_dma_stall_t_cycle();
                    return;
                }
            }

            let cpu = &mut self.cpu;
            let bus = &mut self.bus;
            let apu = &mut self.apu;
            let ppu = &mut self.ppu;
            let dma = &mut self.dma;
            let timer = &mut self.timer;
            let serial = &mut self.serial;
            let sgb_host = &mut self.sgb_host;
            let speed = &mut self.speed;
            let boot = &mut self.boot;
            let config = &mut self.config;
            let interrupts = &mut self.interrupts;
            let joypad = &mut self.joypad;
            let cartridge = &mut self.cartridge;
            let pending_ppu_mmio_write = &mut *self.pending_ppu_mmio_write;
            let bus_states = &mut self.bus_states;

            if !context.interrupt_requests().is_empty() {
                interrupts.drop_held_requests(context);
            }
            cpu.evaluate_current_cycle_interrupt_requests(
                interrupts,
                cpu_sampled_current_cycle_request_mask(context, ppu),
            );

            cpu.tick_t_cycle(|operation| match operation {
                CpuExternalOperation::Bus(CpuBusOperation::Read { address }) => {
                    let arbitration_states = bus_states.cpu_arbitration_states(ppu, dma, boot);
                    let read_arbitration_state =
                        cpu_read_arbitration_state(address, arbitration_states, ppu);
                    let interrupt_flag_pending_mask =
                        cpu_interrupt_mask_for_if_read(address, context, ppu, joypad);

                    let value = bus.read_with_t_cycle_context(
                        address,
                        BusRequester::Cpu,
                        &read_arbitration_state,
                        context.t_cycle(),
                        Some(cartridge),
                        BusIoReadView {
                            apu: Some(apu),
                            timer: Some(timer),
                            serial: Some(serial),
                            dma: Some(dma),
                            boot: Some(boot),
                            interrupts: Some(interrupts),
                            interrupt_flag_pending_mask,
                            joypad: Some(joypad),
                            ppu: Some(ppu),
                            speed: Some(speed),
                            ppu_cpu_visible_read: true,
                        },
                    );
                    Some(if address == 0xFF00 {
                        sgb_host.joyp_read_value(value)
                    } else {
                        value
                    })
                }
                CpuExternalOperation::Bus(CpuBusOperation::Write { address, value }) => {
                    if cpu_write_targets_ppu_mmio(bus, address) {
                        let commit_delay_t_cycles = ppu_mmio_commit_delay_t_cycles(
                            address,
                            config.revision,
                            ppu.console_model(),
                            speed.current_speed(),
                        );
                        *pending_ppu_mmio_write = Some(PendingPpuMmioWrite {
                            address,
                            value,
                            commit_delay_t_cycles,
                        });
                        context.queue_side_effect(SchedulerSideEffect::CommitMmioWrite);
                    } else {
                        let arbitration_states = bus_states.cpu_arbitration_states(ppu, dma, boot);
                        let write_arbitration_state =
                            cpu_write_arbitration_state(address, arbitration_states, ppu);
                        let mut boot_rom_newly_unmapped = false;
                        bus.write_with_t_cycle_context(
                            address,
                            value,
                            BusRequester::Cpu,
                            &write_arbitration_state,
                            context.t_cycle(),
                            Some(cartridge),
                            BusIoWriteView {
                                apu: Some(&mut *apu),
                                timer: Some(&mut *timer),
                                serial: Some(&mut *serial),
                                dma: Some(&mut *dma),
                                boot: Some(&mut *boot),
                                interrupts: Some(&mut *interrupts),
                                joypad: Some(&mut *joypad),
                                ppu: Some(&mut *ppu),
                                speed: Some(&mut *speed),
                                boot_ff50_newly_unmapped: Some(&mut boot_rom_newly_unmapped),
                            },
                        );
                        if address == INTERRUPT_FLAG_ADDRESS {
                            // The written value also wins over a timer or serial request raised on this T-cycle (Gambatte `tc00_irq_ifw_2`, `start_wait_clear_if_read_if_2`).
                            context.take_interrupt_request(InterruptSource::Timer);
                            context.take_interrupt_request(InterruptSource::Serial);
                            ppu.cancel_requests_overwritten_by_if_write();
                        }
                        if address == 0xFF00 && config.host_platform.is_sgb() {
                            sgb_host.observe_joyp_write(value);
                            let _ = sgb_host.capture_pending_lcd_freeze(ppu.framebuffer());
                            let _ =
                                joypad.apply_pressed_mask(sgb_host.selected_player_pressed_mask());
                        }
                        finalize_cgb_real_boot_handoff_if_needed(
                            RealBootHandoffParts {
                                config,
                                bus,
                                ppu,
                                serial,
                                speed,
                                sgb_host,
                                boot,
                            },
                            boot_rom_newly_unmapped,
                        );
                    }
                    None
                }
                CpuExternalOperation::PendingInterruptMask => Some(interrupts.pending_mask()),
                CpuExternalOperation::InterruptEnableMask => Some(interrupts.read_ie()),
                CpuExternalOperation::StopWakeLineAsserted => {
                    Some(u8::from(joypad.stop_wake_line_asserted()))
                }
                CpuExternalOperation::CgbSpeedSwitchPrepared => {
                    Some(u8::from(speed.switch_armed()))
                }
                CpuExternalOperation::DispatchInterruptFlags => Some(
                    interrupts.read_if() | cpu_sampled_current_cycle_request_mask(context, ppu),
                ),
                CpuExternalOperation::CompleteInterruptAcknowledge { source } => {
                    interrupts.complete_acknowledge(source, context);
                    ppu.drop_early_request_on_acknowledge(source);
                    None
                }
            });

            finalize_cpu_micro_operation(cpu, bus, apu, ppu, timer, speed, dma, boot, bus_states);
            self.start_held_vram_dma_on_wake();
        });

        let stop_active_after = self.cpu_stop_active();
        if stop_active_before != stop_active_after {
            self.ppu.set_system_stop_active(stop_active_after);
        }
        tracer.emit_with(TraceSubsystem::Cpu, TraceLevel::Trace, || {
            self.cpu.scheduler_trace_message(context)
        });
    }

    fn step_mmio_side_effect_commit<S, O>(
        &mut self,
        context: &mut CycleContext,
        tracer: &mut Tracer<S>,
        observer: &mut O,
    ) where
        S: TraceSink,
        O: MachineStepObserver,
    {
        if self.pending_ppu_mmio_write.is_none() {
            tracer.emit_with(TraceSubsystem::Boot, TraceLevel::Trace, || {
                self.boot.scheduler_trace_message(context)
            });
            return;
        }

        if let Some(write) = self.pending_ppu_mmio_write.as_mut()
            && write.commit_delay_t_cycles > 0
        {
            write.commit_delay_t_cycles -= 1;
            tracer.emit_with(TraceSubsystem::Boot, TraceLevel::Trace, || {
                self.boot.scheduler_trace_message(context)
            });
            return;
        }

        if let Some(write) = observe_machine_step_region(observer, MachineStepRegion::Ppu, || {
            commit_pending_ppu_mmio_write(self.ppu, self.pending_ppu_mmio_write)
        }) {
            tracer.emit_with(TraceSubsystem::Ppu, TraceLevel::Trace, || {
                self.ppu
                    .mmio_commit_trace_message(context, write.address, write.value)
            });
        } else {
            tracer.emit_with(TraceSubsystem::Boot, TraceLevel::Trace, || {
                self.boot.scheduler_trace_message(context)
            });
        }
    }

    fn step_interrupt_aggregation<S, O>(
        &mut self,
        context: &mut CycleContext,
        tracer: &mut Tracer<S>,
        observer: &mut O,
    ) where
        S: TraceSink,
        O: MachineStepObserver,
    {
        if self.joypad.should_emit_scheduler_trace() {
            tracer.emit_with(TraceSubsystem::Joypad, TraceLevel::Trace, || {
                self.joypad.scheduler_trace_message(context)
            });
        }

        let has_interrupt_work = !context.interrupt_requests().is_empty()
            || self.ppu.pending_interrupt_request_mask() != 0
            || self.joypad.interrupt_request_pending();
        if !has_interrupt_work {
            tracer.emit_with(TraceSubsystem::Interrupts, TraceLevel::Trace, || {
                self.interrupts.scheduler_trace_message(context)
            });
            return;
        }

        observe_machine_step_region(observer, MachineStepRegion::Interrupts, || {
            let interrupts = &mut self.interrupts;
            let ppu = &mut self.ppu;
            let joypad = &mut self.joypad;

            for &source in context.interrupt_requests() {
                interrupts.request(source);
            }
            if interrupts.holds_mode0_stat_request(context.t_cycle())
                && ppu.mode0_stat_request_pending()
            {
                ppu.take_interrupt_request(InterruptSource::LcdStat);
            }
            let ppu_pending_interrupts = ppu.take_pending_interrupt_request_mask();
            if ppu_pending_interrupts & 0x01 != 0 {
                interrupts.request(InterruptSource::VBlank);
            }
            if ppu_pending_interrupts & 0x02 != 0 {
                interrupts.request(InterruptSource::LcdStat);
            }
            if joypad.consume_interrupt_request() {
                interrupts.request(InterruptSource::Joypad);
            }
        });

        tracer.emit_with(TraceSubsystem::Interrupts, TraceLevel::Trace, || {
            self.interrupts.scheduler_trace_message(context)
        });
    }

    fn step_cpu_wake_interrupt_evaluation<S, O>(
        &mut self,
        context: &mut CycleContext,
        tracer: &mut Tracer<S>,
        observer: &mut O,
    ) where
        S: TraceSink,
        O: MachineStepObserver,
    {
        let stop_active_before = self.cpu_stop_active();
        observe_machine_step_region(observer, MachineStepRegion::Cpu, || {
            // The CPU samples interrupts again on the T-cycle before it gets the bus back.
            if self.dma.cpu_stall_active() && !self.dma.cpu_stall_ends_next_t_cycle() {
                self.cpu.tick_dma_stall_t_cycle();
                return;
            }

            let cpu = &mut self.cpu;
            let interrupts = &mut self.interrupts;
            let joypad = &mut self.joypad;
            let ppu = &*self.ppu;
            let halted = cpu.execution_state() == CpuExecutionState::Halted;
            let stat_is_next = interrupts.highest_pending() == Some(InterruptSource::LcdStat);
            let halt_wake_deferred = halted
                && stat_is_next
                && (ppu.dmg_mode2_oam_halt_wake_deferred()
                    || ppu.dmg_mode2_vblank_entry_halt_wake_deferred());
            cpu.evaluate_wake_and_interrupts(interrupts, joypad, halt_wake_deferred);
            if self.dma.vram_dma_engaged() {
                self.track_vram_dma_sleep_entry();
                self.start_held_vram_dma_on_wake();
            }
        });

        let stop_active_after = self.cpu_stop_active();
        if stop_active_before != stop_active_after {
            self.ppu.set_system_stop_active(stop_active_after);
        }

        if self.joypad.should_emit_scheduler_trace() {
            tracer.emit_with(TraceSubsystem::Joypad, TraceLevel::Trace, || {
                self.joypad.scheduler_trace_message(context)
            });
        }
        tracer.emit_with(TraceSubsystem::Interrupts, TraceLevel::Trace, || {
            self.interrupts.scheduler_trace_message(context)
        });
        tracer.emit_with(TraceSubsystem::Cpu, TraceLevel::Trace, || {
            self.cpu.scheduler_trace_message(context)
        });
    }

    fn ppu_bus_state_snapshot_with_observer<O>(
        &mut self,
        observer: &mut O,
        records_ppu_regions: bool,
    ) -> PpuBusStateSnapshot
    where
        O: MachineStepObserver,
    {
        if let Some(snapshot) = self.bus_states.ppu {
            return snapshot;
        }

        let snapshot = self
            .ppu
            .bus_state_snapshot_with_observer(observer, records_ppu_regions);
        self.bus_states.ppu = Some(snapshot);
        snapshot
    }

    fn cpu_bus_arbitration_states(&mut self) -> CpuBusArbitrationStates {
        self.bus_states
            .cpu_arbitration_states(self.ppu, self.dma, self.boot)
    }

    /// `STOP` halts every clock except the one of the CGB PPU, but the pause of a speed switch only halts the CPU.
    fn clocks_stopped(&self) -> bool {
        matches!(
            self.cpu.execution_state(),
            CpuExecutionState::Stopped | CpuExecutionState::ZombieStopped
        )
    }

    fn cpu_stop_active(&self) -> bool {
        matches!(
            self.cpu.execution_state(),
            CpuExecutionState::Stopped
                | CpuExecutionState::ZombieStopped
                | CpuExecutionState::SpeedSwitchPause { .. }
        )
    }
}

impl<S: TraceSink> Machine<S> {
    pub(crate) fn step_phase_with_context<O>(
        &mut self,
        context: &mut CycleContext,
        observer: &mut O,
    ) where
        O: MachineStepObserver,
    {
        let tracer = &mut self.tracer;
        tracer.emit_with(TraceSubsystem::Scheduler, TraceLevel::Trace, || {
            scheduler_phase_trace_message(context)
        });

        let mut runner = MachinePhaseRunner {
            config: &mut self.config,
            cpu: &mut self.cpu,
            bus: &mut self.bus,
            apu: &mut self.apu,
            ppu: &mut self.ppu,
            dma: &mut self.dma,
            timer: &mut self.timer,
            serial: &mut self.serial,
            sgb_host: &mut self.sgb_host,
            speed: &mut self.speed,
            external_port: &mut self.external_port,
            boot: &mut self.boot,
            interrupts: &mut self.interrupts,
            joypad: &mut self.joypad,
            cartridge: &mut self.cartridge,
            pending_external_events: &mut self.pending_external_events,
            pending_ppu_mmio_write: &mut self.pending_ppu_mmio_write,
            bus_states: BusStateCache::default(),
        };

        runner.step_phase(context, tracer, observer);
    }

    pub(crate) fn sync_scheduler_next_t_cycle(&mut self, next_t_cycle: crate::scheduler::TCycle) {
        self.scheduler.set_next_t_cycle(next_t_cycle);
    }

    pub fn step_t_cycle(&mut self) -> CycleContext {
        self.step_t_cycle_with_observer(&mut NoopMachineStepObserver)
    }

    pub fn step_t_cycle_with_observer<O>(&mut self, observer: &mut O) -> CycleContext
    where
        O: MachineStepObserver,
    {
        let scheduler = &mut self.scheduler;
        let tracer = &mut self.tracer;
        let mut runner = MachinePhaseRunner {
            config: &mut self.config,
            cpu: &mut self.cpu,
            bus: &mut self.bus,
            apu: &mut self.apu,
            ppu: &mut self.ppu,
            dma: &mut self.dma,
            timer: &mut self.timer,
            serial: &mut self.serial,
            sgb_host: &mut self.sgb_host,
            speed: &mut self.speed,
            external_port: &mut self.external_port,
            boot: &mut self.boot,
            interrupts: &mut self.interrupts,
            joypad: &mut self.joypad,
            cartridge: &mut self.cartridge,
            pending_external_events: &mut self.pending_external_events,
            pending_ppu_mmio_write: &mut self.pending_ppu_mmio_write,
            bus_states: BusStateCache::default(),
        };

        scheduler.step(|context| {
            tracer.emit_with(TraceSubsystem::Scheduler, TraceLevel::Trace, || {
                scheduler_phase_trace_message(context)
            });
            runner.step_phase(context, tracer, observer);
        })
    }
}
