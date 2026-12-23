use gb_core::ApuHostSample;

use super::catalog::{OracleConfig, OracleObservations, OracleOutcome, OracleStep};

/// Checks whether the APU output moves during the final frame of a case.
///
/// Gambatte defines silence as "every sample of the last frame is identical", so a constant non-zero DAC level still counts as silent. The runner therefore feeds the mixer output before the high-pass filter, whose decay would otherwise turn a constant level into activity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AudioActivityOracle {
    expected_active: bool,
    first_sample: Option<ApuHostSample>,
    active: bool,
}

impl AudioActivityOracle {
    pub(super) fn from_manifest(config: &OracleConfig) -> Result<Self, String> {
        config.reject_unknown_parameters(&["active"])?;
        Ok(Self::new(config.optional_bool("active")?.ok_or_else(
            || "oracle \"audio-activity\" requires active".to_string(),
        )?))
    }

    pub(crate) const fn new(expected_active: bool) -> Self {
        Self {
            expected_active,
            first_sample: None,
            active: false,
        }
    }

    #[cfg(test)]
    pub(crate) const fn expected_active(&self) -> bool {
        self.expected_active
    }

    pub(crate) fn observe(&mut self, observations: OracleObservations<'_>) -> OracleStep {
        if let Some(sample) = observations.final_frame_audio {
            let first_sample = *self.first_sample.get_or_insert(sample);
            self.active |= sample != first_sample;
        }
        OracleStep::Continue
    }

    pub(crate) fn finish(&self) -> Result<OracleOutcome, String> {
        if self.first_sample.is_none() {
            return Err(
                "audio-activity oracle requires final-frame audio observations".to_string(),
            );
        }
        if self.active == self.expected_active {
            return Ok(OracleOutcome::Passed);
        }
        Ok(OracleOutcome::Failed(format!(
            "expected {} during the final frame, but the APU output was {}",
            activity_label(self.expected_active),
            activity_label(self.active)
        )))
    }
}

const fn activity_label(active: bool) -> &'static str {
    if active {
        "audible output"
    } else {
        "constant output"
    }
}
