#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("cordmic-menubar is supported only on macOS");
    std::process::exit(1);
}

#[cfg(target_os = "macos")]
mod settings;

#[cfg(target_os = "macos")]
mod macos {
    //! Cordmic itself: the status item, Settings and the global shortcut on the
    //! main thread; the Discord connection and control socket on the
    //! "discord" thread; and a thread that forwards shortcut presses to it.
    use crate::settings::{self, Event, SettingsWindow, Tab};
    use block2::RcBlock;
    use cordmic::control::{self, Command, Notice, State};
    use cordmic::hotkey::{self, Hotkey};
    use cordmic::shortcut::{self, Effect, Input, Mods, Recorder};
    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, ProtocolObject, Sel};
    use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send, sel};
    use objc2_app_kit::{
        NSAlert, NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate, NSEvent,
        NSEventMask, NSEventModifierFlags, NSEventType, NSImage, NSMenu, NSMenuItem, NSStatusBar,
        NSStatusItem,
    };
    use objc2_foundation::{
        MainThreadMarker, NSNotification, NSObject, NSObjectProtocol, NSString, NSTimer, ns_string,
    };
    use std::cell::{Cell, OnceCell, RefCell};
    use std::ptr::{self, NonNull};
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use std::sync::mpsc::{self, Receiver, Sender};
    use std::sync::{Arc, Mutex};
    use std::thread;
    use std::time::{Duration, Instant};

    #[derive(Debug)]
    struct AppDelegateIvars {
        status_item: OnceCell<Retained<NSStatusItem>>,
        // The menu's first item: Mute or Unmute with the shortcut, Set Up
        // Cordmic… before setup, or Waiting for Discord.
        action_item: OnceCell<Retained<NSMenuItem>>,
        notices: Mutex<Receiver<Notice>>,
        commands: Sender<Command>,
        state: Cell<State>,
        // None if the hotkey manager could not start; the menu says so.
        hotkey: RefCell<Option<Hotkey>>,
        shortcut_error: RefCell<Option<String>>,
        recorder: RefCell<Recorder>,
        // The key monitor while the recorder listens.
        key_monitor: RefCell<Option<Retained<AnyObject>>>,
        settings: OnceCell<SettingsWindow>,
        events: Mutex<Receiver<Event>>,
        event_sender: Sender<Event>,
        // Settings › General › Mute Discord while dictating with Hex.
        mute_while_dictating: Arc<AtomicBool>,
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
                install_main_menu(self.mtm());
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
                self.apply_saved_shortcut();
                if !configured() {
                    self.show_settings();
                }
            }

            // Opening Cordmic.app while it runs (Finder, Spotlight) shows
            // Settings, the way a Mac app comes forward when reopened.
            #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
            fn should_handle_reopen(&self, _app: &NSApplication, _visible: bool) -> bool {
                self.show_settings();
                false
            }
        }

        impl AppDelegate {
            #[unsafe(method(pollState:))]
            fn poll_state(&self, _timer: &NSTimer) {
                let mut notices = Vec::new();
                if let Ok(receiver) = self.ivars().notices.lock() {
                    notices.extend(receiver.try_iter());
                }
                let mut latest = None;
                for notice in notices {
                    match notice {
                        Notice::State(state) => latest = Some(state),
                        Notice::ShowSettings => self.show_settings(),
                    }
                }
                if let Some(state) = latest {
                    self.apply_state(state);
                }
                let mut events = Vec::new();
                if let Ok(receiver) = self.ivars().events.lock() {
                    events.extend(receiver.try_iter());
                }
                for event in events {
                    self.apply_event(event);
                }
                // Clicking away while recording must not leave the shortcut off.
                let window_key = self.ivars().settings.get().is_some_and(SettingsWindow::is_key);
                if !window_key && self.ivars().recorder.borrow().is_listening() {
                    self.record(Input::FocusLost);
                }
            }

            #[unsafe(method(showSettings:))]
            fn show_settings_action(&self, _sender: &AnyObject) {
                self.show_settings();
            }

            #[unsafe(method(showGeneral:))]
            fn show_general(&self, _sender: &AnyObject) {
                self.settings().select(Tab::General);
            }

            #[unsafe(method(showDiscord:))]
            fn show_discord(&self, _sender: &AnyObject) {
                self.settings().select(Tab::Discord);
            }

            #[unsafe(method(openPortal:))]
            fn open_portal(&self, _sender: &AnyObject) {
                open(&["/usr/bin/open", settings::PORTAL_URL]);
            }

            #[unsafe(method(copyRedirect:))]
            fn copy_redirect(&self, _sender: &AnyObject) {
                settings::copy_redirect();
            }

            #[unsafe(method(authorize:))]
            fn authorize(&self, _sender: &AnyObject) {
                if let Some((id, secret)) =
                    self.ivars().settings.get().and_then(SettingsWindow::begin)
                {
                    settings::authorize(id, secret, self.ivars().event_sender.clone());
                }
            }

            #[unsafe(method(recordShortcut:))]
            fn record_shortcut(&self, _sender: &AnyObject) {
                self.record(Input::Click);
            }

            #[unsafe(method(toggleLogin:))]
            fn toggle_login(&self, _sender: &AnyObject) {
                if let Some(window) = self.ivars().settings.get() {
                    window.set_login_enabled(false);
                    settings::set_login(window.login_requested(), self.ivars().event_sender.clone());
                }
            }

            #[unsafe(method(toggleDictationMute:))]
            fn toggle_dictation_mute(&self, _sender: &AnyObject) {
                let Some(window) = self.ivars().settings.get() else {
                    return;
                };
                let on = window.dictation_mute_requested();
                match cordmic::config::set_mute_while_dictating(on) {
                    Ok(()) => self.ivars().mute_while_dictating.store(on, Ordering::Relaxed),
                    Err(err) => eprintln!("Could not save the setting: {err}"),
                }
                window.reload_dictation_mute();
            }

            #[unsafe(method(showConfig:))]
            fn show_config(&self, _sender: &AnyObject) {
                if let Ok(path) = cordmic::config::path() {
                    let path = path.to_string_lossy();
                    open(&["/usr/bin/open", "-R", &path]);
                }
            }

            #[unsafe(method(toggleMute:))]
            fn toggle_mute(&self, _sender: &AnyObject) {
                if configured() {
                    let _ = self.ivars().commands.send(Command::Toggle);
                } else {
                    self.show_settings();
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
            notices: Receiver<Notice>,
            commands: Sender<Command>,
            hotkey: Option<Hotkey>,
            mute_while_dictating: Arc<AtomicBool>,
        ) -> Retained<Self> {
            let (event_sender, events) = mpsc::channel();
            let this = Self::alloc(mtm).set_ivars(AppDelegateIvars {
                status_item: OnceCell::new(),
                action_item: OnceCell::new(),
                notices: Mutex::new(notices),
                commands,
                state: Cell::new(State::Disconnected),
                hotkey: RefCell::new(hotkey),
                shortcut_error: RefCell::new(None),
                recorder: RefCell::new(Recorder::default()),
                key_monitor: RefCell::new(None),
                settings: OnceCell::new(),
                events: Mutex::new(events),
                event_sender,
                mute_while_dictating,
            });
            // SAFETY: NSObject's designated initialiser, called once on the
            // allocation whose ivars were just set.
            unsafe { msg_send![super(this), init] }
        }

        fn install_status_item(&self) {
            let status_item = NSStatusBar::systemStatusBar().statusItemWithLength(-1.0);
            let menu = NSMenu::initWithTitle(NSMenu::alloc(self.mtm()), ns_string!("Cordmic"));
            // Enabled state is set by hand: "Waiting for Discord" has an
            // action but must stay disabled.
            menu.setAutoenablesItems(false);
            let action_item = add_item(
                &menu,
                "Waiting for Discord",
                Some(sel!(toggleMute:)),
                "",
                Some(self),
            );
            menu.addItem(&NSMenuItem::separatorItem(self.mtm()));
            add_item(
                &menu,
                "Settings…",
                Some(sel!(showSettings:)),
                ",",
                Some(self),
            );
            add_item(&menu, "Quit Cordmic", Some(sel!(quit:)), "q", Some(self));
            status_item.setMenu(Some(&menu));
            // Installed once, at launch.
            let _ = self.ivars().action_item.set(action_item);
            let _ = self.ivars().status_item.set(status_item);
        }

        fn settings(&self) -> &SettingsWindow {
            self.ivars()
                .settings
                .get_or_init(|| SettingsWindow::new(self.mtm(), self))
        }

        // Open on Discord until Cordmic is set up, then on General.
        fn show_settings(&self) {
            let window = self.settings();
            window.reload();
            window.set_connection(self.ivars().state.get());
            self.refresh_recorder();
            let tab = if configured() {
                Tab::General
            } else {
                Tab::Discord
            };
            window.show(self.mtm(), tab);
        }

        fn saved_shortcut() -> Option<String> {
            cordmic::config::load()
                .ok()
                .and_then(|config| config.shortcut)
        }

        // Register the shortcut config.toml names (at launch, after setup).
        fn apply_saved_shortcut(&self) {
            let spec = Self::saved_shortcut();
            let result = match self.ivars().hotkey.borrow_mut().as_mut() {
                Some(hotkey) => hotkey.set(spec.as_deref()),
                None => Err("global shortcuts are unavailable".into()),
            };
            if let Err(ref err) = result {
                eprintln!("Shortcut unavailable: {err}");
            }
            *self.ivars().shortcut_error.borrow_mut() = result.err().map(|err| err.to_string());
            self.refresh_action_item();
        }

        // The first menu item says what it does, which shows the state, and
        // shows the shortcut beside it, as Hex and Spaceman do.
        fn refresh_action_item(&self) {
            let Some(item) = self.ivars().action_item.get() else {
                return;
            };
            let state = self.ivars().state.get();
            let (title, enabled) = match state {
                _ if !configured() => ("Set Up Cordmic…", true),
                State::Connected { muted: true } => ("Unmute", true),
                State::Connected { muted: false } => ("Mute", true),
                State::Disconnected => ("Waiting for Discord", false),
            };
            item.setTitle(&NSString::from_str(title));
            item.setEnabled(enabled);
            // Only a working shortcut is shown; Settings explains a broken one.
            let chord = Self::saved_shortcut()
                .filter(|_| self.ivars().shortcut_error.borrow().is_none())
                .filter(|_| matches!(state, State::Connected { .. }))
                .and_then(|spec| shortcut::Chord::parse(&spec));
            match chord {
                Some(chord) => {
                    item.setKeyEquivalent(&NSString::from_str(&chord.key_equivalent()));
                    let mut mask = NSEventModifierFlags::empty();
                    for (held, flag) in [
                        (chord.mods.control, NSEventModifierFlags::Control),
                        (chord.mods.option, NSEventModifierFlags::Option),
                        (chord.mods.shift, NSEventModifierFlags::Shift),
                        (chord.mods.command, NSEventModifierFlags::Command),
                    ] {
                        if held {
                            mask |= flag;
                        }
                    }
                    item.setKeyEquivalentModifierMask(mask);
                }
                None => item.setKeyEquivalent(ns_string!("")),
            }
        }

        fn refresh_recorder(&self) {
            let Some(window) = self.ivars().settings.get() else {
                return;
            };
            if !configured() {
                return;
            }
            let recorder = self.ivars().recorder.borrow();
            let spec = Self::saved_shortcut();
            let error = self.ivars().shortcut_error.borrow();
            let listening = recorder.is_listening();
            let message = recorder
                .message()
                .or(if listening { None } else { error.as_deref() });
            window.set_recorder(&recorder.title(spec.as_deref()), message, listening);
        }

        /// Feed the shortcut recorder and carry out what it asks. Returns
        /// whether it used the input.
        fn record(&self, input: Input) -> bool {
            let effect = self.ivars().recorder.borrow_mut().step(input);
            let consumed = match effect {
                Effect::Pass => false,
                Effect::Consumed => true,
                Effect::Listen => {
                    if let Some(hotkey) = self.ivars().hotkey.borrow_mut().as_mut() {
                        hotkey.suspend();
                    }
                    self.start_key_monitor();
                    true
                }
                Effect::Stop => {
                    self.stop_key_monitor();
                    self.apply_saved_shortcut();
                    true
                }
                Effect::Propose(chord) => {
                    self.propose(chord.map(shortcut::Chord::spec));
                    true
                }
            };
            self.refresh_recorder();
            consumed
        }

        // Register the recorded shortcut, then save it. A shortcut that cannot
        // be registered is not saved, and the recorder keeps listening.
        fn propose(&self, spec: Option<String>) {
            let registered = match self.ivars().hotkey.borrow_mut().as_mut() {
                Some(hotkey) => hotkey.set(spec.as_deref()),
                None => Err("global shortcuts are unavailable".into()),
            };
            let result = registered.and_then(|()| cordmic::config::set_shortcut(spec));
            match result {
                Ok(()) => {
                    self.ivars().recorder.borrow_mut().accepted();
                    *self.ivars().shortcut_error.borrow_mut() = None;
                    self.stop_key_monitor();
                    self.refresh_action_item();
                }
                Err(err) => {
                    // `set` restored the previous shortcut; keep it off while
                    // the recorder listens again.
                    if let Some(hotkey) = self.ivars().hotkey.borrow_mut().as_mut() {
                        hotkey.suspend();
                    }
                    self.ivars().recorder.borrow_mut().refused(err.to_string());
                }
            }
        }

        // While recording, see key presses before AppKit does, so ⌘ chords
        // reach the recorder instead of the menus.
        fn start_key_monitor(&self) {
            if self.ivars().key_monitor.borrow().is_some() {
                return;
            }
            let this: Retained<AppDelegate> = objc2::Message::retain(self);
            let handler = RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
                // SAFETY: AppKit passes a valid event for the duration of the call.
                let ns_event = unsafe { event.as_ref() };
                if this.record_event(ns_event) {
                    ptr::null_mut()
                } else {
                    event.as_ptr()
                }
            });
            // SAFETY: the handler returns either the event it was given or null,
            // as the monitor API requires.
            let monitor = unsafe {
                NSEvent::addLocalMonitorForEventsMatchingMask_handler(
                    NSEventMask::KeyDown | NSEventMask::FlagsChanged,
                    &handler,
                )
            };
            *self.ivars().key_monitor.borrow_mut() = monitor;
        }

        fn stop_key_monitor(&self) {
            if let Some(monitor) = self.ivars().key_monitor.borrow_mut().take() {
                // SAFETY: `monitor` is the object addLocalMonitor… returned.
                unsafe { NSEvent::removeMonitor(&monitor) };
            }
        }

        fn record_event(&self, event: &NSEvent) -> bool {
            let mods = mods(event.modifierFlags());
            match event.r#type() {
                NSEventType::FlagsChanged => self.record(Input::Modifiers(mods)),
                NSEventType::KeyDown if event.isARepeat() => true,
                NSEventType::KeyDown => self.record(Input::Key {
                    code: event.keyCode(),
                    mods,
                }),
                _ => false,
            }
        }

        fn apply_event(&self, event: Event) {
            if let Some(window) = self.ivars().settings.get() {
                window.apply(&event);
            }
            match event {
                Event::Authorized { first } => {
                    // Connect with the credentials just saved.
                    let _ = self.ivars().commands.send(Command::Reconnect);
                    self.apply_saved_shortcut();
                    self.refresh_recorder();
                    if first {
                        if let Some(window) = self.ivars().settings.get() {
                            window.close();
                        }
                        self.confirm_setup();
                    }
                }
                Event::LoginItem(result) => {
                    if let Some(window) = self.ivars().settings.get() {
                        window.reload_login(result.err().as_deref());
                    }
                }
                Event::Status(_) | Event::Failed(_) => {}
            }
        }

        fn confirm_setup(&self) {
            let how = match Self::saved_shortcut() {
                Some(spec) => format!(
                    "Press {} or use this menu bar icon",
                    shortcut::display(&spec)
                ),
                None => "Use this menu bar icon".to_string(),
            };
            let login = if cordmic::launch::starts_at_login() {
                "Cordmic starts at login. "
            } else {
                ""
            };
            let alert = NSAlert::new(self.mtm());
            alert.setMessageText(ns_string!("Cordmic is ready"));
            alert.setInformativeText(&NSString::from_str(&format!(
                "{how} to mute and unmute Discord. {login}Change the shortcut in Settings."
            )));
            #[allow(deprecated)]
            NSApplication::sharedApplication(self.mtm()).activateIgnoringOtherApps(true);
            alert.runModal();
        }

        fn apply_state(&self, state: State) {
            self.ivars().state.set(state);
            if let Some(window) = self.ivars().settings.get() {
                window.set_connection(state);
            }
            let Some(status_item) = self.ivars().status_item.get() else {
                return;
            };
            self.refresh_action_item();
            let (symbol, description, fallback) = match state {
                State::Connected { muted: true } => {
                    ("waveform.slash", "Discord microphone muted", "●")
                }
                State::Connected { muted: false } => {
                    ("waveform", "Discord microphone unmuted", "○")
                }
                State::Disconnected if !configured() => {
                    ("exclamationmark.circle", "Cordmic is not set up", "!")
                }
                State::Disconnected => ("exclamationmark.circle", "Discord disconnected", "!"),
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
        }
    }

    fn mods(flags: NSEventModifierFlags) -> Mods {
        Mods {
            control: flags.contains(NSEventModifierFlags::Control),
            option: flags.contains(NSEventModifierFlags::Option),
            shift: flags.contains(NSEventModifierFlags::Shift),
            command: flags.contains(NSEventModifierFlags::Command),
        }
    }

    fn open(command: &[&str]) {
        let Some((program, args)) = command.split_first() else {
            return;
        };
        let opened = std::process::Command::new(program).args(args).status();
        if !opened.is_ok_and(|status| status.success()) {
            eprintln!("Could not run {}", command.join(" "));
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
        // implemented by `target` (AppDelegate) or by AppKit's responders.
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

    // Accessory apps show no menu bar, but key equivalents still come from the
    // main menu: Edit for the text fields, ⌘W to close Settings.
    fn install_main_menu(mtm: MainThreadMarker) {
        let main = NSMenu::new(mtm);
        for (title, items) in [
            (
                "Edit",
                &[
                    ("Undo", sel!(undo:), "z"),
                    ("Cut", sel!(cut:), "x"),
                    ("Copy", sel!(copy:), "c"),
                    ("Paste", sel!(paste:), "v"),
                    ("Select All", sel!(selectAll:), "a"),
                ][..],
            ),
            ("Window", &[("Close", sel!(performClose:), "w")][..]),
        ] {
            let submenu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(title));
            for &(item, action, key) in items {
                // No target: AppKit sends these to the first responder.
                add_item(&submenu, item, Some(action), key, None);
            }
            let holder = NSMenuItem::new(mtm);
            holder.setSubmenu(Some(&submenu));
            main.addItem(&holder);
        }
        NSApplication::sharedApplication(mtm).setMainMenu(Some(&main));
    }

    // Send presses of our shortcut to the Discord thread as they happen.
    fn forward_shortcut(active_id: Arc<AtomicU32>, commands: Sender<Command>) {
        thread::spawn(move || {
            while let Some(id) = hotkey::next_press() {
                if id != 0 && id == active_id.load(Ordering::Relaxed) {
                    let _ = commands.send(Command::Toggle);
                }
            }
        });
    }

    // Follow Hex's state and tell the Discord thread when dictation starts
    // and stops, while the setting is on.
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
                if watcher.replaced(Instant::now()) {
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
        // One Cordmic per user. Opening it again shows the running one's
        // Settings, the way a Mac app comes forward when reopened.
        let Some(server) = claim_socket(legacy) else {
            if control::client(control::Action::Settings).is_err() {
                eprintln!("Cordmic is already running.");
            }
            return;
        };
        let (notice_sender, notices) = mpsc::channel();
        let (commands, command_receiver) = mpsc::channel();
        let spawned = thread::Builder::new()
            .name("discord".into())
            .spawn(move || {
                let connect = cordmic::setup::connect_saved;
                if let Err(err) = control::serve(server, connect, command_receiver, notice_sender) {
                    eprintln!("Error: {err}");
                    std::process::exit(1);
                }
            });
        if let Err(err) = spawned {
            eprintln!("Error: could not start the Discord thread: {err}");
            std::process::exit(1);
        }
        let active_id = Arc::new(AtomicU32::new(0));
        forward_shortcut(active_id.clone(), commands.clone());
        let mute_while_dictating = Arc::new(AtomicBool::new(
            cordmic::config::load().is_ok_and(|config| config.mute_while_dictating),
        ));
        watch_dictation(mute_while_dictating.clone(), commands.clone());
        watch_for_upgrade();
        let app = NSApplication::sharedApplication(mtm);
        app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
        let hotkey = Hotkey::new(active_id)
            .map_err(|err| eprintln!("Global shortcuts are unavailable: {err}"))
            .ok();
        let delegate = AppDelegate::new(mtm, notices, commands, hotkey, mute_while_dictating);
        app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        app.run();
    }
}

#[cfg(target_os = "macos")]
fn main() {
    macos::run();
}
