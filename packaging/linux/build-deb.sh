#!/bin/sh
# Usage: packaging/linux/build-deb.sh path/to/farol [output folder]
set -eu
cd "$(dirname "$0")/../.."
bin=$1
out=${2:-dist}
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
arch=$(dpkg --print-architecture)
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
chmod 755 "$root"

# The oldest C library this binary runs on.
glibc=$(objdump -T "$bin" | grep -o 'GLIBC_[0-9.]*' | sed 's/GLIBC_//' | sort -Vu | tail -1)

install -Dm755 "$bin" "$root/usr/bin/farol"
install -Dm644 packaging/linux/farol.desktop "$root/usr/share/applications/farol.desktop"
install -Dm644 assets/icon-256.png "$root/usr/share/icons/hicolor/256x256/apps/farol.png"
install -Dm644 assets/icon.svg "$root/usr/share/icons/hicolor/scalable/apps/farol.svg"
doc=$root/usr/share/doc/farol
{
  echo "Farol"; echo; cat LICENSE; echo
  echo "Bundled fonts: Atkinson Hyperlegible Next and Mono"; echo; cat assets/fonts/OFL.txt
} | install -Dm644 /dev/stdin "$doc/copyright"

mkdir "$root/DEBIAN"
cat > "$root/DEBIAN/control" <<EOF
Package: farol
Version: $version
Section: editors
Priority: optional
Architecture: $arch
Maintainer: Farol contributors <noreply@example.com>
Installed-Size: $(du -sk "$root/usr" | cut -f1)
Depends: libc6 (>= $glibc), libgcc-s1, libgl1, libegl1, libx11-6, libx11-xcb1, libxcursor1, libxi6, libxkbcommon0, libxkbcommon-x11-0
Recommends: libwayland-client0, libwayland-egl1, xdg-desktop-portal, at-spi2-core
Description: accessible native code editor
 Farol is a code editor written in Rust with a native interface, screen reader
 support, an integrated terminal and language servers that are found or
 downloaded automatically when a known file type is opened.
EOF
mkdir -p "$out"
dpkg-deb --root-owner-group --build "$root" "$out/farol_${version}_$arch.deb"
