//! The Settings window (⌘,): the Discord application, the shortcut and
//! starting at login. It doubles as first-run setup. Changes apply at once,
//! with no Save button: the shortcut is registered and saved when recorded,
//! the login item changes when toggled, and Authorize saves the credentials.
//!
//! The window only draws and reads controls. The app delegate owns the
//! shortcut recorder and the hotkey; background threads do the slow work
//! (Discord, Keychain, launchctl) and report back through `Event`.
use cordmic::control::State;
use cordmic::{config, launch};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{MainThreadOnly, sel};
use objc2_app_kit::{
    NSApplication, NSBackingStoreType, NSButton, NSColor, NSControlStateValueOff,
    NSControlStateValueOn, NSFont, NSPasteboard, NSResponder, NSSecureTextField, NSTextField,
    NSView, NSWindow, NSWindowStyleMask,
};
use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSSize, NSString, ns_string};
use std::error::Error;
use std::sync::mpsc::Sender;
use std::thread;

pub const PORTAL_URL: &str = "https://discord.com/developers/applications";

/// Results of background work, for the main thread.
pub enum Event {
    /// Authorization progress.
    Status(String),
    Failed(String),
    /// Authorization saved the credentials. `first`: Cordmic was not set up
    /// before, so it now starts at login (unless this is a development build).
    Authorized {
        first: bool,
    },
    /// Turning "Start at login" on or off finished.
    LoginItem(Result<(), String>),
}

#[derive(Debug)]
pub struct SettingsWindow {
    window: Retained<NSWindow>,
    id_field: Retained<NSTextField>,
    secret_field: Retained<NSSecureTextField>,
    status: Retained<NSTextField>,
    authorize: Retained<NSButton>,
    recorder: Retained<NSButton>,
    recorder_hint: Retained<NSTextField>,
    login: Retained<NSButton>,
    login_note: Retained<NSTextField>,
    // Authorization is running: the Discord fields stay locked.
    busy: std::cell::Cell<bool>,
}

const WIDTH: f64 = 540.0;
const HEIGHT: f64 = 548.0;
const RAIL: f64 = 24.0;
const FIELD_X: f64 = 150.0;
const CONTROL_END: f64 = WIDTH - RAIL;
const HINT: &str = "Click, then press the new keys. Esc cancels; ⌫ removes the shortcut.";

// Frames measured from the window's top-left; AppKit's origin is bottom-left.
fn at(x: f64, top: f64, width: f64, height: f64) -> NSRect {
    NSRect::new(
        NSPoint::new(x, HEIGHT - top - height),
        NSSize::new(width, height),
    )
}

fn label(mtm: MainThreadMarker, text: &str, frame: NSRect) -> Retained<NSTextField> {
    let label = NSTextField::wrappingLabelWithString(&NSString::from_str(text), mtm);
    label.setFrame(frame);
    label
}

fn muted(mtm: MainThreadMarker, text: &str, frame: NSRect) -> Retained<NSTextField> {
    let label = label(mtm, text, frame);
    label.setFont(Some(&NSFont::systemFontOfSize(11.0)));
    label.setTextColor(Some(&NSColor::secondaryLabelColor()));
    label
}

fn heading(mtm: MainThreadMarker, text: &str, top: f64) -> Retained<NSTextField> {
    let heading = NSTextField::labelWithString(&NSString::from_str(text), mtm);
    heading.setFrame(at(RAIL, top, WIDTH - 2.0 * RAIL, 18.0));
    heading.setFont(Some(&NSFont::boldSystemFontOfSize(13.0)));
    heading
}

fn button(
    mtm: MainThreadMarker,
    title: &str,
    target: &AnyObject,
    action: Sel,
    frame: NSRect,
) -> Retained<NSButton> {
    // SAFETY: `target` is the app delegate, which outlives the window and
    // implements every action passed here.
    let button = unsafe {
        NSButton::buttonWithTitle_target_action(
            &NSString::from_str(title),
            Some(target),
            Some(action),
            mtm,
        )
    };
    button.setFrame(frame);
    button
}

fn set_text(field: &NSTextField, text: &str, error: bool) {
    field.setStringValue(&NSString::from_str(text));
    let color = if error {
        NSColor::systemRedColor()
    } else {
        NSColor::secondaryLabelColor()
    };
    field.setTextColor(Some(&color));
}

