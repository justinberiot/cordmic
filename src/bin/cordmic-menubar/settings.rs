//! The Settings window (⌘,), laid out like the settings of Anomaly's Hex and
//! Spaceman: a sidebar of pages, each a title and rounded cards of rows. It
//! doubles as first-run setup, opening on the Discord page.
//!
//! Changes apply at once, with no Save button: the shortcut is registered and
//! saved when recorded, the login item changes when toggled, and Authorize
//! saves the credentials. The window only draws and reads controls. The app
//! delegate owns the shortcut recorder and the hotkey; background threads do
//! the slow work (Discord, Keychain, launchctl) and report back through `Event`.
mod widgets;

use crate::keycaps;
use cordmic::config::{self, Saved};
use cordmic::control::State;
use cordmic::launch;
use cordmic::shortcut::Face;
use cordmic::ui::{self, Setup};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{MainThreadOnly, sel};
use objc2_app_kit::{
    NSAccessibility, NSApplication, NSBackingStoreType, NSBox, NSBoxType, NSButton,
    NSCellImagePosition, NSColor, NSControlStateValueOff, NSControlStateValueOn, NSFont, NSImage,
    NSImageView, NSPasteboard, NSSecureTextField, NSSwitch, NSTextAlignment, NSTextField,
    NSTitlePosition, NSVisualEffectBlendingMode, NSVisualEffectMaterial, NSVisualEffectState,
    NSVisualEffectView, NSWindow, NSWindowStyleMask, NSWindowTitleVisibility,
};
use objc2_foundation::{MainThreadMarker, NSString, ns_string};
use std::cell::{Cell, RefCell};
use std::error::Error;
use std::sync::mpsc::Sender;
use std::thread;
use widgets::{FlippedView, Page, Row, SIDEBAR_W, TITLEBAR_H, WINDOW, rect, set_detail};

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
    /// Turning "Launch at login" on or off finished.
    LoginItem(Result<(), String>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    General,
    Discord,
}

#[derive(Debug)]
pub struct SettingsWindow {
    window: Retained<NSWindow>,
    general: Retained<FlippedView>,
    discord: Retained<FlippedView>,
    general_tab: Retained<NSButton>,
    discord_tab: Retained<NSButton>,
    selection: Retained<NSBox>,
    recorder: Retained<NSButton>,
    recorder_detail: Retained<NSTextField>,
    login: Retained<NSSwitch>,
    login_detail: Retained<NSTextField>,
    dictation_mute: Retained<NSSwitch>,
    dictation_detail: Retained<NSTextField>,
    connection: Retained<NSTextField>,
    authorize: Retained<NSButton>,
    id_field: Retained<NSTextField>,
    secret_field: Retained<NSSecureTextField>,
    config_detail: Retained<NSTextField>,
    // Beside the app icon: what Cordmic is doing.
    status_dot: Retained<NSTextField>,
    status: Retained<NSTextField>,
    setup: RefCell<Setup>,
    state: Cell<State>,
}

const TAB_H: f64 = 28.0;
/// The app icon at the sidebar's top. The image has a margin of its own.
const APP_ICON: f64 = 40.0;
const APP_ICON_X: f64 = 14.0;
const APP_ICON_Y: f64 = TITLEBAR_H + 8.0;
const APP_TEXT_X: f64 = APP_ICON_X + APP_ICON + 6.0;
const STATUS_DOT_W: f64 = 12.0;
const TAB_TOP: f64 = APP_ICON_Y + APP_ICON + 12.0;
const TAB_GAP: f64 = 4.0;

fn tab_frame(index: usize) -> objc2_foundation::NSRect {
    rect(
        10.0,
        TAB_TOP + index as f64 * (TAB_H + TAB_GAP),
        SIDEBAR_W - 20.0,
        TAB_H,
    )
}

fn sidebar_tab(
    mtm: MainThreadMarker,
    title: &str,
    icon: &str,
    target: &AnyObject,
    action: objc2::runtime::Sel,
    index: usize,
) -> Retained<NSButton> {
    let tab = widgets::button(mtm, &format!(" {title}"), target, action);
    tab.setBordered(false);
    if let Some(image) =
        NSImage::imageWithSystemSymbolName_accessibilityDescription(&NSString::from_str(icon), None)
    {
        tab.setImage(Some(&image));
        tab.setImagePosition(NSCellImagePosition::ImageLeading);
    }
    tab.setAlignment(NSTextAlignment::Left);
    tab.setFont(Some(&NSFont::systemFontOfSize(13.0)));
    let frame = tab_frame(index);
    tab.setFrame(rect(
        frame.origin.x + 8.0,
        frame.origin.y,
        frame.size.width - 16.0,
        frame.size.height,
    ));
    tab
}

