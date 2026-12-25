use super::*;

#[test]
fn ppu_save_state_defaults_missing_cgb_palette_state() {
    let state = Ppu::new(ConsoleModel::GameBoyColor).capture_save_state();
    let mut serialized =
        serde_json::to_value(&state).expect("PPU save-state should serialize to JSON");

    let fields = serialized
        .as_object_mut()
        .expect("PPU save-state should serialize as a JSON object");
    assert!(
        fields.remove("cgb_palettes").is_some(),
        "fixture must model pre-CGB-palette save states"
    );

    let restored: PpuSaveState = serde_json::from_value(serialized)
        .expect("missing CGB palettes should deserialize through the default state");

    assert_eq!(restored.cgb_palettes, CgbPaletteState::default());
}

#[test]
fn ppu_save_state_defaults_missing_vram_bus_use() {
    let state = Ppu::new(ConsoleModel::GameBoyColor).capture_save_state();
    let mut serialized =
        serde_json::to_value(&state).expect("PPU save-state should serialize to JSON");
    assert!(
        serialized
            .as_object_mut()
            .expect("PPU save-state should serialize as a JSON object")
            .remove("vram_bus_use")
            .is_some()
    );

    let restored: PpuSaveState =
        serde_json::from_value(serialized).expect("older PPU save states should still load");

    assert_eq!(restored, state);
}

#[test]
fn ppu_save_state_ignores_the_removed_boot_phase_fields() {
    let state = Ppu::new(ConsoleModel::GameBoy).capture_save_state();
    let mut serialized =
        serde_json::to_value(&state).expect("PPU save-state should serialize to JSON");
    let runtime = &mut serialized["runtime"];
    runtime["startup_mode_latch"] = serde_json::json!("VBlank");
    for field in [
        "lcd_restart_raster_phase_active",
        "startup_mode0_irq_phase_active",
        "skip_boot_ly_read_lag_active",
        "boot_power_on_ppu_phase_active",
    ] {
        runtime["stat_state"][field] = serde_json::json!(true);
    }

    let restored: PpuSaveState =
        serde_json::from_value(serialized).expect("older PPU save states should still load");

    assert_eq!(restored, state);
}

#[test]
fn ppu_save_state_from_before_the_hardware_dot_fetcher_still_loads() {
    let state = Ppu::new(ConsoleModel::GameBoy).capture_save_state();
    let mut serialized =
        serde_json::to_value(&state).expect("PPU save-state should serialize to JSON");
    let runtime = &mut serialized["runtime"];
    for (parent, field) in [
        ("panel", "current_scanline_bg_sources"),
        ("bg_pipeline_state", "startup_delay_dots"),
        ("bg_pipeline_state", "tile_data_latches"),
    ] {
        let removed = runtime[parent]
            .as_object_mut()
            .and_then(|fields| fields.remove(field));
        assert!(removed.is_some(), "{parent}.{field} should be saved");
    }
    let fetcher = runtime["bg_pipeline_state"]["fetcher"]
        .as_object_mut()
        .expect("the BG fetcher should serialize as a JSON object");
    for field in ["background_column_offset", "row", "tile_high_read"] {
        assert!(fetcher.remove(field).is_some(), "{field} should be saved");
    }

    let restored: PpuSaveState =
        serde_json::from_value(serialized).expect("older PPU save states should still load");

    assert_eq!(restored, state);
}