impl SettingsWindow {
    /// Build the window. Its controls send `openPortal:`, `copyRedirect:`,
    /// `authorize:`, `recordShortcut:`, `toggleLogin:` and `showConfig:` to
    /// `target`.
    pub fn new(mtm: MainThreadMarker, target: &AnyObject) -> Self {
        // SAFETY: a fresh allocation, initialised once with valid constants.
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(WIDTH, HEIGHT)),
                NSWindowStyleMask::Titled | NSWindowStyleMask::Closable,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        // SAFETY: the Rust handle owns the window, so closing must only hide it;
        // with `true`, AppKit would release it a second time on close.
        unsafe { window.setReleasedWhenClosed(false) };
        window.setTitle(ns_string!("Cordmic Settings"));
        let content = window.contentView().unwrap_or_else(|| {
            let view = NSView::new(mtm);
            window.setContentView(Some(&view));
            view
        });
        let add = |view: &NSView| content.addSubview(view);
        let text_width = WIDTH - 2.0 * RAIL;

        // Discord
        add(&heading(mtm, "Discord", 20.0));
        add(&label(
            mtm,
            "Cordmic connects through a Discord application of your own: Discord lets only \
             an application's owner and testers control voice settings.",
            at(RAIL, 44.0, text_width, 34.0),
        ));
        add(&muted(
            mtm,
            &format!(
                "Create an application, add {} under OAuth2 › Redirects, then paste its \
                 Application ID and Client Secret here.",
                config::REDIRECT_URI
            ),
            at(RAIL, 84.0, text_width, 30.0),
        ));
        add(&button(
            mtm,
            "Open Developer Portal",
            target,
            sel!(openPortal:),
            at(RAIL - 6.0, 120.0, 200.0, 28.0),
        ));
        add(&button(
            mtm,
            "Copy Redirect URL",
            target,
            sel!(copyRedirect:),
            at(RAIL + 198.0, 120.0, 170.0, 28.0),
        ));

        let field_width = CONTROL_END - FIELD_X;
        let id_label = NSTextField::labelWithString(ns_string!("Application ID"), mtm);
        id_label.setFrame(at(RAIL, 166.0, 120.0, 20.0));
        add(&id_label);
        let id_field = NSTextField::new(mtm);
        id_field.setFrame(at(FIELD_X, 163.0, field_width, 24.0));
        id_field.setPlaceholderString(Some(ns_string!("123456789012345678")));
        add(&id_field);

        let secret_label = NSTextField::labelWithString(ns_string!("Client Secret"), mtm);
        secret_label.setFrame(at(RAIL, 200.0, 120.0, 20.0));
        add(&secret_label);
        let secret_field = NSSecureTextField::new(mtm);
        secret_field.setFrame(at(FIELD_X, 197.0, field_width, 24.0));
        add(&secret_field);

        let status = muted(mtm, "", at(RAIL, 236.0, 350.0, 34.0));
        add(&status);
        let authorize = button(
            mtm,
            "Authorize",
            target,
            sel!(authorize:),
            at(CONTROL_END - 124.0, 234.0, 130.0, 28.0),
        );
        // The one primary action: Return in the Discord fields.
        authorize.setKeyEquivalent(ns_string!("\r"));
        add(&authorize);

        // Shortcut
        add(&heading(mtm, "Shortcut", 296.0));
        let toggle_label = NSTextField::labelWithString(ns_string!("Toggle mute"), mtm);
        toggle_label.setFrame(at(RAIL, 325.0, 200.0, 20.0));
        add(&toggle_label);
        let recorder = button(
            mtm,
            "Record Shortcut",
            target,
            sel!(recordShortcut:),
            at(CONTROL_END - 214.0, 320.0, 220.0, 28.0),
        );
        add(&recorder);
        let recorder_hint = muted(mtm, HINT, at(RAIL, 354.0, text_width, 30.0));
        add(&recorder_hint);

