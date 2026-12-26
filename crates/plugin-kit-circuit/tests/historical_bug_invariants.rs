//! Numerical regressions through the public circuit-device and DC solver APIs.

use plugin_kit_circuit::dc::{Init, operating_point_with};
use plugin_kit_circuit::dev::{Dev, GMIN, MosP, vt};
use plugin_kit_circuit::devices::{Diode, Library, Mos};
use plugin_kit_circuit::net::{Circuit, Net, Opts};
use plugin_kit_circuit::part::{Kind, Part};
use plugin_kit_circuit::run::{limit_controls, limits};

static NMOS: Mos = Mos {
    name: "TEST_N",
    pmos: false,
    vto: 1.5,
    beta: 0.36e-3,
    lambda: 0.01,
    is: 1e-14,
};
static PMOS: Mos = Mos {
    name: "TEST_P",
    pmos: true,
    vto: -1.5,
    ..NMOS
};
static MOS_MODELS: [&Mos; 2] = [&NMOS, &PMOS];
static DIODE: Diode = Diode {
    name: "TEST_D",
    is: 2.5e-10,
    n: 1.5,
    rs: 2.0,
    cjo: 0.0,
    tt: 0.0,
    bv: f64::INFINITY,
    ibv: 0.0,
};
static DIODES: [&Diode; 1] = [&DIODE];

fn part(refdes: &str, kind: Kind, nodes: &[&str]) -> Part {
    Part {
        refdes: refdes.into(),
        kind,
        nodes: nodes.iter().map(|node| (*node).into()).collect(),
        section: "test".into(),
        block: "",
        pins: "",
        note: "",
    }
}

#[test]
fn mos_forward_junction_excursions_keep_currents_and_jacobian_finite() {
    // d64a4cc: an overflowing trial bias must not poison Newton's matrix.
    for model in MOS_MODELS {
        let device = MosP::new(model);
        // Both drain/source orientations, including forward excursions on just one junction.
        for vds in [-2.0_f64, 0.0, 2.0] {
            for exponent in [709.0, 710.0, 800.0, 1_000.0] {
                let vbs = exponent * vt() + vds.min(0.0);
                let bias = [4.0, vds, vbs, vbs - vds];
                let mut currents = [f64::NAN; 3];
                let mut jacobian = [f64::NAN; 12];
                device.eval(&bias, &mut currents, &mut jacobian);
                assert!(
                    currents
                        .iter()
                        .chain(&jacobian)
                        .all(|value| value.is_finite()),
                    "{} at exponent {exponent}, Vds {vds}: currents {currents:?}, Jacobian {jacobian:?}",
                    model.name
                );
                assert!(currents[1] > 0.0 && currents[2] > 0.0);
                assert!(jacobian[6] > 0.0 && jacobian[11] > 0.0);
            }
        }
    }
}

#[test]
fn mos_network_presents_forward_junctions_in_both_polarities() {
    // d64a4cc: the network must expose a forward body junction to Newton as positive,
    // including when the physical P-channel bulk voltage is below its source.
    let opts = Opts {
        sources: ["d", "g", "s", "b"].map(str::to_owned).to_vec(),
        ..Opts::default()
    };
    let circuit = Circuit {
        library: Library {
            mos: &MOS_MODELS,
            ..Library::default()
        },
        ..Circuit::default()
    };
    for (model, polarity) in [(&PMOS, -1.0), (&NMOS, 1.0)] {
        let net = Net::build(
            &[part("M1", Kind::M(model.name), &["d", "g", "s", "b"])],
            &opts,
            &circuit,
        );
        let mos = &net.elems[0];
        for common in [-8.0, 0.0, 7.0] {
            for vds in [-0.5, 0.0, 0.5] {
                for vbs in [0.125, 0.375, 0.625] {
                    let u = [
                        1.0,
                        common + polarity * vds,
                        common + polarity * 4.0,
                        common,
                        common + polarity * vbs,
                    ];
                    let bias: Vec<_> = mos.ctrl.iter().map(|c| c.eval(&[], &u)).collect();
                    assert_eq!(
                        bias,
                        [4.0, vds, vbs, vbs - vds],
                        "{} at common voltage {common}, Vds {vds}, Vbs {vbs}",
                        model.name
                    );

                    let mut currents = [0.0; 3];
                    mos.dev.eval(&bias, &mut currents, &mut [0.0; 12]);
                    let expected = model.is * (vbs / vt()).exp_m1() + GMIN * vbs;
                    assert!(
                        (currents[1] - expected).abs() <= expected * 1e-12,
                        "{} body-to-source current at {bias:?}: {} A, expected {expected} A",
                        model.name,
                        currents[1]
                    );
                }
            }
        }
    }
}

