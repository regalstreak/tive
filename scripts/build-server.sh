#!/bin/bash
# The bridge alone, for a Linux computer without a screen: a .deb, a .tar.gz, and an .rpm
# where there is rpmbuild. Run it on an old system, as that decides what it runs on.
# With a file as its first word it packs that, instead of building one.
set -euo pipefail
umask 022
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
program="${1:-}"
if [ -z "$program" ]; then
  cargo build --release --locked -p tive-bridge --bin tive-bridge
  program="${CARGO_TARGET_DIR:-target}/release/tive-bridge"
fi
arch=$(uname -m)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p dist "$work/root/usr/bin" "$work/root/usr/share/doc/tive-server" "$work/root/DEBIAN"
install -m755 -s "$program" "$work/root/usr/bin/tive-bridge"
ln -s tive-bridge "$work/root/usr/bin/tive"
cp LICENSE "$work/root/usr/share/doc/tive-server/copyright"
cp docs/SERVER.md "$work/root/usr/share/doc/tive-server/"

tar -C "$work/root/usr/bin" -czf "dist/tive-server-$version-linux-$arch.tar.gz" tive-bridge tive

if command -v dpkg-deb >/dev/null; then
  deb=$(dpkg --print-architecture)
  cat > "$work/root/DEBIAN/control" <<CONTROL
Package: tive-server
Version: $version
Architecture: $deb
Maintainer: Tive <tive@localhost>
Depends: libc6, libstdc++6, libgomp1, git
Recommends: iproute2, openssh-client
Conflicts: tive
Section: devel
Priority: optional
Description: Your coding agents, on a computer without a screen
 Runs coding agents for the apps of Tive on other computers and phones. Each user
 starts it for themselves with: tive service install
CONTROL
  dpkg-deb --root-owner-group --build "$work/root" "dist/tive-server_${version}_$deb.deb" >/dev/null
fi

if command -v rpmbuild >/dev/null; then
  rm -rf "$work/root/DEBIAN"
  cat > "$work/tive-server.spec" <<SPEC
%global debug_package %{nil}
Name: tive-server
Version: ${version//-/~}
Release: 1
Summary: Your coding agents, on a computer without a screen
License: MIT
Requires: git
%description
Runs coding agents for the apps of Tive on other computers and phones. Each user
starts it for themselves with: tive service install
%install
cp -a $work/root/. %{buildroot}/
%files
/usr/bin/tive-bridge
/usr/bin/tive
%doc /usr/share/doc/tive-server
SPEC
  rpmbuild -bb --define "_topdir $work/rpm" "$work/tive-server.spec" >/dev/null
  cp "$work"/rpm/RPMS/*/*.rpm dist/
fi
ls -lh dist/tive-server*
