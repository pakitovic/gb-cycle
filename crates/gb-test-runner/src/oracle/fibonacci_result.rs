use super::catalog::{
    CPU_OBSERVATION_WINDOW_BACKTRACK, CpuObservation, OracleConfig, OracleObservations,
    OracleOutcome, OracleStep,
};

const MAGIC_BREAKPOINT_OPCODE: u8 = 0x40;
const LEGACY_MAGIC_BREAKPOINT_OPCODE: u8 = 0xED;
const PASS_SIGNATURE: [u8; 6] = [3, 5, 8, 13, 21, 34];
const FAIL_SIGNATURE: [u8; 6] = [0x42; 6];
const BREAKPOINT_HALT_BYTES: [u8; 2] = [0x40, 0x76];
const NOP_PADDED_TERMINAL_LOOP_BYTES: [u8; 4] = [0x40, 0x00, 0x18, 0xFD];
const COMPACT_TERMINAL_LOOP_BYTES: [u8; 3] = [0x40, 0x18, 0xFE];
/// `LD L,$22; LD B,B; JP`: the end of the AGE pass epilogue.
const AGE_PASS_EPILOGUE_BYTES: [u8; 4] = [0x2E, 0x22, 0x40, 0xC3];
/// `LD B,$00; LD B,B; JP`: the end of the AGE failure epilogue.
const AGE_FAIL_EPILOGUE_BYTES: [u8; 4] = [0x06, 0x00, 0x40, 0xC3];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FibonacciResultOracle {
    result: Option<FibonacciResult>,
    legacy: bool,
    fail_on_terminal_non_pass: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FibonacciResult {
    Passed,
    Failed(FibonacciFailure),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FibonacciFailure {
    FailureSignature,
    LegacyTerminalNonPass,
    TerminalNonPass,
}

impl FibonacciResultOracle {
    pub(super) fn from_manifest(config: &OracleConfig) -> Result<Self, String> {
        config.reject_unknown_parameters(&["legacy", "fail_on_terminal_non_pass"])?;
        Ok(Self {
            result: None,
            legacy: config.optional_bool("legacy")?.unwrap_or(false),
            fail_on_terminal_non_pass: config
                .optional_bool("fail_on_terminal_non_pass")?
                .unwrap_or(false),
        })
    }

    pub(crate) fn observe(
        &mut self,
        observations: OracleObservations<'_>,
    ) -> Result<OracleStep, String> {
        if let Some(result) = self.detect_result(observations)? {
            self.result = Some(result);
            Ok(OracleStep::Stop)
        } else {
            Ok(OracleStep::Continue)
        }
    }

    pub(crate) fn finish(
        &mut self,
        observations: OracleObservations<'_>,
    ) -> Result<OracleOutcome, String> {
        let result = match self.result {
            Some(result) => Some(result),
            None => self.detect_result(observations)?,
        };
        Ok(match result {
            Some(FibonacciResult::Passed) => OracleOutcome::Passed,
            Some(FibonacciResult::Failed(failure)) => {
                OracleOutcome::Failed(failure.message(observations))
            }
            None => OracleOutcome::Failed(self.failure_message(observations)),
        })
    }

    fn detect_result(
        &self,
        observations: OracleObservations<'_>,
    ) -> Result<Option<FibonacciResult>, String> {
        let cpu = observations
            .cpu
            .ok_or_else(|| "fibonacci-result oracle requires CPU observation".to_string())?;
        let result = result_for_signature(cpu);
        if self.legacy && legacy_terminal_signal_reached(cpu) {
            return Ok(Some(result.unwrap_or(FibonacciResult::Failed(
                FibonacciFailure::LegacyTerminalNonPass,
            ))));
        }
        if terminal_signal_reached(cpu, self.legacy) {
            if let Some(result) = result {
                Ok(Some(result))
            } else if self.fail_on_terminal_non_pass {
                Ok(Some(FibonacciResult::Failed(
                    FibonacciFailure::TerminalNonPass,
                )))
            } else {
                Ok(None)
            }
        } else {
            Ok(None)
        }
    }

    fn failure_message(&self, observations: OracleObservations<'_>) -> String {
        match observations.cpu {
            Some(cpu)
                if result_for_signature(cpu).is_some()
                    && !terminal_signal_reached(cpu, self.legacy) =>
            {
                format!(
                    "fibonacci result signature reached without terminal signal at PC {:#06X}",
                    cpu.pc
                )
            }
            Some(cpu) => format!("fibonacci result was not reached at PC {:#06X}", cpu.pc),
            None => "fibonacci result was not reached".to_string(),
        }
    }
}

fn result_for_signature(cpu: CpuObservation) -> Option<FibonacciResult> {
    let signature = [cpu.b, cpu.c, cpu.d, cpu.e, cpu.h, cpu.l];
    match signature {
        PASS_SIGNATURE => Some(FibonacciResult::Passed),
        FAIL_SIGNATURE => Some(FibonacciResult::Failed(FibonacciFailure::FailureSignature)),
        _ => None,
    }
}

impl FibonacciFailure {
    fn message(self, observations: OracleObservations<'_>) -> String {
        match self {
            Self::FailureSignature => "fibonacci result reported failure signature".to_string(),
            Self::LegacyTerminalNonPass => match observations.cpu {
                Some(cpu) => format!(
                    "legacy fibonacci terminal reached without pass signature at PC {:#06X}",
                    cpu.pc
                ),
                None => "legacy fibonacci terminal reached without pass signature".to_string(),
            },
            Self::TerminalNonPass => match observations.cpu {
                Some(cpu) => format!(
                    "fibonacci terminal reached without pass signature at PC {:#06X}",
                    cpu.pc
                ),
                None => "fibonacci terminal reached without pass signature".to_string(),
            },
        }
    }
}

fn terminal_signal_reached(cpu: CpuObservation, legacy: bool) -> bool {
    cpu.current_opcode == Some(MAGIC_BREAKPOINT_OPCODE)
        || legacy && legacy_terminal_signal_reached(cpu)
        || breakpoint_halt_reached(cpu)
        || terminal_loop_reached(cpu)
        || age_epilogue_reached(cpu)
}

fn legacy_terminal_signal_reached(cpu: CpuObservation) -> bool {
    cpu.current_opcode == Some(LEGACY_MAGIC_BREAKPOINT_OPCODE)
}

fn breakpoint_halt_reached(cpu: CpuObservation) -> bool {
    cpu.pc_window
        .windows(BREAKPOINT_HALT_BYTES.len())
        .any(|window| window == BREAKPOINT_HALT_BYTES)
}

fn terminal_loop_reached(cpu: CpuObservation) -> bool {
    cpu.pc_window
        .windows(NOP_PADDED_TERMINAL_LOOP_BYTES.len())
        .any(|window| window == NOP_PADDED_TERMINAL_LOOP_BYTES)
        || cpu
            .pc_window
            .windows(COMPACT_TERMINAL_LOOP_BYTES.len())
            .any(|window| window == COMPACT_TERMINAL_LOOP_BYTES)
}

/// Detects the AGE epilogues, which run `LD B,B` and then `JP` to an idle loop.
///
/// `LD B,B` completes within its own fetch M-cycle, so `current_opcode` never exposes it between
/// T-cycles. The match is anchored to PC, with `LD B,B` just behind it and `JP` next: matching
/// ahead of PC would sample the registers before the epilogue finishes loading them. The preceding
/// instruction is part of the pattern because `0x40 0xC3` alone also matches `LDH (LCDC),A`
/// followed by `JP`, which AGE uses mid-test.
fn age_epilogue_reached(cpu: CpuObservation) -> bool {
    let epilogue_offset = CPU_OBSERVATION_WINDOW_BACKTRACK + 1 - AGE_PASS_EPILOGUE_BYTES.len();
    let epilogue = &cpu.pc_window[epilogue_offset..];
    epilogue.starts_with(&AGE_PASS_EPILOGUE_BYTES) || epilogue.starts_with(&AGE_FAIL_EPILOGUE_BYTES)
}
