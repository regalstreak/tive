#!/bin/bash
# Builds the Rust Mac app and installs it as /Applications/Tive.app.
#
# With --release it makes dist/Tive-<version>.zip instead, and with the file of a key
# in TIVE_UPDATE_KEY the signed dist/latest.json by which apps find it; see
# crates/tive-core/examples/versions.rs. TIVE_UPDATE_KEYS are the names of the keys
# that the app then believes.
# For others to open that without warnings, set TIVE_SIGN_IDENTITY to a
# "Developer ID Application: …" certificate and TIVE_NOTARY_PROFILE to a profile
# made with `xcrun notarytool store-credentials`. TIVE_UPDATES is the address
# the app looks for latest.json at.
set -euo pipefail
cd "$(dirname "$0")/.."

cargo build --release -p tive-desktop
cargo build --release -p tive-bridge --bin tive-bridge
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
app="$work/Tive.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$work/Tive.iconset"
cp target/release/tivecode "$app/Contents/MacOS/Tive"
# The app puts these in place on its first start.
cp target/release/tive-bridge "$app/Contents/MacOS/"
cp -R apps/pi-extension/tivecode-live "$app/Contents/Resources/"

icon=crates/tive-desktop/assets/app-icon.png
for size in 16 32 128 256 512; do
  sips -z $size $size "$icon" --out "$work/Tive.iconset/icon_${size}x${size}.png" >/dev/null
  sips -z $((size * 2)) $((size * 2)) "$icon" --out "$work/Tive.iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$work/Tive.iconset" -o "$app/Contents/Resources/Tive.icns"

cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleIdentifier</key><string>com.tivecode.desktop</string>
  <key>CFBundleName</key><string>Tive</string>
  <key>CFBundleExecutable</key><string>Tive</string>
  <key>CFBundleIconFile</key><string>Tive</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <!-- What a link may do is in outside.rs: it only shows things. -->
  <key>CFBundleURLTypes</key><array><dict>
    <key>CFBundleURLName</key><string>com.tivecode.desktop</string>
    <key>CFBundleURLSchemes</key><array><string>tive</string></array>
  </dict></array>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSSupportsAutomaticGraphicsSwitching</key><true/>
  <!-- The browser shows pages being made, which rarely have a certificate. -->
  <key>NSCameraUsageDescription</key><string>A page in the browser asks for the camera.</string>
  <key>NSCameraUsageDescription</key><string>A page in the browser asks for the camera.</string>
  <key>NSMicrophoneUsageDescription</key><string>A page in the browser, or dictation, asks for the microphone.</string>
  <key>NSAppTransportSecurity</key><dict>
    <key>NSAllowsLocalNetworking</key><true/>
    <key>NSAllowsArbitraryLoadsInWebContent</key><true/>
    <key>NSAllowsArbitraryLoadsForMedia</key><true/>
  </dict>
</dict></plist>
PLIST
identity="${TIVE_SIGN_IDENTITY:--}"
options=()
# Notarization wants both; a signature for this machine only can have neither.
[ "$identity" = "-" ] || options=(--options runtime --timestamp)
codesign --force ${options[@]+"${options[@]}"} --sign "$identity" "$app/Contents/MacOS/tive-bridge"
codesign --force ${options[@]+"${options[@]}"} --sign "$identity" "$app"

if [ "${1:-}" = "--release" ]; then
  mkdir -p dist
  zip="dist/Tive-$version.zip"
  rm -f "$zip"
  ditto -c -k --keepParent "$app" "$zip"
  if [ -n "${TIVE_NOTARY_PROFILE:-}" ]; then
    xcrun notarytool submit "$zip" --keychain-profile "$TIVE_NOTARY_PROFILE" --wait
    xcrun stapler staple "$app"
    rm "$zip" && ditto -c -k --keepParent "$app" "$zip"
  else
    echo "Not notarized: macOS will warn whoever opens this."
  fi
  echo "Made $zip"
  if [ -n "${TIVE_UPDATE_KEY:-}" ]; then
    kind="macos-$(uname -m | sed 's/arm64/aarch64/')"
    bridge="dist/tive-bridge-$version-$kind"
    cp "$app/Contents/MacOS/tive-bridge" "$bridge"
    cargo run -q --release -p tive-core --features ssh --example versions -- sign "$TIVE_UPDATE_KEY" "$version" \
      "${TIVE_NEWS:-}" "$kind=$zip" "$kind-bridge=$bridge" > dist/latest.json
    echo "Made dist/latest.json, for this kind of Mac alone"
  fi
  exit
fi

rm -rf /Applications/Tive.app
ditto "$app" /Applications/Tive.app
echo "Installed /Applications/Tive.app ($version)"
