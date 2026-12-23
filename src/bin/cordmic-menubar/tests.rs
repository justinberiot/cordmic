//! Settings and the menu, driven headlessly on the preview's fake system.
use crate::preview::{Call, Fake, World};
use crate::state::{App, Event, Login, Saved, Setup, Tab};
use crate::tray::{self, Glyph};
use crate::view;
use cordmic::control::{Notice, State as Connection};
use cordmic::shortcut::{NEEDS_MODIFIER, UNSUPPORTED_KEY};
use rune::{AppSpec, Env, Key, KeyEvent, Mods, PhysicalInput, PhysicalKeyCode, Runtime};
use std::cell::RefCell;
use std::rc::Rc;

const FRAME: f64 = 1.0 / 60.0;
const CTRL_ALT: Mods = Mods {
    ctrl: true,
    alt: true,
    ..Mods::NONE
};

struct Ui {
    rt: Runtime<App>,
    world: Rc<RefCell<World>>,
}

impl Ui {
    fn new(world: Rc<RefCell<World>>) -> Self {
        let app = App::new(Box::new(Fake(world.clone())));
        let spec = AppSpec::without_init("Cordmic Settings", view::WINDOW, view::view);
        let mut rt = view::host(spec)
            .with_state(app)
            .headless_runtime(view::WINDOW, Env::new(true, 1.0));
        rt.frame(0.0);
        rt.update(|app, _| app.start());
        rt.frame(FRAME);
        Ui { rt, world }
    }

    fn click(&mut self, key: &str) {
        let (x, y) = self.rt.find(key).unwrap_or_else(|| panic!("no {key}"));
        self.rt.pointer_down(x, y);
        self.rt.pointer_up(x, y);
        self.rt.frame(FRAME);
    }

    fn press(&mut self, code: PhysicalKeyCode, key: Key, mods: Mods) {
        for pressed in [true, false] {
            let event = PhysicalInput::Key {
                key: code,
                mods,
                pressed,
                repeat: false,
                text: None,
                consumed_mods: Mods::NONE,
            };
            if pressed {
                let key = key.clone();
                self.rt
                    .physical_key_input(event, KeyEvent { key, mods }, None);
            } else {
                self.rt.physical_input(event);
            }
            self.rt.frame(FRAME);
        }
    }

    fn chord(&mut self, code: PhysicalKeyCode, letter: &str, mods: Mods) {
        self.press(code, Key::Text(letter.into()), mods);
    }

    fn type_text(&mut self, text: &str) {
        let key = Key::Text(text.into());
        self.rt.key(KeyEvent {
            key,
            mods: Mods::NONE,
        });
        self.rt.frame(FRAME);
    }

    fn calls(&self) -> Vec<Call> {
        std::mem::take(&mut self.world.borrow_mut().calls)
    }

    fn saved_shortcut(&self) -> Option<String> {
        match &self.world.borrow().saved {
            Saved::Ready(config) => config.shortcut.clone(),
            _ => None,
        }
    }

    fn event(&mut self, event: Event) {
        self.rt.update(|app, _| app.event(event));
        self.rt.frame(FRAME);
    }

    fn rejection(&self) -> Option<String> {
        use rune_kit_core::headless::ShortcutRejection::{Error, Message};
        self.rt.state.recorder.rejection().map(|why| match why {
            Message(why) => why.clone(),
            Error(_) => UNSUPPORTED_KEY.into(),
        })
    }
}

fn registered(spec: &str) -> Call {
    Call::Register(Some(spec.into()))
}

#[test]
fn starts_quietly_when_set_up() {
    let ui = Ui::new(World::new(true));
    assert_eq!(ui.calls(), [registered("Ctrl+Alt+M")]);
    assert_eq!(ui.rt.state.tab, Tab::General);
}

#[test]
fn records_registers_and_saves_a_shortcut() {
    let mut ui = Ui::new(World::new(true));
    ui.calls();
    ui.click("recorder");
    assert!(ui.rt.state.recorder.is_recording());
    // Held off, so its keys reach the recorder.
    assert_eq!(ui.calls(), [Call::Register(None)]);
    ui.chord(PhysicalKeyCode::KeyK, "k", CTRL_ALT);
    assert_eq!(
        ui.calls(),
        [
            registered("Ctrl+Alt+K"),
            Call::SaveShortcut(Some("Ctrl+Alt+K".into()))
        ]
    );
    assert!(!ui.rt.state.recorder.is_recording());
    assert_eq!(ui.rt.state.recorder_keys(), ["⌃", "⌥", "K"]);
}

