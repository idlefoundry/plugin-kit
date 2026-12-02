use std::alloc::System;
use std::path::Path;
use std::process::ExitCode;

use plugin_kit_dsp_scoreboard::{
    Frame, Limits, LockCoverage, Processor, Status, TrackingAllocator, run,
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

fn main() -> Result<ExitCode, Box<dyn std::error::Error>> {
    let limits = Limits {
        lock_coverage: LockCoverage::Audited,
        max_peak: 1.0,
        max_rate_delta: 0.01,
        ..Limits::default()
    };
    let report = run("reference gain", limits, |_, _| Gain(1.0))?;
    let path = std::env::args_os()
        .nth(1)
        .unwrap_or_else(|| "dsp-scoreboard".into());
    let path = Path::new(&path);
    std::fs::write(path.with_extension("json"), report.json()? + "\n")?;
    std::fs::write(path.with_extension("md"), report.markdown())?;
    Ok(match report.status {
        Status::Pass => ExitCode::SUCCESS,
        Status::Fail => ExitCode::from(1),
        Status::Incomplete => ExitCode::from(2),
    })
}
