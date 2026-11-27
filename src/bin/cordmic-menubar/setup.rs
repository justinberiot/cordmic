//! First-run setup window. It collects the Application ID and Client Secret,
//! then runs `cordmic::setup` on a background thread and shows its progress.
use cordmic::{config, launch};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{MainThreadOnly, sel};
use objc2_app_kit::{
    NSApplication, NSBackingStoreType, NSButton, NSColor, NSFont, NSPasteboard, NSResponder,
    NSSecureTextField, NSTextField, NSView, NSWindow, NSWindowStyleMask,
};
use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSSize, NSString, ns_string};
use std::error::Error;
use std::sync::mpsc::Sender;
use std::thread;

pub const PORTAL_URL: &str = "https://discord.com/developers/applications";

pub enum Event {
    Status(String),
    Failed(String),
    /// Setup saved the credentials. `at_login`: Cordmic now starts at login
    /// (always, except for development builds outside Cordmic.app).
    Done {
        at_login: bool,
    },
}

#[derive(Debug)]
pub struct SetupWindow {
    window: Retained<NSWindow>,
    id_field: Retained<NSTextField>,
    secret_field: Retained<NSSecureTextField>,
    status: Retained<NSTextField>,
    connect: Retained<NSButton>,
}

fn rect(x: f64, y: f64, width: f64, height: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(width, height))
}

fn label(
    mtm: MainThreadMarker,
    text: &str,
    frame: NSRect,
    wrapping: bool,
) -> Retained<NSTextField> {
    let text = NSString::from_str(text);
    let label = if wrapping {
        NSTextField::wrappingLabelWithString(&text, mtm)
    } else {
        NSTextField::labelWithString(&text, mtm)
    };
    label.setFrame(frame);
    label
}

