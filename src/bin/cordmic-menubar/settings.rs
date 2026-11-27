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

use cordmic::control::State;
use cordmic::{config, launch};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{MainThreadOnly, sel};
use objc2_app_kit::{
    NSApplication, NSBackingStoreType, NSBox, NSBoxType, NSButton, NSCellImagePosition, NSColor,
    NSControlStateValueOff, NSControlStateValueOn, NSFont, NSImage, NSPasteboard,
    NSSecureTextField, NSSwitch, NSTextAlignment, NSTextField, NSTitlePosition,
    NSVisualEffectBlendingMode, NSVisualEffectMaterial, NSVisualEffectState, NSVisualEffectView,
    NSWindow, NSWindowStyleMask, NSWindowTitleVisibility,
};
use objc2_foundation::{MainThreadMarker, NSString, ns_string};
use std::cell::Cell;
use std::error::Error;
use std::sync::mpsc::Sender;
use std::thread;
use widgets::{FlippedView, Page, Row, SIDEBAR_W, TITLEBAR_H, Tone, WINDOW, rect, set_detail};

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
    // Authorization is running: the Discord fields stay locked.
    busy: Cell<bool>,
    state: Cell<State>,
}

const TAB_H: f64 = 28.0;
const TAB_TOP: f64 = TITLEBAR_H + 24.0;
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
                .control(&recorder, 140.0, 28.0),
            Row::new("mic.slash", "Mute Discord while dictating with Hex")
                .detail(&dictation_detail)
                .control(&dictation_mute, 40.0, 22.0),
            Row::new("power", "Launch at login")
                .detail(&login_detail)
                .control(&login, 40.0, 22.0),
        ]);
        page.section("Configuration");
        let path = config::path()
            .map(|path| {
                let path = path.display().to_string();
                match std::env::var("HOME") {
                    Ok(home) if path.starts_with(&home) => path.replacen(&home, "~", 1),
                    _ => path,
                }
            })
            .unwrap_or_default();
        let show = widgets::button(mtm, "Show in Finder", target, sel!(showConfig:));
        page.card(vec![
            Row::new("doc.text", "config.toml")
                .detail(&widgets::detail(mtm, &path))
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
            busy: Cell::new(false),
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
        let configured = config::load().ok();
        if let Some(ref existing) = configured {
            self.id_field
                .setStringValue(&NSString::from_str(&existing.client_id));
            // The saved secret is never shown; say that it exists instead.
            self.secret_field
                .setPlaceholderString(Some(ns_string!("Saved in Keychain")));
        }
        self.secret_field.setStringValue(ns_string!(""));
        self.recorder.setEnabled(configured.is_some());
        if configured.is_none() {
            set_detail(
                &self.recorder_detail,
                "Available once Cordmic is connected to Discord",
                Tone::Muted,
            );
        }
        self.reload_login(None);
        self.reload_dictation_mute();
        self.set_connection(self.state.get());
    }

    pub fn reload_dictation_mute(&self) {
        let configured = config::load().ok();
        let on = configured
            .as_ref()
            .is_some_and(|config| config.mute_while_dictating);
        self.dictation_mute.setState(if on {
            NSControlStateValueOn
        } else {
            NSControlStateValueOff
        });
        self.dictation_mute.setEnabled(configured.is_some());
        let hex_installed = std::env::var_os("HOME").is_some_and(|home| {
            std::path::Path::new(&home)
                .join("Library/Application Support/hex")
                .is_dir()
        });
        let text = if !hex_installed {
            "Works with Hex (anoma.ly/hex), which isn't set up on this Mac"
        } else {
            "Unmutes when you stop, unless you changed it meanwhile"
        };
        set_detail(&self.dictation_detail, text, Tone::Muted);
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
        let (text, tone) = match error {
            Some(error) => (error, Tone::Error),
            None if !from_app => (
                "Only the installed Cordmic.app can launch at login",
                Tone::Muted,
            ),
            None if on => ("Also restarts Cordmic if it crashes", Tone::Muted),
            None => ("Quit stays quit until you open Cordmic again", Tone::Muted),
        };
        set_detail(&self.login_detail, text, tone);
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

    /// The connection row. Authorize is the primary action only while it is
    /// needed: before setup, or while Discord is not connected.
    pub fn set_connection(&self, state: State) {
        self.state.set(state);
        if self.busy.get() {
            return;
        }
        let configured = config::load().is_ok();
        let (text, tone) = match state {
            _ if !configured => ("Not set up yet: follow the steps below", Tone::Muted),
            State::Connected { .. } => ("● Connected to Discord", Tone::Good),
            State::Disconnected => ("● Waiting for Discord", Tone::Warning),
        };
        set_detail(&self.connection, text, tone);
        let needed = !matches!(state, State::Connected { .. }) || !configured;
        self.authorize.setKeyEquivalent(if needed {
            ns_string!("\r")
        } else {
            ns_string!("")
        });
    }

    /// The recorder's keycap title, and its row's second line: a refusal, a
    /// hint while listening, or how to change it.
    pub fn set_recorder(&self, title: &str, error: Option<&str>, listening: bool) {
        self.recorder.setTitle(&NSString::from_str(title));
        let (text, tone) = match error {
            Some(error) => (error, Tone::Error),
            None if listening => (
                "Press the new keys. Esc cancels, ⌫ removes it.",
                Tone::Muted,
            ),
            None => ("Click the shortcut to change it", Tone::Muted),
        };
        set_detail(&self.recorder_detail, text, tone);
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
            set_detail(&self.connection, &format!("{err}"), Tone::Error);
            return None;
        }
        self.busy.set(true);
        self.set_editable(false);
        set_detail(&self.connection, "Connecting to Discord…", Tone::Muted);
        Some((id, Some(secret).filter(|secret| !secret.is_empty())))
    }

    /// Show authorization progress.
    pub fn apply(&self, event: &Event) {
        match event {
            Event::Status(text) => set_detail(&self.connection, text, Tone::Muted),
            Event::Failed(text) => {
                self.busy.set(false);
                set_detail(&self.connection, text, Tone::Error);
                self.set_editable(true);
            }
            Event::Authorized { .. } => {
                self.busy.set(false);
                self.set_editable(true);
                self.reload();
                set_detail(&self.connection, "Authorized. Connecting…", Tone::Muted);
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
