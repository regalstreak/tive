#!/bin/bash
# Builds the iPhone app: first the Rust core for phones, then the app.
#
#   scripts/build-ios.sh            for the simulator
#   scripts/build-ios.sh device     for an iPhone; needs TIVE_TEAM, the id of an
#                                   Apple developer team that Xcode is signed in to
set -euo pipefail
cd "$(dirname "$0")/.."
kind="${1:-simulator}"
export TIVE_BUNDLE="${TIVE_BUNDLE:-app.tive.Tive}" TIVE_TEAM="${TIVE_TEAM:-}"
export IPHONEOS_DEPLOYMENT_TARGET=18.0
if [ "$kind" = device ]; then
    target=aarch64-apple-ios sdk=iphoneos signing=(-allowProvisioningUpdates)
else
    target=aarch64-apple-ios-sim sdk=iphonesimulator signing=(CODE_SIGN_IDENTITY=- CODE_SIGN_STYLE=Manual DEVELOPMENT_TEAM=)
fi
cargo rustc --release -p tive-mobile --lib --target "$target" --crate-type staticlib
cd apps/ios
xcodegen --quiet
xcodebuild -quiet -project Tive.xcodeproj -scheme Tive -configuration Release -sdk "$sdk" \
    -destination "generic/platform=$([ "$kind" = device ] && echo iOS || echo "iOS Simulator")" \
    -derivedDataPath ../../target/ios "${signing[@]}" build
echo "target/ios/Build/Products/Release-$sdk/Tive.app"
