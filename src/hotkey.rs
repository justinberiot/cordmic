use global_hotkey::{
    GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState,
    hotkey::{HotKey, Modifiers},
};
use std::error::Error;
use std::ffi::c_void;
use std::ptr;

// global-hotkey registers with Carbon's application event target. A bare
// CFRunLoop does not dequeue and dispatch Carbon events for a CLI process.
#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn ReceiveNextEvent(
        count: u32,
        types: *const c_void,
        timeout: f64,
        pull: u8,
        event: *mut *mut c_void,
    ) -> i32;
    fn GetEventDispatcherTarget() -> *mut c_void;
    fn SendEventToEventTarget(event: *mut c_void, target: *mut c_void) -> i32;
    fn ReleaseEvent(event: *mut c_void);
}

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

impl Shortcut {
    pub fn register(spec: &str) -> Result<Self, Box<dyn Error>> {
        let hotkey = parse(spec)?;
        let manager = GlobalHotKeyManager::new()?;
        manager.register(hotkey).map_err(|err| {
            format!("could not register hotkey {spec} (perhaps another app uses it): {err}")
        })?;
        Ok(Self {
            _manager: manager,
            id: hotkey.id(),
        })
    }

    pub fn pressed(&self) -> bool {
        let mut pressed = false;
        while let Ok(event) = GlobalHotKeyEvent::receiver().try_recv() {
            if event.id == self.id && event.state == HotKeyState::Pressed {
                pressed = true;
            }
        }
        pressed
    }

    pub fn pump(&self) -> Result<(), Box<dyn Error>> {
        let mut event = ptr::null_mut();
        // Carbon's ReceiveNextEvent waits up to 50 ms, leaving time to serve
        // local control requests on the same thread.
        let status = unsafe { ReceiveNextEvent(0, ptr::null(), 0.05, 1, &mut event) };
        match status {
            0 => {
                let dispatch = unsafe { SendEventToEventTarget(event, GetEventDispatcherTarget()) };
                unsafe { ReleaseEvent(event) };
                // -9874 = eventNotHandledErr; unrelated events need no handler.
                if dispatch != 0 && dispatch != -9874 {
                    return Err(format!("Carbon event dispatch failed ({dispatch})").into());
                }
            }
            // -9875 = eventLoopTimedOutErr; no events this interval.
            -9875 => {}
            other => return Err(format!("Carbon event receive failed ({other})").into()),
        }
        Ok(())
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
