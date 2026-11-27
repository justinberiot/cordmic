use global_hotkey::{
    GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState,
    hotkey::{HotKey, Modifiers},
};
use std::error::Error;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

pub fn parse(spec: &str) -> Result<HotKey, Box<dyn Error>> {
    // Limit this interface to ordinary key combinations: media and modifier-only
    // shortcuts may use event taps and require macOS Input Monitoring permission.
    let key = spec
        .rsplit('+')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_uppercase();
    let ordinary_key = (key.len() == 1 && key.bytes().all(|b| b.is_ascii_alphanumeric()))
        || key
            .strip_prefix('F')
            .and_then(|n| n.parse::<u8>().ok())
            .is_some_and(|n| (1..=12).contains(&n));
    if !ordinary_key {
        return Err("hotkey must end in a letter, digit, or F1-F12".into());
    }
    let hotkey: HotKey = spec.parse()?;
    if !hotkey
        .mods
        .intersects(Modifiers::CONTROL | Modifiers::ALT | Modifiers::SUPER)
    {
        return Err("hotkey requires Ctrl, Alt, or Cmd plus a key".into());
    }
    Ok(hotkey)
}

/// The one global shortcut Cordmic registers. Carbon delivers its presses
/// through the application's event loop, so use this on the main thread of a
/// running NSApplication.
pub struct Hotkey {
    manager: GlobalHotKeyManager,
    current: Option<HotKey>,
    suspended: bool,
    // The ID the press forwarder accepts; 0 while nothing is registered.
    active_id: Arc<AtomicU32>,
}

impl std::fmt::Debug for Hotkey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Hotkey")
            .field("current", &self.current.map(|hotkey| hotkey.id()))
            .field("suspended", &self.suspended)
            .finish()
    }
}

impl Hotkey {
    pub fn new(active_id: Arc<AtomicU32>) -> Result<Self, Box<dyn Error>> {
        Ok(Self {
            manager: GlobalHotKeyManager::new()?,
            current: None,
            suspended: false,
            active_id,
        })
    }

    /// Switch to `spec` (None: no shortcut) and make it active, ending any
    /// suspension. If `spec` cannot be registered, the previous shortcut is
    /// registered again and the error says why.
    pub fn set(&mut self, spec: Option<&str>) -> Result<(), Box<dyn Error>> {
        let next = spec.map(parse).transpose()?;
        let previous = self.current;
        if !self.suspended
            && let Some(previous) = previous
        {
            let _ = self.manager.unregister(previous);
        }
        self.suspended = false;
        let registered = match (next, spec) {
            (Some(hotkey), Some(spec)) => self.manager.register(hotkey).map_err(|err| {
                format!(
                    "{} is already in use by another app ({err}).",
                    crate::shortcut::display(spec)
                )
            }),
            _ => Ok(()),
        };
        match registered {
            Ok(()) => self.current = next,
            Err(_) => {
                self.current = previous.filter(|hotkey| self.manager.register(*hotkey).is_ok());
            }
        }
        self.publish();
        Ok(registered?)
    }

    /// Stop the shortcut from firing, so its keys reach a shortcut recorder.
    /// `set` makes it active again.
    pub fn suspend(&mut self) {
        if !self.suspended {
            if let Some(hotkey) = self.current {
                let _ = self.manager.unregister(hotkey);
            }
            self.suspended = true;
            self.publish();
        }
    }

    fn publish(&self) {
        let id = match self.current {
            Some(hotkey) if !self.suspended => hotkey.id(),
            _ => 0,
        };
        self.active_id.store(id, Ordering::Relaxed);
    }
}

/// Block until the next press of any registered shortcut; returns its ID.
/// Compare it with the `active_id` given to `Hotkey::new`.
/// None once the event channel closes.
pub fn next_press() -> Option<u32> {
    loop {
        let event = GlobalHotKeyEvent::receiver().recv().ok()?;
        if event.state == HotKeyState::Pressed {
            return Some(event.id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn accepts_only_ordinary_modified_keys() {
        assert!(parse("Ctrl+Alt+M").is_ok());
        assert!(parse("Cmd+Shift+F12").is_ok());
        for invalid in [
            "M",
            "Shift+M",
            "Ctrl",
            "Ctrl+MediaPlayPause",
            "Ctrl+F13",
            "Ctrl+Alt+",
        ] {
            assert!(parse(invalid).is_err(), "{invalid}");
        }
    }
}
