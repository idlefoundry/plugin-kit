//! The editor's public interface, with a clock we advance and local processes
//! standing in for the command. No test needs GitHub or a browser.

use plugin_kit_update::fake::{browser, opened};
use plugin_kit_update::star::{Scene, StarConfig, StarPrompt, repo_slug};
use std::cell::Cell;
use std::io::{self, BufRead, BufReader, Read};
use std::process::{Child, Command, Stdio};
use std::rc::Rc;
use std::time::{Duration, Instant};

const URL: &str = "https://github.com/idlefoundry/plugin-kit";
const IDLE: Duration = Duration::from_secs(30);
const FRAME: Duration = Duration::from_millis(1);

fn config() -> StarConfig {
    StarConfig {
        app_name: "Kit",
        repository: Some("https://github.com/idlefoundry/plugin-kit/"),
        ..StarConfig::default()
    }
}

fn quiet(config: StarConfig, opens: u32, dismissed: bool, now: Instant) -> StarPrompt {
    StarPrompt::with(
        config,
        opens,
        dismissed,
        now,
        || panic!("unexpected dismissal"),
        |_| panic!("unexpected command"),
        |_| panic!("unexpected browser"),
    )
}

#[test]
fn only_two_safe_github_path_segments_can_arm_the_prompt() {
    assert_eq!(StarConfig::default().repository, None);
    assert_eq!(
        repo_slug("https://github.com/A-b/c_d.2///"),
        Some("A-b/c_d.2")
    );
    let now = Instant::now();
    for repository in [
        None,
        Some(""),
        Some("http://github.com/a/b"),
        Some("https://github.com.example.org/a/b"),
        Some("https://github.com@elsewhere.org/a/b"),
        Some("https://github.com/a"),
        Some("https://github.com/a/"),
        Some("https://github.com//b"),
        Some("https://github.com/a//b"),
        Some("https://github.com/a/b/c"),
        Some("https://github.com/../b"),
        Some("https://github.com/a/../"),
        Some("https://github.com/./b"),
        Some("https://github.com/a/."),
        Some("https://github.com/a/%2e%2e"),
        Some("https://github.com/a/b?q=1"),
        Some("https://github.com/a/b#x"),
        Some("https://github.com/a/b\\c"),
        Some("https://github.com/a/b & c"),
        Some("https://github.com/ä/b"),
    ] {
        assert_eq!(repository.and_then(repo_slug), None, "{repository:?}");
        let mut prompt = quiet(
            StarConfig {
                repository,
                ..config()
            },
            15,
            false,
            now,
        );
        prompt.tick(now + IDLE * 10);
        prompt.press_star(now + IDLE * 10);
        prompt.press_dismiss();
        assert_eq!(prompt.scene(), Scene::Hidden);
    }
}

#[test]
fn only_the_fifth_or_later_open_can_show_after_a_full_idle_interval() {
    let now = Instant::now();
    for (opens, dismissed) in [(0, false), (4, false), (5, true), (99, true)] {
        let mut prompt = quiet(config(), opens, dismissed, now);
        prompt.tick(now + IDLE * 10);
        assert_eq!(prompt.scene(), Scene::Hidden);
    }
    for opens in [5, 6] {
        let mut prompt = quiet(config(), opens, false, now);
        prompt.tick(now + IDLE - FRAME);
        assert_eq!(prompt.scene(), Scene::Hidden);
        prompt.tick(now + IDLE);
        assert_eq!(
            prompt.scene(),
            Scene::Prompt {
                title: "Enjoying Kit?".into(),
                body: "Give us a star on GitHub to let us know!",
                primary: "Star on GitHub",
                secondary: "Dismiss",
            }
        );
    }
}

#[test]
fn input_restarts_the_clock_and_an_overlay_prevents_a_flash() {
    let now = Instant::now();
    let mut prompt = quiet(config(), 5, false, now);
    let input = now + IDLE - FRAME;
    prompt.record_activity(input);
    prompt.tick(input + IDLE - FRAME);
    assert_eq!(prompt.scene(), Scene::Hidden);
    prompt.set_blocked(true);
    prompt.tick(input + IDLE);
    prompt.press_star(input + IDLE);
    assert_eq!(prompt.scene(), Scene::Hidden);
    prompt.set_blocked(false);
    let closed = input + IDLE * 3;
    prompt.tick(closed);
    assert_eq!(prompt.scene(), Scene::Hidden);
    prompt.set_blocked(false);
    prompt.tick(closed + IDLE - FRAME);
    assert_eq!(prompt.scene(), Scene::Hidden);
    prompt.set_blocked(false);
    prompt.tick(closed + IDLE);
    assert!(matches!(prompt.scene(), Scene::Prompt { .. }));
    prompt.set_blocked(true);
    assert_eq!(prompt.scene(), Scene::Hidden);
    prompt.press_star(closed + IDLE);
}

