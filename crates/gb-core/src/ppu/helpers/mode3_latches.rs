use super::*;

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub(in crate::ppu) struct PpuMode3RegisterLatches {
    visible: PpuVisibleRegisters,
    pipeline: PpuVisibleRegisters,
}

impl PpuMode3RegisterLatches {
    pub(in crate::ppu) const fn from_mmio(registers: PpuVisibleRegisters) -> Self {
        Self {
            visible: registers,
            pipeline: registers,
        }
    }

    pub(in crate::ppu) const fn new(
        visible: PpuVisibleRegisters,
        pipeline: PpuVisibleRegisters,
    ) -> Self {
        Self { visible, pipeline }
    }

    pub(in crate::ppu) const fn visible(self) -> PpuVisibleRegisters {
        self.visible
    }

    pub(in crate::ppu) const fn pipeline(self) -> PpuVisibleRegisters {
        self.pipeline
    }

    pub(in crate::ppu) const fn advance(self, next_visible: PpuVisibleRegisters) -> Self {
        Self {
            visible: next_visible,
            pipeline: self.visible,
        }
    }

    pub(in crate::ppu) const fn mode3_start_scx(self) -> u8 {
        self.visible.scx
    }

    pub(in crate::ppu) const fn current_obj_height(self) -> u8 {
        self.visible.obj_height()
    }

    pub(in crate::ppu) const fn pixel_transfer_obj_enabled(self) -> bool {
        self.visible.lcdc & LCDC_OBJ_ENABLE_BIT != 0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(in crate::ppu) struct PpuMode3LiveRegisterWriteContext {
    previous: PpuVisibleRegisters,
    current: PpuVisibleRegisters,
}

impl PpuMode3LiveRegisterWriteContext {
    pub(in crate::ppu) const fn new(
        previous: PpuVisibleRegisters,
        current: PpuVisibleRegisters,
    ) -> Self {
        Self { previous, current }
    }

    pub(in crate::ppu) const fn lcdc_changed(self, mask: u8) -> bool {
        (self.previous.lcdc ^ self.current.lcdc) & mask != 0
    }

    pub(in crate::ppu) const fn current_lcdc(self) -> u8 {
        self.current.lcdc
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(in crate::ppu) struct PpuMode3WindowActivationState {
    wx: u8,
    window_enabled: bool,
    wx0_matched: bool,
    wx166_starts_next_line: bool,
}

impl PpuMode3WindowActivationState {
    pub(in crate::ppu) const fn new(
        wx: u8,
        window_enabled: bool,
        wx0_matched: bool,
        console_model: ConsoleModel,
    ) -> Self {
        Self {
            wx,
            window_enabled,
            wx0_matched,
            wx166_starts_next_line: console_model.is_dmg_family(),
        }
    }

    /// `LCDC.0` does not take part: with it clear, DMG-family hardware still fetches the window and only blanks its pixels.
    pub(in crate::ppu) const fn runtime_enabled(self) -> bool {
        self.window_enabled
    }

    pub(in crate::ppu) const fn wx0_matched(self) -> bool {
        self.wx0_matched
    }

    /// DMG-family hardware matches `WX = 166` too late for the current line and keeps the match for the next one. The CGB family starts the window on the last pixel of the current line, as for any other `WX`.
    pub(in crate::ppu) const fn wx166_defers_to_next_line(self) -> bool {
        self.wx166_starts_next_line && self.wx == 166
    }

    pub(in crate::ppu) const fn low_wx_hidden_trigger_transfer_x(self) -> Option<u8> {
        match self.wx {
            1..=6 => Some(self.wx + 1),
            _ => None,
        }
    }

    pub(in crate::ppu) const fn trigger_x(self) -> Option<u8> {
        match self.wx {
            1..=166 => Some(self.wx.saturating_sub(7)),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(in crate::ppu) enum PpuMode3WindowStartDecision {
    NotReady,
    ArmWx166NextLine,
    Match,
}
