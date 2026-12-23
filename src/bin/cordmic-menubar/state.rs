//! What the app knows, and what it does about each input. It reaches the
//! system only through `Services`, so tests and previews run it on a fake.
use crate::tray::{Glyph, Look};
use cordmic::config::{self, Config};
use cordmic::control::{Command, Notice, State as Connection};
use cordmic::shortcut::{self, Chord};
use rune::{SecretInput, Shortcut, TextEdit};
use rune_kit_core::headless::ShortcutRecorderState;

/// Everything outside the UI. Called on the main thread, so slow work
/// (Discord, Keychain, launchctl) runs in the background and reports an `Event`.
pub trait Services {
    fn saved(&self) -> Saved;
    fn login(&self) -> Login;
    fn hex_installed(&self) -> bool;
    /// Make `chord` the global shortcut (None: no shortcut). On failure no
    /// shortcut is registered.
    fn register(&mut self, chord: Option<Chord>) -> Result<(), String>;
    fn save_shortcut(&mut self, spec: Option<String>) -> Result<(), String>;
    fn save_dictation_mute(&mut self, on: bool) -> Result<(), String>;
    fn set_login(&mut self, on: bool);
    /// Without a secret, use the one saved in Keychain.
    fn authorize(&mut self, id: String, secret: Option<String>);
    fn command(&mut self, command: Command);
    fn show_tray(&mut self, look: &Look);
    fn open_window(&mut self);
    fn close_window(&mut self);
    fn reveal_config(&mut self);
}

/// Results of background work.
pub enum Event {
    /// Authorization progress.
    Status(String),
    Failed(String),
    /// Authorization saved the credentials. `first`: Cordmic was not set up
    /// before.
    Authorized {
        first: bool,
    },
    /// Turning "Launch at login" on or off finished.
    LoginItem(Result<(), String>),
}

/// `config.toml` as last read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Saved {
    Missing,
    /// It exists but can't be used.
    Unreadable,
    Ready(Config),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Login {
    /// A development build: launchd would point into `target/`.
    Unavailable,
    Set(bool),
    Changing(bool),
    Failed {
        on: bool,
        why: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    General,
    Discord,
}

/// Where authorization stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Setup {
    Idle,
    /// In progress, at this step. The Discord fields stay locked.
    Running(String),
    Failed(String),
    /// Saved; the engine is connecting with the new credentials.
    Authorized,
    /// First setup finished: say so once.
    Welcome,
}

pub struct App {
    pub tab: Tab,
    pub saved: Saved,
    pub connection: Connection,
    pub setup: Setup,
    pub login: Login,
    pub hex_installed: bool,
    pub recorder: ShortcutRecorderState,
    /// Why the saved shortcut isn't working.
    pub shortcut_error: Option<String>,
    pub dictation_error: Option<String>,
    pub id: TextEdit,
    pub secret: SecretInput,
    services: Box<dyn Services>,
    shown: Option<Look>,
}

impl App {
    pub fn new(services: Box<dyn Services>) -> Self {
        let mut app = App {
            tab: Tab::General,
            saved: services.saved(),
            connection: Connection::Disconnected,
            setup: Setup::Idle,
            login: services.login(),
            hex_installed: services.hex_installed(),
            recorder: ShortcutRecorderState::default(),
            shortcut_error: None,
            dictation_error: None,
            id: TextEdit::new(""),
            secret: SecretInput::empty(),
            services,
            shown: None,
        };
        app.reload();
        app
    }

    /// Runs once the event loop does: before that, shortcuts can't register.
    pub fn start(&mut self) {
        self.apply_saved_shortcut();
        if self.saved == Saved::Missing {
            self.show_settings();
        }
    }

    pub fn config(&self) -> Option<&Config> {
        match &self.saved {
            Saved::Ready(config) => Some(config),
            Saved::Missing | Saved::Unreadable => None,
        }
    }

    fn saved_chord(&self) -> Option<Chord> {
        let spec = self.config()?.shortcut.as_deref()?;
        Chord::parse(spec).ok()
    }

    pub fn busy(&self) -> bool {
        matches!(self.setup, Setup::Running(_))
    }

    /// Authorize is the primary action only while it is needed.
    pub fn needs_authorizing(&self) -> bool {
        self.config().is_none() || self.connection == Connection::Disconnected
    }

