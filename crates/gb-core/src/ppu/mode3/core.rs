use super::*;

impl Ppu {
    pub(super) const DMG_WX0_WINDOW_DISABLE_PREFIX_PIXELS: u8 = 9;
    pub(super) const DMG_LATE_WINDOW_ENABLE_SEGMENT_PIXELS: u8 = 24;
    pub(super) const DMG_VISIBLE_WINDOW_ORIGIN_WX: u8 = 7;
    pub(super) const DMG_LOW_WX_CANCEL_ONLY_PREVIOUS_WX_MIN: u8 = 6;
    pub(super) const DMG_ONE_HIDDEN_PREFIX_SKIP: u8 = 1;
    pub(super) const DMG_RETAINED_FIFO_PREFIX_RESUME_MIN_HIDDEN_SKIP: u8 = 2;
    pub(super) const DMG_RETAINED_FIFO_PREFIX_NEXT_TILEMAP_MIN_HIDDEN_SKIP: u8 = 3;
    pub(super) const DMG_LATE_WRITE_ONE_HIDDEN_PREFIX_KEEP_DISTANCE: u8 = 3;

    pub(in crate::ppu) fn advance_mode3_pipeline<O>(
        &mut self,
        oam: &OamBusView<'_>,
        vram: &VramBusView<'_>,
        dma_oam_conflict: Option<PpuDmaOamConflict>,
        observer: &mut O,
    ) where
        O: PpuStepObserver,
    {
        let records_ppu_regions = observer.records_ppu_regions();
        let is_visible_mode3_dot = observe_ppu_step_region_when(
            observer,
            records_ppu_regions,
            PpuStepRegion::Mode3Control,
            || self.ly < VISIBLE_SCANLINES && self.line_dot >= MODE2_DOTS,
        );
        if !is_visible_mode3_dot {
            return;
        }
        let dmg_family = observe_ppu_step_region_when(
            observer,
            records_ppu_regions,
            PpuStepRegion::Mode3Control,
            || self.console_model.is_dmg_family(),
        );
        let dmg_software_contract = self.operating_mode.uses_dmg_software_contract();

        if !self.runtime.bg_pipeline_state.mode3_started {
            observe_ppu_step_region(observer, PpuStepRegion::Mode3Startup, || {
                let mode3_start_scx = self.mode3_register_latches().mode3_start_scx();
                let current_obj_height = self.mode3_register_latches().current_obj_height();
                self.runtime.bg_pipeline_state.start_line(mode3_start_scx);
                self.start_bg_fetch_timeline_line();
                self.runtime.obj_pipeline_state.mode3_line_start_obj_height = current_obj_height;
            });
        }
        if self.line_dot == MODE2_DOTS + MODE3_WINDOW_CARRY_SAMPLE_DOT {
            self.maybe_start_line_inside_window();
        }
        if self.line_dot == MODE2_DOTS + MODE3_INITIAL_SCX_CAPTURE_DOT {
            observe_ppu_step_region(observer, PpuStepRegion::Mode3Startup, || {
                let mode3_start_scx = self.mode3_register_latches().mode3_start_scx();
                self.runtime
                    .bg_pipeline_state
                    .capture_initial_scx(mode3_start_scx);
            });
        }
        observe_ppu_step_region(observer, PpuStepRegion::Mode3Startup, || {
            self.advance_fine_scroll_comparator();
        });
        let in_pixel_transfer = observe_ppu_step_region_when(
            observer,
            records_ppu_regions,
            PpuStepRegion::Mode3Control,
            || self.line_dot < self.current_mode0_start_dot(),
        );
        if !in_pixel_transfer {
            return;
        }

        observe_ppu_step_region_when(
            observer,
            records_ppu_regions,
            PpuStepRegion::Mode3WindowEdge,
            || {
                self.finish_window_match(vram);
                self.maybe_cancel_cgb_window_activation();
            },
        );
        observe_ppu_step_region_when(
            observer,
            records_ppu_regions,
            PpuStepRegion::Mode3BgEdge,
            || {
                self.flush_pending_bg_fifo_fill();
                if dmg_family {
                    self.apply_pending_dmg_lcdc2_observed_write_effects(vram);
                }
            },
        );

        observe_ppu_step_region_when(
            observer,
            records_ppu_regions,
            PpuStepRegion::Mode3ObjEdge,
            || self.advance_mode3_object_edge(),
        );
        if observe_ppu_step_region_when(
            observer,
            records_ppu_regions,
            PpuStepRegion::Mode3ObjFetch,
            || {
                let in_alignment_stall = self.object_fetch_in_alignment_stall();
                let handled = self.advance_object_fetch(oam, vram, dma_oam_conflict);
                if handled && in_alignment_stall {
                    let _ = self.advance_bg_fetcher(vram);
                } else if handled {
                    self.count_window_tile_waiting_dot();
                }
                handled
            },
        ) {
            return;
        }

        let output_dot =
            observe_ppu_step_region(observer, PpuStepRegion::Mode3PixelTransfer, || {
                self.advance_mode3_output_phase_with_vram(vram)
            });
        observe_ppu_step_region_when(
            observer,
            records_ppu_regions,
            PpuStepRegion::Mode3WindowEdge,
            || {
                if dmg_software_contract {
                    self.maybe_apply_pending_dmg_live_wx_trigger_glitch(output_dot);
                    self.maybe_apply_pending_dmg_previsible_wx_carry(output_dot, vram);
                }
                self.maybe_expire_dmg_previsible_wx_retarget();
                self.maybe_expire_pending_dmg_live_wx_trigger_glitch();
                let _ = self.maybe_start_window_after_transfer_dot(output_dot);
                if dmg_software_contract {
                    self.maybe_apply_pending_cgb_previsible_wx_phase_repaint(vram);
                }
                if dmg_family {
                    self.maybe_apply_pending_dmg_previsible_wx_onset_glitch_repaint(vram);
                    self.apply_dmg_late_window_enable_override_repaint_up_to(
                        usize::from(self.runtime.bg_pipeline_state.visible_pixels_output),
                        vram,
                    );
                }
            },
        );
        let bg_pipeline_region = observe_ppu_step_region_when(
            observer,
            records_ppu_regions,
            PpuStepRegion::Mode3Control,
            || {
                if records_ppu_regions {
                    self.current_mode3_bg_pipeline_region()
                } else {
                    PpuStepRegion::Other
                }
            },
        );
        let _ =
            observe_ppu_step_region_when(observer, records_ppu_regions, bg_pipeline_region, || {
                self.advance_bg_fetcher(vram)
            });
    }

