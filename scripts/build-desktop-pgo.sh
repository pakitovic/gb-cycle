#!/usr/bin/env bash
# Builds `target/release-max/gb-desktop` with profile-guided optimization (PGO):
# build an instrumented binary, run the training cases, and build again with the recorded profile.
#
# Arguments go to both `cargo build` calls, for example `--features gb-desktop/sdl3-build-from-source`.
# Both builds must use the same profile, features, and flags, or the recorded profile stops matching the code.
#
# This has to stay compatible with the Bash 3.2 that macOS ships and with Git Bash on Windows.
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/.."

root="$PWD"
exe=""
if command -v cygpath >/dev/null 2>&1; then
    # rustc and LLVM need a Windows path here, not the `/c/...` form of Git Bash.
    root="$(cygpath -m "$root")"
    exe=".exe"
fi

host="$(rustc -vV | sed -n 's/^host: //p' | tr -d '\r')"
profdata_tool="$(rustc --print sysroot | tr -d '\r')/lib/rustlib/$host/bin/llvm-profdata$exe"
if [[ ! -f "$profdata_tool" ]]; then
    echo "llvm-profdata not found at $profdata_tool; install the llvm-tools rustup component" >&2
    exit 1
fi

pgo_dir="$root/target/pgo"
raw_dir="$pgo_dir/raw"
run_dir="$pgo_dir/run"
base_rustflags="${RUSTFLAGS:-}"

for report in blargg acid; do
    cargo rom-fetch "$report"
done

build_flags=(--profile release-max -p gb-desktop --target-dir "$pgo_dir/generate" "$@")
export RUSTFLAGS="$base_rustflags -Cprofile-generate=$raw_dir"
cargo build "${build_flags[@]}"

# Instrumented build scripts and proc macros also leave profiles here.
rm -rf "$raw_dir" "$run_dir"
mkdir -p "$raw_dir" "$run_dir"

# `cargo run` adds the SDL3 library directory to the search path. No case needs a window or an audio device.
train() {
    (
        cd "$run_dir"
        SDL_VIDEO_DRIVER=dummy SDL_AUDIO_DRIVER=dummy \
            GB_CYCLE_DESKTOP_SETTINGS_PATH="$run_dir/settings.toml" \
            cargo run --quiet --manifest-path "$root/Cargo.toml" "${build_flags[@]}" -- --test-runner "$@"
    )
}

for training_case in "$root"/crates/gb-desktop/pgo/*.toml; do
    train --benchmark "$training_case"
done

# Linked consoles run through their own loop, which stays cold in the profile without these.
# A benchmark case holds a single console, so they use the command line.
link_rom="$root/test/blargg/cpu_instrs/cpu_instrs.gb"
for model in DMG CGB; do
    train --model "$model" --no-saves --exit-after-frames 180 "$link_rom" --link-rom "$link_rom"
done
train --model DMG --no-saves --exit-after-frames 180 "$link_rom" --dmg07-players 4

"$profdata_tool" merge -o "$pgo_dir/merged.profdata" "$raw_dir"

# Cargo only sees the flag, so the file name has to change together with its content.
profile="$pgo_dir/gb-desktop-$(git hash-object "$pgo_dir/merged.profdata").profdata"
mv "$pgo_dir/merged.profdata" "$profile"

export RUSTFLAGS="$base_rustflags -Cprofile-use=$profile"
cargo build --profile release-max -p gb-desktop --target-dir "$root/target" "$@"