fn field_size() -> (f64, f64) {
    (240.0, 22.0)
}

impl SettingsWindow {
    /// Build the window. Its controls send `showGeneral:`, `showDiscord:`,
    /// `recordShortcut:`, `toggleLogin:`, `showConfig:`, `authorize:`,
    /// `openPortal:` and `copyRedirect:` to `target`.
    pub fn new(mtm: MainThreadMarker, target: &AnyObject) -> Self {
        // SAFETY: a fresh allocation, initialised once with valid constants.
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                rect(0.0, 0.0, WINDOW.width, WINDOW.height),
                NSWindowStyleMask::Titled
                    | NSWindowStyleMask::Closable
                    | NSWindowStyleMask::FullSizeContentView,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        // SAFETY: the Rust handle owns the window, so closing must only hide it;
        // with `true`, AppKit would release it a second time on close.
        unsafe { window.setReleasedWhenClosed(false) };
        window.setTitle(ns_string!("Cordmic Settings"));
        window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
        window.setTitlebarAppearsTransparent(true);
        let root = FlippedView::with_frame(mtm, rect(0.0, 0.0, WINDOW.width, WINDOW.height));
        window.setContentView(Some(&root));

        // Sidebar: translucent, under the traffic lights.
        let sidebar = NSVisualEffectView::new(mtm);
        sidebar.setFrame(rect(0.0, 0.0, SIDEBAR_W, WINDOW.height));
        sidebar.setMaterial(NSVisualEffectMaterial::Sidebar);
        sidebar.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
        sidebar.setState(NSVisualEffectState::FollowsWindowActiveState);
        root.addSubview(&sidebar);
        let selection = NSBox::new(mtm);
        selection.setBoxType(NSBoxType::Custom);
        selection.setTitlePosition(NSTitlePosition::NoTitle);
        selection.setBorderWidth(0.0);
        selection.setCornerRadius(6.0);
        selection.setFillColor(&NSColor::labelColor().colorWithAlphaComponent(0.1));
        root.addSubview(&selection);
        if let Some(image) = NSApplication::sharedApplication(mtm).applicationIconImage() {
            let icon = NSImageView::imageViewWithImage(&image, mtm);
            icon.setFrame(rect(APP_ICON_X, APP_ICON_Y, APP_ICON, APP_ICON));
            root.addSubview(&icon);
        }
        let name = widgets::label(mtm, "Cordmic", 13.0);
        name.setFont(Some(&NSFont::boldSystemFontOfSize(13.0)));
        name.setFrame(rect(
            APP_TEXT_X,
            APP_ICON_Y + 3.0,
            SIDEBAR_W - APP_TEXT_X,
            17.0,
        ));
        root.addSubview(&name);
        let status_dot = widgets::label(mtm, "●", 8.0);
        status_dot.setFrame(rect(APP_TEXT_X, APP_ICON_Y + 23.0, STATUS_DOT_W, 12.0));
        root.addSubview(&status_dot);
        let status = widgets::detail(mtm, "");
        status.setFrame(rect(
            APP_TEXT_X + STATUS_DOT_W,
            APP_ICON_Y + 20.0,
            SIDEBAR_W - APP_TEXT_X - STATUS_DOT_W,
            16.0,
        ));
        root.addSubview(&status);
        let general_tab = sidebar_tab(mtm, "General", "gearshape", target, sel!(showGeneral:), 0);
        let discord_tab = sidebar_tab(
            mtm,
            "Discord",
            "bubble.left.and.bubble.right",
            target,
            sel!(showDiscord:),
            1,
        );
        root.addSubview(&general_tab);
        root.addSubview(&discord_tab);
        let version = widgets::detail(mtm, &format!("Version {}", env!("CARGO_PKG_VERSION")));
        version.setFrame(rect(18.0, WINDOW.height - 32.0, SIDEBAR_W - 36.0, 16.0));
        root.addSubview(&version);

        // General
        let mut page = Page::new(mtm, "General");
        let recorder = widgets::button(mtm, "Record Shortcut", target, sel!(recordShortcut:));
        recorder.setBordered(false);
        recorder.setImagePosition(NSCellImagePosition::ImageOnly);
        let recorder_detail = widgets::detail(mtm, "");
        let login = NSSwitch::new(mtm);
        // SAFETY: the delegate implements toggleLogin: and outlives the window.
        unsafe {
            login.setTarget(Some(target));
            login.setAction(Some(sel!(toggleLogin:)));
        }
        let login_detail = widgets::detail(mtm, "");
        let dictation_mute = NSSwitch::new(mtm);
        // SAFETY: the delegate implements toggleDictationMute: and outlives the window.
        unsafe {
            dictation_mute.setTarget(Some(target));
            dictation_mute.setAction(Some(sel!(toggleDictationMute:)));
        }
        let dictation_detail = widgets::detail(mtm, "");
        page.card(vec![
            Row::new("keyboard", "Toggle mute")
                .detail(&recorder_detail)
                .control(&recorder, keycaps::WIDTH, keycaps::HEIGHT),
            Row::new("mic.slash", "Mute Discord while dictating with Hex")
                .detail(&dictation_detail)
                .switch(&dictation_mute),
            Row::new("power", "Launch at login")
                .detail(&login_detail)
                .switch(&login),
        ]);
        let mut origin = recorder.frame().origin;
        origin.x += keycaps::RING;
        recorder.setFrameOrigin(origin);
        page.section("Configuration");
        let config_detail = widgets::detail(mtm, "");
        let show = widgets::button(mtm, "Show in Finder", target, sel!(showConfig:));
        page.card(vec![
            Row::new("doc.text", "config.toml")
                .detail(&config_detail)
                .control(&show, 130.0, 28.0),
        ]);
        let general = page.view;

        // Discord
        let mut page = Page::new(mtm, "Discord");
        let connection = widgets::detail(mtm, "");
        let authorize = widgets::button(mtm, "Authorize", target, sel!(authorize:));
        page.card(vec![
            Row::new("antenna.radiowaves.left.and.right", "Connection")
                .detail(&connection)
                .control(&authorize, 130.0, 28.0),
        ]);
        page.section("Application");
        let (field_w, field_h) = field_size();
        let id_field = NSTextField::new(mtm);
        id_field.setPlaceholderString(Some(ns_string!("123456789012345678")));
        let secret_field = NSSecureTextField::new(mtm);
        page.card(vec![
            Row::new("number", "Application ID").control(&id_field, field_w, field_h),
            Row::new("key", "Client Secret").control(&secret_field, field_w, field_h),
        ]);
        page.section("Create an application");
        let portal = widgets::button(mtm, "Open Portal", target, sel!(openPortal:));
        let copy = widgets::button(mtm, "Copy URL", target, sel!(copyRedirect:));
        page.card(vec![
            Row::new("1.circle", "Create an application")
                .detail(&widgets::detail(mtm, "In the Discord Developer Portal"))
                .control(&portal, 120.0, 28.0),
            Row::new("2.circle", "Add the redirect URL")
                .detail(&widgets::detail(
                    mtm,
                    &format!("{} under OAuth2 › Redirects", config::REDIRECT_URI),
                ))
                .control(&copy, 120.0, 28.0),
            Row::new("3.circle", "Paste its ID and secret above")
                .detail(&widgets::detail(mtm, "Both are on its OAuth2 page")),
        ]);
        let discord = page.view;

        root.addSubview(&general);
        root.addSubview(&discord);
        window.setAutorecalculatesKeyViewLoop(true);
        let this = Self {
            window,
            general,
            discord,
            general_tab,
            discord_tab,
            selection,
            recorder,
            recorder_detail,
            login,
            login_detail,
            dictation_mute,
            dictation_detail,
            connection,
            authorize,
            id_field,
            secret_field,
            config_detail,
            status_dot,
            status,
            setup: RefCell::new(Setup::Idle),
            state: Cell::new(State::Disconnected),
        };
        this.select(Tab::General);
        this.reload();
        this
    }