    // Read the config and login item again, and reset the controls to them.
    fn reload(&mut self) {
        self.saved = self.services.saved();
        self.login = self.services.login();
        self.hex_installed = self.services.hex_installed();
        self.dictation_error = None;
        if !self.busy() {
            let id = self.config().map(|config| config.client_id.clone());
            self.id = TextEdit::new(id.unwrap_or_default());
            self.secret.clear();
        }
        self.reset_recorder();
    }

    fn reset_recorder(&mut self) {
        let saved = self
            .saved_chord()
            .and_then(|chord| chord.spec().parse::<Shortcut>().ok());
        self.recorder = ShortcutRecorderState::new(saved);
        if self.shortcut_error.is_some() {
            self.recorder.mark_unregistered();
        }
    }

    /// Open on Discord until Cordmic is set up, then on General.
    pub fn show_settings(&mut self) {
        self.stop_recording();
        if !self.busy() {
            self.setup = Setup::Idle;
        }
        self.reload();
        self.tab = if self.config().is_some() && !self.busy() {
            Tab::General
        } else {
            Tab::Discord
        };
        // Focus a field only when it needs typing.
        self.id.focused = self.config().is_none() && !self.busy();
        self.services.open_window();
    }

    pub fn select(&mut self, tab: Tab) {
        self.stop_recording();
        self.tab = tab;
    }

    /// The window closed.
    pub fn closed(&mut self) {
        self.stop_recording();
        self.secret.clear();
        if self.setup == Setup::Welcome {
            self.setup = Setup::Idle;
        }
    }

    pub fn dismiss_welcome(&mut self) {
        self.services.close_window();
    }

    /// The first menu item.
    pub fn menu_action(&mut self) {
        if self.saved == Saved::Missing {
            self.show_settings();
        } else {
            self.toggle_mute();
        }
    }

    pub fn toggle_mute(&mut self) {
        self.services.command(Command::Toggle);
    }

    pub fn notice(&mut self, notice: Notice) {
        match notice {
            Notice::State(state) => {
                self.connection = state;
                // The connection row says how things stand now.
                if matches!(self.setup, Setup::Failed(_) | Setup::Authorized) {
                    self.setup = Setup::Idle;
                }
                self.refresh_tray();
            }
            Notice::ShowSettings => self.show_settings(),
        }
    }

    pub fn event(&mut self, event: Event) {
        match event {
            Event::Status(text) => self.setup = Setup::Running(text),
            Event::Failed(text) => self.setup = Setup::Failed(text),
            Event::Authorized { first } => {
                self.setup = if first {
                    Setup::Welcome
                } else {
                    Setup::Authorized
                };
                self.reload();
                self.services.command(Command::Reconnect);
                self.apply_saved_shortcut();
                if first {
                    self.services.open_window();
                }
            }
            Event::LoginItem(result) => {
                let login = self.services.login();
                self.login = match (result, login) {
                    (Err(why), Login::Set(on)) => Login::Failed { on, why },
                    (_, login) => login,
                };
            }
        }
    }

    // Register the shortcut config.toml names, and show it in the recorder.
    fn apply_saved_shortcut(&mut self) {
        self.register_saved();
        self.reset_recorder();
    }

    fn register_saved(&mut self) {
        let chord = self.saved_chord();
        self.shortcut_error = self.services.register(chord).err();
        if let Some(why) = &self.shortcut_error {
            eprintln!("Shortcut unavailable: {why}");
            // Recording the same keys again must retry them.
            self.recorder.mark_unregistered();
        }
        self.refresh_tray();
    }

    /// The recorder started listening: hold the global shortcut off, so its
    /// keys reach the recorder.
    pub fn recording_started(&mut self) {
        // Registering nothing cannot fail.
        let _ = self.services.register(None);
    }

    /// The recorder stopped without a change.
    pub fn recording_cancelled(&mut self) {
        self.register_saved();
    }

    fn stop_recording(&mut self) {
        if self.recorder.is_recording() {
            self.recorder.cancel();
            self.recording_cancelled();
        }
    }

