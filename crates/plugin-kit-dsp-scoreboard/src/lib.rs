//! Run deterministic DSP checks on an offline callback. See the crate README for
//! coverage requirements and the example for a complete adapter.

#[allow(unsafe_code)]
mod rt;
mod timing;

pub use rt::{RtCounts, TrackedMutex, TrackingAllocator, record_lock_attempt};
pub use timing::Timing;

use plugin_kit_rt::{FLUSH, flush_mode, set_flush_mode};
use serde::Serialize;

pub const BLOCK_SIZES: [usize; 6] = [0, 1, 7, 64, 512, 4096];
pub const SAMPLE_RATES: [u32; 4] = [44_100, 48_000, 96_000, 192_000];
const REFERENCE_RATE: u32 = 48_000;
const DURATION_MS: usize = 200;

#[derive(Debug, Clone, Copy)]
pub struct Frame {
    pub input: f32,
    /// A sample-accurate normalized automation event. Map 0 and 1 to legal parameter extremes.
    pub parameter_step: Option<f32>,
}

/// One reproducible voice or processor instance with stereo output. Duplicate mono output.
/// The callback must overwrite each output frame and handle a zero-frame call.
pub trait Processor {
    fn process(&mut self, first_frame: usize, input: &[Frame], output: &mut [[f32; 2]]);
}

#[derive(Debug, Default, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LockCoverage {
    #[default]
    Unknown,
    /// The adapter author audited the callback path and instrumented any lock or wait sites.
    Audited,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct Limits {
    pub max_peak: f32,
    pub max_dc: f64,
    pub max_block_delta: f64,
    pub max_rate_delta: f64,
    pub max_hostile_delta: f64,
    /// Fraction of the 48 kHz block deadline available to this processor bank.
    pub deadline_fraction: f64,
    pub required_voices: usize,
    pub max_voices_to_test: usize,
    pub lock_coverage: LockCoverage,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_peak: 2.0,
            max_dc: 0.1,
            max_block_delta: 1e-6,
            max_rate_delta: 0.1,
            max_hostile_delta: 1e-6,
            deadline_fraction: 0.8,
            required_voices: 1,
            max_voices_to_test: 16,
            lock_coverage: LockCoverage::Unknown,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Pass,
    Fail,
    Incomplete,
}

#[derive(Debug, Serialize)]
pub struct Signal {
    pub nan: usize,
    pub infinite: usize,
    pub subnormal: usize,
    pub peak: f32,
    pub dc: [f64; 2],
    pub passed: bool,
}

impl Signal {
    fn measure(output: &[[f32; 2]], limits: Limits) -> Self {
        let mut signal = Self {
            nan: 0,
            infinite: 0,
            subnormal: 0,
            peak: 0.0,
            dc: [0.0; 2],
            passed: false,
        };
        for frame in output {
            for (channel, &sample) in frame.iter().enumerate() {
                match sample.classify() {
                    std::num::FpCategory::Nan => signal.nan += 1,
                    std::num::FpCategory::Infinite => signal.infinite += 1,
                    std::num::FpCategory::Subnormal => signal.subnormal += 1,
                    _ => {
                        signal.peak = signal.peak.max(sample.abs());
                        signal.dc[channel] += f64::from(sample);
                    }
                }
            }
        }
        signal.dc = signal.dc.map(|sum| sum / output.len() as f64);
        signal.passed = signal.nan == 0
            && signal.infinite == 0
            && signal.subnormal == 0
            && signal.peak <= limits.max_peak
            && signal.dc.iter().all(|dc| dc.abs() <= limits.max_dc);
        signal
    }
}

#[derive(Debug, Serialize)]
pub struct Comparison {
    pub case: String,
    /// None when a non-finite sample prevented the comparison.
    pub max_abs_delta: Option<f64>,
    pub limit: f64,
    pub signal: Signal,
    pub passed: bool,
}

