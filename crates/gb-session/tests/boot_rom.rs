use gb_core::{BootRomAssetKind, BootRomAssets, HardwareRevision};
use gb_session::{
    BootRomFileError, load_boot_rom_directory, load_boot_rom_file, read_verified_boot_rom,
    sha256_hex,
};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const DMG_BOOT_ROM_LEN: usize = 0x0100;
const CGB_BOOT_ROM_LEN: usize = 0x0800;

fn unique_temp_dir() -> PathBuf {
    static UNIQUE_TEMP_DIR_COUNTER: AtomicU64 = AtomicU64::new(0);

    std::env::temp_dir().join(format!(
        "gb-cycle-boot-assets-{}-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock should be after unix epoch")
            .as_nanos(),
        UNIQUE_TEMP_DIR_COUNTER.fetch_add(1, Ordering::Relaxed)
    ))
}

#[test]
fn boot_rom_assets_can_load_a_configured_directory_source() {
    let directory = unique_temp_dir();
    fs::create_dir_all(&directory).expect("temporary asset directory should be creatable");
    fs::write(
        directory.join(BootRomAssets::filename(HardwareRevision::DmgCpuC)),
        vec![0x42; DMG_BOOT_ROM_LEN],
    )
    .expect("boot ROM file should be writable");

    let assets =
        load_boot_rom_directory(&directory).expect("directory-backed boot ROM assets should load");

    assert!(assets.has_image(HardwareRevision::DmgCpuC));
    assert!(!assets.has_image(HardwareRevision::CpuMgb));
    assert_eq!(
        assets.read_byte(HardwareRevision::DmgCpuC, 0x0000),
        Some(0x42)
    );

    fs::remove_dir_all(&directory).expect("temporary asset directory should be removable");
}

#[test]
fn boot_rom_assets_can_load_all_directory_images_independently() {
    let directory = unique_temp_dir();
    fs::create_dir_all(&directory).expect("temporary asset directory should be creatable");
    for (kind, marker, len) in [
        (HardwareRevision::DmgCpu0, 0xD0, DMG_BOOT_ROM_LEN),
        (HardwareRevision::DmgCpuC, 0xD1, DMG_BOOT_ROM_LEN),
        (HardwareRevision::CpuMgb, 0xD2, DMG_BOOT_ROM_LEN),
        (HardwareRevision::CpuCgb0, 0xC0, CGB_BOOT_ROM_LEN),
        (HardwareRevision::CpuCgbC, 0xC1, CGB_BOOT_ROM_LEN),
        (HardwareRevision::CpuCgbE, 0xCE, CGB_BOOT_ROM_LEN),
        (HardwareRevision::CpuAgb0, 0x90, CGB_BOOT_ROM_LEN),
        (HardwareRevision::CpuAgbA, 0xA0, CGB_BOOT_ROM_LEN),
    ] {
        fs::write(
            directory.join(BootRomAssets::filename(kind)),
            vec![marker; len],
        )
        .expect("boot ROM file should be writable");
    }

    let assets = load_boot_rom_directory(&directory)
        .expect("complete directory-backed boot ROM assets should load");

    assert_eq!(
        assets.read_byte(HardwareRevision::DmgCpu0, 0x0000),
        Some(0xD0)
    );
    assert_eq!(
        assets.read_byte(HardwareRevision::DmgCpuC, 0x0000),
        Some(0xD1)
    );
    assert_eq!(
        assets.read_byte(HardwareRevision::CpuMgb, 0x0000),
        Some(0xD2)
    );
    assert_eq!(
        assets.read_byte(HardwareRevision::CpuCgb0, 0x0000),
        Some(0xC0)
    );
    assert_eq!(
        assets.read_byte(HardwareRevision::CpuCgbC, 0x0000),
        Some(0xC1)
    );
    assert_eq!(
        assets.read_byte(HardwareRevision::CpuCgbE, 0x0000),
        Some(0xCE)
    );
    assert_eq!(
        assets.read_byte(HardwareRevision::CpuAgb0, 0x0000),
        Some(0x90)
    );
    assert_eq!(
        assets.read_byte(HardwareRevision::CpuAgbA, 0x0000),
        Some(0xA0)
    );
    assert!(!assets.has_asset(BootRomAssetKind::Sgb));
    assert!(!assets.has_asset(BootRomAssetKind::Sgb2));

    fs::remove_dir_all(&directory).expect("temporary asset directory should be removable");
}