        // General
        add(&heading(mtm, "General", 404.0));
        // SAFETY: as for `button`: the delegate implements toggleLogin:.
        let login = unsafe {
            NSButton::checkboxWithTitle_target_action(
                ns_string!("Start Cordmic at login"),
                Some(target),
                Some(sel!(toggleLogin:)),
                mtm,
            )
        };
        login.setFrame(at(RAIL - 2.0, 430.0, 300.0, 20.0));
        add(&login);
        let login_note = muted(mtm, "", at(RAIL + 20.0, 452.0, text_width - 20.0, 30.0));
        add(&login_note);

        let config_label = NSTextField::labelWithString(ns_string!("Config file"), mtm);
        config_label.setFrame(at(RAIL, 497.0, 100.0, 20.0));
        add(&config_label);
        let path = config::path()
            .map(|path| {
                let path = path.display().to_string();
                match std::env::var("HOME") {
                    Ok(home) if path.starts_with(&home) => path.replacen(&home, "~", 1),
                    _ => path,
                }
            })
            .unwrap_or_default();
        add(&muted(mtm, &path, at(FIELD_X - 30.0, 499.0, 250.0, 18.0)));
        add(&button(
            mtm,
            "Show in Finder",
            target,
            sel!(showConfig:),
            at(CONTROL_END - 124.0, 492.0, 130.0, 28.0),
        ));

        window.setAutorecalculatesKeyViewLoop(true);
        let this = Self {
            window,
            id_field,
            secret_field,
            status,
            authorize,
            recorder,
            recorder_hint,
            login,
            login_note,
            busy: std::cell::Cell::new(false),
        };
        this.reload();
        this
    }

    /// Refresh the controls from the saved config and login item.
    pub fn reload(&self) {
        let configured = config::load().ok();
        if let Some(ref existing) = configured {
            self.id_field
                .setStringValue(&NSString::from_str(&existing.client_id));
            // The saved secret is never shown; say that it exists instead.
            self.secret_field.setPlaceholderString(Some(ns_string!(
                "Saved in Keychain; leave empty to keep it"
            )));
        }
        self.secret_field.setStringValue(ns_string!(""));
        self.recorder.setEnabled(configured.is_some());
        if configured.is_none() {
            set_text(
                &self.recorder_hint,
                "Available once Cordmic is authorized.",
                false,
            );
        }
        self.reload_login(None);
    }

    /// Show the login item's state, or an error from changing it.
    pub fn reload_login(&self, error: Option<&str>) {
        let from_app = launch::running_from_app();
        let on = from_app && launch::starts_at_login();
        self.login.setState(if on {
            NSControlStateValueOn
        } else {
            NSControlStateValueOff
        });
        self.login.setEnabled(from_app);
        match error {
            Some(error) => set_text(&self.login_note, error, true),
            None if !from_app => set_text(
                &self.login_note,
                "Development builds can't start at login. Install Cordmic.app to use this.",
                false,
            ),
            None if !on => set_text(
                &self.login_note,
                "Quit stays quit until you open Cordmic again.",
                false,
            ),
            None => set_text(
                &self.login_note,
                "Cordmic also restarts by itself if it crashes.",
                false,
            ),
        }
    }

    pub fn login_requested(&self) -> bool {
        self.login.state() == NSControlStateValueOn
    }

    pub fn set_login_enabled(&self, enabled: bool) {
        self.login.setEnabled(enabled);
    }

    pub fn show(&self, mtm: MainThreadMarker) {
        if !self.window.isVisible() {
            self.window.center();
        }
        self.window.makeKeyAndOrderFront(None);
        let field: &NSResponder = if self.id_field.stringValue().length() == 0 {
            &self.id_field
        } else {
            &self.secret_field
        };
        if config::load().is_err() {
            self.window.makeFirstResponder(Some(field));
        }
        // An accessory app must activate itself to bring its window forward.
        #[allow(deprecated)]
        NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
    }

    pub fn close(&self) {
        self.window.close();
    }

    pub fn is_key(&self) -> bool {
        self.window.isKeyWindow()
    }

    /// The connection state, below the Discord fields.
    pub fn set_connection(&self, state: State) {
        if self.busy.get() {
            return;
        }
        let text = match state {
            _ if config::load().is_err() => "Not set up yet.",
            State::Connected { .. } => "Connected to Discord.",
            State::Disconnected => {
                "Not connected. Cordmic retries while Discord starts; if this stays, authorize again."
            }
        };
        set_text(&self.status, text, false);
    }

    pub fn set_recorder(&self, title: &str, message: Option<&str>) {
        self.recorder.setTitle(&NSString::from_str(title));
        match message {
            Some(message) => set_text(&self.recorder_hint, message, true),
            None => set_text(&self.recorder_hint, HINT, false),
        }
    }

    fn set_editable(&self, editable: bool) {
        self.id_field.setEnabled(editable);
        self.secret_field.setEnabled(editable);
        self.authorize.setEnabled(editable);
    }

    /// Validate the Discord fields and lock them. Returns the ID and the
    /// secret, or None for the secret to reuse the one saved in Keychain.
    pub fn begin(&self) -> Option<(String, Option<String>)> {
        let id = self.id_field.stringValue().to_string().trim().to_owned();
        let secret = self
            .secret_field
            .stringValue()
            .to_string()
            .trim()
            .to_owned();
        if let Err(err) = config::validate_id(&id) {
            set_text(&self.status, &format!("{err}."), true);
            return None;
        }
        self.busy.set(true);
        self.set_editable(false);
        set_text(&self.status, "Connecting to Discord…", false);
        Some((id, Some(secret).filter(|secret| !secret.is_empty())))
    }

    /// Show authorization progress.
    pub fn apply(&self, event: &Event) {
        match event {
            Event::Status(text) => set_text(&self.status, text, false),
            Event::Failed(text) => {
                self.busy.set(false);
                set_text(&self.status, text, true);
                self.set_editable(true);
            }
            Event::Authorized { .. } => {
                self.busy.set(false);
                self.set_editable(true);
                self.reload();
                set_text(&self.status, "Authorized. Connecting…", false);
            }
            Event::LoginItem(_) => {}
        }
    }
}