impl Comparison {
    fn new(
        case: impl Into<String>,
        reference: &[[f32; 2]],
        output: &[[f32; 2]],
        rate: u32,
        limit: f64,
        limits: Limits,
    ) -> Self {
        let mut max_delta = Some(0.0_f64);
        for (index, frame) in reference.iter().enumerate() {
            // Compare at the same physical time using linear interpolation on the new rate.
            let position = index * rate as usize;
            let left = position / REFERENCE_RATE as usize;
            let weight = (position % REFERENCE_RATE as usize) as f64 / f64::from(REFERENCE_RATE);
            let next = (left + 1).min(output.len() - 1);
            for (channel, &sample) in frame.iter().enumerate() {
                let left = f64::from(output[left][channel]);
                let right = f64::from(output[next][channel]);
                let delta = (f64::from(sample) - (left + (right - left) * weight)).abs();
                max_delta = max_delta
                    .filter(|_| delta.is_finite())
                    .map(|max| max.max(delta));
            }
        }
        let signal = Signal::measure(output, limits);
        let passed = signal.passed && max_delta.is_some_and(|delta| delta <= limit);
        Self {
            case: case.into(),
            max_abs_delta: max_delta,
            limit,
            signal,
            passed,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct Scoreboard {
    pub schema_version: u32,
    pub target: String,
    pub status: Status,
    pub limits: Limits,
    pub allocator_installed: bool,
    pub allocation_passed: Option<bool>,
    pub locks_passed: Option<bool>,
    pub rt_counts: RtCounts,
    pub baseline: Signal,
    pub blocks: Vec<Comparison>,
    pub rates: Vec<Comparison>,
    pub hostile_inputs: Vec<Comparison>,
    pub denormal_flush: Option<Comparison>,
    pub parameter_steps: Signal,
    pub timing: Timing,
}

#[derive(Debug, Clone, Copy)]
enum Stimulus {
    Normal,
    Steps,
    PatchedReference,
    Nan,
    Infinity,
    Subnormal,
}

fn stimulus(rate: u32, kind: Stimulus) -> Vec<Frame> {
    let frames = rate as usize * DURATION_MS / 1000;
    (0..frames)
        .map(|index| {
            let input = if !matches!(kind, Stimulus::Normal | Stimulus::Steps) && index % 97 == 43 {
                let negative = (index / 97) % 2 != 0;
                match kind {
                    Stimulus::Nan => f32::NAN,
                    Stimulus::Infinity => {
                        if negative {
                            f32::NEG_INFINITY
                        } else {
                            f32::INFINITY
                        }
                    }
                    Stimulus::Subnormal => {
                        f32::from_bits(0x007f_ffff | (u32::from(negative) << 31))
                    }
                    _ => 0.0,
                }
            } else {
                let seconds = index as f64 / f64::from(rate);
                (0.25 * (std::f64::consts::TAU * 220.0 * seconds).sin()) as f32
            };
            let step_period = rate as usize / 200;
            let parameter_step = (matches!(kind, Stimulus::Steps) && index % step_period == 0)
                .then_some(((index / step_period) % 2) as f32);
            Frame {
                input,
                parameter_step,
            }
        })
        .collect()
}

struct FlushMode(u32);

impl FlushMode {
    fn set(mode: u32) -> Self {
        let previous = flush_mode();
        set_flush_mode(mode);
        Self(previous)
    }
}

impl Drop for FlushMode {
    fn drop(&mut self) {
        set_flush_mode(self.0);
    }
}

fn render<P: Processor>(
    make: &impl Fn(u32, usize) -> P,
    rate: u32,
    block: usize,
    kind: Stimulus,
    mode: u32,
    counts: &mut RtCounts,
) -> Vec<[f32; 2]> {
    let _flush = FlushMode::set(mode);
    let input = stimulus(rate, kind);
    let mut output = vec![[f32::NAN; 2]; input.len()];
    let mut processor = make(rate, 0);
    // Interleave empty and real blocks and compare to a run without empty callbacks.
    let empty_calls = block == 0;
    let block = if empty_calls { 64 } else { block };
    for (part, (input, output)) in input
        .chunks(block)
        .zip(output.chunks_mut(block))
        .enumerate()
    {
        counts.add(rt::observe(|| {
            let first_frame = part * block;
            if empty_calls {
                processor.process(first_frame, &[], &mut []);
            }
            processor.process(first_frame, input, output);
        }));
    }
    output
}

/// Run the suite. The factory runs outside the measured callback and receives sample rate
/// and voice index. It must construct equivalent voice-zero state for each render.
pub fn run<P: Processor>(
    target: impl Into<String>,
    limits: Limits,
    make: impl Fn(u32, usize) -> P,
) -> Result<Scoreboard, &'static str> {
    if ![
        f64::from(limits.max_peak),
        limits.max_dc,
        limits.max_block_delta,
        limits.max_rate_delta,
        limits.max_hostile_delta,
    ]
    .iter()
    .all(|limit| limit.is_finite() && *limit >= 0.0)
        || !(0.0 < limits.deadline_fraction && limits.deadline_fraction <= 1.0)
        || limits.max_voices_to_test > 128
        || !(1..=limits.max_voices_to_test).contains(&limits.required_voices)
    {
        return Err("invalid scoreboard limits");
    }
    let _gradual = FlushMode::set(0);
    let allocator_installed = rt::allocator_installed();
    let mut rt_counts = RtCounts::default();
    let mut render =
        |rate, block, kind, mode| render(&make, rate, block, kind, mode, &mut rt_counts);
    let reference = render(REFERENCE_RATE, 64, Stimulus::Normal, 0);
    let baseline = Signal::measure(&reference, limits);
    let blocks: Vec<_> = BLOCK_SIZES
        .into_iter()
        .map(|block| {
            let output = render(REFERENCE_RATE, block, Stimulus::Normal, 0);
            Comparison::new(
                block.to_string(),
                &reference,
                &output,
                REFERENCE_RATE,
                limits.max_block_delta,
                limits,
            )
        })
        .collect();
    let rates: Vec<_> = SAMPLE_RATES
        .into_iter()
        .map(|rate| {
            let output = render(rate, 64, Stimulus::Normal, 0);
            Comparison::new(
                rate.to_string(),
                &reference,
                &output,
                rate,
                limits.max_rate_delta,
                limits,
            )
        })
        .collect();
    let patched_reference = render(REFERENCE_RATE, 64, Stimulus::PatchedReference, 0);
    let hostile_inputs: Vec<_> = [
        ("nan", Stimulus::Nan),
        ("infinity", Stimulus::Infinity),
        ("subnormal", Stimulus::Subnormal),
    ]
    .into_iter()
    .map(|(name, kind)| {
        let output = render(REFERENCE_RATE, 64, kind, 0);
        Comparison::new(
            name,
            &patched_reference,
            &output,
            REFERENCE_RATE,
            limits.max_hostile_delta,
            limits,
        )
    })
    .collect();
    let denormal_flush = (FLUSH != 0).then(|| {
        let output = render(REFERENCE_RATE, 64, Stimulus::Subnormal, FLUSH);
        let unflushed = render(REFERENCE_RATE, 64, Stimulus::Subnormal, 0);
        Comparison::new(
            "flush on vs off",
            &unflushed,
            &output,
            REFERENCE_RATE,
            limits.max_hostile_delta,
            limits,
        )
    });
    let parameter_steps = Signal::measure(&render(REFERENCE_RATE, 64, Stimulus::Steps, 0), limits);
    let allocation_passed = allocator_installed.then(|| !rt_counts.heap_traffic());
    let locks_passed = if rt_counts.lock_attempts > 0 {
        Some(false)
    } else {
        (limits.lock_coverage == LockCoverage::Audited).then_some(true)
    };
    let _flush = FlushMode::set(FLUSH);
    let timing = timing::measure(&make, limits);
    let failed = !baseline.passed
        || blocks
            .iter()
            .chain(&rates)
            .chain(&hostile_inputs)
            .any(|test| !test.passed)
        || denormal_flush.as_ref().is_some_and(|test| !test.passed)
        || !parameter_steps.passed
        || allocation_passed == Some(false)
        || locks_passed == Some(false)
        || !timing.passed;
    let status = if failed {
        Status::Fail
    } else if allocation_passed.is_none() || locks_passed.is_none() || denormal_flush.is_none() {
        Status::Incomplete
    } else {
        Status::Pass
    };
    Ok(Scoreboard {
        schema_version: 1,
        target: target.into(),
        status,
        limits,
        allocator_installed,
        allocation_passed,
        locks_passed,
        rt_counts,
        baseline,
        blocks,
        rates,
        hostile_inputs,
        denormal_flush,
        parameter_steps,
        timing,
    })
}

impl Scoreboard {
    pub fn json(&self) -> serde_json::Result<String> {
        serde_json::to_string_pretty(self)
    }

    pub fn markdown(&self) -> String {
        use std::fmt::Write;
        let target = self.target.replace(['\n', '\r'], " ");
        let mut report = format!("# DSP scoreboard\n\n**{target}** · {:?}\n", self.status);
        let _ = writeln!(
            report,
            "\n- Rust heap check **{}** ({} alloc, {} realloc, {} dealloc)\n- Lock/wait check **{}** ({} attempts, {:?} coverage)",
            check(self.allocation_passed),
            self.rt_counts.allocations,
            self.rt_counts.reallocations,
            self.rt_counts.deallocations,
            check(self.locks_passed),
            self.rt_counts.lock_attempts,
            self.limits.lock_coverage,
        );
        let _ = writeln!(
            report,
            "\n| Check | Result | Max delta | Delta limit | Peak | DC L / R | NaN / Inf / Subnormal |\n| --- | --- | ---: | ---: | ---: | ---: | ---: |"
        );
        let mut row =
            |name: &str, signal: &Signal, passed, delta: Option<f64>, limit: Option<f64>| {
                let value = |number: Option<f64>| {
                    number.map_or_else(|| "—".into(), |number| format!("{number:.3e}"))
                };
                let _ = writeln!(
                    report,
                    "| {name} | {} | {} | {} | {:.5} | {:.5} / {:.5} | {} / {} / {} |",
                    check(Some(passed)),
                    value(delta),
                    value(limit),
                    signal.peak,
                    signal.dc[0],
                    signal.dc[1],
                    signal.nan,
                    signal.infinite,
                    signal.subnormal
                );
            };
        row("Baseline", &self.baseline, self.baseline.passed, None, None);
        row(
            "Extreme parameter steps",
            &self.parameter_steps,
            self.parameter_steps.passed,
            None,
            None,
        );
        for (label, comparisons) in [
            ("Block frames", self.blocks.as_slice()),
            ("Rate (Hz)", self.rates.as_slice()),
            ("Hostile input", self.hostile_inputs.as_slice()),
            ("Denormal mode", self.denormal_flush.as_slice()),
        ] {
            for comparison in comparisons {
                row(
                    &format!("{label} {}", comparison.case),
                    &comparison.signal,
                    comparison.passed,
                    comparison.max_abs_delta,
                    Some(comparison.limit),
                );
            }
        }
        if self.denormal_flush.is_none() {
            report.push_str("\nDenormal mode switching unavailable on this target.\n");
        }
        let timing = &self.timing;
        let voice_limit = if timing.reached_voice_limit {
            " (test cap reached)"
        } else {
            ""
        };
        let _ = writeln!(
            report,
            "\nPeak limit {:.5}, absolute DC limit {:.5}.\n\n48 kHz · {} frames per block · {} timed blocks per voice count · p95 budget {:.2} ns/frame.\nMaximum simultaneous voices within p95 budget **{}**{voice_limit}. Required **{}** · **{}**.\n\n| Voices | p95 ns/frame | Worst ns/frame | Blocks over budget |\n| ---: | ---: | ---: | ---: |",
            self.limits.max_peak,
            self.limits.max_dc,
            timing.block_frames,
            timing.timed_blocks_per_voice_count,
            timing.budget_ns_per_sample,
            timing.max_voices,
            self.limits.required_voices,
            check(Some(timing.passed)),
        );
        for trial in &timing.trials {
            let _ = writeln!(
                report,
                "| {} | {:.2} | {:.2} | {} |",
                trial.voices,
                trial.p95_ns_per_sample,
                trial.worst_ns_per_sample,
                trial.deadline_misses,
            );
        }
        report
    }
}

fn check(value: Option<bool>) -> &'static str {
    match value {
        Some(true) => "PASS",
        Some(false) => "FAIL",
        None => "UNKNOWN",
    }
}
