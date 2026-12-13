//! A plug-in may ask for a star on its public repository. The editor owns
//! the prompt and draws its [`Scene`]. No lookup, process or request precedes
//! a press on Star on GitHub.
//!
//! On editor open, pass `opens` and `dismissed` from
//! `plugin_kit_settings::Settings::record_open` to [`StarPrompt::new`].
//! Skip the prompt on `None`. Use [`StarPrompt::with_dismissal_check`] to
//! notice a dismissal in another editor. Both buttons and Escape call the same callback
//! to save `Settings::dismiss_star_prompt`. Keep all of this off the audio thread.
//!
//! By default the fifth open qualifies after 30 seconds of idle time. A press
//! tries the GitHub CLI for up to ten seconds. Success shows thanks for five
//! seconds. Otherwise the browser opens the repository for the user to star.

use std::io;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// The editor supplies its name and opts in with a public repository.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StarConfig {
    pub app_name: &'static str,
    /// Only an HTTPS repository on github.com. Leave this `None` to disable the prompt.
    pub repository: Option<&'static str>,
    pub opens_before_asking: u32,
    pub idle_before_showing: Duration,
    pub thanks_duration: Duration,
    pub cli_timeout: Duration,
}

impl Default for StarConfig {
    fn default() -> Self {
        Self {
            app_name: "",
            repository: None,
            opens_before_asking: 5,
            idle_before_showing: Duration::from_secs(30),
            thanks_duration: Duration::from_secs(5),
            cli_timeout: Duration::from_secs(10),
        }
    }
}

const GITHUB: &str = "https://github.com/";

/// The same validated owner and repository go to the command and the browser.
pub fn repo_slug(url: &str) -> Option<&str> {
    let slug = url.strip_prefix(GITHUB)?.trim_end_matches('/');
    let (owner, repo) = slug.split_once('/')?;
    let valid = |part: &str| {
        !matches!(part, "" | "." | "..")
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    };
    (valid(owner) && valid(repo)).then_some(slug)
}

// Editors launched from Finder may lack Homebrew's bin directory on PATH.
#[cfg(any(target_os = "macos", test))]
const HOMEBREW_GH: &[&str] = &["/opt/homebrew/bin/gh", "/usr/local/bin/gh"];

fn start_star(slug: &str) -> io::Result<Child> {
    #[cfg(target_os = "macos")]
    let fallbacks = HOMEBREW_GH;
    #[cfg(not(target_os = "macos"))]
    let fallbacks = &[];
    try_gh(fallbacks, |program| {
        super::spawn_without_console(&mut star_command(program, slug))
    })
}

fn try_gh<T>(fallbacks: &[&str], mut spawn: impl FnMut(&str) -> io::Result<T>) -> io::Result<T> {
    let mut result = spawn("gh");
    for program in fallbacks {
        if !matches!(&result, Err(e) if e.kind() == io::ErrorKind::NotFound) {
            break;
        }
        result = spawn(program);
    }
    result
}

fn star_command(program: &str, slug: &str) -> Command {
    let mut command = Command::new(program);
    command
        .args(["api", "-X", "PUT"])
        .arg(format!("user/starred/{slug}"))
        .env("GH_HOST", "github.com")
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
}

/// What the editor draws. Only the prompt offers a Star button.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scene {
    Hidden,
    Prompt {
        title: String,
        body: &'static str,
        primary: &'static str,
        secondary: &'static str,
    },
    Starring {
        label: &'static str,
    },
    Thanks {
        title: &'static str,
        body: String,
    },
}

// Only construction can enter Waiting. Once shown, the prompt cannot arm again
// during this editor session, even if saving the dismissal fails.
enum State {
    Hidden,
    Waiting {
        slug: &'static str,
        since: Option<Instant>,
    },
    Prompt(&'static str),
    Starring {
        slug: &'static str,
        child: Child,
        began: Instant,
    },
    Thanks(Instant),
}

type Start<T> = Box<dyn FnMut(&str) -> io::Result<T>>;

/// One editor session. Call [`Self::tick`] each frame, including while hidden.
pub struct StarPrompt {
    config: StarConfig,
    state: State,
    blocked: bool,
    is_dismissed: Option<Box<dyn FnOnce() -> bool>>,
    dismiss: Option<Box<dyn FnOnce()>>,
    star_cli: Start<Child>,
    open_browser: Start<Option<Child>>,
    // As in Update, reap a finished opener but never kill the user's browser.
    opener: Option<Child>,
}

impl std::fmt::Debug for StarPrompt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StarPrompt")
            .field("app_name", &self.config.app_name)
            .field("scene", &self.scene())
            .finish()
    }
}

