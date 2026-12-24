use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(in crate::ppu) struct PpuMode3TransferPolicy {
    mode3_started: bool,
    startup_source_state: Mode3StartupSourceState,
    startup_pre_visible_transfer_dots_remaining: u8,
    initial_scx_discard: u8,
    current_transfer_x: u8,
    visible_pixels_output: u8,
    scx_discard_remaining: u8,
    line_dot: u16,
}

impl PpuMode3TransferPolicy {
    pub(in crate::ppu) const fn from_pipeline_state(
        bg_pipeline_state: &BgPipelineState,
        line_dot: u16,
    ) -> Self {
        Self {
            mode3_started: bg_pipeline_state.mode3_started,
            startup_source_state: bg_pipeline_state.startup_source_state,
            startup_pre_visible_transfer_dots_remaining: bg_pipeline_state
                .startup_pre_visible_transfer_dots_remaining,
            initial_scx_discard: bg_pipeline_state.initial_scx_discard,
            current_transfer_x: bg_pipeline_state.current_transfer_x,
            visible_pixels_output: bg_pipeline_state.visible_pixels_output,
            scx_discard_remaining: bg_pipeline_state.scx_discard_remaining,
            line_dot,
        }
    }

    pub(in crate::ppu) const fn mode3_dot(self) -> u16 {
        self.line_dot.saturating_sub(MODE2_DOTS)
    }

    pub(in crate::ppu) const fn startup_transfer_window_open(self) -> bool {
        if !self.mode3_started {
            return self.mode3_dot() >= MODE3_PRE_VISIBLE_OBJ_MATCH_START_DOT;
        }

        !matches!(
            self.startup_source_state,
            Mode3StartupSourceState::EntryDelay { .. }
        )
    }

    pub(in crate::ppu) const fn current_startup_source_window(self) -> Mode3TransferSourceWindow {
        if !self.mode3_started {
            if self.mode3_dot() < MODE3_BG_FETCH_PRIMING_DOTS {
                return Mode3TransferSourceWindow::AbstractStartup;
            }

            return Mode3TransferSourceWindow::FifoBacked;
        }

        match self.startup_source_state {
            Mode3StartupSourceState::EntryDelay { .. }
            | Mode3StartupSourceState::Abstract { .. } => {
                Mode3TransferSourceWindow::AbstractStartup
            }
            Mode3StartupSourceState::FifoBacked => Mode3TransferSourceWindow::FifoBacked,
        }
    }

    pub(in crate::ppu) const fn current_startup_transfer_lane(self) -> Mode3TransferLane {
        if self.startup_pre_visible_transfer_dots_remaining > 0 {
            Mode3TransferLane::PreVisible
        } else {
            Mode3TransferLane::Hidden
        }
    }

    pub(in crate::ppu) fn current_transfer_context(self) -> Option<Mode3TransferContext> {
        if !self.startup_transfer_window_open()
            || self.visible_pixels_output as usize >= SCREEN_WIDTH
        {
            return None;
        }

        let lane = if self.scx_discard_remaining > 0 || self.current_transfer_x < 8 {
            self.current_startup_transfer_lane()
        } else {
            Mode3TransferLane::Visible
        };

        Some(Mode3TransferContext {
            lane,
            source_window: self.current_startup_source_window(),
        })
    }

