//! Cordmic itself. `state` holds what the app knows and does, `view` draws
//! Settings from it, `tray` the menu bar item, and `mac` connects them to the
//! system. `preview` runs the same UI on made-up data, for headless renders.
#![forbid(unsafe_code)]
// Elsewhere only the preview and the tests run.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

mod icons;
mod keycaps;
#[cfg(target_os = "macos")]
mod mac;
mod motion;
#[cfg(any(debug_assertions, test))]
mod preview;
mod state;
#[cfg(test)]
mod tests;
mod tray;
mod view;

fn main() {
    // Cordmic takes no arguments. In a debug build, any argument starts the
    // preview, which touches no config, Keychain item, socket or Discord.
    #[cfg(debug_assertions)]
    if std::env::args_os().len() > 1 {
        preview::run();
        return;
    }
    #[cfg(target_os = "macos")]
    mac::run();
    #[cfg(not(target_os = "macos"))]
    {
        eprintln!("Cordmic runs only on macOS. Debug builds can preview Settings with --snap.");
        std::process::exit(1);
    }
}
