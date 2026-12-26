//! The runner against circuits with known answers, and its error catching.

use plugin_kit_spice::{MAX_SLOTS, SLOTS, Slot, crossings, for_test, slots_in};

#[test]
fn rc_step_matches_its_exponential() {
    let Some(spice) = for_test("rc_step_matches_its_exponential") else {
        return;
    };
    let dir = tempfile::tempdir().expect("temp dir");
    // 10k and 100n: tau = 1 ms. A step at t = 0.
    let net = "rc step\nv1 in 0 pwl(0 0 1n 1)\nr1 in out 10k\nc1 out 0 100n\n\
               .options reltol=1e-6\n";
    let plots = spice
        .run(net, &["op", "tran 1u 5m 0 1u"], dir.path())
        .expect("runs");
    assert_eq!(plots[0].name, "Operating Point");
    assert!(plots[0].scalar("out").abs() < 1e-9);
    let t = plots[1].vec("time");
    let v = plots[1].vec("out");
    for (&ti, &vi) in t.iter().zip(v).filter(|(t, _)| **t > 1e-5) {
        let want = 1.0 - (-(ti - 1e-9) / 1e-3).exp();
        assert!((vi - want).abs() < 2e-4, "t {ti}: {vi} vs {want}");
    }
    let half = crossings(t, v, 0.5, true);
    assert_eq!(half.len(), 1);
    assert!((half[0] - 1e-3 * 2f64.ln()).abs() < 2e-6, "{}", half[0]);
}

#[test]
fn simulator_errors_are_errors() {
    let Some(spice) = for_test("simulator_errors_are_errors") else {
        return;
    };
    let dir = tempfile::tempdir().expect("temp dir");
    // A transistor whose model does not exist: ngspice must refuse, and so must we.
    let net = "bad model\nv1 c 0 5\nq1 c c 0 nosuchmodel\n";
    let e = spice.run(net, &["op"], dir.path()).expect_err("must fail");
    assert!(e.to_string().to_lowercase().contains("model"), "{e}");
    // A floating node: a singular matrix.
    let net = "floating\nv1 a 0 1\nc1 a b 1n\nc2 b 0 1n\ni1 0 b 1u\n";
    let r = spice.run(net, &["op"], dir.path());
    assert!(
        r.is_err(),
        "a floating node's operating point must fail: {r:?}"
    );
}

#[test]
fn relative_work_directories_with_spaces_work() {
    let Some(spice) = for_test("relative_work_directories_with_spaces_work") else {
        return;
    };
    let dir = tempfile::tempdir_in(".").expect("temp dir");
    let work = std::path::Path::new(dir.path().file_name().expect("directory name"))
        .join("a dir with spaces");
    let plots = spice
        .run("divider\nv1 a 0 2\nr1 a b 1k\nr2 b 0 1k\n", &["op"], &work)
        .expect("runs");
    assert!((plots[0].scalar("b") - 1.0).abs() < 1e-9);
}

/// The slots cap the runs on a machine: [`SLOTS`] can be held at once in one directory, one
/// more is refused while they are, and one is free again once any is let go.
#[test]
fn the_slots_cap_the_runs_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let held: Vec<Slot> = (0..SLOTS)
        .map(|_| Slot::try_acquire_in(dir.path()).expect("a free slot"))
        .collect();
    assert!(
        Slot::try_acquire_in(dir.path()).is_none(),
        "a slot beyond the {SLOTS}"
    );
    drop(held);
    // Free again once let go: at once on Linux, Windows and macOS 27; the check allows a
    // moment, and says why if a slot stays taken (each slot file's own lock error).
    let free = (0..40).any(|_| {
        let got = Slot::try_acquire_in(dir.path()).is_some();
        if !got {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        got
    });
    assert!(
        free,
        "no slot free once all were let go: {}",
        why(dir.path())
    );
}

/// A machine's `count` file sets its slots (12, say, on an idle workstation); a missing, empty,
/// zero, too large or unreadable count leaves the default.
#[test]
fn a_machines_count_file_sets_its_slots() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(slots_in(dir.path()), SLOTS, "no count file");
    for bad in ["", "0", "abc", "-3", "4.5"] {
        std::fs::write(dir.path().join("count"), bad).unwrap();
        assert_eq!(slots_in(dir.path()), SLOTS, "count {bad:?}");
    }
    std::fs::write(dir.path().join("count"), format!("{}\n", MAX_SLOTS + 1)).unwrap();
    assert_eq!(slots_in(dir.path()), SLOTS, "a count beyond the most");
    std::fs::write(dir.path().join("count"), "12\n").unwrap();
    assert_eq!(slots_in(dir.path()), 12);
    let held: Vec<Slot> = (0..12)
        .map(|_| Slot::try_acquire_in(dir.path()).expect("a free slot"))
        .collect();
    assert!(
        Slot::try_acquire_in(dir.path()).is_none(),
        "a slot beyond the count's 12"
    );
    drop(held);
}

/// Each slot file's answer to a lock, for a failure's message.
fn why(dir: &std::path::Path) -> String {
    (0..SLOTS)
        .map(|i| {
            let path = dir.join(format!("slot-{i}.lock"));
            match std::fs::OpenOptions::new().write(true).open(&path) {
                Ok(f) => format!("slot-{i}: {:?}", f.try_lock()),
                Err(e) => format!("slot-{i}: open: {e}"),
            }
        })
        .collect::<Vec<_>>()
        .join("; ")
}
