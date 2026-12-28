use super::super::*;
use crate::cpu::CpuExecutionState;
use crate::model::ConsoleModel;
use crate::speed::CgbSpeedMode;

#[test]
fn host_audio_capture_uses_undoubled_cgb_apu_domain() {
    assert!(host_audio_capture_due(
        CgbSpeedMode::Normal,
        0,
        CpuExecutionState::FetchOpcode { t_cycle: 0 },
    ));
    assert!(host_audio_capture_due(
        CgbSpeedMode::Normal,
        1,
        CpuExecutionState::FetchOpcode { t_cycle: 0 },
    ));
    assert!(host_audio_capture_due(
        CgbSpeedMode::Double,
        0,
        CpuExecutionState::FetchOpcode { t_cycle: 0 },
    ));
    assert!(!host_audio_capture_due(
        CgbSpeedMode::Double,
        1,
        CpuExecutionState::FetchOpcode { t_cycle: 0 },
    ));
    assert!(!host_audio_capture_due(
        CgbSpeedMode::Double,
        0,
        CpuExecutionState::Stopped,
    ));
    assert!(!host_audio_capture_due(
        CgbSpeedMode::Double,
        0,
        CpuExecutionState::SpeedSwitchPause {
            remaining_t_cycles: 1,
        },
    ));
}

#[test]
fn cgb_double_speed_host_audio_captures_one_video_frame_of_samples() {
    fn captured_samples_for_scheduler_t_cycles(
        speed_mode: CgbSpeedMode,
        scheduler_t_cycles: u64,
    ) -> usize {
        let apu = Apu::new(ConsoleModel::GameBoyColor);
        let mut capture = ApuSampleCapture::new(48_000).expect("valid sample rate");
        for scheduler_t_cycle in 0..scheduler_t_cycles {
            if host_audio_capture_due(
                speed_mode,
                scheduler_t_cycle,
                CpuExecutionState::FetchOpcode { t_cycle: 0 },
            ) {
                capture.record_t_cycle(&apu);
            }
        }
        let mut samples = Vec::new();
        capture.drain_samples_into(&mut samples);
        samples.len()
    }

    let normal_speed_samples =
        captured_samples_for_scheduler_t_cycles(CgbSpeedMode::Normal, 70_224);
    let double_speed_samples =
        captured_samples_for_scheduler_t_cycles(CgbSpeedMode::Double, 140_448);
    let ungated_double_speed_samples =
        captured_samples_for_scheduler_t_cycles(CgbSpeedMode::Normal, 140_448);

    assert!(normal_speed_samples > 0);
    assert_eq!(double_speed_samples, normal_speed_samples);
    assert!(ungated_double_speed_samples >= normal_speed_samples * 2 - 1);
}