/// Check both ordering and the exact argument at the point the command starts.
fn asking(
    mut start: impl FnMut() -> io::Result<Child> + 'static,
) -> (StarPrompt, Instant, Rc<Cell<bool>>) {
    let now = Instant::now();
    let saved = Rc::new(Cell::new(false));
    let (save, check) = (saved.clone(), saved.clone());
    let mut prompt = StarPrompt::with(
        config(),
        5,
        false,
        now,
        move || assert!(!save.replace(true)),
        move |slug| {
            assert!(check.get());
            assert_eq!(slug, "idlefoundry/plugin-kit");
            start()
        },
        browser,
    );
    prompt.tick(now + IDLE);
    assert!(matches!(prompt.scene(), Scene::Prompt { .. }));
    assert!(!saved.get());
    assert!(opened().is_empty());
    (prompt, now + IDLE, saved)
}

fn stays_hidden(mut prompt: StarPrompt, now: Instant) {
    assert_eq!(prompt.scene(), Scene::Hidden);
    prompt.record_activity(now);
    prompt.set_blocked(true);
    prompt.set_blocked(false);
    prompt.tick(now + IDLE * 100);
    prompt.press_star(now + IDLE * 100);
    prompt.press_dismiss();
    assert_eq!(prompt.scene(), Scene::Hidden);
    assert!(opened().is_empty());
}

#[test]
fn a_second_editor_checks_for_dismissal_only_when_ready_to_show() {
    let (mut first, now, saved) = asking(|| panic!("unexpected command"));
    let checked = Rc::new(Cell::new(false));
    let check = checked.clone();
    let mut second = quiet(config(), 6, saved.get(), now).with_dismissal_check(move || {
        check.set(true);
        saved.get()
    });
    second.tick(now + IDLE - FRAME);
    assert!(!checked.get());
    first.press_dismiss();
    second.tick(now + IDLE);
    assert!(checked.get());
    stays_hidden(second, now + IDLE);
}

#[test]
fn escape_only_closes_visible_prompts_and_thanks() {
    let (mut prompt, now, saved) = asking(|| finished(true));
    prompt.set_blocked(true);
    prompt.press_dismiss();
    assert!(!saved.get());
    prompt.set_blocked(false);
    assert!(matches!(prompt.scene(), Scene::Prompt { .. }));
    prompt.press_star(now);
    prompt.tick(now + FRAME);
    prompt.set_blocked(true);
    prompt.press_dismiss();
    prompt.set_blocked(false);
    assert!(matches!(prompt.scene(), Scene::Thanks { .. }));
    prompt.press_dismiss();
    stays_hidden(prompt, now + FRAME);
}

#[test]
fn dismissal_is_final_and_starts_nothing() {
    let (mut prompt, now, saved) = asking(|| panic!("unexpected command"));
    prompt.press_dismiss();
    assert!(saved.get());
    stays_hidden(prompt, now);
}

// Return a child with a known exit status so a single tick always observes it.
fn finished(success: bool) -> io::Result<Child> {
    let mut child = Command::new(std::env::current_exe()?)
        .arg(if success { "--help" } else { "--bad-option" })
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    assert_eq!(child.wait()?.success(), success);
    Ok(child)
}

#[test]
fn success_thanks_for_five_seconds_from_completion() {
    let (mut prompt, now, saved) = asking(|| finished(true));
    prompt.press_star(now);
    assert!(saved.get());
    assert_eq!(
        prompt.scene(),
        Scene::Starring {
            label: "Starring..."
        }
    );
    prompt.press_star(now);
    let done = now + Duration::from_secs(2);
    prompt.tick(done);
    let thanks = Scene::Thanks {
        title: "Thanks for the star!",
        body: "It really helps Kit grow.".into(),
    };
    assert_eq!(prompt.scene(), thanks);
    let end = done + Duration::from_secs(5);
    prompt.tick(end - FRAME);
    assert_eq!(prompt.scene(), thanks);
    prompt.tick(end);
    stays_hidden(prompt, end);
}