#[test]
fn boot_rom_assets_can_load_sgb_directory_images_independently() {
    let directory = unique_temp_dir();
    fs::create_dir_all(&directory).expect("temporary asset directory should be creatable");
    fs::write(
        directory.join(BootRomAssets::filename(HardwareRevision::DmgCpuC)),
        vec![0xD1; DMG_BOOT_ROM_LEN],
    )
    .expect("dmg boot ROM file should be writable");
    fs::write(
        directory.join(BootRomAssets::filename_for_asset(BootRomAssetKind::Sgb)),
        vec![0x51; DMG_BOOT_ROM_LEN],
    )
    .expect("sgb boot ROM file should be writable");
    fs::write(
        directory.join(BootRomAssets::filename_for_asset(BootRomAssetKind::Sgb2)),
        vec![0x52; DMG_BOOT_ROM_LEN],
    )
    .expect("sgb2 boot ROM file should be writable");

    let assets = load_boot_rom_directory(&directory)
        .expect("directory-backed SGB boot ROM assets should load");

    assert!(assets.has_asset(BootRomAssetKind::Sgb));
    assert!(assets.has_asset(BootRomAssetKind::Sgb2));
    assert_eq!(
        assets.read_asset_byte(BootRomAssetKind::Sgb, 0x0000),
        Some(0x51)
    );
    assert_eq!(
        assets.read_asset_byte(BootRomAssetKind::Sgb2, 0x0000),
        Some(0x52)
    );
    assert_eq!(
        assets.read_byte(HardwareRevision::DmgCpuC, 0x0000),
        Some(0xD1)
    );

    fs::remove_dir_all(&directory).expect("temporary asset directory should be removable");
}

#[test]
fn boot_rom_asset_errors_cover_missing_non_directory_and_read_failure_paths() {
    let missing_directory = unique_temp_dir();
    let missing_error = load_boot_rom_directory(&missing_directory)
        .expect_err("missing directories should be rejected");
    assert!(matches!(
        missing_error,
        BootRomFileError::DirectoryNotFound { .. }
    ));
    assert!(missing_error.to_string().contains("does not exist"));
    assert!(std::error::Error::source(&missing_error).is_none());

    let file_path = unique_temp_dir();
    fs::write(&file_path, b"not a directory").expect("temporary file should be writable");
    let file_error = load_boot_rom_directory(&file_path)
        .expect_err("files should not be treated as directories");
    assert!(matches!(file_error, BootRomFileError::NotADirectory { .. }));
    assert!(file_error.to_string().contains("not a directory"));
    assert!(std::error::Error::source(&file_error).is_none());
    fs::remove_file(&file_path).expect("temporary file should be removable");

    let directory = unique_temp_dir();
    fs::create_dir_all(directory.join(BootRomAssets::filename(HardwareRevision::DmgCpuC)))
        .expect("boot ROM directory placeholder should be creatable");
    let read_error = load_boot_rom_directory(&directory)
        .expect_err("directory entries that are not files should surface read errors");
    assert!(matches!(read_error, BootRomFileError::ReadFailed { .. }));
    assert!(
        read_error
            .to_string()
            .contains("failed to read boot ROM asset")
    );
    assert!(std::error::Error::source(&read_error).is_some());
    fs::remove_dir_all(&directory).expect("temporary asset directory should be removable");
}