impl StarPrompt {
    /// Start the idle clock at editor open. Either button calls `dismiss` once,
    /// before starting any command or opening a page.
    pub fn new(
        config: StarConfig,
        opens: u32,
        dismissed: bool,
        now: Instant,
        dismiss: impl FnOnce() + 'static,
    ) -> Self {
        Self::with(
            config,
            opens,
            dismissed,
            now,
            dismiss,
            start_star,
            super::browse,
        )
    }

    /// As [`Self::new`], with a command taking `owner/repo` and a browser
    /// taking the full repository URL. Tests can stand in for both.
    pub fn with(
        config: StarConfig,
        opens: u32,
        dismissed: bool,
        now: Instant,
        dismiss: impl FnOnce() + 'static,
        star_cli: impl FnMut(&str) -> io::Result<Child> + 'static,
        open_browser: impl FnMut(&str) -> io::Result<Option<Child>> + 'static,
    ) -> Self {
        let state = match config.repository.and_then(repo_slug) {
            Some(slug) if !dismissed && opens >= config.opens_before_asking => State::Waiting {
                slug,
                since: Some(now),
            },
            _ => State::Hidden,
        };
        Self {
            config,
            state,
            blocked: false,
            is_dismissed: None,
            dismiss: Some(Box::new(dismiss)),
            star_cli: Box::new(star_cli),
            open_browser: Box::new(open_browser),
            opener: None,
        }
    }

    /// Check once, just before showing. Return true to keep this editor hidden
    /// if another instance has already saved a dismissal.
    #[must_use]
    pub fn with_dismissal_check(mut self, is_dismissed: impl FnOnce() -> bool + 'static) -> Self {
        self.is_dismissed = Some(Box::new(is_dismissed));
        self
    }

    /// Pointer, key or wheel input restarts the wait before the first showing.
    pub fn record_activity(&mut self, now: Instant) {
        if let State::Waiting { since, .. } = &mut self.state {
            *since = Some(now);
        }
    }

    /// Set before ticking while What's New, a drawer or a browser has the editor.
    /// The first unblocked tick starts a fresh idle interval.
    pub fn set_blocked(&mut self, blocked: bool) {
        if self.blocked
            && !blocked
            && let State::Waiting { since, .. } = &mut self.state
        {
            *since = None;
        }
        self.blocked = blocked;
    }

    /// Star on GitHub. A second press while the command runs does nothing.
    pub fn press_star(&mut self, now: Instant) {
        let State::Prompt(slug) = self.state else {
            return;
        };
        if self.blocked {
            return;
        }
        self.save_dismissal();
        match (self.star_cli)(slug) {
            Ok(child) => {
                self.state = State::Starring {
                    slug,
                    child,
                    began: now,
                }
            }
            Err(_) => self.fallback(slug),
        }
    }

    /// Dismiss or Escape only closes a visible prompt or thank-you message.
    pub fn press_dismiss(&mut self) {
        if self.blocked || !matches!(self.state, State::Prompt(_) | State::Thanks(_)) {
            return;
        }
        self.save_dismissal();
        self.hide();
    }

    fn save_dismissal(&mut self) {
        if let Some(dismiss) = self.dismiss.take() {
            dismiss();
        }
    }

    fn hide(&mut self) {
        if let State::Starring { child, .. } = &mut self.state {
            super::end_command(child);
        }
        self.state = State::Hidden;
    }

    fn fallback(&mut self, slug: &str) {
        self.hide();
        self.opener = (self.open_browser)(&format!("{GITHUB}{slug}"))
            .ok()
            .flatten();
    }

