use crate::apu::{ApuStartupState, WaveRamStartupPolicy, div_apu_phase_from_system_counter};
use crate::bus::BootRomBusState;
use crate::cartridge::{CartridgeHeader, CartridgeSlot};
use crate::cpu::CpuStartupState;
use crate::dma::DmaStartupState;
use crate::interrupts::InterruptStartupState;
use crate::joypad::JoypadStartupState;
use crate::model::{ConsoleModel, HardwareRevision, SgbHostProfile, StartupMode};
use crate::ppu::{PpuRasterPosition, PpuStartupState};
use crate::save_state::SaveStateByteFingerprint;
use crate::scheduler::CycleContext;
use crate::serial::SerialStartupState;
use crate::timer::TimerStartupState;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const DMG_FAMILY_BOOT_ROM_LEN: usize = 0x0100;
const CGB_BOOT_ROM_RAW_LEN: usize = 0x0800;
const CGB_BOOT_ROM_MAPPED_LEN: usize = 0x0900;
const CGB_BOOT_ROM_UPPER_WINDOW_START: usize = 0x0200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum BootRomAssetKind {
    Dmg0,
    Dmg,
    Mgb,
    Sgb,
    Sgb2,
    Cgb0,
    Cgb,
    CgbE,
    CgbAgb0,
    CgbAgb,
}

impl BootRomAssetKind {
    pub const fn from_revision(revision: HardwareRevision) -> Self {
        match revision {
            HardwareRevision::DmgCpu0 => Self::Dmg0,
            HardwareRevision::DmgCpuA | HardwareRevision::DmgCpuB | HardwareRevision::DmgCpuC => {
                Self::Dmg
            }
            HardwareRevision::CpuMgb => Self::Mgb,
            HardwareRevision::CpuCgb0 => Self::Cgb0,
            HardwareRevision::CpuCgbA
            | HardwareRevision::CpuCgbB
            | HardwareRevision::CpuCgbC
            | HardwareRevision::CpuCgbD => Self::Cgb,
            HardwareRevision::CpuCgbE => Self::CgbE,
            HardwareRevision::CpuAgb0 => Self::CgbAgb0,
            HardwareRevision::CpuAgbA => Self::CgbAgb,
        }
    }

    pub const fn from_sgb_profile(profile: SgbHostProfile) -> Self {
        match profile {
            SgbHostProfile::SgbNtsc | SgbHostProfile::SgbPal => Self::Sgb,
            SgbHostProfile::Sgb2Ntsc => Self::Sgb2,
        }
    }

    pub const fn from_machine_profile(
        revision: HardwareRevision,
        sgb_profile: Option<SgbHostProfile>,
    ) -> Self {
        match sgb_profile {
            Some(profile) => Self::from_sgb_profile(profile),
            None => Self::from_revision(revision),
        }
    }

    pub const fn filename(self) -> &'static str {
        match self {
            Self::Dmg0 => "dmg0_boot.bin",
            Self::Dmg => "dmg_boot.bin",
            Self::Mgb => "mgb_boot.bin",
            Self::Sgb => "sgb_boot.bin",
            Self::Sgb2 => "sgb2_boot.bin",
            Self::Cgb0 => "cgb0_boot.bin",
            Self::Cgb => "cgb_boot.bin",
            Self::CgbE => "cgbE_boot.bin",
            Self::CgbAgb0 => "cgb_agb0_boot.bin",
            Self::CgbAgb => "cgb_agb_boot.bin",
        }
    }

    pub const fn minimum_len(self) -> usize {
        match self {
            Self::Dmg0 | Self::Dmg | Self::Mgb | Self::Sgb | Self::Sgb2 => DMG_FAMILY_BOOT_ROM_LEN,
            Self::Cgb0 | Self::Cgb | Self::CgbE | Self::CgbAgb0 | Self::CgbAgb => {
                CGB_BOOT_ROM_RAW_LEN
            }
        }
    }

    pub const fn expected_size(self) -> usize {
        match self {
            Self::Dmg0 | Self::Dmg | Self::Mgb | Self::Sgb | Self::Sgb2 => DMG_FAMILY_BOOT_ROM_LEN,
            Self::Cgb0 | Self::Cgb | Self::CgbE | Self::CgbAgb0 | Self::CgbAgb => {
                CGB_BOOT_ROM_MAPPED_LEN
            }
        }
    }

    pub const fn expected_sha256(self) -> &'static str {
        match self {
            Self::Dmg0 => "26e71cf01e301e5dc40e987cd2ecbf6d0276245890ac829db2a25323da86818e",
            Self::Dmg => "cf053eccb4ccafff9e67339d4e78e98dce7d1ed59be819d2a1ba2232c6fce1c7",
            Self::Mgb => "a8cb5f4f1f16f2573ed2ecd8daedb9c5d1dd2c30a481f9b179b5d725d95eafe2",
            Self::Sgb => "0e4ddff32fc9d1eeaae812a157dd246459b00c9e14f2f61751f661f32361e360",
            Self::Sgb2 => "fd243c4fb27008986316ce3df29e9cfbcdc0cd52704970555a8bb76edbec3988",
            Self::Cgb0 => "3a307a41689bee99a9a32ea021bf45136906c86b2e4f06c806738398e4f92e45",
            Self::Cgb => "b4f2e416a35eef52cba161b159c7c8523a92594facb924b3ede0d722867c50c7",
            Self::CgbE => "c56299bedd56debdbf36442238636bf5887a65c5173b33995682052353804da9",
            Self::CgbAgb0 => "fe2d45405531756d87622abde6127c804bd675cb968081b2c052497a470ffeb2",
            Self::CgbAgb => "fe3cceb79930c4cb6c6f62f742c2562fd4c96b827584ef8ea89d49b387bd6860",
        }
    }

    pub const fn uses_cgb_mapping(self) -> bool {
        matches!(
            self,
            Self::Cgb0 | Self::Cgb | Self::CgbE | Self::CgbAgb0 | Self::CgbAgb
        )
    }
}

impl From<HardwareRevision> for BootRomAssetKind {
    fn from(value: HardwareRevision) -> Self {
        Self::from_revision(value)
    }
}

impl From<SgbHostProfile> for BootRomAssetKind {
    fn from(value: SgbHostProfile) -> Self {
        Self::from_sgb_profile(value)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct BootRomAssets {
    dmg0: Option<Vec<u8>>,
    dmg: Option<Vec<u8>>,
    mgb: Option<Vec<u8>>,
    sgb: Option<Vec<u8>>,
    sgb2: Option<Vec<u8>>,
    cgb0: Option<Vec<u8>>,
    cgb: Option<Vec<u8>>,
    cgb_e: Option<Vec<u8>>,
    cgb_agb0: Option<Vec<u8>>,
    cgb_agb: Option<Vec<u8>>,
}

#[derive(Debug)]
pub enum BootRomAssetError {
    DirectoryNotFound {
        path: PathBuf,
    },
    NotADirectory {
        path: PathBuf,
    },
    ReadFailed {
        path: PathBuf,
        source: io::Error,
    },
    ImageTooShort {
        path: PathBuf,
        expected_at_least: usize,
        actual: usize,
    },
}

impl fmt::Display for BootRomAssetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DirectoryNotFound { path } => {
                write!(
                    f,
                    "boot ROM asset directory does not exist: {}",
                    path.display()
                )
            }
            Self::NotADirectory { path } => {
                write!(
                    f,
                    "boot ROM asset path is not a directory: {}",
                    path.display()
                )
            }
            Self::ReadFailed { path, .. } => {
                write!(f, "failed to read boot ROM asset: {}", path.display())
            }
            Self::ImageTooShort {
                path,
                expected_at_least,
                actual,
            } => write!(
                f,
                "boot ROM asset at {} is too short: expected at least {} bytes, got {}",
                path.display(),
                expected_at_least,
                actual
            ),
        }
    }
}

impl std::error::Error for BootRomAssetError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::ReadFailed { source, .. } => Some(source),
            Self::DirectoryNotFound { .. }
            | Self::NotADirectory { .. }
            | Self::ImageTooShort { .. } => None,
        }
    }
}

impl BootRomAssets {
    pub const fn none() -> Self {
        Self {
            dmg0: None,
            dmg: None,
            mgb: None,
            sgb: None,
            sgb2: None,
            cgb0: None,
            cgb: None,
            cgb_e: None,
            cgb_agb0: None,
            cgb_agb: None,
        }
    }

