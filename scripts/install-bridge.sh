#!/bin/bash
# Builds the bridge and runs it as a launchd service that starts at login.
# Run it again to update. Restarting stops any chat the bridge is running;
# chats in a terminal keep going and reattach.
set -euo pipefail
cd "$(dirname "$0")/.."

cargo build --release -p tive-bridge --bin tive-bridge
state="$HOME/.tivecode"
mkdir -p "$state/bin" && chmod 700 "$state"
# Replace rather than overwrite: macOS kills a signed binary that changes in place.
rm -f "$state/bin/tive-bridge"
cp target/release/tive-bridge "$state/bin/"

extension="$HOME/.pi/agent/extensions/tivecode-live"
[ -e "$extension" ] || { mkdir -p "$(dirname "$extension")"; ln -s "$PWD/apps/pi-extension/tivecode-live" "$extension"; }

# launchd starts with a bare PATH, and pi needs node.
export TIVE_PATH="$(dirname "$(node -p process.execPath)"):$(dirname "$(command -v pi)"):/opt/homebrew/bin:/usr/local/bin:$HOME/.local/bin:/usr/bin:/bin:/usr/sbin:/sbin"
python3 - <<'PY'
import json, os, plistlib, secrets
os.umask(0o077)
home = os.path.expanduser("~")
state = f"{home}/.tivecode"
config = {"version": 1, "token": secrets.token_urlsafe(24), "cwd": home, "port": 8787}
try:
    config.update(json.load(open(f"{state}/config.json")))
except FileNotFoundError:
    pass
config.pop("relay", None)
json.dump(config, open(f"{state}/config.json", "w"), indent=2)
plistlib.dump({
    "Label": "com.tivecode.bridge",
    "ProgramArguments": [f"{state}/bin/tive-bridge"],
    "WorkingDirectory": config["cwd"],
    "RunAtLoad": True,
    "KeepAlive": True,
    "StandardOutPath": f"{state}/bridge.log",
    "StandardErrorPath": f"{state}/bridge.log",
    "EnvironmentVariables": {
        "PATH": os.environ["TIVE_PATH"], "PI_CWD": config["cwd"], "PI_TOKEN": config["token"],
        "PORT": str(config["port"]), "TIVECODE_OWNER": "service",
    },
}, open(f"{home}/Library/LaunchAgents/com.tivecode.bridge.plist", "wb"))
PY
service="gui/$(id -u)/com.tivecode.bridge"
launchctl bootout "$service" 2>/dev/null || true
while launchctl print "$service" >/dev/null 2>&1; do sleep 0.2; done
launchctl bootstrap "gui/$(id -u)" "$HOME/Library/LaunchAgents/com.tivecode.bridge.plist"
echo "Bridge installed and running; log: $state/bridge.log"
