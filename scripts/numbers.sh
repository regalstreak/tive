#!/bin/bash
# Measures what must stay fast, and fails if something is not any more: the bridge
# with a hundred chats and fifty terminals. Close what else is busy before it.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo test --release -p tive-bridge --test numbers -- --ignored --nocapture
