//! Host-side approximation of the Game Boy Color LCD.
//!
//! The PPU outputs raw RGB555 and the panel decides how it looks: its color filters overlap, so a
//! pure red, green or blue lights part of the other two channels and appears duller than the same
//! value on an sRGB monitor. This is presentation only; `gb-core`, the CLI and the ROM-test oracles
//! keep the raw expansion from `rgb555_to_rgb888`.
//!
//! The matrix and luminance factor are the sRGB profile of the public-domain `gbc-color` shader by
//! Pokefan531 and hunterk (libretro/slang-shaders, handheld/shaders/color).

use gb_core::rgb555_to_rgb888;
use std::sync::OnceLock;

const GAMMA: f32 = 2.2;
const LUMINANCE: f32 = 0.91;
/// Output rows (R, G, B) over linear input columns (R, G, B). Every row adds up to one, so greys
/// stay neutral.
const PANEL_TO_SRGB: [[f32; 3]; 3] = [
    [0.905, 0.195, -0.10],
    [0.10, 0.65, 0.25],
    [0.1575, 0.1425, 0.70],
];
const RGB555_COLOR_COUNT: usize = 1 << 15;

/// Converts one RGB555 color to the sRGB color that reproduces it as seen on a Game Boy Color LCD.
pub(crate) fn cgb_lcd_rgb888(color: u16) -> [u8; 3] {
    static TABLE: OnceLock<Vec<[u8; 3]>> = OnceLock::new();
    let table = TABLE.get_or_init(|| {
        (0..RGB555_COLOR_COUNT as u16)
            .map(compute_cgb_lcd_rgb888)
            .collect()
    });
    table[usize::from(color) & (RGB555_COLOR_COUNT - 1)]
}

fn compute_cgb_lcd_rgb888(color: u16) -> [u8; 3] {
    let linear =
        rgb555_to_rgb888(color).map(|channel| (f32::from(channel) / 255.0).powf(GAMMA) * LUMINANCE);
    PANEL_TO_SRGB.map(|row| {
        let mixed: f32 = row
            .iter()
            .zip(linear)
            .map(|(weight, value)| weight * value)
            .sum();
        (mixed.clamp(0.0, 1.0).powf(1.0 / GAMMA) * 255.0).round() as u8
    })
}

#[cfg(test)]
mod test;
