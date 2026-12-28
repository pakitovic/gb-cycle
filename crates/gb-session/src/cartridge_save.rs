use gb_core::debugger::TraceSink;
use gb_core::{CartridgePersistentStateError, CartridgeSlot, Machine, PersistentCartState};
use gb_persistence::{
    CartridgeSaveBackendError, CartridgeSaveKey, FilesystemCartridgeSaveStore,
    apply_elapsed_off_session_seconds,
};
use std::fmt;
use std::path::{Path, PathBuf};

/// What [`CartridgeSaveSession::open`] does with a save that is already on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExistingSave {
    Restore,
    /// Keep the state the machine already has, for example the one of a restored save state.
    Ignore,
}

#[derive(Debug)]
pub enum CartridgeSaveSessionError {
    Load {
        path: PathBuf,
        source: Box<CartridgeSaveBackendError>,
    },
    Restore(CartridgePersistentStateError),
    Save {
        path: PathBuf,
        reason: String,
        source: Box<CartridgeSaveBackendError>,
    },
}

impl fmt::Display for CartridgeSaveSessionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Load { path, source } => {
                write!(f, "failed to load save {}: {source}", path.display())
            }
            Self::Restore(error) => {
                write!(f, "failed to restore cartridge persistence: {error:?}")
            }
            Self::Save {
                path,
                reason,
                source,
            } => write!(
                f,
                "failed to save cartridge persistence ({reason}) to {}: {source}",
                path.display()
            ),
        }
    }
}

impl std::error::Error for CartridgeSaveSessionError {}

/// Keeps the save file of the cartridge that a machine is running.
///
/// It decides what to write and where. When to write is up to the frontend, which calls [`Self::flush_if_changed`].
#[derive(Debug)]
pub struct CartridgeSaveSession {
    store: FilesystemCartridgeSaveStore,
    key: CartridgeSaveKey,
    path: PathBuf,
    last_saved_state: PersistentCartState,
    restored_elapsed_seconds: Option<u64>,
    writes: usize,
}

impl CartridgeSaveSession {
    /// Opens the save of the cartridge loaded in `machine`. Restoring an existing one also advances its clock by the time the emulator was closed.
    ///
    /// The caller first checks that the cartridge keeps its data, with `gb_persistence::uses_battery_backed_hardware_persistence`.
    pub fn open<S: TraceSink>(
        store: FilesystemCartridgeSaveStore,
        key: CartridgeSaveKey,
        existing_save: ExistingSave,
        machine: &mut Machine<S>,
    ) -> Result<Self, CartridgeSaveSessionError> {
        let metadata = machine.cartridge().persistence_metadata();
        let initial_state = machine.cartridge().persistent_state();
        let mut session = Self {
            path: store.preferred_path_for_state(&key, metadata, &initial_state),
            store,
            key,
            last_saved_state: initial_state,
            restored_elapsed_seconds: None,
            writes: 0,
        };
        if existing_save == ExistingSave::Ignore {
            return Ok(session);
        }

        let load = session
            .store
            .load(&session.key, metadata, &session.last_saved_state)
            .map_err(|source| CartridgeSaveSessionError::Load {
                path: session.path.clone(),
                source: Box::new(source),
            })?;
        if let Some(load) = load {
            let elapsed_seconds = session
                .store
                .current_unix_seconds()
                .saturating_sub(load.envelope.backend_metadata.saved_at_unix_seconds);
            let mut state = load.envelope.persistent_state;
            apply_elapsed_off_session_seconds(&mut state, elapsed_seconds);
            machine
                .restore_cartridge_persistent_state(&state)
                .map_err(CartridgeSaveSessionError::Restore)?;
            session.path = load.path;
            session.restored_elapsed_seconds = Some(elapsed_seconds);
            session.mark_saved(machine.cartridge());
        }
        Ok(session)
    }

    pub fn key(&self) -> &CartridgeSaveKey {
        &self.key
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Seconds between the restored save and its restore, or `None` if there was no save to restore.
    pub fn restored_elapsed_seconds(&self) -> Option<u64> {
        self.restored_elapsed_seconds
    }

    pub fn writes(&self) -> usize {
        self.writes
    }

    pub fn has_unsaved_changes(&self, cartridge: &CartridgeSlot) -> bool {
        cartridge.persistent_state() != self.last_saved_state
    }

    /// Treats the current state of `cartridge` as already saved, without writing it.
    pub fn mark_saved(&mut self, cartridge: &CartridgeSlot) {
        self.last_saved_state = cartridge.persistent_state();
    }

    /// Writes the save if the cartridge changed since the last write, and returns whether it did. `reason` only appears in the error.
    pub fn flush_if_changed(
        &mut self,
        cartridge: &CartridgeSlot,
        reason: &str,
    ) -> Result<bool, CartridgeSaveSessionError> {
        let state = cartridge.persistent_state();
        if state == self.last_saved_state {
            return Ok(false);
        }

        let metadata = cartridge.persistence_metadata();
        let write = self
            .store
            .save(&self.key, metadata, &state)
            .map_err(|source| CartridgeSaveSessionError::Save {
                path: self
                    .store
                    .preferred_path_for_state(&self.key, metadata, &state),
                reason: reason.to_string(),
                source: Box::new(source),
            })?;
        self.path = write.path;
        self.last_saved_state = state;
        self.writes += 1;
        Ok(true)
    }
}
