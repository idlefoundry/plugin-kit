use plugin_kit_dsp_scoreboard::{Frame, Limits, LockCoverage, Processor, Status, run};

struct Silence;

impl Processor for Silence {
    fn process(&mut self, _: usize, _: &[Frame], output: &mut [[f32; 2]]) {
        output.fill([0.0; 2]);
    }
}

#[test]
fn a_missing_allocator_hook_leaves_the_heap_check_unknown() -> Result<(), &'static str> {
    let limits = Limits {
        lock_coverage: LockCoverage::Audited,
        max_voices_to_test: 1,
        ..Limits::default()
    };
    let report = run("silence", limits, |_, _| Silence)?;
    assert_eq!(report.status, Status::Incomplete);
    assert!(!report.allocator_installed);
    assert_eq!(report.allocation_passed, None);
    Ok(())
}
