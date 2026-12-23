//! Settings on made-up data. `cargo run --bin cordmic-menubar -- --list-scenes`
//! lists the states; `--scene NAME --snap out.png` renders one with no display,
//! on any system. Nothing here reaches config, Keychain, launchd or Discord.
use crate::state::{App, Login, Saved, Services, Setup, Tab};
use crate::tray::Look;
use crate::view;
use cordmic::config::Config;
use cordmic::control::{Command, State as Connection};
use cordmic::shortcut::Chord;
use rune::{AppSpec, Mods, PhysicalInput};
use std::cell::RefCell;
use std::rc::Rc;

/// What the app asked of the system.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Call {
    Register(Option<String>),
    SaveShortcut(Option<String>),
    SetLogin(bool),
    Authorize { id: String, secret: Option<String> },
    Toggle,
    Reconnect,
    OpenWindow,
    CloseWindow,
    RevealConfig,
}

pub struct World {
    pub saved: Saved,
    pub login: Login,
    /// A shortcut another app holds.
    pub taken: Option<&'static str>,
    pub disk_full: bool,
    pub calls: Vec<Call>,
    pub look: Option<Look>,
}

impl World {
    pub fn new(set_up: bool) -> Rc<RefCell<Self>> {
        let config = Config {
            client_id: "123456789012345678".into(),
            shortcut: Some("Ctrl+Alt+M".into()),
            mute_while_dictating: true,
        };
        Rc::new(RefCell::new(World {
            saved: if set_up {
                Saved::Ready(config)
            } else {
                Saved::Missing
            },
            login: Login::Set(set_up),
            taken: None,
            disk_full: false,
            calls: Vec::new(),
            look: None,
        }))
    }
}

pub struct Fake(pub Rc<RefCell<World>>);

impl Fake {
    fn save(&self, change: impl FnOnce(&mut Config)) -> Result<(), String> {
        let mut world = self.0.borrow_mut();
        if world.disk_full {
            return Err("No space left on device".into());
        }
        if let Saved::Ready(config) = &mut world.saved {
            change(config);
        }
        Ok(())
    }

    fn call(&self, call: Call) {
        self.0.borrow_mut().calls.push(call);
    }
}

impl Services for Fake {
    fn saved(&self) -> Saved {
        self.0.borrow().saved.clone()
    }
    fn login(&self) -> Login {
        self.0.borrow().login.clone()
    }
    fn hex_installed(&self) -> bool {
        true
    }
    fn register(&mut self, chord: Option<Chord>) -> Result<(), String> {
        let spec = chord.map(Chord::spec);
        let taken = self.0.borrow().taken;
        let refused = chord.filter(|_| taken.is_some() && spec.as_deref() == taken);
        self.call(Call::Register(spec));
        match refused {
            Some(chord) => Err(format!("{} is already in use.", chord.symbols())),
            None => Ok(()),
        }
    }
    fn save_shortcut(&mut self, spec: Option<String>) -> Result<(), String> {
        self.save(|config| config.shortcut = spec.clone())?;
        self.call(Call::SaveShortcut(spec));
        Ok(())
    }
    fn save_dictation_mute(&mut self, on: bool) -> Result<(), String> {
        self.save(|config| config.mute_while_dictating = on)
    }
    fn set_login(&mut self, on: bool) {
        self.call(Call::SetLogin(on));
    }
    fn authorize(&mut self, id: String, secret: Option<String>) {
        self.call(Call::Authorize { id, secret });
    }
    fn command(&mut self, command: Command) {
        match command {
            Command::Toggle => self.call(Call::Toggle),
            Command::Reconnect => self.call(Call::Reconnect),
            Command::Dictation(_) => {}
        }
    }
    fn show_tray(&mut self, look: &Look) {
        self.0.borrow_mut().look = Some(look.clone());
    }
    fn open_window(&mut self) {
        self.call(Call::OpenWindow);
    }
    fn close_window(&mut self) {
        self.call(Call::CloseWindow);
    }
    fn reveal_config(&mut self) {
        self.call(Call::RevealConfig);
    }
}

fn app(set_up: bool) -> App {
    let mut app = App::new(Box::new(Fake(World::new(set_up))));
    if set_up {
        app.connection = Connection::Connected { muted: false };
    }
    app
}

fn first_run(app: &mut App) {
    *app = self::app(false);
    app.tab = Tab::Discord;
}

#[cfg_attr(test, allow(dead_code))]
pub fn run() {
    let spec = AppSpec::<App> {
        scenes: &[
            ("general", |_| {}),
            ("discord", |app| app.tab = Tab::Discord),
            ("first-run", first_run),
            ("authorizing", |app| {
                first_run(app);
                app.setup = Setup::Running("Approve Cordmic in the Discord window.".into());
            }),
            ("failed", |app| {
                first_run(app);
                app.setup = Setup::Failed("Timed out waiting for approval in Discord.".into());
            }),
            ("waiting", |app| {
                app.tab = Tab::Discord;
                app.connection = Connection::Disconnected;
            }),
            ("muted", |app| {
                app.connection = Connection::Connected { muted: true };
            }),
            ("recording", |app| app.recorder.begin()),
            ("holding", |app| {
                app.recorder.begin();
                let held = Mods {
                    ctrl: true,
                    shift: true,
                    ..Mods::NONE
                };
                app.recorder
                    .step_physical(&PhysicalInput::Modifiers(held), false, true);
            }),
            ("errors", |app| {
                app.shortcut_error = Some("⌃⌥M is already in use by another app.".into());
                app.dictation_error = Some("No space left on device".into());
                app.login = Login::Failed {
                    on: false,
                    why: "launchctl bootstrap failed: 5: Input/output error, and a reason too long to fit"
                        .into(),
                };
            }),
            ("welcome", |app| app.setup = Setup::Welcome),
        ],
        ..AppSpec::new("Cordmic Settings", view::WINDOW, || app(true), view::view)
    };
    view::host(spec).run();
}
