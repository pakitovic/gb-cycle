use gb_core::ApuHostSample;
use serde::Deserialize;

use super::super::{Oracle, OracleConfig, OracleObservations, OracleOutcome, OracleStep};

#[derive(Debug, Deserialize)]
struct OracleWrapper {
    oracle: OracleConfig,
}

fn oracle(parameters: &str) -> Result<Oracle, String> {
    let text = format!("oracle = {{ type = \"audio-activity\"{parameters} }}");
    let wrapper: OracleWrapper = toml::from_str(&text).expect("oracle config should parse");
    Oracle::from_manifest(&wrapper.oracle)
}

fn run(active: bool, samples: &[Option<i32>]) -> Result<OracleOutcome, String> {
    let mut oracle = oracle(&format!(", active = {active}")).expect("oracle should build");
    for sample in samples {
        let mut observations = OracleObservations::serial(b"");
        observations.final_frame_audio = sample.map(|left| ApuHostSample { left, right: 0 });
        assert_eq!(oracle.observe(observations), Ok(OracleStep::Continue));
    }
    oracle.finish(OracleObservations::serial(b""))
}

#[test]
fn constant_non_zero_output_counts_as_silence() {
    let samples = [Some(-15), Some(-15), Some(-15)];

    assert_eq!(run(false, &samples), Ok(OracleOutcome::Passed));
    let Ok(OracleOutcome::Failed(message)) = run(true, &samples) else {
        panic!("constant output should fail an audible expectation");
    };
    assert!(message.contains("the APU output was constant output"));
}

#[test]
fn any_changed_sample_counts_as_activity() {
    let samples = [Some(4), Some(4), Some(5), Some(4)];

    assert_eq!(run(true, &samples), Ok(OracleOutcome::Passed));
    let Ok(OracleOutcome::Failed(message)) = run(false, &samples) else {
        panic!("changing output should fail a silent expectation");
    };
    assert!(message.contains("the APU output was audible output"));
}

#[test]
fn samples_outside_the_final_frame_are_ignored_and_a_missing_window_is_an_error() {
    assert_eq!(
        run(false, &[None, Some(1), Some(1)]),
        Ok(OracleOutcome::Passed)
    );
    assert!(run(false, &[None, None]).is_err());
}

#[test]
fn manifest_requires_active_and_rejects_unknown_parameters() {
    assert!(oracle("").is_err());
    assert!(oracle(", active = true, source = \"cgb\"").is_err());
    let oracle = oracle(", active = true").expect("oracle should build");
    assert!(oracle.needs_audio_observation());
    assert!(!oracle.is_informational());
}
