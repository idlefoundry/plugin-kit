use std::alloc::System;
use std::hint::black_box;

use plugin_kit_dsp_scoreboard::{
    BLOCK_SIZES, Frame, Limits, LockCoverage, Processor, SAMPLE_RATES, Status, TrackedMutex,
    TrackingAllocator, run,
};

#[global_allocator]
static ALLOCATOR: TrackingAllocator<System> = TrackingAllocator(System);

struct Gain(f32);

impl Processor for Gain {
    fn process(&mut self, _: usize, input: &[Frame], output: &mut [[f32; 2]]) {
        for (frame, output) in input.iter().zip(output) {
            if let Some(step) = frame.parameter_step {
                self.0 = step;
            }
            let sample = if frame.input.is_normal() {
                frame.input * self.0
            } else {
                0.0
            };
            *output = [sample; 2];
        }
    }
}

fn limits() -> Limits {
    Limits {
        lock_coverage: LockCoverage::Audited,
        max_voices_to_test: 1,
        max_rate_delta: 0.01,
        ..Limits::default()
    }
}

#[test]
fn deterministic_gain_meets_the_matrix_and_outputs_both_formats() -> Result<(), &'static str> {
    let report = run("gain", limits(), |_, _| Gain(1.0))?;
    let expected = if plugin_kit_rt::FLUSH == 0 {
        Status::Incomplete
    } else {
        Status::Pass
    };
    assert_eq!(report.status, expected);
    assert_eq!(report.allocation_passed, Some(true));
    assert_eq!(report.locks_passed, Some(true));
    assert_eq!(report.timing.max_voices, 1);
    assert_eq!(
        report
            .blocks
            .iter()
            .map(|row| row.case.as_str())
            .collect::<Vec<_>>(),
        BLOCK_SIZES.map(|n| n.to_string())
    );
    assert_eq!(
        report
            .rates
            .iter()
            .map(|row| row.case.as_str())
            .collect::<Vec<_>>(),
        SAMPLE_RATES.map(|n| n.to_string())
    );
    assert!(
        report
            .blocks
            .iter()
            .all(|row| row.max_abs_delta == Some(0.0))
    );
    assert!(report.parameter_steps.peak > 0.2);
    assert!(report.markdown().contains("Denormal mode"));
    let json: serde_json::Value =
        serde_json::from_str(&report.json().map_err(|_| "serialize report")?)
            .map_err(|_| "parse report")?;
    assert_eq!(json["rt_counts"]["allocations"], 0);
    assert_eq!(json["rates"][0]["case"], "44100");
    Ok(())
}

struct Broken {
    offset: f32,
    lock: TrackedMutex<()>,
}

impl Processor for Broken {
    fn process(&mut self, _: usize, input: &[Frame], output: &mut [[f32; 2]]) {
        if input.is_empty() {
            self.offset = 3.0;
            return;
        }
        let _lock = self.lock.try_lock();
        black_box(Box::new(black_box(7)));
        for (frame, output) in input.iter().zip(output) {
            *output = [frame.input + self.offset, frame.input];
        }
    }
}

#[test]
fn violations_are_visible_even_if_lock_coverage_is_unknown() -> Result<(), &'static str> {
    let limits = Limits {
        lock_coverage: LockCoverage::Unknown,
        ..limits()
    };
    let report = run("broken", limits, |_, _| Broken {
        offset: 0.0,
        lock: TrackedMutex::new(()),
    })?;
    assert_eq!(report.status, Status::Fail);
    assert_eq!(report.allocation_passed, Some(false));
    assert!(report.rt_counts.allocations > 0 && report.rt_counts.deallocations > 0);
    assert_eq!(report.locks_passed, Some(false));
    assert!(report.rt_counts.lock_attempts > 0);
    assert!(!report.blocks[0].passed);
    assert!(report.blocks[1..].iter().all(|row| row.passed));
    assert!(report.hostile_inputs[0].signal.nan > 0);
    assert!(report.hostile_inputs[1].signal.infinite > 0);
    assert!(report.hostile_inputs[2].signal.subnormal > 0);
    assert!(report.hostile_inputs.iter().all(|row| !row.passed));
    assert_eq!(report.hostile_inputs[0].max_abs_delta, None);
    Ok(())
}

#[test]
fn unobserved_locks_cannot_pass() -> Result<(), &'static str> {
    let limits = Limits {
        lock_coverage: LockCoverage::Unknown,
        ..limits()
    };
    let report = run("gain", limits, |_, _| Gain(1.0))?;
    assert_eq!(report.locks_passed, None);
    assert_eq!(report.status, Status::Incomplete);
    Ok(())
}

#[test]
fn an_over_budget_voice_fails_the_configured_deadline() -> Result<(), &'static str> {
    let limits = Limits {
        deadline_fraction: f64::MIN_POSITIVE,
        ..limits()
    };
    let report = run("gain", limits, |_, _| Gain(1.0))?;
    assert_eq!(report.status, Status::Fail);
    assert!(!report.timing.passed);
    assert_eq!(report.timing.max_voices, 0);
    assert!(report.timing.trials[0].deadline_misses > 0);
    Ok(())
}
