#!/bin/bash
# What Homebrew, winget and the AUR want to know of a version, from the files in dist/.
#   scripts/make-manifests.sh https://example.com/tive/1.2.3
# is where these files can be downloaded. It writes to dist/manifests and publishes nothing.
set -euo pipefail
cd "$(dirname "$0")/.."
base="${1:?say where the files will be}"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
out=dist/manifests
rm -rf "$out"
mkdir -p "$out"
sum() { shasum -a 256 "$1" | cut -d' ' -f1; }
has() { [ -f "dist/$1" ] || { echo "no dist/$1, so nothing for $2" >&2; return 1; }; }

zip="Tive-$version.zip"
if has "$zip" "the Mac app in Homebrew"; then
  mkdir -p "$out/homebrew/Casks"
  cat > "$out/homebrew/Casks/tive.rb" <<CASK
cask "tive" do
  version "$version"
  sha256 "$(sum "dist/$zip")"

  url "$base/$zip"
  name "Tive"
  desc "Native apps for coding agents"
  homepage "https://github.com/regalstreak/tive"

  auto_updates true
  depends_on macos: ">= :ventura"

  app "Tive.app"

  uninstall launchctl: "com.tivecode.bridge",
            quit:      "com.tivecode.desktop"

  zap trash: "~/.tivecode"
end
CASK
fi

arm="tive-server-$version-linux-aarch64.tar.gz"
intel="tive-server-$version-linux-x86_64.tar.gz"
if has "$arm" "the server in Homebrew" && has "$intel" "the server in Homebrew and the AUR"; then
  mkdir -p "$out/homebrew/Formula" "$out/aur"
  cat > "$out/homebrew/Formula/tive-server.rb" <<FORMULA
class TiveServer < Formula
  desc "Your coding agents, on a computer without a screen"
  homepage "https://github.com/regalstreak/tive"
  version "$version"
  license "MIT"

  depends_on :linux

  on_arm do
    url "$base/$arm"
    sha256 "$(sum "dist/$arm")"
  end
  on_intel do
    url "$base/$intel"
    sha256 "$(sum "dist/$intel")"
  end

  def install
    bin.install "tive-bridge"
    bin.install_symlink "tive-bridge" => "tive"
  end

  def caveats
    "To have it run by itself: tive service install"
  end

  test do
    assert_match "tive", shell_output("#{bin}/tive help")
  end
end
FORMULA
  cat > "$out/aur/PKGBUILD" <<PKGBUILD
pkgname=tive-server-bin
pkgver=${version//-/_}
pkgrel=1
pkgdesc="Your coding agents, on a computer without a screen"
arch=(x86_64 aarch64)
url="https://github.com/regalstreak/tive"
license=(MIT)
depends=(gcc-libs git)
optdepends=("iproute2: shows which ports programs listen on")
provides=(tive)
conflicts=(tive)
source_x86_64=("$base/$intel")
source_aarch64=("$base/$arm")
sha256sums_x86_64=("$(sum "dist/$intel")")
sha256sums_aarch64=("$(sum "dist/$arm")")

package() {
  install -Dm755 tive-bridge "\$pkgdir/usr/bin/tive-bridge"
  ln -s tive-bridge "\$pkgdir/usr/bin/tive"
}
PKGBUILD
fi

exe="Tive-$version-windows-x64-setup.exe"
if has "$exe" winget; then
  mkdir -p "$out/winget"
  id=Tive.Tive
  cat > "$out/winget/$id.yaml" <<YAML
PackageIdentifier: $id
PackageVersion: $version
DefaultLocale: en-US
ManifestType: version
ManifestVersion: 1.6.0
YAML
  cat > "$out/winget/$id.installer.yaml" <<YAML
PackageIdentifier: $id
PackageVersion: $version
InstallerType: inno
Scope: user
MinimumOSVersion: 10.0.17763.0
Installers:
  - Architecture: x64
    InstallerUrl: $base/$exe
    InstallerSha256: $(sum "dist/$exe" | tr a-f A-F)
ManifestType: installer
ManifestVersion: 1.6.0
YAML
  cat > "$out/winget/$id.locale.en-US.yaml" <<YAML
PackageIdentifier: $id
PackageVersion: $version
PackageLocale: en-US
Publisher: Tive
PackageName: Tive
PackageUrl: https://github.com/regalstreak/tive
License: MIT
ShortDescription: Native apps for coding agents
ManifestType: defaultLocale
ManifestVersion: 1.6.0
YAML
fi
find "$out" -type f
