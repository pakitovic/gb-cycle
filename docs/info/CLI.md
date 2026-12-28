# gb-cli

`gb-cli` is the headless frontend and tooling surface for running one ROM, inspecting cartridge metadata, converting cartridge saves, and producing benchmark artifacts without SDL. It must reuse `gb-core` hardware policy rather than redefining model, startup, timing, compatibility, or persistence behavior. For the model-axis contract see [`MODEL-AXES.md`](MODEL-AXES.md); for boot/startup semantics see [`../hardware/BOOT-ROM.md`](../hardware/BOOT-ROM.md); for ROM-suite automation see [`ROM-SUITES.md`](ROM-SUITES.md).

## Commands

| Command | Purpose |
| --- | --- |
| `gb-cli run <rom> [options]` | Execute one ROM headlessly and optionally write serial, framebuffer, trace, save-state, or cartridge-save artifacts. |
| `gb-cli run --benchmark <case.toml> [--test-runner]` | Execute one portable benchmark case TOML through the CLI frontend. |
| `gb-cli inspect-rom <rom> [--mode <strict|permissive|experimental>]` | Parse the cartridge header and report loader compatibility/classification details. |
| `gb-cli saves export <rom> <out.sav> --save-dir <dir> [--save-key <key>]` | Convert GB Cycle cartridge persistence to an external `.sav` file. |
| `gb-cli saves import <rom> <in.sav> --save-dir <dir> [--save-key <key>]` | Import an external `.sav` into the runtime persistence format used by `gb-cli run --save-dir`. |

Use `cargo run -p gb-cli -- <command> ...` during development, or `gb-cli <command> ...` when running an installed binary.

## Examples

```bash
# Inspect a ROM header
cargo run -p gb-cli -- inspect-rom path/to/rom.gb

# Run headless with serial capture
cargo run -p gb-cli -- run path/to/rom.gb --tcycles 5000 --serial-out .artifacts/serial.bin

# Force the Game Boy Color model and export the final RGB555 framebuffer as PNG
cargo run -p gb-cli -- run path/to/rom.gbc --model CGB --frames 120 --framebuffer-out .artifacts/frame.png

# Run a GBA Enhanced GB/C title on the AGB / GB ADVANCE compatibility profile
cargo run -p gb-cli -- run path/to/gba-enhanced.gbc --model AGB --startup skip-boot

# Execute the default AGB GB/C boot ROM path when private cgb_agb_boot.bin is available; native gba_bios.bin is not used
cargo run -p gb-cli -- run path/to/gba-enhanced.gbc --model AGB --startup real-boot --boot-rom-dir "$HOME/emu/roms/bootrom"

# Select the explicit AGB0 GB/C boot ROM path when private cgb_agb0_boot.bin is available
cargo run -p gb-cli -- run path/to/gba-enhanced.gbc --model AGB --revision cpu-agb-0 --startup real-boot --boot-rom-dir "$HOME/emu/roms/bootrom"

# Run an SGB-enhanced game and export the native 256x224 SGB host frame
cargo run -p gb-cli -- run path/to/rom.gb --model SGB --frames 120 --framebuffer-out .artifacts/sgb.png

# Select original SGB PAL, or force LCD-only PNG output without SGB/SGB2 or handheld borrowed borders
cargo run -p gb-cli -- run path/to/rom.gb --model SGB --sgb-standard pal --framebuffer-out .artifacts/sgb-pal.png
cargo run -p gb-cli -- run path/to/rom.gb --model SGB2 --border-off --framebuffer-out .artifacts/sgb2-lcd.png

# Save and restore a whole-machine .gbstate
cargo run -p gb-cli -- run path/to/rom.gb --tcycles 5000 --state-out .artifacts/run.gbstate
cargo run -p gb-cli -- run path/to/rom.gb --state-in .artifacts/run.gbstate --tcycles 5000
```

## `inspect-rom`

```bash
cargo run -p gb-cli -- inspect-rom path/to/rom.gb --mode strict
```

`inspect-rom` prints stable `key=value` lines for cartridge header and loader policy diagnostics. The report includes declared ROM-size fields from `0x0148` (`rom_size_bytes`, `rom_bank_count`) plus loader-resolved fields (`effective_rom_size_bytes`, `effective_rom_bank_count`, `rom_size_source`). Rejected ROMs report effective layout fields as `unknown` because no cartridge device was constructed.

Use `--mode permissive` only when intentionally inspecting tolerant loader policy, such as supported MBC5 ROMs with contradictory size metadata. Keep `strict` for oracle, CI, and accuracy-related inspection.

## `run` basics

```bash
cargo run -p gb-cli -- run path/to/rom.gb --tcycles 5000 --serial-out .artifacts/serial.bin
cargo run -p gb-cli -- run path/to/rom.gb --frames 120 --framebuffer-out .artifacts/final.png
```

