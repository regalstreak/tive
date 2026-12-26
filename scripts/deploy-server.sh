#!/bin/bash
# Puts the relay and the push service with their settings on the server.
#
#   scripts/deploy-server.sh HOST            settings, and restarts what changed
#   scripts/deploy-server.sh HOST push       builds tive-push there as well
#
# The relay is only restarted if its settings changed; its clients then come back by
# themselves within seconds.
set -euo pipefail
cd "$(dirname "$0")/.."
host="${1:?say which host}"
rsync -a deploy/ "$host:tive-deploy/"
if [ "${2:-}" = push ]; then
  rsync -a --delete --exclude target --exclude .git --exclude apps ./ "$host:tive-build/"
fi
ssh "$host" bash -s "${2:-}" <<'THERE'
set -euo pipefail
cd ~/tive-deploy
put() { sudo cmp -s "$1" "$2" || { sudo install -m "${3:-644}" "$1" "$2"; echo "changed $2"; changed="$changed $2"; }; }
changed=""
if [ "$1" = push ]; then
  (cd ~/tive-build && ~/.cargo/bin/cargo build --release --locked -q -p tive-push)
  put ~/tive-build/target/release/tive-push /usr/local/bin/tive-push 755
fi
put tive-relay.toml /etc/tive-relay.toml
put tive-relay.service /etc/systemd/system/tive-relay.service
put tive-push.service /etc/systemd/system/tive-push.service
put tive-push.nginx /etc/nginx/sites-available/tive.310898.xyz
put nginx-limits.conf /etc/nginx/modules-enabled/90-tive.conf
if grep -q 'worker_connections 768;' /etc/nginx/nginx.conf; then
  sudo sed -i.before-tive 's/worker_connections 768;/worker_connections 32768;/' /etc/nginx/nginx.conf
  changed="$changed nginx"
fi
sudo nginx -t 2>&1 | tail -1
sudo systemctl daemon-reload
case "$changed" in *tive-relay*) sudo systemctl restart tive-relay ;; esac
case "$changed" in *tive-push.service*|*bin/tive-push*) sudo systemctl restart tive-push ;; esac
case "$changed" in *nginx*) sudo systemctl reload nginx ;; esac
sleep 2
systemctl is-active tive-relay tive-push nginx
curl -sf -o /dev/null 127.0.0.1:9011/ping && echo "relay answers"
curl -sf -o /dev/null 127.0.0.1:9010/health && echo "push answers"
THERE
curl -sf -o /dev/null -m 10 https://tive.310898.xyz/ping && echo "reachable from here"
