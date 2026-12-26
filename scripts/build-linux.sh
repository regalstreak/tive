#!/bin/bash
# Builds Tive for Linux: a .deb and a .tar.gz in dist/. What it is built on
# decides the oldest system it runs on, so use an old one.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --release --locked -p tive-desktop
cargo build --release --locked -p tive-bridge --bin tive-bridge
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
built="${CARGO_TARGET_DIR:-target}/release"
arch=$(dpkg --print-architecture)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
root="$work/deb"
mkdir -p "$root"/{DEBIAN,opt/tive,usr/bin,usr/share/applications,usr/share/icons/hicolor/512x512/apps,usr/share/doc/tive} dist
install -m755 -s "$built/tivecode" "$root/opt/tive/tive-app"
install -m755 -s "$built/tive-bridge" "$root/opt/tive/tive-bridge"
cp -R apps/pi-extension/tivecode-live "$root/opt/tive/"
ln -s /opt/tive/tive-app "$root/usr/bin/tive-app"
cp crates/tive-desktop/assets/app-icon.png "$root/usr/share/icons/hicolor/512x512/apps/tive.png"
cp crates/tive-desktop/assets/fonts/Inter-LICENSE.txt "$root/usr/share/doc/tive/"
cat > "$root/usr/share/applications/tive.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Tive
Comment=Your coding agents in one place
Exec=/opt/tive/tive-app
Icon=tive
Categories=Development;
StartupWMClass=tive
DESKTOP
cat > "$root/DEBIAN/control" <<CONTROL
Package: tive
Version: $version
Architecture: $arch
Maintainer: Tive <tive@localhost>
Depends: libc6, libfontconfig1, libxkbcommon0, libxkbcommon-x11-0, libwayland-client0, libx11-xcb1, libxcb1, libvulkan1, git, libasound2 | libasound2t64
Recommends: xdg-utils, iproute2, mesa-vulkan-drivers
Section: devel
Priority: optional
Description: Your coding agents in one place
 Runs the coding agents installed on this computer and shows their chats.
CONTROL
dpkg-deb --root-owner-group --build "$root" "dist/tive_${version}_$arch.deb" >/dev/null
tar -C "$root/opt" -czf "dist/tive-$version-linux-$arch.tar.gz" tive
ls -lh dist/tive[_-]"$version"*
