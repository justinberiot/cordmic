//! What the menu bar item and Settings say in each state. Pure decisions, with
//! no AppKit, so they are tested on any system; the app only draws them.
use crate::config::Saved;
use crate::control::State;

/// How a line of text is coloured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Muted,
    Good,
    Warning,
    Error,
}

/// A row's second line.
pub type Detail = (String, Tone);

fn muted(text: &str) -> Detail {
    (text.to_string(), Tone::Muted)
}

fn error(text: &str) -> Detail {
    (text.to_string(), Tone::Error)
}

/// The menu bar icon's face.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glyph {
    /// Smiling, listening.
    Unmuted,
    /// Smiling, with a slash.
    Muted,
    /// Eyes closed: not set up, or waiting for Discord.
    Asleep,
}

/// What choosing the menu's first item does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Toggle,
    ShowSettings,
    /// The item is disabled.
    Nothing,
}

/// The menu bar item. The first menu item says what it does, which shows the
/// state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Menu {
    pub glyph: Glyph,
    /// The tooltip, and what VoiceOver reads for the icon.
    pub description: &'static str,
    pub title: &'static str,
    pub choice: Choice,
}

pub fn menu(saved: &Saved, state: State) -> Menu {
    let (glyph, description, title, choice) = match (state, saved) {
        (_, Saved::Missing) => (
            Glyph::Asleep,
            "Cordmic is not set up",
            "Set Up Cordmic…",
            Choice::ShowSettings,
        ),
        (State::Connected { muted: true }, _) => (
            Glyph::Muted,
            "Discord microphone muted",
            "Unmute",
            Choice::Toggle,
        ),
        (State::Connected { muted: false }, _) => (
            Glyph::Unmuted,
            "Discord microphone unmuted",
            "Mute",
            Choice::Toggle,
        ),
        // Discord isn't what Cordmic is waiting for.
        (State::Disconnected, Saved::Unusable(_)) => (
            Glyph::Asleep,
            "Cordmic can't use config.toml",
            "Fix Configuration…",
            Choice::ShowSettings,
        ),
        (State::Disconnected, Saved::Ready(_)) => (
            Glyph::Asleep,
            "Discord disconnected",
            "Waiting for Discord",
            Choice::Nothing,
        ),
    };
    Menu {
        glyph,
        description,
        title,
        choice,
    }
}

/// What Cordmic is doing, beside its icon in Settings.
pub fn status(saved: &Saved, state: State) -> (&'static str, Tone) {
    match (saved, state) {
        (Saved::Missing, _) => ("Not set up", Tone::Muted),
        (Saved::Unusable(_), _) => ("Needs attention", Tone::Error),
        (_, State::Connected { muted: true }) => ("Muted", Tone::Error),
        (_, State::Connected { muted: false }) => ("Live", Tone::Good),
        (_, State::Disconnected) => ("Waiting for Discord", Tone::Warning),
    }
}

/// Where authorization stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Setup {
    #[default]
    Idle,
    /// In progress, at this step. The Discord fields stay locked.
    Running(String),
    Failed(String),
    /// Saved; the engine is connecting with the new credentials.
    Authorized,
}

impl Setup {
    pub fn is_running(&self) -> bool {
        matches!(self, Setup::Running(_))
    }
}

pub fn connection(setup: &Setup, saved: &Saved, state: State) -> Detail {
    match (setup, saved, state) {
        (Setup::Running(step), ..) => muted(step),
        (Setup::Failed(why), ..) => error(why),
        (Setup::Authorized, ..) => muted("Authorized. Connecting…"),
        (_, Saved::Missing, _) => muted("Not set up yet: follow the steps below"),
        (_, Saved::Unusable(_), _) => error("config.toml can't be used: see General"),
        (_, _, State::Connected { .. }) => ("● Connected to Discord".to_string(), Tone::Good),
        (_, _, State::Disconnected) => ("● Waiting for Discord".to_string(), Tone::Warning),
    }
}

/// Authorize is the primary action only while it is needed.
pub fn needs_authorizing(saved: &Saved, state: State) -> bool {
    !matches!((saved, state), (Saved::Ready(_), State::Connected { .. }))
}

