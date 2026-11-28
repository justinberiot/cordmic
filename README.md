# cordmic

Cordmic is a macOS menu-bar app and CLI for reading and changing Discord's actual self-mute state. It includes:

- a native menu-bar indicator for muted, unmuted, and disconnected states;
- a global mute shortcut;
- a connection to Discord that waits for it to start and reconnects after it restarts;
- CLI commands for scripts and other integrations.

> [!IMPORTANT]
> Cordmic is a source install for developers and early testers; there is no signed downloadable release. Discord only lets an application's owner and testers control voice settings, so you create your own Discord application during setup.

## Install

You need macOS 11 or newer and Discord Desktop.

### With Homebrew

From the private tap ([justinberiot/homebrew-tap](https://github.com/justinberiot/homebrew-tap)), which builds Cordmic from source:

```sh
brew tap justinberiot/tap git@github.com:justinberiot/homebrew-tap.git
brew install cordmic
ln -sfn "$(brew --prefix)/opt/cordmic/Cordmic.app" ~/Applications/Cordmic.app
```

The last line makes `Cordmic.app` visible to Finder and Spotlight. After `brew upgrade cordmic`, the running app restarts on the new build by itself within a few seconds.

### From source

With Rust, Cargo, and the Xcode Command Line Tools installed, run this from a checkout:

```sh
./scripts/install-app.sh
```

It builds both release binaries, creates `Cordmic.app`, and copies it to `~/Applications/Cordmic.app`. Run the same command after pulling changes; it upgrades the existing installation.

## Set up

Open Cordmic from `~/Applications`; the install script opens it for you the first time. Until Cordmic is set up, it opens its Settings window:

1. **Open Developer Portal** and create an application.
2. Under **OAuth2 › Redirects**, add `http://127.0.0.1/callback` (**Copy Redirect URL** puts it on the clipboard) and save.
3. Paste the **Application ID** and **Client Secret** into the window and click **Authorize**.
4. Approve Cordmic in the Discord window.

Cordmic then connects, starts at each login, and confirms with "Cordmic is ready". macOS may ask whether Cordmic can access its Keychain items; choose **Always Allow**.

### Stop the Keychain prompt after updates (optional)

By default each build is signed ad-hoc, with a signature that changes every time, so macOS asks again for Keychain access after each rebuild or `brew upgrade`. Create a stable signing identity once on your Mac:

```sh
scripts/create-signing-identity.sh
```

It adds a self-signed "Cordmic Self-Signed" code-signing certificate to your login Keychain, usable by `codesign` only. From then on, `build-app.sh` (and so the install script and the Homebrew formula) signs with it, and "Always Allow" sticks across updates after one last prompt. It is not an Apple Developer ID and notarizes nothing: it only matters on the Mac that builds Cordmic. Anything that can sign with it could read Cordmic's Keychain items, so don't export it to other apps.

To authorize again or switch to a different Discord application, open **Settings…** (⌘,) from the menu and click **Authorize**. Settings never shows the saved Client Secret; leave the field empty to keep it.

Setup stores:

| Data | Location |
| --- | --- |
| Application ID and shortcut | `~/.config/cordmic/config.toml` |
| Client Secret | macOS Keychain |
| OAuth access and refresh tokens | macOS Keychain |

`$XDG_CONFIG_HOME/cordmic/config.toml` is used instead when `XDG_CONFIG_HOME` is set. The config file holds no secrets, so it can live in your dotfiles.

## Settings

Open **Settings…** (⌘,) from the menu, or open Cordmic.app again while it runs. Changes apply at once; there is no Save button.

**General**

- **Toggle mute**: the default is ⌃⌥M. Click the shortcut, then press the new keys. Shortcuts end in a letter, digit, or F1–F12 and include ⌘, ⌃ or ⌥; ⇧ is optional. Esc cancels, and ⌫ removes the shortcut. A shortcut another app already uses is refused, and the old one stays.
- **Mute Discord while dictating with Hex**: off by default. While [Hex](https://anoma.ly/hex) records a dictation, in any of its modes (hold, toggle, or double-tap lock), Cordmic mutes Discord so the call doesn't hear you dictate, then unmutes when Hex stops. It never unmutes what it didn't mute: if you were already muted, or you unmute by hand during the dictation, your choice stays. Cordmic reads Hex's live event log (`~/Library/Application Support/hex/logs/live.ndjson`), which is internal to Hex, so a future Hex could stop being detected.
- **Launch at login**: on after setup. Turned off, Quit stays quit until you open Cordmic again.
- **config.toml**: **Show in Finder** reveals the file.

**Discord**: the connection state and **Authorize**, the Application ID and Client Secret, and the steps to create a Discord application. Settings opens here until Cordmic is set up.

`config.toml` holds the Application ID and the shortcut, so you can also keep it in your dotfiles:

```toml
client_id = "YOUR_NUMERIC_APPLICATION_ID"
shortcut = "Ctrl+Alt+M"
```

Quit and reopen Cordmic after editing the file by hand.

## Using Cordmic

The menu bar icon is a smiling microphone; slashed while muted; with its eyes closed while Cordmic is not set up or Discord is not running.

The menu has three items:

- **Mute** or **Unmute**, with the shortcut beside it. It reads **Set Up Cordmic…** before setup, and **Waiting for Discord** while Discord is not running;
- **Settings…** (⌘,);
- **Quit Cordmic**.

**Quit Cordmic** stops everything, including the shortcut and the `cordmic` command. Open Cordmic.app to start it again; it also starts at the next login. If Cordmic crashes, it restarts by itself.

## Scripting

The `cordmic` command controls the running app, for shell aliases, Raycast, Shortcuts, or a Stream Deck. Homebrew puts it on your `PATH`; otherwise it is `~/Applications/Cordmic.app/Contents/MacOS/cordmic`.

```sh
cordmic status        # Microphone: muted
cordmic mute
cordmic unmute
cordmic toggle
cordmic watch         # print each change
cordmic watch --json
```

`watch --json` produces newline-delimited state changes for integrations:

```json
{"muted":true}
{"muted":false}
{"connected":false}
```

`{"connected":false}` means Cordmic is running but Discord is not connected. While Discord is disconnected, `status`, `mute`, `unmute`, and `toggle` exit with an error.

## Update

With Homebrew, run `brew upgrade cordmic`. From source, run `git pull` and `./scripts/install-app.sh` again. The running app restarts on the new build by itself within a few seconds. Config and Keychain credentials are preserved.

## Uninstall

Stop Cordmic and remove its login items first, then delete the app:

```sh
cordmic launch uninstall
brew uninstall cordmic && rm ~/Applications/Cordmic.app   # Homebrew
rm -rf ~/Applications/Cordmic.app                          # from source
```

To remove all remaining user data as well:

```sh
rm -rf "$HOME/.config/cordmic"
rm -rf "$HOME/Library/Application Support/cordmic"
```

The Client Secret and OAuth tokens are separate Keychain items and are not deleted by these commands. Remove the `cordmic.discord.oauth` entries with Keychain Access if you want to erase them.

## Troubleshooting

### The menu says "Waiting for Discord"

Confirm that Discord Desktop is running, then ask Cordmic:

```sh
cordmic status
cordmic doctor   # checks the connection to Discord itself
```

Logs are stored at:

```text
~/Library/Application Support/cordmic/run/cordmic.log
```

While Discord is closed, Cordmic keeps running and retries the connection, starting after 2 seconds and backing off to once a minute. `status`, `mute`, `unmute`, and `toggle` report that Discord is not connected, and the menu says "Waiting for Discord" until Discord starts. Each change of state is logged once, not every retry. If it stays that way while Discord is running, check `cordmic.log` for the reason, for example an authentication failure.

### Setup says the application is unauthorized

Verify that:

- the Application ID belongs to the intended Discord application;
- your Discord account is an allowed tester;
- the redirect URI matches `http://127.0.0.1/callback` exactly;
- the application can request the RPC voice scopes.

### Authentication stops working

Open **Settings…** and click **Authorize**. Cordmic authorizes again and reconnects.

### Cordmic does not start at login

Reinstall its login items:

```sh
cordmic launch install
```

### The shortcut does not register

Another application may own it; the menu then shows no shortcut beside **Mute**, and **Settings…** says why. Record a different one there.

Ordinary Cordmic shortcuts use the macOS hotkey API and should not require Accessibility or Input Monitoring permission.

## Development

### Run without installing

Quit the installed Cordmic first: only one copy runs at a time, and a second one quits at once. Then start the app; it opens Settings until Cordmic is set up, and development builds cannot start at login:

```sh
cargo run --bin cordmic-menubar
```

In another terminal, try the CLI:

```sh
cargo run --bin cordmic -- toggle
```

### Build artifacts

Build both binaries:

```sh
cargo build --release --bins
```

Build the app bundle without installing it:

```sh
./scripts/build-app.sh
open target/release/Cordmic.app
```

The generated bundle contains:

```text
Cordmic.app/
└── Contents/
    ├── Info.plist
    └── MacOS/
        ├── cordmic
        └── cordmic-menubar
```

### Checks

```sh
scripts/check   # formatting, Clippy with warnings as errors, and every test
```

`AGENTS.md` holds the engineering rules (crash safety, `unsafe`, security and compatibility invariants) for contributors and coding agents.

## How it works

Cordmic is one process, `cordmic-menubar`, the executable of `Cordmic.app`:

- the main thread runs the status item, Settings, and the global shortcut;
- the `discord` thread owns one authenticated Discord local RPC session, subscribed to `VOICE_SETTINGS_UPDATE`, and serves the `cordmic` command through a user-only Unix socket:

  ```text
  ~/Library/Application Support/cordmic/run/control.sock
  ```

The run directory uses mode `0700`; the socket and lock files use mode `0600`. The lock keeps one Cordmic per user. When Discord is unavailable, Cordmic keeps serving the socket, reports a disconnected state, and reconnects with backoff (2 seconds, doubling to 60).

One per-user LaunchAgent, `local.cordmic.menubar`, starts Cordmic at login and restarts it after a crash, but not after Quit. Upgrading from Cordmic 0.1 removes its separate `local.cordmic.daemon` agent automatically.
