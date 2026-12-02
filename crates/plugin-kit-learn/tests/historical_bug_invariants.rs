use nih_plug::prelude::{FloatParam, FloatRange};
use plugin_kit_learn::{Kind, LearnTargets, Target, check, knob, stepped, switch};

struct Targets {
    external: Option<Kind>,
    host: bool,
    smooth: bool,
    float: FloatParam,
}

impl LearnTargets for Targets {
    fn external_kind(&self, index: usize) -> Option<Kind> {
        if index == 0 { self.external } else { None }
    }

    fn target(&self, index: usize) -> Option<&dyn Target> {
        (index == 1 || self.host).then_some(&self.float)
    }

    fn knob(&self, index: usize) -> Option<&FloatParam> {
        (index == 1 || self.smooth).then_some(&self.float)
    }
}

#[test]
fn midi_learn_accepts_only_unambiguous_application_controls() {
    // 260c5f0: all three external kinds can coexist with an ordinary host parameter.
    // An application control still needs its own explicit kind and cannot claim a host target.
    let mut targets = Targets {
        external: None,
        host: false,
        smooth: false,
        float: FloatParam::new("Cutoff", 0.5, FloatRange::Linear { min: 0.0, max: 1.0 }),
    };
    for control in [
        knob("pin", "Pin"),
        switch("pin", "Pin"),
        stepped("pin", "Pin"),
    ] {
        let list = [control, knob("cutoff", "Cutoff")];
        for external in [
            Some(Kind::Continuous),
            Some(Kind::Switch),
            Some(Kind::Stepped),
            None,
        ] {
            targets.external = external;
            for (host, smooth) in [(false, false), (true, false), (false, true), (true, true)] {
                targets.host = host;
                targets.smooth = smooth;
                let is_host_knob =
                    external.is_none() && host && smooth && control.kind == Kind::Continuous;
                let expected = (external == Some(control.kind) && !host && !smooth) || is_host_knob;
                let result = check(&list, &targets);
                assert_eq!(
                    result.is_ok(),
                    expected,
                    "listed {:?}, external {external:?}, host {host}, smoothing {smooth}: {result:?}",
                    control.kind
                );
            }
        }
    }
}

#[test]
#[cfg(all(not(miri), any(target_feature = "sse", target_arch = "aarch64")))]
fn offline_render_flushes_subnormal_tails_and_restores_the_float_mode() {
    use nih_plug::util::with_flush_to_zero;
    use std::hint::black_box;

    // 55bb7bd: detached offline work needs the same denormal handling as a plugin callback.
    // Start with normal operands so only the arithmetic result needs to be flushed.
    for sign in [1.0, -1.0] {
        for attenuation in [0.5, 0.25, 0.0625] {
            let tail = || {
                (
                    black_box(f32::MIN_POSITIVE * sign as f32) * black_box(attenuation as f32),
                    black_box(f64::MIN_POSITIVE * sign) * black_box(attenuation),
                )
            };
            let before = tail();
            assert!(before.0.is_subnormal() && before.1.is_subnormal());
            let inside = with_flush_to_zero(|| {
                with_flush_to_zero(|| ());
                tail()
            });
            assert_eq!(
                inside,
                (0.0, 0.0),
                "sign {sign}, attenuation {attenuation}: offline tail must flush in both precisions"
            );
            assert_eq!(
                tail(),
                before,
                "offline render must restore the caller's float mode"
            );
        }
    }
}
