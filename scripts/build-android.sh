#!/bin/bash
# Builds the Android app: first the Rust core for phones, then the APK.
#
#   scripts/build-android.sh            a debug APK
#   scripts/build-android.sh release    a signed one; needs TIVE_KEYSTORE,
#                                       TIVE_KEYSTORE_PASSWORD and TIVE_KEY_ALIAS
#
# TIVE_FIREBASE names a google-services.json, without which there is no push.
set -euo pipefail
cd "$(dirname "$0")/.."
export ANDROID_HOME="${ANDROID_HOME:-/opt/homebrew/share/android-commandlinetools}"
ndk=$(ls -d "$ANDROID_HOME"/ndk/* | sort -V | tail -1)
tools="$ndk/toolchains/llvm/prebuilt/$(uname -s | tr '[:upper:]' '[:lower:]')-x86_64/bin"
clang="$tools/aarch64-linux-android28-clang"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$clang"
export CC_aarch64_linux_android="$clang" AR_aarch64_linux_android="$tools/llvm-ar"
# Phones with 16 KB memory pages refuse anything aligned to less.
export CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS="-C link-arg=-Wl,-z,max-page-size=16384"
cargo build --release -p tive-mobile --target aarch64-linux-android
libs=apps/android/app/src/main/jniLibs/arm64-v8a
mkdir -p "$libs"
"$tools/llvm-strip" target/aarch64-linux-android/release/libtive_mobile.so -o "$libs/libtive_mobile.so"
kind="${1:-debug}"
(cd apps/android && ./gradlew -q ":app:assemble$(tr '[:lower:]' '[:upper:]' <<< "${kind:0:1}")${kind:1}")
echo "apps/android/app/build/outputs/apk/$kind/app-$kind.apk"
