use gb_core::{BootRomAssetKind, BootRomAssets, StartupMode};
use gb_desktop::BootRomVerificationMode;
use gb_session::{load_boot_rom_directory, load_boot_rom_file, read_verified_boot_rom};
use std::fmt;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MissingBootRomAsset {
    SourceUnconfigured,
    Path(PathBuf),
}

impl fmt::Display for MissingBootRomAsset {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SourceUnconfigured => write!(
                f,
                "boot ROM root is not configured; choose a boot ROM directory"
            ),
            Self::Path(path) => write!(f, "boot ROM asset missing at {}", path.display()),
        }
    }
}

pub fn load_boot_rom_assets(
    search_path: Option<&Path>,
    verification_mode: BootRomVerificationMode,
    asset: impl Into<BootRomAssetKind>,
    startup_mode: StartupMode,
    current_dir: &Path,
) -> Result<BootRomAssets, String> {
    let asset = asset.into();
    if startup_mode != StartupMode::RealBoot {
        return Ok(BootRomAssets::none());
    }

    let Some(source) = resolve_boot_rom_source(search_path, current_dir) else {
        match verification_mode {
            BootRomVerificationMode::Off => {}
            BootRomVerificationMode::Warn => {
                eprintln!("warning: {}", MissingBootRomAsset::SourceUnconfigured)
            }
            BootRomVerificationMode::Strict => {
                return Err(MissingBootRomAsset::SourceUnconfigured.to_string());
            }
        }
        return Ok(BootRomAssets::none());
    };
    let image_path = boot_rom_image_path(&source, asset);
    match verification_mode {
        BootRomVerificationMode::Off => {}
        BootRomVerificationMode::Warn => {
            if let Err(error) = read_verified_boot_rom(&image_path, asset) {
                eprintln!("warning: {error}");
            }
        }
        BootRomVerificationMode::Strict => {
            read_verified_boot_rom(&image_path, asset).map_err(|error| error.to_string())?;
        }
    }

    if source.is_file() {
        return load_boot_rom_file(&source, asset).map_err(|error| error.to_string());
    }

    if !source.is_dir() {
        return Ok(BootRomAssets::none());
    }

    load_boot_rom_directory(&source).map_err(|error| {
        format!(
            "failed to load boot ROM assets from {}: {error}",
            source.display()
        )
    })
}

pub fn missing_boot_rom_asset(
    search_path: Option<&Path>,
    asset: impl Into<BootRomAssetKind>,
    current_dir: &Path,
) -> Result<Option<MissingBootRomAsset>, String> {
    let asset = asset.into();
    let Some(source) = resolve_boot_rom_source(search_path, current_dir) else {
        return Ok(Some(MissingBootRomAsset::SourceUnconfigured));
    };
    if !path_exists(&source)? {
        return Ok(Some(MissingBootRomAsset::Path(source)));
    }
    if source.is_file() {
        return Ok(None);
    }
    if source.is_dir() {
        let image_path = boot_rom_image_path(&source, asset);
        if !path_exists(&image_path)? {
            return Ok(Some(MissingBootRomAsset::Path(image_path)));
        }
    }

    Ok(None)
}

fn resolve_boot_rom_source(explicit_source: Option<&Path>, current_dir: &Path) -> Option<PathBuf> {
    if let Some(explicit_source) = explicit_source {
        return Some(resolve_path(current_dir, explicit_source));
    }
    None
}

pub fn resolve_path(current_dir: &Path, path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        current_dir.join(path)
    }
}

fn path_exists(path: &Path) -> Result<bool, String> {
    path.try_exists().map_err(|error| {
        format!(
            "failed to inspect boot ROM path {}: {}",
            path.display(),
            error
        )
    })
}

fn boot_rom_image_path(source: &Path, asset: impl Into<BootRomAssetKind>) -> PathBuf {
    if source.is_file() {
        return source.to_path_buf();
    }

    source.join(asset.into().filename())
}

#[cfg(test)]
mod test;