#[test]
fn boot_rom_asset_directory_length_errors_cover_each_model_slot() {
    for (kind, len) in [
        (HardwareRevision::DmgCpu0, DMG_BOOT_ROM_LEN - 1),
        (HardwareRevision::DmgCpuC, DMG_BOOT_ROM_LEN - 1),
        (HardwareRevision::CpuMgb, DMG_BOOT_ROM_LEN - 1),
        (HardwareRevision::CpuCgb0, CGB_BOOT_ROM_LEN - 1),
        (HardwareRevision::CpuCgbC, CGB_BOOT_ROM_LEN - 1),
        (HardwareRevision::CpuCgbE, CGB_BOOT_ROM_LEN - 1),
        (HardwareRevision::CpuAgb0, CGB_BOOT_ROM_LEN - 1),
        (HardwareRevision::CpuAgbA, CGB_BOOT_ROM_LEN - 1),
    ] {
        let directory = unique_temp_dir();
        fs::create_dir_all(&directory).expect("temporary asset directory should be creatable");
        fs::write(
            directory.join(BootRomAssets::filename(kind)),
            vec![0xFF; len],
        )
        .expect("short boot ROM file should be writable");

        let error = load_boot_rom_directory(&directory)
            .expect_err("too-short boot ROM files should be rejected");
        assert!(matches!(error, BootRomFileError::Rejected { .. }));
        assert!(error.to_string().contains("too short"));
        assert!(error.to_string().contains(&directory.display().to_string()));
        assert!(std::error::Error::source(&error).is_some());

        fs::remove_dir_all(&directory).expect("temporary asset directory should be removable");
    }

    for asset in [BootRomAssetKind::Sgb, BootRomAssetKind::Sgb2] {
        let directory = unique_temp_dir();
        fs::create_dir_all(&directory).expect("temporary asset directory should be creatable");
        fs::write(
            directory.join(BootRomAssets::filename_for_asset(asset)),
            vec![0xFF; DMG_BOOT_ROM_LEN - 1],
        )
        .expect("short SGB boot ROM file should be writable");

        let error = load_boot_rom_directory(&directory)
            .expect_err("too-short SGB boot ROM files should be rejected");
        assert!(matches!(error, BootRomFileError::Rejected { .. }));
        assert!(error.to_string().contains("too short"));
        assert!(error.to_string().contains(&directory.display().to_string()));
        assert!(std::error::Error::source(&error).is_some());

        fs::remove_dir_all(&directory).expect("temporary asset directory should be removable");
    }
}

#[test]
fn single_boot_rom_files_load_under_any_filename() {
    let directory = unique_temp_dir();
    fs::create_dir_all(&directory).expect("temporary asset directory should be creatable");
    let path = directory.join("custom-name.bin");
    fs::write(&path, vec![0x51; DMG_BOOT_ROM_LEN]).expect("boot ROM file should be writable");

    let assets = load_boot_rom_file(&path, BootRomAssetKind::Sgb).expect("the file should load");
    assert_eq!(assets.read_asset_byte(BootRomAssetKind::Sgb, 0), Some(0x51));
    assert!(!assets.has_asset(BootRomAssetKind::Dmg));

    let short = load_boot_rom_file(&path, BootRomAssetKind::Cgb)
        .expect_err("a DMG-sized image is too short for a CGB");
    assert!(matches!(short, BootRomFileError::Rejected { .. }));

    let missing = load_boot_rom_file(&directory.join("missing.bin"), BootRomAssetKind::Dmg)
        .expect_err("missing files should be rejected");
    assert!(matches!(
        missing,
        BootRomFileError::MissingFile {
            asset: BootRomAssetKind::Dmg,
            ..
        }
    ));
    assert!(missing.to_string().contains("missing.bin"));

    fs::remove_dir_all(&directory).expect("temporary asset directory should be removable");
}

#[test]
fn verification_checks_the_size_before_the_hash() {
    let directory = unique_temp_dir();
    fs::create_dir_all(&directory).expect("temporary asset directory should be creatable");

    let compact_cgb = directory.join("cgb_boot.bin");
    fs::write(&compact_cgb, vec![0xAA; CGB_BOOT_ROM_LEN])
        .expect("boot ROM file should be writable");
    let size = read_verified_boot_rom(&compact_cgb, BootRomAssetKind::Cgb)
        .expect_err("compact CGB images are not a known dump");
    assert!(matches!(
        size,
        BootRomFileError::SizeMismatch {
            expected: 0x0900,
            actual: CGB_BOOT_ROM_LEN,
            ..
        }
    ));
    assert!(size.to_string().contains("expected 2304 bytes"));

    let sgb = directory.join("sgb_boot.bin");
    fs::write(&sgb, vec![0x51; DMG_BOOT_ROM_LEN]).expect("boot ROM file should be writable");
    let hash = read_verified_boot_rom(&sgb, BootRomAssetKind::Sgb)
        .expect_err("a synthetic image should not match the known dump");
    assert!(matches!(hash, BootRomFileError::HashMismatch { .. }));
    assert!(hash.to_string().contains("unexpected sha256"));
    assert!(
        hash.to_string()
            .contains(BootRomAssetKind::Sgb.expected_sha256())
    );

    let missing = read_verified_boot_rom(&directory.join("missing.bin"), BootRomAssetKind::Dmg)
        .expect_err("missing files should be rejected");
    assert!(matches!(missing, BootRomFileError::MissingFile { .. }));

    fs::remove_dir_all(&directory).expect("temporary asset directory should be removable");
}

#[test]
fn sha256_hex_matches_the_standard_test_vector() {
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}