    pub fn select(&self, tab: Tab) {
        self.general.setHidden(tab != Tab::General);
        self.discord.setHidden(tab != Tab::Discord);
        let index = match tab {
            Tab::General => 0,
            Tab::Discord => 1,
        };
        self.selection.setFrame(tab_frame(index));
        for (button, selected) in [
            (&self.general_tab, tab == Tab::General),
            (&self.discord_tab, tab == Tab::Discord),
        ] {
            let tint = if selected {
                NSColor::labelColor()
            } else {
                NSColor::secondaryLabelColor()
            };
            button.setContentTintColor(Some(&tint));
        }
    }

    /// Refresh the controls from the saved config and login item.
    pub fn reload(&self) {
        let saved = config::saved();
        if let Some(existing) = saved.config() {
            self.id_field
                .setStringValue(&NSString::from_str(&existing.client_id));
            // The saved secret is never shown; say that it exists instead.
            self.secret_field
                .setPlaceholderString(Some(ns_string!("Saved in Keychain")));
        }
        self.secret_field.setStringValue(ns_string!(""));
        set_detail(&self.config_detail, &ui::config(&saved, &config_path()));
        self.reload_login(None);
        self.reload_dictation_mute();
        self.set_connection(self.state.get());
    }

    pub fn reload_dictation_mute(&self) {
        let saved = config::saved();
        let on = saved
            .config()
            .is_some_and(|config| config.mute_while_dictating);
        self.dictation_mute.setState(if on {
            NSControlStateValueOn
        } else {
            NSControlStateValueOff
        });
        self.dictation_mute.setEnabled(saved.config().is_some());
        let hex_installed = std::env::var_os("HOME").is_some_and(|home| {
            std::path::Path::new(&home)
                .join("Library/Application Support/hex")
                .is_dir()
        });
        set_detail(&self.dictation_detail, &ui::dictation(hex_installed));
    }

