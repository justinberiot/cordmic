# Cordmic

A macOS menu-bar app that reads and changes Discord's self-mute through Discord's local RPC, plus a CLI for scripting it. One crate, two binaries, both inside `Cordmic.app/Contents/MacOS/`: `cordmic-menubar` is Cordmic (one process does everything), `cordmic` is a thin client of its control socket. README describes user behaviour; this file is the engineering contract.

## Map

- `src/bin/cordmic-menubar/`: Cordmic, on [Rune](https://github.com/anomalyco/rune).
  - `state.rs`: `App`, what the app knows and does about each input. It reaches the system only through the `Services` trait.
  - `view.rs`: the Settings window (⌘,), also first-run setup, as a function of `App`. A sidebar with two pages: General (shortcut recorder, Hex, Launch at login, config file) and Discord (connection and Authorize, application, setup steps). Its layout tokens follow Spaceman's design system: change a size by changing a token.
  - `keycaps.rs`: a shortcut drawn as keys. `motion.rs`: every spring and transition; new elements may fade in, but nothing fades out (it says why).
  - `tray.rs`: the menu, and the menu bar icon as SVG (template image, 18 pt): unmuted, muted (slashed), asleep (eyes closed). `icons.rs`: Settings' icons. `assets/AppIcon.png` is the 1024 px app icon master; `build-app.sh` turns it into `AppIcon.icns`.
  - `mac.rs`: the real `Services`, and startup. Main thread: Rune. The `discord` thread runs `control::serve`; others forward its notices, watch Hex and watch for upgrades. Also the single-instance check and the upgrade restart.
  - `preview.rs`: a fake `Services` with named scenes, for headless renders and `tests.rs`.
- `src/shortcut.rs`: shortcuts as stored (`Ctrl+Alt+M`) and shown (`⌃⌥M`), and which ones Cordmic accepts. Rune records and registers them.
- `src/control.rs`: the engine. `bind` claims the socket and lock (one Cordmic per user), `serve` owns the `Link` (the Discord session, reconnect with backoff) and answers the control socket's newline-JSON protocol; also the client side the CLI uses.
- `src/setup.rs`: connecting with saved credentials (`connect_saved`), and first-run setup (wait for Discord, check the Application ID, authorize, save).
- `src/session.rs`, `src/rpc.rs`, `src/ipc.rs`: Discord RPC over its IPC socket (framing, handshake, commands, non-blocking polling).
- `src/auth.rs`, `src/config.rs`: OAuth token exchange and refresh, Keychain items, `config.toml`.
- `src/launch.rs`: the login item (one LaunchAgent, `local.cordmic.menubar`), the Homebrew `opt` path, app-bundle detection.
- `src/dictation.rs`: muting while Hex dictates. `HexLog` follows Hex's internal `live.ndjson` state lines (from its end; handles Hex trimming the file; treats a Hex whose process is gone as not dictating). `AutoMute` is the state machine that mutes and restores only what it changed; the Discord thread runs it on `Command::Dictation`, fed by a 100 ms watcher thread in the app.
- `src/upgrade.rs`: re-executes the running app on the new build after its executable is replaced.
- `src/main.rs`: the `cordmic` CLI (`status`, `mute`, `unmute`, `toggle`, `watch`, `doctor`, `launch install|uninstall`).
- `scripts/build-app.sh`, `scripts/install-app.sh`: build and install `Cordmic.app`. `build-app.sh` signs with the "Cordmic Self-Signed" identity when `scripts/create-signing-identity.sh` has created it (a stable signature keeps Keychain "Always Allow" across builds, after Tinycast's approach), else ad-hoc. It finds the login Keychain from the account, not `HOME`, because Homebrew builds with a temporary `HOME`. The Homebrew formula lives in the separate `homebrew-tap` repository and runs `build-app.sh`.

## Commands

`scripts/check` is the gate: formatting, Clippy with warnings as errors, and every test. Done means it passes on a Mac. On Linux it covers all but the macOS-only code (`mac.rs`, `launch.rs`, `setup.rs`, Keychain).

Check UI changes headlessly, on any system: `cargo run --bin cordmic-menubar -- --scene NAME --snap out.png` (`--list-scenes`, `--theme light`, `--scale 2`), and look at the image. Add a scene for a new state.

## Rules

- **Never crash.** Discord's replies, control-socket requests and `config.toml` are untrusted. Return `Result`; no `unwrap`, `expect`, `panic!` or `todo!` outside tests (the crate's lints warn, and `scripts/check` makes warnings errors). Bound reads and allocations sized by input.
- **Avoid `unsafe`; justify what remains.** Use std or `rustix` for system calls (there is no `libc` dependency). The app forbids it (`#![forbid(unsafe_code)]`): AppKit and Carbon are Rune's job. Any `unsafe` block elsewhere carries a `// SAFETY:` comment saying why it is sound (`undocumented_unsafe_blocks` is denied).
- **Cordmic outlives Discord.** Discord being closed, restarting or rejecting a command never ends the process: drop the session and reconnect with backoff (2 s doubling to 60 s). Log a disconnect once per state change, not once per attempt. A missing or taken shortcut is shown in the menu, not fatal. Exit only on control-socket failure, or quietly when another Cordmic already runs.
- **Explicit state machines.** Behaviour with modes (connection, reconnect timing, setup progress) is one `enum` whose variants carry only their own data, plus methods that take the current time as an argument so tests can drive them. No clusters of booleans and `Option`s that encode a mode.
- **Settings apply at once.** No Save button: a recorded shortcut is registered first and saved only if that succeeds; the login item changes when toggled. Refuse with a reason and keep the previous value rather than leave a half-applied change.
- **The UI stays on the main thread; Discord, Keychain and launchctl never run on it.** Other threads reach it only through `AppHandle::update`. Create the menu bar item and register the shortcut on the main thread.
- **Rune is pre-release.** Pin a `dev` revision, the same on every Rune line in `Cargo.toml`, and render the scenes again after a bump. It needs macOS 13 for its Metal renderer.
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
