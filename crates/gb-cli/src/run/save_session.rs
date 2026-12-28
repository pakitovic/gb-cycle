use crate::host_io::writeln_checked;
use crate::options::RunOptions;
use crate::run::machine::CliMachine;
use crate::save_key::{derive_save_key, parse_save_key};
use gb_persistence::{FilesystemCartridgeSaveStore, uses_battery_backed_hardware_persistence};
use gb_session::{CartridgeSaveSession, ExistingSave};
use std::io::Write;
use std::path::Path;

pub(crate) fn open_save_session(
    save_root: Option<&Path>,
    options: &RunOptions,
    rom_path: &Path,
    machine: &mut CliMachine,
    stderr: &mut dyn Write,
    existing_save: ExistingSave,
) -> Result<Option<CartridgeSaveSession>, String> {
    let Some(save_root) = save_root else {
        return Ok(None);
    };

    if !uses_battery_backed_hardware_persistence(machine.cartridge().persistence_metadata()) {
        writeln_checked(stderr, "save=skipped not_battery_backed=true")?;
        return Ok(None);
    }

    let key = if let Some(key) = &options.save_key {
        parse_save_key(key)?
    } else {
        derive_save_key(rom_path)?
    };
    let store = FilesystemCartridgeSaveStore::new(save_root);
    let session = match machine {
        CliMachine::Buffered(machine) => {
            CartridgeSaveSession::open(store, key, existing_save, machine)
        }
        CliMachine::Summary(machine) => {
            CartridgeSaveSession::open(store, key, existing_save, machine)
        }
    }
    .map_err(|error| error.to_string())?;
    if let Some(elapsed_seconds) = session.restored_elapsed_seconds() {
        writeln_checked(
            stderr,
            &format!(
                "save_loaded path={} elapsed_seconds={elapsed_seconds}",
                session.path().display()
            ),
        )?;
    }

    Ok(Some(session))
}
