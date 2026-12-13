use plugin_kit_settings::{Settings, StarRecord};
use std::fs;
use std::sync::Barrier;

#[test]
fn rechecking_a_dismissal_reads_the_latest_choice_without_writing() {
    let dir = tempfile::tempdir().unwrap();
    let first = Settings::at(dir.path().join("settings.toml"));
    let second = first.clone();
    assert!(second.is_star_prompt_dismissed());
    assert!(!first.path().exists());
    first.record_open().unwrap();
    let before = fs::read(first.path()).unwrap();
    assert!(!second.is_star_prompt_dismissed());
    assert_eq!(fs::read(first.path()).unwrap(), before);
    first.dismiss_star_prompt().unwrap();
    assert!(second.is_star_prompt_dismissed());

    for text in ["not [toml", "format = 2", "star_prompt_dismissed = 'false'"] {
        fs::write(first.path(), text).unwrap();
        assert!(second.is_star_prompt_dismissed());
        assert_eq!(fs::read_to_string(first.path()).unwrap(), text);
    }
    assert!(Settings::at(dir.path()).is_star_prompt_dismissed());
}

#[test]
fn each_action_changes_only_its_own_key() {
    let dir = tempfile::tempdir().unwrap();
    let settings = Settings::at(dir.path().join("settings.toml"));
    assert_eq!(settings.record_open().unwrap().opens, 1);
    let table = settings.read().unwrap().unwrap();
    assert_eq!(table["format"].as_integer(), Some(1));
    assert_eq!(table["star_prompt_opens"].as_integer(), Some(1));
    assert!(table.get("star_prompt_dismissed").is_none());

    let original = concat!(
        "# keep this\r\nfuture  =  'verbatim' # choice\r\n",
        "'star_prompt_opens' = 0x04 # count\r\n",
        "star_prompt_dismissed=false\n",
        "[other]\r\nstar_prompt_opens = 42\r\nname='kept'"
    );
    fs::write(settings.path(), original).unwrap();
    assert_eq!(
        settings.record_open(),
        Some(StarRecord {
            opens: 5,
            dismissed: false
        })
    );
    let counted = original.replace("0x04", "5");
    assert_eq!(fs::read_to_string(settings.path()).unwrap(), counted);
    settings.dismiss_star_prompt().unwrap();
    let saved = counted.replace("false", "true");
    assert_eq!(fs::read_to_string(settings.path()).unwrap(), saved);
    assert_eq!(
        settings.record_open(),
        Some(StarRecord {
            opens: 5,
            dismissed: true
        })
    );
    settings.dismiss_star_prompt().unwrap();
    assert_eq!(fs::read_to_string(settings.path()).unwrap(), saved);
}

#[test]
fn new_keys_precede_tables_and_dismissal_needs_no_count() {
    let dir = tempfile::tempdir().unwrap();
    let settings = Settings::at(dir.path().join("settings.toml"));
    let original = "# a section\r\n[future]\r\ncolor  = 0xff00ff\r\n";
    fs::write(settings.path(), original).unwrap();
    settings.dismiss_star_prompt().unwrap();
    assert_eq!(
        settings.record_open(),
        Some(StarRecord {
            opens: 0,
            dismissed: true
        })
    );
    let table = settings.read().unwrap().unwrap();
    assert!(table.get("star_prompt_opens").is_none());
    assert_eq!(table["star_prompt_dismissed"].as_bool(), Some(true));
    assert!(
        fs::read_to_string(settings.path())
            .unwrap()
            .ends_with(original)
    );
}

#[test]
fn a_saturated_count_stays_eligible_and_keeps_the_original_text_around_it() {
    let dir = tempfile::tempdir().unwrap();
    let settings = Settings::at(dir.path().join("settings.toml"));
    let text = "\u{feff}star_prompt_opens = 4294967295\r\nextra = 'kept'\r\n";
    fs::write(settings.path(), text).unwrap();
    let record = settings.record_open().unwrap();
    assert_eq!(record.opens, u32::MAX);
    assert!(!record.dismissed);
    assert_eq!(fs::read_to_string(settings.path()).unwrap(), text);
    settings.dismiss_star_prompt().unwrap();
    assert!(settings.record_open().unwrap().dismissed);
}

#[test]
fn simultaneous_opens_neither_lose_counts_nor_undo_dismissal() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let barrier = Barrier::new(8);
    let mut counts = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..8)
            .map(|i| {
                let (barrier, path) = (&barrier, &path);
                scope.spawn(move || {
                    let settings = Settings::at(path);
                    let first = settings.record_open();
                    barrier.wait();
                    let first = first.unwrap();
                    if i == 0 {
                        settings.dismiss_star_prompt().unwrap();
                    }
                    let second = settings.record_open().unwrap();
                    (first.opens, second)
                })
            })
            .collect();
        threads
            .into_iter()
            .map(|t| t.join().unwrap())
            .collect::<Vec<_>>()
    });
    counts.sort_by_key(|(first, _)| *first);
    let saved = Settings::at(path).record_open().unwrap();
    assert!(saved.dismissed);
    for (i, (first, second)) in counts.iter().enumerate() {
        assert_eq!(*first, i as u32 + 1);
        if second.dismissed {
            assert_eq!(*second, saved);
        }
    }
    assert_eq!(
        saved.opens,
        8 + counts.iter().filter(|(_, r)| !r.dismissed).count() as u32
    );
}

#[test]
fn bad_settings_and_failed_transactions_do_not_arm_the_prompt() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let settings = Settings::at(&path);
    for bytes in [
        &[0xff, 0xfe][..],
        b"not [toml",
        b"star_prompt_dismissed = 'false'",
        b"star_prompt_opens = -1",
        b"star_prompt_opens = 4294967296",
        b"star_prompt_opens = '5'",
        b"format = 'unknown'",
    ] {
        fs::write(&path, bytes).unwrap();
        assert_eq!(settings.record_open(), None);
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
    fs::write(&path, "star_prompt_opens = 4").unwrap();
    let original = fs::metadata(&path).unwrap().permissions();
    let mut readonly = original.clone();
    readonly.set_readonly(true);
    fs::set_permissions(&path, readonly).unwrap();
    let failed = settings.record_open();
    fs::set_permissions(&path, original).unwrap();
    assert_eq!(failed, None);
    assert_eq!(fs::read_to_string(&path).unwrap(), "star_prompt_opens = 4");

    let blocked = Settings::at(path.join("settings.toml"));
    assert_eq!(blocked.record_open(), None);
    assert!(blocked.dismiss_star_prompt().is_err());
}
