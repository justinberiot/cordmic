# Developing Cordmic

## Run a development copy

Quit the installed Cordmic first: only one copy runs at a time, and a second one only brings the first one's Settings forward. Then:

```sh
cargo build --bins
cargo run --bin cordmic-menubar      # opens Settings until Cordmic is set up
cargo run --bin cordmic -- toggle    # in another terminal
```

Development builds run outside `Cordmic.app`, so they never install a login item.

## Build and install the app

```sh
./scripts/build-app.sh       # target/release/Cordmic.app
./scripts/install-app.sh     # build, then install to ~/Applications and start it
```

The bundle:

```text
Cordmic.app/Contents/
├── Info.plist
├── MacOS/
│   ├── cordmic-menubar      # Cordmic itself
│   └── cordmic              # the command line
└── Resources/
    └── AppIcon.icns         # from assets/AppIcon.png
```

On a first install, `install-app.sh` opens Cordmic so you can set it up; afterwards it restarts the installed copy.

## Checks

```sh
scripts/check   # formatting, Clippy with warnings as errors, and every test
```

Cordmic is macOS-only. On other systems `scripts/check` covers everything except `mac.rs`, the login item, Keychain and first-run setup, so finish on a Mac.

## Preview Settings without a Mac

Settings is drawn by [Rune](https://github.com/anomalyco/rune), which renders without a display. Given any argument, a debug build shows Settings on made-up data and touches no config, Keychain item or Discord:

```sh
cargo run --bin cordmic-menubar -- --list-scenes
cargo run --bin cordmic-menubar -- --scene errors --theme light --scale 2 --snap errors.png
```

The README's two Settings images are the `general` and `discord` scenes at `--theme dark --scale 2`.

## Signing

Builds are signed ad-hoc by default. An ad-hoc signature changes with every build, so macOS asks again for Keychain access after each rebuild or `brew upgrade`. To stop that, create a stable signing identity once per Mac:

```sh
scripts/create-signing-identity.sh
```

It adds a self-signed "Cordmic Self-Signed" code-signing certificate to your login Keychain, usable by `/usr/bin/codesign` only. `build-app.sh` (and so the install script and the Homebrew formula) signs with it whenever it exists, and "Always Allow" then sticks across updates after one last prompt. It isn't an Apple Developer ID and notarizes nothing; it only matters on the Mac that builds Cordmic. Anything able to sign as it could read Cordmic's Keychain items, so keep it to yourself.

## How it works

Cordmic is one process, `cordmic-menubar`:

- the main thread runs Rune: the menu bar item, Settings and the global shortcut;
- the `discord` thread owns one authenticated session with Discord's local RPC (over its IPC socket), subscribed to voice settings changes, and serves the `cordmic` command on a user-only Unix socket, `~/Library/Application Support/cordmic/run/control.sock`;
- small threads forward the engine's notices to the main thread, follow Hex's state when that setting is on, and restart Cordmic on the new build when an upgrade replaces its executable.

The run directory is mode `0700`, the socket and lock `0600`. The lock keeps one Cordmic per user. While Discord is unavailable, Cordmic keeps serving the socket, reports itself disconnected, and reconnects with backoff (2 seconds, doubling to 60).

| Data | Where |
| --- | --- |
| Application ID, shortcut, Hex setting | `~/.config/cordmic/config.toml` (or `$XDG_CONFIG_HOME/cordmic/`) |
| Client Secret, OAuth tokens | macOS Keychain, `cordmic.discord.oauth` |
| Log | `~/Library/Application Support/cordmic/run/cordmic.log` |
| Login item | `~/Library/LaunchAgents/local.cordmic.menubar.plist` |

The login item starts Cordmic at login and restarts it after a crash, but not after Quit.

`AGENTS.md` has the engineering rules: crash safety, `unsafe`, security and compatibility invariants.
