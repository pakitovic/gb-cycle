use super::*;
use gb_core::{ConsoleModel, MachineConfig, StartupMode};

fn machine(t_cycles: u64) -> Peer {
    let mut machine = Box::new(Machine::new_summary(
        MachineConfig::new(ConsoleModel::GameBoy).with_startup_mode(StartupMode::SkipBoot),
    ));
    for _ in 0..t_cycles {
        machine.step_t_cycle();
    }
    machine
}

#[test]
fn run_steps_every_peer_and_keeps_their_order() {
    let workers = LinkWorkers::start(3);
    assert!(workers.are_running());
    // Different starting points tell the peers apart.
    let mut peers: Vec<_> = (0..3).map(machine).collect();
    let mut first_runs = 0;

    for t_cycles in [1, 256, 100] {
        workers.run(&mut peers, t_cycles, || first_runs += 1);
    }
    // Long enough for the workers to go to sleep.
    thread::sleep(SPIN_BEFORE_PARK * 20);
    workers.run(&mut peers, 43, || first_runs += 1);

    assert_eq!(first_runs, 4);
    for (index, peer) in peers.iter().enumerate() {
        assert_eq!(peer.next_t_cycle().get(), index as u64 + 400);
        assert_eq!(peer.snapshot(), machine(index as u64 + 400).snapshot());
    }
}

#[test]
fn a_worker_panic_reaches_the_main_thread() {
    let slot = Arc::new(Slot {
        state: AtomicU8::new(IDLE),
        job: Mutex::new(None),
    });
    let worker_slot = Arc::clone(&slot);
    let worker = thread::spawn(move || {
        let _notice = PanicNotice(&worker_slot);
        panic!("expected by the test");
    });
    assert!(worker.join().is_err());

    let waited = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        slot.wait_until_done();
    }));
    assert!(waited.is_err());
}
