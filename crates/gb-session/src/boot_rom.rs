use gb_core::{BootRomAssetError, BootRomAssetKind, BootRomAssets};
use sha2::{Digest, Sha256};
use std::fmt;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub enum BootRomFileError {
    DirectoryNotFound {
        path: PathBuf,
    },
    NotADirectory {
        path: PathBuf,
    },
    MissingFile {
        path: PathBuf,
        asset: BootRomAssetKind,
    },
    ReadFailed {
        path: PathBuf,
        asset: BootRomAssetKind,
        source: io::Error,
    },
    Rejected {
        path: PathBuf,
        source: BootRomAssetError,
    },
    SizeMismatch {
        path: PathBuf,
        asset: BootRomAssetKind,
        expected: usize,
        actual: usize,
    },
    HashMismatch {
        path: PathBuf,
        asset: BootRomAssetKind,
        expected: &'static str,
        actual: String,
    },
}

impl fmt::Display for BootRomFileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DirectoryNotFound { path } => write!(
                f,
                "boot ROM asset directory does not exist: {}",
                path.display()
            ),
            Self::NotADirectory { path } => write!(
                f,
                "boot ROM asset path is not a directory: {}",
                path.display()
            ),
            Self::MissingFile { path, asset } => {
                write!(f, "missing boot ROM asset {asset:?} at {}", path.display())
            }
            Self::ReadFailed {
                path,
                asset,
                source,
            } => write!(
                f,
                "failed to read boot ROM asset {asset:?} at {}: {source}",
                path.display()
            ),
            Self::Rejected { path, source } => write!(f, "{source} ({})", path.display()),
            Self::SizeMismatch {
                path,
                asset,
                expected,
                actual,
            } => write!(
                f,
                "boot ROM asset {asset:?} at {} has unexpected size: expected {expected} bytes, got {actual}",
                path.display()
            ),
            Self::HashMismatch {
                path,
                asset,
                expected,
                actual,
            } => write!(
                f,
                "boot ROM asset {asset:?} at {} has unexpected sha256: expected {expected}, got {actual}",
                path.display()
            ),
        }
    }
}

impl std::error::Error for BootRomFileError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::ReadFailed { source, .. } => Some(source),
            Self::Rejected { source, .. } => Some(source),
            Self::DirectoryNotFound { .. }
            | Self::NotADirectory { .. }
            | Self::MissingFile { .. }
            | Self::SizeMismatch { .. }
            | Self::HashMismatch { .. } => None,
        }
    }
}

/// Loads every boot ROM found in `directory` under its canonical filename. Absent files are skipped, and contents are not verified.
pub fn load_boot_rom_directory(
    directory: impl AsRef<Path>,
) -> Result<BootRomAssets, BootRomFileError> {
    let directory = directory.as_ref();
    if !directory.exists() {
        return Err(BootRomFileError::DirectoryNotFound {
            path: directory.to_path_buf(),
        });
    }
    if !directory.is_dir() {
        return Err(BootRomFileError::NotADirectory {
            path: directory.to_path_buf(),
        });
    }

    let mut assets = BootRomAssets::none();
    for asset in BootRomAssetKind::ALL {
        match insert_boot_rom_file(&mut assets, &directory.join(asset.filename()), asset) {
            Ok(()) | Err(BootRomFileError::MissingFile { .. }) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(assets)
}

/// Loads one boot ROM from `path`, whatever its filename. Contents are not verified.
pub fn load_boot_rom_file(
    path: &Path,
    asset: BootRomAssetKind,
) -> Result<BootRomAssets, BootRomFileError> {
    let mut assets = BootRomAssets::none();
    insert_boot_rom_file(&mut assets, path, asset)?;
    Ok(assets)
}

/// Reads the boot ROM at `path` and checks its size and SHA-256 against the known dump of `asset`.
pub fn read_verified_boot_rom(
    path: &Path,
    asset: BootRomAssetKind,
) -> Result<Vec<u8>, BootRomFileError> {
    let bytes = read_boot_rom(path, asset)?;
    let expected = asset.expected_size();
    if bytes.len() != expected {
        return Err(BootRomFileError::SizeMismatch {
            path: path.to_path_buf(),
            asset,
            expected,
            actual: bytes.len(),
        });
    }
    let expected = asset.expected_sha256();
    let actual = sha256_hex(&bytes);
    if actual != expected {
        return Err(BootRomFileError::HashMismatch {
            path: path.to_path_buf(),
            asset,
            expected,
            actual,
        });
    }
    Ok(bytes)
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        let _ = write!(&mut hex, "{byte:02x}");
    }
    hex
}

fn insert_boot_rom_file(
    assets: &mut BootRomAssets,
    path: &Path,
    asset: BootRomAssetKind,
) -> Result<(), BootRomFileError> {
    let bytes = read_boot_rom(path, asset)?;
    assets
        .insert_asset_bytes(asset, bytes)
        .map_err(|source| BootRomFileError::Rejected {
            path: path.to_path_buf(),
            source,
        })
}

fn read_boot_rom(path: &Path, asset: BootRomAssetKind) -> Result<Vec<u8>, BootRomFileError> {
    fs::read(path).map_err(|source| {
        let path = path.to_path_buf();
        if source.kind() == io::ErrorKind::NotFound {
            BootRomFileError::MissingFile { path, asset }
        } else {
            BootRomFileError::ReadFailed {
                path,
                asset,
                source,
            }
        }
    })
}
