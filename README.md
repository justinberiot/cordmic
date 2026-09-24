# cordmic

A small macOS-first Discord local RPC client. It reads and changes Discord's actual self-mute state. Run the daemon in a terminal, or install a per-user LaunchAgent to start it at login and restart it after Discord disconnects.

## Setup

Create a Discord Developer application. In its OAuth2 settings register the redirect URI **`http://127.0.0.1/callback`** exactly. Use your own application while developing; Discord may restrict RPC voice scopes to approved applications/testers. Discord desktop must be running.

```sh
DISCORD_CLIENT_ID=YOUR_NUMERIC_CLIENT_ID cargo run -- doctor
DISCORD_CLIENT_ID=YOUR_NUMERIC_CLIENT_ID cargo run -- setup
cargo run -- daemon  # leave running in a terminal
# In another terminal:
cargo run -- status
cargo run -- mute
cargo run -- unmute
cargo run -- toggle
cargo run -- watch
```

Alternatively pass `--client-id YOUR_NUMERIC_CLIENT_ID` to `doctor` or `setup`. `setup` prompts for your **Client Secret** with hidden input, then requests `rpc`, `rpc.voice.read`, and `rpc.voice.write` in Discord. Approve the in-app prompt. The Client ID and shortcut are saved at `~/.config/cordmic/config.toml` (mode 0600, or `$XDG_CONFIG_HOME/cordmic/config.toml` when set); the Client Secret and OAuth tokens are saved in macOS Keychain via `keyring`. Never pass the secret on the command line. `status` refreshes an OAuth token if Discord rejects it; if authorization is revoked, rerun `setup`.

The generated config uses the default shortcut:

```toml
client_id = "YOUR_NUMERIC_CLIENT_ID"
shortcut = "Ctrl+Alt+M"
```

Edit `shortcut` to change the global toggle key, then restart the daemon. Remove the `shortcut` line to disable the global shortcut. The shortcut accepts a letter, digit, or F1–F12 with Ctrl, Alt/Option, or Cmd (Shift is optional).

### Start at login (macOS)

After `setup`, build a binary at a location you will keep (for example, `cargo build --release` and do not remove `target/release/cordmic`). Install it using that binary, **not** `cargo run`:

```sh
./target/release/cordmic launch install
./target/release/cordmic status
./target/release/cordmic launch uninstall
```

`launch install` checks Keychain access interactively first (macOS may show an approval dialog), then creates `~/Library/LaunchAgents/local.cordmic.daemon.plist` and bootstraps it into your GUI login session. It refuses to overwrite an existing plist; uninstall before changing the binary path. launchd starts the daemon at login and retries failed starts (throttled to at least 15 seconds), including when Discord is not yet running or restarts. The daemon detects idle Discord socket closure and exits so launchd can restart it; it does not reconnect within the process. Logs go to `~/Library/Application Support/cordmic/run/daemon.log`. Keep the executable at its installed path, and ensure Keychain credentials are accessible in your logged-in session. Rebuilding an ad-hoc-signed executable may cause macOS to request Keychain approval again; the installer cannot bypass macOS security prompts. Do not run a second foreground daemon alongside the agent. To stop automatic restarts, run `launch uninstall`.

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