    pub(in crate::ppu) fn advance_mode3_object_edge(&mut self) {
        self.sync_pending_obj_hit_ownership();
        self.latch_object_fetch_hits();
        let _ =
            self.try_start_object_fetch_from_current_dot(ObjFetchStartSource::FifoBackedTransfer);
    }

    #[cfg(test)]
    pub(in crate::ppu) fn advance_mode3_object_phase(
        &mut self,
        oam: &OamBusView<'_>,
        vram: &VramBusView<'_>,
        dma_oam_conflict: Option<PpuDmaOamConflict>,
    ) -> bool {
        self.advance_mode3_object_edge();
        self.advance_object_fetch(oam, vram, dma_oam_conflict)
    }

    pub(in crate::ppu) fn advance_mode3_output_phase_with_vram(
        &mut self,
        vram: &VramBusView<'_>,
    ) -> Mode3TransferDot {
        if self
            .runtime
            .bg_pipeline_state
            .consume_startup_transfer_entry_delay_dot()
        {
            return Mode3TransferDot::not_served();
        }

        let transfer_dot = if !self.current_dot_arbitration().can_serve_bg_transfer() {
            self.runtime.bg_pipeline_state.extend_mode3_by_one_dot();
            Mode3TransferDot::not_served()
        } else if self.wait_for_fine_scroll_wrap() {
            return Mode3TransferDot::not_served();
        } else {
            match self.current_transfer() {
                None => Mode3TransferDot::not_served(),
                Some(Mode3CurrentTransfer {
                    readiness: Mode3TransferReadiness::WaitingForFifo(_),
                    ..
                }) => {
                    self.runtime.bg_pipeline_state.extend_mode3_by_one_dot();
                    Mode3TransferDot::not_served()
                }
                Some(Mode3CurrentTransfer {
                    readiness: Mode3TransferReadiness::Ready(plan),
                    ..
                }) => self.execute_transfer_service_plan(plan, vram),
            }
        };

        self.runtime
            .bg_pipeline_state
            .consume_startup_source_window_dot();
        transfer_dot
    }

