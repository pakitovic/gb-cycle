use crate::host_io::{resolve_path, validate_explicit_directory_input, writeln_checked};
use crate::options::{BootRomVerificationMode, RunOptions};
use crate::report::format_boot_rom_asset_load_error;
use gb_core::{BootRomAssetKind, BootRomAssets, StartupMode};
use gb_session::{load_boot_rom_directory, read_verified_boot_rom};
use std::io::Write;
use std::path::{Path, PathBuf};

pub(crate) fn load_boot_rom_assets(
    options: &RunOptions,
    current_dir: &Path,
    stderr: &mut dyn Write,
) -> Result<BootRomAssets, String> {
    if options.startup_mode != StartupMode::RealBoot {
        return Ok(BootRomAssets::none());
    }

    let Some(root) = resolve_boot_rom_root(options.boot_rom_dir.as_deref(), current_dir) else {
        match options.boot_rom_verify {
            BootRomVerificationMode::Off => {}
            BootRomVerificationMode::Warn => {
                writeln_checked(
                    stderr,
                    "warning: boot ROM root is not configured; use --boot-rom-dir <dir>",
                )?;
            }
            BootRomVerificationMode::Strict => {
                return Err("boot ROM root is not configured; use --boot-rom-dir <dir>".to_string());
            }
        }
        return Ok(BootRomAssets::none());
    };
    validate_explicit_directory_input("--boot-rom-dir", options.boot_rom_dir.as_deref(), &root)?;
    let asset = BootRomAssetKind::from_machine_profile(
        options.effective_revision(),
        options
            .model
            .sgb_profile_for_standard(options.sgb_video_standard),
    );
    let image_path = root.join(asset.filename());
    match options.boot_rom_verify {
        BootRomVerificationMode::Off => {}
        BootRomVerificationMode::Warn => {
            if let Err(error) = read_verified_boot_rom(&image_path, asset) {
                writeln_checked(stderr, &format!("warning: {error}"))?;
            }
        }
        BootRomVerificationMode::Strict => {
            read_verified_boot_rom(&image_path, asset).map_err(|error| error.to_string())?;
        }
    }

    if !root.is_dir() {
        return Ok(BootRomAssets::none());
    }

    load_boot_rom_directory(&root).map_err(|error| format_boot_rom_asset_load_error(&root, error))
}

pub(crate) fn resolve_boot_rom_root(
    explicit_root: Option<&Path>,
    current_dir: &Path,
) -> Option<PathBuf> {
    if let Some(explicit_root) = explicit_root {
        return Some(resolve_path(current_dir, explicit_root));
    }
    None
}