#[test]
fn refuses_a_shortcut_with_a_reason_and_keeps_listening() {
    let world = World::new(true);
    world.borrow_mut().taken = Some("Ctrl+Alt+K");
    let mut ui = Ui::new(world);
    ui.click("recorder");
    ui.chord(PhysicalKeyCode::KeyK, "k", Mods::NONE);
    assert_eq!(ui.rejection().as_deref(), Some(NEEDS_MODIFIER));
    ui.press(PhysicalKeyCode::Space, Key::Text(" ".into()), CTRL_ALT);
    assert_eq!(ui.rejection().as_deref(), Some(UNSUPPORTED_KEY));
    ui.chord(PhysicalKeyCode::KeyK, "k", CTRL_ALT);
    assert_eq!(ui.rejection().as_deref(), Some("⌃⌥K is already in use."));
    assert!(ui.rt.state.recorder.is_recording());
    assert_eq!(ui.saved_shortcut().as_deref(), Some("Ctrl+Alt+M"));
}

#[test]
fn a_shortcut_that_cannot_be_saved_is_not_kept() {
    let mut ui = Ui::new(World::new(true));
    ui.click("recorder");
    ui.world.borrow_mut().disk_full = true;
    ui.calls();
    ui.chord(PhysicalKeyCode::KeyK, "k", CTRL_ALT);
    assert_eq!(ui.calls(), [registered("Ctrl+Alt+K"), Call::Register(None)]);
    ui.press(PhysicalKeyCode::Escape, Key::Escape, Mods::NONE);
    assert_eq!(ui.calls(), [registered("Ctrl+Alt+M")]);
}

#[test]
fn every_way_out_of_recording_restores_the_shortcut() {
    let leave: [fn(&mut Ui); 5] = [
        |ui| ui.press(PhysicalKeyCode::Escape, Key::Escape, Mods::NONE),
        // The same shortcut again.
        |ui| ui.chord(PhysicalKeyCode::KeyM, "m", CTRL_ALT),
        |ui| {
            ui.rt.window_focus(false);
            ui.rt.frame(FRAME);
        },
        |ui| ui.click("tab-discord"),
        |ui| {
            ui.rt.request_close();
            ui.rt.frame(FRAME);
        },
    ];
    for (index, leave) in leave.into_iter().enumerate() {
        let mut ui = Ui::new(World::new(true));
        ui.rt.window_focus(true);
        ui.click("recorder");
        ui.calls();
        leave(&mut ui);
        assert!(!ui.rt.state.recorder.is_recording(), "{index}");
        assert_eq!(
            ui.calls().last(),
            Some(&registered("Ctrl+Alt+M")),
            "{index}"
        );
    }
}

#[test]
fn backspace_removes_the_shortcut() {
    let mut ui = Ui::new(World::new(true));
    ui.click("recorder");
    ui.press(PhysicalKeyCode::Backspace, Key::Backspace, Mods::NONE);
    assert_eq!(ui.saved_shortcut(), None);
    assert!(ui.rt.state.recorder_keys().is_empty());
}

#[test]
fn a_taken_shortcut_is_explained_and_can_be_retried() {
    let world = World::new(true);
    world.borrow_mut().taken = Some("Ctrl+Alt+M");
    let mut ui = Ui::new(world);
    assert!(ui.rt.state.shortcut_error.is_some());
    ui.rt
        .update(|app, _| app.notice(Notice::State(Connection::Connected { muted: false })));
    assert_eq!(ui.rt.state.look().shortcut, None);
    ui.world.borrow_mut().taken = None;
    ui.click("recorder");
    ui.chord(PhysicalKeyCode::KeyM, "m", CTRL_ALT);
    assert_eq!(ui.rt.state.shortcut_error, None);
    assert!(ui.rt.state.look().shortcut.is_some());
}

#[test]
fn switches_apply_at_once_and_show_failures() {
    let mut ui = Ui::new(World::new(true));
    ui.calls();
    ui.click("dictation-switch");
    let on = |ui: &Ui| {
        ui.rt
            .state
            .config()
            .is_some_and(|config| config.mute_while_dictating)
    };
    assert!(!on(&ui));
    ui.world.borrow_mut().disk_full = true;
    ui.click("dictation-switch");
    assert!(!on(&ui));
    assert!(ui.rt.state.dictation_error.is_some());

    ui.click("login-switch");
    // Locked while launchctl runs.
    ui.click("login-switch");
    assert_eq!(ui.calls(), [Call::SetLogin(false)]);
    ui.event(Event::LoginItem(Err("launchctl failed".into())));
    let failed = Login::Failed {
        on: true,
        why: "launchctl failed".into(),
    };
    assert_eq!(ui.rt.state.login, failed);
}