#[test]
fn mos_newton_limiting_preserves_the_body_junction_voltage_loop() {
    // 5f70789: independent clamps can produce four voltages no three terminals can have.
    let device = Dev::Mos(MosP::new(&NMOS));
    let limits = limits(&device);
    let mut seed = 0xb461_2a73_u32;
    let mut voltage = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        // Binary fractions make each trial satisfy the voltage loop exactly before limiting.
        f64::from((seed >> 24) as i16 - 128) / 8.0
    };
    let trials = std::iter::once(([0.0; 4], [4.0, 10.0, 2.0, -8.0])).chain((0..256).map(|_| {
        let mut controls = || {
            let (vgs, vds, vbs) = (voltage(), voltage(), voltage());
            [vgs, vds, vbs, vbs - vds]
        };
        (controls(), controls())
    }));
    let mut limited_count = 0;
    for (case, (old, trial)) in trials.enumerate() {
        let mut limited = trial;
        limited_count += usize::from(limit_controls(&device, &limits, &mut limited, &old, vt()));
        let [_, vds, vbs, vbd] = limited;
        let residual = (vbs - vds) - vbd;
        let roundoff = 8.0 * f64::EPSILON * (1.0 + vbs.abs() + vds.abs() + vbd.abs());
        assert!(
            limited.iter().all(|v| v.is_finite()) && residual.abs() <= roundoff,
            "case {case}: old {old:?}, trial {trial:?}, limited {limited:?}, junction loop residual {residual} V"
        );
    }
    assert!(limited_count > 0, "the inputs must exercise the limiter");
}

#[test]
fn negative_rail_diode_reaches_its_dc_solution_from_junction_start() {
    // 38b686e: at the all-zero node guess the diode starts many thermal voltages forward.
    for rail in [-12.0, -15.0, -18.0, -24.0] {
        for resistance in [470.0, 1_000.0, 3_300.0, 10_000.0] {
            let circuit = Circuit {
                library: Library {
                    diodes: &DIODES,
                    ..Library::default()
                },
                rails: vec![("cathode".into(), rail)],
            };
            let net = Net::build(
                &[
                    part("R1", Kind::R(resistance), &["anode", "0"]),
                    part("D1", Kind::D(DIODE.name), &["anode", "cathode"]),
                ],
                &Opts {
                    rshunt: None,
                    ..Opts::default()
                },
                &circuit,
            );
            let op = operating_point_with(&net, &[1.0], Init::Junctions)
                .expect("the junction start must converge");
            assert!(
                op.iters < 30,
                "{rail} V rail through {resistance} ohm: {} Newton iterations (expected fewer than 30)",
                op.iters
            );
            let anode = op.x[net.node("anode").expect("anode node")];
            let current = -anode / resistance;
            let expected =
                rail + DIODE.n * vt() * (current / DIODE.is).ln_1p() + current * DIODE.rs;
            assert!(
                current > 0.0 && (anode - expected).abs() < 1e-8,
                "{rail} V rail through {resistance} ohm: anode {anode} V, diode equation {expected} V"
            );
        }
    }
}

#[test]
fn high_impedance_dc_gain_uses_the_netlists_shunt_setting() {
    // d64a4cc: a fixed hidden shunt changes the gain of high-impedance stages
    // transcribed from netlists with no rshunt (or their own rshunt).
    for resistance in [1e9, 1e10, 1e11] {
        for shunt in [None, Some(1e12), Some(1e10)] {
            let net = Net::build(
                &[part("R1", Kind::R(resistance), &["input", "out"])],
                &Opts {
                    sources: vec!["input".into()],
                    rshunt: shunt,
                    ..Opts::default()
                },
                &Circuit::default(),
            );
            let out = net.node("out").expect("output node");
            for input in [-9.0, 1.0, 12.0] {
                let op = operating_point_with(&net, &[1.0, input], Init::Nodes)
                    .expect("resistive divider must converge");
                let expected = input / (1.0 + shunt.map_or(0.0, |r| resistance / r));
                assert!(
                    (op.x[out] - expected).abs() < 1e-10,
                    "{resistance:e} ohm series resistor, shunt {shunt:?}, input {input} V: output {} V, expected {expected} V",
                    op.x[out]
                );
            }
        }
    }
}
