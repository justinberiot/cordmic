//! Cordmic on macOS. The main thread runs Rune: the menu bar item, Settings
//! and the global shortcut. The "discord" thread runs the engine and the
//! control socket; other threads forward its notices, follow Hex, and watch
//! for upgrades. They reach the UI only through `AppHandle::update`.
use crate::state::{App, Event, Login, Saved, Services};
use crate::tray::{self, Look};
use crate::view;
use cordmic::control::{self, Command, Notice};
use cordmic::shortcut::Chord;
use cordmic::{auth, config, launch, setup, upgrade};
use rune::{AppHandle, AppSpec, Shortcut, ShortcutError, ShortcutId, Tray, TrayEvent, TraySpec};
use std::error::Error;
use std::process;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

type Handle = AppHandle<App>;

struct Mac {
    handle: Handle,
    commands: Sender<Command>,
    mute_while_dictating: Arc<AtomicBool>,
    shortcut: Option<ShortcutId>,
    // None until the first `show_tray`, and if macOS refuses the item.
    tray: Option<Tray>,
}

impl Services for Mac {
    fn saved(&self) -> Saved {
        match config::load() {
            Ok(config) => Saved::Ready(config),
            Err(_) if config::path().is_ok_and(|path| path.exists()) => Saved::Unreadable,
            Err(_) => Saved::Missing,
        }
    }

    fn login(&self) -> Login {
        if launch::running_from_app() {
            Login::Set(launch::starts_at_login())
        } else {
            Login::Unavailable
        }
    }

    fn hex_installed(&self) -> bool {
        std::env::var_os("HOME").is_some_and(|home| {
            std::path::Path::new(&home)
                .join("Library/Application Support/hex")
                .is_dir()
        })
    }

    fn register(&mut self, chord: Option<Chord>) -> Result<(), String> {
        if let Some(id) = self.shortcut.take()
            && let Err(err) = self.handle.unregister_shortcut(id)
        {
            eprintln!("Could not release the previous shortcut: {err}");
        }
        let Some(chord) = chord else {
            return Ok(());
        };
        let shortcut: Shortcut = chord
            .spec()
            .parse()
            .map_err(|err: ShortcutError| err.to_string())?;
        let owner = self.handle.shortcut_owner(&shortcut);
        let id = self
            .handle
            .register_shortcut(shortcut, |app: &mut App, tx| {
                app.toggle_mute();
                tx.live_only();
            })
            .map_err(|err| match err {
                ShortcutError::Conflict => format!(
                    "{} is already in use by {}.",
                    chord.symbols(),
                    owner.as_deref().unwrap_or("another app")
                ),
                err => format!("{} can't be registered: {err}.", chord.symbols()),
            })?;
        self.shortcut = Some(id);
        Ok(())
    }

    fn save_shortcut(&mut self, spec: Option<String>) -> Result<(), String> {
        config::set_shortcut(spec).map_err(|err| err.to_string())
    }

    fn save_dictation_mute(&mut self, on: bool) -> Result<(), String> {
        config::set_mute_while_dictating(on).map_err(|err| err.to_string())?;
        self.mute_while_dictating.store(on, Ordering::Relaxed);
        Ok(())
    }

    fn set_login(&mut self, on: bool) {
        // launchctl can take a moment.
        let handle = self.handle.clone();
        thread::spawn(move || {
            let result = if on {
                launch::install()
            } else {
                launch::stop_starting_at_login()
            };
            let result = result.map_err(|err| err.to_string());
            deliver(&handle, Event::LoginItem(result));
        });
    }

    fn authorize(&mut self, id: String, secret: Option<String>) {
        let handle = self.handle.clone();
        thread::spawn(move || {
            let event = match authorize(&id, secret, &handle) {
                Ok(first) => Event::Authorized { first },
                Err(err) => Event::Failed(sentence(&err.to_string())),
            };
            deliver(&handle, event);
        });
    }

    fn command(&mut self, command: Command) {
        // The engine ends only with the process.
        let _ = self.commands.send(command);
    }

    fn show_tray(&mut self, look: &Look) {
        let icon = match tray::icon(look.glyph) {
            Ok(icon) => icon,
            Err(err) => {
                eprintln!("Could not draw the menu bar icon: {err}");
                return;
            }
        };
        if let Some(tray) = &self.tray {
            if let Err(err) = tray.set_icon(icon) {
                eprintln!("Could not change the menu bar icon: {err}");
            }
            tray.set_tooltip(look.description);
            tray.set_menu(look.menu());
        } else {
            let spec = TraySpec::new("local.cordmic", "Cordmic", icon)
                .tooltip(look.description)
                .menu(look.menu())
                .menu_on_primary_click(true);
            let handle = self.handle.clone();
            match Tray::new(spec, move |event| tray_event(&handle, event)) {
                Ok(tray) => self.tray = Some(tray),
                Err(err) => eprintln!("Could not add the menu bar item: {err}"),
            }
        }
        if let Some(tray) = &self.tray {
            tray.set_accessibility_label(look.description);
        }
    }

    fn open_window(&mut self) {
        self.handle.open();
    }

    fn close_window(&mut self) {
        self.handle.close();
    }

    fn reveal_config(&mut self) {
        let Ok(path) = config::path() else {
            return;
        };
        thread::spawn(move || {
            let shown = process::Command::new("/usr/bin/open")
                .arg("-R")
                .arg(&path)
                .status();
            if !shown.is_ok_and(|status| status.success()) {
                eprintln!("Could not show {} in Finder", path.display());
            }
        });
    }
}

