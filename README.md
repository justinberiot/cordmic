# cordmic

A small macOS-first Discord local RPC client. It reads and changes Discord's actual self-mute state. The daemon currently runs in the foreground; it does not restart or reconnect automatically.

## Setup

Create a Discord Developer application. In its OAuth2 settings register the redirect URI **`http://127.0.0.1/callback`** exactly. Use your own application while developing; Discord may restrict RPC voice scopes to approved applications/testers. Discord desktop must be running.

```sh
DISCORD_CLIENT_ID=YOUR_NUMERIC_CLIENT_ID cargo run -- doctor
DISCORD_CLIENT_ID=YOUR_NUMERIC_CLIENT_ID cargo run -- setup
cargo run -- daemon --hotkey 'Ctrl+Alt+M'  # leave running in a terminal
# Or: cargo run -- daemon                 # no global shortcut
# In another terminal:
cargo run -- status
cargo run -- mute
cargo run -- unmute
cargo run -- toggle
cargo run -- watch
```

Alternatively pass `--client-id YOUR_NUMERIC_CLIENT_ID` to `doctor` or `setup`. `setup` prompts for your **Client Secret** with hidden input, then requests `rpc`, `rpc.voice.read`, and `rpc.voice.write` in Discord. Approve the in-app prompt. The Client ID and redirect URI are saved at `~/Library/Application Support/cordmic/config.json` (mode 0600); the Client Secret and OAuth tokens are saved in macOS Keychain via `keyring`. Never pass the secret on the command line. `status` refreshes an OAuth token if Discord rejects it; if authorization is revoked, rerun `setup`.

`doctor` searches `discord-ipc-0` through `discord-ipc-9` in `XDG_RUNTIME_DIR`, `TMPDIR`, `TMP`, `TEMP`, and `/tmp`. It performs only the RPC handshake and does not require OAuth credentials. `daemon` authenticates once and owns the persistent Discord connection. `status`, `mute`, `unmute`, and `toggle` contact it over a user-only Unix socket at `~/Library/Application Support/cordmic/run/control.sock`; they report the resulting actual mute state. The run directory is mode 0700 and the socket mode 0600. A stale socket is replaced on daemon startup. Stop the foreground daemon with Ctrl-C. Use `daemon --hotkey 'Ctrl+Alt+M'` to register a global toggle shortcut; change the quoted combination at startup (for example `Cmd+Shift+F12`). The shortcut accepts a letter, digit, or F1–F12 with Ctrl, Alt/Option, or Cmd (Shift is optional). If registration fails because another app owns the combination, choose another one. Ordinary shortcuts use macOS hotkey registration, not an event tap, so they should not require Accessibility or Input Monitoring permission. The hotkey and CLI share the daemon's Discord session and report the resulting state. No key remapping or AeroSpace/Hammerspoon is needed. If Discord disconnects or a voice RPC fails, the daemon exits; restart it manually. `watch` remains a separate foreground Discord connection that subscribes to `VOICE_SETTINGS_UPDATE`, prints the initial state and subsequent mute changes made in Discord, and stops on Ctrl-C or disconnect. It does not reconnect automatically.

Run tests with `cargo test`.
