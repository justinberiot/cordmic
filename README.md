# cordmic

A small macOS-first Discord local RPC client. It reads and changes Discord's actual self-mute state. Run the daemon in a terminal, or install a per-user LaunchAgent to start it at login and restart it after Discord disconnects.

## Setup

Create a Discord Developer application. In its OAuth2 settings register the redirect URI **`http://127.0.0.1/callback`** exactly. Use your own application while developing; Discord may restrict RPC voice scopes to approved applications/testers. Discord desktop must be running.

```sh
DISCORD_CLIENT_ID=YOUR_NUMERIC_CLIENT_ID cargo run --bin cordmic -- doctor
DISCORD_CLIENT_ID=YOUR_NUMERIC_CLIENT_ID cargo run --bin cordmic -- setup
cargo run --bin cordmic -- daemon  # leave running in a terminal
# In another terminal:
cargo run --bin cordmic -- status
cargo run --bin cordmic -- mute
cargo run --bin cordmic -- unmute
cargo run --bin cordmic -- toggle
cargo run --bin cordmic -- watch
# Optional native menu while developing:
cargo run --bin cordmic-menubar
```

Alternatively pass `--client-id YOUR_NUMERIC_CLIENT_ID` to `doctor` or `setup`. `setup` prompts for your **Client Secret** with hidden input, then requests `rpc`, `rpc.voice.read`, and `rpc.voice.write` in Discord. Approve the in-app prompt. The Client ID and shortcut are saved at `~/.config/cordmic/config.toml` (mode 0600, or `$XDG_CONFIG_HOME/cordmic/config.toml` when set); the Client Secret and OAuth tokens are saved in macOS Keychain via `keyring`. Never pass the secret on the command line. `status` refreshes an OAuth token if Discord rejects it; if authorization is revoked, rerun `setup`.

The generated config uses the default shortcut:

```toml
client_id = "YOUR_NUMERIC_CLIENT_ID"
shortcut = "Ctrl+Alt+M"
```

Edit `shortcut` to change the global toggle key, then restart the daemon. Remove the `shortcut` line to disable the global shortcut. The shortcut accepts a letter, digit, or F1–F12 with Ctrl, Alt/Option, or Cmd (Shift is optional).

### Install the macOS app

After `setup`, build and install the single app bundle:

```sh
./scripts/install-app.sh
```

This installs `~/Applications/Cordmic.app`, containing both the CLI/daemon and native menu-bar executable. It also installs and starts two per-user LaunchAgents: `local.cordmic.daemon` and `local.cordmic.menubar`. The menu uses native SF Symbols to show muted, unmuted, or disconnected state; its menu can toggle mute and open the config file.

Use the bundled CLI for commands or uninstalling:

```sh
CORDMIC="$HOME/Applications/Cordmic.app/Contents/MacOS/cordmic"
"$CORDMIC" status
"$CORDMIC" launch uninstall
rm -rf "$HOME/Applications/Cordmic.app"
```

The installer checks Keychain access interactively first, so macOS may show an approval dialog. It upgrades an existing Cordmic app in place and refuses to replace an unrelated app. launchd starts both components at login and retries the daemon after Discord disconnects. The menu reconnects to a restarted daemon automatically. Logs go to `~/Library/Application Support/cordmic/run/daemon.log` and `menubar.log`. Keep the app at its installed path and do not run a second foreground daemon alongside the agent. Rebuilding the ad-hoc-signed app may cause macOS to request Keychain approval again; the installer cannot bypass macOS security prompts.

`doctor` searches `discord-ipc-0` through `discord-ipc-9` in `XDG_RUNTIME_DIR`, `TMPDIR`, `TMP`, `TEMP`, and `/tmp`. It performs only the RPC handshake and does not require OAuth credentials. `daemon` authenticates once and owns the persistent Discord connection. `status`, `mute`, `unmute`, and `toggle` contact it over a user-only Unix socket at `~/Library/Application Support/cordmic/run/control.sock`; they report the resulting actual mute state. The run directory is mode 0700 and the socket mode 0600. A stale socket is replaced on daemon startup. Stop the foreground daemon with Ctrl-C. The daemon registers the global toggle shortcut from `config.toml` (for example `Cmd+Shift+F12`). If registration fails because another app owns the combination, choose another one. Ordinary shortcuts use macOS hotkey registration, not an event tap, so they should not require Accessibility or Input Monitoring permission. The hotkey and CLI share the daemon's Discord session and report the resulting state. No key remapping or AeroSpace/Hammerspoon is needed. If Discord disconnects or a voice RPC fails, the daemon exits; restart a foreground instance manually (launchd restarts an installed agent). The daemon subscribes to `VOICE_SETTINGS_UPDATE` and exposes a local event stream: `watch` prints the initial state and subsequent changes, and `watch --json` emits newline-delimited `{"muted":true}` / `{"muted":false}` for other consumers. `watch` uses the same daemon session and ends on Ctrl-C or daemon disconnect; consumers may reconnect after launchd restarts the daemon.

### Optional SketchyBar adapter

The core never invokes SketchyBar. `scripts/sketchybar-cordmic.sh` is a separate adapter for the daemon's generic `watch --json` stream. In your SketchyBar config, supply absolute paths and add an item:

```sh
CORDMIC="$HOME/Workspaces/justinberiot/cordmic/target/release/cordmic"  # adjust path
ADAPTER="$HOME/Workspaces/justinberiot/cordmic/scripts/sketchybar-cordmic.sh"  # adjust path
sketchybar --add item cordmic right \
  --set cordmic icon='○' label='Discord disconnected' \
  click_script="'$ADAPTER' click '$CORDMIC'"
# Refresh once on config reload (a previous watcher may still be running).
case "$("$CORDMIC" status 2>/dev/null)" in
  'Microphone: muted') sketchybar --set cordmic icon='●' label='Muted' ;;
  'Microphone: unmuted') sketchybar --set cordmic icon='○' label='Unmuted' ;;
esac
/usr/bin/lockf -k -t 0 "$HOME/Library/Application Support/cordmic/run/sketchybar.lock" \
  "$ADAPTER" watch cordmic "$CORDMIC" >/dev/null 2>&1 &
```

`lockf` keeps one adapter watcher across config reloads; it does not poll Discord. The adapter shows disconnected while the daemon is unavailable, reconnects every two seconds, and uses `cordmic toggle` for clicks. It needs the `sketchybar` CLI on your PATH. No SketchyBar dependency is required to build or run cordmic.

Run tests with `cargo test`.