    pub fn from_directory(path: impl AsRef<Path>) -> Result<Self, BootRomAssetError> {
        let path = path.as_ref();
        if !path.exists() {
            return Err(BootRomAssetError::DirectoryNotFound {
                path: path.to_path_buf(),
            });
        }
        if !path.is_dir() {
            return Err(BootRomAssetError::NotADirectory {
                path: path.to_path_buf(),
            });
        }

        Ok(Self {
            dmg0: read_boot_rom_file(path, BootRomAssetKind::Dmg0)?,
            dmg: read_boot_rom_file(path, BootRomAssetKind::Dmg)?,
            mgb: read_boot_rom_file(path, BootRomAssetKind::Mgb)?,
            sgb: read_boot_rom_file(path, BootRomAssetKind::Sgb)?,
            sgb2: read_boot_rom_file(path, BootRomAssetKind::Sgb2)?,
            cgb0: read_boot_rom_file(path, BootRomAssetKind::Cgb0)?,
            cgb: read_boot_rom_file(path, BootRomAssetKind::Cgb)?,
            cgb_e: read_boot_rom_file(path, BootRomAssetKind::CgbE)?,
            cgb_agb0: read_boot_rom_file(path, BootRomAssetKind::CgbAgb0)?,
            cgb_agb: read_boot_rom_file(path, BootRomAssetKind::CgbAgb)?,
        })
    }

    pub fn with_bytes(
        mut self,
        revision: HardwareRevision,
        bytes: Vec<u8>,
    ) -> Result<Self, BootRomAssetError> {
        self.insert_bytes(revision, bytes)?;
        Ok(self)
    }

    pub fn with_asset_bytes(
        mut self,
        asset: impl Into<BootRomAssetKind>,
        bytes: Vec<u8>,
    ) -> Result<Self, BootRomAssetError> {
        self.insert_asset_bytes(asset, bytes)?;
        Ok(self)
    }

    pub fn insert_bytes(
        &mut self,
        revision: HardwareRevision,
        bytes: Vec<u8>,
    ) -> Result<(), BootRomAssetError> {
        self.insert_asset_bytes(BootRomAssetKind::from_revision(revision), bytes)
    }

    pub fn insert_asset_bytes(
        &mut self,
        asset: impl Into<BootRomAssetKind>,
        bytes: Vec<u8>,
    ) -> Result<(), BootRomAssetError> {
        let asset = asset.into();
        validate_boot_rom_len(asset.minimum_len(), &bytes, Path::new(asset.filename()))?;
        *self.bytes_slot_mut(asset) = Some(bytes);
        Ok(())
    }

    pub const fn filename(revision: HardwareRevision) -> &'static str {
        revision.boot_rom_filename()
    }

    pub const fn filename_for_asset(asset: BootRomAssetKind) -> &'static str {
        asset.filename()
    }

    pub fn has_image(&self, revision: HardwareRevision) -> bool {
        self.has_asset(BootRomAssetKind::from_revision(revision))
    }

    pub fn has_asset(&self, asset: impl Into<BootRomAssetKind>) -> bool {
        self.bytes_for(asset.into()).is_some()
    }

    pub fn is_empty(&self) -> bool {
        self.dmg0.is_none()
            && self.dmg.is_none()
            && self.mgb.is_none()
            && self.sgb.is_none()
            && self.sgb2.is_none()
            && self.cgb0.is_none()
            && self.cgb.is_none()
            && self.cgb_e.is_none()
            && self.cgb_agb0.is_none()
            && self.cgb_agb.is_none()
    }

    pub fn read_byte(&self, revision: HardwareRevision, address: u16) -> Option<u8> {
        self.read_asset_byte(BootRomAssetKind::from_revision(revision), address)
    }

    pub fn read_asset_byte(&self, asset: impl Into<BootRomAssetKind>, address: u16) -> Option<u8> {
        let asset = asset.into();
        let bytes = self.bytes_for(asset)?;

        if asset.uses_cgb_mapping() {
            read_cgb_boot_rom_byte(bytes, address)
        } else {
            bytes.get(address as usize).copied()
        }
    }

    pub fn fingerprint(&self, revision: HardwareRevision) -> Option<SaveStateByteFingerprint> {
        self.fingerprint_asset(BootRomAssetKind::from_revision(revision))
    }

    pub fn fingerprint_asset(
        &self,
        asset: impl Into<BootRomAssetKind>,
    ) -> Option<SaveStateByteFingerprint> {
        self.bytes_for(asset.into())
            .map(SaveStateByteFingerprint::from_bytes)
    }

    pub(crate) fn dynamic_payload_bytes(&self) -> usize {
        self.dmg0.as_ref().map(Vec::len).unwrap_or(0)
            + self.dmg.as_ref().map(Vec::len).unwrap_or(0)
            + self.mgb.as_ref().map(Vec::len).unwrap_or(0)
            + self.sgb.as_ref().map(Vec::len).unwrap_or(0)
            + self.sgb2.as_ref().map(Vec::len).unwrap_or(0)
            + self.cgb0.as_ref().map(Vec::len).unwrap_or(0)
            + self.cgb.as_ref().map(Vec::len).unwrap_or(0)
            + self.cgb_e.as_ref().map(Vec::len).unwrap_or(0)
            + self.cgb_agb0.as_ref().map(Vec::len).unwrap_or(0)
            + self.cgb_agb.as_ref().map(Vec::len).unwrap_or(0)
    }

    fn bytes_for(&self, asset: BootRomAssetKind) -> Option<&[u8]> {
        match asset {
            BootRomAssetKind::Dmg0 => self.dmg0.as_deref(),
            BootRomAssetKind::Dmg => self.dmg.as_deref(),
            BootRomAssetKind::Mgb => self.mgb.as_deref(),
            BootRomAssetKind::Sgb => self.sgb.as_deref(),
            BootRomAssetKind::Sgb2 => self.sgb2.as_deref(),
            BootRomAssetKind::Cgb0 => self.cgb0.as_deref(),
            BootRomAssetKind::Cgb => self.cgb.as_deref(),
            BootRomAssetKind::CgbE => self.cgb_e.as_deref(),
            BootRomAssetKind::CgbAgb0 => self.cgb_agb0.as_deref(),
            BootRomAssetKind::CgbAgb => self.cgb_agb.as_deref(),
        }
    }

    fn bytes_slot_mut(&mut self, asset: BootRomAssetKind) -> &mut Option<Vec<u8>> {
        match asset {
            BootRomAssetKind::Dmg0 => &mut self.dmg0,
            BootRomAssetKind::Dmg => &mut self.dmg,
            BootRomAssetKind::Mgb => &mut self.mgb,
            BootRomAssetKind::Sgb => &mut self.sgb,
            BootRomAssetKind::Sgb2 => &mut self.sgb2,
            BootRomAssetKind::Cgb0 => &mut self.cgb0,
            BootRomAssetKind::Cgb => &mut self.cgb,
            BootRomAssetKind::CgbE => &mut self.cgb_e,
            BootRomAssetKind::CgbAgb0 => &mut self.cgb_agb0,
            BootRomAssetKind::CgbAgb => &mut self.cgb_agb,
        }
    }
}