pub fn copy_redirect() {
    let pasteboard = NSPasteboard::generalPasteboard();
    pasteboard.clearContents();
    // The UTI behind NSPasteboardTypeString; a literal avoids reading the
    // extern static, which Rust treats as unsafe.
    pasteboard.setString_forType(
        &NSString::from_str(config::REDIRECT_URI),
        ns_string!("public.utf8-plain-text"),
    );
}

/// Authorize on a background thread and report progress.
pub fn authorize(id: String, secret: Option<String>, events: Sender<Event>) {
    thread::spawn(move || {
        let event = match run_authorize(&id, secret, &events) {
            Ok(first) => Event::Authorized { first },
            Err(err) => Event::Failed(capitalize(&err.to_string())),
        };
        let _ = events.send(event);
    });
}

fn run_authorize(
    id: &str,
    secret: Option<String>,
    events: &Sender<Event>,
) -> Result<bool, Box<dyn Error>> {
    let first = config::load().is_err();
    // Read Keychain here, off the main thread: it can block on a prompt.
    let secret = match secret {
        Some(secret) => secret,
        None => cordmic::auth::load_secret(id)
            .map_err(|_| "enter the Client Secret: none is saved for this Application ID")?,
    };
    cordmic::setup::wait_for_discord(|| {
        let _ = events.send(Event::Status(
            "Waiting for Discord Desktop to start…".into(),
        ));
    });
    let mut session = cordmic::setup::connect_as(id)?;
    let _ = events.send(Event::Status(
        "Approve Cordmic in the Discord window.".into(),
    ));
    cordmic::setup::authorize(&mut session, id, &secret)?;
    drop(session);
    // First setup turns on starting at login. Development builds would leave
    // launchd pointing into target/.
    if first && launch::running_from_app() {
        launch::install()?;
    }
    Ok(first)
}

/// Turn starting at login on or off on a background thread: launchctl can
/// take a moment.
pub fn set_login(on: bool, events: Sender<Event>) {
    thread::spawn(move || {
        let result = if on {
            launch::install()
        } else {
            launch::stop_starting_at_login()
        };
        let _ = events.send(Event::LoginItem(result.map_err(|err| err.to_string())));
    });
}

fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => {
            let text: String = first.to_uppercase().chain(chars).collect();
            if text.ends_with('.') {
                text
            } else {
                text + "."
            }
        }
        None => String::new(),
    }
}