    #[cfg(test)]
    pub(in crate::ppu) fn advance_mode3_output_phase(&mut self) -> Mode3TransferDot {
        let mut vram = crate::bus::VramDomain::from_bytes(&[0; 0x2000]);
        vram.set_acquired(BusMaster::Ppu, true);
        self.advance_mode3_output_phase_with_vram(&VramBusView::new(BusMaster::Ppu, &mut vram))
    }

    /// Accounts for a dot on which nothing stalls the pipeline before the first pixel. Returns whether the dot only waits for the fine-scroll comparator to wrap.
    fn wait_for_fine_scroll_wrap(&mut self) -> bool {
        let state = &mut self.runtime.bg_pipeline_state;
        if state.visible_pixels_output != 0 || state.window_started_this_line {
            return false;
        }

        state.fine_scroll.record_pipeline_dot();
        state.scx_discard_remaining == 0 && state.fine_scroll.consume_wrap_dot()
    }

    fn advance_fine_scroll_comparator(&mut self) {
        if self.runtime.bg_pipeline_state.fine_scroll.matched
            || self.runtime.bg_pipeline_state.visible_pixels_output != 0
            || self.runtime.bg_pipeline_state.window_started_this_line
        {
            return;
        }

        let scx = self.fine_scroll_comparator_scx();
        let line_dot = self.line_dot;
        let state = &mut self.runtime.bg_pipeline_state;
        if state.advance_fine_scroll(scx) {
            state.bg_fetch_timeline.first_slice_start_dot =
                line_dot + 1 - FINE_SCROLL_COMPARE_DELAY_DOTS;
        }
    }

    pub(in crate::ppu) fn current_dot_has_pending_obj_hit(&self) -> bool {
        self.obj_enabled()
            && self
                .runtime
                .obj_pipeline_state
                .pending_hits_own_current_dot(self.current_obj_hit_ownership())
    }

    pub(in crate::ppu) fn current_dot_arbitration(&self) -> Mode3DotArbitration {
        let has_pending_obj_hit = self.current_dot_has_pending_obj_hit();
        let obj_fetch_can_start = self.runtime.obj_pipeline_state.fetch.stage
            == PpuObjFetcherStage::Idle
            && self.obj_enabled()
            && has_pending_obj_hit;

        Mode3DotArbitration {
            bg_transfer_can_advance: !has_pending_obj_hit,
            obj_fetch_can_start_from_fifo_backed_transfer: obj_fetch_can_start,
            obj_fetch_can_start_from_queued_bg_fill: obj_fetch_can_start,
        }
    }

    #[cfg(test)]
    pub(in crate::ppu) fn current_transfer_service_plan(&self) -> Option<Mode3TransferServicePlan> {
        self.current_transfer()
            .map(|transfer| transfer.service_plan())
    }

    pub(in crate::ppu) fn current_transfer(&self) -> Option<Mode3CurrentTransfer> {
        self.mode3_transfer_policy().current_transfer(
            self.runtime.bg_pipeline_state.fifo.is_empty(),
            self.runtime.bg_pipeline_state.effective_fifo_is_empty(),
        )
    }
}
