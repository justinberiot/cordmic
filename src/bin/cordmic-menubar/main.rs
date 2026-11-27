#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("cordmic-menubar is supported only on macOS");
    std::process::exit(1);
}

#[cfg(target_os = "macos")]
mod setup;

#[cfg(target_os = "macos")]
mod macos {
    //! Cordmic itself: the status item and setup window on the main thread, the
    //! Discord connection and control socket on the "discord" thread, and the
    //! global shortcut, whose presses a third thread forwards to it.
    use crate::setup::{self, SetupWindow};
    use cordmic::control::{self, Command, State};
    use cordmic::hotkey::{self, Shortcut};
    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, ProtocolObject, Sel};
    use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send, sel};
    use objc2_app_kit::{
        NSAlert, NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate, NSImage,
        NSMenu, NSMenuItem, NSStatusBar, NSStatusItem,
    };
    use objc2_foundation::{
        MainThreadMarker, NSNotification, NSObject, NSObjectProtocol, NSString, NSTimer, ns_string,
    };
    use std::cell::{OnceCell, RefCell};
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::mpsc::{self, Receiver, Sender};
    use std::sync::{Arc, Mutex};
    use std::thread;
    use std::time::{Duration, Instant};

    #[derive(Debug)]
    struct AppDelegateIvars {
        status_item: OnceCell<Retained<NSStatusItem>>,
        state_item: OnceCell<Retained<NSMenuItem>>,
        toggle_item: OnceCell<Retained<NSMenuItem>>,
        shortcut_item: OnceCell<Retained<NSMenuItem>>,
        states: Mutex<Receiver<State>>,
        commands: Sender<Command>,
        // Registered once a config names one; `shortcut_id` tells the
        // forwarding thread which presses are ours.
        shortcut: RefCell<Option<Shortcut>>,
        shortcut_id: Arc<AtomicU32>,
        setup_window: OnceCell<SetupWindow>,
        setup_receiver: Mutex<Receiver<setup::Event>>,
        setup_sender: Sender<setup::Event>,
    }

    define_class!(
        #[unsafe(super = NSObject)]
        #[thread_kind = MainThreadOnly]
        #[ivars = AppDelegateIvars]
        struct AppDelegate;

        unsafe impl NSObjectProtocol for AppDelegate {}

        unsafe impl NSApplicationDelegate for AppDelegate {
            #[unsafe(method(applicationDidFinishLaunching:))]
            fn did_finish_launching(&self, _notification: &NSNotification) {
                install_edit_menu(self.mtm());
                self.install_status_item();
                self.apply_state(State::Disconnected);
                // SAFETY: AppDelegate implements pollState: with an NSTimer
                // argument, and the delegate outlives the repeating timer.
                unsafe {
                    NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(
                        0.1,
                        self,
                        sel!(pollState:),
                        None,
                        true,
                    );
                }
                if configured() {
                    self.register_shortcut();
                } else {
                    self.show_setup();
                }
            }
        }

        impl AppDelegate {
            #[unsafe(method(pollState:))]
            fn poll_state(&self, _timer: &NSTimer) {
                let mut latest = None;
                if let Ok(receiver) = self.ivars().states.lock() {
                    while let Ok(state) = receiver.try_recv() {
                        latest = Some(state);
                    }
                }
                if let Some(state) = latest {
                    self.apply_state(state);
                }
                let mut events = Vec::new();
                if let Ok(receiver) = self.ivars().setup_receiver.lock() {
                    events.extend(receiver.try_iter());
                }
                for event in events {
                    let finished = self
                        .ivars()
                        .setup_window
                        .get()
                        .and_then(|window| window.apply(event));
                    if let Some(at_login) = finished {
                        self.setup_finished(at_login);
                    }
                }
            }

            #[unsafe(method(showSetup:))]
            fn show_setup_action(&self, _sender: &AnyObject) {
                self.show_setup();
            }

            #[unsafe(method(openPortal:))]
            fn open_portal(&self, _sender: &AnyObject) {
                let _ = std::process::Command::new("open")
                    .arg(setup::PORTAL_URL)
                    .spawn();
            }

            #[unsafe(method(copyRedirect:))]
            fn copy_redirect(&self, _sender: &AnyObject) {
                setup::copy_redirect();
            }

            #[unsafe(method(connectSetup:))]
            fn connect_setup(&self, _sender: &AnyObject) {
                if let Some((id, secret)) =
                    self.ivars().setup_window.get().and_then(SetupWindow::begin)
                {
                    setup::spawn(id, secret, self.ivars().setup_sender.clone());
                }
            }

            #[unsafe(method(toggleMute:))]
            fn toggle_mute(&self, _sender: &AnyObject) {
                let _ = self.ivars().commands.send(Command::Toggle);
            }

            #[unsafe(method(openConfig:))]
            fn open_config(&self, _sender: &AnyObject) {
                // -t: the default text editor. No app claims .toml files, so a
                // plain `open` fails.
                if let Ok(path) = cordmic::config::path() {
                    let opened = std::process::Command::new("/usr/bin/open")
                        .arg("-t")
                        .arg(&path)
                        .status();
                    if !opened.is_ok_and(|status| status.success()) {
                        eprintln!("Could not open {}", path.display());
                    }
                }
            }

            #[unsafe(method(quit:))]
            fn quit(&self, _sender: &AnyObject) {
                NSApplication::sharedApplication(self.mtm()).terminate(Some(self));
            }
        }
    );

    impl AppDelegate {
        fn new(
            mtm: MainThreadMarker,
            states: Receiver<State>,
            commands: Sender<Command>,
            shortcut_id: Arc<AtomicU32>,
        ) -> Retained<Self> {
            let (setup_sender, setup_receiver) = mpsc::channel();
            let this = Self::alloc(mtm).set_ivars(AppDelegateIvars {
                status_item: OnceCell::new(),
                state_item: OnceCell::new(),
                toggle_item: OnceCell::new(),
                shortcut_item: OnceCell::new(),
                states: Mutex::new(states),
                commands,
                shortcut: RefCell::new(None),
                shortcut_id,
                setup_window: OnceCell::new(),
                setup_receiver: Mutex::new(setup_receiver),
                setup_sender,
            });
            // SAFETY: NSObject's designated initialiser, called once on the
            // allocation whose ivars were just set.
            unsafe { msg_send![super(this), init] }
        }

        fn install_status_item(&self) {
            let status_item = NSStatusBar::systemStatusBar().statusItemWithLength(-1.0);
            let menu = NSMenu::initWithTitle(NSMenu::alloc(self.mtm()), ns_string!("Cordmic"));
            let state_item = add_item(&menu, "Discord disconnected", None, "", None);
            state_item.setEnabled(false);
            let toggle_item = add_item(
                &menu,
                "Toggle Mute",
                Some(sel!(toggleMute:)),
                "",
                Some(self),
            );
            let shortcut_item = add_item(&menu, "No shortcut", None, "", None);
            shortcut_item.setEnabled(false);
            menu.addItem(&NSMenuItem::separatorItem(self.mtm()));
            add_item(
                &menu,
                "Set Up Cordmic…",
                Some(sel!(showSetup:)),
                "",
                Some(self),
            );
            add_item(
                &menu,
                "Open Config",
                Some(sel!(openConfig:)),
                "",
                Some(self),
            );
            add_item(&menu, "Quit Cordmic", Some(sel!(quit:)), "q", Some(self));
            status_item.setMenu(Some(&menu));
            // Installed once, at launch.
            let _ = self.ivars().state_item.set(state_item);
            let _ = self.ivars().toggle_item.set(toggle_item);
            let _ = self.ivars().shortcut_item.set(shortcut_item);
            let _ = self.ivars().status_item.set(status_item);
        }

        fn show_setup(&self) {
            let window = self
                .ivars()
                .setup_window
                .get_or_init(|| SetupWindow::new(self.mtm(), self));
            window.show(self.mtm());
        }

        // Register the configured shortcut, once per process: changing it
        // takes a restart of Cordmic.
        fn register_shortcut(&self) {
            if self.ivars().shortcut.borrow().is_some() {
                return;
            }
            let Some(spec) = cordmic::config::load()
                .ok()
                .and_then(|config| config.shortcut)
            else {
                return;
            };
            let title = match Shortcut::register(&spec) {
                Ok(shortcut) => {
                    self.ivars()
                        .shortcut_id
                        .store(shortcut.id(), Ordering::Relaxed);
                    *self.ivars().shortcut.borrow_mut() = Some(shortcut);
                    format!("Shortcut: {spec}")
                }
                Err(err) => {
                    eprintln!("Shortcut unavailable: {err}");
                    format!("Shortcut {spec} is unavailable")
                }
            };
            if let Some(item) = self.ivars().shortcut_item.get() {
                item.setTitle(&NSString::from_str(&title));
            }
        }

        fn setup_finished(&self, at_login: bool) {
            if let Some(window) = self.ivars().setup_window.get() {
                window.close();
            }
            // Connect with the credentials setup just saved.
            let _ = self.ivars().commands.send(Command::Reconnect);
            self.register_shortcut();
            let shortcut = cordmic::config::load()
                .ok()
                .and_then(|config| config.shortcut);
            let how = match shortcut {
                Some(shortcut) => format!("Press {shortcut} or use this menu bar icon"),
                None => "Use this menu bar icon".to_string(),
            };
            let login = if at_login {
                "Cordmic starts at login."
            } else {
                "Development builds do not start at login."
            };
            let alert = NSAlert::new(self.mtm());
            alert.setMessageText(ns_string!("Cordmic is ready"));
            alert.setInformativeText(&NSString::from_str(&format!(
                "{how} to mute and unmute Discord. {login}"
            )));
            #[allow(deprecated)]
            NSApplication::sharedApplication(self.mtm()).activateIgnoringOtherApps(true);
            alert.runModal();
        }

        fn apply_state(&self, state: State) {
            let Some(status_item) = self.ivars().status_item.get() else {
                return;
            };
            let (symbol, description, state_title, toggle_title, enabled, fallback) = match state {
                State::Connected { muted: true } => (
                    "waveform.slash",
                    "Discord microphone muted",
                    "Microphone: Muted",
                    "Unmute",
                    true,
                    "●",
                ),
                State::Connected { muted: false } => (
                    "waveform",
                    "Discord microphone unmuted",
                    "Microphone: Unmuted",
                    "Mute",
                    true,
                    "○",
                ),
                State::Disconnected if !configured() => (
                    "exclamationmark.circle",
                    "Cordmic is not set up",
                    "Not set up",
                    "Toggle Mute",
                    false,
                    "!",
                ),
                State::Disconnected => (
                    "exclamationmark.circle",
                    "Discord disconnected",
                    "Discord disconnected",
                    "Toggle Mute",
                    false,
                    "!",
                ),
            };
            let description = NSString::from_str(description);
            if let Some(image) = NSImage::imageWithSystemSymbolName_accessibilityDescription(
                &NSString::from_str(symbol),
                Some(&description),
            ) {
                image.setTemplate(true);
                if let Some(button) = status_item.button(self.mtm()) {
                    button.setTitle(ns_string!(""));
                    button.setImage(Some(&image));
                }
            } else if let Some(button) = status_item.button(self.mtm()) {
                button.setImage(None);
                button.setTitle(&NSString::from_str(fallback));
            }
            #[allow(deprecated)]
            status_item.setToolTip(Some(&description));
            if let Some(item) = self.ivars().state_item.get() {
                item.setTitle(&NSString::from_str(state_title));
            }
            if let Some(item) = self.ivars().toggle_item.get() {
                item.setTitle(&NSString::from_str(toggle_title));
                item.setEnabled(enabled);
            }
        }
    }

    // Add a menu item sending `action` to `target`, or with no target, to the
    // first responder (the focused text field for Edit commands).
    fn add_item(
        menu: &NSMenu,
        title: &str,
        action: Option<Sel>,
        key: &str,
        target: Option<&AppDelegate>,
    ) -> Retained<NSMenuItem> {
        // SAFETY: every action passed here takes one object argument and is
        // implemented by `target` (AppDelegate) or by AppKit's text fields.
        let item = unsafe {
            menu.addItemWithTitle_action_keyEquivalent(
                &NSString::from_str(title),
                action,
                &NSString::from_str(key),
            )
        };
        if let Some(target) = target {
            // SAFETY: the target is the app delegate, which outlives every menu.
            unsafe { item.setTarget(Some(target)) };
        }
        item
    }

    fn configured() -> bool {
        cordmic::config::path().is_ok_and(|path| path.exists())
    }

    // Accessory apps have no visible menu bar, but text fields still need an
    // Edit menu for Cmd-X, Cmd-C, Cmd-V, Cmd-A and Cmd-Z to work.
    fn install_edit_menu(mtm: MainThreadMarker) {
        let main = NSMenu::new(mtm);
        let edit = NSMenu::initWithTitle(NSMenu::alloc(mtm), ns_string!("Edit"));
        for (title, action, key) in [
            ("Undo", sel!(undo:), "z"),
            ("Cut", sel!(cut:), "x"),
            ("Copy", sel!(copy:), "c"),
            ("Paste", sel!(paste:), "v"),
            ("Select All", sel!(selectAll:), "a"),
        ] {
            // No target: AppKit sends these to the focused text field.
            add_item(&edit, title, Some(action), key, None);
        }
        let edit_item = NSMenuItem::new(mtm);
        edit_item.setSubmenu(Some(&edit));
        main.addItem(&edit_item);
        NSApplication::sharedApplication(mtm).setMainMenu(Some(&main));
    }

    // Send presses of our shortcut to the Discord thread as they happen.
    fn forward_shortcut(shortcut_id: Arc<AtomicU32>, commands: Sender<Command>) {
        thread::spawn(move || {
            while let Some(id) = hotkey::next_press() {
                if id != 0 && id == shortcut_id.load(Ordering::Relaxed) {
                    let _ = commands.send(Command::Toggle);
                }
            }
        });
    }

    // Claim the control socket. Right after stopping Cordmic 0.1's daemon,
    // wait briefly for it to exit and release the lock.
    fn claim_socket(waiting_for_legacy: bool) -> Option<control::Server> {
        let deadline = Instant::now()
            + if waiting_for_legacy {
                Duration::from_secs(3)
            } else {
                Duration::ZERO
            };
        loop {
            match control::bind() {
                Ok(Some(server)) => return Some(server),
                Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(200)),
                Ok(None) => return None,
                Err(err) => {
                    eprintln!("Error: {err}");
                    std::process::exit(1);
                }
            }
        }
    }

    // Re-execute on the new build after an upgrade replaces this executable.
    fn watch_for_upgrade() {
        let Ok(mut watcher) = cordmic::upgrade::Watcher::current() else {
            return;
        };
        thread::spawn(move || {
            loop {
                thread::sleep(cordmic::upgrade::CHECK_INTERVAL);
                if watcher.replaced(std::time::Instant::now()) {
                    eprintln!("A new Cordmic build was installed; restarting.");
                    let err = watcher.exec();
                    eprintln!("Could not restart on the new build: {err}");
                    return;
                }
            }
        });
    }

    pub fn run() {
        // main() always runs on the main thread; this cannot fail in practice.
        let Some(mtm) = MainThreadMarker::new() else {
            eprintln!("cordmic-menubar must run on the main thread");
            std::process::exit(1);
        };
        let legacy = cordmic::launch::remove_legacy_daemon().unwrap_or_else(|err| {
            eprintln!("Could not remove the old daemon agent: {err}");
            false
        });
        // One Cordmic per user: a second copy quits before showing anything.
        let Some(server) = claim_socket(legacy) else {
            eprintln!("Cordmic is already running.");
            return;
        };
        let (state_sender, states) = mpsc::channel();
        let (commands, command_receiver) = mpsc::channel();
        let spawned = thread::Builder::new()
            .name("discord".into())
            .spawn(move || {
                let connect = cordmic::setup::connect_saved;
                if let Err(err) = control::serve(server, connect, command_receiver, state_sender) {
                    eprintln!("Error: {err}");
                    std::process::exit(1);
                }
            });
        if let Err(err) = spawned {
            eprintln!("Error: could not start the Discord thread: {err}");
            std::process::exit(1);
        }
        let shortcut_id = Arc::new(AtomicU32::new(0));
        forward_shortcut(shortcut_id.clone(), commands.clone());
        watch_for_upgrade();
        let app = NSApplication::sharedApplication(mtm);
        app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
        let delegate = AppDelegate::new(mtm, states, commands, shortcut_id);
        app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        app.run();
    }
}

#[cfg(target_os = "macos")]
fn main() {
    macos::run();
}
