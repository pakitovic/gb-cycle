//! Worker threads that step the peers of a linked session while the main thread steps the first console.
//!
//! The threads only decide where the work runs. Each stretch is one that the core declares independent, so the result does not depend on how the host schedules them.

use gb_core::{Machine, TraceSummaryBuffer};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

type Peer = Box<Machine<TraceSummaryBuffer>>;

/// How long a worker spins for the next stretch before it sleeps. It covers the gap between two stretches of the same frame, but not the pause between frames.
const SPIN_BEFORE_PARK: Duration = Duration::from_micros(200);
const SPINS_PER_CLOCK_CHECK: u32 = 64;
/// How many times the main thread spins before it also yields its core, in case the host left a worker without one.
const SPINS_BEFORE_YIELD: u32 = 10_000;

const IDLE: u8 = 0;
const READY: u8 = 1;
const DONE: u8 = 2;
const QUIT: u8 = 3;
const PANICKED: u8 = 4;

#[derive(Debug)]
struct Slot {
    state: AtomicU8,
    job: Mutex<Option<(Peer, u64)>>,
}

#[derive(Debug)]
struct Worker {
    slot: Arc<Slot>,
    thread: Option<JoinHandle<()>>,
}

#[derive(Debug)]
pub struct LinkWorkers {
    peer_count: usize,
    /// One per peer, or none when everything runs on the main thread.
    workers: Vec<Worker>,
}

impl LinkWorkers {
    /// Starts one worker per peer. When the host has fewer cores than the session has consoles, it starts none and the session stays on the main thread.
    pub fn for_host(peer_count: usize) -> Self {
        let cores = thread::available_parallelism().map_or(1, usize::from);
        if cores > peer_count {
            Self::start(peer_count)
        } else {
            Self::none(peer_count)
        }
    }

    pub fn start(peer_count: usize) -> Self {
        let workers: std::io::Result<Vec<_>> = (0..peer_count).map(Worker::start).collect();
        Self {
            peer_count,
            // Without enough threads the session is only slower, so this is not an error.
            workers: workers.unwrap_or_default(),
        }
    }

    pub const fn none(peer_count: usize) -> Self {
        Self {
            peer_count,
            workers: Vec::new(),
        }
    }

    pub fn peer_count(&self) -> usize {
        self.peer_count
    }

    pub fn are_running(&self) -> bool {
        !self.workers.is_empty()
    }

    /// Steps every peer `t_cycles` times on its worker while `first` runs on this thread, and returns with all peers back in their order.
    pub fn run(&self, peers: &mut Vec<Peer>, t_cycles: u64, first: impl FnOnce()) {
        assert_eq!(peers.len(), self.workers.len());

        for (worker, peer) in self.workers.iter().zip(peers.drain(..)) {
            *worker.slot.job.lock().expect("link worker job") = Some((peer, t_cycles));
            worker.slot.state.store(READY, Ordering::Release);
            if let Some(thread) = &worker.thread {
                thread.thread().unpark();
            }
        }

        first();

        for worker in &self.workers {
            worker.slot.wait_until_done();
            let (peer, _) = worker
                .slot
                .job
                .lock()
                .expect("link worker job")
                .take()
                .expect("a finished link worker should leave its peer");
            peers.push(peer);
        }
    }
}

impl Worker {
    fn start(peer_index: usize) -> std::io::Result<Self> {
        let slot = Arc::new(Slot {
            state: AtomicU8::new(IDLE),
            job: Mutex::new(None),
        });
        let worker_slot = Arc::clone(&slot);
        let thread = thread::Builder::new()
            .name(format!("link-peer-{}", peer_index + 2))
            .spawn(move || run_worker(&worker_slot))?;
        Ok(Self {
            slot,
            thread: Some(thread),
        })
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.slot.state.store(QUIT, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            thread.thread().unpark();
            let _ = thread.join();
        }
    }
}

impl Slot {
    fn wait_until_done(&self) {
        let mut spins = 0_u32;
        loop {
            match self.state.load(Ordering::Acquire) {
                DONE => break,
                PANICKED => panic!("a link worker panicked while stepping its console"),
                _ => {}
            }
            if spins < SPINS_BEFORE_YIELD {
                spins += 1;
                std::hint::spin_loop();
            } else {
                thread::yield_now();
            }
        }
        self.state.store(IDLE, Ordering::Relaxed);
    }

    /// Waits for the next job, and returns `false` when the worker has to quit.
    fn wait_for_job(&self) -> bool {
        let started_at = Instant::now();
        loop {
            for _ in 0..SPINS_PER_CLOCK_CHECK {
                match self.state.load(Ordering::Acquire) {
                    READY => return true,
                    QUIT => return false,
                    _ => std::hint::spin_loop(),
                }
            }
            if started_at.elapsed() >= SPIN_BEFORE_PARK {
                // `run` stores the state before it unparks, so a job that arrives here ends the park at once.
                thread::park();
            }
        }
    }
}

/// Tells the main thread about a panic, which would otherwise wait for this worker forever.
struct PanicNotice<'a>(&'a Slot);

impl Drop for PanicNotice<'_> {
    fn drop(&mut self) {
        if thread::panicking() {
            self.0.state.store(PANICKED, Ordering::Release);
        }
    }
}

/// Asks macOS to run this thread ahead of background work. A frame waits for its slowest console, so on a loaded host one worker without a core slows the whole session down.
///
/// Other hosts keep the default priority, because the effect is only measured on macOS.
#[cfg(target_os = "macos")]
fn raise_priority() {
    use sdl3::sys::thread::{SDL_SetCurrentThreadPriority, SDL_ThreadPriority};

    // SAFETY: the call takes no pointers and only changes the calling thread.
    // Without the higher priority the session is only slower, so a failure is not an error.
    let _ = unsafe { SDL_SetCurrentThreadPriority(SDL_ThreadPriority::HIGH) };
}

fn run_worker(slot: &Slot) {
    #[cfg(target_os = "macos")]
    raise_priority();
    let _notice = PanicNotice(slot);
    while slot.wait_for_job() {
        if let Some((peer, t_cycles)) = slot.job.lock().expect("link worker job").as_mut() {
            for _ in 0..*t_cycles {
                peer.step_t_cycle();
            }
        }
        slot.state.store(DONE, Ordering::Release);
    }
}

#[cfg(test)]
mod test;
