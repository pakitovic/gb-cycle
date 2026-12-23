use super::catalog::{
    FramebufferObservation, OracleConfig, OracleObservations, OracleOutcome, OracleStep,
};
use super::framebuffer::{FRAMEBUFFER_WIDTH, FramebufferArtifactDescriptor, FramebufferSource};

const TILE_SIZE: usize = 8;
const MAX_DIGITS: usize = FRAMEBUFFER_WIDTH / TILE_SIZE;
/// Gambatte masks both sides of its pixel comparison with `0xF8F8F8`.
const CHANNEL_COMPARE_MASK: u16 = 0xF8;

/// Digit shapes from Gambatte `test/testrunner.cpp` `tileFromChar()`, one byte per row with the leftmost pixel in bit 7. Set bits are black and clear bits are white.
#[rustfmt::skip]
const DIGIT_TILES: [[u8; TILE_SIZE]; 16] = [
    [ // 0
        0b00000000,
        0b01111111,
        0b01000001,
        0b01000001,
        0b01000001,
        0b01000001,
        0b01000001,
        0b01111111,
    ],
    [ // 1
        0b00000000,
        0b00001000,
        0b00001000,
        0b00001000,
        0b00001000,
        0b00001000,
        0b00001000,
        0b00001000,
    ],
    [ // 2
        0b00000000,
        0b01111111,
        0b00000001,
        0b00000001,
        0b01111111,
        0b01000000,
        0b01000000,
        0b01111111,
    ],
    [ // 3
        0b00000000,
        0b01111111,
        0b00000001,
        0b00000001,
        0b00111111,
        0b00000001,
        0b00000001,
        0b01111111,
    ],
    [ // 4
        0b00000000,
        0b01000001,
        0b01000001,
        0b01000001,
        0b01111111,
        0b00000001,
        0b00000001,
        0b00000001,
    ],
    [ // 5
        0b00000000,
        0b01111111,
        0b01000000,
        0b01000000,
        0b01111110,
        0b00000001,
        0b00000001,
        0b01111110,
    ],
    [ // 6
        0b00000000,
        0b01111111,
        0b01000000,
        0b01000000,
        0b01111111,
        0b01000001,
        0b01000001,
        0b01111111,
    ],
    [ // 7
        0b00000000,
        0b01111111,
        0b00000001,
        0b00000010,
        0b00000100,
        0b00001000,
        0b00010000,
        0b00010000,
    ],
    [ // 8
        0b00000000,
        0b00111110,
        0b01000001,
        0b01000001,
        0b00111110,
        0b01000001,
        0b01000001,
        0b00111110,
    ],
    [ // 9
        0b00000000,
        0b01111111,
        0b01000001,
        0b01000001,
        0b01111111,
        0b00000001,
        0b00000001,
        0b01111111,
    ],
    [ // A
        0b00000000,
        0b00001000,
        0b00100010,
        0b01000001,
        0b01111111,
        0b01000001,
        0b01000001,
        0b01000001,
    ],
    [ // B
        0b00000000,
        0b01111110,
        0b01000001,
        0b01000001,
        0b01111110,
        0b01000001,
        0b01000001,
        0b01111110,
    ],
    [ // C
        0b00000000,
        0b00111110,
        0b01000001,
        0b01000000,
        0b01000000,
        0b01000000,
        0b01000001,
        0b00111110,
    ],
    [ // D
        0b00000000,
        0b01111110,
        0b01000001,
        0b01000001,
        0b01000001,
        0b01000001,
        0b01000001,
        0b01111110,
    ],
    [ // E
        0b00000000,
        0b01111111,
        0b01000000,
        0b01000000,
        0b01111111,
        0b01000000,
        0b01000000,
        0b01111111,
    ],
    [ // F
        0b00000000,
        0b01111111,
        0b01000000,
        0b01000000,
        0b01111111,
        0b01000000,
        0b01000000,
        0b01000000,
    ],
];

/// Compares the digits that a Gambatte `_out<hex>` ROM draws in the top-left tile row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GambatteHexOracle {
    source: FramebufferSource,
    expected: String,
}

