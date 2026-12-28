use gb_core::{Machine, TraceSummaryBuffer};
use gb_desktop::{DEFAULT_SAVE_FLUSH_DEBOUNCE, DesktopSaveFlushPolicy};
use gb_persistence::{
    CartridgeSaveFileExtension, CartridgeSaveKey, FilesystemCartridgeSaveStore,
    uses_battery_backed_hardware_persistence,
};
use gb_session::{CartridgeSaveSession, ExistingSave};
use std::path::{Path, PathBuf};
use std::time::Instant;

pub struct DesktopSaveSession {
    save: CartridgeSaveSession,
    flush_policy: DesktopSaveFlushPolicy,
    pending_debounced_flush_deadline: Option<Instant>,
}

impl DesktopSaveSession {
    pub fn open(
        save_root: Option<&Path>,
        flush_policy: DesktopSaveFlushPolicy,
        key: Option<CartridgeSaveKey>,
        machine: &mut Machine<TraceSummaryBuffer>,
    ) -> Result<Option<Self>, String> {
        Self::open_with_file_extension(
            save_root,
            flush_policy,
            key,
            CartridgeSaveFileExtension::P1,
            machine,
        )
    }

    pub fn open_with_file_extension(
        save_root: Option<&Path>,
        flush_policy: DesktopSaveFlushPolicy,
        key: Option<CartridgeSaveKey>,
        file_extension: CartridgeSaveFileExtension,
        machine: &mut Machine<TraceSummaryBuffer>,
    ) -> Result<Option<Self>, String> {
        let Some(save_root) = save_root else {
            return Ok(None);
        };

        if !uses_battery_backed_hardware_persistence(machine.cartridge().persistence_metadata()) {
            return Ok(None);
        }

        let Some(key) = key else {
            return Ok(None);
        };

        let store = FilesystemCartridgeSaveStore::with_file_extension(save_root, file_extension);
        let save = CartridgeSaveSession::open(store, key, ExistingSave::Restore, machine)
            .map_err(|error| error.to_string())?;
        Ok(Some(Self {
            save,
            flush_policy,
            pending_debounced_flush_deadline: None,
        }))
    }

    #[allow(dead_code)]
    pub fn save_path(&self) -> PathBuf {
        self.save.path().to_path_buf()
    }

    pub fn flush_policy(&self) -> DesktopSaveFlushPolicy {
        self.flush_policy
    }

    pub fn reset_baseline_from_machine(&mut self, machine: &Machine<TraceSummaryBuffer>) {
        self.save.mark_saved(machine.cartridge());
        self.pending_debounced_flush_deadline = None;
    }

    pub fn maybe_flush_at_frame_boundary(
        &mut self,
        machine: &Machine<TraceSummaryBuffer>,
        now: Instant,
    ) -> Result<bool, String> {
        match self.flush_policy {
            DesktopSaveFlushPolicy::Manual | DesktopSaveFlushPolicy::OnClose => Ok(false),
            DesktopSaveFlushPolicy::OnWrite => self.flush_if_changed(machine, "frame-boundary"),
            DesktopSaveFlushPolicy::Debounced => self.flush_if_debounced(machine, now),
        }
    }

    pub fn flush_if_changed(
        &mut self,
        machine: &Machine<TraceSummaryBuffer>,
        reason: &str,
    ) -> Result<bool, String> {
        let written = self
            .save
            .flush_if_changed(machine.cartridge(), reason)
            .map_err(|error| error.to_string())?;
        self.pending_debounced_flush_deadline = None;
        Ok(written)
    }

    pub fn close(&mut self, machine: &Machine<TraceSummaryBuffer>) -> Result<(), String> {
        if self.flush_policy.flush_on_close() {
            self.flush_if_changed(machine, "close").map(|_| ())
        } else {
            Ok(())
        }
    }

    fn flush_if_debounced(
        &mut self,
        machine: &Machine<TraceSummaryBuffer>,
        now: Instant,
    ) -> Result<bool, String> {
        if !self.save.has_unsaved_changes(machine.cartridge()) {
            self.pending_debounced_flush_deadline = None;
            return Ok(false);
        }

        let deadline = self
            .pending_debounced_flush_deadline
            .get_or_insert(now + DEFAULT_SAVE_FLUSH_DEBOUNCE);
        if now < *deadline {
            return Ok(false);
        }

        self.flush_if_changed(machine, "debounced-frame-boundary")
    }
}

#[cfg(test)]
mod test;
