use std::hint::black_box;
use std::time::Instant;

use serde::Serialize;

use crate::{Limits, Processor, REFERENCE_RATE, Stimulus, stimulus};

const BLOCK: usize = 64;
const WARMUP: usize = 8;
const TRIALS: usize = 31;

#[derive(Debug, Serialize)]
pub struct VoiceTiming {
    pub voices: usize,
    pub p95_ns_per_sample: f64,
    pub worst_ns_per_sample: f64,
    pub deadline_misses: usize,
}

#[derive(Debug, Serialize)]
pub struct Timing {
    pub sample_rate: u32,
    pub block_frames: usize,
    pub timed_blocks_per_voice_count: usize,
    pub budget_ns_per_sample: f64,
    pub max_voices: usize,
    pub reached_voice_limit: bool,
    pub trials: Vec<VoiceTiming>,
    pub passed: bool,
}

pub(crate) fn measure<P: Processor>(make: &impl Fn(u32, usize) -> P, limits: Limits) -> Timing {
    let budget_ns_per_sample = 1e9 * limits.deadline_fraction / f64::from(REFERENCE_RATE);
    let input = stimulus(REFERENCE_RATE, Stimulus::Normal);
    let mut trials = Vec::new();
    let mut max_voices = 0;
    for voices in 1..=limits.max_voices_to_test {
        let mut processors: Vec<_> = (0..voices)
            .map(|index| make(REFERENCE_RATE, index))
            .collect();
        let mut output = vec![[[0.0; 2]; BLOCK]; voices];
        let mut times = [0.0; TRIALS];
        for (index, input) in input.chunks_exact(BLOCK).take(WARMUP + TRIALS).enumerate() {
            let start = Instant::now();
            for (processor, output) in processors.iter_mut().zip(&mut output) {
                processor.process(index * BLOCK, black_box(input), black_box(output));
            }
            black_box(&output);
            let elapsed = start.elapsed();
            if index >= WARMUP {
                times[index - WARMUP] = elapsed.as_secs_f64() * 1e9 / BLOCK as f64;
            }
        }
        times.sort_by(f64::total_cmp);
        let p95_ns_per_sample = times[(TRIALS * 95).div_ceil(100) - 1];
        let deadline_misses = times
            .iter()
            .filter(|&&time| time > budget_ns_per_sample)
            .count();
        trials.push(VoiceTiming {
            voices,
            p95_ns_per_sample,
            worst_ns_per_sample: times[TRIALS - 1],
            deadline_misses,
        });
        if p95_ns_per_sample > budget_ns_per_sample {
            break;
        }
        max_voices = voices;
    }
    Timing {
        sample_rate: REFERENCE_RATE,
        block_frames: BLOCK,
        timed_blocks_per_voice_count: TRIALS,
        budget_ns_per_sample,
        max_voices,
        reached_voice_limit: max_voices == limits.max_voices_to_test,
        trials,
        passed: max_voices >= limits.required_voices,
    }
}
