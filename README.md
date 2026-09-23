# cordmic

A small macOS-first Discord local RPC client. It reads Discord's actual self-mute state and can watch for changes in the foreground. It does not change voice settings or run in the background.

## Setup

Create a Discord Developer application. In its OAuth2 settings register the redirect URI **`http://127.0.0.1/callback`** exactly. Use your own application while developing; Discord may restrict RPC voice scopes to approved applications/testers. Discord desktop must be running.

```sh
DISCORD_CLIENT_ID=YOUR_NUMERIC_CLIENT_ID cargo run -- doctor
DISCORD_CLIENT_ID=YOUR_NUMERIC_CLIENT_ID cargo run -- setup
cargo run -- status
cargo run -- watch
```

Alternatively pass `--client-id YOUR_NUMERIC_CLIENT_ID` to `doctor` or `setup`. `setup` prompts for your **Client Secret** with hidden input, then requests `rpc`, `rpc.voice.read`, and `rpc.voice.write` in Discord. Approve the in-app prompt. The Client ID and redirect URI are saved at `~/Library/Application Support/cordmic/config.json` (mode 0600); the Client Secret and OAuth tokens are saved in macOS Keychain via `keyring`. Never pass the secret on the command line. `status` refreshes an OAuth token if Discord rejects it; if authorization is revoked, rerun `setup`.

`doctor` searches `discord-ipc-0` through `discord-ipc-9` in `XDG_RUNTIME_DIR`, `TMPDIR`, `TMP`, `TEMP`, and `/tmp`. It performs only the RPC handshake and does not require OAuth credentials. `status` connects, authenticates, calls `GET_VOICE_SETTINGS`, prints muted/unmuted, and exits. `watch` subscribes to `VOICE_SETTINGS_UPDATE`, prints the initial state and subsequent mute changes made in Discord, and stays connected until Ctrl-C or Discord disconnects. It does not reconnect automatically.

Run tests with `cargo test`.