    /// Poll without waiting for the command. Only a successful exit earns thanks.
    pub fn tick(&mut self, now: Instant) {
        if let Some(opener) = &mut self.opener
            && !matches!(opener.try_wait(), Ok(None))
        {
            self.opener = None;
        }
        match &mut self.state {
            State::Waiting { slug, since } if !self.blocked => {
                if now.duration_since(*since.get_or_insert(now)) >= self.config.idle_before_showing
                {
                    self.state = if self.is_dismissed.take().is_some_and(|check| check()) {
                        State::Hidden
                    } else {
                        State::Prompt(slug)
                    };
                }
            }
            State::Starring { slug, child, began } => match child.try_wait() {
                Ok(None) if now.duration_since(*began) < self.config.cli_timeout => {}
                Ok(Some(status)) if status.success() => self.state = State::Thanks(now),
                _ => {
                    let slug = *slug;
                    self.fallback(slug);
                }
            },
            State::Thanks(since) if now.duration_since(*since) >= self.config.thanks_duration => {
                self.state = State::Hidden;
            }
            _ => {}
        }
    }

    /// The editor's current view. An overlay hides it without interrupting polling.
    pub fn scene(&self) -> Scene {
        if self.blocked {
            return Scene::Hidden;
        }
        let name = self.config.app_name;
        match self.state {
            State::Hidden | State::Waiting { .. } => Scene::Hidden,
            State::Prompt(_) => Scene::Prompt {
                title: format!("Enjoying {name}?"),
                body: "Give us a star on GitHub to let us know!",
                primary: "Star on GitHub",
                secondary: "Dismiss",
            },
            State::Starring { .. } => Scene::Starring {
                label: "Starring...",
            },
            State::Thanks(_) => Scene::Thanks {
                title: "Thanks for the star!",
                body: format!("It really helps {name} grow."),
            },
        }
    }
}

impl Drop for StarPrompt {
    fn drop(&mut self) {
        self.hide();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_tries_homebrew_in_order_only_for_missing_commands() {
        let candidates = ["gh", "/opt/homebrew/bin/gh", "/usr/local/bin/gh"];
        for available in candidates {
            let mut tried = Vec::new();
            let result = try_gh(HOMEBREW_GH, |program| {
                tried.push(program.to_owned());
                if program == available {
                    Ok(())
                } else {
                    Err(io::ErrorKind::NotFound.into())
                }
            });
            assert!(result.is_ok());
            assert_eq!(tried, &candidates[..tried.len()]);
            assert_eq!(tried.last().expect("attempt"), available);
        }

        for (error, attempts) in [
            (io::ErrorKind::NotFound, 3),
            (io::ErrorKind::PermissionDenied, 1),
        ] {
            let mut tried = Vec::new();
            let result = try_gh(HOMEBREW_GH, |program| {
                tried.push(program.to_owned());
                Err::<(), _>(error.into())
            });
            assert_eq!(result.expect_err("spawn failed").kind(), error);
            assert_eq!(tried, &candidates[..attempts]);
        }
    }

    #[test]
    fn the_command_stars_only_the_named_repository() {
        let command = star_command("gh", "owner/repo");
        assert_eq!(command.get_program(), "gh");
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            ["api", "-X", "PUT", "user/starred/owner/repo"]
        );
    }

    #[test]
    fn a_finished_browser_opener_is_reaped_even_while_hidden() {
        let now = Instant::now();
        let mut prompt = StarPrompt::with(
            StarConfig {
                repository: Some("https://github.com/owner/repo"),
                opens_before_asking: 1,
                idle_before_showing: Duration::ZERO,
                ..StarConfig::default()
            },
            1,
            false,
            now,
            || {},
            |_| Err(io::ErrorKind::NotFound.into()),
            |_| {
                let mut child = Command::new(std::env::current_exe()?)
                    .arg("--help")
                    .stdout(Stdio::null())
                    .spawn()?;
                child.wait()?;
                Ok(Some(child))
            },
        );
        prompt.tick(now);
        prompt.press_star(now);
        assert_eq!(prompt.scene(), Scene::Hidden);
        assert!(prompt.opener.is_some());
        prompt.tick(now);
        assert!(prompt.opener.is_none());
    }
}