fn button(
    mtm: MainThreadMarker,
    title: &str,
    target: &AnyObject,
    action: objc2::runtime::Sel,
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

impl SetupWindow {
    /// Build the window. Its buttons send `openPortal:`, `copyRedirect:` and
    /// `connectSetup:` to `target`.
    pub fn new(mtm: MainThreadMarker, target: &AnyObject) -> Self {
        // SAFETY: a fresh allocation, initialised once with valid constants.
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                rect(0.0, 0.0, 520.0, 400.0),
                NSWindowStyleMask::Titled | NSWindowStyleMask::Closable,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        // SAFETY: the Rust handle owns the window, so closing must only hide it;
        // with `true`, AppKit would release it a second time on close.
        unsafe { window.setReleasedWhenClosed(false) };
        window.setTitle(ns_string!("Set Up Cordmic"));
        let content = window.contentView().unwrap_or_else(|| {
            let view = NSView::new(mtm);
            window.setContentView(Some(&view));
            view
        });
        let add = |view: &NSView| content.addSubview(view);

        let title = label(mtm, "Set up Cordmic", rect(24.0, 350.0, 472.0, 28.0), false);
        title.setFont(Some(&NSFont::boldSystemFontOfSize(20.0)));
        add(&title);
        add(&label(
            mtm,
            "Cordmic changes your microphone through a Discord application of your own: \
             Discord only lets an application's owner and testers control voice settings.",
            rect(24.0, 296.0, 472.0, 44.0),
            true,
        ));
        add(&label(
            mtm,
            &format!(
                "1.  Create an application in the Discord Developer Portal.\n\
                 2.  Under OAuth2 › Redirects, add {} and save.\n\
                 3.  Copy the Application ID and the Client Secret below.",
                config::REDIRECT_URI
            ),
            rect(24.0, 216.0, 472.0, 64.0),
            true,
        ));
        add(&button(
            mtm,
            "Open Developer Portal",
            target,
            sel!(openPortal:),
            rect(18.0, 174.0, 200.0, 32.0),
        ));
        add(&button(
            mtm,
            "Copy Redirect URL",
            target,
            sel!(copyRedirect:),
            rect(222.0, 174.0, 170.0, 32.0),
        ));

        add(&label(
            mtm,
            "Application ID",
            rect(24.0, 136.0, 120.0, 20.0),
            false,
        ));
        let id_field = NSTextField::new(mtm);
        id_field.setFrame(rect(150.0, 132.0, 346.0, 24.0));
        id_field.setPlaceholderString(Some(ns_string!("123456789012345678")));
        let configured = config::load().ok();
        if let Some(ref existing) = configured {
            id_field.setStringValue(&NSString::from_str(&existing.client_id));
        }
        add(&id_field);

        add(&label(
            mtm,
            "Client Secret",
            rect(24.0, 100.0, 120.0, 20.0),
            false,
        ));
        let secret_field = NSSecureTextField::new(mtm);
        secret_field.setFrame(rect(150.0, 96.0, 346.0, 24.0));
        // The saved secret is never shown; say that it exists instead.
        if configured.is_some() {
            secret_field.setPlaceholderString(Some(ns_string!(
                "Saved in Keychain; leave empty to keep it"
            )));
        }
        add(&secret_field);

        let status = label(mtm, "", rect(24.0, 50.0, 472.0, 36.0), true);
        status.setTextColor(Some(&NSColor::secondaryLabelColor()));
        add(&status);

        let connect = button(
            mtm,
            "Connect",
            target,
            sel!(connectSetup:),
            rect(396.0, 12.0, 110.0, 32.0),
        );
        connect.setKeyEquivalent(ns_string!("\r"));
        add(&connect);

        window.setAutorecalculatesKeyViewLoop(true);
        let first: &NSView = &id_field;
        window.setInitialFirstResponder(Some(first));
        Self {
            window,
            id_field,
            secret_field,
            status,
            connect,
        }
    }

    pub fn show(&self, mtm: MainThreadMarker) {
        self.window.center();
        self.window.makeKeyAndOrderFront(None);
        let field: &NSResponder = if self.id_field.stringValue().length() == 0 {
            &self.id_field
        } else {
            &self.secret_field
        };
        self.window.makeFirstResponder(Some(field));
        // An accessory app must activate itself to bring its window forward.
        #[allow(deprecated)]
        NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
    }

    fn set_status(&self, text: &str, error: bool) {
        self.status.setStringValue(&NSString::from_str(text));
        let color = if error {
            NSColor::systemRedColor()
        } else {
            NSColor::secondaryLabelColor()
        };
        self.status.setTextColor(Some(&color));
    }

    fn set_editable(&self, editable: bool) {
        self.id_field.setEnabled(editable);
        self.secret_field.setEnabled(editable);
        self.connect.setEnabled(editable);
    }

    /// Validate the fields and lock the form. Returns the ID and the secret,
    /// or None for the secret to reuse the one saved in Keychain.
    pub fn begin(&self) -> Option<(String, Option<String>)> {
        let id = self.id_field.stringValue().to_string().trim().to_owned();
        let secret = self
            .secret_field
            .stringValue()
            .to_string()
            .trim()
            .to_owned();
        if let Err(err) = config::validate_id(&id) {
            self.set_status(&format!("{err}."), true);
            return None;
        }
        self.set_editable(false);
        self.set_status("Connecting to Discord…", false);
        Some((id, Some(secret).filter(|secret| !secret.is_empty())))
    }

    /// Show progress. Returns Some(at_login) once setup has finished.
    pub fn apply(&self, event: Event) -> Option<bool> {
        match event {
            Event::Status(text) => self.set_status(&text, false),
            Event::Failed(text) => {
                self.set_status(&text, true);
                self.set_editable(true);
            }
            Event::Done { at_login } => {
                self.set_status("", false);
                self.secret_field.setStringValue(ns_string!(""));
                self.set_editable(true);
                return Some(at_login);
            }
        }
        None
    }

    pub fn close(&self) {
        self.window.close();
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

/// Run setup on a background thread and report its progress.
pub fn spawn(id: String, secret: Option<String>, events: Sender<Event>) {
    thread::spawn(move || {
        let event = match run(&id, secret, &events) {
            Ok(at_login) => Event::Done { at_login },
            Err(err) => Event::Failed(capitalize(&err.to_string())),
        };
        let _ = events.send(event);
    });
}

fn run(id: &str, secret: Option<String>, events: &Sender<Event>) -> Result<bool, Box<dyn Error>> {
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
    // Development builds would leave launchd pointing into target/.
    if !launch::running_from_app() {
        return Ok(false);
    }
    launch::install()?;
    Ok(true)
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
