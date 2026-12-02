# DSP scoreboard

Create a test executable that installs `TrackingAllocator<System>` as its global allocator.
Implement `Processor` around the DSP callback and pass a factory to `run`. The factory gets
the sample rate and a voice index, and runs outside the observed callback. Use deterministic
initial state and seeds. Deliver audio and normalized parameter events through the production
DSP path. The same absolute frame index must represent the same event regardless of host
block partition. Duplicate mono output into both channels. Return a failed test or a nonzero
exit status for `Fail` and `Incomplete` when gating CI.

```sh
cargo run --release -p plugin-kit-dsp-scoreboard --example scoreboard -- ./gain-scoreboard
```

The example writes JSON and Markdown from the same result. It exits with 0 for pass, 1 for
failure, or 2 for incomplete coverage.

- **Audio-thread checks.** The allocator is calibrated by an actual allocate, reallocate and
  free. The callback on the current thread must do none of the three. Native allocations
  outside the Rust global allocator and work on other threads need their own checks.
  `TrackedMutex` counts even uncontended acquisitions and try-lock attempts. Call
  `record_lock_attempt` before any other instrumented lock or wait. Use
  `LockCoverage::Audited` only after auditing the transitive path for raw locks and waits,
  including lazy initialization. An uninstrumented Rust or native lock is invisible to the
  probe. The lock result stays unknown with the default coverage when none were recorded.
- **Numerics.** Every render checks both lanes for NaN, Inf, subnormal output, absolute peak
  and full-render mean DC. The input is a 220 Hz tone. At 48 kHz, three separate renders
  replace selected zero samples with NaN, signed infinities, and signed subnormals. Each
  compares with the same zero-sample reference. The subnormal render also compares hardware
  flush-to-zero on and off where supported. The original flush mode is restored.
- **Block and rate comparisons.** Render the same 200 ms stimulus from fresh state. Compare
  each partition with the 64-frame, 48 kHz reference. The zero-frame case interleaves empty
  callbacks with 64-frame callbacks, so state drift caused by the empty callback is visible.
  Compare rates with the 48 kHz waveform at matched times via linear interpolation, without
  delay compensation. Rate-dependent phase or latency is reported as waveform drift.
- **Parameter limits.** The adapter maps normalized 0 and 1 to legal extremes. They
  alternate every 5 ms. Choose peak, DC and waveform tolerances in the documented output units
  of the adapter, and report which input path and parameter were exercised.
- **Timing.** Use a release build on a quiet machine. At 48 kHz, test sequential banks
  starting at one voice, each with eight warmup blocks and 31 timed 64-frame blocks. Stop
  at the first count whose p95 exceeds the configured fraction of the deadline or at the
  configured cap. Worst observed time and over-budget block count are reported alongside
  p95. The result is measured callback capacity for this finite run. A bank of independent
  voices excludes host scheduling, mixing and any plugin-specific parallel voice scheduler
  unless those are part of the adapter callback.

The scoreboard covers the selected entry point and stimuli. Test host wrappers and worker
threads separately when an adapter measures a standalone DSP core.
