//! Repeatable boundary sweeps for a processor or its input sanitizers.
//! Keep one processor across rounds to expose bad state carried into later blocks.

/// Hostile samples including both signs of the smallest subnormal.
pub const EXTREMES: [f32; 11] = [
    f32::NAN,
    f32::INFINITY,
    f32::NEG_INFINITY,
    f32::from_bits(1),
    -f32::from_bits(1),
    f32::MAX,
    f32::MIN,
    0.0,
    -0.0,
    1.0,
    -1.0,
];

/// Deterministic controls and input for one mono block. For multichannel
/// processors route this stimulus to the desired ports and [check_output] on
/// each resulting channel.
#[derive(Debug)]
pub struct Case<'a> {
    pub round: usize,
    pub parameters: &'a [f32],
    pub input: &'a [f32],
}

/// Sweep all minima, all maxima, then seeded combinations of endpoints. Each
/// block rotates through [EXTREMES]. Use finite bounds for a host's normalized
/// controls. Pass [EXTREMES] directly to exercise a parameter sanitizer.
/// The callback must fill the output, which starts poisoned on every round.
/// Returns the seed, round and sample index on failure.
pub fn run(
    seed: u64,
    rounds: usize,
    frames: usize,
    bounds: &[(f32, f32)],
    peak_limit: f32,
    mut process: impl FnMut(Case<'_>, &mut [f32]),
) -> Result<(), String> {
    if !peak_limit.is_finite() || peak_limit < 0.0 {
        return Err("expected a finite nonnegative peak limit".into());
    }
    if frames == 0
        || rounds == 0
        || bounds
            .iter()
            .any(|&(lo, hi)| !lo.is_finite() || !hi.is_finite() || lo > hi)
    {
        return Err("use nonempty blocks and rounds with ordered finite bounds".into());
    }
    let mut state = seed;
    let mut input = vec![0.0; frames];
    let mut output = vec![0.0; frames];
    let mut parameters = vec![0.0; bounds.len()];
    for round in 0..rounds {
        for (value, &(lo, hi)) in parameters.iter_mut().zip(bounds) {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            *value = if round == 0 || (round > 1 && state >> 63 == 0) {
                lo
            } else {
                hi
            };
        }
        for (i, x) in input.iter_mut().enumerate() {
            *x = EXTREMES[(round % EXTREMES.len() + i) % EXTREMES.len()];
        }
        output.fill(f32::NAN);
        process(
            Case {
                round,
                parameters: &parameters,
                input: &input,
            },
            &mut output,
        );
        check_output(&output, peak_limit)
            .map_err(|e| format!("seed {seed}, round {round}, {e}"))?;
    }
    Ok(())
}

/// Reject nonfinite samples, excessive peaks and subnormal output. Inspect
/// subnormal bits even if the calling thread flushes arithmetic to zero.
pub fn check_output(samples: &[f32], peak_limit: f32) -> Result<(), String> {
    if !peak_limit.is_finite() || peak_limit < 0.0 || samples.is_empty() {
        return Err("expected samples and a finite nonnegative peak limit".into());
    }
    for (i, x) in samples.iter().enumerate() {
        let magnitude = x.to_bits() & 0x7fff_ffff;
        if !x.is_finite()
            || (1..f32::MIN_POSITIVE.to_bits()).contains(&magnitude)
            || x.abs() > peak_limit
        {
            return Err(format!(
                "sample {i} out of bounds ({x:?}, bits {:#010x})",
                x.to_bits()
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoints_are_repeatable_and_cover_the_stimulus() {
        let sequence = |seed| {
            let mut seen = Vec::new();
            run(
                seed,
                32,
                11,
                &[(-2.0, 3.0), (0.0, 1.0)],
                1.0,
                |case, out| {
                    assert!(case.input.iter().any(|v| v.is_nan()));
                    assert!(case.input.iter().any(|v| v.to_bits() == 1));
                    seen.push(case.parameters.to_vec());
                    out.fill(-1.0);
                },
            )
            .expect("safe processor");
            seen
        };
        let a = sequence(1);
        assert_eq!(a[0], [-2.0, 0.0]);
        assert_eq!(a[1], [3.0, 1.0]);
        assert_eq!(a, sequence(1));
        assert_ne!(a, sequence(2));
    }

    #[test]
    fn poison_subnormals_and_peaks_cannot_pass() {
        for bad in &EXTREMES[..7] {
            assert!(check_output(&[*bad], 1.0).is_err());
        }
        check_output(&[-1.0, -0.0, f32::MIN_POSITIVE], 1.0).expect("legal boundary");
        let err = run(17, 2, 8, &[], 2.0, |case, out| {
            if case.round == 0 {
                out.fill(0.0)
            } else {
                out[..7].fill(0.0)
            }
        })
        .expect_err("missed final sample");
        assert!(err.contains("seed 17, round 1, sample 7"));
        assert!(run(1, 1, 2, &[(2.0, 1.0)], 2.0, |_, _| unreachable!()).is_err());
    }
}
