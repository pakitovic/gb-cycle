use super::*;

fn t_cycles_until_tick(clock: &mut EmulatedRtcClock, speed_mode: CgbSpeedMode) -> u32 {
    let mut t_cycles = 1;
    while !clock.crystal_tick_due(speed_mode) {
        t_cycles += 1;
    }
    t_cycles
}

#[test]
fn crystal_ticks_every_128_normal_speed_or_256_double_speed_t_cycles() {
    let mut clock = EmulatedRtcClock::default();
    for _ in 0..3 {
        assert_eq!(t_cycles_until_tick(&mut clock, CgbSpeedMode::Normal), 128);
        assert_eq!(t_cycles_until_tick(&mut clock, CgbSpeedMode::Double), 256);
    }
}

#[test]
fn a_speed_change_keeps_the_progress_toward_the_next_tick() {
    let mut clock = EmulatedRtcClock::default();
    for _ in 0..64 {
        assert!(!clock.crystal_tick_due(CgbSpeedMode::Normal));
    }
    assert_eq!(t_cycles_until_tick(&mut clock, CgbSpeedMode::Double), 128);
}