// Nothing in the window caused these, so ask for their motion.
fn deliver(handle: &Handle, event: Event) {
    handle.update(move |app, tx| {
        tx.animated();
        app.event(event);
    });
}

fn tray_event(handle: &Handle, event: TrayEvent) {
    let TrayEvent::Menu(id) = event else {
        return;
    };
    match id.as_str() {
        tray::ACTION => handle.update(|app, _| app.menu_action()),
        tray::SETTINGS => handle.update(|app, _| app.show_settings()),
        tray::QUIT => handle.quit(),
        _ => {}
    }
}

// Returns whether this was the first setup.
fn authorize(id: &str, secret: Option<String>, handle: &Handle) -> Result<bool, Box<dyn Error>> {
    let status = |text: &str| {
        deliver(handle, Event::Status(text.into()));
    };
    let first = config::load().is_err();
    // Read Keychain here, off the main thread: it can block on a prompt.
    let secret = match secret {
        Some(secret) => secret,
        None => auth::load_secret(id)
            .map_err(|_| "enter the Client Secret: none is saved for this Application ID")?,
    };
    setup::wait_for_discord(|| status("Waiting for Discord Desktop to start…"));
    let mut session = setup::connect_as(id)?;
    status("Approve Cordmic in the Discord window.");
    setup::authorize(&mut session, id, &secret)?;
    drop(session);
    // First setup turns on starting at login. Development builds would leave
    // launchd pointing into target/.
    if first && launch::running_from_app() {
        launch::install()?;
    }
    Ok(first)
}

fn sentence(text: &str) -> String {
    let mut chars = text.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let text: String = first.to_uppercase().chain(chars).collect();
    if text.ends_with('.') {
        text
    } else {
        text + "."
    }
}

fn forward_notices(notices: Receiver<Notice>, handle: Handle) {
    thread::spawn(move || {
        for notice in notices {
            handle.update(move |app, tx| {
                // Nothing in the window caused this, so ask for its motion.
                tx.animated();
                app.notice(notice);
            });
        }
    });
}

// Follow Hex's state and tell the Discord thread when dictation starts and
// stops, while the setting is on.
fn watch_dictation(enabled: Arc<AtomicBool>, commands: Sender<Command>) {
    let Some(mut hex) = cordmic::dictation::HexLog::new() else {
        return;
    };
    thread::spawn(move || {
        let mut reported = false;
        loop {
            let on = enabled.load(Ordering::Relaxed);
            if on {
                hex.poll();
            }
            let dictating = on && hex.dictating();
            if dictating != reported {
                reported = dictating;
                if commands.send(Command::Dictation(dictating)).is_err() {
                    return;
                }
            }
            thread::sleep(Duration::from_millis(100));
        }
    });
}

// Re-execute on the new build after an upgrade replaces this executable.
fn watch_for_upgrade() {
    let Ok(mut watcher) = upgrade::Watcher::current() else {
        return;
    };
    thread::spawn(move || {
        loop {
            thread::sleep(upgrade::CHECK_INTERVAL);
            if watcher.replaced(Instant::now()) {
                eprintln!("A new Cordmic build was installed; restarting.");
                let err = watcher.exec();
                eprintln!("Could not restart on the new build: {err}");
                return;
            }
        }
    });
}

fn fail(err: impl std::fmt::Display) -> ! {
    eprintln!("Error: {err}");
    process::exit(1);
}

pub fn run() {
    // One Cordmic per user. Opening it again shows the running one's Settings,
    // the way a Mac app comes forward when reopened.
    let server = match control::bind() {
        Ok(Some(server)) => server,
        Ok(None) => {
            if control::client(control::Action::Settings).is_err() {
                eprintln!("Cordmic is already running.");
            }
            return;
        }
        Err(err) => fail(err),
    };
    let (notice_sender, notices) = mpsc::channel();
    let (commands, command_receiver) = mpsc::channel();
    let spawned = thread::Builder::new()
        .name("discord".into())
        .spawn(move || {
            let connect = setup::connect_saved;
            if let Err(err) = control::serve(server, connect, command_receiver, notice_sender) {
                fail(err);
            }
        });
    if let Err(err) = spawned {
        fail(format!("could not start the Discord thread: {err}"));
    }
    let mute_while_dictating = Arc::new(AtomicBool::new(
        config::load().is_ok_and(|config| config.mute_while_dictating),
    ));
    watch_dictation(mute_while_dictating.clone(), commands.clone());
    watch_for_upgrade();

    let spec = AppSpec::without_init("Cordmic Settings", view::WINDOW, view::view);
    let app = view::host(spec)
        // Rune must not read flags from Cordmic's command line.
        .args(std::iter::empty())
        .accessory()
        .windowless()
        .release_gpu_when_closed()
        // ⌘W, and Edit for the text fields.
        .standard_menus()
        // Opening Cordmic.app while it runs (Finder, Spotlight).
        .on_reopen(|app, _, _| {
            app.show_settings();
            true
        });
    let handle = app.handle();
    let services = Mac {
        handle: handle.clone(),
        commands,
        mute_while_dictating,
        shortcut: None,
        tray: None,
    };
    // Queued first, so it runs before any notice.
    handle.update(|app, _| app.start());
    forward_notices(notices, handle);
    app.init(move || App::new(Box::new(services))).run();
}
