# Cordmic

A macOS menu-bar app that reads and changes Discord's self-mute through Discord's local RPC, plus a CLI for scripting it. One crate, two binaries, both inside `Cordmic.app/Contents/MacOS/`: `cordmic-menubar` is Cordmic (one process does everything), `cordmic` is a thin client of its control socket. README describes user behaviour; this file is the engineering contract.

## Map

- `src/bin/cordmic-menubar/main.rs`: Cordmic. Main thread: status item, menu, Edit menu, global shortcut. The `discord` thread runs `control::serve`. A third thread forwards shortcut presses to it; channels carry commands in and state out. Also the single-instance check and the upgrade restart.
- `src/bin/cordmic-menubar/glyph.rs`: the menu bar icon, drawn as vector paths (template image, 18 pt): unmuted, muted (slashed), asleep (eyes closed). `assets/AppIcon.png` is the 1024 px app icon master; `build-app.sh` turns it into `AppIcon.icns`.
- `src/bin/cordmic-menubar/settings.rs`: the Settings window (⌘,), also first-run setup. A sidebar with two pages: General (shortcut recorder's control, Launch at login, config file) and Discord (connection and Authorize, application, setup steps). `settings/widgets.rs` holds its layout tokens and the page/card/row builders, after Spaceman's design system: change a size by changing a token. It only draws and reads controls; slow work (Discord, Keychain, launchctl) runs on background threads that report `Event`s.
- `src/bin/cordmic-menubar/keycaps.rs`: the shortcut recorder's face, drawn as a button image: the shortcut as keys, or a prompt while listening.
- `src/ui.rs`: what the menu and Settings say in each state, without AppKit, so it is tested on any system. Put new wording and state decisions here; the app only draws them.
- `src/shortcut.rs`: shortcuts as stored (`Ctrl+Alt+M`) and shown (`⌃⌥M`), physical key codes, and the recorder state machine (`Recorder::step` returns `Effect`s the delegate carries out).
- `src/control.rs`: the engine. `bind` claims the socket and lock (one Cordmic per user), `serve` owns the `Link` (the Discord session, reconnect with backoff) and answers the control socket's newline-JSON protocol; also the client side the CLI uses.
- `src/setup.rs`: connecting with saved credentials (`connect_saved`), and first-run setup (wait for Discord, check the Application ID, authorize, save).
- `src/session.rs`, `src/rpc.rs`, `src/ipc.rs`: Discord RPC over its IPC socket (framing, handshake, commands, non-blocking polling).
- `src/auth.rs`, `src/config.rs`: OAuth token exchange and refresh, Keychain items, `config.toml` (`Saved` tells a missing one from a broken one).
- `src/launch.rs`: the login item (one LaunchAgent, `local.cordmic.menubar`), the Homebrew `opt` path, app-bundle detection.
- `src/dictation.rs`: muting while Hex dictates. `HexLog` follows Hex's internal `live.ndjson` state lines (from its end; handles Hex trimming the file; treats a Hex whose process is gone as not dictating). `AutoMute` is the state machine that mutes and restores only what it changed; the Discord thread runs it on `Command::Dictation`, fed by a 100 ms watcher thread in the app.
- `src/upgrade.rs`: restarts the running app on the new build after its executable is replaced, always as a new process: re-executing in place loses the menu bar item.
- `src/hotkey.rs`: shortcut parsing and the one `Hotkey` (global-hotkey; AppKit's event loop delivers the presses): switch with fallback to the previous shortcut, suspend while recording.
- `src/main.rs`: the `cordmic` CLI (`status`, `mute`, `unmute`, `toggle`, `watch`, `doctor`, `launch install|uninstall`).
- `scripts/build-app.sh`, `scripts/install-app.sh`: build and install `Cordmic.app`. `build-app.sh` signs with the "Cordmic Self-Signed" identity when `scripts/create-signing-identity.sh` has created it (a stable signature keeps Keychain "Always Allow" across builds, after Tinycast's approach), else ad-hoc. It finds the login Keychain from the account, not `HOME`, because Homebrew builds with a temporary `HOME`. The Homebrew formula lives in the separate `homebrew-tap` repository and runs `build-app.sh`.

## Commands

`scripts/check` is the gate: formatting, Clippy with warnings as errors, and every test. Done means it passes on a Mac. The crate is macOS-only: on Linux only `cargo test --lib` builds.

## Rules

- **Never crash.** Discord's replies, control-socket requests and `config.toml` are untrusted. Return `Result`; no `unwrap`, `expect`, `panic!` or `todo!` outside tests (the crate's lints warn, and `scripts/check` makes warnings errors). Bound reads and allocations sized by input.
- **Avoid `unsafe`; justify what remains.** Use std or `rustix` for system calls (there is no `libc` dependency). What is left is Carbon FFI in `hotkey.rs` and AppKit calls objc2 cannot check (target-action selectors, window ownership). Every `unsafe` block carries a `// SAFETY:` comment saying why it is sound (`undocumented_unsafe_blocks` is denied); prefer one small wrapper over repeating a call (the menu bar's `add_item`).
- **Cordmic outlives Discord.** Discord being closed, restarting or rejecting a command never ends the process: drop the session and reconnect with backoff (2 s doubling to 60 s). Log a disconnect once per state change, not once per attempt. A missing or taken shortcut is shown in the menu, not fatal. Exit only on control-socket failure, or quietly when another Cordmic already runs.
- **Explicit state machines.** Behaviour with modes (connection, reconnect timing, setup progress) is one `enum` whose variants carry only their own data, plus methods that take the current time as an argument so tests can drive them. No clusters of booleans and `Option`s that encode a mode.
- **Settings apply at once.** No Save button: a recorded shortcut is registered first and saved only if that succeeds; the login item changes when toggled. Refuse with a reason and keep the previous value rather than leave a half-applied change.
- **AppKit stays on the main thread; Discord I/O never runs on it.** Other threads talk to it over channels, which `pollState:` drains. Register the shortcut on the main thread.
- **Add each dependency with a one-line reason** above it in `Cargo.toml`.

## Security invariants

- The run directory (`~/Library/Application Support/cordmic/run`) is mode `0700` and owned by the user; the control socket and lock are `0600`. Refuse a shared or redirected directory rather than repair it.
- The Client Secret stays in the app's memory between Settings and the Keychain, and Settings never shows the saved one. Never put it in process arguments, logs, error messages or events, and keep token responses and HTTP error bodies out of errors (`auth.rs`).
- Only `cordmic-menubar` reads or writes Keychain items; the `cordmic` CLI never does. Keychain access lists are per executable, so another executable touching them makes macOS prompt.
- Control requests are bounded (4 KiB, timeouts) and limited to 64 watchers.

## Compatibility

During an upgrade, the app and the CLI can briefly be different builds. Keep the control protocol additive: new reply fields get `#[serde(default)]`, existing request and reply shapes keep their meaning, and an unknown action is an error reply, not a dropped connection. Keep LaunchAgent labels, the run directory and the config path stable, or migrate them.

## Testing safely

- Only one Cordmic runs per user: quit the installed one before running a development build, which otherwise quits at once.
- Don't overwrite the user's real `config.toml` or Keychain items to test something. Test logic with the in-process fakes (`control.rs` tests use a fake Discord over a socket pair).
- Don't uninstall, reinstall or kickstart the user's installed agent unless asked.

## Docs and commits

- Update README in the same change when menu labels, setup steps, CLI commands, config keys, paths or install, upgrade and uninstall behaviour change. Verify each command and label against the source.
- One focused commit per change. The message says what changed, why, and how it was verified.
