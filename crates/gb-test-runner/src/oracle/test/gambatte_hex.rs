use serde::Deserialize;

use super::super::{
    FramebufferArtifactSource, Oracle, OracleConfig, OracleObservations, OracleOutcome, OracleStep,
};

const WIDTH: usize = 160;
const PIXELS: usize = WIDTH * 144;
const WHITE: u16 = 0x7FFF;

#[derive(Debug, Deserialize)]
struct OracleWrapper {
    oracle: OracleConfig,
}

fn oracle(parameters: &str) -> Result<Oracle, String> {
    let text = format!("oracle = {{ type = \"gambatte-hex\"{parameters} }}");
    let wrapper: OracleWrapper = toml::from_str(&text).expect("oracle config should parse");
    Oracle::from_manifest(&wrapper.oracle)
}

/// Draws `4` and `7` in the first two tiles of an otherwise white screen.
fn screen_47<T: Copy>(white: T, black: T) -> Vec<T> {
    let art = [
        "................",
        ".#.....#.#######",
        ".#.....#.......#",
        ".#.....#......#.",
        ".#######.....#..",
        ".......#....#...",
        ".......#...#....",
        ".......#...#....",
    ];
    let mut pixels = vec![white; PIXELS];
    for (y, row) in art.iter().enumerate() {
        for (x, pixel) in row.bytes().enumerate() {
            if pixel == b'#' {
                pixels[y * WIDTH + x] = black;
            }
        }
    }
    pixels
}

fn finish_dmg(expected: &str, pixels: &[u8]) -> Result<OracleOutcome, String> {
    let mut oracle = oracle(&format!(", expected = \"{expected}\"")).expect("oracle should build");
    let mut observations = OracleObservations::serial(b"");
    observations.framebuffer.dmg = Some(pixels);
    assert_eq!(oracle.observe(observations), Ok(OracleStep::Continue));
    oracle.finish(observations)
}

fn finish_cgb(expected: &str, pixels: &[u16]) -> Result<OracleOutcome, String> {
    let mut oracle = oracle(&format!(", source = \"cgb\", expected = \"{expected}\""))
        .expect("oracle should build");
    let mut observations = OracleObservations::serial(b"");
    observations.framebuffer.cgb_rgb555 = Some(pixels);
    oracle.finish(observations)
}

fn failure(outcome: Result<OracleOutcome, String>) -> String {
    match outcome {
        Ok(OracleOutcome::Failed(message)) => message,
        other => panic!("expected a failed outcome, got {other:?}"),
    }
}

#[test]
fn reads_digits_from_dmg_and_cgb_framebuffers() {
    assert_eq!(
        finish_dmg("47", &screen_47(0, 3)),
        Ok(OracleOutcome::Passed)
    );
    assert_eq!(
        finish_cgb("47", &screen_47(WHITE, 0)),
        Ok(OracleOutcome::Passed)
    );
}

#[test]
fn compares_only_the_expected_number_of_digits() {
    assert_eq!(finish_dmg("4", &screen_47(0, 3)), Ok(OracleOutcome::Passed));
}

#[test]
fn failure_reports_the_digits_on_screen() {
    assert!(failure(finish_dmg("46", &screen_47(0, 3))).contains("screen shows 47"));
    assert!(failure(finish_dmg("470", &screen_47(0, 3))).contains("screen shows 47?"));
}

#[test]
fn intermediate_colors_are_not_digits() {
    assert!(failure(finish_dmg("47", &screen_47(0, 2))).contains("screen shows ??"));
    assert!(failure(finish_cgb("47", &screen_47(WHITE, 0x001F))).contains("screen shows ??"));
    assert!(failure(finish_cgb("47", &screen_47(0x7BDE, 0))).contains("screen shows ??"));
}

#[test]
fn missing_or_short_framebuffers_are_errors() {
    assert!(finish_dmg("4", &[0; WIDTH]).is_err());
    for source in ["dmg", "cgb"] {
        let mut oracle = oracle(&format!(", source = \"{source}\", expected = \"4\""))
            .expect("oracle should build");
        assert!(oracle.finish(OracleObservations::serial(b"")).is_err());
    }
}

#[test]
fn manifest_validates_expected_digits_and_exposes_the_framebuffer_artifact() {
    for invalid in ["", "4g", "4a", "012345678901234567890"] {
        assert!(oracle(&format!(", expected = \"{invalid}\"")).is_err());
    }
    assert!(oracle("").is_err());
    assert!(oracle(", expected = \"4\", fixture = \"a.png\"").is_err());

    let descriptor = oracle(", source = \"cgb\", expected = \"4\"")
        .expect("oracle should build")
        .framebuffer_artifact_descriptor()
        .expect("hex oracle should describe its framebuffer");
    assert_eq!(descriptor.source, FramebufferArtifactSource::Cgb);
    assert!(descriptor.fixtures.is_empty());
}
