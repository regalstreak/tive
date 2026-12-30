# AGENTS.md

Read `docs/ARCHITECTURE.md` before touching the bridge, the client core or the
wire protocol, and keep it current in the same commit.

## Run it

```bash
cargo test                    # everything
scripts/install-bridge.sh     # build and restart the bridge service on this Mac
scripts/build-mac-app.sh      # build and install /Applications/Tive.app
gh workflow run desktop.yml -R regalstreak/tive   # apps for Windows and Linux, tested there
scripts/build-android.sh      # a debug APK, or with `release` a signed one
scripts/build-ios.sh          # for the simulator, or with `device` for an iPhone (TIVE_TEAM)
```

Commit finished work to `main` and push it to `origin` right away.

Restarting the bridge stops chats and terminals it is running; check that none are busy.
`docs/RUST_REWRITE.md` lists the variables for running the app against another
bridge, or in the background, while testing.

A signed APK needs `TIVE_KEYSTORE`, `TIVE_KEYSTORE_PASSWORD` and `TIVE_FIREBASE`
(`google-services.json`; without it there is no push). On the maintainer's Mac
`~/.tivecode-keys/README.md` says where they are.

Leave the version alone, in `Cargo.toml` and in `apps/android/app/build.gradle.kts`
(`versionName` and `versionCode`), until the user says to raise it. Android installs a
build over another with the same `versionCode`.

A bridge takes no yes from a script or from what an agent started (`hands.rs`). A test
bridge does, if it is started with `TIVE_HANDS=any`. Never do that to the user's own.

## Secrets

This repo is public. Nothing secret belongs in it, nor in the logs of its builds.
The bridge's token is in `~/.tivecode/config.json` and the service file, mode 600.