    /// Register the recorded shortcut (None removes it), then save it. A
    /// refused one is not saved and the recorder keeps listening.
    pub fn propose(&mut self, next: Option<&Shortcut>) -> Result<(), String> {
        let chord = next
            .map(|shortcut| Chord::parse(&shortcut.to_string()))
            .transpose()?;
        self.services.register(chord)?;
        let spec = chord.map(Chord::spec);
        if let Err(why) = self.services.save_shortcut(spec.clone()) {
            self.recording_started();
            return Err(why);
        }
        if let Saved::Ready(config) = &mut self.saved {
            config.shortcut = spec;
        }
        self.shortcut_error = None;
        self.refresh_tray();
        Ok(())
    }

    pub fn toggle_dictation_mute(&mut self) {
        let Saved::Ready(config) = &mut self.saved else {
            return;
        };
        let on = !config.mute_while_dictating;
        match self.services.save_dictation_mute(on) {
            Ok(()) => {
                config.mute_while_dictating = on;
                self.dictation_error = None;
            }
            Err(why) => self.dictation_error = Some(why),
        }
    }

    pub fn toggle_login(&mut self) {
        let on = match self.login {
            Login::Set(on) | Login::Failed { on, .. } => !on,
            Login::Unavailable | Login::Changing(_) => return,
        };
        self.login = Login::Changing(on);
        self.services.set_login(on);
    }

    pub fn reveal_config(&mut self) {
        self.services.reveal_config();
    }

    pub fn authorize(&mut self) {
        if self.busy() {
            return;
        }
        let id = self.id.text.trim().to_owned();
        if let Err(err) = config::validate_id(&id) {
            self.setup = Setup::Failed(err.to_string());
            return;
        }
        let secret = self.secret.expose_secret(|secret| secret.trim().to_owned());
        self.setup = Setup::Running("Connecting to Discord…".into());
        self.services
            .authorize(id, Some(secret).filter(|secret| !secret.is_empty()));
    }

    /// The menu bar item for the current state.
    pub fn look(&self) -> Look {
        let set_up = self.saved != Saved::Missing;
        let (glyph, description) = match self.connection {
            Connection::Connected { muted: true } => (Glyph::Muted, "Discord microphone muted"),
            Connection::Connected { muted: false } => {
                (Glyph::Unmuted, "Discord microphone unmuted")
            }
            Connection::Disconnected if !set_up => (Glyph::Asleep, "Cordmic is not set up"),
            Connection::Disconnected => (Glyph::Asleep, "Discord disconnected"),
        };
        // The action says what it does, which shows the state.
        let (action, enabled) = match self.connection {
            _ if !set_up => ("Set Up Cordmic…", true),
            Connection::Connected { muted: true } => ("Unmute", true),
            Connection::Connected { muted: false } => ("Mute", true),
            Connection::Disconnected => ("Waiting for Discord", false),
        };
        // Only a working shortcut is shown; Settings explains a broken one.
        let shortcut = self.saved_chord().filter(|_| {
            self.shortcut_error.is_none() && matches!(self.connection, Connection::Connected { .. })
        });
        Look {
            glyph,
            description,
            action,
            enabled,
            shortcut,
        }
    }

    fn refresh_tray(&mut self) {
        let look = self.look();
        if self.shown.as_ref() != Some(&look) {
            self.services.show_tray(&look);
            self.shown = Some(look);
        }
    }

    /// What "Cordmic is ready" explains.
    pub fn welcome(&self) -> String {
        let how = match self.saved_chord() {
            Some(chord) if self.shortcut_error.is_none() => {
                format!("Press {} or use the menu bar icon", chord.symbols())
            }
            _ => "Use the menu bar icon".to_string(),
        };
        let login = if self.login == Login::Set(true) {
            "Cordmic starts at login. "
        } else {
            ""
        };
        format!("{how} to mute and unmute Discord. {login}Change the shortcut in Settings.")
    }

    /// The keys the recorder shows: the modifiers held while it listens, else
    /// the saved shortcut's.
    pub fn recorder_keys(&self) -> Vec<String> {
        if self.recorder.is_recording() {
            let held = self.recorder.held_modifiers();
            shortcut::Mods {
                control: held.ctrl,
                option: held.alt,
                shift: held.shift,
                command: held.logo,
            }
            .keys()
        } else {
            self.saved_chord().map(Chord::keys).unwrap_or_default()
        }
    }
}
