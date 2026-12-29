# Tive

Native apps for Mac, Windows, Linux, Android and iPhone for your **coding agents**: pi, Claude Code, Codex,
OpenCode and more. A small background service on the computer runs the agents and owns
the chats, so they keep going when the apps are closed.

## Install

Needs a Mac with at least one of those agents, Rust and Xcode's command line tools.

```bash
scripts/build-mac-app.sh    # /Applications/Tive.app, which sets up the service when first opened
```

For the phone, build `scripts/build-android.sh`, install the APK, and scan the
code in the Mac app under Settings, Devices. The two connect directly when they
can, and are always encrypted.

For a server or another computer: `docs/SERVER.md`.

`docs/GUIDE.md` is how to use it, `docs/REFERENCE.md` has every key and setting, `docs/COMMANDS.md` the command `tive`.

Sessions you start with `pi` in a terminal show up in the app too.

## Plugins

Ask an agent for a view of your own, "make me a board for these bugs", and it appears beside the chat,
on the computer and the phone alike. A plugin is a small program in TypeScript, Python or anything
else that says what to show; there is nothing to build, and it changes on screen as it is written.

```bash
tive plugin guide       # all there is to know, for you and for agents
tive plugin new todo    # a first one, to change
```

Files, a viewer for tables and archives, a board, pull requests, databases and disk space are there
already, made the same way.

## Develop

```bash
cargo test
```

`docs/ARCHITECTURE.md` explains how it works and `docs/RUST_REWRITE.md` what is
planned.

## Security

`SECURITY.md` says what Tive holds against, and how to report a hole.

## Licence

MIT, see `LICENSE`. The font Inter has its own, in `crates/tive-desktop/assets/fonts`.
