use global_hotkey::{
    GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState,
    hotkey::{HotKey, Modifiers},
};
use std::error::Error;

/// A registered global shortcut. Carbon delivers its presses through the
/// application's event loop, so register it on the main thread of a running
/// NSApplication. It stays registered until dropped.
pub struct Shortcut {
    _manager: GlobalHotKeyManager,
    id: u32,
}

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

impl std::fmt::Debug for Shortcut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Shortcut").field("id", &self.id).finish()
    }
}

impl Shortcut {
    pub fn register(spec: &str) -> Result<Self, Box<dyn Error>> {
        let hotkey = parse(spec)?;
        let manager = GlobalHotKeyManager::new()?;
        manager.register(hotkey).map_err(|err| {
            format!("could not register shortcut {spec} (perhaps another app uses it): {err}")
        })?;
        Ok(Self {
            _manager: manager,
            id: hotkey.id(),
        })
    }

    pub fn id(&self) -> u32 {
        self.id
    }
}

/// Block until the next press of any registered shortcut; returns its ID.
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