#[test]
fn first_run_authorizes_then_welcomes() {
    let mut ui = Ui::new(World::new(false));
    assert!(ui.calls().contains(&Call::OpenWindow));
    assert_eq!(ui.rt.state.tab, Tab::Discord);
    ui.click("authorize");
    assert!(matches!(ui.rt.state.setup, Setup::Failed(_)));
    ui.click("client-id");
    ui.type_text("123456789012345678");
    ui.click("client-secret");
    ui.type_text("hunter2");
    // The secret reaches neither the screen's text nor VoiceOver.
    assert!(!ui.rt.accessibility_json().to_string().contains("hunter2"));
    ui.calls();
    ui.click("authorize");
    // Locked while it runs.
    ui.click("authorize");
    let authorize = Call::Authorize {
        id: "123456789012345678".into(),
        secret: Some("hunter2".into()),
    };
    assert_eq!(ui.calls(), [authorize]);

    let done = World::new(true).borrow().saved.clone();
    ui.world.borrow_mut().saved = done;
    ui.event(Event::Authorized { first: true });
    assert_eq!(
        ui.calls(),
        [Call::Reconnect, registered("Ctrl+Alt+M"), Call::OpenWindow]
    );
    assert!(ui.rt.state.secret.is_empty());
    // The engine connecting must not skip the welcome.
    ui.rt
        .update(|app, _| app.notice(Notice::State(Connection::Connected { muted: false })));
    ui.rt.frame(FRAME);
    ui.click("done");
    assert_eq!(ui.calls(), [Call::CloseWindow]);
    // Settings… in the menu leaves the welcome.
    ui.rt.update(|app, _| app.show_settings());
    assert_eq!(ui.rt.state.setup, Setup::Idle);
}

#[test]
fn authorizing_again_reuses_the_saved_secret() {
    let mut ui = Ui::new(World::new(true));
    ui.click("tab-discord");
    ui.calls();
    ui.click("authorize");
    let authorize = Call::Authorize {
        id: "123456789012345678".into(),
        secret: None,
    };
    assert_eq!(ui.calls(), [authorize]);
    ui.event(Event::Failed("Timed out.".into()));
    assert_eq!(ui.rt.state.setup, Setup::Failed("Timed out.".into()));
}

#[test]
fn the_menu_follows_the_state() {
    let mut ui = Ui::new(World::new(true));
    let look = |ui: &Ui| ui.world.borrow().look.clone().unwrap();
    assert_eq!(
        (look(&ui).action, look(&ui).enabled, look(&ui).glyph),
        ("Waiting for Discord", false, Glyph::Asleep)
    );
    for (muted, action, glyph) in [
        (false, "Mute", Glyph::Unmuted),
        (true, "Unmute", Glyph::Muted),
    ] {
        ui.rt
            .update(|app, _| app.notice(Notice::State(Connection::Connected { muted })));
        let look = look(&ui);
        assert_eq!(
            (look.action, look.enabled, look.glyph),
            (action, true, glyph)
        );
        assert_eq!(look.shortcut.unwrap().symbols(), "⌃⌥M");
        let menu = look.menu();
        assert!(menu[0].key_equivalent_shortcut().is_some());
        assert!(menu[2].key_equivalent_shortcut().is_some());
    }
    ui.calls();
    ui.rt.update(|app, _| app.menu_action());
    assert_eq!(ui.calls(), [Call::Toggle]);

    let mut ui = Ui::new(World::new(false));
    assert_eq!(look(&ui).action, "Set Up Cordmic…");
    ui.calls();
    ui.rt.update(|app, _| app.menu_action());
    assert_eq!(ui.calls(), [Call::OpenWindow]);
}

#[test]
fn an_unusable_config_is_not_first_run() {
    let world = World::new(true);
    world.borrow_mut().saved = Saved::Unreadable;
    let ui = Ui::new(world);
    assert_eq!(ui.calls(), [Call::Register(None)]);
    assert_eq!(ui.rt.state.look().action, "Waiting for Discord");
}

#[test]
fn draws_a_different_icon_for_each_state() {
    let alpha = |glyph, x: usize, y: usize| {
        let (width, height, rgba) = tray::pixels(glyph, 2).unwrap();
        assert_eq!((width, height), (36, 36));
        rgba[(y * 36 + x) * 4 + 3]
    };
    // Head, an eye cut out of it, and the corner.
    assert!(alpha(Glyph::Unmuted, 18, 5) > 200);
    assert!(alpha(Glyph::Unmuted, 15, 11) < 60);
    assert_eq!(alpha(Glyph::Unmuted, 0, 0), 0);
    // The end of the slash.
    assert!(alpha(Glyph::Muted, 28, 30) > 150);
    assert!(alpha(Glyph::Unmuted, 28, 30) < 60);
    for glyph in [Glyph::Unmuted, Glyph::Muted, Glyph::Asleep] {
        assert!(tray::icon(glyph).is_ok());
    }
}

