# cordmic

Cordmic is a macOS menu-bar app and CLI for reading and changing Discord's actual self-mute state. It includes:

- a native menu-bar indicator for muted, unmuted, and disconnected states;
- a global mute shortcut;
- a background daemon that reconnects through `launchd` after Discord restarts;
- CLI commands for scripts and other integrations.

> [!IMPORTANT]
> Cordmic is currently a source install for developers and early testers. It does not yet have first-launch onboarding or a signed downloadable release. You must create your own Discord Developer application and run the terminal setup once before installing the app bundle.

## Install from source

### Requirements

- macOS 11 or newer
- Discord Desktop
- Rust and Cargo
- Xcode Command Line Tools
- a local checkout of this repository

Discord restricts the `rpc`, `rpc.voice.read`, and `rpc.voice.write` scopes to approved applications and their testers. Your Discord account must be allowed to test the application you create.

### 1. Create a Discord application

1. Open the [Discord Developer Portal](https://discord.com/developers/applications).
2. Create an application or select an existing one.
3. Open its **OAuth2** settings.
4. Add this redirect URI exactly:

   ```text
   http://127.0.0.1/callback
   ```

5. Copy the application's numeric **Application ID**. Cordmic calls this the Client ID.
6. Copy or reset the **Client Secret**. Do not commit or paste it into the shell.
7. If the application has a tester list, ensure your Discord account is included.

### 2. Check the Discord connection

Start Discord Desktop, open a terminal in this repository, and run:

```sh
cd /path/to/cordmic
export DISCORD_CLIENT_ID='YOUR_NUMERIC_APPLICATION_ID'
cargo run --bin cordmic -- doctor
```

A successful check ends with:

```text
Handshake: READY
```

This check does not use the Client Secret or request account authorization.

### 3. Authorize Cordmic

Run:

```sh
cargo run --bin cordmic -- setup
```

1. Paste the Client Secret at the hidden prompt and press Return.
2. Approve the authorization request shown by Discord.
3. Wait for `Setup complete` and the current microphone state.

Setup stores:

| Data | Location |
| --- | --- |
| Client ID and shortcut | `~/.config/cordmic/config.toml` |
| Client Secret | macOS Keychain |
| OAuth access and refresh tokens | macOS Keychain |

`$XDG_CONFIG_HOME/cordmic/config.toml` is used instead when `XDG_CONFIG_HOME` is set.

### 4. Choose the shortcut

Setup creates:

```toml
client_id = "YOUR_NUMERIC_APPLICATION_ID"
shortcut = "Ctrl+Alt+M"
```

Edit the file before or after installation to change the shortcut. Supported shortcuts end in a letter, digit, or F1–F12 and include Ctrl, Alt/Option, or Cmd; Shift is optional.

Examples:

```toml
shortcut = "Cmd+Shift+F12"
```

Remove the `shortcut` line to disable the global shortcut. Restart the installed daemon after changing the file:

```sh
launchctl kickstart -k "gui/$(id -u)/local.cordmic.daemon"
```

### 5. Build and install the app

Run:

```sh
./scripts/install-app.sh
```

The installer:

1. builds both release binaries;
2. creates and ad-hoc signs `Cordmic.app`;
3. copies it to `~/Applications/Cordmic.app`;
4. installs the daemon and menu-bar LaunchAgents;
5. starts both components.

macOS may ask whether the newly built executable can access Keychain credentials. Approve the request. When installation succeeds, the Cordmic waveform appears in the menu bar.

The installer safely upgrades an existing Cordmic installation. Run the same command after pulling new source changes.

### 6. Verify the installation

Use the CLI contained in the installed app:

```sh
CORDMIC="$HOME/Applications/Cordmic.app/Contents/MacOS/cordmic"
"$CORDMIC" status
"$CORDMIC" toggle
```

The menu-bar icon and Discord should reflect the resulting state.

## Using the menu-bar app

The icon shows:

- a waveform while unmuted;
- a crossed-out waveform while muted;
- an exclamation mark while disconnected.

Open the menu to:

- see the current Discord microphone state;
- mute or unmute;
- open `config.toml`;
- quit the menu process.

Quitting the menu does not uninstall Cordmic. The menu starts again at the next login. The daemon continues running separately.

## CLI commands

Set a convenient path for the installed CLI:

```sh
CORDMIC="$HOME/Applications/Cordmic.app/Contents/MacOS/cordmic"
```

Then use:

```sh
"$CORDMIC" status
"$CORDMIC" mute
"$CORDMIC" unmute
"$CORDMIC" toggle
"$CORDMIC" watch
"$CORDMIC" watch --json
```

`watch --json` produces newline-delimited state changes for integrations:

```json
{"muted":true}
{"muted":false}
```

## Update

From the repository checkout:

```sh
git pull
./scripts/install-app.sh
```

The installer verifies that an existing destination is Cordmic, stops the old LaunchAgents, replaces the app, and starts the updated components. Config and Keychain credentials are preserved.

## Uninstall

Stop and remove both LaunchAgents, then delete the app:

```sh
CORDMIC="$HOME/Applications/Cordmic.app/Contents/MacOS/cordmic"
"$CORDMIC" launch uninstall
rm -rf "$HOME/Applications/Cordmic.app"
```

To remove all remaining user data as well:

```sh
rm -rf "$HOME/.config/cordmic"
rm -rf "$HOME/Library/Application Support/cordmic"
```

The Client Secret and OAuth tokens are separate Keychain items and are not deleted by these commands. Remove the `cordmic.discord.oauth` entries with Keychain Access if you want to erase them.

## Troubleshooting

### The menu shows disconnected

Confirm that Discord Desktop is running, then inspect the daemon:

```sh
CORDMIC="$HOME/Applications/Cordmic.app/Contents/MacOS/cordmic"
"$CORDMIC" status
```

Logs are stored at:

```text
~/Library/Application Support/cordmic/run/daemon.log
~/Library/Application Support/cordmic/run/menubar.log
```

The daemon exits when Discord disconnects; `launchd` retries it automatically. The menu reconnects automatically when the daemon returns.

### Setup says the application is unauthorized

Verify that:

- the Client ID belongs to the intended Discord application;
- your Discord account is an allowed tester;
- the redirect URI matches `http://127.0.0.1/callback` exactly;
- the application can request the RPC voice scopes.

### Authentication stops working

Run setup again, then reinstall if the app binary changed:

```sh
export DISCORD_CLIENT_ID='YOUR_NUMERIC_APPLICATION_ID'
cargo run --bin cordmic -- setup
./scripts/install-app.sh
```

### The shortcut does not register

Another application may own it. Choose a different combination in `~/.config/cordmic/config.toml`, then update the installation or restart the daemon.

Ordinary Cordmic shortcuts use the macOS hotkey API and should not require Accessibility or Input Monitoring permission.

## Development

### Run without installing

In one terminal:

```sh
export DISCORD_CLIENT_ID='YOUR_NUMERIC_APPLICATION_ID'
cargo run --bin cordmic -- doctor
cargo run --bin cordmic -- setup
cargo run --bin cordmic -- daemon
```

In another terminal:

```sh
cargo run --bin cordmic -- status
cargo run --bin cordmic -- toggle
cargo run --bin cordmic -- watch
```

Run the native menu against the foreground daemon with:

```sh
cargo run --bin cordmic-menubar
```

Stop the foreground components with Ctrl-C. Do not run a foreground daemon while the installed LaunchAgent daemon is active.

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

### Tests

```sh
cargo test
```

## How it works

The daemon owns one authenticated Discord local RPC session. It subscribes to `VOICE_SETTINGS_UPDATE` and serves local clients through a user-only Unix socket:

```text
~/Library/Application Support/cordmic/run/control.sock
```

The run directory uses mode `0700`; the socket and lock files use mode `0600`. `status`, mute commands, the shortcut, the menu app, and watchers all share the daemon's Discord session. A stale socket is replaced when the daemon starts.

The installed app contains two executables managed by separate per-user LaunchAgents:

- `cordmic daemon` owns Discord RPC, the global shortcut, and the control socket;
- `cordmic-menubar` watches state and sends toggle commands through that socket.

The daemon is restarted after failure or a Discord disconnect. The menu remains responsive while disconnected and reconnects every two seconds.

## Optional SketchyBar adapter

The native menu is the default UI. `scripts/sketchybar-cordmic.sh` remains available for users who want the state in SketchyBar.

```sh
CORDMIC="$HOME/Applications/Cordmic.app/Contents/MacOS/cordmic"
ADAPTER="/absolute/path/to/cordmic/scripts/sketchybar-cordmic.sh"

sketchybar --add item cordmic right \
  --set cordmic icon='○' label='Discord disconnected' \
  click_script="'$ADAPTER' click '$CORDMIC'"

case "$("$CORDMIC" status 2>/dev/null)" in
  'Microphone: muted') sketchybar --set cordmic icon='●' label='Muted' ;;
  'Microphone: unmuted') sketchybar --set cordmic icon='○' label='Unmuted' ;;
esac

/usr/bin/lockf -k -t 0 "$HOME/Library/Application Support/cordmic/run/sketchybar.lock" \
  "$ADAPTER" watch cordmic "$CORDMIC" >/dev/null 2>&1 &
```

`lockf` keeps one adapter watcher across SketchyBar reloads. The adapter reconnects every two seconds and uses `cordmic toggle` for clicks. It requires the `sketchybar` CLI on `PATH` but adds no build-time dependency to Cordmic.