    pub(in crate::ppu) fn transfer_service_plan(
        self,
        context: Mode3TransferContext,
    ) -> Option<Mode3TransferServicePlan> {
        let execution = if self.scx_discard_remaining > 0 {
            Mode3TransferServiceExecution::ConsumeScxDiscard
        } else if self.current_transfer_x < 8 {
            match context.lane {
                Mode3TransferLane::PreVisible => {
                    Mode3TransferServiceExecution::AdvancePreVisibleWithBgPop
                }
                Mode3TransferLane::Hidden => {
                    Mode3TransferServiceExecution::AdvanceHiddenWithBgAndObjPop
                }
                Mode3TransferLane::Visible => unreachable!("x < 8 cannot be a visible transfer"),
            }
        } else if context.lane == Mode3TransferLane::Visible {
            Mode3TransferServiceExecution::EmitVisiblePixel
        } else {
            return None;
        };

        let result_kind = if matches!(execution, Mode3TransferServiceExecution::EmitVisiblePixel) {
            Mode3TransferDotKind::ServedVisiblePixel
        } else {
            context.lane.dot_kind()
        };

        let backing = match context.source_window {
            Mode3TransferSourceWindow::AbstractStartup => Mode3TransferBacking::Abstract,
            Mode3TransferSourceWindow::FifoBacked => Mode3TransferBacking::FifoBacked,
        };

        Some(Mode3TransferServicePlan {
            result_kind,
            execution,
            backing,
        })
    }

