//! What every frontend does around a machine and does not depend on its user interface: reading and verifying boot ROM files, and keeping the cartridge save of the running game.

mod boot_rom;
mod cartridge_save;

pub use boot_rom::{
    BootRomFileError, load_boot_rom_directory, load_boot_rom_file, read_verified_boot_rom,
    sha256_hex,
};
pub use cartridge_save::{CartridgeSaveSession, CartridgeSaveSessionError, ExistingSave};