`run` advances the same T-cycle core used by tests and desktop. If neither `--frames` nor `--tcycles` is provided, `skip-boot` stops after `120` completed frames, while `real-boot` stops after boot-ROM handoff plus `120` completed post-handoff frames with a `480`-frame safety cap if handoff never arrives. A run that starts inside VBlank, as `skip-boot` does on the DMG family, does not count that VBlank tail as a completed frame.

MBC3, TPP1, and HuC-3 cartridge clocks advance with emulated time during a run, not with the host clock, so the same run always gives the same result however fast the host is. The time between runs does come from the host: restoring a battery save adds the seconds since it was written. A `.gbstate` keeps the clock registers but not the fraction of a clock step already counted, which is under one 32,768 Hz crystal tick for MBC3 and TPP1 and under one second for HuC-3.

Completed serial bytes can stream to stdout with `--serial-stdout`, be captured at the end with `--serial-out <path>`, or both. Run summaries, diagnostics, save metadata, artifact paths, executed T-cycles, completed frames, and serial byte counts are written as stderr `key=value` lines so scripts can parse stdout independently.

## Models, revisions, startup, and mode

`--model` accepts only the public hardware-profile names `DMG`, `MGB`, `LGB`, `CGB`, `AGB`, `SGB`, and `SGB2`. Older aliases such as `game-boy`, `pocket`, `light`, `color`, `advance`, `gba`, `dmg`, `mgb`, `cgb`, or `agb` are not accepted.

`--revision <dmg-cpu-0|dmg-cpu-c|cpu-mgb|cpu-cgb-0|cpu-cgb-c|cpu-cgb-d|cpu-cgb-e|cpu-agb-0|cpu-agb-a>` selects an active hardware revision for the chosen model and invalid pairs are rejected. `DMG` accepts `dmg-cpu-0` and `dmg-cpu-c`; `CGB` defaults to `cpu-cgb-e` but accepts explicit `cpu-cgb-0` for CGB-CPU 0 boot validation; `SGB` and `SGB2` expose only the profile-backed `dmg-cpu-c` GB core so the SGB startup state cannot accidentally use DMG0 direct-boot handoff rules; and `AGB` is the active `GB ADVANCE` GB/C compatibility profile, defaults to `cpu-agb-a`, and accepts explicit `cpu-agb-0` for AGB0 boot validation. `SGB` and `SGB2` use the DMG-compatible GB core behind an SGB host shell; `--sgb-standard <ntsc|pal>` is valid only with `--model SGB`, defaults to `ntsc`, and is rejected for `SGB2` because SGB2 uses its fixed NTSC profile.

`--startup <skip-boot|real-boot>` selects the startup path. `skip-boot` is the fast direct-start tooling path; `real-boot` executes a private firmware image and requires `--boot-rom-dir <dir>` unless verification is explicitly relaxed.

`RealBoot` derives the firmware filename from the effective model/revision/profile. Examples include `dmg_boot.bin`, `mgb_boot.bin`, `cgb_boot.bin`, `cgbE_boot.bin`, `cgb_agb0_boot.bin`, `cgb_agb_boot.bin`, `sgb_boot.bin`, and `sgb2_boot.bin`. `AGB` GB/C real boot uses `cgb_agb0_boot.bin` for `cpu-agb-0` and `cgb_agb_boot.bin` for `cpu-agb-a`; `gba_bios.bin` is not used by this core path. `--boot-rom` no longer exists; use `--boot-rom-dir <private-dir>` plus `--boot-rom-verify <off|warn|strict>` when overriding firmware lookup or verification.

`--mode <strict|permissive|experimental>` selects cartridge loader and compatibility policy around the same hardware model. `strict` is the default and the only mode suitable for oracle and accuracy claims; `permissive` is for tolerant tooling; `experimental` is for explicitly partial/research paths.

## Automation and benchmarks

`--test-runner` applies host-light runner defaults after parsing: `--mode permissive`, DMG `--palette grey`, and `--border-off`. It does not change model, startup, T-cycle stepping, stop limits, RTC behavior, save persistence, or explicit artifact requests.

`--benchmark <case.toml>` loads one portable benchmark TOML through `gb-benchmark`; the TOML owns the ROM path, model, startup, mode, palette, screenshot/stat toggles, duration, and run inputs. It cannot be combined with a positional ROM path or normal run options; `--test-runner` is the supported CLI-side override.

Because `--benchmark` cannot be combined with normal run options and the benchmark TOML has no boot-ROM directory field, CLI benchmark cases should not use `startup = "real-boot"` until an explicit benchmark boot-ROM input is added.

