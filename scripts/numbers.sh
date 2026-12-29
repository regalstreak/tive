#!/bin/bash
# Measures what must stay fast, and fails if something is not any more: the bridge
# with a hundred chats and fifty terminals, and on a Mac the app with the same.
# Close what else is busy before it.
set -euo pipefail
cd "$(dirname "$0")/.."
if [ "$(uname)" = Darwin ]; then
  cargo build --release -p tive-desktop --features pictures
  export TIVE_APP="${CARGO_TARGET_DIR:-$PWD/target}/release/tivecode"
fi
cargo test --release -p tive-bridge --test numbers -- --ignored --nocapture
