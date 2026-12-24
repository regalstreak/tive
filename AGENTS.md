# AGENTS.md

Read `docs/ARCHITECTURE.md` before touching the bridge, the client core or the
wire protocol, and keep it current in the same commit.

## Run it

```bash
cargo test                    # everything
scripts/install-bridge.sh     # build and restart the bridge service on this Mac
scripts/build-mac-app.sh      # build and install /Applications/Tive.app
gh workflow run desktop.yml -R regalstreak/tivecode   # apps for Windows and Linux, tested there
scripts/build-android.sh      # a debug APK, or with `release` a signed one
scripts/build-ios.sh          # for the simulator, or with `device` for an iPhone (TIVE_TEAM)
```

Commit finished work to `main` and push it to `origin` right away.

Restarting the bridge stops chats and terminals it is running; check that none are busy.
`docs/RUST_REWRITE.md` lists the variables for running the app against another
bridge, or in the background, while testing.

For a signed APK, set `TIVE_KEYSTORE` to the key in the table below and
`TIVE_KEYSTORE_PASSWORD` to `KS_PASS` from `~/.tivecode-keys/signing.env`.
Set `TIVE_FIREBASE` to `google-services.json`, or it has no push.

Leave the version alone, in `Cargo.toml` and in `apps/android/app/build.gradle.kts`
(`versionName` and `versionCode`), until the user says to raise it. Android installs a
build over another with the same `versionCode`.

## Secrets

Nothing secret belongs in this repo.

| Thing | Where it lives |
|---|---|
| Bridge token | `~/.tivecode/config.json` and the launchd plist, mode 600 |
| Android signing key, its password, `google-services.json` | `~/.tivecode-keys/android-build-files/` |
| FCM service account | neil: `/etc/tive-push/account.json`; a copy in `~/.tivecode-keys/neil-backup-*/` |

Keep `~/.tivecode-keys/`. Without that signing key the Android app cannot update
installed copies. An older, dead key and its password are in git history.