    pub(in crate::ppu) fn current_transfer(
        self,
        real_bg_fifo_empty: bool,
        effective_bg_fifo_empty: bool,
    ) -> Option<Mode3CurrentTransfer> {
        let context = self.current_transfer_context()?;
        let plan = self.transfer_service_plan(context)?;
        let readiness = if plan.requires_real_bg_fifo_pixel() {
            if real_bg_fifo_empty {
                Mode3TransferReadiness::WaitingForFifo(plan)
            } else {
                Mode3TransferReadiness::Ready(plan)
            }
        } else if plan.requires_effective_bg_fifo_pixel() && effective_bg_fifo_empty {
            Mode3TransferReadiness::WaitingForFifo(plan)
        } else {
            Mode3TransferReadiness::Ready(plan)
        };

        Some(Mode3CurrentTransfer { context, readiness })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(in crate::ppu) struct PpuMode3LineTimingPolicy {
    visible_registers: PpuVisibleRegisters,
    mode3_started: bool,
    mode0_start_dot: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(in crate::ppu) struct PpuMode3LineTimingContext {
    pub(in crate::ppu) line_dot: u16,
    pub(in crate::ppu) obj_fetch_active: bool,
    pub(in crate::ppu) pending_obj_hit_owns_current_transfer_x: bool,
    pub(in crate::ppu) live_transfer_still_owned_by_mode3: bool,
    pub(in crate::ppu) saturated_placeholder_tail_still_owned_by_mode3: bool,
}

impl PpuMode3LineTimingPolicy {
    pub(in crate::ppu) const fn new(
        visible_registers: PpuVisibleRegisters,
        mode3_started: bool,
        mode0_start_dot: u16,
    ) -> Self {
        Self {
            visible_registers,
            mode3_started,
            mode0_start_dot,
        }
    }

    pub(in crate::ppu) const fn baseline_mode0_start_dot(self) -> u16 {
        MODE0_START_DOT + (self.visible_registers.scx & 0x07) as u16
    }

    pub(in crate::ppu) fn current_mode0_start_dot(self, context: PpuMode3LineTimingContext) -> u16 {
        let mut mode0_start_dot = if self.mode3_started {
            self.mode0_start_dot
        } else {
            self.baseline_mode0_start_dot()
        };

        if self.mode3_started
            && (context.obj_fetch_active
                || context.pending_obj_hit_owns_current_transfer_x
                || context.live_transfer_still_owned_by_mode3
                || context.saturated_placeholder_tail_still_owned_by_mode3)
        {
            mode0_start_dot = mode0_start_dot.max(context.line_dot.saturating_add(1));
        }
        mode0_start_dot
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(in crate::ppu) struct PpuMode3WindowPolicy {
    activation: PpuMode3WindowActivationState,
    fetcher_window_enabled: bool,
    wy_latch: bool,
    started_this_line: bool,
}

impl PpuMode3WindowPolicy {
    pub(in crate::ppu) const fn new(
        activation: PpuMode3WindowActivationState,
        fetcher_window_enabled: bool,
        wy_latch: bool,
        started_this_line: bool,
    ) -> Self {
        Self {
            activation,
            fetcher_window_enabled,
            wy_latch,
            started_this_line,
        }
    }

    pub(in crate::ppu) const fn fetcher_should_stay_windowed(self) -> bool {
        self.fetcher_window_enabled
    }

    pub(in crate::ppu) const fn activation_is_wx_zero(self) -> bool {
        self.activation.is_wx_zero()
    }

    pub(in crate::ppu) fn start_decision_after_transfer_dot(
        self,
        transfer_dot: Mode3TransferDot,
        visible_pixels_output: u8,
        current_transfer_x: u8,
        initial_scx_discard: u8,
        scx_discard_remaining: u8,
        wx166_armed_this_line: bool,
    ) -> PpuMode3WindowStartDecision {
        if !transfer_dot.is_served() {
            return PpuMode3WindowStartDecision::NotReady;
        }

        if self.activation.wx0_matched() {
            let first_visible_pixel_from_scx_discard = initial_scx_discard != 0
                && visible_pixels_output == 1
                && current_transfer_x <= 8
                && transfer_dot.kind == Mode3TransferDotKind::ServedVisiblePixel;
            let can_start_now = !self.started_this_line
                && scx_discard_remaining == 0
                && transfer_dot.can_start_window_after_x0_service()
                && ((visible_pixels_output == 0 && current_transfer_x >= 8)
                    || first_visible_pixel_from_scx_discard);
            if can_start_now {
                return PpuMode3WindowStartDecision::Match;
            }
        }

        if !self.wy_latch {
            return PpuMode3WindowStartDecision::NotReady;
        }

        if self.activation.wx166_defers_to_next_line() {
            if visible_pixels_output as usize == SCREEN_WIDTH - 1
                && scx_discard_remaining == 0
                && !wx166_armed_this_line
            {
                return PpuMode3WindowStartDecision::ArmWx166NextLine;
            }
            return PpuMode3WindowStartDecision::NotReady;
        }

        if let Some(hidden_trigger_transfer_x) = self.activation.low_wx_hidden_trigger_transfer_x()
        {
            let can_start_now = !self.started_this_line
                && scx_discard_remaining == 0
                && visible_pixels_output == 0
                && current_transfer_x == hidden_trigger_transfer_x
                && matches!(
                    transfer_dot.kind,
                    Mode3TransferDotKind::ServedPreVisibleTransfer
                        | Mode3TransferDotKind::ServedHiddenTransfer
                );

            return if can_start_now {
                PpuMode3WindowStartDecision::Match
            } else {
                PpuMode3WindowStartDecision::NotReady
            };
        }

        let Some(trigger_x) = self.activation.trigger_x() else {
            return PpuMode3WindowStartDecision::NotReady;
        };

        let can_start_now = if trigger_x == 0 {
            let first_visible_pixel_from_scx_discard = initial_scx_discard != 0
                && visible_pixels_output == 1
                && current_transfer_x <= 8
                && transfer_dot.kind == Mode3TransferDotKind::ServedVisiblePixel;

            scx_discard_remaining == 0
                && transfer_dot.can_start_window_after_x0_service()
                && ((visible_pixels_output == 0 && current_transfer_x >= 8)
                    || first_visible_pixel_from_scx_discard)
        } else {
            scx_discard_remaining == 0
                && visible_pixels_output == trigger_x
                && transfer_dot.kind == Mode3TransferDotKind::ServedVisiblePixel
        };

        if can_start_now {
            PpuMode3WindowStartDecision::Match
        } else {
            PpuMode3WindowStartDecision::NotReady
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(in crate::ppu) struct PpuMode3BgWinFetchPolicy {
    register_latches: PpuMode3RegisterLatches,
    console_model: ConsoleModel,
    dmg_software_contract: bool,
    background_tilemap_uses_pipeline_snapshot: bool,
    background_tiledata_uses_pipeline_snapshot: bool,
    background_tileindex_reads_on_stage_one: bool,
}

impl PpuMode3BgWinFetchPolicy {
    pub(in crate::ppu) const fn new(
        register_latches: PpuMode3RegisterLatches,
        console_model: ConsoleModel,
        dmg_software_contract: bool,
        background_tilemap_uses_pipeline_snapshot: bool,
        background_tiledata_uses_pipeline_snapshot: bool,
        background_tileindex_reads_on_stage_one: bool,
    ) -> Self {
        Self {
            register_latches,
            console_model,
            dmg_software_contract,
            background_tilemap_uses_pipeline_snapshot,
            background_tiledata_uses_pipeline_snapshot,
            background_tileindex_reads_on_stage_one,
        }
    }

    pub(in crate::ppu) fn background_fetch_context(
        self,
        next_fetch_pixel: u16,
        ly: u8,
    ) -> PpuMode3BackgroundFetchContext {
        PpuMode3BackgroundFetchContext::new(
            self.register_latches
                .bg_fetch_registers(self.background_tilemap_uses_pipeline_snapshot),
            self.register_latches
                .bg_fetch_registers(self.background_tiledata_uses_pipeline_snapshot),
            next_fetch_pixel,
            ly,
        )
    }

    pub(in crate::ppu) fn window_fetch_context(
        self,
        window_line_counter: u8,
        window_tilemap_x: u8,
    ) -> PpuMode3WindowFetchContext {
        PpuMode3WindowFetchContext::new(
            self.register_latches.visible(),
            window_line_counter,
            window_tilemap_x,
        )
    }

    pub(in crate::ppu) fn should_delay_background_tileindex_read(
        self,
        source: PpuBgFetcherSource,
    ) -> bool {
        source == PpuBgFetcherSource::Background && self.background_tileindex_reads_on_stage_one
    }
}

/// Resolves sprite-phased DMG Mode 3 live-write quirks through explicit
/// observed tables, keeping imperative control code focused on applying
/// the already-decided hardware hypothesis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(in crate::ppu) struct PpuMode3SingleSpritePhasePolicy {
    sprite_x: u8,
}

impl PpuMode3SingleSpritePhasePolicy {
    pub(in crate::ppu) const fn new(sprite_x: u8) -> Self {
        Self { sprite_x }
    }

    pub(in crate::ppu) const fn sprite_x(self) -> u8 {
        self.sprite_x
    }

    pub(in crate::ppu) const fn observed_lcdc0_onset_table(
        self,
    ) -> PpuMode3ObservedLcdc0OnsetTable {
        PpuMode3ObservedLcdc0OnsetTable::new(self.sprite_x())
    }

    pub(in crate::ppu) const fn observed_lcdc1_disable_onset_visible_x(self) -> Option<u8> {
        const ONSETS: [u8; 16] = [0, 0, 0, 2, 3, 4, 4, 4, 3, 4, 5, 6, 7, 8, 8, 8];
        let sprite_x = self.sprite_x() as usize;
        if sprite_x < ONSETS.len() {
            Some(ONSETS[sprite_x])
        } else {
            None
        }
    }

    pub(in crate::ppu) const fn cgb_dmg_software_lcdc1_disable_onset_visible_x(self) -> Option<u8> {
        const ONSETS: [u8; 16] = [0, 1, 2, 3, 4, 5, 5, 5, 4, 5, 6, 7, 8, 9, 9, 9];
        let sprite_x = self.sprite_x() as usize;
        if sprite_x < ONSETS.len() {
            Some(ONSETS[sprite_x])
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(in crate::ppu) struct PpuMode3ObservedLcdc0OnsetTable {
    sprite_x: u8,
}

impl PpuMode3ObservedLcdc0OnsetTable {
    pub(in crate::ppu) const fn new(sprite_x: u8) -> Self {
        Self { sprite_x }
    }

    pub(in crate::ppu) const fn onset_visible_x(self, write_index: usize) -> Option<u8> {
        const WRITE0_ONSETS: [u8; 18] = [0, 0, 0, 2, 3, 4, 4, 4, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9];
        const WRITE1_ONSETS: [u8; 18] = [
            11, 12, 13, 14, 15, 16, 16, 16, 11, 12, 13, 14, 15, 16, 16, 16, 11, 12,
        ];

        let sprite_x = self.sprite_x as usize;
        match write_index {
            0 if sprite_x < WRITE0_ONSETS.len() => Some(WRITE0_ONSETS[sprite_x]),
            1 if sprite_x < WRITE1_ONSETS.len() => Some(WRITE1_ONSETS[sprite_x]),
            2 if sprite_x < WRITE1_ONSETS.len() => Some(WRITE1_ONSETS[sprite_x] + 8),
            3 if sprite_x < WRITE1_ONSETS.len() => Some(WRITE1_ONSETS[sprite_x] + 16),
            _ => None,
        }
    }
}

/// Observed DMG LCDC.2 16->8 Mode 3 seam for the curated Mealybug OBJ-size
/// pulses. The remaining hardware-visible difference is confined to which
/// sprite bitplanes keep the line-start 8x16 interpretation across the active
/// shrink window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(in crate::ppu) enum PpuMode3Lcdc2ObjSizePlaneSelection {
    Live8,
    Live8LowLineStart16High,
    LineStart16LowLive8High,
    LineStart16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(in crate::ppu) enum PpuMode3Lcdc2ObjSizeObservedEffect {
    RetroactiveRepaint { background_only: bool },
    FifoRewrite,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(in crate::ppu) struct PpuMode3Lcdc2ObjSizeObservedDecision {
    pub(in crate::ppu) plane_selection: PpuMode3Lcdc2ObjSizePlaneSelection,
    pub(in crate::ppu) pending_effect: Option<PpuMode3Lcdc2ObjSizeObservedEffect>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum PpuMode3Lcdc2ObjSizeObservedProfile {
    DmgFamily,
    CgbDmgSoftware,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(in crate::ppu) struct PpuMode3ObservedLcdc2ObjSizePhaseTable {
    sprite_x: u8,
    scx: u8,
    raw_row: u8,
    profile: PpuMode3Lcdc2ObjSizeObservedProfile,
}

impl PpuMode3ObservedLcdc2ObjSizePhaseTable {
    pub(in crate::ppu) const fn new(sprite_x: u8, scx: u8, raw_row: u8) -> Self {
        Self {
            sprite_x,
            scx: scx & 0x07,
            raw_row,
            profile: PpuMode3Lcdc2ObjSizeObservedProfile::DmgFamily,
        }
    }

    pub(in crate::ppu) const fn cgb_dmg_software(sprite_x: u8, scx: u8, raw_row: u8) -> Self {
        Self {
            sprite_x,
            scx: scx & 0x07,
            raw_row,
            profile: PpuMode3Lcdc2ObjSizeObservedProfile::CgbDmgSoftware,
        }
    }

    pub(in crate::ppu) fn decision(
        self,
        write_index: usize,
        active_write_visible_x: Option<u8>,
    ) -> Option<PpuMode3Lcdc2ObjSizeObservedDecision> {
        let plane_selection = self.plane_selection(write_index, active_write_visible_x)?;
        let pending_effect = match (write_index, self.sprite_x, self.scx) {
            (0, 12, 4..=7) if self.raw_row >= 8 => {
                Some(PpuMode3Lcdc2ObjSizeObservedEffect::RetroactiveRepaint {
                    background_only: false,
                })
            }
            (2, 32, 0)
                if matches!(self.raw_row, 4..=7)
                    && active_write_visible_x
                        .is_some_and(|visible_x| i16::from(visible_x) > self.sprite_screen_x()) =>
            {
                Some(PpuMode3Lcdc2ObjSizeObservedEffect::FifoRewrite)
            }
            _ => None,
        };

        Some(PpuMode3Lcdc2ObjSizeObservedDecision {
            plane_selection,
            pending_effect,
        })
    }

    pub(in crate::ppu) fn plane_selection(
        self,
        write_index: usize,
        active_write_visible_x: Option<u8>,
    ) -> Option<PpuMode3Lcdc2ObjSizePlaneSelection> {
        if let PpuMode3Lcdc2ObjSizeObservedProfile::CgbDmgSoftware = self.profile
            && let Some(selection) =
                self.cgb_dmg_software_plane_selection(write_index, active_write_visible_x)
        {
            return Some(selection);
        }

        self.dmg_family_plane_selection(write_index, active_write_visible_x)
    }

    fn dmg_family_plane_selection(
        self,
        write_index: usize,
        active_write_visible_x: Option<u8>,
    ) -> Option<PpuMode3Lcdc2ObjSizePlaneSelection> {
        match (write_index, self.sprite_x, self.scx) {
            (0, 12, 4..=7) if self.raw_row >= 8 => Some(PpuMode3Lcdc2ObjSizePlaneSelection::Live8),
            (0, 32, 0 | 4..=7) if self.raw_row < 8 => {
                Some(PpuMode3Lcdc2ObjSizePlaneSelection::Live8)
            }
            (0, 32, 1..=2) => Some(PpuMode3Lcdc2ObjSizePlaneSelection::LineStart16),
            (2, 32, 0)
                if matches!(self.raw_row, 4..=7)
                    && active_write_visible_x
                        .is_some_and(|visible_x| i16::from(visible_x) > self.sprite_screen_x()) =>
            {
                Some(PpuMode3Lcdc2ObjSizePlaneSelection::LineStart16LowLive8High)
            }
            (2, 32, 0)
                if active_write_visible_x
                    .is_some_and(|visible_x| i16::from(visible_x) <= self.sprite_screen_x()) =>
            {
                Some(PpuMode3Lcdc2ObjSizePlaneSelection::LineStart16)
            }
            (2, 34..=39, 0) => Some(PpuMode3Lcdc2ObjSizePlaneSelection::Live8),
            _ => self.base_plane_selection(write_index),
        }
    }

    const fn base_plane_selection(
        self,
        write_index: usize,
    ) -> Option<PpuMode3Lcdc2ObjSizePlaneSelection> {
        match (write_index, self.sprite_x) {
            (0, 8) => Some(PpuMode3Lcdc2ObjSizePlaneSelection::Live8),
            (0, 16) => Some(PpuMode3Lcdc2ObjSizePlaneSelection::Live8LowLineStart16High),
            (0, 24) => Some(PpuMode3Lcdc2ObjSizePlaneSelection::LineStart16),
            (2, 33) => Some(PpuMode3Lcdc2ObjSizePlaneSelection::Live8LowLineStart16High),
            (2, 40) => Some(PpuMode3Lcdc2ObjSizePlaneSelection::LineStart16),
            _ => None,
        }
    }

    fn cgb_dmg_software_plane_selection(
        self,
        write_index: usize,
        active_write_visible_x: Option<u8>,
    ) -> Option<PpuMode3Lcdc2ObjSizePlaneSelection> {
        match (write_index, self.sprite_x, self.scx) {
            (0, 16, _) => Some(PpuMode3Lcdc2ObjSizePlaneSelection::Live8),
            (2, 33, _) => Some(PpuMode3Lcdc2ObjSizePlaneSelection::Live8),
            (0, 32, 0) if matches!(self.raw_row, 2..=7) && active_write_visible_x == Some(10) => {
                Some(PpuMode3Lcdc2ObjSizePlaneSelection::LineStart16)
            }
            (0, 32, 4) if matches!(self.raw_row, 4..=7) && active_write_visible_x == Some(4) => {
                Some(PpuMode3Lcdc2ObjSizePlaneSelection::LineStart16LowLive8High)
            }
            (0, 32, 5..=7) if matches!(self.raw_row, 4..=7) => {
                Some(PpuMode3Lcdc2ObjSizePlaneSelection::LineStart16LowLive8High)
            }
            (2, 32, 0) if matches!(self.raw_row, 4..=7) => {
                Some(PpuMode3Lcdc2ObjSizePlaneSelection::Live8LowLineStart16High)
            }
            _ => None,
        }
    }

    const fn sprite_screen_x(self) -> i16 {
        self.sprite_x as i16 - 8
    }
}