    pub fn dictation_mute_requested(&self) -> bool {
        self.dictation_mute.state() == NSControlStateValueOn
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
        set_detail(&self.login_detail, &ui::login(from_app, on, error));
    }

    pub fn login_requested(&self) -> bool {
        self.login.state() == NSControlStateValueOn
    }

    pub fn set_login_enabled(&self, enabled: bool) {
        self.login.setEnabled(enabled);
    }

    pub fn show(&self, mtm: MainThreadMarker, tab: Tab) {
        self.select(tab);
        if !self.window.isVisible() {
            self.window.center();
        }
        self.window.makeKeyAndOrderFront(None);
        // Focus a field only when it needs typing; otherwise nothing is selected.
        if tab == Tab::Discord && config::load().is_err() {
            self.window.makeFirstResponder(Some(&self.id_field));
        } else {
            self.window.makeFirstResponder(None);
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

    /// Show a new connection state. It replaces the outcome of an earlier
    /// authorization, but not the progress of a running one.
    pub fn set_connection(&self, state: State) {
        self.state.set(state);
        if !self.setup.borrow().is_running() {
            self.setup.replace(Setup::Idle);
        }
        self.refresh_connection();
    }

    fn set_setup(&self, setup: Setup) {
        self.set_editable(!setup.is_running());
        self.setup.replace(setup);
        self.refresh_connection();
    }

    // The sidebar's status and the connection row.
    fn refresh_connection(&self) {
        let (saved, state) = (config::saved(), self.state.get());
        let (status, tone) = ui::status(&saved, state);
        self.status.setStringValue(&NSString::from_str(status));
        self.status_dot.setTextColor(Some(&widgets::color(tone)));
        let detail = ui::connection(&self.setup.borrow(), &saved, state);
        set_detail(&self.connection, &detail);
        self.authorize
            .setKeyEquivalent(if ui::needs_authorizing(&saved, state) {
                ns_string!("\r")
            } else {
                ns_string!("")
            });
    }

    /// The recorder's keys, what VoiceOver calls them, and its row's second
    /// line. `problem`: why a chord was refused or the shortcut isn't working.
    pub fn set_recorder(&self, saved: &Saved, face: Face, spoken: &str, problem: Option<&str>) {
        let listening = match face {
            Face::Listening => true,
            Face::Keys { held, .. } => held,
            Face::Empty => false,
        };
        self.recorder.setEnabled(saved.config().is_some());
        self.recorder.setImage(Some(&keycaps::image(face)));
        let spoken = NSString::from_str(&format!("Toggle mute shortcut: {spoken}"));
        self.recorder.setAccessibilityLabel(Some(&spoken));
        let detail = ui::shortcut(saved, listening, problem);
        set_detail(&self.recorder_detail, &detail);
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
            self.set_setup(Setup::Failed(err.to_string()));
            return None;
        }
        self.set_setup(Setup::Running("Connecting to Discord…".into()));
        Some((id, Some(secret).filter(|secret| !secret.is_empty())))
    }

    /// Show authorization progress.
    pub fn apply(&self, event: &Event) {
        match event {
            Event::Status(text) => self.set_setup(Setup::Running(text.clone())),
            Event::Failed(text) => self.set_setup(Setup::Failed(text.clone())),
            Event::Authorized { .. } => {
                self.set_setup(Setup::Authorized);
                // Reloading shows the plain connection state.
                self.reload();
                self.set_setup(Setup::Authorized);
            }
            Event::LoginItem(_) => {}
        }
    }
}

fn config_path() -> String {
    let Ok(path) = config::path() else {
        return String::new();
    };
    let path = path.display().to_string();
    match std::env::var("HOME") {
        Ok(home) if path.starts_with(&home) => path.replacen(&home, "~", 1),
        _ => path,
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
    // Replacing a broken config.toml is not a first setup.
    let first = config::saved() == Saved::Missing;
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
