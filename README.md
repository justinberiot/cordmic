<p align="center"><img src="assets/AppIcon.png" width="128" alt="Cordmic icon: a smiling microphone"></p>

# Cordmic

Mute Discord from anywhere on your Mac. Cordmic is a small menu bar app with a global shortcut that mutes and unmutes your Discord microphone, shows whether you're muted at a glance, and can mute you automatically while you dictate with [Hex](https://anoma.ly/hex).

## How it works

- press **⌃⌥M** in any app to mute or unmute Discord, without switching to it
- the menu bar mic smiles while you're unmuted, is slashed while you're muted, and closes its eyes while Discord isn't running
- turn on **Mute while dictating with Hex** and the call stops hearing your dictations: Cordmic mutes while Hex records, then puts your mic back
- Cordmic changes Discord's real mute, so Discord, the menu bar and your shortcut always agree
- nothing to babysit: it starts at login, waits for Discord, and reconnects when Discord restarts

<p align="center">
  <img src="docs/images/menu.png" width="320" alt="Cordmic's menu: Mute with its shortcut ⌃⌥M, Settings, Quit Cordmic">
</p>

## What it does

- **Global shortcut**: any letter, digit or F1–F12 with ⌘, ⌃ or ⌥. Record a new one in Settings by pressing it. No Accessibility or Input Monitoring permission needed.
- **Mute while dictating with [Hex](https://anoma.ly/hex)** (optional): Cordmic mutes Discord while Hex records a dictation, in any of its modes, so the call doesn't hear you dictate, then puts your mic back the way it was.
- **Scripting**: a `cordmic` command for shell aliases, Raycast, Shortcuts or a Stream Deck, with a live `watch --json` stream.
- **Private by design**: no account, no telemetry. Cordmic talks to the Discord app on your Mac; its only network request is Discord's own sign-in (`discord.com`). Your secret and tokens stay in the macOS Keychain.

<p align="center">
  <img src="docs/images/settings-general.png" width="640" alt="Cordmic Settings, General: Toggle mute shortcut, Mute Discord while dictating with Hex, Launch at login, config.toml">
</p>

## Install

You need macOS 11 or newer and the Discord desktop app.

**With Homebrew** (builds Cordmic on your Mac):

```sh
brew install justinberiot/tap/cordmic
ln -sfn "$(brew --prefix)/opt/cordmic/Cordmic.app" ~/Applications/Cordmic.app
```

The last line puts Cordmic in `~/Applications`, so Finder and Spotlight find it.

**From source**, with Rust and the Xcode Command Line Tools:

```sh
git clone https://github.com/justinberiot/cordmic.git && cd cordmic
./scripts/install-app.sh
```

Cordmic isn't notarized by Apple. Both ways build it on your Mac, so macOS opens it without a warning.

## Set up

Discord only lets an application's owner and its testers control voice settings, so Cordmic uses a Discord application of your own. It takes about two minutes, once. Open Cordmic and Settings walks you through it:

1. **Open Portal** and create an application in the Discord Developer Portal.
2. Under **OAuth2 › Redirects**, add `http://127.0.0.1/callback` (**Copy URL** puts it on your clipboard).
3. Paste the **Application ID** and **Client Secret** into Settings and click **Authorize**.
4. Approve Cordmic in Discord.

Cordmic says "Cordmic is ready" and starts at each login from then on. If macOS asks whether Cordmic can use its Keychain items, choose **Always Allow**.

<p align="center">
  <img src="docs/images/settings-discord.png" width="640" alt="Cordmic Settings, Discord: connection status, Application ID and Client Secret, and the steps to create an application">
</p>

## Using Cordmic

The menu has three items: **Mute** or **Unmute** with your shortcut beside it, **Settings…** (⌘,) and **Quit Cordmic**. Opening Cordmic.app while it runs also brings up Settings.

Settings apply as you change them:

| Setting | What it does |
| --- | --- |
| Toggle mute | Click the shortcut, press the new keys. Esc cancels, ⌫ removes it. A shortcut another app uses is refused and the old one stays. |
| Mute Discord while dictating with Hex | Mutes while Hex records, then unmutes, unless you were already muted or changed it yourself meanwhile. Reads Hex's internal event log, so a future Hex may stop being detected. |
| Launch at login | On after setup. Off: Quit stays quit until you open Cordmic again. Either way, Cordmic restarts by itself if it crashes. |

The Application ID, shortcut and Hex setting live in `~/.config/cordmic/config.toml` (no secrets), so it can go in your dotfiles:

```toml
client_id = "YOUR_APPLICATION_ID"
shortcut = "Ctrl+Alt+M"
mute_while_dictating = true
```

Quit and reopen Cordmic after editing it by hand.

## Command line

`cordmic` controls the running app. Homebrew puts it on your `PATH`; otherwise it's `~/Applications/Cordmic.app/Contents/MacOS/cordmic`.

```sh
cordmic status          # Microphone: muted
cordmic mute | unmute | toggle
cordmic watch --json    # {"muted":true}, {"muted":false}, {"connected":false} as they happen
cordmic doctor          # check the connection to Discord itself
```

While Discord isn't running, `status`, `mute`, `unmute` and `toggle` exit with an error.

## Update and uninstall

Update with `brew upgrade cordmic`, or `git pull && ./scripts/install-app.sh`. The running Cordmic switches to the new build by itself within a few seconds.

To uninstall:

```sh
cordmic launch uninstall                                   # stop it and remove the login item
brew uninstall cordmic && rm ~/Applications/Cordmic.app    # Homebrew
rm -rf ~/Applications/Cordmic.app                          # or, from source
rm -rf ~/.config/cordmic ~/Library/Application\ Support/cordmic   # settings and logs
```

The Client Secret and tokens stay in Keychain until you delete the `cordmic.discord.oauth` items in Keychain Access.

## Troubleshooting

- **The menu says "Waiting for Discord"**: start Discord. Cordmic retries on its own (every few seconds, backing off to once a minute). If it stays that way with Discord open, run `cordmic doctor` and read `~/Library/Application Support/cordmic/run/cordmic.log`.
- **The menu says "Fix Configuration…"**: Cordmic can't use `config.toml`. Settings › General says why. Fix the file, then quit and reopen Cordmic, or click **Authorize** in Settings › Discord to replace it.
- **Authorization fails**: check the Application ID, that the redirect is exactly `http://127.0.0.1/callback`, and that your Discord account owns the application or is one of its testers.
- **It stopped working after a while**: open Settings › Discord and click **Authorize** again; the saved secret is reused.
- **No shortcut beside Mute**: another app owns it. Settings says which shortcut failed; record another.
- **macOS asks for Keychain access after every update**: create a stable signing identity once, as described in [docs/development.md](docs/development.md#signing).

## More

- [docs/development.md](docs/development.md): building, running a development copy, checks, signing, and how Cordmic works inside
- [AGENTS.md](AGENTS.md): engineering rules for contributors and coding agents

MIT licensed. Cordmic isn't affiliated with or endorsed by Discord.
