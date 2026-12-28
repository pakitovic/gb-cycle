use std::path::Path;

use gb_core::{
    BootRomAssetKind, BootRomAssets, ConsoleModel, HardwareRevision, HostPlatform, MachineConfig,
};
use gb_session::{BootRomFileError, read_verified_boot_rom};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct BootRomProfile {
    console_model: ConsoleModel,
    hardware_revision: HardwareRevision,
    host_platform: HostPlatform,
}

impl BootRomProfile {
    pub(crate) const fn new(
        console_model: ConsoleModel,
        hardware_revision: HardwareRevision,
        host_platform: HostPlatform,
    ) -> Self {
        Self {
            console_model,
            hardware_revision,
            host_platform,
        }
    }
}

pub(crate) fn asset_for_profile(
    console_model: ConsoleModel,
    hardware_revision: HardwareRevision,
    host_platform: HostPlatform,
) -> BootRomAssetKind {
    MachineConfig::new(console_model)
        .with_revision(hardware_revision)
        .with_host_platform(host_platform)
        .boot_rom_asset_kind()
}

pub(crate) fn load_verified_boot_rom_assets(
    root: &Path,
    profiles: &[BootRomProfile],
) -> Result<BootRomAssets, BootRomFileError> {
    if !root.exists() {
        return Err(BootRomFileError::DirectoryNotFound {
            path: root.to_path_buf(),
        });
    }
    if !root.is_dir() {
        return Err(BootRomFileError::NotADirectory {
            path: root.to_path_buf(),
        });
    }

    let mut assets = BootRomAssets::none();
    for asset in required_assets(profiles) {
        let path = root.join(asset.filename());
        let bytes = read_verified_boot_rom(&path, asset)?;
        assets
            .insert_asset_bytes(asset, bytes)
            .map_err(|source| BootRomFileError::Rejected { path, source })?;
    }
    Ok(assets)
}

fn required_assets(profiles: &[BootRomProfile]) -> Vec<BootRomAssetKind> {
    let mut assets = Vec::new();
    for profile in profiles {
        let asset = asset_for_profile(
            profile.console_model,
            profile.hardware_revision,
            profile.host_platform,
        );
        if !assets.contains(&asset) {
            assets.push(asset);
        }
    }
    assets
}

#[cfg(test)]
pub(super) fn required_assets_for_test(profiles: &[BootRomProfile]) -> Vec<BootRomAssetKind> {
    required_assets(profiles)
}
