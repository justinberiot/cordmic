# cordmic

A small macOS-first Discord local RPC client. Currently only Slice 1 (`doctor`) is implemented; it does not authenticate, read mute state, or change settings.

## Run

Create a Discord Developer application, then use its **Client ID** (not its Client Secret):

```sh
DISCORD_CLIENT_ID=YOUR_NUMERIC_CLIENT_ID cargo run -- doctor
# or
cargo run -- doctor --client-id YOUR_NUMERIC_CLIENT_ID
```

`doctor` searches `discord-ipc-0` through `discord-ipc-9` in `XDG_RUNTIME_DIR`, `TMPDIR`, `TMP`, `TEMP`, and `/tmp`. It connects to the first available Unix socket, sends the RPC handshake, waits up to five seconds for a `READY` frame, prints the result, and exits. Discord desktop must be running. No credentials are stored.

Run framing tests with `cargo test`.