Benchmark cases use `[[run]]` plus `[[run.input]]` entries. `button` or `buttons` choose inputs, exactly one of `frame`, `second`, or `tcycle` chooses timing, and `hold_frames` / `repeat_every_frames` expand deterministic pulses. Relative `rom` paths resolve against the TOML file directory, and `id` / `run.id` may contain only ASCII letters, digits, `-`, and `_` because they form artifact filenames.

`cargo rom-bench <case-dir> --gb-cli` compares CLI artifacts with desktop benchmark artifacts, writes outputs under `test/bench/`, and includes `gb-cli` columns in `test/bench/index.html` only when `--gb-cli` is present. Use `--test <case.toml>` for one case, `--normalize-case` to rename case files to ROM filename stems, and `--rom-dir <dir> --generate-cases [--template <case.toml>]` to generate normalized cases for `.gb` / `.gbc` ROMs.

## Output artifacts

- `--framebuffer-out <path>` writes the final GB LCD framebuffer as PGM, or PNG when the path ends in `.png`; PNG output can be `256x224` when `BORDER AUTO` has an SGB/SGB2 host frame or a handheld borrowed SGB border.
- `--model CGB` and `--model AGB` PNG output use the CGB-family RGB555 framebuffer directly.
- `--model SGB` and `--model SGB2` PNG output uses the `256x224` SGB host RGB555 frame by default; `--border-off` writes the SGB-colored `160x144` LCD RGB555 output instead.
- Handheld `--model DMG`, `MGB`, `LGB`, `CGB`, and `AGB` PNG output defaults to `BORDER AUTO`: it remains `160x144` unless the ROM header accepts SGB (`$0146 = $03`, `$014B = $33`) and the bounded SGB extraction path obtains an initial `PCT_TRN` border, in which case the border is composed at `256x224` while the LCD aperture still uses the real handheld framebuffer.
- `--border-off` is accepted for all models and forces `160x144` output by hiding both SGB/SGB2 host borders and handheld borrowed SGB borders.
- Non-PNG SGB/SGB2 framebuffer artifacts keep the legacy `160x144` shade-index PGM path for automation compatibility.
- `--palette grey` affects only final effective `--model DMG` output; for PGM it writes 8-bit grey values instead of raw shade indices, while CGB, AGB, and SGB-family PNG output continues to use RGB555.
- `--trace-out <path>` writes the in-memory scheduler trace text for the run.
- `--state-in <path>` restores a full-machine `.gbstate` after loading the ROM, and `--state-out <path>` writes a full-machine `.gbstate` at the end of the run.

## Battery saves and save states

`--save-dir <dir>` loads and stores battery-backed cartridge persistence. Default save keys use the exact ROM filename stem; use `--save-key <key>` only when the stem is unsuitable or when sharing one ROM path with a different logical save identity.

`--save-policy <manual|on-close|on-write>` requires `--save-dir` and defaults to `on-close`. `manual` loads an existing save without automatic writes, `on-close` flushes changed persistence at run completion, and `on-write` also flushes changed persistence at frame boundaries. A running cartridge clock counts as a change, so with `on-write` its save is rewritten once per emulated second.

Runtime persistence writes external `.sav` for mapper states that have a safe lossless external layout and reserves `.gbsav` for fallback-only internal state such as HuC-3, TPP1, non-representable MBC6 state, or future mapper state without a safe external contract. The `run` path does not auto-load older sanitized names or legacy `.gbsav` files for external-stable carts; use `gb-cli saves export` / `gb-cli saves import` for explicit migration.

Full-machine `.gbstate` files are separate from cartridge saves. Restore validates model, operating mode, host platform, SGB profile, startup mode, compatibility policy, loaded ROM fingerprint, and boot-ROM fingerprint before mutating core state.

## `saves` conversion

```bash
cargo run -p gb-cli -- saves export path/to/rom.gb path/to/out.sav --save-dir path/to/saves
cargo run -p gb-cli -- saves import path/to/rom.gb path/to/in.sav --save-dir path/to/saves
```

Both conversion commands load the ROM first, then validate the save payload against the mapper and persistence profile instead of inferring compatibility from the filename. `saves export` reads the authoritative runtime save first and may probe a legacy `.gbsav` fallback for explicit migration; `saves import` reads the external path exactly as provided and writes the same authoritative runtime format that `run --save-dir` would use.

Linear cartridge RAM exports as raw bytes. MBC3 RTC exports the shared `48`-byte little-endian RTC suffix used by common external save formats and imports both the older `44`-byte timestamp form and the `48`-byte form. MBC2 export defaults to mGBA's `256`-byte packed format and import accepts both that layout and the `512`-byte one-byte-per-nibble layout. Mapper/profile combinations without a safe external mapping fail explicitly instead of producing partial saves.