/// The shortcut row. `problem`: why the last chord was refused, or why the
/// saved shortcut isn't working.
pub fn shortcut(saved: &Saved, listening: bool, problem: Option<&str>) -> Detail {
    match (saved, problem) {
        (Saved::Missing, _) => muted("Available once Cordmic is connected to Discord"),
        (Saved::Unusable(_), _) => muted("Available once config.toml is fixed"),
        (_, Some(why)) => error(why),
        (_, None) if listening => muted("Esc cancels, ⌫ removes it"),
        (_, None) => muted("Click the shortcut to change it"),
    }
}

pub fn dictation(hex_installed: bool) -> Detail {
    muted(if hex_installed {
        "Unmutes when you stop, unless you changed it meanwhile"
    } else {
        "Works with Hex (anoma.ly/hex), which isn't set up on this Mac"
    })
}

/// The login row. `from_app`: this is an installed Cordmic.app.
pub fn login(from_app: bool, on: bool, problem: Option<&str>) -> Detail {
    match problem {
        Some(why) => error(why),
        None if !from_app => muted("Only the installed Cordmic.app can launch at login"),
        None if on => muted("Also restarts Cordmic if it crashes"),
        None => muted("Quit stays quit until you open Cordmic again"),
    }
}

/// The config.toml row: where it is, or what is wrong with it.
pub fn config(saved: &Saved, path: &str) -> Detail {
    match saved {
        Saved::Unusable(why) => error(&format!("Fix it or authorize again. {why}")),
        Saved::Missing | Saved::Ready(_) => muted(path),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    const MUTED: State = State::Connected { muted: true };
    const LIVE: State = State::Connected { muted: false };

    fn ready() -> Saved {
        Saved::Ready(Config {
            client_id: "123".into(),
            shortcut: None,
            mute_while_dictating: false,
        })
    }

    fn broken() -> Saved {
        Saved::Unusable("Line 3 is wrong".into())
    }

    #[test]
    fn the_menu_follows_the_state() {
        let menu = |saved: &Saved, state| {
            let menu = menu(saved, state);
            (menu.glyph, menu.title, menu.choice)
        };
        assert_eq!(
            menu(&ready(), LIVE),
            (Glyph::Unmuted, "Mute", Choice::Toggle)
        );
        assert_eq!(
            menu(&ready(), MUTED),
            (Glyph::Muted, "Unmute", Choice::Toggle)
        );
        assert_eq!(
            menu(&ready(), State::Disconnected),
            (Glyph::Asleep, "Waiting for Discord", Choice::Nothing)
        );
        assert_eq!(
            menu(&Saved::Missing, State::Disconnected),
            (Glyph::Asleep, "Set Up Cordmic…", Choice::ShowSettings)
        );
    }

    #[test]
    fn a_broken_config_is_not_first_run_or_a_missing_discord() {
        let broken = broken();
        let menu = |state| super::menu(&broken, state);
        assert_eq!(menu(State::Disconnected).title, "Fix Configuration…");
        assert_eq!(menu(State::Disconnected).choice, Choice::ShowSettings);
        // Broken while running: muting still works.
        assert_eq!(menu(LIVE).choice, Choice::Toggle);
        assert_eq!(status(&broken, LIVE).0, "Needs attention");
        let (text, tone) = config(&broken, "~/config.toml");
        assert!(text.contains("Line 3 is wrong"));
        assert_eq!(tone, Tone::Error);
        let row = connection(&Setup::Idle, &broken, State::Disconnected);
        assert_eq!(row.1, Tone::Error);
        assert!(needs_authorizing(&broken, LIVE));
    }

    #[test]
    fn authorization_progress_covers_the_connection() {
        let text = |setup| connection(&setup, &ready(), LIVE).0;
        assert_eq!(text(Setup::Running("Approve it".into())), "Approve it");
        assert_eq!(text(Setup::Failed("Timed out.".into())), "Timed out.");
        assert_eq!(text(Setup::Authorized), "Authorized. Connecting…");
        assert_eq!(text(Setup::Idle), "● Connected to Discord");
        assert!(!needs_authorizing(&ready(), MUTED));
        assert!(needs_authorizing(&ready(), State::Disconnected));
    }

    #[test]
    fn rows_put_problems_first() {
        assert_eq!(shortcut(&ready(), true, Some("Taken")), error("Taken"));
        assert_eq!(shortcut(&ready(), true, None).1, Tone::Muted);
        // Without a config there is no shortcut to complain about.
        assert_eq!(
            shortcut(&Saved::Missing, false, Some("Taken")).1,
            Tone::Muted
        );
        assert_eq!(login(true, true, Some("No")), error("No"));
        assert!(login(false, false, None).0.contains("installed"));
    }
}
