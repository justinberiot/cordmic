#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("cordmic-menubar is supported only on macOS");
    std::process::exit(1);
}

#[cfg(target_os = "macos")]
mod macos {
    use cordmic::control::{self, Action};
    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, ProtocolObject};
    use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send, sel};
    use objc2_app_kit::{
        NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate, NSImage, NSMenu,
        NSMenuItem, NSStatusBar, NSStatusItem,
    };
    use objc2_foundation::{
        MainThreadMarker, NSNotification, NSObject, NSObjectProtocol, NSString, NSTimer, ns_string,
    };
    use std::cell::OnceCell;
    use std::process::Command;
    use std::sync::Mutex;
    use std::sync::mpsc::{self, Receiver, Sender};
    use std::thread;
    use std::time::Duration;

    #[derive(Clone, Copy, Debug)]
    enum State {
        Connected(bool),
        Disconnected,
    }

    #[derive(Debug)]
    struct AppDelegateIvars {
        status_item: OnceCell<Retained<NSStatusItem>>,
        state_item: OnceCell<Retained<NSMenuItem>>,
        toggle_item: OnceCell<Retained<NSMenuItem>>,
        receiver: Mutex<Receiver<State>>,
        sender: Sender<State>,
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
                self.install_status_item();
                self.apply_state(State::Disconnected);
                unsafe {
                    NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(
                        0.1,
                        self,
                        sel!(pollState:),
                        None,
                        true,
                    );
                }
            }
        }

        impl AppDelegate {
            #[unsafe(method(pollState:))]
            fn poll_state(&self, _timer: &NSTimer) {
                let mut latest = None;
                if let Ok(receiver) = self.ivars().receiver.lock() {
                    while let Ok(state) = receiver.try_recv() {
                        latest = Some(state);
                    }
                }
                if let Some(state) = latest {
                    self.apply_state(state);
                }
            }

            #[unsafe(method(toggleMute:))]
            fn toggle_mute(&self, _sender: &AnyObject) {
                let sender = self.ivars().sender.clone();
                thread::spawn(move || match control::client(Action::Toggle) {
                    Ok(muted) => {
                        let _ = sender.send(State::Connected(muted));
                    }
                    Err(_) => {
                        let _ = sender.send(State::Disconnected);
                    }
                });
            }

            #[unsafe(method(openConfig:))]
            fn open_config(&self, _sender: &AnyObject) {
                if let Ok(path) = cordmic::config::path() {
                    let _ = Command::new("open").arg(path).spawn();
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
            receiver: Receiver<State>,
            sender: Sender<State>,
        ) -> Retained<Self> {
            let this = Self::alloc(mtm).set_ivars(AppDelegateIvars {
                status_item: OnceCell::new(),
                state_item: OnceCell::new(),
                toggle_item: OnceCell::new(),
                receiver: Mutex::new(receiver),
                sender,
            });
            unsafe { msg_send![super(this), init] }
        }

        fn install_status_item(&self) {
            let status_item = NSStatusBar::systemStatusBar().statusItemWithLength(-1.0);
            let menu = NSMenu::initWithTitle(NSMenu::alloc(self.mtm()), ns_string!("Cordmic"));
            let state_item = unsafe {
                menu.addItemWithTitle_action_keyEquivalent(
                    ns_string!("Discord disconnected"),
                    None,
                    ns_string!(""),
                )
            };
            state_item.setEnabled(false);
            let toggle_item = unsafe {
                menu.addItemWithTitle_action_keyEquivalent(
                    ns_string!("Toggle Mute"),
                    Some(sel!(toggleMute:)),
                    ns_string!(""),
                )
            };
            unsafe { toggle_item.setTarget(Some(self)) };
            menu.addItem(&NSMenuItem::separatorItem(self.mtm()));
            let config_item = unsafe {
                menu.addItemWithTitle_action_keyEquivalent(
                    ns_string!("Open Config"),
                    Some(sel!(openConfig:)),
                    ns_string!(""),
                )
            };
            unsafe { config_item.setTarget(Some(self)) };
            let quit_item = unsafe {
                menu.addItemWithTitle_action_keyEquivalent(
                    ns_string!("Quit Cordmic Menu"),
                    Some(sel!(quit:)),
                    ns_string!("q"),
                )
            };
            unsafe { quit_item.setTarget(Some(self)) };
            status_item.setMenu(Some(&menu));
            self.ivars().state_item.set(state_item).unwrap();
            self.ivars().toggle_item.set(toggle_item).unwrap();
            self.ivars().status_item.set(status_item).unwrap();
        }

        fn apply_state(&self, state: State) {
            let Some(status_item) = self.ivars().status_item.get() else {
                return;
            };
            let (symbol, description, state_title, toggle_title, enabled, fallback) = match state {
                State::Connected(true) => (
                    "waveform.slash",
                    "Discord microphone muted",
                    "Microphone: Muted",
                    "Unmute",
                    true,
                    "●",
                ),
                State::Connected(false) => (
                    "waveform",
                    "Discord microphone unmuted",
                    "Microphone: Unmuted",
                    "Mute",
                    true,
                    "○",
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

    fn watch(sender: Sender<State>) {
        thread::spawn(move || {
            loop {
                if control::watch(|muted| {
                    let _ = sender.send(State::Connected(muted));
                })
                .is_err()
                {
                    let _ = sender.send(State::Disconnected);
                }
                thread::sleep(Duration::from_secs(2));
            }
        });
    }

    pub fn run() {
        let mtm = MainThreadMarker::new().expect("cordmic-menubar must run on the main thread");
        let app = NSApplication::sharedApplication(mtm);
        app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
        let (sender, receiver) = mpsc::channel();
        watch(sender.clone());
        let delegate = AppDelegate::new(mtm, receiver, sender);
        app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        app.run();
    }
}

#[cfg(target_os = "macos")]
fn main() {
    macos::run();
}
