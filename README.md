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

Sessions you start with `pi` in a terminal show up in the app too.

## Develop

```bash
cargo test
```

`docs/ARCHITECTURE.md` explains how it works and `docs/RUST_REWRITE.md` what is
planned.

## Licence

MIT, see `LICENSE`. The font Inter has its own, in `crates/tive-desktop/assets/fonts`.