#[test]
fn the_editor_can_choose_the_threshold_and_intervals() {
    let now = Instant::now();
    let mut prompt = StarPrompt::with(
        StarConfig {
            opens_before_asking: 2,
            idle_before_showing: FRAME,
            thanks_duration: FRAME * 2,
            ..config()
        },
        2,
        false,
        now,
        || {},
        |_| finished(true),
        browser,
    );
    prompt.tick(now);
    assert_eq!(prompt.scene(), Scene::Hidden);
    let click = now + FRAME;
    prompt.tick(click);
    prompt.press_star(click);
    prompt.set_blocked(true);
    prompt.tick(click);
    assert_eq!(prompt.scene(), Scene::Hidden);
    prompt.set_blocked(false);
    prompt.tick(click + FRAME);
    assert!(matches!(prompt.scene(), Scene::Thanks { .. }));
    prompt.tick(click + FRAME * 2);
    stays_hidden(prompt, click + FRAME * 2);
}

#[test]
fn a_missing_command_opens_the_exact_page_immediately() {
    let (mut prompt, now, saved) = asking(|| Err(io::ErrorKind::NotFound.into()));
    prompt.press_star(now);
    assert!(saved.get());
    assert_eq!(opened(), [URL]);
    stays_hidden(prompt, now);
}

#[test]
fn an_unsuccessful_exit_opens_the_page_on_the_next_frame() {
    let (mut prompt, now, saved) = asking(|| finished(false));
    prompt.press_star(now);
    assert!(saved.get());
    assert!(matches!(prompt.scene(), Scene::Starring { .. }));
    assert!(opened().is_empty());
    prompt.tick(now + FRAME);
    assert_eq!(opened(), [URL]);
    stays_hidden(prompt, now + FRAME);
}

#[test]
fn failure_to_open_a_browser_still_hides_permanently() {
    let now = Instant::now();
    let mut prompt = StarPrompt::with(
        config(),
        5,
        false,
        now,
        || {},
        |_| Err(io::ErrorKind::PermissionDenied.into()),
        |url| {
            browser(url)?;
            Err(io::ErrorKind::NotFound.into())
        },
    );
    prompt.tick(now + IDLE);
    prompt.press_star(now + IDLE);
    assert_eq!(opened(), [URL]);
    stays_hidden(prompt, now + IDLE);
}

/// A live stand-in. Its output pipe stays open for the process's lifetime.
#[test]
fn hold_the_pipe() {
    if std::env::var_os("PLUGIN_KIT_HOLD_PIPE").is_some() {
        println!("READY");
        std::thread::sleep(Duration::from_secs(30));
    }
}

#[test]
fn only_timeout_and_editor_close_end_the_running_command() {
    enum End {
        Timeout,
        Close,
    }
    for end in [End::Timeout, End::Close] {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "hold_the_pipe", "--nocapture"])
            .env("PLUGIN_KIT_HOLD_PIPE", "1")
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut pipe = BufReader::new(child.stdout.take().unwrap());
        assert!(
            (&mut pipe)
                .lines()
                .map_while(Result::ok)
                .any(|line| line.contains("READY"))
        );
        let mut child = Some(child);
        let (mut prompt, now, saved) = asking(move || Ok(child.take().unwrap()));
        prompt.press_star(now);
        assert!(saved.get());
        prompt.set_blocked(true);
        prompt.press_dismiss();
        prompt.tick(now + FRAME);
        prompt.set_blocked(false);
        assert!(matches!(prompt.scene(), Scene::Starring { .. }));
        prompt.press_dismiss();
        let timeout = now + Duration::from_secs(10);
        prompt.tick(timeout - FRAME);
        assert!(matches!(prompt.scene(), Scene::Starring { .. }));
        assert!(opened().is_empty());
        let start = Instant::now();
        match end {
            End::Timeout => {
                prompt.tick(timeout);
                assert_eq!(opened(), [URL]);
                stays_hidden(prompt, timeout);
            }
            End::Close => drop(prompt),
        }
        assert!(opened().is_empty());
        assert_eq!(pipe.read(&mut [0]).unwrap(), 0, "child still writing");
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "child outlived editor"
        );
    }
}
