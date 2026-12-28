use gb_core::{ConsoleModel, Machine, MachineConfig, PersistentCartState, TraceSummaryBuffer};
use gb_persistence::{
    CartridgeSaveKey, CartridgeSaveTimeSource, FilesystemCartridgeSaveStore,
    FixedCartridgeSaveTimeSource, SystemCartridgeSaveTimeSource,
};
use gb_session::{CartridgeSaveSession, CartridgeSaveSessionError, ExistingSave};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

const RAM_LEN: usize = 8 * 1024;

fn temp_save_root() -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);

    let root = std::env::temp_dir().join(format!(
        "gb-cycle-cartridge-save-session-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("save root should be creatable");
    root
}

fn key() -> CartridgeSaveKey {
    CartridgeSaveKey::new("game").expect("key should be valid")
}

/// A NoMBC cartridge with battery-backed RAM.
fn battery_machine() -> Machine<TraceSummaryBuffer> {
    let mut rom = vec![0x00; 32 * 1024];
    rom[0x0147] = 0x09;
    rom[0x0149] = 0x02;
    rom[0x014D] = rom[0x0134..0x014D]
        .iter()
        .fold(0u8, |sum, byte| sum.wrapping_sub(*byte).wrapping_sub(1));
    let mut machine = Machine::new_summary(MachineConfig::new(ConsoleModel::GameBoy));
    machine
        .load_cartridge(rom)
        .expect("test cartridge should load");
    machine
}

fn fill_ram(machine: &mut Machine<TraceSummaryBuffer>, value: u8) {
    machine
        .restore_cartridge_persistent_state(&ram(value))
        .expect("test RAM should restore");
}

fn ram(value: u8) -> PersistentCartState {
    PersistentCartState::NoMbcRam {
        ram: vec![value; RAM_LEN],
    }
}

#[test]
fn a_session_writes_only_changes_and_the_next_one_restores_them() {
    let root = temp_save_root();
    let mut machine = battery_machine();
    let mut session = CartridgeSaveSession::open(
        FilesystemCartridgeSaveStore::new(&root),
        key(),
        ExistingSave::Restore,
        &mut machine,
    )
    .expect("a session should open without an existing save");
    assert_eq!(session.restored_elapsed_seconds(), None);
    assert!(!session.has_unsaved_changes(machine.cartridge()));
    assert!(
        !session
            .flush_if_changed(machine.cartridge(), "test")
            .expect("nothing to write")
    );
    assert!(!session.path().exists());

    fill_ram(&mut machine, 0x5A);
    assert!(session.has_unsaved_changes(machine.cartridge()));
    assert!(
        session
            .flush_if_changed(machine.cartridge(), "test")
            .expect("the change should be written")
    );
    assert!(
        !session
            .flush_if_changed(machine.cartridge(), "test")
            .expect("the change is already written")
    );
    assert_eq!(session.writes(), 1);
    assert_eq!(session.path(), root.join("game.sav"));
    assert!(session.path().is_file());

    let mut reloaded = battery_machine();
    let session = CartridgeSaveSession::open(
        FilesystemCartridgeSaveStore::new(&root),
        key(),
        ExistingSave::Restore,
        &mut reloaded,
    )
    .expect("the existing save should load");
    assert_eq!(session.key(), &key());
    assert!(session.restored_elapsed_seconds().is_some());
    assert_eq!(reloaded.cartridge().persistent_state(), ram(0x5A));
    assert!(!session.has_unsaved_changes(reloaded.cartridge()));

    fs::remove_dir_all(root).expect("save root should be removable");
}

#[test]
fn an_ignored_save_leaves_the_machine_as_it_was() {
    let root = temp_save_root();
    FilesystemCartridgeSaveStore::new(&root)
        .save(
            &key(),
            battery_machine().cartridge().persistence_metadata(),
            &ram(0x11),
        )
        .expect("seed save should be written");
    let mut machine = battery_machine();
    fill_ram(&mut machine, 0x22);

    let session = CartridgeSaveSession::open(
        FilesystemCartridgeSaveStore::new(&root),
        key(),
        ExistingSave::Ignore,
        &mut machine,
    )
    .expect("the session should open");

    assert_eq!(session.restored_elapsed_seconds(), None);
    assert_eq!(machine.cartridge().persistent_state(), ram(0x22));

    fs::remove_dir_all(root).expect("save root should be removable");
}

#[test]
fn a_state_marked_as_saved_is_not_written() {
    let root = temp_save_root();
    let mut machine = battery_machine();
    let mut session = CartridgeSaveSession::open(
        FilesystemCartridgeSaveStore::new(&root),
        key(),
        ExistingSave::Restore,
        &mut machine,
    )
    .expect("the session should open");
    fill_ram(&mut machine, 0x33);

    session.mark_saved(machine.cartridge());

    assert!(
        !session
            .flush_if_changed(machine.cartridge(), "test")
            .expect("nothing to write")
    );
    assert!(!session.path().exists());

    fs::remove_dir_all(root).expect("save root should be removable");
}

#[test]
fn restoring_a_save_reports_how_long_the_emulator_was_closed() {
    const CLOSED_SECONDS: u64 = 3_600;

    let root = temp_save_root();
    let mut machine = tpp1_machine();
    let saved_at = SystemCartridgeSaveTimeSource.now_unix_seconds() - CLOSED_SECONDS;
    FilesystemCartridgeSaveStore::with_time_source(
        &root,
        FixedCartridgeSaveTimeSource::new(saved_at),
    )
    .save(
        &key(),
        machine.cartridge().persistence_metadata(),
        &machine.cartridge().persistent_state(),
    )
    .expect("seed save should be written");

    let session = CartridgeSaveSession::open(
        FilesystemCartridgeSaveStore::new(&root),
        key(),
        ExistingSave::Restore,
        &mut machine,
    )
    .expect("the existing save should load");

    let elapsed = session
        .restored_elapsed_seconds()
        .expect("a save was restored");
    assert!((CLOSED_SECONDS..CLOSED_SECONDS + 60).contains(&elapsed));

    fs::remove_dir_all(root).expect("save root should be removable");
}

/// TPP1 saves carry a timestamp because the cartridge has a clock.
fn tpp1_machine() -> Machine<TraceSummaryBuffer> {
    let mut rom = vec![0x00; 32 * 1024];
    rom[0x0147] = 0xBC;
    rom[0x0149] = 0xC1;
    rom[0x014A] = 0x65;
    rom[0x0150..0x0154].copy_from_slice(&[0x01, 0x00, 0x00, 0x0C]);
    rom[0x014D] = rom[0x0134..0x014D]
        .iter()
        .fold(0u8, |sum, byte| sum.wrapping_sub(*byte).wrapping_sub(1));
    let mut machine = Machine::new_summary(MachineConfig::new(ConsoleModel::GameBoy));
    machine
        .load_cartridge(rom)
        .expect("test cartridge should load");
    machine
}

#[test]
fn load_and_save_failures_name_the_file() {
    let root = temp_save_root();
    let mut machine = battery_machine();
    fs::write(root.join("game.sav"), b"broken").expect("broken save should be writable");
    let load_error = CartridgeSaveSession::open(
        FilesystemCartridgeSaveStore::new(&root),
        key(),
        ExistingSave::Restore,
        &mut machine,
    )
    .expect_err("a broken save should be rejected");
    assert!(matches!(load_error, CartridgeSaveSessionError::Load { .. }));
    assert!(load_error.to_string().contains("failed to load save"));
    assert!(load_error.to_string().contains("game.sav"));

    let blocking_file = root.join("blocking-file");
    fs::write(&blocking_file, b"file").expect("blocking file should be writable");
    let mut session = CartridgeSaveSession::open(
        FilesystemCartridgeSaveStore::new(&blocking_file),
        key(),
        ExistingSave::Ignore,
        &mut machine,
    )
    .expect("an ignored save should not touch the disk");
    fill_ram(&mut machine, 0x44);
    let save_error = session
        .flush_if_changed(machine.cartridge(), "test")
        .expect_err("a file cannot be a save root");
    assert!(
        save_error
            .to_string()
            .contains("failed to save cartridge persistence (test) to")
    );
    assert!(session.has_unsaved_changes(machine.cartridge()));
    assert_eq!(session.writes(), 0);

    fs::remove_dir_all(root).expect("save root should be removable");
}