#[test]
fn a_long_error_stays_inside_its_row() {
    let mut ui = Ui::new(World::new(true));
    let before = ui.rt.find("login-switch");
    ui.event(Event::LoginItem(Err("launchctl failed ".repeat(20))));
    assert_eq!(ui.rt.find("login-switch"), before);
}

#[test]
fn held_modifiers_show_as_keys_while_listening() {
    let mut ui = Ui::new(World::new(true));
    ui.click("recorder");
    assert!(ui.rt.find("key-esc").is_some());
    ui.rt.physical_input(PhysicalInput::Modifiers(CTRL_ALT));
    ui.rt.frame(FRAME);
    assert!(ui.rt.find("key-⌃").is_some() && ui.rt.find("key-⌥").is_some());
    ui.rt.physical_input(PhysicalInput::Modifiers(Mods::NONE));
    ui.rt.frame(FRAME);
    assert!(ui.rt.find("key-esc").is_some());
}

#[test]
fn the_tab_highlight_stretches_on_its_way() {
    let highlight = |ui: &Ui| ui.rt.presented("highlight").unwrap().0;
    let mut ui = Ui::new(World::new(true));
    let from = highlight(&ui);
    ui.click("tab-discord");
    for _ in 0..4 {
        ui.rt.frame(FRAME);
    }
    let between = highlight(&ui);
    for _ in 0..60 {
        ui.rt.frame(FRAME);
    }
    let to = highlight(&ui);
    assert!(from[1] < between[1] && between[1] < to[1]);
    assert!(between[3] > from[3] + 1.0, "{between:?}");
    assert!((to[3] - from[3]).abs() < 0.01);
}

#[test]
fn reduce_motion_moves_the_highlight_at_once() {
    let mut ui = Ui::new(World::new(true));
    ui.rt.set_system_reduced_motion(true);
    ui.rt.frame(FRAME);
    ui.click("tab-discord");
    let now = ui.rt.presented("highlight").unwrap().0;
    for _ in 0..60 {
        ui.rt.frame(FRAME);
    }
    assert_eq!(now, ui.rt.presented("highlight").unwrap().0);
}

#[test]
fn the_sidebar_says_what_cordmic_is_doing() {
    let mut ui = Ui::new(World::new(true));
    for (state, status) in [
        (Connection::Disconnected, "Waiting for Discord"),
        (Connection::Connected { muted: false }, "Live"),
        (Connection::Connected { muted: true }, "Muted"),
    ] {
        ui.rt.update(|app, _| app.notice(Notice::State(state)));
        ui.rt.frame(FRAME);
        assert!(ui.rt.find_by_role("status", status).is_ok(), "{status}");
    }
}

// Rune can panic painting an element that left mid-animation, so interrupt
// every animation with every kind of change.
#[test]
fn survives_changes_at_any_moment() {
    const KEYS: [&str; 9] = [
        "tab-general",
        "tab-discord",
        "recorder",
        "dictation-switch",
        "login-switch",
        "authorize",
        "copy-url",
        "client-id",
        "done",
    ];
    for seed in 1..=6_u64 {
        let mut ui = Ui::new(World::new(seed % 3 != 0));
        let mut random = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let mut next = |below: u64| {
            random ^= random << 13;
            random ^= random >> 7;
            random ^= random << 17;
            random % below
        };
        for step in 0..120 {
            let state = match next(3) {
                0 => Connection::Disconnected,
                muted => Connection::Connected { muted: muted == 1 },
            };
            let event = match next(5) {
                0 => Event::Status(format!("Step {step}")),
                1 => Event::Failed(format!("Failed {step}")),
                2 => Event::Authorized { first: false },
                3 => Event::Authorized { first: true },
                _ => Event::LoginItem(Err(format!("No {step}"))),
            };
            match next(6) {
                0 => ui.rt.update(|app, tx| {
                    tx.animated();
                    app.notice(Notice::State(state));
                }),
                1 => ui.rt.update(|app, tx| {
                    tx.animated();
                    app.event(event);
                }),
                2 => ui.rt.update(|app, _| app.show_settings()),
                3 => {
                    let held = Mods {
                        ctrl: next(2) == 0,
                        alt: next(2) == 0,
                        ..Mods::NONE
                    };
                    ui.rt.physical_input(PhysicalInput::Modifiers(held));
                }
                _ => {
                    let key = KEYS[next(KEYS.len() as u64) as usize];
                    if ui.rt.find(key).is_some() {
                        ui.click(key);
                    }
                }
            }
            for _ in 0..next(5) {
                ui.rt.frame(FRAME);
            }
        }
    }
}
