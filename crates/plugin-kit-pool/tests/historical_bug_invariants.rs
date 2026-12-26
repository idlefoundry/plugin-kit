use plugin_kit_pool::{Budget, Crew, Deadlines, Play, Run, Threads};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, ThreadId};
use std::time::Duration;

static BUDGET: Budget = Budget::new(|_| 6, || usize::MAX, || None);

#[derive(Default)]
struct Job {
    inject_panic: bool,
}

impl Run for Job {
    const WORDS: usize = 1;

    fn put(&self, words: &mut [u64]) -> usize {
        words[0] = u64::from(self.inject_panic);
        1
    }

    fn get(&mut self, words: &[u64]) {
        self.inject_panic = words[0] != 0;
    }
}

struct FirstRun {
    caller: ThreadId,
    arrived: Mutex<[bool; 2]>,
    changed: Condvar,
}

struct Voice(Arc<FirstRun>);

impl Play for Voice {
    type Run = Job;

    fn play(&mut self, job: &Job) {
        if !job.inject_panic {
            return;
        }
        let worker = thread::current().id() != self.0.caller;
        let role = usize::from(worker);
        let mut arrived = self.0.arrived.lock().expect("rendezvous lock");
        arrived[role] = true;
        self.0.changed.notify_one();
        let (arrived, _) = self
            .0
            .changed
            .wait_timeout_while(arrived, Duration::from_secs(5), |both| !both[1 - role])
            .expect("wait for other voice");
        let peer_arrived = arrived[1 - role];
        drop(arrived);
        assert!(peer_arrived, "both threads must claim a voice");
        if worker {
            panic!("injected worker voice panic");
        }
    }
}

#[test]
fn worker_panic_silences_that_voice_on_later_caller_runs() {
    // 90bd207: the worker caught the panic while keeping the lock outside the unwind.
    // Rendezvous in play so both threads claim one voice before either can claim a second.
    let first_run = Arc::new(FirstRun {
        caller: thread::current().id(),
        arrived: Mutex::new([false; 2]),
        changed: Condvar::new(),
    });
    let voices = std::array::from_fn::<_, 2, _>(|_| Arc::new(Mutex::new(Voice(first_run.clone()))));
    let crew = Crew::new(&BUDGET, "worker-panic-regression");
    let plan = crew.plan(&voices, 1, Threads::Ordinary);
    let mut pool = crew.start(plan, 1).expect("one ordinary worker");
    assert_eq!(pool.workers(), 1);

    let first = pool.play(&[0, 1], &Job { inject_panic: true }, Deadlines::NONE);
    let (failed, healthy) = match first[..2] {
        [false, true] => (0, 1),
        [true, false] => (1, 0),
        _ => panic!(
            "expected exactly one voice to fail, played {:?}",
            &first[..2]
        ),
    };

    // Single-voice runs execute on the submitting thread, independent of worker scheduling.
    for _ in 0..4 {
        assert!(
            !pool.play(&[failed], &Job::default(), Deadlines::NONE)[0],
            "voice {failed} played again on the caller after its worker panicked"
        );
        assert!(pool.play(&[healthy], &Job::default(), Deadlines::NONE)[0]);
    }
}