impl GambatteHexOracle {
    pub(super) fn from_manifest(config: &OracleConfig) -> Result<Self, String> {
        config.reject_unknown_parameters(&["source", "expected"])?;
        let source = FramebufferSource::parse(config.optional_string("source")?.as_deref())?;
        let expected = config.required_string("expected")?;
        if expected.is_empty()
            || expected.len() > MAX_DIGITS
            || !expected
                .bytes()
                .all(|digit| matches!(digit, b'0'..=b'9' | b'A'..=b'F'))
        {
            return Err(format!(
                "oracle \"gambatte-hex\" expected must be 1 to {MAX_DIGITS} uppercase hexadecimal digits, got {expected:?}"
            ));
        }
        Ok(Self { source, expected })
    }

    #[cfg(test)]
    pub(crate) fn expected(&self) -> &str {
        &self.expected
    }

    pub(crate) const fn observe(&self, _observations: OracleObservations<'_>) -> OracleStep {
        OracleStep::Continue
    }

    pub(crate) fn finish(
        &self,
        observations: OracleObservations<'_>,
    ) -> Result<OracleOutcome, String> {
        let actual = self.displayed_digits(observations.framebuffer)?;
        if actual == self.expected {
            Ok(OracleOutcome::Passed)
        } else {
            Ok(OracleOutcome::Failed(format!(
                "expected hex output {}, screen shows {actual} (? marks a tile that is not a digit)",
                self.expected
            )))
        }
    }

    pub(crate) fn artifact_descriptor(&self) -> FramebufferArtifactDescriptor {
        FramebufferArtifactDescriptor {
            source: self.source.artifact_source(),
            mode: "final",
            projection: "gambatte-hex",
            compare: "exact",
            target_participant: None,
            tolerance: None,
            fixtures: Vec::new(),
        }
    }

    fn displayed_digits(&self, framebuffer: FramebufferObservation<'_>) -> Result<String, String> {
        let ink: Vec<Option<bool>> = match self.source {
            FramebufferSource::Dmg => framebuffer
                .dmg
                .ok_or_else(|| "DMG framebuffer is not available".to_string())?
                .iter()
                .map(|&shade| dmg_ink(shade))
                .collect(),
            FramebufferSource::Cgb => framebuffer
                .cgb_rgb555
                .ok_or_else(|| "CGB RGB555 framebuffer is not available".to_string())?
                .iter()
                .map(|&color| cgb_ink(color))
                .collect(),
        };
        if ink.len() < FRAMEBUFFER_WIDTH * TILE_SIZE {
            return Err(format!(
                "framebuffer has {} pixels, fewer than one tile row",
                ink.len()
            ));
        }
        Ok((0..self.expected.len())
            .map(|column| read_digit(&ink, column))
            .collect())
    }
}

fn read_digit(ink: &[Option<bool>], column: usize) -> char {
    let mut tile = [0; TILE_SIZE];
    for (y, row) in tile.iter_mut().enumerate() {
        let start = y * FRAMEBUFFER_WIDTH + column * TILE_SIZE;
        for pixel in &ink[start..start + TILE_SIZE] {
            let Some(black) = pixel else {
                return '?';
            };
            *row = (*row << 1) | u8::from(*black);
        }
    }
    DIGIT_TILES
        .iter()
        .zip("0123456789ABCDEF".chars())
        .find_map(|(shape, digit)| (*shape == tile).then_some(digit))
        .unwrap_or('?')
}

/// Returns whether a pixel is black, or `None` when it is neither black nor white.
const fn dmg_ink(shade: u8) -> Option<bool> {
    match shade {
        0 => Some(false),
        3 => Some(true),
        _ => None,
    }
}

/// Applies the CGB color conversion that Gambatte's test runner installs before its masked comparison.
fn cgb_ink(color: u16) -> Option<bool> {
    let red = color & 0x1F;
    let green = (color >> 5) & 0x1F;
    let blue = (color >> 10) & 0x1F;
    let channels = [
        (red * 13 + green * 2 + blue) / 2,
        (green * 3 + blue) * 2,
        (red * 3 + green * 2 + blue * 11) / 2,
    ]
    .map(|channel| channel & CHANNEL_COMPARE_MASK);
    match channels {
        [0, 0, 0] => Some(true),
        [0xF8, 0xF8, 0xF8] => Some(false),
        _ => None,
    }
}