fn read_cgb_boot_rom_byte(bytes: &[u8], address: u16) -> Option<u8> {
    let address = address as usize;

    match address {
        0x0000..=0x00FF => bytes.get(address).copied(),
        0x0200..=0x08FF => {
            let source_address = if bytes.len() >= CGB_BOOT_ROM_MAPPED_LEN {
                address
            } else {
                address - (CGB_BOOT_ROM_UPPER_WINDOW_START - DMG_FAMILY_BOOT_ROM_LEN)
            };
            bytes.get(source_address).copied()
        }
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum StartupMemoryPolicy {
    DeterministicPatterned,
    DmgBootLogoVram,
    CgbRealBootEntry,
    CgbRealBootEntryWithDmgBootLogoVram,
    CgbRealBootEntryWithDmgBootLogoTiles,
}

impl StartupMemoryPolicy {
    pub(crate) fn initialize_vram(self, bytes: &mut [u8]) {
        match self {
            Self::DeterministicPatterned => {}
            Self::DmgBootLogoVram => apply_dmg_boot_logo_vram(bytes),
            Self::CgbRealBootEntry => initialize_cgb_real_boot_entry_vram(bytes),
            Self::CgbRealBootEntryWithDmgBootLogoTiles => {
                initialize_cgb_real_boot_entry_vram(bytes);
                apply_dmg_boot_logo_tile_vram(bytes);
            }
            Self::CgbRealBootEntryWithDmgBootLogoVram => {
                initialize_cgb_real_boot_entry_vram(bytes);
                apply_dmg_boot_logo_vram(bytes);
            }
        }
    }

    pub(crate) fn initialize_wram(self, bytes: &mut [u8]) {
        match self {
            Self::DeterministicPatterned | Self::DmgBootLogoVram => self.fill_bytes(bytes, 0xC000),
            Self::CgbRealBootEntry
            | Self::CgbRealBootEntryWithDmgBootLogoVram
            | Self::CgbRealBootEntryWithDmgBootLogoTiles => bytes.fill(0),
        }
    }

    pub(crate) fn initialize_hram(self, bytes: &mut [u8]) {
        match self {
            Self::DeterministicPatterned | Self::DmgBootLogoVram => self.fill_bytes(bytes, 0xFF80),
            Self::CgbRealBootEntry
            | Self::CgbRealBootEntryWithDmgBootLogoVram
            | Self::CgbRealBootEntryWithDmgBootLogoTiles => {
                initialize_cgb_real_boot_entry_hram(bytes);
            }
        }
    }

    fn fill_bytes(self, bytes: &mut [u8], base_address: u16) {
        match self {
            Self::DeterministicPatterned | Self::DmgBootLogoVram => {
                fill_deterministic_startup_pattern(bytes, base_address)
            }
            Self::CgbRealBootEntry
            | Self::CgbRealBootEntryWithDmgBootLogoVram
            | Self::CgbRealBootEntryWithDmgBootLogoTiles => {}
        }
    }
}

pub const DMG_BOOT_LOGO_TILE_VRAM_START: u16 = 0x8010;
pub const DMG_BOOT_LOGO_MAP_VRAM_START: u16 = 0x9904;
pub const DMG_BOOT_LOGO_TILE_BYTES: [u8; 200] = [
    0xF0, 0xF0, 0xFC, 0xFC, 0xFC, 0xFC, 0xF3, 0xF3, 0x3C, 0x3C, 0x3C, 0x3C, 0x3C, 0x3C, 0x3C, 0x3C,
    0xF0, 0xF0, 0xF0, 0xF0, 0x00, 0x00, 0xF3, 0xF3, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xCF, 0xCF,
    0x00, 0x00, 0x0F, 0x0F, 0x3F, 0x3F, 0x0F, 0x0F, 0x00, 0x00, 0x00, 0x00, 0xC0, 0xC0, 0x0F, 0x0F,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xF0, 0xF0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xF3, 0xF3,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xC0, 0xC0, 0x03, 0x03, 0x03, 0x03, 0x03, 0x03, 0xFF, 0xFF,
    0xC0, 0xC0, 0xC0, 0xC0, 0xC0, 0xC0, 0xC3, 0xC3, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xFC, 0xFC,
    0xF3, 0xF3, 0xF0, 0xF0, 0xF0, 0xF0, 0xF0, 0xF0, 0x3C, 0x3C, 0xFC, 0xFC, 0xFC, 0xFC, 0x3C, 0x3C,
    0xF3, 0xF3, 0xF3, 0xF3, 0xF3, 0xF3, 0xF3, 0xF3, 0xF3, 0xF3, 0xC3, 0xC3, 0xC3, 0xC3, 0xC3, 0xC3,
    0xCF, 0xCF, 0xCF, 0xCF, 0xCF, 0xCF, 0xCF, 0xCF, 0x3C, 0x3C, 0x3F, 0x3F, 0x3C, 0x3C, 0x0F, 0x0F,
    0x3C, 0x3C, 0xFC, 0xFC, 0x00, 0x00, 0xFC, 0xFC, 0xFC, 0xFC, 0xF0, 0xF0, 0xF0, 0xF0, 0xF0, 0xF0,
    0xF3, 0xF3, 0xF3, 0xF3, 0xF3, 0xF3, 0xF0, 0xF0, 0xC3, 0xC3, 0xC3, 0xC3, 0xC3, 0xC3, 0xFF, 0xFF,
    0xCF, 0xCF, 0xCF, 0xCF, 0xCF, 0xCF, 0xC3, 0xC3, 0x0F, 0x0F, 0x0F, 0x0F, 0x0F, 0x0F, 0xFC, 0xFC,
    0x3C, 0x42, 0xB9, 0xA5, 0xB9, 0xA5, 0x42, 0x3C,
];
pub const DMG_BOOT_LOGO_MAP_BYTES: [u8; 44] = [
    0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, 0x0C, 0x19, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x0D, 0x0E, 0x0F, 0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18,
];

fn initialize_cgb_real_boot_entry_vram(bytes: &mut [u8]) {
    bytes.fill(0);
    let copy_len = CGB_REAL_BOOT_VRAM_PREFIX.len().min(bytes.len());
    bytes[..copy_len].copy_from_slice(&CGB_REAL_BOOT_VRAM_PREFIX[..copy_len]);
}

fn initialize_cgb_real_boot_entry_hram(bytes: &mut [u8]) {
    bytes.fill(0);
    let copy_len = CGB_BOOT_LOGO_HRAM_PREFIX.len().min(bytes.len());
    bytes[..copy_len].copy_from_slice(&CGB_BOOT_LOGO_HRAM_PREFIX[..copy_len]);
}

fn apply_dmg_boot_logo_vram(bytes: &mut [u8]) {
    apply_dmg_boot_logo_tile_vram(bytes);
    apply_dmg_boot_logo_tilemap_vram(bytes);
}

fn apply_dmg_boot_logo_tile_vram(bytes: &mut [u8]) {
    for (index, byte) in DMG_BOOT_LOGO_TILE_BYTES.iter().copied().enumerate() {
        write_vram_backing_byte(
            bytes,
            DMG_BOOT_LOGO_TILE_VRAM_START + (index as u16 * 2),
            byte,
        );
    }
}

fn apply_dmg_boot_logo_tilemap_vram(bytes: &mut [u8]) {
    for (index, byte) in DMG_BOOT_LOGO_MAP_BYTES.iter().copied().enumerate() {
        write_vram_backing_byte(bytes, DMG_BOOT_LOGO_MAP_VRAM_START + index as u16, byte);
    }
}

fn write_vram_backing_byte(bytes: &mut [u8], address: u16, value: u8) {
    if let Some(offset) = address.checked_sub(0x8000).map(usize::from)
        && let Some(byte) = bytes.get_mut(offset)
    {
        *byte = value;
    }
}

const CGB_BOOT_LOGO_HRAM_PREFIX: [u8; 48] = [
    0xCE, 0xED, 0x66, 0x66, 0xCC, 0x0D, 0x00, 0x0B, 0x03, 0x73, 0x00, 0x83, 0x00, 0x0C, 0x00, 0x0D,
    0x00, 0x08, 0x11, 0x1F, 0x88, 0x89, 0x00, 0x0E, 0xDC, 0xCC, 0x6E, 0xE6, 0xDD, 0xDD, 0xD9, 0x99,
    0xBB, 0xBB, 0x67, 0x63, 0x6E, 0x0E, 0xEC, 0xCC, 0xDD, 0xDC, 0x99, 0x9F, 0xBB, 0xB9, 0x33, 0x3E,
];

const CGB_REAL_BOOT_VRAM_PREFIX: [u8; 32] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0xF0, 0x00, 0xF0, 0x00, 0xFC, 0x00, 0xFC, 0x00, 0xFC, 0x00, 0xFC, 0x00, 0xF3, 0x00, 0xF3, 0x00,
];

fn fill_deterministic_startup_pattern(bytes: &mut [u8], base_address: u16) {
    for (offset, byte) in bytes.iter_mut().enumerate() {
        let address = base_address.wrapping_add(offset as u16);
        *byte = deterministic_startup_byte(address);
    }
}

const fn deterministic_startup_byte(address: u16) -> u8 {
    let low = address as u8;
    let high = (address >> 8) as u8;
    let mixed = low.wrapping_mul(0x3D) ^ high.wrapping_mul(0xA7) ^ 0x5A;
    mixed.rotate_left(((address >> 1) & 0x07) as u32) ^ 0xA5
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct BootAudioSnapshot {
    pub nr10: u8,
    pub nr11: u8,
    pub nr12: u8,
    pub nr13: u8,
    pub nr14: u8,
    pub nr21: u8,
    pub nr22: u8,
    pub nr23: u8,
    pub nr24: u8,
    pub nr30: u8,
    pub nr31: u8,
    pub nr32: u8,
    pub nr33: u8,
    pub nr34: u8,
    pub nr41: u8,
    pub nr42: u8,
    pub nr43: u8,
    pub nr44: u8,
    pub nr50: u8,
    pub nr51: u8,
    pub nr52: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct BootIoSnapshot {
    pub p1: u8,
    pub sb: u8,
    pub sc: u8,
    pub div: u8,
    pub tima: u8,
    pub tma: u8,
    pub tac: u8,
    pub interrupt_flag: u8,
    pub lcdc: u8,
    pub stat: u8,
    pub scy: u8,
    pub scx: u8,
    pub ly: u8,
    pub lyc: u8,
    pub dma: u8,
    pub bgp: u8,
    pub wy: u8,
    pub wx: u8,
    pub interrupt_enable: u8,
    pub audio: BootAudioSnapshot,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct BootDirectBootState {
    pub cpu: CpuStartupState,
    pub io: BootIoSnapshot,
    pub apu: ApuStartupState,
    pub ppu: PpuStartupState,
    pub serial: SerialStartupState,
    pub timer: TimerStartupState,
    pub dma: DmaStartupState,
    pub interrupts: InterruptStartupState,
    pub joypad: JoypadStartupState,
    pub startup_memory_policy: StartupMemoryPolicy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct BootRealBootPowerOnState {
    pub timer: TimerStartupState,
    pub serial: SerialStartupState,
    pub dma: DmaStartupState,
    pub joypad: JoypadStartupState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum BootStatus {
    Ready,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BootController {
    console_model: ConsoleModel,
    revision: HardwareRevision,
    sgb_profile: Option<SgbHostProfile>,
    startup_mode: StartupMode,
    status: BootStatus,
    boot_rom_mapped: bool,
    boot_rom_assets: BootRomAssets,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BootSaveState {
    console_model: ConsoleModel,
    revision: HardwareRevision,
    sgb_profile: Option<SgbHostProfile>,
    startup_mode: StartupMode,
    status: BootStatus,
    boot_rom_mapped: bool,
    boot_rom_assets: BootRomAssets,
}

impl BootSaveState {
    pub(crate) fn dynamic_payload_bytes(&self) -> usize {
        self.boot_rom_assets.dynamic_payload_bytes()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BootSnapshot {
    pub console_model: ConsoleModel,
    pub revision: HardwareRevision,
    pub sgb_profile: Option<SgbHostProfile>,
    pub boot_rom_asset: BootRomAssetKind,
    pub startup_mode: StartupMode,
    pub status: BootStatus,
    pub boot_rom_mapped: bool,
    pub boot_rom_asset_configured: bool,
    pub startup_memory_policy: StartupMemoryPolicy,
}

impl BootController {
    pub fn new(
        console_model: ConsoleModel,
        revision: HardwareRevision,
        startup_mode: StartupMode,
        boot_rom_assets: BootRomAssets,
    ) -> Self {
        Self::new_with_sgb_profile(console_model, revision, None, startup_mode, boot_rom_assets)
    }

    pub fn new_with_sgb_profile(
        console_model: ConsoleModel,
        revision: HardwareRevision,
        sgb_profile: Option<SgbHostProfile>,
        startup_mode: StartupMode,
        boot_rom_assets: BootRomAssets,
    ) -> Self {
        Self {
            console_model,
            revision,
            sgb_profile,
            startup_mode,
            status: BootStatus::Ready,
            boot_rom_mapped: startup_mode.requires_boot_rom(),
            boot_rom_assets,
        }
    }

    pub fn console_model(&self) -> ConsoleModel {
        self.console_model
    }

    pub(crate) fn capture_save_state(&self) -> BootSaveState {
        BootSaveState {
            console_model: self.console_model,
            revision: self.revision,
            sgb_profile: self.sgb_profile,
            startup_mode: self.startup_mode,
            status: self.status,
            boot_rom_mapped: self.boot_rom_mapped,
            boot_rom_assets: self.boot_rom_assets.clone(),
        }
    }

    pub(crate) fn restore_save_state(&mut self, state: &BootSaveState) {
        self.console_model = state.console_model;
        self.revision = state.revision;
        self.sgb_profile = state.sgb_profile;
        self.startup_mode = state.startup_mode;
        self.status = state.status;
        self.boot_rom_mapped = state.boot_rom_mapped;
        self.boot_rom_assets = state.boot_rom_assets.clone();
    }

    pub fn startup_mode(&self) -> StartupMode {
        self.startup_mode
    }

    pub fn status(&self) -> BootStatus {
        self.status
    }

    pub fn revision(&self) -> HardwareRevision {
        self.revision
    }

    pub fn sgb_profile(&self) -> Option<SgbHostProfile> {
        self.sgb_profile
    }

    pub fn boot_rom_asset(&self) -> BootRomAssetKind {
        BootRomAssetKind::from_machine_profile(self.revision, self.sgb_profile)
    }

    pub fn is_boot_rom_mapped(&self) -> bool {
        self.boot_rom_mapped
    }

    pub fn boot_rom_fingerprint(&self) -> Option<SaveStateByteFingerprint> {
        self.boot_rom_assets
            .fingerprint_asset(self.boot_rom_asset())
    }

    pub fn has_boot_rom_asset(&self) -> bool {
        self.boot_rom_assets.has_asset(self.boot_rom_asset())
    }

    pub fn bus_state(&self) -> BootRomBusState {
        if !self.boot_rom_mapped {
            return BootRomBusState::unmapped();
        }

        match self.console_model {
            ConsoleModel::GameBoyColor | ConsoleModel::GameBoyAdvance => {
                BootRomBusState::map_cgb_windows()
            }
            ConsoleModel::GameBoy | ConsoleModel::GameBoyPocket | ConsoleModel::GameBoyLight => {
                BootRomBusState::map_dmg_low_bytes()
            }
        }
    }

    pub fn read_ff50(&self) -> u8 {
        0xFF
    }

    pub fn startup_memory_policy(&self) -> StartupMemoryPolicy {
        match (self.startup_mode, self.console_model.is_cgb_family()) {
            (StartupMode::SkipBoot | StartupMode::CustomBoot, true) => {
                StartupMemoryPolicy::CgbRealBootEntryWithDmgBootLogoTiles
            }
            (StartupMode::SkipBoot | StartupMode::CustomBoot, false) => {
                StartupMemoryPolicy::DmgBootLogoVram
            }
            _ => StartupMemoryPolicy::DeterministicPatterned,
        }
    }

    pub fn read_boot_rom(&self, address: u16) -> u8 {
        self.boot_rom_assets
            .read_asset_byte(self.boot_rom_asset(), address)
            .unwrap_or(0xFF)
    }

    pub fn write_ff50(&mut self, value: u8) -> bool {
        if value != 0 && self.boot_rom_mapped {
            self.boot_rom_mapped = false;
            return true;
        }

        false
    }

    pub fn direct_boot_state(
        &self,
        cartridge: Option<&CartridgeSlot>,
    ) -> Option<BootDirectBootState> {
        if self.startup_mode != StartupMode::SkipBoot {
            return None;
        }

        let system_counter = direct_start_system_counter_for_cartridge(
            self.console_model,
            self.revision,
            self.sgb_profile,
            cartridge,
        );
        let mut io =
            verified_boot_entry_io_snapshot(self.console_model, self.revision, self.sgb_profile);
        io.div = div_from_system_counter(system_counter);
        self.apply_cgb_handoff_raster_io(cartridge, &mut io);
        let apu = build_verified_boot_entry_apu_state(
            self.console_model,
            self.revision,
            system_counter,
            io,
        );

        Some(self.build_skip_boot_state(cartridge, io, apu, system_counter))
    }

    pub(crate) fn real_boot_power_on_state(&self) -> Option<BootRealBootPowerOnState> {
        if self.startup_mode != StartupMode::RealBoot {
            return None;
        }

        Some(BootRealBootPowerOnState {
            timer: TimerStartupState {
                system_counter: real_boot_power_on_system_counter(
                    self.console_model,
                    self.revision,
                ),
                tima: 0x00,
                tma: 0x00,
                tac: 0x00,
            },
            serial: SerialStartupState::from_registers(0x00, 0x00).with_clock_counter(
                real_boot_power_on_serial_clock_counter(self.console_model, self.revision),
            ),
            dma: DmaStartupState {
                source_page_latch: if self.console_model.is_cgb_family() {
                    0x00
                } else {
                    0xFF
                },
            },
            joypad: real_boot_power_on_joypad_state(self.console_model),
        })
    }

    pub(crate) fn machine_skip_boot_state(
        &self,
        cartridge: Option<&CartridgeSlot>,
    ) -> Option<BootDirectBootState> {
        if !self.startup_mode.uses_direct_boot_state() {
            return None;
        }

        let system_counter = direct_start_system_counter_for_cartridge(
            self.console_model,
            self.revision,
            self.sgb_profile,
            cartridge,
        );
        let mut io =
            synthetic_skip_boot_io_snapshot(self.console_model, self.revision, self.sgb_profile);
        io.div = div_from_system_counter(system_counter);
        self.apply_cgb_handoff_raster_io(cartridge, &mut io);
        let apu = build_skip_boot_apu_state(self.console_model, self.revision, system_counter, io);

        Some(self.build_skip_boot_state(cartridge, io, apu, system_counter))
    }

    /// Raster position at which the boot ROM hands off to the cartridge, for the `SkipBoot` profiles.
    ///
    /// DMG0 also uses it for `CustomBoot`. The other `CustomBoot` profiles keep their direct-start raster.
    pub(crate) fn skip_boot_raster_position(
        &self,
        cartridge: Option<&CartridgeSlot>,
    ) -> Option<PpuRasterPosition> {
        let dmg0 = self.revision == HardwareRevision::DmgCpu0 && self.sgb_profile.is_none();
        let models_handoff = self.startup_mode == StartupMode::SkipBoot
            || (dmg0 && self.startup_mode == StartupMode::CustomBoot);
        if !models_handoff {
            return None;
        }

        if self.console_model.is_cgb_family() {
            return Some(cgb_direct_start_raster_position(
                self.console_model,
                cartridge.and_then(CartridgeSlot::header),
            ));
        }

        if self.sgb_profile.is_some() {
            return Some(sgb_direct_start_raster_position(cartridge));
        }

        Some(if dmg0 {
            DMG0_BOOT_HANDOFF_RASTER_POSITION
        } else {
            DMG_BOOT_HANDOFF_RASTER_POSITION
        })
    }

    /// The CGB-family boot ROMs hand off inside VBlank on a header-dependent line, so `LY` and `STAT` follow the raster position.
    fn apply_cgb_handoff_raster_io(
        &self,
        cartridge: Option<&CartridgeSlot>,
        io: &mut BootIoSnapshot,
    ) {
        if self.console_model.is_cgb_family()
            && let Some(position) = self.skip_boot_raster_position(cartridge)
        {
            io.ly = position.ly;
            io.stat = CGB_BOOT_HANDOFF_STAT;
        }
    }

    pub fn snapshot(&self) -> BootSnapshot {
        BootSnapshot {
            console_model: self.console_model,
            revision: self.revision,
            sgb_profile: self.sgb_profile,
            boot_rom_asset: self.boot_rom_asset(),
            startup_mode: self.startup_mode,
            status: self.status,
            boot_rom_mapped: self.boot_rom_mapped,
            boot_rom_asset_configured: self.has_boot_rom_asset(),
            startup_memory_policy: self.startup_memory_policy(),
        }
    }

    pub fn scheduler_trace_message(&self, context: &CycleContext) -> String {
        format!(
            "t_cycle={} phase={} console_model={:?} revision={:?} startup_mode={:?} status={:?} boot_rom_mapped={}",
            context.t_cycle().get(),
            context.phase(),
            self.console_model,
            self.revision,
            self.startup_mode,
            self.status,
            self.boot_rom_mapped,
        )
    }

    fn build_skip_boot_state(
        &self,
        cartridge: Option<&CartridgeSlot>,
        io: BootIoSnapshot,
        apu: ApuStartupState,
        system_counter: u16,
    ) -> BootDirectBootState {
        BootDirectBootState {
            cpu: build_skip_boot_cpu_state(
                self.console_model,
                self.revision,
                self.sgb_profile,
                cartridge.and_then(CartridgeSlot::header),
            ),
            io,
            apu,
            ppu: build_skip_boot_ppu_state(io),
            serial: SerialStartupState::from_registers(io.sb, io.sc)
                .with_clock_counter(DMG_FAMILY_SKIP_BOOT_SERIAL_CLOCK_COUNTER),
            timer: TimerStartupState {
                system_counter,
                tima: io.tima,
                tma: io.tma,
                tac: io.tac & 0x07,
            },
            dma: DmaStartupState {
                source_page_latch: io.dma,
            },
            interrupts: InterruptStartupState {
                interrupt_flags: io.interrupt_flag & 0x1F,
                interrupt_enable: io.interrupt_enable,
            },
            joypad: JoypadStartupState {
                selection_bits: io.p1 & 0x30,
                pressed_mask: 0,
            },
            startup_memory_policy: self.startup_memory_policy(),
        }
    }
}

const fn build_skip_boot_ppu_state(io: BootIoSnapshot) -> PpuStartupState {
    PpuStartupState {
        lcdc: io.lcdc,
        stat: io.stat,
        scy: io.scy,
        scx: io.scx,
        ly: io.ly,
        lyc: io.lyc,
        bgp: io.bgp,
        wy: io.wy,
        wx: io.wx,
        obj_palette_read_policy: crate::ppu::DmgObjPaletteReadPolicy::ReadAsFfUntilWritten,
    }
}

fn build_skip_boot_cpu_state(
    console_model: ConsoleModel,
    revision: HardwareRevision,
    sgb_profile: Option<SgbHostProfile>,
    header: Option<&CartridgeHeader>,
) -> CpuStartupState {
    if let Some(sgb_profile) = sgb_profile {
        return match sgb_profile {
            SgbHostProfile::SgbNtsc | SgbHostProfile::SgbPal => CpuStartupState {
                a: 0x01,
                f: 0x00,
                b: 0x00,
                c: 0x14,
                d: 0x00,
                e: 0x00,
                h: 0xC0,
                l: 0x60,
                sp: 0xFFFE,
                pc: 0x0100,
            },
            SgbHostProfile::Sgb2Ntsc => CpuStartupState {
                a: 0xFF,
                f: 0x00,
                b: 0x00,
                c: 0x14,
                d: 0x00,
                e: 0x00,
                h: 0xC0,
                l: 0x60,
                sp: 0xFFFE,
                pc: 0x0100,
            },
        };
    }

    match console_model {
        ConsoleModel::GameBoy => match revision {
            HardwareRevision::DmgCpu0 => CpuStartupState {
                a: 0x01,
                f: 0x00,
                b: 0xFF,
                c: 0x13,
                d: 0x00,
                e: 0xC1,
                h: 0x84,
                l: 0x03,
                sp: 0xFFFE,
                pc: 0x0100,
            },
            HardwareRevision::DmgCpuA | HardwareRevision::DmgCpuB | HardwareRevision::DmgCpuC => {
                CpuStartupState {
                    a: 0x01,
                    f: dmg_family_skip_boot_flags(header.map(|header| header.header_checksum)),
                    b: 0x00,
                    c: 0x13,
                    d: 0x00,
                    e: 0xD8,
                    h: 0x01,
                    l: 0x4D,
                    sp: 0xFFFE,
                    pc: 0x0100,
                }
            }
            _ => CpuStartupState {
                a: 0x01,
                f: dmg_family_skip_boot_flags(header.map(|header| header.header_checksum)),
                b: 0x00,
                c: 0x13,
                d: 0x00,
                e: 0xD8,
                h: 0x01,
                l: 0x4D,
                sp: 0xFFFE,
                pc: 0x0100,
            },
        },
        ConsoleModel::GameBoyPocket | ConsoleModel::GameBoyLight => CpuStartupState {
            a: 0xFF,
            f: dmg_family_skip_boot_flags(header.map(|header| header.header_checksum)),
            b: 0x00,
            c: 0x13,
            d: 0x00,
            e: 0xD8,
            h: 0x01,
            l: 0x4D,
            sp: 0xFFFE,
            pc: 0x0100,
        },
        ConsoleModel::GameBoyColor | ConsoleModel::GameBoyAdvance => {
            let cgb_native = header
                .map(|header| header.cgb_flag.enables_cgb_native_mode())
                .unwrap_or(false);
            let agb = matches!(console_model, ConsoleModel::GameBoyAdvance);
            let cgb_dmg_mode_b = cgb_dmg_mode_boot_b(header);
            let b = cgb_family_boot_b(cgb_native, agb, cgb_dmg_mode_b);
            let f = cgb_family_boot_f(cgb_native, agb, cgb_dmg_mode_b);
            let (h, l) = cgb_family_boot_hl(cgb_native, agb, b);
            CpuStartupState {
                a: 0x11,
                f,
                b,
                c: 0x00,
                d: if cgb_native { 0xFF } else { 0x00 },
                e: if cgb_native { 0x56 } else { 0x08 },
                h,
                l,
                sp: 0xFFFE,
                pc: 0x0100,
            }
        }
    }
}

fn cgb_dmg_mode_boot_b(header: Option<&CartridgeHeader>) -> u8 {
    header
        .and_then(CartridgeHeader::cgb_compatibility_title_checksum)
        .unwrap_or(0)
}

const fn cgb_family_boot_b(cgb_native: bool, agb: bool, cgb_dmg_mode_b: u8) -> u8 {
    match (cgb_native, agb) {
        (true, true) => 0x01,
        (true, false) => 0x00,
        (false, true) => cgb_dmg_mode_b.wrapping_add(1),
        (false, false) => cgb_dmg_mode_b,
    }
}

const fn cgb_family_boot_f(cgb_native: bool, agb: bool, cgb_dmg_mode_b: u8) -> u8 {
    match (cgb_native, agb) {
        (true, true) => 0x00,
        (true, false) | (false, false) => 0x80,
        (false, true) => agb_dmg_mode_boot_f(cgb_dmg_mode_b),
    }
}

const fn agb_dmg_mode_boot_f(cgb_dmg_mode_b: u8) -> u8 {
    let result = cgb_dmg_mode_b.wrapping_add(1);
    let zero_flag = if result == 0 { 0x80 } else { 0x00 };
    let half_carry_flag = if cgb_dmg_mode_b & 0x0F == 0x0F {
        0x20
    } else {
        0x00
    };

    zero_flag | half_carry_flag
}

const fn cgb_family_boot_hl(cgb_native: bool, agb: bool, b: u8) -> (u8, u8) {
    if cgb_native {
        return (0x00, 0x0D);
    }

    if (!agb && (b == 0x43 || b == 0x58)) || (agb && (b == 0x44 || b == 0x59)) {
        (0x99, 0x1A)
    } else {
        (0x00, 0x7C)
    }
}

const fn dmg_family_skip_boot_flags(header_checksum: Option<u8>) -> u8 {
    if matches!(header_checksum, Some(0x00)) {
        0x80
    } else {
        0xB0
    }
}

const fn dmg_family_synthetic_skip_boot_io_snapshot() -> BootIoSnapshot {
    BootIoSnapshot {
        p1: 0xCF,
        sb: 0x00,
        sc: 0x7E,
        div: 0xAB,
        tima: 0x00,
        tma: 0x00,
        tac: 0xF8,
        interrupt_flag: 0xE1,
        lcdc: 0x91,
        stat: 0x85,
        scy: 0x00,
        scx: 0x00,
        ly: 0x00,
        lyc: 0x00,
        dma: 0xFF,
        bgp: 0xFC,
        wy: 0x00,
        wx: 0x00,
        interrupt_enable: 0x00,
        audio: dmg_family_skip_boot_audio_snapshot(),
    }
}

const fn dmg0_synthetic_skip_boot_io_snapshot() -> BootIoSnapshot {
    BootIoSnapshot {
        p1: 0xCF,
        sb: 0x00,
        sc: 0x7E,
        div: 0x18,
        tima: 0x00,
        tma: 0x00,
        tac: 0xF8,
        interrupt_flag: 0xE1,
        lcdc: 0x91,
        stat: 0x81,
        scy: 0x00,
        scx: 0x00,
        ly: 0x91,
        lyc: 0x00,
        dma: 0xFF,
        bgp: 0xFC,
        wy: 0x00,
        wx: 0x00,
        interrupt_enable: 0x00,
        audio: dmg_family_skip_boot_audio_snapshot(),
    }
}

const fn sgb_synthetic_skip_boot_io_snapshot() -> BootIoSnapshot {
    let mut io = dmg_family_synthetic_skip_boot_io_snapshot();
    io.p1 = 0xFF;
    io.audio.nr52 = 0xF0;
    io
}

const fn synthetic_skip_boot_io_snapshot(
    console_model: ConsoleModel,
    revision: HardwareRevision,
    sgb_profile: Option<SgbHostProfile>,
) -> BootIoSnapshot {
    if sgb_profile.is_some() {
        return sgb_synthetic_skip_boot_io_snapshot();
    }

    match console_model {
        ConsoleModel::GameBoy if matches!(revision, HardwareRevision::DmgCpu0) => {
            dmg0_synthetic_skip_boot_io_snapshot()
        }
        ConsoleModel::GameBoy | ConsoleModel::GameBoyPocket | ConsoleModel::GameBoyLight => {
            dmg_family_synthetic_skip_boot_io_snapshot()
        }
        ConsoleModel::GameBoyColor | ConsoleModel::GameBoyAdvance => {
            let mut io = dmg_family_synthetic_skip_boot_io_snapshot();
            io.p1 = 0xFF;
            io.div = CGB_SKIP_BOOT_DIV;
            io.dma = 0x00;
            io
        }
    }
}

const fn verified_boot_entry_io_snapshot(
    console_model: ConsoleModel,
    revision: HardwareRevision,
    sgb_profile: Option<SgbHostProfile>,
) -> BootIoSnapshot {
    if sgb_profile.is_some() {
        return sgb_synthetic_skip_boot_io_snapshot();
    }

    match console_model {
        ConsoleModel::GameBoy if matches!(revision, HardwareRevision::DmgCpu0) => {
            dmg0_synthetic_skip_boot_io_snapshot()
        }
        ConsoleModel::GameBoy | ConsoleModel::GameBoyPocket | ConsoleModel::GameBoyLight => {
            BootIoSnapshot {
                p1: 0xCF,
                sb: 0x00,
                sc: 0x7E,
                div: 0xAB,
                tima: 0x00,
                tma: 0x00,
                tac: 0xF8,
                interrupt_flag: 0xE1,
                lcdc: 0x91,
                stat: 0x81,
                scy: 0x00,
                scx: 0x00,
                ly: 153,
                lyc: 0x00,
                dma: 0xFF,
                bgp: 0xFC,
                wy: 0x00,
                wx: 0x00,
                interrupt_enable: 0x00,
                audio: dmg_family_skip_boot_audio_snapshot(),
            }
        }
        ConsoleModel::GameBoyColor | ConsoleModel::GameBoyAdvance => {
            synthetic_skip_boot_io_snapshot(console_model, revision, sgb_profile)
        }
    }
}

const fn dmg_family_skip_boot_audio_snapshot() -> BootAudioSnapshot {
    BootAudioSnapshot {
        nr10: 0x80,
        nr11: 0xBF,
        nr12: 0xF3,
        nr13: 0xFF,
        nr14: 0xBF,
        nr21: 0x3F,
        nr22: 0x00,
        nr23: 0xFF,
        nr24: 0xBF,
        nr30: 0x7F,
        nr31: 0xFF,
        nr32: 0x9F,
        nr33: 0xFF,
        nr34: 0xBF,
        nr41: 0xFF,
        nr42: 0x00,
        nr43: 0x00,
        nr44: 0xBF,
        nr50: 0x77,
        nr51: 0xF3,
        nr52: 0xF1,
    }
}

fn build_skip_boot_apu_state(
    console_model: ConsoleModel,
    revision: HardwareRevision,
    system_counter: u16,
    io: BootIoSnapshot,
) -> ApuStartupState {
    let audio = io.audio;

    ApuStartupState {
        powered: audio.nr52 & 0x80 != 0,
        nr10: audio.nr10 & 0x7F,
        nr11: audio.nr11 & 0xC0,
        nr12: audio.nr12,
        nr13: 0x00,
        nr14: audio.nr14 & 0x40,
        nr21: audio.nr21 & 0xC0,
        nr22: audio.nr22,
        nr23: 0x00,
        nr24: audio.nr24 & 0x40,
        nr30: audio.nr30 & 0x80,
        nr31: 0x00,
        nr32: audio.nr32 & 0x60,
        nr33: 0x00,
        nr34: audio.nr34 & 0x40,
        nr41: 0x00,
        nr42: audio.nr42,
        nr43: audio.nr43,
        nr44: audio.nr44 & 0x40,
        nr50: audio.nr50,
        nr51: audio.nr51,
        channel_active_mask: audio.nr52 & 0x0F,
        startup_silent_channel_mask: cgb_family_direct_start_silent_channel_mask(
            console_model,
            audio,
        ),
        div_apu: div_apu_phase_from_system_counter(system_counter),
        wave_ram_startup_policy: if matches!(
            (console_model, revision),
            (ConsoleModel::GameBoyColor, HardwareRevision::CpuCgb0)
        ) {
            WaveRamStartupPolicy::DeterministicZeroed
        } else if console_model.is_cgb_family() {
            WaveRamStartupPolicy::CgbRealBootAlternating
        } else {
            WaveRamStartupPolicy::DeterministicZeroed
        },
    }
}

const fn cgb_family_direct_start_silent_channel_mask(
    console_model: ConsoleModel,
    audio: BootAudioSnapshot,
) -> u8 {
    if console_model.is_cgb_family() {
        audio.nr52 & 0x0F
    } else {
        0
    }
}

fn build_verified_boot_entry_apu_state(
    console_model: ConsoleModel,
    revision: HardwareRevision,
    system_counter: u16,
    io: BootIoSnapshot,
) -> ApuStartupState {
    let mut startup_state = build_skip_boot_apu_state(console_model, revision, system_counter, io);
    startup_state.div_apu = verified_boot_entry_div_apu(console_model, revision, system_counter);
    startup_state
}

fn read_boot_rom_file(
    directory: &Path,
    asset: BootRomAssetKind,
) -> Result<Option<Vec<u8>>, BootRomAssetError> {
    let path = directory.join(asset.filename());
    match fs::read(&path) {
        Ok(bytes) => {
            validate_boot_rom_len(asset.minimum_len(), &bytes, &path)?;
            Ok(Some(bytes))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(BootRomAssetError::ReadFailed { path, source }),
    }
}

fn validate_boot_rom_len(
    minimum_len: usize,
    bytes: &[u8],
    path: &Path,
) -> Result<(), BootRomAssetError> {
    if bytes.len() < minimum_len {
        return Err(BootRomAssetError::ImageTooShort {
            path: path.to_path_buf(),
            expected_at_least: minimum_len,
            actual: bytes.len(),
        });
    }

    Ok(())
}

const DMG_FAMILY_SKIP_BOOT_SYSTEM_COUNTER_LOW: u8 = 0xC8;
const DMG0_SKIP_BOOT_SYSTEM_COUNTER_LOW: u8 = 0x2C;
const DMG_FAMILY_SKIP_BOOT_SERIAL_CLOCK_COUNTER: u16 = 0xABCC;
const CGB_SKIP_BOOT_DIV: u8 = 0x26;
// The SGB/SGB2 boot ROM copies cartridge bytes `$0104..$014F` into six 16-byte packets (`$F1 + 2n`, checksum, 14 payload bytes, zero-padded past the header) and sends them to the host BIOS over JOYP. After each packet it waits for four VBlanks by polling LY, so header-dependent send time is re-quantized by the poll loop instead of accumulating until handoff.
const SGB_BOOT_PACKET_COUNT: usize = 6;
const SGB_BOOT_PACKET_PAYLOAD_LEN: usize = 14;
const SGB_BOOT_FIRST_PACKET_COMMAND: u8 = 0xF1;
const SGB_BOOT_HEADER_START: u16 = 0x0104;
const SGB_BOOT_HEADER_END_INCLUSIVE: u16 = 0x014F;
const SGB_BOOT_VBLANK_WAITS_PER_PACKET: u32 = 4;
const SGB_BOOT_VBLANK_LY: u32 = 0x90;
const SGB_BOOT_T_CYCLES_PER_LINE: u32 = 456;
const SGB_BOOT_LINES_PER_FRAME: u32 = 154;
// Live `RealBoot` counter once the boot ROM's `LDH ($40),A` LCD enable completes: the low 16 bits of `270848` T-cycles from reset plus the `0x0004` power-on seed.
const SGB_BOOT_LCD_ENABLE_SYSTEM_COUNTER: u16 = 0x2204;
// The raster starts one M-cycle before the LCD enable completion above.
const SGB_BOOT_LCD_ENABLE_RASTER_LEAD_T_CYCLES: u32 = 4;
// Distance from the start of an `LDH A,($44)` to the LY phase it observes, relative to the LCD enable completion above.
const SGB_BOOT_LY_READ_PHASE_T_CYCLES: u32 = 18;
// The durations below are instruction sums from the canonical `sgb_boot.bin`; `sgb2_boot.bin` differs only in the final A value.
const SGB_BOOT_LCD_ENABLE_TO_FIRST_PACKET_T_CYCLES: u32 = 5 * 4;
// Start pulse, 128 set bits, stop bit, and entry into the VBlank wait routine.
const SGB_BOOT_ALL_ONES_PACKET_T_CYCLES: u32 = 2585 * 4;
// A reset bit executes one extra M-cycle: `JR NZ` falls through into `LD A,$20`.
const SGB_BOOT_RESET_BIT_T_CYCLES: u32 = 4;
// `LDH A,($44)`, `CP $90`, and a taken `JR NZ`.
const SGB_BOOT_LY_POLL_T_CYCLES: u32 = 8 * 4;
// The matching poll plus the fixed delay that leaves LY=$90, including a taken outer `JR NZ`.
const SGB_BOOT_VBLANK_MATCH_T_CYCLES: u32 = 1036 * 4;
// A not-taken `JR NZ` is one M-cycle shorter than a taken one.
const SGB_BOOT_JR_NOT_TAKEN_T_CYCLES: u32 = 4;
// `RET`, `LD A,L`, `CP $60`, and a taken `JR NZ` back to the next packet.
const SGB_BOOT_PACKET_EPILOGUE_T_CYCLES: u32 = 10 * 4;
// NR13/NR14 writes and the jump through the `FF50` unmap.
const SGB_BOOT_LAST_PACKET_TO_HANDOFF_T_CYCLES: u32 = 19 * 4;
// Mooneye's `boot_div-cgb0.gb` validates the early CGB0 boot ROM handoff phase exposed by `cgb0_boot.bin`.
const CGB0_DIRECT_BOOT_SYSTEM_COUNTER: u16 = 0x2880;
// Mooneye's `boot_div-cgbABCDE.gb` is a DMG-compatible CGB header and owns the fallback direct-start phase.
const CGB_DEFAULT_DIRECT_BOOT_SYSTEM_COUNTER: u16 = 0x2674;
// Mooneye's `boot_div-A.gb` validates the AGB CGB-compatible boot ROM handoff phase for DMG-compatible headers.
const AGB_DMG_COMPATIBLE_DIRECT_BOOT_SYSTEM_COUNTER: u16 = 0x2678;
// Ashiepaws `bully.gb` is a native-CGB, non-Nintendo old-licensee header. This value matches gb-cycle's observed standard `cgb_boot.bin` handoff phase for that bucket; the complete CGB header table is tracked as follow-up documentation debt.
const CGB_NATIVE_NON_NINTENDO_DIRECT_BOOT_SYSTEM_COUNTER: u16 = 0x1E84;
// Nitro2k01 `whichboot.gb` is a native-CGB old-licensee `$33` header with binary-zero new-licensee bytes. Its hardware-facing timing reference identifies a distinct CGB boot-entry bucket one final boot-ROM IF-poll period after gb-cycle's raw `cgb_boot.bin` handoff for that header.
const CGB_NATIVE_BINARY_ZERO_NEW_LICENSEE_DIRECT_BOOT_SYSTEM_COUNTER: u16 = 0x1E98;
const CGB_NATIVE_BINARY_ZERO_NEW_LICENSEE_HANDOFF_CORRECTION_T_CYCLES: u16 = 24;
const OLD_LICENSEE_NINTENDO: u8 = 0x01;
const OLD_LICENSEE_USE_NEW_LICENSEE_CODE: u8 = 0x33;
/// Internal raster position at the `FF50` unmap edge of `dmg_boot.bin` and `mgb_boot.bin`. Unlike the SGB transfer, their duration does not depend on the cartridge header.
const DMG_BOOT_HANDOFF_RASTER_POSITION: PpuRasterPosition = PpuRasterPosition {
    ly: 153,
    line_dot: 396,
};
/// Internal raster position at the `FF50` unmap edge of `dmg0_boot.bin`.
const DMG0_BOOT_HANDOFF_RASTER_POSITION: PpuRasterPosition = PpuRasterPosition {
    ly: 145,
    line_dot: 92,
};
/// Internal raster position at the `FF50` unmap edge of `cgb0_boot.bin`, `cgb_boot.bin`, and `cgbE_boot.bin` for native CGB headers. The boot ROM waits for VBlank after the header-dependent work, so every native header hands off at the same position.
const CGB_NATIVE_BOOT_HANDOFF_RASTER_POSITION: PpuRasterPosition = PpuRasterPosition {
    ly: 144,
    line_dot: 164,
};
/// Internal raster position at the `FF50` unmap edge of the same images for DMG-compatible headers whose title does not select a dedicated compatibility palette, the bucket that `CGB_DEFAULT_DIRECT_BOOT_SYSTEM_COUNTER` models.
const CGB_DMG_COMPATIBLE_BOOT_HANDOFF_RASTER_POSITION: PpuRasterPosition = PpuRasterPosition {
    ly: 148,
    line_dot: 352,
};
// `cgb_agb0_boot.bin` and `cgb_agb_boot.bin` execute one extra M-cycle (`INC B`) before the handoff.
const AGB_BOOT_HANDOFF_EXTRA_DOTS: u16 = 4;
// VBlank with `LYC=$00` not matching.
const CGB_BOOT_HANDOFF_STAT: u8 = 0x81;
const DMG_FAMILY_REAL_BOOT_POWER_ON_SYSTEM_COUNTER: u16 = 0x0004;
const DMG_FAMILY_REAL_BOOT_POWER_ON_SERIAL_CLOCK_COUNTER: u16 = 0x0008;
const CGB_REAL_BOOT_POWER_ON_SYSTEM_COUNTER: u16 = 0xFFFB;
const DMG_FAMILY_SYNTHETIC_SKIP_BOOT_SYSTEM_COUNTER: u16 =
    ((dmg_family_synthetic_skip_boot_io_snapshot().div as u16) << 8)
        | (DMG_FAMILY_SKIP_BOOT_SYSTEM_COUNTER_LOW as u16);
const DMG0_SYNTHETIC_SKIP_BOOT_SYSTEM_COUNTER: u16 =
    ((dmg0_synthetic_skip_boot_io_snapshot().div as u16) << 8)
        | (DMG0_SKIP_BOOT_SYSTEM_COUNTER_LOW as u16);

fn direct_start_system_counter_for_cartridge(
    console_model: ConsoleModel,
    revision: HardwareRevision,
    sgb_profile: Option<SgbHostProfile>,
    cartridge: Option<&CartridgeSlot>,
) -> u16 {
    if sgb_profile.is_some() {
        return sgb_direct_start_system_counter(cartridge);
    }

    let header = cartridge.and_then(CartridgeSlot::header);
    direct_start_system_counter(console_model, revision, header)
}

fn direct_start_system_counter(
    console_model: ConsoleModel,
    revision: HardwareRevision,
    header: Option<&CartridgeHeader>,
) -> u16 {
    match console_model {
        ConsoleModel::GameBoy if matches!(revision, HardwareRevision::DmgCpu0) => {
            DMG0_SYNTHETIC_SKIP_BOOT_SYSTEM_COUNTER
        }
        ConsoleModel::GameBoy | ConsoleModel::GameBoyPocket | ConsoleModel::GameBoyLight => {
            DMG_FAMILY_SYNTHETIC_SKIP_BOOT_SYSTEM_COUNTER
        }
        ConsoleModel::GameBoyColor if matches!(revision, HardwareRevision::CpuCgb0) => {
            CGB0_DIRECT_BOOT_SYSTEM_COUNTER
        }
        ConsoleModel::GameBoyColor => cgb_direct_start_system_counter(header),
        ConsoleModel::GameBoyAdvance => agb_direct_start_system_counter(header),
    }
}

fn sgb_direct_start_system_counter(cartridge: Option<&CartridgeSlot>) -> u16 {
    SGB_BOOT_LCD_ENABLE_SYSTEM_COUNTER
        .wrapping_add(sgb_boot_lcd_enable_to_handoff_t_cycles(cartridge) as u16)
}

fn sgb_direct_start_raster_position(cartridge: Option<&CartridgeSlot>) -> PpuRasterPosition {
    let t_cycles = sgb_boot_lcd_enable_to_handoff_t_cycles(cartridge)
        + SGB_BOOT_LCD_ENABLE_RASTER_LEAD_T_CYCLES;

    PpuRasterPosition {
        ly: (t_cycles / SGB_BOOT_T_CYCLES_PER_LINE % SGB_BOOT_LINES_PER_FRAME) as u8,
        line_dot: (t_cycles % SGB_BOOT_T_CYCLES_PER_LINE) as u16,
    }
}

fn sgb_boot_lcd_enable_to_handoff_t_cycles(cartridge: Option<&CartridgeSlot>) -> u32 {
    let mut t_cycles = SGB_BOOT_LCD_ENABLE_TO_FIRST_PACKET_T_CYCLES;

    for packet_index in 0..SGB_BOOT_PACKET_COUNT {
        let reset_bits = sgb_boot_packet_reset_bits(cartridge, packet_index);
        t_cycles += SGB_BOOT_ALL_ONES_PACKET_T_CYCLES + reset_bits * SGB_BOOT_RESET_BIT_T_CYCLES;

        for _ in 0..SGB_BOOT_VBLANK_WAITS_PER_PACKET {
            while sgb_boot_polled_ly(t_cycles) != SGB_BOOT_VBLANK_LY {
                t_cycles += SGB_BOOT_LY_POLL_T_CYCLES;
            }
            t_cycles += SGB_BOOT_VBLANK_MATCH_T_CYCLES;
        }

        t_cycles += SGB_BOOT_PACKET_EPILOGUE_T_CYCLES - SGB_BOOT_JR_NOT_TAKEN_T_CYCLES;
    }

    t_cycles + SGB_BOOT_LAST_PACKET_TO_HANDOFF_T_CYCLES - SGB_BOOT_JR_NOT_TAKEN_T_CYCLES
}

fn sgb_boot_packet_reset_bits(cartridge: Option<&CartridgeSlot>, packet_index: usize) -> u32 {
    let command = SGB_BOOT_FIRST_PACKET_COMMAND + 2 * packet_index as u8;
    let first_address = SGB_BOOT_HEADER_START + (packet_index * SGB_BOOT_PACKET_PAYLOAD_LEN) as u16;
    let mut checksum = 0_u8;
    let mut reset_bits = command.count_zeros();

    for address in first_address..first_address + SGB_BOOT_PACKET_PAYLOAD_LEN as u16 {
        let byte = if address <= SGB_BOOT_HEADER_END_INCLUSIVE {
            cartridge.map_or(0xFF, |cartridge| cartridge.read_rom(address))
        } else {
            0x00
        };
        checksum = checksum.wrapping_add(byte);
        reset_bits += byte.count_zeros();
    }

    reset_bits + checksum.count_zeros()
}

fn sgb_boot_polled_ly(t_cycles: u32) -> u32 {
    (t_cycles + SGB_BOOT_LY_READ_PHASE_T_CYCLES) / SGB_BOOT_T_CYCLES_PER_LINE
        % SGB_BOOT_LINES_PER_FRAME
}

fn cgb_direct_start_system_counter(header: Option<&CartridgeHeader>) -> u16 {
    let Some(header) = header else {
        return CGB_DEFAULT_DIRECT_BOOT_SYSTEM_COUNTER;
    };

    if !header.cgb_flag.enables_cgb_native_mode() {
        return CGB_DEFAULT_DIRECT_BOOT_SYSTEM_COUNTER;
    }

    if cgb_native_binary_zero_new_licensee_boot_bucket(Some(header)) {
        return CGB_NATIVE_BINARY_ZERO_NEW_LICENSEE_DIRECT_BOOT_SYSTEM_COUNTER;
    }

    if matches!(
        header.old_licensee_code,
        OLD_LICENSEE_NINTENDO | OLD_LICENSEE_USE_NEW_LICENSEE_CODE
    ) {
        return CGB_DEFAULT_DIRECT_BOOT_SYSTEM_COUNTER;
    }

    CGB_NATIVE_NON_NINTENDO_DIRECT_BOOT_SYSTEM_COUNTER
}

fn agb_direct_start_system_counter(header: Option<&CartridgeHeader>) -> u16 {
    let Some(header) = header else {
        return CGB_DEFAULT_DIRECT_BOOT_SYSTEM_COUNTER;
    };

    if !header.cgb_flag.enables_cgb_native_mode() {
        return AGB_DMG_COMPATIBLE_DIRECT_BOOT_SYSTEM_COUNTER;
    }

    cgb_direct_start_system_counter(Some(header))
}

fn cgb_direct_start_raster_position(
    console_model: ConsoleModel,
    header: Option<&CartridgeHeader>,
) -> PpuRasterPosition {
    let mut position = if header.is_some_and(|header| header.cgb_flag.enables_cgb_native_mode()) {
        CGB_NATIVE_BOOT_HANDOFF_RASTER_POSITION
    } else {
        CGB_DMG_COMPATIBLE_BOOT_HANDOFF_RASTER_POSITION
    };
    if console_model == ConsoleModel::GameBoyAdvance {
        position.line_dot += AGB_BOOT_HANDOFF_EXTRA_DOTS;
    }

    position
}

pub(crate) fn cgb_real_boot_handoff_correction_t_cycles(header: Option<&CartridgeHeader>) -> u16 {
    if cgb_native_binary_zero_new_licensee_boot_bucket(header) {
        CGB_NATIVE_BINARY_ZERO_NEW_LICENSEE_HANDOFF_CORRECTION_T_CYCLES
    } else {
        0
    }
}

fn cgb_native_binary_zero_new_licensee_boot_bucket(header: Option<&CartridgeHeader>) -> bool {
    let Some(header) = header else {
        return false;
    };

    header.cgb_flag.enables_cgb_native_mode()
        && header.old_licensee_code == OLD_LICENSEE_USE_NEW_LICENSEE_CODE
        && header.new_licensee_code == [0x00, 0x00]
}

const fn div_from_system_counter(system_counter: u16) -> u8 {
    (system_counter >> 8) as u8
}

const fn verified_boot_entry_div_apu(
    console_model: ConsoleModel,
    revision: HardwareRevision,
    system_counter: u16,
) -> u8 {
    match console_model {
        ConsoleModel::GameBoy if matches!(revision, HardwareRevision::DmgCpu0) => {
            div_apu_phase_from_system_counter(system_counter)
        }
        ConsoleModel::GameBoy | ConsoleModel::GameBoyPocket | ConsoleModel::GameBoyLight => 0x01,
        ConsoleModel::GameBoyColor | ConsoleModel::GameBoyAdvance => {
            div_apu_phase_from_system_counter(system_counter)
        }
    }
}

const fn real_boot_power_on_system_counter(
    console_model: ConsoleModel,
    _revision: HardwareRevision,
) -> u16 {
    match console_model {
        ConsoleModel::GameBoy | ConsoleModel::GameBoyPocket | ConsoleModel::GameBoyLight => {
            DMG_FAMILY_REAL_BOOT_POWER_ON_SYSTEM_COUNTER
        }
        ConsoleModel::GameBoyColor | ConsoleModel::GameBoyAdvance => {
            CGB_REAL_BOOT_POWER_ON_SYSTEM_COUNTER
        }
    }
}

const fn real_boot_power_on_serial_clock_counter(
    console_model: ConsoleModel,
    _revision: HardwareRevision,
) -> u16 {
    match console_model {
        ConsoleModel::GameBoy | ConsoleModel::GameBoyPocket | ConsoleModel::GameBoyLight => {
            DMG_FAMILY_REAL_BOOT_POWER_ON_SERIAL_CLOCK_COUNTER
        }
        ConsoleModel::GameBoyColor | ConsoleModel::GameBoyAdvance => 0,
    }
}

const fn real_boot_power_on_joypad_state(console_model: ConsoleModel) -> JoypadStartupState {
    match console_model {
        ConsoleModel::GameBoy | ConsoleModel::GameBoyPocket | ConsoleModel::GameBoyLight => {
            JoypadStartupState {
                selection_bits: 0x00,
                pressed_mask: 0x00,
            }
        }
        ConsoleModel::GameBoyColor | ConsoleModel::GameBoyAdvance => JoypadStartupState {
            selection_bits: 0x30,
            pressed_mask: 0x00,
        },
    }
}

#[cfg(test)]
mod tests;
